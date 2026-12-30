//! Adjustments of a drawing (color, blur, noise…), for the app's Adjustments menu and
//! the `adjust_drawing` tool. They use the same effects as video clips. The ones that
//! change each pixel by itself also work as adjustment layers ([`Adjustment::is_layer`]).

use crate::paint::{Flat, PaintLimit, Raster};
use crate::pixel::{from_hsl, to_hsl};
use halos_effects::{Ctx, Image, Kind, ParamSpec};

/// One adjustment and its settings.
#[derive(Debug, Clone, Copy)]
pub struct Adjustment {
    pub id: &'static str,
    pub name: &'static str,
    pub params: &'static [ParamSpec],
    /// Which part of the menu it's in.
    pub group: &'static str,
    /// Changes each pixel by itself (so only what's drawn has to be worked through).
    local: bool,
}

const fn num(name: &'static str, min: f32, max: f32, default: f32, unit: &'static str) -> ParamSpec {
    ParamSpec { name, min, max, default, unit, kind: Kind::Number }
}

const LIGHT: &[ParamSpec] = &[
    num("Exposure", -100.0, 100.0, 0.0, ""),
    num("Contrast", -100.0, 100.0, 0.0, ""),
    num("Highlights", -100.0, 100.0, 0.0, ""),
    num("Shadows", -100.0, 100.0, 0.0, ""),
    num("Whites", -100.0, 100.0, 0.0, ""),
    num("Blacks", -100.0, 100.0, 0.0, ""),
];
const VIVID: &[ParamSpec] = &[num("Vibrance", -100.0, 100.0, 0.0, ""), num("Saturation", -100.0, 100.0, 0.0, "")];
const HSB: &[ParamSpec] = &[num("Hue", -180.0, 180.0, 0.0, "°"), num("Saturation", -100.0, 100.0, 0.0, "%"), num("Brightness", -100.0, 100.0, 0.0, "%")];
const BALANCE: &[ParamSpec] = &[
    num("Cyan – Red", -100.0, 100.0, 0.0, ""),
    num("Magenta – Green", -100.0, 100.0, 0.0, ""),
    num("Yellow – Blue", -100.0, 100.0, 0.0, ""),
    ParamSpec { name: "Tones", min: 0.0, max: 2.0, default: 1.0, unit: "", kind: Kind::Choice(&["Shadows", "Midtones", "Highlights"]) },
];
const GRADIENT: &[ParamSpec] = &[
    ParamSpec { name: "Gradient", min: 0.0, max: 7.0, default: 0.0, unit: "", kind: Kind::Choice(&["Sunset", "Ocean", "Fire", "Forest", "Neon", "Sepia", "Night", "Gray"]) },
    num("Amount", 0.0, 100.0, 100.0, "%"),
];
const BLUR: &[ParamSpec] = &[num("Amount", 0.0, 300.0, 15.0, "px")];
const fn color(name: &'static str, channel: u8) -> ParamSpec {
    ParamSpec { name, min: 0.0, max: 255.0, default: 0.0, unit: "", kind: Kind::Color(channel) }
}
const OUTLINE: &[ParamSpec] = &[num("Size", 1.0, 64.0, 1.0, "px"), color("Red", 0), color("Green", 1), color("Blue", 2), ParamSpec { name: "Corners", min: 0.0, max: 1.0, default: 0.0, unit: "", kind: Kind::Toggle }];
const REDUCE: &[ParamSpec] = &[num("Colors", 2.0, 64.0, 16.0, ""), ParamSpec { name: "Dither", min: 0.0, max: 1.0, default: 0.0, unit: "", kind: Kind::Toggle }];
const LINEART: &[ParamSpec] = &[num("White", 0.0, 100.0, 90.0, "%"), num("Black", 0.0, 100.0, 10.0, "%")];

/// The gradients of Gradient Map, from dark to light.
const GRADIENTS: [&[[u8; 3]]; 8] = [
    &[[43, 16, 85], [178, 52, 116], [250, 128, 92], [255, 226, 158]],
    &[[4, 20, 48], [16, 86, 132], [70, 178, 188], [226, 250, 240]],
    &[[20, 4, 4], [150, 20, 10], [246, 126, 20], [255, 244, 170]],
    &[[14, 28, 22], [40, 88, 56], [140, 166, 78], [240, 238, 190]],
    &[[14, 8, 44], [110, 20, 200], [255, 40, 160], [90, 250, 250]],
    &[[34, 20, 12], [112, 74, 44], [196, 158, 112], [250, 238, 214]],
    &[[4, 6, 18], [28, 36, 82], [92, 108, 168], [214, 222, 246]],
    &[[0, 0, 0], [255, 255, 255]],
];

/// Every adjustment, in menu order.
pub fn all() -> &'static [Adjustment] {
    static LIST: std::sync::LazyLock<Vec<Adjustment>> = std::sync::LazyLock::new(|| {
        let own = |id, name, params, group, local| Adjustment { id, name, params, group, local };
        let fx = |id: &'static str, group, local| {
            let e = halos_effects::effect(id).expect("in the catalog");
            Adjustment { id: e.id, name: e.name, params: e.params, group, local }
        };
        vec![
            own("light", "Light", LIGHT, "Color", true),
            own("vibrance", "Vibrance", VIVID, "Color", true),
            own("hsb", "Hue, Saturation, Brightness", HSB, "Color", true),
            own("color_balance", "Color Balance", BALANCE, "Color", true),
            fx("curves", "Color", true),
            fx("levels", "Color", true),
            fx("brightness_contrast", "Color", true),
            fx("temperature_tint", "Color", true),
            own("gradient_map", "Gradient Map", GRADIENT, "Color", true),
            fx("black_white", "Color", true),
            fx("invert", "Color", true),
            own("reduce_colors", "Fewer Colors", REDUCE, "Color", true),
            own("line_art", "Lift Line Art", LINEART, "Color", true),
            own("gaussian_blur", "Gaussian Blur", BLUR, "Blur", false),
            fx("directional_blur", "Blur", false),
            fx("radial_blur", "Blur", false),
            fx("spin_blur", "Blur", false),
            fx("sharpen", "Blur", false),
            fx("film_grain", "Style", false),
            fx("glow", "Style", false),
            fx("chromatic_aberration", "Style", false),
            fx("pixelate", "Style", false),
            fx("posterize", "Style", true),
            own("outline", "Outline", OUTLINE, "Style", false),
            fx("drop_shadow", "Style", false),
            fx("wave", "Style", false),
        ]
    });
    &LIST
}

/// The adjustment called `s` (its id or name).
pub fn find(s: &str) -> Option<&'static Adjustment> {
    let k = s.trim();
    all().iter().find(|a| a.id.eq_ignore_ascii_case(&k.replace([' ', '-'], "_")) || a.name.eq_ignore_ascii_case(k))
}

impl Adjustment {
    pub fn defaults(&self) -> Vec<f32> {
        self.params.iter().map(|p| p.default).collect()
    }

    /// It can be a layer that changes what's under it: it goes by each pixel's color
    /// alone and leaves how see-through it is.
    pub fn is_layer(&self) -> bool {
        self.local && !matches!(self.id, "line_art" | "reduce_colors")
    }

    /// What a new adjustment layer starts with: no change, where there is such a setting.
    pub fn layer_defaults(&self) -> Vec<f32> {
        if self.id == "temperature_tint" { vec![0.0; self.params.len()] } else { self.defaults() }
    }

    /// `values` made to fit: missing ones are the default, and none is out of range.
    pub fn fitted(&self, values: &[f32]) -> Vec<f32> {
        self.params.iter().enumerate().map(|(i, p)| values.get(i).copied().filter(|v| v.is_finite()).unwrap_or(p.default).clamp(p.min, p.max)).collect()
    }

    /// `r` (a layer of a `w`×`h` canvas) adjusted, where `limit` allows.
    pub fn run(&self, r: &Raster, w: u32, h: u32, values: &[f32], limit: Option<&PaintLimit>) -> Raster {
        let Some(b) = r.bounds() else { return r.clone() };
        let rect = if self.local { [b[0] as i32, b[1] as i32, b[2] as i32, b[3] as i32] } else { [0, 0, w as i32, h as i32] };
        let v = self.fitted(values);
        // These two work on whole pixels.
        let exact = match self.id {
            "outline" => Some(crate::pixel::outlined(r, w, h, v[0].round() as u32, [v[1] as u8, v[2] as u8, v[3] as u8, 255], v[4] > 0.5)),
            "reduce_colors" => Some(crate::pixel::reduced(r, v[0].round() as usize, v[1] > 0.5)),
            _ => None,
        };
        if let Some(mut out) = exact {
            if let Some(l) = limit {
                crate::paint::limit_change(r, &mut out, l);
            }
            out.prune();
            return out;
        }
        let mut flat = Flat::of(r, rect);
        let (iw, ih) = ((rect[2] - rect[0]) as usize, (rect[3] - rect[1]) as usize);
        let mut img = Image::new(iw, ih);
        for (d, s) in img.px.iter_mut().zip(flat.px.chunks_exact(4)) {
            *d = std::array::from_fn(|k| s[k] as f32 / 255.0);
        }
        self.work(&mut img, &v);
        for (d, s) in flat.px.chunks_exact_mut(4).zip(&img.px) {
            let a = s[3].clamp(0.0, 1.0);
            for k in 0..3 {
                d[k] = (s[k].clamp(0.0, a) * 255.0).round() as u8;
            }
            d[3] = (a * 255.0).round() as u8;
        }
        let mut out = r.clone();
        out.put_flat(&flat);
        if let Some(l) = limit {
            crate::paint::limit_change(r, &mut out, l);
        }
        out.prune();
        out
    }

    /// Changes `img` (premultiplied, 0..1) with the settings `v` (see [`Adjustment::fitted`]).
    pub fn work(&self, img: &mut Image, v: &[f32]) {
        match self.id {
            "light" => {
                let k = Light::new(v);
                img.map_rgb(|c| k.apply(c));
            }
            "vibrance" => halos_effects::apply("saturation_vibrance", img, &[100.0 + v[1], v[0]], &CX),
            "hsb" => {
                let (turn, sat, bright) = (v[0] / 360.0, v[1] / 100.0, v[2] / 100.0);
                img.map_rgb(|c| {
                    let (mut hue, mut s, mut l) = to_hsl(c);
                    hue = (hue + turn).rem_euclid(1.0);
                    s = (s * (1.0 + sat)).clamp(0.0, 1.0);
                    l = if bright < 0.0 { l * (1.0 + bright) } else { l + (1.0 - l) * bright };
                    from_hsl(hue, s, l)
                });
            }
            "color_balance" => img.map_rgb(|c| {
                let l = 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
                let k = match v[3].round() as i32 {
                    0 => (1.0 - l * 1.6).clamp(0.0, 1.0),
                    2 => (l * 1.6 - 0.6).clamp(0.0, 1.0),
                    _ => 1.0 - (l * 2.0 - 1.0).powi(2),
                };
                std::array::from_fn(|i| (c[i] + v[i] / 100.0 * 0.5 * k).clamp(0.0, 1.0))
            }),
            "gradient_map" => {
                let g = GRADIENTS[(v[0].round() as usize).min(GRADIENTS.len() - 1)];
                let k = v[1] / 100.0;
                img.map_rgb(|c| {
                    let l = (0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]).clamp(0.0, 1.0) * (g.len() - 1) as f32;
                    let i = (l as usize).min(g.len() - 2);
                    let t = l - i as f32;
                    std::array::from_fn(|n| {
                        let m = (g[i][n] as f32 * (1.0 - t) + g[i + 1][n] as f32 * t) / 255.0;
                        c[n] + (m - c[n]) * k
                    })
                });
            }
            "line_art" => {
                // Paper turns clear, lines stay: a scan or photo of a drawing becomes ink.
                let (white, black) = (v[0] / 100.0, v[1] / 100.0);
                img.for_each_mut(|_, _, p| {
                    if p[3] > 0.0 {
                        let l = (0.3 * p[0] + 0.59 * p[1] + 0.11 * p[2]) / p[3];
                        let k = ((white - l) / (white - black).max(0.01)).clamp(0.0, 1.0);
                        *p = p.map(|c| c * k);
                        // The line's own color, without the paper mixed in.
                        if k > 0.0 {
                            for c in 0..3 {
                                p[c] = ((p[c] / k - (1.0 - k) * p[3] / k) / k).clamp(0.0, 1.0) * k;
                            }
                        }
                    }
                });
            }
            "gaussian_blur" => halos_effects::apply("gaussian_blur", img, &[v[0], 0.0, 0.0], &CX),
            id => halos_effects::apply(id, img, v, &CX),
        }
    }
}

/// The Light adjustment: brightness by tone, keeping each color's hue.
struct Light {
    gain: f32,
    contrast: f32,
    highlights: f32,
    shadows: f32,
    whites: f32,
    blacks: f32,
}

impl Light {
    fn new(v: &[f32]) -> Light {
        let k = |i: usize| v[i] / 100.0;
        Light { gain: 2f32.powf(k(0) * 2.0), contrast: k(1), highlights: k(2), shadows: k(3), whites: k(4), blacks: k(5) }
    }

    /// The new brightness of a pixel as bright as `l`. It never turns two tones around.
    fn tone(&self, l: f32) -> f32 {
        let step = |a: f32, b: f32, x: f32| {
            let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        // Brighter pictures roll off toward white instead of clipping.
        let mut l = if self.gain > 1.0 { let x = l * self.gain; x / (1.0 + x * (1.0 - 1.0 / self.gain)) } else { l * self.gain };
        let dark = 1.0 - step(0.0, 0.65, l);
        l = if self.shadows > 0.0 { l + self.shadows * dark * 0.6 * (l.max(0.0).sqrt() - l) } else { l * (1.0 + self.shadows * dark * 0.6) };
        let bright = step(0.35, 1.0, l);
        l += self.highlights * bright * if self.highlights > 0.0 { 0.7 * (1.0 - l) } else { 0.35 * l };
        // The ends of the scale, moved in or out.
        let (lo, hi) = (-self.blacks * 0.2, 1.0 - self.whites * 0.25);
        l = (l - lo) / (hi - lo).max(0.05);
        if self.contrast > 0.0 {
            let s = l.clamp(0.0, 1.0);
            l += self.contrast * 0.8 * (step(0.0, 1.0, s) - s);
        } else {
            l = 0.5 + (l - 0.5) * (1.0 + self.contrast * 0.7);
        }
        l.clamp(0.0, 1.0)
    }

    fn apply(&self, c: [f32; 3]) -> [f32; 3] {
        let l = 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
        let to = self.tone(l);
        if l < 1e-4 {
            return [to; 3];
        }
        // Scaled, colors keep their strength; what would go past white moves toward it.
        let k = to / l;
        let scaled = c.map(|v| v * k);
        let top = scaled[0].max(scaled[1]).max(scaled[2]);
        if top <= 1.0 {
            // Lifted blacks have no color of their own: part of the lift is plain gray.
            let gray = ((k - 1.0) * (0.15 - l)).clamp(0.0, 1.0);
            return scaled.map(|v| v + (to - v) * gray);
        }
        let f = if top - to > 1e-4 { (1.0 - to) / (top - to) } else { 0.0 };
        scaled.map(|v| to + (v - to) * f)
    }
}

/// Levels that use the whole range from black to white for `r`, with its middle a little
/// closer to the middle: the Auto button. `None` when it's fine as it is (or empty).
pub fn auto(r: &Raster) -> Option<(&'static Adjustment, Vec<f32>)> {
    let mut count = [0u64; 256];
    for (_, t) in r.tiles() {
        for p in t.px().chunks_exact(4).step_by(3).filter(|p| p[3] > 127) {
            let a = p[3] as f32;
            let l = (0.3 * p[0] as f32 + 0.59 * p[1] as f32 + 0.11 * p[2] as f32) / a * 255.0;
            count[(l.round() as usize).min(255)] += 1;
        }
    }
    let all: u64 = count.iter().sum();
    if all == 0 {
        return None;
    }
    let at = |share: f64| {
        let mut n = 0;
        count.iter().position(|c| {
            n += c;
            n as f64 >= all as f64 * share
        })
    };
    let (lo, mid, hi) = (at(0.004)? as f32, at(0.5)? as f32, at(0.996)? as f32);
    if hi - lo < 8.0 {
        return None;
    }
    // Halfway to a middle gray, and never by much.
    let m = ((mid - lo) / (hi - lo)).clamp(0.02, 0.98);
    let gamma = (1.0 + (m.ln() / 0.46f32.ln() - 1.0) * 0.5).clamp(0.7, 1.6);
    (lo > 2.0 || hi < 253.0 || (gamma - 1.0).abs() > 0.04).then(|| (find("levels").expect("in the list"), vec![lo, hi, (gamma * 100.0).round() / 100.0, 0.0, 255.0]))
}

const CX: Ctx<'static> = Ctx { scale: 1.0, frame: 0, seconds: 0.0, text: "" };

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_moves_the_tones_it_names_and_keeps_their_order() {
        let a = find("light").unwrap();
        let tone = |v: [f32; 6], l: f32| Light::new(&v).tone(l);
        for i in 0..6 {
            for s in [-100.0, -40.0, 40.0, 100.0] {
                let mut v = [0.0; 6];
                v[i] = s;
                let t: Vec<f32> = (0..=100).map(|k| tone(v, k as f32 / 100.0)).collect();
                assert!(t.windows(2).all(|w| w[1] >= w[0] - 1e-4), "{} {s}", a.params[i].name);
            }
        }
        // Shadows open the darks and leave the brights; highlights the other way around.
        assert!(tone([0.0, 0.0, 0.0, 100.0, 0.0, 0.0], 0.1) > 0.18 && (tone([0.0, 0.0, 0.0, 100.0, 0.0, 0.0], 0.9) - 0.9).abs() < 0.01);
        assert!(tone([0.0, 0.0, -100.0, 0.0, 0.0, 0.0], 0.95) < 0.7 && (tone([0.0, 0.0, -100.0, 0.0, 0.0, 0.0], 0.2) - 0.2).abs() < 0.01);
        let p = a.run(&block([200, 60, 60, 255]), 120, 100, &[60.0, 0.0, 0.0, 0.0, 0.0, 0.0], None).pixel(40, 40);
        assert!(p[0] > 230 && p[0] > p[1] + 50 && p[1] > 60, "brighter, still red: {p:?}");
        // Auto stretches a flat picture and leaves a good one.
        let mut dull = Raster::default();
        for i in 0..100 {
            dull.put_pixel(i, 0, [80 + i as u8 / 2, 80 + i as u8 / 2, 80 + i as u8 / 2, 255]);
        }
        let (l, v) = auto(&dull).unwrap();
        assert!(l.id == "levels" && v[0] >= 78.0 && v[1] <= 131.0, "{v:?}");
        let out = l.run(&dull, 120, 100, &v, None);
        assert!(out.pixel(0, 0)[0] < 5 && out.pixel(99, 0)[0] > 250 && auto(&out).is_none_or(|a| (a.1[2] - 1.0).abs() < 0.2));
    }

    fn block(c: [u8; 4]) -> Raster {
        let px: Vec<u8> = (0..40 * 40).flat_map(|_| c).collect();
        Raster::from_rgba(40, 40, &px, 30, 30)
    }

    #[test]
    fn defaults_and_limits() {
        for a in all() {
            let out = a.run(&block([200, 60, 60, 255]), 120, 100, &a.defaults(), None);
            assert!(!out.is_empty(), "{} leaves something", a.id);
            assert!(find(a.name).is_some_and(|b| b.id == a.id) && find(a.id).is_some());
        }
        for id in ["light", "vibrance", "hsb", "color_balance", "curves", "levels"] {
            let a = find(id).unwrap();
            let p = a.run(&block([200, 60, 60, 255]), 120, 100, &a.defaults(), None).pixel(40, 40);
            assert!([200u8, 60, 60, 255].iter().zip(p).all(|(a, b)| (*a as i32 - b as i32).abs() <= 1), "{id} starts with no change: {p:?}");
        }
    }

    #[test]
    fn colors_change_as_asked() {
        let red = block([220, 40, 40, 255]);
        let p = find("hsb").unwrap().run(&red, 120, 100, &[120.0, 0.0, 0.0], None).pixel(40, 40);
        assert!(p[1] > 200 && p[0] < 60, "red turned to green: {p:?}");
        let sel = std::sync::Arc::new(crate::Selection::rect(120, 100, [30.0, 30.0, 10.0, 40.0]));
        let l = PaintLimit { select: Some(sel), ..Default::default() };
        let out = find("invert").unwrap().run(&red, 120, 100, &[100.0], Some(&l));
        assert_eq!((out.pixel(32, 40), out.pixel(50, 40)), ([35, 215, 215, 255], [220, 40, 40, 255]));
        let soft = find("gaussian_blur").unwrap().run(&red, 120, 100, &[20.0], None);
        assert!(soft.pixel(27, 50)[3] > 0 && soft.pixel(31, 50)[3] < 255);

        // Black lines on white paper: only the lines are left.
        let mut scan = block([255, 255, 255, 255]);
        for x in 30..70 {
            scan.put_pixel(x, 50, [0, 0, 0, 255]);
        }
        let ink = find("line_art").unwrap().run(&scan, 120, 100, &[90.0, 10.0], None);
        assert_eq!((ink.pixel(40, 40)[3], ink.pixel(40, 50)), (0, [0, 0, 0, 255]));
    }
}
