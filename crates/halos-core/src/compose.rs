//! Putting drawing layers together: layer blend modes, flattening, merging and the color
//! picked up at a point. The canvas, thumbnails, snapshots and exports all blend with
//! [`LayerBlend::mix`], so they match.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::adjust::Adjustment;
use crate::backdrop::Backdrop;
use crate::paint::{Raster, TILE};

/// How a drawing layer mixes with what's under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerBlend {
    #[default]
    Normal,
    Multiply,
    Darken,
    ColorBurn,
    LinearBurn,
    DarkerColor,
    Lighten,
    Screen,
    ColorDodge,
    Add,
    LighterColor,
    Overlay,
    SoftLight,
    HardLight,
    VividLight,
    LinearLight,
    PinLight,
    HardMix,
    Difference,
    Exclusion,
    Subtract,
    Divide,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl LayerBlend {
    pub const ALL: [LayerBlend; 26] = {
        use LayerBlend::*;
        [
            Normal, Multiply, Darken, ColorBurn, LinearBurn, DarkerColor, Lighten, Screen, ColorDodge, Add, LighterColor, Overlay, SoftLight, HardLight, VividLight, LinearLight, PinLight, HardMix, Difference, Exclusion, Subtract, Divide, Hue, Saturation, Color,
            Luminosity,
        ]
    };

    /// Where the list of modes is divided: normal, darker, lighter, contrast, difference, color.
    pub const GROUPS: [(&'static str, std::ops::Range<usize>); 6] = [("Normal", 0..1), ("Darken", 1..6), ("Lighten", 6..11), ("Contrast", 11..18), ("Difference", 18..22), ("Color", 22..26)];

    pub fn name(self) -> &'static str {
        use LayerBlend::*;
        match self {
            Normal => "normal",
            Multiply => "multiply",
            Darken => "darken",
            ColorBurn => "color_burn",
            LinearBurn => "linear_burn",
            DarkerColor => "darker_color",
            Lighten => "lighten",
            Screen => "screen",
            ColorDodge => "color_dodge",
            Add => "add",
            LighterColor => "lighter_color",
            Overlay => "overlay",
            SoftLight => "soft_light",
            HardLight => "hard_light",
            VividLight => "vivid_light",
            LinearLight => "linear_light",
            PinLight => "pin_light",
            HardMix => "hard_mix",
            Difference => "difference",
            Exclusion => "exclusion",
            Subtract => "subtract",
            Divide => "divide",
            Hue => "hue",
            Saturation => "saturation",
            Color => "color",
            Luminosity => "luminosity",
        }
    }

    pub fn label(self) -> String {
        self.name().split('_').map(|w| w[..1].to_uppercase() + &w[1..]).collect::<Vec<_>>().join(" ")
    }

    pub fn parse(s: &str) -> Option<LayerBlend> {
        let s = s.trim().replace([' ', '-'], "_");
        LayerBlend::ALL.into_iter().find(|b| b.name().eq_ignore_ascii_case(&s))
    }

    /// The four letters Photoshop files name it with.
    pub fn psd_key(self) -> &'static [u8; 4] {
        use LayerBlend::*;
        match self {
            Normal => b"norm",
            Multiply => b"mul ",
            Darken => b"dark",
            ColorBurn => b"idiv",
            LinearBurn => b"lbrn",
            DarkerColor => b"dkCl",
            Lighten => b"lite",
            Screen => b"scrn",
            ColorDodge => b"div ",
            Add => b"lddg",
            LighterColor => b"lgCl",
            Overlay => b"over",
            SoftLight => b"sLit",
            HardLight => b"hLit",
            VividLight => b"vLit",
            LinearLight => b"lLit",
            PinLight => b"pLit",
            HardMix => b"hMix",
            Difference => b"diff",
            Exclusion => b"smud",
            Subtract => b"fsub",
            Divide => b"fdiv",
            Hue => b"hue ",
            Saturation => b"sat ",
            Color => b"colr",
            Luminosity => b"lum ",
        }
    }

    fn channel(self, b: f32, s: f32) -> f32 {
        use LayerBlend::*;
        let burn = |b: f32, s: f32| if b >= 1.0 { 1.0 } else if s <= 0.0 { 0.0 } else { 1.0 - ((1.0 - b) / s).min(1.0) };
        let dodge = |b: f32, s: f32| if b <= 0.0 { 0.0 } else if s >= 1.0 { 1.0 } else { (b / (1.0 - s)).min(1.0) };
        let hard = |b: f32, s: f32| if s < 0.5 { 2.0 * b * s } else { 1.0 - 2.0 * (1.0 - b) * (1.0 - s) };
        match self {
            Multiply => b * s,
            Darken => b.min(s),
            ColorBurn => burn(b, s),
            LinearBurn => (b + s - 1.0).max(0.0),
            Lighten => b.max(s),
            Screen => b + s - b * s,
            ColorDodge => dodge(b, s),
            Add => (b + s).min(1.0),
            Overlay => hard(s, b),
            SoftLight => {
                if s < 0.5 {
                    b - (1.0 - 2.0 * s) * b * (1.0 - b)
                } else {
                    let d = if b < 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
                    b + (2.0 * s - 1.0) * (d - b)
                }
            }
            HardLight => hard(b, s),
            VividLight => {
                if s < 0.5 {
                    burn(b, 2.0 * s)
                } else {
                    dodge(b, 2.0 * s - 1.0)
                }
            }
            LinearLight => (b + 2.0 * s - 1.0).clamp(0.0, 1.0),
            PinLight => {
                if s < 0.5 {
                    b.min(2.0 * s)
                } else {
                    b.max(2.0 * s - 1.0)
                }
            }
            HardMix => {
                if b + s >= 1.0 {
                    1.0
                } else {
                    0.0
                }
            }
            Difference => (b - s).abs(),
            Exclusion => b + s - 2.0 * b * s,
            Subtract => (b - s).max(0.0),
            Divide => {
                if s <= 0.0 {
                    1.0
                } else {
                    (b / s).min(1.0)
                }
            }
            _ => s,
        }
    }

    /// Color `s` laid on `b` (both plain colors, 0..1).
    pub fn mix(self, b: [f32; 3], s: [f32; 3]) -> [f32; 3] {
        use LayerBlend::*;
        match self {
            Normal => s,
            DarkerColor => if lum(s) < lum(b) { s } else { b },
            LighterColor => if lum(s) > lum(b) { s } else { b },
            Hue => set_lum(set_sat(s, sat(b)), lum(b)),
            Saturation => set_lum(set_sat(b, sat(s)), lum(b)),
            Color => set_lum(s, lum(b)),
            Luminosity => set_lum(b, lum(s)),
            _ => std::array::from_fn(|k| self.channel(b[k], s[k])),
        }
    }
}

fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(c);
    let c = c.map(|v| v + d);
    let (l, n, x) = (lum(c), c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    if n < 0.0 {
        c.map(|v| l + (v - l) * l / (l - n))
    } else if x > 1.0 {
        c.map(|v| l + (v - l) * (1.0 - l) / (x - l))
    } else {
        c
    }
}

fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let (n, x) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    if x - n <= 1e-6 { [0.0; 3] } else { c.map(|v| (v - n) * s / (x - n)) }
}

/// One layer to blend, bottom first in a list.
#[derive(Clone, Copy)]
pub struct Sheet<'a> {
    pub raster: &'a Raster,
    /// 0..1.
    pub opacity: f32,
    pub blend: LayerBlend,
    /// Paints its shape in this one color (onion skin).
    pub tint: Option<[u8; 3]>,
    /// Its mask: how much each pixel is hidden (the mask's alpha; nothing there: shown).
    pub mask: Option<&'a Raster>,
    /// An adjustment layer: changes the colors under it instead of adding its own.
    pub tones: Option<(&'static Adjustment, &'a [f32])>,
    /// An adjustment clipped to the layer below works only over that layer (and its mask).
    pub within: Option<(&'a Raster, Option<&'a Raster>)>,
}

impl<'a> Sheet<'a> {
    pub fn new(raster: &'a Raster, opacity: f32, blend: LayerBlend) -> Self {
        Sheet { raster, opacity, blend, tint: None, mask: None, tones: None, within: None }
    }

    /// Every drawing it's made of.
    pub fn parts(&self) -> impl Iterator<Item = &'a Raster> {
        [Some(self.raster), self.mask, self.within.map(|w| w.0), self.within.and_then(|w| w.1)].into_iter().flatten()
    }
}

/// Lays `s` over pixel `d` (premultiplied, 0..1) keeping see-through where neither
/// paints. `shown` is how much of it isn't hidden (its opacity and mask, 0..1).
#[inline]
fn over(d: &mut [f32; 4], p: &[u8], shown: f32, s: &Sheet) {
    if p[3] == 0 || shown <= 0.0 {
        return;
    }
    let sa = p[3] as f32 / 255.0 * shown;
    let da = d[3];
    let src = match s.tint {
        Some(t) => t.map(|v| v as f32 / 255.0),
        None => [0, 1, 2].map(|k| (p[k] as f32 / p[3] as f32).min(1.0)),
    };
    if s.blend == LayerBlend::Normal || s.tint.is_some() || da <= 1e-6 {
        for k in 0..3 {
            d[k] = src[k] * sa + d[k] * (1.0 - sa);
        }
    } else {
        let mixed = s.blend.mix([d[0] / da, d[1] / da, d[2] / da].map(|v| v.min(1.0)), src);
        for k in 0..3 {
            // Where the layer below has paint the blended color counts, elsewhere its own.
            let c = src[k] * (1.0 - da) + mixed[k] * da;
            d[k] = c * sa + d[k] * (1.0 - sa);
        }
    }
    d[3] = sa + da * (1.0 - sa);
}

/// Lays `sheets` (bottom first) over `buf`, a block of pixels `width` across (premultiplied,
/// 0..1). `px` gives a drawing's pixels for the same block (RGBA8, `None`: nothing there).
fn stack<'a>(buf: &mut Vec<[f32; 4]>, width: usize, sheets: &[Sheet<'a>], px: &dyn Fn(&'a Raster) -> Option<Cow<'a, [u8]>>) {
    let shown = |m: &Option<Cow<[u8]>>, i: usize| m.as_ref().map_or(1.0, |m| 1.0 - m[i * 4 + 3] as f32 / 255.0);
    for s in sheets {
        let mask = s.mask.and_then(px);
        let Some((what, values)) = s.tones else {
            let Some(p) = px(s.raster) else { continue };
            for (i, d) in buf.iter_mut().enumerate() {
                over(d, &p[i * 4..i * 4 + 4], s.opacity * shown(&mask, i), s);
            }
            continue;
        };
        let inside = match s.within {
            None => None,
            Some((r, m)) => match px(r) {
                Some(p) => Some((p, m.and_then(px))),
                None => continue,
            },
        };
        let mut img = halos_effects::Image { w: width, h: buf.len() / width.max(1), px: buf.clone() };
        what.work(&mut img, values);
        for (i, (d, n)) in buf.iter_mut().zip(&img.px).enumerate() {
            let k = s.opacity * shown(&mask, i) * inside.as_ref().map_or(1.0, |(p, m)| p[i * 4 + 3] as f32 / 255.0 * shown(m, i));
            if k <= 0.0 || d[3] <= 1e-6 {
                continue;
            }
            let a = d[3];
            let n = if s.blend == LayerBlend::Normal { [n[0], n[1], n[2]] } else { s.blend.mix([d[0] / a, d[1] / a, d[2] / a].map(|v| v.min(1.0)), [n[0] / a, n[1] / a, n[2] / a].map(|v| v.min(1.0))).map(|v| v * a) };
            for c in 0..3 {
                d[c] += (n[c] - d[c]) * k;
            }
        }
    }
}

/// `sheets` on `paper` at the canvas points `at` (`width` in a row), RGB 0..1. `px` as in
/// [`stack`].
fn on_paper<'a>(paper: &Backdrop, sheets: &[Sheet<'a>], at: &[(i32, i32)], width: usize, (w, h): (u32, u32), px: &dyn Fn(&'a Raster) -> Option<Cow<'a, [u8]>>) -> Vec<[f32; 3]> {
    let under = |&(x, y): &(i32, i32)| paper.at(x, y, w, h).map(|v| v as f32 / 255.0);
    // The checkerboard stands for nothing, so adjustments leave it alone.
    let bare = paper.is_clear() && sheets.iter().any(|s| s.tones.is_some());
    let mut buf: Vec<[f32; 4]> = if bare { vec![[0.0; 4]; at.len()] } else { at.iter().map(under).map(|c| [c[0], c[1], c[2], 1.0]).collect() };
    stack(&mut buf, width, sheets, px);
    buf.iter()
        .zip(at)
        .map(|(d, q)| {
            if d[3] >= 1.0 {
                return [d[0], d[1], d[2]];
            }
            let c = under(q);
            [0, 1, 2].map(|k| d[k] + c[k] * (1.0 - d[3]))
        })
        .collect()
}

/// A drawing's pixels at the canvas points `at`.
fn sampled(r: &Raster, at: &[(i32, i32)]) -> Option<Cow<'static, [u8]>> {
    (!r.is_empty()).then(|| at.iter().flat_map(|q| r.pixel(q.0, q.1)).collect::<Vec<u8>>().into())
}

fn byte(v: f32) -> u8 {
    (v * 255.0).round().clamp(0.0, 255.0) as u8
}

/// The color of `sheets` on `paper` at (x, y) of a `w`×`h` canvas.
pub fn color_at(paper: &Backdrop, sheets: &[Sheet], x: i32, y: i32, w: u32, h: u32) -> [u8; 3] {
    let at = [(x, y)];
    on_paper(paper, sheets, &at, 1, (w, h), &|r| sampled(r, &at))[0].map(byte)
}

/// `sheets` on `paper` at the canvas points `at`, `width` in a row: RGB 0..1.
pub(crate) fn colors_at(paper: &Backdrop, sheets: &[Sheet], at: &[(i32, i32)], width: usize, w: u32, h: u32) -> Vec<[f32; 3]> {
    on_paper(paper, sheets, at, width, (w, h), &|r| sampled(r, at))
}

/// A tile's pixels made half as wide and high, `level` times.
pub fn shrunk(px: &[u8], level: u8) -> Vec<u8> {
    let mut px = px.to_vec();
    let mut size = TILE as usize;
    for _ in 0..level {
        let h = size / 2;
        let mut out = vec![0u8; h * h * 4];
        for y in 0..h {
            for x in 0..h {
                for k in 0..4 {
                    let at = |xx: usize, yy: usize| px[(yy * size + xx) * 4 + k] as u32;
                    out[(y * h + x) * 4 + k] = ((at(2 * x, 2 * y) + at(2 * x + 1, 2 * y) + at(2 * x, 2 * y + 1) + at(2 * x + 1, 2 * y + 1) + 2) / 4) as u8;
                }
            }
        }
        (px, size) = (out, h);
    }
    px
}

/// The tile at `at` with `sheets` (bottom first) on `paper`: opaque RGBA8, `TILE` >> `level`
/// px on each side (the layers are made smaller first, so it costs that much less). Pixels
/// off the `w`×`h` canvas are clear.
pub fn compose_tile(paper: &Backdrop, sheets: &[Sheet], at: (i32, i32), w: u32, h: u32, level: u8) -> Vec<u8> {
    let size = TILE >> level;
    let half = (1 << level) / 2;
    let points: Vec<(i32, i32)> = (0..size * size).map(|i| (at.0 * TILE + ((i % size) << level) + half, at.1 * TILE + ((i / size) << level) + half)).collect();
    let px = on_paper(paper, sheets, &points, size as usize, (w, h), &|r| {
        let t = r.tile(at)?.px();
        Some(if level == 0 { Cow::Borrowed(t) } else { Cow::Owned(shrunk(t, level)) })
    });
    let mut out = vec![0u8; (size * size * 4) as usize];
    for ((o, c), (x, y)) in out.chunks_exact_mut(4).zip(px).zip(points) {
        if x - half < w as i32 && y - half < h as i32 && x >= 0 && y >= 0 {
            (0..3).for_each(|k| o[k] = byte(c[k]));
            o[3] = 255;
        }
    }
    out
}

/// `sheets` (bottom first) as one drawing with nothing behind it.
pub fn merge(sheets: &[Sheet]) -> Raster {
    use rayon::prelude::*;
    let mut keys: Vec<(i32, i32)> = sheets.iter().filter(|s| s.tones.is_none()).flat_map(|s| s.raster.tiles().map(|(at, _)| at)).collect();
    keys.sort_unstable();
    keys.dedup();
    let made: Vec<((i32, i32), Vec<u8>)> = keys
        .into_par_iter()
        .map(|at| {
            let mut buf = vec![[0.0f32; 4]; (TILE * TILE) as usize];
            stack(&mut buf, TILE as usize, sheets, &|r| Some(Cow::Borrowed(r.tile(at)?.px())));
            (at, buf.iter().flat_map(|d| d.map(byte)).collect())
        })
        .collect();
    let mut out = Raster::default();
    for (at, px) in made {
        out.put_tile(at, px);
    }
    out.prune();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dot(c: [u8; 4]) -> Raster {
        let mut r = Raster::default();
        r.put_pixel(1, 1, c);
        r
    }

    #[test]
    fn modes_blend_as_named_and_keep_their_names() {
        let (b, s) = ([0.5, 0.25, 1.0], [0.5, 1.0, 0.2]);
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4);
        assert!(near(LayerBlend::Multiply.mix(b, s), [0.25, 0.25, 0.2]));
        assert!(near(LayerBlend::Screen.mix(b, s), [0.75, 1.0, 1.0]));
        assert!(near(LayerBlend::Add.mix(b, s), [1.0, 1.0, 1.0]));
        // Luminosity keeps the brightness of the top, Color that of the bottom.
        assert!((lum(LayerBlend::Luminosity.mix(b, s)) - lum(s)).abs() < 1e-3);
        assert!((lum(LayerBlend::Color.mix(b, s)) - lum(b)).abs() < 1e-3);
        for m in LayerBlend::ALL {
            assert_eq!(LayerBlend::parse(&m.label()), Some(m));
            let c = m.mix(b, s);
            assert!(c.iter().all(|v| (-1e-3..=1.001).contains(v)), "{m:?} stays in range: {c:?}");
        }
        assert_eq!(LayerBlend::GROUPS.iter().map(|g| g.1.len()).sum::<usize>(), LayerBlend::ALL.len());
    }

    #[test]
    fn merging_looks_the_same_as_the_layers_did() {
        let (lo, hi) = (dot([200, 100, 0, 255]), dot([0, 64, 64, 128]));
        for m in LayerBlend::ALL {
            let sheets = [Sheet::new(&lo, 1.0, LayerBlend::Normal), Sheet::new(&hi, 0.5, m)];
            let paper = Backdrop::color([250, 249, 245]);
            let apart = compose_tile(&paper, &sheets, (0, 0), 64, 64, 0);
            let one = merge(&sheets);
            let together = compose_tile(&paper, &[Sheet::new(&one, 1.0, LayerBlend::Normal)], (0, 0), 64, 64, 0);
            assert!(apart.iter().zip(&together).all(|(a, b)| a.abs_diff(*b) <= 1), "{m:?}");
        }
    }

    #[test]
    fn masks_hide_and_adjustments_change_only_what_is_under_them() {
        let (red, blue) = (dot([200, 0, 0, 255]), dot([0, 0, 200, 255]));
        let paper = Backdrop::color([100, 100, 100]);
        let seen = |s: &[Sheet]| color_at(&paper, s, 1, 1, 64, 64);
        let (hidden, part) = (dot([0, 0, 0, 255]), dot([0, 0, 0, 51]));
        let lay = |r, mask| Sheet { mask, ..Sheet::new(r, 1.0, LayerBlend::Normal) };
        assert_eq!(seen(&[lay(&red, None), lay(&blue, Some(&hidden))]), [200, 0, 0]);
        assert_eq!(seen(&[lay(&red, None), lay(&blue, Some(&part))]), [40, 0, 160]);
        let (none, invert) = (Raster::default(), crate::adjust::find("invert").unwrap());
        let adjust = Sheet { tones: Some((invert, &[100.0])), ..Sheet::new(&none, 1.0, LayerBlend::Normal) };
        assert_eq!(seen(&[lay(&red, None), adjust]), [55, 255, 255]);
        assert_eq!(seen(&[adjust, lay(&red, None)]), [200, 0, 0], "not what's above it");
        assert_eq!(seen(&[adjust]), [155, 155, 155], "the background too");
        assert_eq!(seen(&[Sheet { opacity: 0.5, ..adjust }]), [128, 128, 128]);
        assert_eq!(seen(&[Sheet { within: Some((&none, None)), ..adjust }]), [100, 100, 100], "clipped to nothing");
        // Nothing stays nothing: the checkerboard isn't inverted, and merging adds no paint.
        let clear = Backdrop::new(&crate::backdrop::Background::Clear, None);
        assert_eq!(color_at(&clear, &[adjust], 1, 1, 64, 64), clear.at(1, 1, 64, 64));
        let one = merge(&[lay(&red, None), adjust]);
        assert_eq!((one.pixel(1, 1), one.pixel(2, 2)), ([55, 255, 255, 255], [0; 4]));
        // Smaller tiles look the same.
        let big = Raster::from_rgba(128, 128, &[90, 160, 30, 255].repeat(128 * 128), 0, 0);
        let t = compose_tile(&paper, &[lay(&big, None), adjust], (0, 0), 128, 128, 2);
        assert_eq!((t.len(), &t[..4]), (32 * 32 * 4, &[165u8, 95, 225, 255][..]));
    }
}
