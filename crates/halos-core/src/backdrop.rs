//! The animation's background ("paper"): a plain color, a preset texture (paper, kraft,
//! canvas, grid...) or a picture of the user's own.
//!
//! - Textures are small tiles that repeat without a seam, made once per texture and
//!   kept ([`texture_tile`]), so drawing them costs a texture lookup.
//! - A picture covers the page (filled, centered, cropped; never stretched). It is a
//!   media item of the project, so it's saved inside the `.hls` like other media;
//!   whoever draws the background decodes it and hands it over as a [`Picture`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::Id;

/// The paper color pages had before backgrounds could change, and the default.
pub const PAPER: [u8; 3] = [250, 249, 245];

/// The checkerboard that stands for nothing.
pub const CHECKS: [[u8; 3]; 2] = [[236, 236, 238], [212, 212, 216]];

/// Squares along the shorter side of the checkerboard, at least.
const CHECK_SQUARES: u32 = 8;

/// Side of the checkerboard's squares on a `w`×`h` canvas, canvas px.
pub fn check_size(w: u32, h: u32) -> u32 {
    (w.min(h) / CHECK_SQUARES).next_power_of_two().clamp(1, 32)
}

/// Side of a texture tile, in canvas pixels. Line spacings of the patterns divide it.
pub const TILE: u32 = 256;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Background {
    Color([u8; 3]),
    Texture(PaperTexture),
    /// A picture from the project's media, covering the page.
    Picture(Id),
    /// Nothing: saved pictures are see-through there. Shown as a checkerboard.
    Clear,
}

impl Default for Background {
    fn default() -> Self {
        Background::Color(PAPER)
    }
}

impl Background {
    pub fn is_default(&self) -> bool {
        *self == Background::default()
    }

    /// The color under it: its own, a texture's main color, or paper for a picture.
    pub fn base_color(&self) -> [u8; 3] {
        match self {
            Background::Color(c) => *c,
            Background::Texture(t) => t.base(),
            Background::Picture(_) => PAPER,
            Background::Clear => CHECKS[0],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaperTexture {
    /// Off-white drawing paper with a fine fiber grain.
    Paper,
    /// Bumpy cold-press watercolor paper.
    RoughPaper,
    /// Brown packing paper with fibers and specks.
    Kraft,
    /// Woven artist's canvas.
    Canvas,
    /// Graph paper: light blue squares.
    Grid,
    /// Notebook paper: light blue lines.
    Lined,
    /// Dot grid paper.
    Dots,
    /// Dark green-gray board with chalk smudges.
    Chalkboard,
}

impl PaperTexture {
    pub const ALL: [PaperTexture; 8] = [
        PaperTexture::Paper,
        PaperTexture::RoughPaper,
        PaperTexture::Kraft,
        PaperTexture::Canvas,
        PaperTexture::Grid,
        PaperTexture::Lined,
        PaperTexture::Dots,
        PaperTexture::Chalkboard,
    ];

    /// Lower-case name (for AI tools and files).
    pub fn name(self) -> &'static str {
        match self {
            PaperTexture::Paper => "paper",
            PaperTexture::RoughPaper => "rough_paper",
            PaperTexture::Kraft => "kraft",
            PaperTexture::Canvas => "canvas",
            PaperTexture::Grid => "grid",
            PaperTexture::Lined => "lined",
            PaperTexture::Dots => "dots",
            PaperTexture::Chalkboard => "chalkboard",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PaperTexture::Paper => "Paper",
            PaperTexture::RoughPaper => "Rough Paper",
            PaperTexture::Kraft => "Kraft",
            PaperTexture::Canvas => "Canvas",
            PaperTexture::Grid => "Grid",
            PaperTexture::Lined => "Lined",
            PaperTexture::Dots => "Dots",
            PaperTexture::Chalkboard => "Chalkboard",
        }
    }

    pub fn parse(s: &str) -> Option<PaperTexture> {
        let s = s.trim().replace([' ', '-'], "_");
        PaperTexture::ALL.into_iter().find(|t| t.name().eq_ignore_ascii_case(&s))
    }

    /// Its main color.
    pub fn base(self) -> [u8; 3] {
        match self {
            PaperTexture::Paper => [247, 244, 236],
            PaperTexture::RoughPaper => [246, 243, 235],
            PaperTexture::Kraft => [196, 160, 118],
            PaperTexture::Canvas => [238, 232, 219],
            PaperTexture::Grid | PaperTexture::Lined | PaperTexture::Dots => [251, 250, 246],
            PaperTexture::Chalkboard => [44, 56, 50],
        }
    }
}

/// A picture to cover the page with: straight RGBA8.
#[derive(Debug, Clone)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

/// What [`crate::paint::render`] lays the layers on: a background ready to sample.
#[derive(Debug, Clone)]
pub struct Backdrop {
    color: [u8; 3],
    tile: Option<Arc<Vec<[u8; 3]>>>,
    picture: Option<Picture>,
    checks: bool,
}

impl Backdrop {
    pub fn color(c: [u8; 3]) -> Self {
        Backdrop { color: c, tile: None, picture: None, checks: false }
    }

    /// `picture` is the decoded picture of a picture background (without it, a picture
    /// background is plain paper).
    pub fn new(bg: &Background, picture: Option<Picture>) -> Self {
        match bg {
            Background::Color(c) => Backdrop::color(*c),
            Background::Texture(t) => Backdrop { color: t.base(), tile: Some(texture_tile(*t)), picture: None, checks: false },
            Background::Picture(_) => Backdrop { color: PAPER, tile: None, picture: picture.filter(|p| p.width > 0 && p.height > 0), checks: false },
            Background::Clear => Backdrop { checks: true, ..Backdrop::color(CHECKS[0]) },
        }
    }

    /// It stands for nothing (the checkerboard).
    pub fn is_clear(&self) -> bool {
        self.checks
    }

    /// The background at canvas pixel (x, y) of a `w` × `h` canvas.
    pub fn at(&self, x: i32, y: i32, w: u32, h: u32) -> [u8; 3] {
        if let Some(t) = &self.tile {
            return t[(y.rem_euclid(TILE as i32) as u32 * TILE + x.rem_euclid(TILE as i32) as u32) as usize];
        }
        if let Some(p) = &self.picture {
            let (sx, sy) = cover_map(p.width, p.height, w, h, x as f32 + 0.5, y as f32 + 0.5);
            let (ix, iy) = ((sx as i64).clamp(0, p.width as i64 - 1) as usize, (sy as i64).clamp(0, p.height as i64 - 1) as usize);
            let o = (iy * p.width as usize + ix) * 4;
            let a = p.rgba[o + 3] as u32;
            return std::array::from_fn(|k| ((p.rgba[o + k] as u32 * a + self.color[k] as u32 * (255 - a) + 127) / 255) as u8);
        }
        if self.checks {
            let s = check_size(w, h) as i32;
            return CHECKS[(x.div_euclid(s) + y.div_euclid(s)).rem_euclid(2) as usize];
        }
        self.color
    }
}

/// Where canvas point (x, y) of a `w` × `h` page falls on a `pw` × `ph` picture that
/// covers it (scaled to fill, centered, the rest cropped).
pub fn cover_map(pw: u32, ph: u32, w: u32, h: u32, x: f32, y: f32) -> (f32, f32) {
    let s = (w as f32 / pw as f32).max(h as f32 / ph as f32);
    ((x - w as f32 / 2.0) / s + pw as f32 / 2.0, (y - h as f32 / 2.0) / s + ph as f32 / 2.0)
}

/// The part of a `pw` × `ph` picture that covers a `w` × `h` page, as UV (0..1) min and max.
pub fn cover_uv(pw: u32, ph: u32, w: u32, h: u32) -> ([f32; 2], [f32; 2]) {
    let (a, b) = (cover_map(pw, ph, w, h, 0.0, 0.0), cover_map(pw, ph, w, h, w as f32, h as f32));
    ([a.0 / pw as f32, a.1 / ph as f32], [b.0 / pw as f32, b.1 / ph as f32])
}

/// A texture's tile, [`TILE`] px square, RGB, row by row; it repeats without a seam.
/// Made once per texture and kept.
pub fn texture_tile(t: PaperTexture) -> Arc<Vec<[u8; 3]>> {
    type TileCache = Mutex<HashMap<PaperTexture, Arc<Vec<[u8; 3]>>>>;
    static TILES: OnceLock<TileCache> = OnceLock::new();
    let tiles = TILES.get_or_init(Default::default);
    if let Some(tile) = tiles.lock().ok().and_then(|m| m.get(&t).cloned()) {
        return tile;
    }
    let tile = Arc::new(make_tile(t));
    if let Ok(mut m) = tiles.lock() {
        m.insert(t, tile.clone());
    }
    tile
}

fn make_tile(t: PaperTexture) -> Vec<[u8; 3]> {
    let n = TILE as i32;
    let base = t.base().map(|c| c as f32);
    let mut out = Vec::with_capacity((n * n) as usize);
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32, y as f32);
            // A brightness factor around 1, and an ink color mixed in by `ink`.
            let (shade, ink, ink_amt): (f32, [f32; 3], f32) = match t {
                PaperTexture::Paper => (1.0 + 0.035 * (fbm(fx, fy, 16, 4, 1) - 0.5) + 0.03 * (pnoise(fx, fy, 128, 128, 2) - 0.5), base, 0.0),
                PaperTexture::RoughPaper => {
                    // Light from the top-left on bumps: the slope of the bump height.
                    let bump = |x: f32, y: f32| fbm(x, y, 16, 3, 3);
                    let slope = bump(fx, fy) - bump(fx + 1.5, fy + 1.5);
                    (1.0 + 1.6 * slope + 0.025 * (pnoise(fx, fy, 128, 128, 4) - 0.5), base, 0.0)
                }
                PaperTexture::Kraft => {
                    let fibers = pnoise(fx, fy, 64, 8, 5) - 0.5;
                    let speck = hash(x, y, 6) > 0.993;
                    (1.0 + 0.07 * (fbm(fx, fy, 16, 4, 7) - 0.5) + 0.08 * fibers, [92.0, 66.0, 40.0], if speck { 0.45 } else { 0.0 })
                }
                PaperTexture::Canvas => {
                    // Threads 4 px wide, over and under each other.
                    let (u, v) = ((fx / 8.0 * std::f32::consts::TAU).sin(), (fy / 8.0 * std::f32::consts::TAU).sin());
                    let weave = if (x / 8 + y / 8) % 2 == 0 { u } else { v };
                    (1.0 + 0.045 * weave + 0.04 * (pnoise(fx, fy, 64, 64, 8) - 0.5), base, 0.0)
                }
                PaperTexture::Grid => {
                    let line = |p: i32| p % 32 == 0;
                    let major = x % 128 == 0 || y % 128 == 0;
                    let on = line(x) || line(y);
                    (1.0, [150.0, 185.0, 225.0], if major { 0.75 } else if on { 0.45 } else { 0.0 })
                }
                PaperTexture::Lined => (1.0, [150.0, 185.0, 225.0], if y % 32 == 0 { 0.6 } else { 0.0 }),
                PaperTexture::Dots => {
                    let (dx, dy) = ((x + 16) % 32 - 16, (y + 16) % 32 - 16);
                    let d = ((dx * dx + dy * dy) as f32).sqrt();
                    (1.0, [165.0, 165.0, 170.0], (2.0 - d).clamp(0.0, 1.0))
                }
                PaperTexture::Chalkboard => {
                    let smudge = fbm(fx, fy, 8, 4, 9);
                    (1.0 + 0.09 * (smudge - 0.5) + 0.04 * (pnoise(fx, fy, 128, 128, 10) - 0.5), [120.0, 130.0, 125.0], 0.12 * (smudge - 0.55).max(0.0))
                }
            };
            out.push(std::array::from_fn(|k| (base[k] * shade * (1.0 - ink_amt) + ink[k] * ink_amt).round().clamp(0.0, 255.0) as u8));
        }
    }
    out
}

/// Repeatable 0..1 noise at a whole-number lattice point.
fn hash(x: i32, y: i32, salt: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ salt.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    (h & 0xffff) as f32 / 65535.0
}

/// Smooth 0..1 noise over a tile, `cx` × `cy` lattice cells across it, wrapping at its
/// edges so the tile repeats without a seam.
fn pnoise(x: f32, y: f32, cx: u32, cy: u32, salt: u32) -> f32 {
    let (u, v) = (x * cx as f32 / TILE as f32, y * cy as f32 / TILE as f32);
    let (xf, yf) = (u.floor(), v.floor());
    let (tx, ty) = (u - xf, v - yf);
    let (sx, sy) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let n = |a: i32, b: i32| hash(a.rem_euclid(cx as i32), b.rem_euclid(cy as i32), salt);
    let (xi, yi) = (xf as i32, yf as i32);
    let top = n(xi, yi) + (n(xi + 1, yi) - n(xi, yi)) * sx;
    let bottom = n(xi, yi + 1) + (n(xi + 1, yi + 1) - n(xi, yi + 1)) * sx;
    top + (bottom - top) * sy
}

/// [`pnoise`] with `octaves` of finer detail, from `cells` across, 0..1. Still seamless.
fn fbm(x: f32, y: f32, cells: u32, octaves: u32, salt: u32) -> f32 {
    let (mut sum, mut amp, mut total) = (0.0, 1.0, 0.0);
    for o in 0..octaves {
        let c = cells << o;
        sum += amp * pnoise(x, y, c, c, salt + o);
        total += amp;
        amp *= 0.5;
    }
    sum / total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn textures_repeat_without_a_seam_and_differ() {
        for t in PaperTexture::ALL {
            let tile = texture_tile(t);
            assert_eq!(tile.len(), (TILE * TILE) as usize);
            let bd = Backdrop::new(&Background::Texture(t), None);
            // One tile over is the same pixel.
            assert_eq!(bd.at(3, 5, 800, 600), bd.at(3 + TILE as i32, 5 - TILE as i32, 800, 600), "{}", t.name());
            // Across the seam the change is no bigger than inside a tile (pattern lines aside).
            if !matches!(t, PaperTexture::Grid | PaperTexture::Lined | PaperTexture::Dots) {
                let step = |a: [u8; 3], b: [u8; 3]| (0..3).map(|k| (a[k] as i32 - b[k] as i32).abs()).max().unwrap();
                let seam = (0..TILE as i32).map(|y| step(bd.at(TILE as i32 - 1, y, 1, 1), bd.at(TILE as i32, y, 1, 1))).max().unwrap();
                // Compared with a step inside the tile on a weave boundary too (x 127 -> 128).
                let inside = (0..TILE as i32).map(|y| step(bd.at(127, y, 1, 1), bd.at(128, y, 1, 1))).max().unwrap();
                assert!(seam <= inside + 6, "{}: seam {seam}, inside {inside}", t.name());
            }
            // Textured: not one flat color.
            let first = tile[0];
            assert!(tile.iter().any(|p| *p != first), "{}", t.name());
            assert_eq!(PaperTexture::parse(t.label()), Some(t));
        }
        assert!(texture_tile(PaperTexture::Kraft)[1000][0] < 230, "kraft is brown");
        assert!(texture_tile(PaperTexture::Chalkboard)[1000][0] < 90, "chalkboard is dark");
    }

    #[test]
    fn a_picture_covers_the_page_without_stretching() {
        // 4 × 2 picture: left half red, right half blue, on a square page.
        let mut rgba = Vec::new();
        for _y in 0..2 {
            for x in 0..4 {
                rgba.extend(if x < 2 { [255, 0, 0, 255] } else { [0, 0, 255, 255] });
            }
        }
        let p = Picture { width: 4, height: 2, rgba: Arc::new(rgba) };
        let bd = Backdrop::new(&Background::Picture(Id::new()), Some(p));
        // The square page shows the middle half of the picture: red left, blue right.
        assert_eq!(bd.at(10, 50, 100, 100), [255, 0, 0]);
        assert_eq!(bd.at(90, 50, 100, 100), [0, 0, 255]);
        assert_eq!(cover_uv(4, 2, 100, 100), ([0.25, 0.0], [0.75, 1.0]));
        // Without the picture decoded: plain paper.
        assert_eq!(Backdrop::new(&Background::Picture(Id::new()), None).at(1, 1, 10, 10), PAPER);
    }
}
