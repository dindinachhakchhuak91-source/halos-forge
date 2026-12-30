//! Color math: primary correction, HSV, tone curves and 3D LUTs.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use crate::image::{Image, luma};

#[inline]
pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    if e1 <= e0 {
        return if x < e0 { 0.0 } else { 1.0 };
    }
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn rgb_to_hsv(c: [f32; 3]) -> [f32; 3] {
    let (r, g, b) = (c[0], c[1], c[2]);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d <= 1e-6 {
        0.0
    } else if max == r {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if max <= 1e-6 { 0.0 } else { d / max };
    [h, s, max]
}

pub fn hsv_to_rgb(hsv: [f32; 3]) -> [f32; 3] {
    let (h, s, v) = (hsv[0].rem_euclid(360.0), hsv[1], hsv[2]);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0) as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

/// Evaluated values of the built-in clip color correction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorValues {
    pub exposure: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub saturation: f32,
    pub vibrance: f32,
    pub temperature: f32,
    pub tint: f32,
    pub lift: [f32; 3],
    pub gamma: [f32; 3],
    pub gain: [f32; 3],
}

impl Default for ColorValues {
    fn default() -> Self {
        ColorValues {
            exposure: 0.0,
            contrast: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            saturation: 100.0,
            vibrance: 0.0,
            temperature: 0.0,
            tint: 0.0,
            lift: [0.0; 3],
            gamma: [0.0; 3],
            gain: [0.0; 3],
        }
    }
}

impl ColorValues {
    pub fn is_identity(&self) -> bool {
        *self == ColorValues::default()
    }
}

/// Lift/gamma/gain for one channel value.
#[inline]
pub fn lgg(c: f32, lift: f32, gamma: f32, gain: f32) -> f32 {
    let v = c * (1.0 + gain) + lift * (1.0 - c);
    v.max(0.0).powf(1.0 / (1.0 + gamma).max(0.05))
}

#[inline]
pub fn temp_tint(c: [f32; 3], temperature: f32, tint: f32) -> [f32; 3] {
    let t = temperature / 100.0 * 0.12;
    let n = tint / 100.0 * 0.10;
    [c[0] * (1.0 + t + n * 0.5), c[1] * (1.0 - n), c[2] * (1.0 - t + n * 0.5)]
}

#[inline]
pub fn saturate(c: [f32; 3], saturation: f32, vibrance: f32) -> [f32; 3] {
    let l = luma(c);
    let cur = rgb_to_hsv(c)[1];
    let k = saturation / 100.0 * (1.0 + vibrance / 100.0 * (1.0 - cur));
    [l + (c[0] - l) * k, l + (c[1] - l) * k, l + (c[2] - l) * k]
}

/// Applies the built-in color correction in place.
pub fn color_correct(img: &mut Image, v: &ColorValues) {
    if v.is_identity() {
        return;
    }
    let v = *v;
    let ev = 2f32.powf(v.exposure);
    let contrast = 1.0 + v.contrast / 100.0;
    img.map_rgb(move |c| {
        let mut c = [c[0] * ev, c[1] * ev, c[2] * ev];
        c = temp_tint(c, v.temperature, v.tint);
        let l = luma(c);
        // Shadows/highlights: lift or pull the tone ends, weighted by brightness.
        let sh = v.shadows / 100.0 * 0.35 * (1.0 - smoothstep(0.0, 0.5, l));
        let hi = v.highlights / 100.0 * 0.35 * smoothstep(0.5, 1.0, l);
        for ch in c.iter_mut() {
            *ch += sh + hi;
            *ch = (*ch - 0.5) * contrast + 0.5;
        }
        for i in 0..3 {
            c[i] = lgg(c[i].clamp(0.0, 1.5), v.lift[i], v.gamma[i], v.gain[i]);
        }
        saturate(c, v.saturation, v.vibrance)
    });
}

/// 256-entry tone curve through points at 0, 25, 50, 75 and 100 % input
/// (monotone cubic, so it never overshoots).
pub fn curve_lut(points: [f32; 5]) -> Vec<f32> {
    let xs = [0.0f32, 0.25, 0.5, 0.75, 1.0];
    let ys = points;
    let n = 5;
    let mut d = [0.0f32; 4];
    for i in 0..4 {
        d[i] = (ys[i + 1] - ys[i]) / (xs[i + 1] - xs[i]);
    }
    let mut m = [0.0f32; 5];
    m[0] = d[0];
    m[4] = d[3];
    for i in 1..4 {
        m[i] = if d[i - 1] * d[i] <= 0.0 { 0.0 } else { (d[i - 1] + d[i]) / 2.0 };
    }
    for i in 0..4 {
        if d[i] == 0.0 {
            m[i] = 0.0;
            m[i + 1] = 0.0;
        } else {
            let (a, b) = (m[i] / d[i], m[i + 1] / d[i]);
            let s = a * a + b * b;
            if s > 9.0 {
                let t = 3.0 / s.sqrt();
                m[i] = t * a * d[i];
                m[i + 1] = t * b * d[i];
            }
        }
    }
    let _ = n;
    (0..256)
        .map(|k| {
            let x = k as f32 / 255.0;
            let i = ((x / 0.25) as usize).min(3);
            let h = 0.25;
            let t = (x - xs[i]) / h;
            let (t2, t3) = (t * t, t * t * t);
            let y = (2.0 * t3 - 3.0 * t2 + 1.0) * ys[i] + (t3 - 2.0 * t2 + t) * h * m[i] + (-2.0 * t3 + 3.0 * t2) * ys[i + 1] + (t3 - t2) * h * m[i + 1];
            y.clamp(0.0, 1.0)
        })
        .collect()
}

#[inline]
pub fn lut1d(lut: &[f32], x: f32) -> f32 {
    let f = x.clamp(0.0, 1.0) * 255.0;
    let i = (f as usize).min(254);
    let t = f - i as f32;
    lut[i] + (lut[i + 1] - lut[i]) * t
}

/// A 3D color look-up table.
pub struct Lut3d {
    pub size: usize,
    pub data: Vec<[f32; 3]>,
}

impl Lut3d {
    /// Parses the `.cube` text format.
    pub fn parse_cube(text: &str) -> Result<Lut3d, String> {
        let mut size = 0;
        let mut data = Vec::new();
        let (mut dmin, mut dmax) = ([0.0f32; 3], [1.0f32; 3]);
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with("TITLE") {
                continue;
            }
            let parts: Vec<&str> = line.split_whitespace().collect();
            match parts[0] {
                "LUT_3D_SIZE" => size = parts.get(1).and_then(|s| s.parse().ok()).ok_or("bad LUT_3D_SIZE")?,
                "LUT_1D_SIZE" => return Err("1D LUTs are not supported".into()),
                "DOMAIN_MIN" => {
                    for i in 0..3 {
                        dmin[i] = parts.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(0.0);
                    }
                }
                "DOMAIN_MAX" => {
                    for i in 0..3 {
                        dmax[i] = parts.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(1.0);
                    }
                }
                _ => {
                    if parts.len() >= 3 {
                        if let (Ok(r), Ok(g), Ok(b)) = (parts[0].parse::<f32>(), parts[1].parse::<f32>(), parts[2].parse::<f32>()) {
                            let n = |v: f32, i: usize| (v - dmin[i]) / (dmax[i] - dmin[i]).max(1e-6);
                            data.push([n(r, 0), n(g, 1), n(b, 2)]);
                        }
                    }
                }
            }
        }
        if size < 2 || data.len() != size * size * size {
            return Err(format!("expected {} entries, found {}", size * size * size, data.len()));
        }
        Ok(Lut3d { size, data })
    }

    /// Trilinear lookup. In .cube files red changes fastest.
    pub fn apply(&self, c: [f32; 3]) -> [f32; 3] {
        let n = self.size;
        let f = |v: f32| (v.clamp(0.0, 1.0) * (n - 1) as f32).min((n - 1) as f32 - 1e-4);
        let (r, g, b) = (f(c[0]), f(c[1]), f(c[2]));
        let (r0, g0, b0) = (r as usize, g as usize, b as usize);
        let (tr, tg, tb) = (r - r0 as f32, g - g0 as f32, b - b0 as f32);
        let at = |ri: usize, gi: usize, bi: usize| self.data[bi * n * n + gi * n + ri];
        let mut out = [0.0f32; 3];
        for (dr, wr) in [(0, 1.0 - tr), (1, tr)] {
            for (dg, wg) in [(0, 1.0 - tg), (1, tg)] {
                for (db, wb) in [(0, 1.0 - tb), (1, tb)] {
                    let w = wr * wg * wb;
                    if w == 0.0 {
                        continue;
                    }
                    let v = at((r0 + dr).min(n - 1), (g0 + dg).min(n - 1), (b0 + db).min(n - 1));
                    for i in 0..3 {
                        out[i] += v[i] * w;
                    }
                }
            }
        }
        out
    }
}

/// Loads a LUT file once and keeps it.
pub fn load_lut(path: &str) -> Result<Arc<Lut3d>, String> {
    static CACHE: OnceLock<Mutex<HashMap<String, Result<Arc<Lut3d>, String>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(r) = cache.lock().unwrap().get(path) {
        return r.clone();
    }
    let r = std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|t| Lut3d::parse_cube(&t)).map(Arc::new);
    cache.lock().unwrap().insert(path.to_string(), r.clone());
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_round_trip() {
        for c in [[0.2, 0.4, 0.9], [1.0, 0.0, 0.0], [0.5, 0.5, 0.5], [0.1, 0.8, 0.3]] {
            let back = hsv_to_rgb(rgb_to_hsv(c));
            for i in 0..3 {
                assert!((back[i] - c[i]).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn identity_curve_is_identity() {
        let lut = curve_lut([0.0, 0.25, 0.5, 0.75, 1.0]);
        for (i, v) in lut.iter().enumerate() {
            assert!((v - i as f32 / 255.0).abs() < 1e-4);
        }
    }

    #[test]
    fn identity_cube() {
        let mut text = String::from("LUT_3D_SIZE 2\n");
        for b in 0..2 {
            for g in 0..2 {
                for r in 0..2 {
                    text += &format!("{r} {g} {b}\n");
                }
            }
        }
        let lut = Lut3d::parse_cube(&text).unwrap();
        let out = lut.apply([0.3, 0.6, 0.9]);
        assert!((out[0] - 0.3).abs() < 1e-3 && (out[1] - 0.6).abs() < 1e-3 && (out[2] - 0.9).abs() < 1e-3);
    }
}
