//! The user's brush library: favorite brushes and brushes they made, shared by every
//! project. Saved to `%APPDATA%\Halos\brushes.ron`.
//!
//! A brush of their own starts from a built-in brush (its texture: grain, bristles,
//! grunge…) with its own settings, and can have a tip image: a picture stamped along the
//! stroke instead of a round dab (dark on light, or with transparency).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::BrushKind;

/// Largest side of a tip image, px (bigger pictures are scaled down).
pub const TIP_MAX: u32 = 128;
/// Most brushes of their own a library keeps.
pub const MAX_CUSTOM: usize = 200;

/// A brush tip picture: how much paint (0-255) each pixel of a square puts down.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrushTip {
    pub size: u32,
    /// `size`×`size` coverage values, row by row.
    #[serde(with = "b64")]
    pub alpha: Vec<u8>,
}

impl BrushTip {
    /// A tip from a picture (straight RGBA, `w`×`h`). Transparent pictures use their
    /// alpha; opaque ones their darkness (a black mark on white paper). Cropped to the
    /// mark, centered in a square and scaled to at most [`TIP_MAX`].
    pub fn from_rgba(w: u32, h: u32, rgba: &[u8]) -> Result<BrushTip, String> {
        if w == 0 || h == 0 || rgba.len() < (w * h * 4) as usize {
            return Err("the picture is empty".into());
        }
        let px = |i: usize| &rgba[i * 4..i * 4 + 4];
        let n = (w * h) as usize;
        let transparent = (0..n).any(|i| px(i)[3] < 250);
        let lum = |p: &[u8]| (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32) / 255.0;
        let cover: Vec<f32> = if transparent {
            (0..n).map(|i| px(i)[3] as f32 / 255.0).collect()
        } else {
            let (lo, hi) = (0..n).map(|i| lum(px(i))).fold((1.0f32, 0.0f32), |(lo, hi), l| (lo.min(l), hi.max(l)));
            if hi - lo < 0.05 {
                return Err("the picture is one flat color: use a dark mark on a light background, or one with transparency".into());
            }
            (0..n).map(|i| (hi - lum(px(i))) / (hi - lo)).collect()
        };
        // Crop to the mark.
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        for y in 0..h {
            for x in 0..w {
                if cover[(y * w + x) as usize] > 0.03 {
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
                }
            }
        }
        if x0 >= x1 {
            return Err("the picture has no mark in it".into());
        }
        let side = (x1 - x0).max(y1 - y0);
        let size = side.min(TIP_MAX);
        let scale = side as f32 / size as f32;
        // The mark centered in a `side` square; each tip pixel averages the box it covers.
        let (ox, oy) = (x0 as f32 - (side - (x1 - x0)) as f32 / 2.0, y0 as f32 - (side - (y1 - y0)) as f32 / 2.0);
        let mut alpha = vec![0u8; (size * size) as usize];
        let reach = scale.ceil().max(1.0) as i32;
        for ty in 0..size {
            for tx in 0..size {
                let (sx, sy) = (ox + tx as f32 * scale, oy + ty as f32 * scale);
                let (mut sum, mut count) = (0.0, 0.0);
                for dy in 0..reach {
                    for dx in 0..reach {
                        let (x, y) = ((sx + dx as f32).floor() as i64, (sy + dy as f32).floor() as i64);
                        if (0..w as i64).contains(&x) && (0..h as i64).contains(&y) {
                            sum += cover[(y as u32 * w + x as u32) as usize];
                        }
                        count += 1.0;
                    }
                }
                alpha[(ty * size + tx) as usize] = (sum / count * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
        Ok(BrushTip { size, alpha })
    }

    /// Coverage (0..1) at (`u`, `v`), each 0..1 across the tip; blended between pixels.
    pub fn sample(&self, u: f32, v: f32) -> f32 {
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) || self.size == 0 {
            return 0.0;
        }
        let s = self.size as f32;
        let (x, y) = (u * s - 0.5, v * s - 0.5);
        let (xi, yi) = (x.floor(), y.floor());
        let (tx, ty) = (x - xi, y - yi);
        let at = |x: f32, y: f32| -> f32 {
            if x < 0.0 || y < 0.0 || x >= s || y >= s {
                0.0
            } else {
                self.alpha[(y as u32 * self.size + x as u32) as usize] as f32 / 255.0
            }
        };
        let top = at(xi, yi) + (at(xi + 1.0, yi) - at(xi, yi)) * tx;
        let bottom = at(xi, yi + 1.0) + (at(xi + 1.0, yi + 1.0) - at(xi, yi + 1.0)) * tx;
        top + (bottom - top) * ty
    }

    /// Why it can't be used, if it can't.
    pub fn problem(&self) -> Option<&'static str> {
        (self.size == 0 || self.size > TIP_MAX || self.alpha.len() != (self.size * self.size) as usize).then_some("a brush tip must be a square of at most 128 px")
    }
}

/// A brush the user made: a built-in brush with its own settings, and maybe a tip image.
/// Ranges are fractions 0..1 unless said otherwise.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomBrush {
    pub name: String,
    /// The brush it starts from: its texture (grain, bristles, grunge…) when there's no tip.
    pub base: BrushKind,
    /// Size at no pressure, as a fraction of the full size.
    pub min_size: f32,
    /// Opacity at no pressure and at full pressure.
    pub opacity: (f32, f32),
    /// Edge: 0 soft, 1 hard (round tips).
    pub hardness: f32,
    /// Distance between dabs, as a fraction of the brush size (0.02-3).
    pub spacing: f32,
    /// How far dabs wander off the line (fraction of the size).
    pub scatter: f32,
    /// Paper texture showing through.
    pub grain: f32,
    /// Overlapping dabs darken (like a pencil), rather than the stroke staying even.
    pub build: bool,
    /// A picture stamped along the line instead of a round dab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tip: Option<Arc<BrushTip>>,
    /// The tip turns to follow the stroke's direction.
    #[serde(default)]
    pub follow: bool,
    /// Random turn of the tip for each dab (0 none, 1 any angle).
    #[serde(default)]
    pub spin: f32,
}

impl CustomBrush {
    /// A brush called `name` with `base`'s settings.
    pub fn from_base(name: &str, base: BrushKind) -> CustomBrush {
        let base = if base.is_vector() { BrushKind::Ink } else { base };
        crate::paint::custom_from_base(name.trim(), base)
    }

    /// Why it can't be stored, if it can't.
    pub fn problem(&self) -> Option<String> {
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 40 {
            return Some("a brush name is 1-40 characters".into());
        }
        if BrushKind::parse(name).is_some() {
            return Some(format!("\"{name}\" is a built-in brush: pick another name"));
        }
        if self.base.is_vector() {
            return Some("a brush can't start from the vector pen".into());
        }
        let unit = |v: f32| (0.0..=1.0).contains(&v);
        if !(unit(self.min_size) && unit(self.opacity.0) && unit(self.opacity.1) && unit(self.hardness) && unit(self.scatter) && unit(self.grain) && unit(self.spin)) {
            return Some("min_size, opacity, hardness, scatter, grain and spin are 0-1".into());
        }
        if !(0.02..=3.0).contains(&self.spacing) {
            return Some("spacing is 0.02-3 (of the brush size)".into());
        }
        self.tip.as_ref().and_then(|t| t.problem()).map(String::from)
    }

    /// A number that changes when anything about the brush does (for caches of its look).
    pub fn signature(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.name.hash(&mut h);
        self.base.name().hash(&mut h);
        for v in [self.min_size, self.opacity.0, self.opacity.1, self.hardness, self.spacing, self.scatter, self.grain, self.spin] {
            v.to_bits().hash(&mut h);
        }
        (self.build, self.follow).hash(&mut h);
        if let Some(t) = &self.tip {
            (t.size, &t.alpha).hash(&mut h);
        }
        h.finish()
    }
}

/// A named set of colors.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Palette {
    pub name: String,
    pub colors: Vec<[u8; 3]>,
}

/// Most colors a palette keeps, and most palettes.
pub const PALETTE_COLORS: usize = 30;
pub const MAX_PALETTES: usize = 100;

impl Palette {
    /// The main colors of a picture (straight RGBA), most used first, at most `n`.
    pub fn from_picture(name: &str, rgba: &[u8], n: usize) -> Palette {
        let px = rgba.len() / 4;
        let step = (px / 60_000).max(1);
        // Colors counted in boxes, then the fullest boxes that aren't too alike.
        let mut boxes: std::collections::HashMap<[u8; 3], (u32, [u64; 3])> = Default::default();
        for p in rgba.chunks_exact(4).step_by(step).filter(|p| p[3] > 127) {
            let e = boxes.entry([p[0] >> 4, p[1] >> 4, p[2] >> 4]).or_default();
            e.0 += 1;
            for k in 0..3 {
                e.1[k] += p[k] as u64;
            }
        }
        let mut list: Vec<(u32, [u8; 3])> = boxes.into_values().map(|(c, s)| (c, s.map(|v| (v / c as u64) as u8))).collect();
        list.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut colors: Vec<[u8; 3]> = Vec::new();
        for near in [48, 24, 0] {
            for (_, c) in &list {
                if colors.len() < n.min(PALETTE_COLORS) && colors.iter().all(|o| (0..3).map(|k| o[k].abs_diff(c[k]) as u32).sum::<u32>() > near) {
                    colors.push(*c);
                }
            }
        }
        Palette { name: name.trim().to_string(), colors }
    }

    pub fn problem(&self) -> Option<String> {
        let n = self.name.trim().chars().count();
        if n == 0 || n > 40 {
            return Some("a palette name is 1-40 characters".into());
        }
        (self.colors.len() > PALETTE_COLORS).then(|| format!("a palette has at most {PALETTE_COLORS} colors"))
    }
}

/// The ready-made brushes with their own tips, next to the built-in ones.
pub fn extras() -> &'static [CustomBrush] {
    static LIST: std::sync::LazyLock<Vec<CustomBrush>> = std::sync::LazyLock::new(make_extras);
    &LIST
}

/// A tip drawn by `f`: coverage 0..1 at (x, y), each -1..1 across the tip.
fn drawn_tip(size: u32, f: impl Fn(f32, f32) -> f32) -> Option<Arc<BrushTip>> {
    const N: u32 = 3;
    let mut alpha = Vec::with_capacity((size * size) as usize);
    for y in 0..size {
        for x in 0..size {
            let mut v = 0.0;
            for j in 0..N {
                for i in 0..N {
                    let at = |p: u32, k: u32| (p as f32 + (k as f32 + 0.5) / N as f32) / size as f32 * 2.0 - 1.0;
                    v += f(at(x, i), at(y, j)).clamp(0.0, 1.0);
                }
            }
            alpha.push((v / (N * N) as f32 * 255.0).round() as u8);
        }
    }
    Some(Arc::new(BrushTip { size, alpha }))
}

fn make_extras() -> Vec<CustomBrush> {
    let inside = |on: bool| if on { 1.0 } else { 0.0 };
    // Even "random" numbers, the same every time.
    let rnd = |i: u32, k: u32| {
        let h = i.wrapping_mul(0x9E37_79B1) ^ k.wrapping_mul(0x85EB_CA77);
        let h = (h ^ (h >> 15)).wrapping_mul(0xC2B2_AE3D);
        (h ^ (h >> 13)) as f32 / u32::MAX as f32
    };
    let dots = |x: f32, y: f32, n: u32, r: f32, seed: u32| {
        (0..n).any(|i| {
            let (a, d) = (rnd(i, seed) * std::f32::consts::TAU, rnd(i, seed + 1).sqrt() * (0.95 - r));
            (x - d * a.cos()).hypot(y - d * a.sin()) < r * (0.4 + 0.6 * rnd(i, seed + 2))
        })
    };
    let blade = |x: f32, y: f32| y.abs() < 1.0 && (x - 0.35 * y * y).abs() < 0.09 * (1.0 + y);
    let base = |name: &str, base: BrushKind| CustomBrush::from_base(name, base);
    vec![
        CustomBrush { tip: drawn_tip(128, |x, y| inside((x * 0.8 + y * 0.6).abs() < 0.95 && (-x * 0.6 + y * 0.8).abs() < 0.16)), spacing: 0.03, min_size: 0.5, opacity: (1.0, 1.0), scatter: 0.0, grain: 0.0, build: false, ..base("Calligraphy", BrushKind::Ink) },
        CustomBrush { tip: drawn_tip(96, |x, y| if x.hypot(y) < 0.9 && !dots(x, y, 90, 0.12, 5) { 0.85 } else { 0.0 }), spacing: 0.08, min_size: 0.8, opacity: (0.3, 0.9), grain: 0.6, spin: 1.0, build: false, ..base("Chalk", BrushKind::Charcoal) },
        CustomBrush { tip: drawn_tip(64, |x, y| inside(y.abs() < 0.9 && (0..7).any(|i| (x - (i as f32 / 6.0 * 1.7 - 0.85)).abs() < 0.03 + 0.05 * rnd(i, 9)))), spacing: 0.03, min_size: 0.7, opacity: (0.5, 1.0), grain: 0.2, follow: true, build: false, ..base("Hair", BrushKind::Bristle) },
        CustomBrush { tip: drawn_tip(96, |x, y| inside(dots(x, y, 60, 0.07, 21))), spacing: 0.25, min_size: 0.7, opacity: (0.6, 1.0), scatter: 0.4, grain: 0.0, spin: 1.0, build: false, ..base("Splatter", BrushKind::Ink) },
        CustomBrush { tip: drawn_tip(96, |x, y| { let d = x.hypot(y); let p = (0..9).map(|i| { let (a, r) = (i as f32 * 0.7, 0.42); (0.45 - (x - r * a.cos()).hypot(y - r * a.sin())).max(0.0) * 1.2 }).sum::<f32>(); (p + 0.5 * (0.6 - d).max(0.0)).min(0.55) }), spacing: 0.22, min_size: 0.6, opacity: (0.1, 0.45), scatter: 0.25, grain: 0.0, spin: 1.0, build: true, ..base("Clouds", BrushKind::Airbrush) },
        CustomBrush { tip: drawn_tip(128, |x, y| inside(x.abs() < 0.95 && y.abs() < 0.42 * (1.0 - x * x) && (y.abs() > 0.03 || x > 0.7))), spacing: 0.75, min_size: 0.6, opacity: (1.0, 1.0), scatter: 0.6, grain: 0.0, spin: 1.0, build: false, ..base("Leaves", BrushKind::Ink) },
        CustomBrush { tip: drawn_tip(128, |x, y| inside(blade(x, -y) || blade(-x * 1.2 - 0.35, -y * 1.2 - 0.2) || blade(x * 1.3 - 0.45, -y * 1.4 - 0.4))), spacing: 0.3, min_size: 0.6, opacity: (0.9, 1.0), scatter: 0.12, grain: 0.0, build: false, ..base("Grass", BrushKind::Ink) },
        CustomBrush { tip: drawn_tip(128, |x, y| { let (d, a) = (x.hypot(y), y.atan2(x)); inside(d < 0.36 + 0.56 * (1.0 - (2.5 * (a + std::f32::consts::FRAC_PI_2)).sin().abs())) }), spacing: 1.3, min_size: 0.3, opacity: (1.0, 1.0), scatter: 0.7, grain: 0.0, spin: 1.0, build: false, ..base("Stars", BrushKind::Ink) },
        CustomBrush { tip: drawn_tip(64, |x, y| (1.0 - (x.abs().powf(0.5) + y.abs().powf(0.5))).max(0.0) * 3.0 + (0.18 - x.hypot(y)).max(0.0) * 6.0), spacing: 0.9, min_size: 0.2, opacity: (1.0, 1.0), scatter: 1.0, grain: 0.0, build: false, ..base("Sparkle", BrushKind::Ink) },
        CustomBrush { tip: drawn_tip(128, |x, y| { let f = |v: f32| ((v + 1.0) * 2.5).fract() - 0.5; inside(f(x).hypot(f(y)) < 0.3) }), spacing: 1.0, min_size: 1.0, opacity: (1.0, 1.0), scatter: 0.0, grain: 0.0, build: false, ..base("Halftone", BrushKind::Ink) },
        CustomBrush { tip: drawn_tip(64, |x, y| inside(x.abs() < 0.92 && ((y + 1.0) * 2.5).fract() < 0.28)), spacing: 0.04, min_size: 1.0, opacity: (0.8, 1.0), scatter: 0.0, grain: 0.0, follow: true, build: false, ..base("Hatching", BrushKind::Ink) },
        CustomBrush { tip: drawn_tip(128, |x, y| inside((x * 0.35).hypot(y * 1.0) < 0.3 && x.abs() < 0.9)), spacing: 1.7, min_size: 0.8, opacity: (1.0, 1.0), scatter: 0.0, grain: 0.0, follow: true, build: false, ..base("Stitches", BrushKind::Ink) },
    ]
}

/// The user's favorite brushes and brushes of their own.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BrushLibrary {
    /// Brush names: built-in ones (`ink`) and the user's own.
    #[serde(default)]
    pub favorites: Vec<String>,
    /// The brush list shows only the favorites.
    #[serde(default)]
    pub only_favorites: bool,
    #[serde(default)]
    pub custom: Vec<CustomBrush>,
    /// The user's color palettes.
    #[serde(default)]
    pub palettes: Vec<Palette>,
    /// Colors drawn with lately in any project, newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent: Vec<[u8; 3]>,
    /// Brushes with pen pressure switched on or off, by [`crate::DrawState::pressure_key`];
    /// the others do as they were made to.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub pressure: std::collections::BTreeMap<String, bool>,
    /// How those answer to it, where it was set by hand (kept while it's switched off).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub press: std::collections::BTreeMap<String, crate::paint::Press>,
    /// How sharp the edges of brushes are, percent, where it was changed (same keys).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub edges: std::collections::BTreeMap<String, u8>,
    /// Where it's saved (`None`: kept in memory only).
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl BrushLibrary {
    /// `%APPDATA%\Halos\brushes.ron` (or `~/.config/Halos/brushes.ron`).
    pub fn default_path() -> Option<PathBuf> {
        let base = std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(base.join("Halos").join("brushes.ron"))
    }

    /// The library at `path` (empty if there's none yet or it can't be read); it saves there.
    pub fn load(path: &Path) -> BrushLibrary {
        let mut lib: BrushLibrary = std::fs::read_to_string(path).ok().and_then(|s| ron::from_str(&s).ok()).unwrap_or_default();
        lib.custom.retain(|b| b.problem().is_none());
        lib.path = Some(path.to_path_buf());
        lib
    }

    /// The user's library, from [`BrushLibrary::default_path`].
    pub fn load_default() -> BrushLibrary {
        match Self::default_path() {
            Some(p) => Self::load(&p),
            None => BrushLibrary::default(),
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Writes it where it was loaded from (nothing for an in-memory library).
    pub fn save(&self) -> Result<(), String> {
        let Some(path) = &self.path else { return Ok(()) };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("can't make {}: {e}", dir.display()))?;
        }
        let text = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default()).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| format!("can't save {}: {e}", path.display()))
    }

    /// The user's brush called `name` (case and spaces don't matter), or the ready-made
    /// one ([`extras`]) if they have none by that name.
    pub fn get(&self, name: &str) -> Option<&CustomBrush> {
        let key = name_key(name);
        self.custom.iter().chain(extras()).find(|b| name_key(&b.name) == key)
    }

    /// True for a brush the user made (one that can be changed or deleted).
    pub fn is_own(&self, name: &str) -> bool {
        let key = name_key(name);
        self.custom.iter().any(|b| name_key(&b.name) == key)
    }

    pub fn palette(&self, name: &str) -> Option<&Palette> {
        let key = name_key(name);
        self.palettes.iter().find(|p| name_key(&p.name) == key)
    }

    /// Adds a palette, or replaces the one by that name.
    pub fn put_palette(&mut self, p: Palette) -> Result<(), String> {
        if let Some(e) = p.problem() {
            return Err(e);
        }
        let key = name_key(&p.name);
        match self.palettes.iter().position(|q| name_key(&q.name) == key) {
            Some(i) => self.palettes[i] = p,
            None if self.palettes.len() >= MAX_PALETTES => return Err(format!("at most {MAX_PALETTES} palettes")),
            None => self.palettes.push(p),
        }
        Ok(())
    }

    /// Adds a color to the palette called `name` (else the last one) and gives that
    /// palette's name. A full palette, or none at all, starts a new one.
    pub fn add_color(&mut self, name: Option<&str>, c: [u8; 3]) -> Result<String, String> {
        let key = name.map(name_key);
        let at = self.palettes.iter().position(|p| Some(name_key(&p.name)) == key).or(self.palettes.len().checked_sub(1));
        if let Some(p) = at.map(|i| &mut self.palettes[i]) {
            if p.colors.contains(&c) {
                return Ok(p.name.clone());
            }
            if p.colors.len() < PALETTE_COLORS {
                p.colors.push(c);
                return Ok(p.name.clone());
            }
        }
        let name = self.free_palette_name("Palette");
        self.put_palette(Palette { name: name.clone(), colors: vec![c] })?;
        Ok(name)
    }

    /// Writes only the recent colors, leaving the rest of the file as another program
    /// (`halos-mcp`) may have changed it.
    pub fn save_recent(&self) -> Result<(), String> {
        let Some(path) = &self.path else { return Ok(()) };
        let text = match std::fs::read_to_string(path) {
            Ok(t) => Some(t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("can't read {}: {e}", path.display())),
        };
        // A file that can't be understood is left alone.
        let mut there: BrushLibrary = match text {
            Some(t) => ron::from_str(&t).map_err(|e| format!("can't read {}: {e}", path.display()))?,
            None => BrushLibrary::default(),
        };
        if there.recent == self.recent {
            return Ok(());
        }
        there.recent = self.recent.clone();
        there.path = Some(path.clone());
        there.save()
    }

    pub fn remove_palette(&mut self, name: &str) -> bool {
        let key = name_key(name);
        let n = self.palettes.len();
        self.palettes.retain(|p| name_key(&p.name) != key);
        self.palettes.len() != n
    }

    /// `base`, or `base 2`, `base 3`… : a palette name not taken yet.
    pub fn free_palette_name(&self, base: &str) -> String {
        (1..).map(|i| if i == 1 { base.to_string() } else { format!("{base} {i}") }).find(|n| self.palette(n).is_none()).expect("a free name")
    }

    /// Whether the brush kept under `key` answers to pen pressure.
    pub fn pressure(&self, key: &str) -> crate::paint::Pressure {
        let key = name_key(key);
        match (self.pressure.get(&key), self.press.get(&key)) {
            (Some(true), Some(p)) => crate::paint::Pressure::Set(*p),
            (on, _) => crate::paint::Pressure::from_switch(on.copied()),
        }
    }

    /// Switches pen pressure on or off for the brush kept under `key` (`None`: back to how
    /// the brush was made, also how it answers).
    pub fn set_pressure(&mut self, key: &str, on: Option<bool>) {
        let key = name_key(key);
        match on {
            Some(on) => {
                self.pressure.insert(key, on);
            }
            None => {
                self.pressure.remove(&key);
                self.press.remove(&key);
            }
        }
    }

    /// Sets how the brush kept under `key` answers to pen pressure, and switches it on.
    pub fn set_press(&mut self, key: &str, p: crate::paint::Press) {
        self.press.insert(name_key(key), p);
        self.set_pressure(key, Some(true));
    }

    /// How that brush answers to pen pressure once it's on, whether it is now or not.
    pub fn pressure_on(&self, key: &str) -> crate::paint::Pressure {
        self.press.get(&name_key(key)).map_or(crate::paint::Pressure::On, |p| crate::paint::Pressure::Set(*p))
    }

    /// How sharp the edge of the brush kept under `key` is, if it was changed.
    pub fn edge(&self, key: &str) -> Option<u8> {
        self.edges.get(&name_key(key)).copied()
    }

    /// Changes how sharp its edge is, percent (`None`: as the brush was made).
    pub fn set_edge(&mut self, key: &str, sharp: Option<u8>) {
        match sharp {
            Some(e) => self.edges.insert(name_key(key), e.min(100)),
            None => self.edges.remove(&name_key(key)),
        };
    }

    pub fn is_favorite(&self, name: &str) -> bool {
        let key = name_key(name);
        self.favorites.iter().any(|f| name_key(f) == key)
    }

    pub fn set_favorite(&mut self, name: &str, on: bool) {
        let key = name_key(name);
        self.favorites.retain(|f| name_key(f) != key);
        if on {
            self.favorites.push(name.to_string());
        }
    }

    /// Adds `brush`, or replaces the user's brush called `replace` (its favorite stays,
    /// under the new name).
    pub fn put(&mut self, brush: CustomBrush, replace: Option<&str>) -> Result<(), String> {
        if let Some(p) = brush.problem() {
            return Err(p);
        }
        let old = replace.and_then(|r| self.custom.iter().position(|b| name_key(&b.name) == name_key(r)));
        if let Some(other) = self.custom.iter().position(|b| name_key(&b.name) == name_key(&brush.name))
            && Some(other) != old
        {
            return Err(format!("there's already a brush called \"{}\"", brush.name.trim()));
        }
        match old {
            Some(i) => {
                let was = std::mem::replace(&mut self.custom[i], brush.clone());
                if self.is_favorite(&was.name) {
                    self.set_favorite(&was.name, false);
                    self.set_favorite(&brush.name, true);
                }
                let (from, to) = (name_key(&was.name), name_key(&brush.name));
                if let Some(on) = self.pressure.remove(&from) {
                    self.pressure.insert(to.clone(), on);
                }
                if let Some(p) = self.press.remove(&from) {
                    self.press.insert(to.clone(), p);
                }
                // The brush's own hardness was just set: it counts again.
                self.edges.remove(&from);
            }
            None if self.custom.len() >= MAX_CUSTOM => return Err(format!("at most {MAX_CUSTOM} brushes of your own")),
            None => self.custom.push(brush),
        }
        Ok(())
    }

    /// Removes the user's brush called `name`; false if there's none.
    pub fn remove(&mut self, name: &str) -> bool {
        let key = name_key(name);
        let before = self.custom.len();
        self.custom.retain(|b| name_key(&b.name) != key);
        self.set_favorite(name, false);
        self.set_pressure(name, None);
        self.set_edge(name, None);
        self.custom.len() != before
    }

    /// A name no brush has yet: `base`, `base 2`, `base 3`…
    pub fn free_name(&self, base: &str) -> String {
        (1..).map(|i| if i == 1 { base.to_string() } else { format!("{base} {i}") }).find(|n| self.get(n).is_none() && BrushKind::parse(n).is_none()).expect("a free name")
    }
}

fn name_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Bytes as standard base64 text in the saved file.
mod b64 {
    use serde::{Deserialize, Deserializer, Serializer};

    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub fn encode(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for c in bytes.chunks(3) {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            out.push(T[(n >> 18) as usize & 63] as char);
            out.push(T[(n >> 12) as usize & 63] as char);
            out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
            out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
        }
        out
    }

    pub fn decode(text: &str) -> Option<Vec<u8>> {
        let val = |c: u8| T.iter().position(|&t| t == c).map(|v| v as u32);
        let bytes: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
        if bytes.len() % 4 != 0 {
            return None;
        }
        let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
        for c in bytes.chunks(4) {
            let pad = c.iter().rev().take_while(|&&b| b == b'=').count();
            let mut n = 0u32;
            for &b in &c[..4 - pad] {
                n = n << 6 | val(b)?;
            }
            n <<= 6 * pad as u32;
            out.extend_from_slice(&[(n >> 16) as u8, (n >> 8) as u8, n as u8][..3 - pad]);
        }
        Some(out)
    }

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(d)?;
        decode(&text).ok_or_else(|| serde::de::Error::custom("bad base64"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A black blot on white, `w`×`h`, as RGBA.
    fn blot(w: u32, h: u32) -> Vec<u8> {
        let mut px = vec![255u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = (x as f32 - w as f32 * 0.6, y as f32 - h as f32 * 0.5);
                if dx * dx / 400.0 + dy * dy / 100.0 < 1.0 {
                    px[((y * w + x) * 4) as usize..][..3].copy_from_slice(&[0, 0, 0]);
                }
            }
        }
        px
    }

    #[test]
    fn a_picture_becomes_a_tip_cropped_and_centered() {
        let tip = BrushTip::from_rgba(300, 200, &blot(300, 200)).expect("tip");
        assert_eq!(tip.size, 39, "cropped to the 39 px wide mark");
        assert!(tip.sample(0.5, 0.5) > 0.9, "solid in the middle");
        assert!(tip.sample(0.5, 0.05) < 0.1, "centered: the short side is padded");
        assert!(BrushTip::from_rgba(4, 4, &[255; 64]).is_err(), "a blank picture has no mark");
        let big = BrushTip::from_rgba(900, 900, &blot(900, 900)).expect("tip");
        assert!(big.size <= TIP_MAX);
    }

    #[test]
    fn the_library_keeps_favorites_and_brushes_across_saves() {
        let path = std::env::temp_dir().join(format!("halos-brushes-{}.ron", std::process::id()));
        let mut lib = BrushLibrary::load(&path);
        lib.set_favorite("ink", true);
        let mut b = CustomBrush::from_base("Blot", BrushKind::Ink);
        b.tip = Some(Arc::new(BrushTip::from_rgba(60, 40, &blot(60, 40)).unwrap()));
        lib.put(b.clone(), None).unwrap();
        lib.set_favorite("Blot", true);
        assert!(lib.put(CustomBrush::from_base("blot", BrushKind::Paint), None).is_err(), "names are unique");
        assert!(lib.put(CustomBrush::from_base("Ink", BrushKind::Paint), None).is_err(), "not a built-in name");
        lib.save().unwrap();
        let again = BrushLibrary::load(&path);
        assert_eq!(again.get("BLOT"), Some(&b));
        assert!(again.is_favorite("blot") && again.is_favorite("Ink"));
        // Renaming keeps it a favorite; removing drops it.
        let mut lib = again;
        lib.put(CustomBrush { name: "Splot".into(), ..b }, Some("Blot")).unwrap();
        assert!(lib.is_favorite("Splot") && !lib.is_favorite("Blot"));
        assert!(lib.remove("splot") && !lib.is_favorite("Splot"));
        assert_eq!(lib.free_name("Ink"), "Ink 2");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn palettes_and_ready_made_brushes() {
        let mut names: Vec<_> = extras().iter().map(|b| b.name.clone()).collect();
        for b in extras() {
            assert_eq!(b.problem(), None, "{}", b.name);
            let t = b.tip.as_ref().unwrap();
            let sum = t.alpha.iter().map(|a| *a as f32 / 255.0).sum::<f32>() / t.alpha.len() as f32;
            assert!((0.02..0.9).contains(&sum), "{}: covers {sum}", b.name);
        }
        names.dedup();
        assert_eq!(names.len(), extras().len());
        let mut lib = BrushLibrary::default();
        assert!(lib.get("leaves").is_some() && !lib.is_own("leaves"));

        // Two thirds blue, a third orange.
        let px: Vec<u8> = (0..900).flat_map(|i| if i % 3 == 0 { [240, 140, 20, 255] } else { [20, 60, 200, 255] }).collect();
        let p = Palette::from_picture("Sky", &px, 5);
        assert_eq!(p.colors, vec![[20, 60, 200], [240, 140, 20]]);
        lib.put_palette(p.clone()).unwrap();
        lib.put_palette(Palette { colors: vec![[1, 2, 3]], ..p }).unwrap();
        assert_eq!((lib.palettes.len(), lib.palette("SKY").unwrap().colors.len(), lib.free_palette_name("Sky")), (1, 1, "Sky 2".to_string()));
        assert!(lib.remove_palette("sky"));
    }

    #[test]
    fn colors_are_saved_side_by_side_and_recent_ones_are_kept() {
        let mut lib = BrushLibrary::default();
        for i in 0..PALETTE_COLORS as u8 {
            assert_eq!(lib.add_color(None, [i, 0, 0]).unwrap(), "Palette");
        }
        lib.add_color(None, [3, 0, 0]).unwrap();
        assert_eq!((lib.palettes.len(), lib.palettes[0].colors.len()), (1, PALETTE_COLORS), "one row, no color twice");
        assert_eq!(lib.add_color(Some("palette"), [0, 9, 0]).unwrap(), "Palette 2", "a full one goes on in a new one");
        lib.remove_palette("Palette");
        lib.put_palette(Palette { name: "Sky".into(), colors: vec![] }).unwrap();
        assert_eq!(lib.add_color(Some("PALETTE 2"), [0, 8, 0]).unwrap(), "Palette 2");

        let path = std::env::temp_dir().join(format!("halos-recent-{}.ron", std::process::id()));
        let mut open = BrushLibrary::load(&path);
        lib.path = Some(path.clone());
        lib.save().unwrap();
        open.recent = vec![[1, 2, 3], [4, 5, 6]];
        open.save_recent().unwrap();
        let again = BrushLibrary::load(&path);
        assert_eq!((again.palettes, &again.recent), (lib.palettes, &open.recent), "palettes saved elsewhere stay");
        let mut d = crate::DrawState { recent: vec![[4, 5, 6]], ..Default::default() };
        d.recall_colors(&again.recent);
        assert_eq!(d.recent, vec![[4, 5, 6], [1, 2, 3]]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn base64_round_trips() {
        for n in 0..10 {
            let bytes: Vec<u8> = (0..n).map(|i| (i * 37) as u8).collect();
            assert_eq!(b64::decode(&b64::encode(&bytes)), Some(bytes));
        }
    }
}
