//! Floating-point RGBA images (premultiplied alpha) and the basic operations effects
//! are built from: sampling, blurs, compositing.

use rayon::prelude::*;

pub type Px = [f32; 4];

/// Premultiplied RGBA, values 0..1 (sRGB encoded), row-major.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<Px>,
}

impl Image {
    pub fn new(w: usize, h: usize) -> Self {
        Image { w, h, px: vec![[0.0; 4]; w * h] }
    }

    pub fn filled(w: usize, h: usize, c: Px) -> Self {
        Image { w, h, px: vec![c; w * h] }
    }

    /// From straight-alpha RGBA8.
    pub fn from_rgba8(w: usize, h: usize, data: &[u8]) -> Self {
        let mut px = vec![[0.0; 4]; w * h];
        px.par_chunks_mut(w.max(1)).zip(data.par_chunks(w.max(1) * 4)).for_each(|(row, src)| {
            for (p, s) in row.iter_mut().zip(src.chunks_exact(4)) {
                let a = s[3] as f32 / 255.0;
                *p = [s[0] as f32 / 255.0 * a, s[1] as f32 / 255.0 * a, s[2] as f32 / 255.0 * a, a];
            }
        });
        Image { w, h, px }
    }

    /// To straight-alpha RGBA8.
    pub fn to_rgba8(&self) -> Vec<u8> {
        let mut out = vec![0u8; self.w * self.h * 4];
        out.par_chunks_mut(self.w.max(1) * 4).zip(self.px.par_chunks(self.w.max(1))).for_each(|(dst, row)| {
            for (d, p) in dst.chunks_exact_mut(4).zip(row) {
                let a = p[3].clamp(0.0, 1.0);
                let inv = if a > 1e-6 { 1.0 / a } else { 0.0 };
                for c in 0..3 {
                    d[c] = ((p[c] * inv).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                }
                d[3] = (a * 255.0 + 0.5) as u8;
            }
        });
        out
    }

    #[inline]
    pub fn get(&self, x: isize, y: isize) -> Px {
        if x < 0 || y < 0 || x >= self.w as isize || y >= self.h as isize {
            [0.0; 4]
        } else {
            self.px[y as usize * self.w + x as usize]
        }
    }

    #[inline]
    pub fn get_clamped(&self, x: isize, y: isize) -> Px {
        let x = x.clamp(0, self.w as isize - 1) as usize;
        let y = y.clamp(0, self.h as isize - 1) as usize;
        self.px[y * self.w + x]
    }

    /// Bilinear sample at continuous coordinates (pixel centers at +0.5). Outside the
    /// picture is transparent, which also anti-aliases the edges.
    #[inline]
    pub fn sample(&self, x: f32, y: f32) -> Px {
        let (fx, fy) = (x - 0.5, y - 0.5);
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let (x0, y0) = (x0 as isize, y0 as isize);
        let a = self.get(x0, y0);
        let b = self.get(x0 + 1, y0);
        let c = self.get(x0, y0 + 1);
        let d = self.get(x0 + 1, y0 + 1);
        lerp4(lerp4(a, b, tx), lerp4(c, d, tx), ty)
    }

    /// Bilinear sample with edge pixels repeated outside the picture.
    #[inline]
    pub fn sample_clamped(&self, x: f32, y: f32) -> Px {
        let (fx, fy) = (x - 0.5, y - 0.5);
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let (x0, y0) = (x0 as isize, y0 as isize);
        let a = self.get_clamped(x0, y0);
        let b = self.get_clamped(x0 + 1, y0);
        let c = self.get_clamped(x0, y0 + 1);
        let d = self.get_clamped(x0 + 1, y0 + 1);
        lerp4(lerp4(a, b, tx), lerp4(c, d, tx), ty)
    }

    pub fn transposed(&self) -> Image {
        let (w, h) = (self.w, self.h);
        let mut out = vec![[0.0; 4]; w * h];
        out.par_chunks_mut(h.max(1)).enumerate().for_each(|(x, col)| {
            for (y, p) in col.iter_mut().enumerate() {
                *p = self.px[y * w + x];
            }
        });
        Image { w: h, h: w, px: out }
    }

    /// Runs `f(x, y, pixel)` for every pixel, in parallel by row.
    pub fn for_each_mut(&mut self, f: impl Fn(usize, usize, &mut Px) + Sync) {
        let w = self.w.max(1);
        self.px.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, p) in row.iter_mut().enumerate() {
                f(x, y, p);
            }
        });
    }

    /// New image of the same size computed per pixel from coordinates.
    pub fn generate(w: usize, h: usize, f: impl Fn(usize, usize) -> Px + Sync) -> Image {
        let mut img = Image::new(w, h);
        img.for_each_mut(|x, y, p| *p = f(x, y));
        img
    }

    /// Applies a color function to straight (un-premultiplied) RGB.
    pub fn map_rgb(&mut self, f: impl Fn([f32; 3]) -> [f32; 3] + Sync) {
        self.for_each_mut(|_, _, p| {
            let a = p[3];
            if a <= 1e-6 {
                return;
            }
            let c = f([p[0] / a, p[1] / a, p[2] / a]);
            *p = [c[0].clamp(0.0, 1.0) * a, c[1].clamp(0.0, 1.0) * a, c[2].clamp(0.0, 1.0) * a, a];
        });
    }

    pub fn multiply_alpha(&mut self, k: f32) {
        if (k - 1.0).abs() < 1e-6 {
            return;
        }
        self.for_each_mut(|_, _, p| {
            for c in p.iter_mut() {
                *c *= k;
            }
        });
    }

    pub fn is_empty(&self) -> bool {
        self.w == 0 || self.h == 0
    }
}

#[inline]
pub fn lerp4(a: Px, b: Px, t: f32) -> Px {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t, a[3] + (b[3] - a[3]) * t]
}

#[inline]
pub fn add4(a: Px, b: Px) -> Px {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]]
}

#[inline]
pub fn scale4(a: Px, k: f32) -> Px {
    [a[0] * k, a[1] * k, a[2] * k, a[3] * k]
}

#[inline]
pub fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// One horizontal box-blur pass of radius `r` over every row.
fn box_rows(img: &mut Image, r: usize, clamp: bool) {
    if r == 0 {
        return;
    }
    let w = img.w;
    let norm = 1.0 / (2 * r + 1) as f32;
    img.px.par_chunks_mut(w.max(1)).for_each(|row| {
        let src = row.to_vec();
        let get = |i: isize| -> Px {
            if i >= 0 && (i as usize) < w {
                src[i as usize]
            } else if clamp {
                src[i.clamp(0, w as isize - 1) as usize]
            } else {
                [0.0; 4]
            }
        };
        let mut sum = [0.0f32; 4];
        for i in -(r as isize)..=(r as isize) {
            sum = add4(sum, get(i));
        }
        for x in 0..w {
            row[x] = scale4(sum, norm);
            let out = get(x as isize - r as isize);
            let inn = get(x as isize + r as isize + 1);
            for c in 0..4 {
                sum[c] += inn[c] - out[c];
            }
        }
    });
}

/// Box sizes whose three passes approximate a Gaussian of `sigma`.
fn gauss_boxes(sigma: f32) -> [usize; 3] {
    let n = 3.0;
    let w_ideal = (12.0 * sigma * sigma / n + 1.0).sqrt();
    let mut wl = w_ideal.floor() as i32;
    if wl % 2 == 0 {
        wl -= 1;
    }
    let wu = wl + 2;
    let m_ideal = (12.0 * sigma * sigma - n * (wl * wl) as f32 - 4.0 * n * wl as f32 - 3.0 * n) / (-4.0 * wl as f32 - 4.0);
    let m = m_ideal.round() as i32;
    let mut out = [0usize; 3];
    for (i, o) in out.iter_mut().enumerate() {
        let size = if (i as i32) < m { wl } else { wu };
        *o = ((size - 1) / 2).max(0) as usize;
    }
    out
}

/// Gaussian-like blur with separate horizontal/vertical radii (in pixels, ≈ 2σ).
/// `clamp` repeats edge pixels; otherwise the outside is transparent.
pub fn blur(img: &mut Image, rx: f32, ry: f32, clamp: bool) {
    if rx >= 0.5 {
        for r in gauss_boxes(rx / 2.0) {
            box_rows(img, r, clamp);
        }
    }
    if ry >= 0.5 {
        let mut t = img.transposed();
        for r in gauss_boxes(ry / 2.0) {
            box_rows(&mut t, r, clamp);
        }
        *img = t.transposed();
    }
}

/// Box blur (a single box pass each way).
pub fn box_blur(img: &mut Image, r: usize, clamp: bool) {
    box_rows(img, r, clamp);
    let mut t = img.transposed();
    box_rows(&mut t, r, clamp);
    *img = t.transposed();
}

/// Blend modes as in `halos_core::BlendMode`, by index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blend {
    Normal,
    Add,
    Multiply,
    Screen,
    Overlay,
    SoftLight,
    Darken,
    Lighten,
    Difference,
}

#[inline]
fn blend_channel(mode: Blend, b: f32, s: f32) -> f32 {
    match mode {
        Blend::Normal => s,
        Blend::Add => (b + s).min(1.0),
        Blend::Multiply => b * s,
        Blend::Screen => b + s - b * s,
        Blend::Overlay => {
            if b < 0.5 {
                2.0 * b * s
            } else {
                1.0 - 2.0 * (1.0 - b) * (1.0 - s)
            }
        }
        Blend::SoftLight => {
            if s < 0.5 {
                b - (1.0 - 2.0 * s) * b * (1.0 - b)
            } else {
                let d = if b < 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
                b + (2.0 * s - 1.0) * (d - b)
            }
        }
        Blend::Darken => b.min(s),
        Blend::Lighten => b.max(s),
        Blend::Difference => (b - s).abs(),
    }
}

/// Composites `src` over `dst` (same size) with a blend mode.
pub fn composite(dst: &mut Image, src: &Image, mode: Blend) {
    debug_assert_eq!((dst.w, dst.h), (src.w, src.h));
    let w = dst.w.max(1);
    dst.px.par_chunks_mut(w).zip(src.px.par_chunks(w)).for_each(|(d, s)| {
        for (dp, sp) in d.iter_mut().zip(s) {
            let sa = sp[3];
            if sa <= 0.0 {
                continue;
            }
            if mode == Blend::Normal {
                let k = 1.0 - sa;
                *dp = [sp[0] + dp[0] * k, sp[1] + dp[1] * k, sp[2] + dp[2] * k, sa + dp[3] * k];
                continue;
            }
            let da = dp[3];
            let inv_sa = 1.0 / sa;
            let inv_da = if da > 1e-6 { 1.0 / da } else { 0.0 };
            let mut out = [0.0; 4];
            for c in 0..3 {
                let (s, b) = (sp[c] * inv_sa, dp[c] * inv_da);
                let mixed = blend_channel(mode, b, s);
                // Porter-Duff "over" with the blended color where both are present.
                out[c] = sa * (1.0 - da) * s + sa * da * mixed + (1.0 - sa) * da * b;
            }
            out[3] = sa + da * (1.0 - sa);
            *dp = out;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgba8_round_trip() {
        let data = [255, 128, 0, 255, 10, 20, 30, 128];
        let img = Image::from_rgba8(2, 1, &data);
        let back = img.to_rgba8();
        for (a, b) in data.iter().zip(back.iter()) {
            assert!((*a as i32 - *b as i32).abs() <= 1, "{data:?} vs {back:?}");
        }
    }

    #[test]
    fn blur_keeps_flat_image_flat() {
        let mut img = Image::filled(40, 30, [0.5, 0.25, 0.125, 1.0]);
        blur(&mut img, 9.0, 9.0, true);
        for p in &img.px {
            assert!((p[0] - 0.5).abs() < 1e-4 && (p[3] - 1.0).abs() < 1e-4);
        }
    }

    #[test]
    fn normal_over_opaque() {
        let mut d = Image::filled(1, 1, [0.0, 0.0, 1.0, 1.0]);
        let s = Image::filled(1, 1, [0.5, 0.0, 0.0, 0.5]);
        composite(&mut d, &s, Blend::Normal);
        assert_eq!(d.px[0], [0.5, 0.0, 0.5, 1.0]);
        let mut d2 = Image::filled(1, 1, [0.5, 0.5, 0.5, 1.0]);
        composite(&mut d2, &Image::filled(1, 1, [1.0, 0.5, 0.0, 1.0]), Blend::Multiply);
        assert_eq!(d2.px[0], [0.5, 0.25, 0.0, 1.0]);
    }
}
