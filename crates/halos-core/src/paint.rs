//! Pixels of frame-by-frame drawings, and the brush engine that paints them.
//!
//! - A [`Raster`] is one layer of one frame: premultiplied RGBA8 in 128×128 [`Tile`]s,
//!   only where something is drawn. Tiles are shared (`Arc`), so copying a raster (undo,
//!   duplicating a frame) copies no pixels; painting copies just the tiles it touches.
//! - A [`Stroke`] paints dabs along the pen's path. Paint and erase strokes keep their own
//!   coverage per pixel, so one stroke never darkens where it overlaps itself (unless the
//!   brush is meant to build up, like the airbrush).
//! - Saved files hold each distinct tile once, compressed, keyed by its content
//!   ([`Tile::key`]); see `pack.rs`.
//!
//! The same code runs in the app and for AI tools (headless), so strokes look the same.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};

use crate::drawing::BrushKind;

/// Tile size in pixels.
pub const TILE: i32 = 128;
const TILE_PX: usize = (TILE * TILE) as usize;
const TILE_BYTES: usize = TILE_PX * 4;

/// Content key of a tile (two 64-bit hashes of its pixels).
pub type TileKey = [u64; 2];

static NEXT_SERIAL: AtomicU64 = AtomicU64::new(1);

fn next_serial() -> u64 {
    NEXT_SERIAL.fetch_add(1, Ordering::Relaxed)
}

/// 128×128 premultiplied RGBA8 pixels.
pub struct Tile {
    px: Box<[u8]>,
    /// Changes whenever the pixels do (the app keys its textures on it).
    serial: u64,
    key: OnceLock<TileKey>,
}

impl Tile {
    fn empty() -> Self {
        Tile { px: vec![0u8; TILE_BYTES].into_boxed_slice(), serial: next_serial(), key: OnceLock::new() }
    }

    /// A tile from raw premultiplied RGBA8 bytes (`TILE * TILE * 4` of them).
    pub fn from_bytes(px: Vec<u8>) -> Option<Self> {
        (px.len() == TILE_BYTES).then(|| Tile { px: px.into_boxed_slice(), serial: next_serial(), key: OnceLock::new() })
    }

    pub fn px(&self) -> &[u8] {
        &self.px
    }

    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// Content key, computed once.
    pub fn key(&self) -> TileKey {
        *self.key.get_or_init(|| hash(&self.px))
    }

    fn is_clear(&self) -> bool {
        self.px.chunks_exact(4).all(|p| p[3] == 0)
    }
}

impl Clone for Tile {
    fn clone(&self) -> Self {
        Tile { px: self.px.clone(), serial: next_serial(), key: OnceLock::new() }
    }
}

/// Two independent 64-bit hashes over the pixels (stable across builds, unlike std's).
fn hash(px: &[u8]) -> TileKey {
    let (mut a, mut b) = (0xcbf2_9ce4_8422_2325u64, 0x9e37_79b9_7f4a_7c15u64);
    for c in px.chunks_exact(8) {
        let w = u64::from_le_bytes(c.try_into().expect("8 bytes"));
        a = (a ^ w).wrapping_mul(0x0000_0100_0000_01b3);
        b = (b ^ w.rotate_left(29)).wrapping_mul(0xff51_afd7_ed55_8ccd);
        b ^= b >> 31;
    }
    [a, b]
}

/// Compresses a tile for saving.
pub fn encode_tile(t: &Tile) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec(&t.px, 4)
}

/// The tile [`encode_tile`] made.
pub fn decode_tile(bytes: &[u8]) -> Option<Tile> {
    miniz_oxide::inflate::decompress_to_vec(bytes).ok().and_then(Tile::from_bytes)
}

/// One layer of one frame: sparse tiles of pixels.
#[derive(Clone, Default)]
pub struct Raster {
    tiles: BTreeMap<(i32, i32), Arc<Tile>>,
    /// Tiles read from a file whose pixels aren't loaded yet (see [`Raster::resolve`]).
    pending: Vec<((i32, i32), TileKey)>,
}

impl std::fmt::Debug for Raster {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Raster({} tiles)", self.tiles.len() + self.pending.len())
    }
}

impl Raster {
    /// Bytes of pixels this holds that `other` doesn't share.
    pub fn bytes_beyond(&self, other: Option<&Raster>) -> usize {
        let own = |(k, t): &(&(i32, i32), &Arc<Tile>)| !other.and_then(|o| o.tiles.get(k)).is_some_and(|o| Arc::ptr_eq(o, t));
        self.tiles.iter().filter(own).map(|(_, t)| t.px.len()).sum()
    }
}

impl PartialEq for Raster {
    fn eq(&self, o: &Self) -> bool {
        self.pending == o.pending
            && self.tiles.len() == o.tiles.len()
            && self.tiles.iter().zip(&o.tiles).all(|((ka, a), (kb, b))| ka == kb && (Arc::ptr_eq(a, b) || a.px == b.px))
    }
}

impl Serialize for Raster {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut v: Vec<(i32, i32, TileKey)> = self.tiles.iter().map(|(&(x, y), t)| (x, y, t.key())).collect();
        v.extend(self.pending.iter().map(|&((x, y), k)| (x, y, k)));
        v.serialize(s)
    }
}

impl<'de> Deserialize<'de> for Raster {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v: Vec<(i32, i32, TileKey)> = Vec::deserialize(d)?;
        Ok(Raster { tiles: BTreeMap::new(), pending: v.into_iter().map(|(x, y, k)| ((x, y), k)).collect() })
    }
}

impl Raster {
    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty() && self.pending.is_empty()
    }

    pub fn tiles(&self) -> impl Iterator<Item = ((i32, i32), &Arc<Tile>)> {
        self.tiles.iter().map(|(k, t)| (*k, t))
    }

    pub fn tile(&self, at: (i32, i32)) -> Option<&Arc<Tile>> {
        self.tiles.get(&at)
    }

    /// Premultiplied RGBA at a pixel (transparent outside the drawn tiles).
    pub fn pixel(&self, x: i32, y: i32) -> [u8; 4] {
        let (tx, ty) = (x.div_euclid(TILE), y.div_euclid(TILE));
        match self.tiles.get(&(tx, ty)) {
            Some(t) => {
                let i = ((y.rem_euclid(TILE) * TILE + x.rem_euclid(TILE)) * 4) as usize;
                [t.px[i], t.px[i + 1], t.px[i + 2], t.px[i + 3]]
            }
            None => [0; 4],
        }
    }

    /// The tile at `at` to change (made if missing, copied first if shared).
    fn tile_mut(&mut self, at: (i32, i32)) -> &mut Tile {
        let a = self.tiles.entry(at).or_insert_with(|| Arc::new(Tile::empty()));
        let t = Arc::make_mut(a);
        t.serial = next_serial();
        t.key = OnceLock::new();
        t
    }

    /// Replaces the tile at `at` with raw premultiplied RGBA8 pixels (`TILE`² of them).
    pub fn put_tile(&mut self, at: (i32, i32), px: Vec<u8>) {
        if let Some(t) = Tile::from_bytes(px) {
            self.tiles.insert(at, Arc::new(t));
        }
    }

    /// Sets one pixel (premultiplied RGBA). For many pixels use [`Raster::put_flat`].
    pub fn put_pixel(&mut self, x: i32, y: i32, p: [u8; 4]) {
        let i = ((y.rem_euclid(TILE) * TILE + x.rem_euclid(TILE)) * 4) as usize;
        self.tile_mut((x.div_euclid(TILE), y.div_euclid(TILE))).px[i..i + 4].copy_from_slice(&p);
    }

    /// Replaces the box `f` covers with its pixels.
    pub fn put_flat(&mut self, f: &Flat) {
        let [x0, y0, x1, y1] = f.rect;
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for ty in y0.div_euclid(TILE)..=(y1 - 1).div_euclid(TILE) {
            for tx in x0.div_euclid(TILE)..=(x1 - 1).div_euclid(TILE) {
                let (lx0, lx1) = ((x0 - tx * TILE).max(0), (x1 - tx * TILE).min(TILE));
                let (ly0, ly1) = ((y0 - ty * TILE).max(0), (y1 - ty * TILE).min(TILE));
                let n = ((lx1 - lx0) * 4) as usize;
                let row = |ly: i32| &f.px[f.index(tx * TILE + lx0, ty * TILE + ly)..][..n];
                // Nothing there and nothing to put there: no tile.
                if !self.tiles.contains_key(&(tx, ty)) && (ly0..ly1).all(|ly| row(ly).chunks_exact(4).all(|p| p[3] == 0)) {
                    continue;
                }
                let t = self.tile_mut((tx, ty));
                for ly in ly0..ly1 {
                    let i = ((ly * TILE + lx0) * 4) as usize;
                    t.px[i..i + n].copy_from_slice(row(ly));
                }
            }
        }
    }

    /// A picture (straight RGBA8, `w`×`h`) with its top left corner at (x, y).
    pub fn from_rgba(w: u32, h: u32, rgba: &[u8], x: i32, y: i32) -> Raster {
        let mut f = Flat::new([x, y, x + w as i32, y + h as i32]);
        for (d, s) in f.px.chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
            let a = s[3] as u32;
            for k in 0..3 {
                d[k] = ((s[k] as u32 * a + 127) / 255) as u8;
            }
            d[3] = s[3];
        }
        f.to_raster()
    }

    /// Mirrored on a canvas `size` px wide (`across`: left to right) or high.
    pub fn mirrored(&self, across: bool, size: u32) -> Raster {
        self.mirrored_around(across, size as i32)
    }

    /// Mirrored so that 0 goes to `s` and `s` to 0 (px, along x when `across`).
    pub fn mirrored_around(&self, across: bool, s: i32) -> Raster {
        let Some(b) = self.bounds() else { return Raster::default() };
        let b = b.map(|v| v as i32);
        let f = Flat::of(self, b);
        let mut o = Flat::new(if across { [s - b[2], b[1], s - b[0], b[3]] } else { [b[0], s - b[3], b[2], s - b[1]] });
        for y in b[1]..b[3] {
            for x in b[0]..b[2] {
                let (nx, ny) = if across { (s - 1 - x, y) } else { (x, s - 1 - y) };
                o.put(nx, ny, f.get(x, y));
            }
        }
        o.to_raster()
    }

    /// Turned a quarter clockwise with its canvas, `h` px high before.
    pub fn quarter_turned(&self, h: u32) -> Raster {
        let Some(b) = self.bounds() else { return Raster::default() };
        let b = b.map(|v| v as i32);
        let f = Flat::of(self, b);
        let h = h as i32;
        let mut o = Flat::new([h - b[3], b[0], h - b[1], b[2]]);
        for y in b[1]..b[3] {
            for x in b[0]..b[2] {
                o.put(h - 1 - y, x, f.get(x, y));
            }
        }
        o.to_raster()
    }

    /// Only what's on the `w`×`h` canvas.
    pub fn cropped(&self, w: u32, h: u32) -> Raster {
        let mut f = Flat::of(self, [0, 0, w as i32, h as i32]).to_raster();
        // Unchanged tiles stay shared with this drawing.
        for (at, t) in &mut f.tiles {
            if let Some(o) = self.tiles.get(at)
                && o.px == t.px
            {
                *t = o.clone();
            }
        }
        f
    }

    /// Drops tiles with nothing left on them (after erasing).
    pub fn prune(&mut self) {
        self.tiles.retain(|_, t| !t.is_clear());
    }

    /// Content keys of tiles still to load.
    pub fn pending(&self) -> impl Iterator<Item = TileKey> + '_ {
        self.pending.iter().map(|p| p.1)
    }

    /// Loads pending tiles through `get`. Returns how many couldn't be found.
    pub fn resolve(&mut self, get: &mut dyn FnMut(TileKey) -> Option<Arc<Tile>>) -> usize {
        let mut missing = 0;
        for (at, key) in std::mem::take(&mut self.pending) {
            match get(key) {
                Some(t) => {
                    self.tiles.insert(at, t);
                }
                None => missing += 1,
            }
        }
        missing
    }

    /// The drawing moved by whole pixels (`dx` right, `dy` down).
    pub fn translated(&self, dx: i32, dy: i32) -> Raster {
        if dx == 0 && dy == 0 {
            return self.clone();
        }
        if dx.rem_euclid(TILE) == 0 && dy.rem_euclid(TILE) == 0 {
            // Whole tiles: just re-key them.
            let (tx, ty) = (dx.div_euclid(TILE), dy.div_euclid(TILE));
            return Raster { tiles: self.tiles.iter().map(|(&(x, y), t)| ((x + tx, y + ty), t.clone())).collect(), pending: Vec::new() };
        }
        let mut out = Raster::default();
        for (&(tx, ty), t) in &self.tiles {
            for ly in 0..TILE {
                for lx in 0..TILE {
                    let i = ((ly * TILE + lx) * 4) as usize;
                    if t.px[i + 3] == 0 {
                        continue;
                    }
                    let (x, y) = (tx * TILE + lx + dx, ty * TILE + ly + dy);
                    let o = ((y.rem_euclid(TILE) * TILE + x.rem_euclid(TILE)) * 4) as usize;
                    out.tile_mut((x.div_euclid(TILE), y.div_euclid(TILE))).px[o..o + 4].copy_from_slice(&t.px[i..i + 4]);
                }
            }
        }
        out
    }

    /// Tight bounding box of non-transparent pixels in canvas pixels: `[min_x, min_y, max_x, max_y]`.
    pub fn bounds(&self) -> Option<[f32; 4]> {
        let mut b = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for (&(tx, ty), t) in &self.tiles {
            for ly in 0..TILE {
                for lx in 0..TILE {
                    let i = ((ly * TILE + lx) * 4) as usize;
                    if t.px[i + 3] == 0 {
                        continue;
                    }
                    let (x, y) = (tx * TILE + lx, ty * TILE + ly);
                    b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
                }
            }
        }
        (b[0] <= b[2]).then(|| [b[0] as f32, b[1] as f32, (b[2] + 1) as f32, (b[3] + 1) as f32])
    }

    /// The drawing rotated clockwise by `angle` radians around `(cx, cy)` (bilinear, premultiplied).
    pub fn rotated(&self, cx: f32, cy: f32, angle: f32) -> Raster {
        if angle.abs() < 1e-6 {
            return self.clone();
        }
        let Some([x0, y0, x1, y1]) = self.bounds() else {
            return Raster::default();
        };
        let (sin, cos) = angle.sin_cos();
        let rot = |x: f32, y: f32| {
            let (dx, dy) = (x - cx, y - cy);
            (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos)
        };
        let corners = [rot(x0, y0), rot(x1, y0), rot(x1, y1), rot(x0, y1)];
        let dx0 = corners.iter().map(|c| c.0).fold(f32::MAX, f32::min).floor() as i32 - 1;
        let dy0 = corners.iter().map(|c| c.1).fold(f32::MAX, f32::min).floor() as i32 - 1;
        let dx1 = corners.iter().map(|c| c.0).fold(f32::MIN, f32::max).ceil() as i32 + 1;
        let dy1 = corners.iter().map(|c| c.1).fold(f32::MIN, f32::max).ceil() as i32 + 1;
        self.resample([x0, y0, x1, y1], [dx0, dy0, dx1, dy1], 1, 1, |ox, oy| {
            let (rx, ry) = (ox - cx, oy - cy);
            (cx + rx * cos + ry * sin - 0.5, cy - rx * sin + ry * cos - 0.5)
        })
    }

    /// The drawing scaled by (`sx`, `sy`) around anchor (`ax`, `ay`) (bilinear, premultiplied).
    pub fn scaled(&self, ax: f32, ay: f32, sx: f32, sy: f32) -> Raster {
        if !sx.is_finite() || !sy.is_finite() || sx.abs() < 1e-6 || sy.abs() < 1e-6 {
            return Raster::default();
        }
        if (sx - 1.0).abs() < 1e-6 && (sy - 1.0).abs() < 1e-6 {
            return self.clone();
        }
        let Some([x0, y0, x1, y1]) = self.bounds() else {
            return Raster::default();
        };
        let (nx0, nx1) = (ax + (x0 - ax) * sx, ax + (x1 - ax) * sx);
        let (ny0, ny1) = (ay + (y0 - ay) * sy, ay + (y1 - ay) * sy);
        let dx0 = nx0.min(nx1).floor() as i32 - 1;
        let dy0 = ny0.min(ny1).floor() as i32 - 1;
        let dx1 = nx0.max(nx1).ceil() as i32 + 1;
        let dy1 = ny0.max(ny1).ceil() as i32 + 1;
        let nx = (1.0 / sx.abs()).ceil().clamp(1.0, 4.0) as usize;
        let ny = (1.0 / sy.abs()).ceil().clamp(1.0, 4.0) as usize;
        self.resample([x0, y0, x1, y1], [dx0, dy0, dx1, dy1], nx, ny, |ox, oy| {
            (ax + (ox - ax) / sx - 0.5, ay + (oy - ay) / sy - 0.5)
        })
    }

    /// Shared inverse-mapped bilinear resampler (with optional sub-pixel box averaging when downscaling).
    fn resample(&self, src: [f32; 4], out_rect: [i32; 4], nx: usize, ny: usize, inv: impl Fn(f32, f32) -> (f32, f32)) -> Raster {
        let [x0, y0, x1, y1] = src;
        let [dx0, dy0, dx1, dy1] = out_rect;
        let samples = (nx * ny) as f32;
        let mut out = Raster::default();
        for oy in dy0..=dy1 {
            for ox in dx0..=dx1 {
                let mut acc = [0.0f32; 4];
                for syi in 0..ny {
                    let py = oy as f32 + (syi as f32 + 0.5) / ny as f32;
                    for sxi in 0..nx {
                        let px_pos = ox as f32 + (sxi as f32 + 0.5) / nx as f32;
                        let (sx, sy) = inv(px_pos, py);
                        if sx < x0 - 1.0 || sx > x1 || sy < y0 - 1.0 || sy > y1 {
                            continue;
                        }
                        let (ix, iy) = (sx.floor() as i32, sy.floor() as i32);
                        let (tx, ty) = (sx - ix as f32, sy - iy as f32);
                        let (p00, p10, p01, p11) = (self.pixel(ix, iy), self.pixel(ix + 1, iy), self.pixel(ix, iy + 1), self.pixel(ix + 1, iy + 1));
                        let w = [(1.0 - tx) * (1.0 - ty), tx * (1.0 - ty), (1.0 - tx) * ty, tx * ty];
                        for k in 0..4 {
                            acc[k] += p00[k] as f32 * w[0] + p10[k] as f32 * w[1] + p01[k] as f32 * w[2] + p11[k] as f32 * w[3];
                        }
                    }
                }
                let px: [u8; 4] = std::array::from_fn(|k| (acc[k] / samples).round().clamp(0.0, 255.0) as u8);
                if px[3] > 0 {
                    let o = ((oy.rem_euclid(TILE) * TILE + ox.rem_euclid(TILE)) * 4) as usize;
                    out.tile_mut((ox.div_euclid(TILE), oy.div_euclid(TILE))).px[o..o + 4].copy_from_slice(&px);
                }
            }
        }
        out.prune();
        out
    }

    /// Bytes of pixels held (shared tiles counted each time).
    pub fn bytes(&self) -> usize {
        self.tiles.len() * TILE_BYTES
    }
}

/// Pixels of a box of a drawing in one block, for work that reads them all.
#[derive(Clone)]
pub struct Flat {
    /// x0, y0, x1, y1 in canvas px (the ends not included).
    pub rect: [i32; 4],
    /// Premultiplied RGBA8, row by row.
    pub px: Vec<u8>,
}

impl Flat {
    pub fn new(rect: [i32; 4]) -> Flat {
        let (w, h) = ((rect[2] - rect[0]).max(0), (rect[3] - rect[1]).max(0));
        Flat { rect, px: vec![0; w as usize * h as usize * 4] }
    }

    pub fn of(r: &Raster, rect: [i32; 4]) -> Flat {
        let mut f = Flat::new(rect);
        let [x0, y0, x1, y1] = rect;
        for (&(tx, ty), t) in &r.tiles {
            let (lx0, lx1) = ((x0 - tx * TILE).max(0), (x1 - tx * TILE).min(TILE));
            let (ly0, ly1) = ((y0 - ty * TILE).max(0), (y1 - ty * TILE).min(TILE));
            if lx0 >= lx1 {
                continue;
            }
            let n = ((lx1 - lx0) * 4) as usize;
            for ly in ly0..ly1 {
                let (o, i) = (f.index(tx * TILE + lx0, ty * TILE + ly), ((ly * TILE + lx0) * 4) as usize);
                f.px[o..o + n].copy_from_slice(&t.px[i..i + n]);
            }
        }
        f
    }

    #[inline]
    fn index(&self, x: i32, y: i32) -> usize {
        ((y - self.rect[1]) as usize * (self.rect[2] - self.rect[0]) as usize + (x - self.rect[0]) as usize) * 4
    }

    /// Clear outside the box.
    #[inline]
    pub fn get(&self, x: i32, y: i32) -> [u8; 4] {
        let [x0, y0, x1, y1] = self.rect;
        if x < x0 || y < y0 || x >= x1 || y >= y1 {
            return [0; 4];
        }
        let i = self.index(x, y);
        [self.px[i], self.px[i + 1], self.px[i + 2], self.px[i + 3]]
    }

    #[inline]
    pub fn put(&mut self, x: i32, y: i32, p: [u8; 4]) {
        let [x0, y0, x1, y1] = self.rect;
        if x >= x0 && y >= y0 && x < x1 && y < y1 {
            let i = self.index(x, y);
            self.px[i..i + 4].copy_from_slice(&p);
        }
    }

    /// Blended between pixels (their middles are at .5), 0..255.
    #[inline]
    pub fn sample(&self, x: f32, y: f32) -> [f32; 4] {
        let (fx, fy) = (x - 0.5, y - 0.5);
        let (ix, iy) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - ix, fy - iy);
        let (ix, iy) = (ix as i32, iy as i32);
        let (a, b, c, d) = (self.get(ix, iy), self.get(ix + 1, iy), self.get(ix, iy + 1), self.get(ix + 1, iy + 1));
        std::array::from_fn(|k| (a[k] as f32 * (1.0 - tx) + b[k] as f32 * tx) * (1.0 - ty) + (c[k] as f32 * (1.0 - tx) + d[k] as f32 * tx) * ty)
    }

    pub fn to_raster(&self) -> Raster {
        let mut r = Raster::default();
        r.put_flat(self);
        r.prune();
        r
    }
}

/// Where paint may go on a layer: only over what's already drawn on it (alpha lock),
/// and/or only over the drawing of the layer it's clipped to.
#[derive(Debug, Clone, Default)]
pub struct PaintLimit {
    /// Alpha lock: paint changes colors, never how see-through a pixel is.
    pub keep_alpha: bool,
    /// Clipped to the layer below: paint goes only where this has paint.
    pub within: Option<Arc<Raster>>,
    /// Only inside the Lasso's selection.
    pub select: Option<Arc<crate::selection::Selection>>,
}

impl PaintLimit {
    /// How much paint may go at (x, y), 0..1, on a layer that was `base` before painting.
    fn allowed(&self, base: &Raster, x: i32, y: i32) -> f32 {
        let m = self.inside(x, y);
        if self.keep_alpha && m > 0.0 { m * (base.pixel(x, y)[3] as f32 / 255.0) } else { m }
    }

    fn inside(&self, x: i32, y: i32) -> f32 {
        let mut m = self.select.as_ref().map_or(1.0, |s| s.at(x, y));
        if let Some(w) = &self.within
            && m > 0.0
        {
            m *= w.pixel(x, y)[3] as f32 / 255.0;
        }
        m
    }

    /// A pixel changed from `o` to `n` at (x, y), kept to where it may change.
    pub fn held(&self, o: [u8; 4], n: [u8; 4], x: i32, y: i32) -> [u8; 4] {
        if o == n {
            return n;
        }
        let mut m = self.inside(x, y);
        if self.keep_alpha {
            m *= o[3] as f32 / 255.0;
        }
        let v = std::array::from_fn(|c| (o[c] as f32 + (n[c] as f32 - o[c] as f32) * m).round().clamp(0.0, 255.0) as u8);
        if self.keep_alpha { with_alpha_of(o, v) } else { v }
    }
}

/// A pixel painted from `old` to `new`, given back with `old`'s alpha (premultiplied).
fn with_alpha_of(old: [u8; 4], new: [u8; 4]) -> [u8; 4] {
    if old[3] == 0 {
        return [0; 4];
    }
    if new[3] == 0 {
        return old;
    }
    let k = old[3] as f32 / new[3] as f32;
    let c = |v: u8| (v as f32 * k).round().clamp(0.0, old[3] as f32) as u8;
    [c(new[0]), c(new[1]), c(new[2]), old[3]]
}

/// Limits a finished change of a layer (`old` became `new`, e.g. a fill) to `limit`:
/// outside the allowed area `new` goes back to `old`, and alpha lock keeps `old`'s alpha.
pub fn limit_change(old: &Raster, new: &mut Raster, limit: &PaintLimit) {
    let keys: BTreeSet<(i32, i32)> = old.tiles.keys().chain(new.tiles.keys()).copied().collect();
    for at in keys {
        let (a, b) = (old.tile(at).cloned(), new.tile(at).cloned());
        if let (Some(a), Some(b)) = (&a, &b)
            && Arc::ptr_eq(a, b)
        {
            continue;
        }
        let px = |t: &Option<Arc<Tile>>, i: usize| -> [u8; 4] { t.as_ref().map_or([0; 4], |t| [t.px[i], t.px[i + 1], t.px[i + 2], t.px[i + 3]]) };
        let mut out = vec![0u8; TILE_BYTES];
        let mut changed = false;
        for ly in 0..TILE {
            for lx in 0..TILE {
                let i = ((ly * TILE + lx) * 4) as usize;
                let (o, n) = (px(&a, i), px(&b, i));
                let v = limit.held(o, n, at.0 * TILE + lx, at.1 * TILE + ly);
                changed |= v != n;
                out[i..i + 4].copy_from_slice(&v);
            }
        }
        if changed {
            new.tiles.insert(at, Arc::new(Tile::from_bytes(out).expect("a tile")));
        }
    }
    new.prune();
}

// ---------------------------------------------------------------------------------
// Brushes

/// What a stroke does to the pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaintOp {
    Paint,
    Erase,
    Blur,
    Smudge,
    /// Paints with the picture from another spot (see [`Stroke::cloning`]).
    Clone,
    /// Paints with the layer's own pixels, made lighter, sharper…
    Touch(crate::drawing::Touch),
}

/// Everything a stroke needs to know.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrushSpec {
    pub kind: BrushKind,
    pub op: PaintOp,
    /// Straight (not premultiplied) RGBA.
    pub color: [u8; 4],
    /// Diameter in canvas pixels at full pressure.
    pub size: f32,
    /// 0..1.
    pub opacity: f32,
}

/// A pen sample in canvas pixels; pressure 0..1 (a mouse is 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
}

/// Whether a brush answers to pen pressure (kept per brush in [`crate::BrushLibrary`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Pressure {
    /// As the brush was made: some react a lot, some hardly.
    #[default]
    Own,
    /// It does: a brush that hardly reacts gets thin with a light touch.
    On,
    /// It doesn't: every touch counts as full pressure.
    Off,
    /// It does, as set by hand.
    Set(Press),
}

/// How pressing the pen changes a brush: the three sliders behind the Tray's pressure
/// button. Whole percents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Press {
    /// How light a touch is enough: 50 is as the pen says, 100 gets strong right away, 0
    /// needs a hard press.
    pub sensitivity: u8,
    /// How much thinner the lightest touch is: 0 not at all, 100 down to nothing.
    pub size: u8,
    /// How much paler the lightest touch is: 0 not at all, 100 see-through.
    pub opacity: u8,
}

impl Default for Press {
    fn default() -> Self {
        Press { sensitivity: 50, size: 100, opacity: 0 }
    }
}

impl Press {
    /// The pressure a touch of `p` counts as.
    pub fn curve(self, p: f32) -> f32 {
        let p = clean_pressure(p);
        if self.sensitivity == 50 { p } else { p.powf(2f32.powf((50.0 - self.sensitivity.min(100) as f32) / 25.0)) }
    }

    /// Part of the full size (and of the full opacity) left at no pressure.
    fn least(percent: u8) -> f32 {
        1.0 - percent.min(100) as f32 / 100.0
    }

    /// Part of the full size a touch of `p` (as the pen says) paints with.
    pub fn size_at(self, p: f32) -> f32 {
        lerp((Self::least(self.size), 1.0), self.curve(p))
    }

    /// Part of the full opacity a touch of `p` (as the pen says) paints with.
    pub fn opacity_at(self, p: f32) -> f32 {
        lerp((Self::least(self.opacity), 1.0), self.curve(p))
    }

    /// `f` changes with pressure as set here.
    fn put_on(self, f: &mut Feel) {
        f.size.0 = f.size.1 * Self::least(self.size);
        f.alpha.0 = f.alpha.1 * Self::least(self.opacity);
    }

    /// What the sliders stand at for `f`.
    fn of(f: &Feel) -> Press {
        let less = |r: (f32, f32)| ((1.0 - r.0 / r.1.max(1e-3)) * 100.0).round().clamp(0.0, 100.0) as u8;
        Press { sensitivity: 50, size: less(f.size), opacity: less(f.alpha) }
    }
}

/// Evens out the pen's pressure as it comes in. Tablets report it in jumps, which show as
/// lumps along a line; it lets go faster than it presses, so lines still taper.
#[derive(Debug, Clone, Default)]
pub struct EvenPressure(Option<f32>);

impl EvenPressure {
    pub fn next(&mut self, p: f32) -> f32 {
        let p = clean_pressure(p);
        let v = match self.0 {
            None => p,
            Some(was) => was + (p - was) * if p < was { 0.7 } else { 0.45 },
        };
        self.0 = Some(v);
        v
    }
}

impl Pressure {
    pub fn from_switch(on: Option<bool>) -> Pressure {
        match on {
            None => Pressure::Own,
            Some(true) => Pressure::On,
            Some(false) => Pressure::Off,
        }
    }

    /// The pressure a touch of `p` counts as for `spec`'s brush. Every pen point goes
    /// through this first; the stroke itself is told with [`Stroke::with_pressure`].
    pub fn force(self, spec: &BrushSpec, p: f32) -> f32 {
        match self {
            Pressure::Off => 1.0,
            Pressure::Own | Pressure::On => p,
            // A vector line keeps only its points, so its thinnest goes into their pressure.
            Pressure::Set(s) if spec.kind.is_vector() && spec.op == PaintOp::Paint => {
                let least = feel(spec.kind, spec.op).size.0;
                ((s.size_at(p) - least) / (1.0 - least)).clamp(0.0, 1.0)
            }
            Pressure::Set(s) => s.curve(p),
        }
    }

    /// Where the three sliders stand for `custom` (or the built-in brush).
    pub fn press(self, kind: BrushKind, op: PaintOp, custom: Option<&crate::CustomBrush>) -> Press {
        if let Pressure::Set(s) = self {
            return s;
        }
        let mut f = custom.map_or_else(|| feel(kind, op), custom_feel);
        f.press(self);
        Press::of(&f)
    }

    /// `custom` (or the built-in brush) changes clearly with pressure when it's set to this.
    pub fn felt(self, kind: BrushKind, op: PaintOp, custom: Option<&crate::CustomBrush>) -> bool {
        match self {
            Pressure::On | Pressure::Set(_) => true,
            Pressure::Off => false,
            Pressure::Own => custom.map_or_else(|| feel(kind, op), custom_feel).reacts(),
        }
    }
}

/// Size at no pressure of a brush that hardly reacts by itself, once pressure is turned on.
const PRESSED_SIZE: f32 = 0.2;

/// Thinnest radius of a dab, px. Under half a pixel a line gets paler instead of thinner.
const THINNEST: f32 = 0.1;

/// How sharp (percent: 0 soft, 100 sharp) the edge of `custom` or the built-in brush is as
/// it was made; `None` when its edge isn't a plain round one (bristles, a tip picture…).
pub fn edge_made(kind: BrushKind, op: PaintOp, custom: Option<&crate::CustomBrush>) -> Option<u8> {
    let f = custom.map_or_else(|| feel(kind, op), custom_feel);
    (f.edged() && !(kind.is_vector() && op == PaintOp::Paint)).then(|| (f.hardness * 100.0).round().clamp(0.0, 100.0) as u8)
}

/// How a brush's marks are textured.
#[derive(Clone, Copy)]
enum Texture {
    /// Even coverage (with the paper `grain`, if any).
    Plain,
    /// Bristles: streaks running along the stroke, ragged edges, and paint that runs out
    /// as the stroke goes on.
    Bristles {
        /// Bristles across the brush.
        count: f32,
        /// Length of a streak's light and dark runs along the stroke, in brush radii.
        fiber: f32,
        /// How far the edges bite in (fraction of the radius).
        rag: f32,
        /// Paint at the start and once dried out (about 1 = solid, lower = more gaps).
        ink: (f32, f32),
        /// Stroke length, in brush diameters, over which it dries out.
        dry: f32,
    },
    /// Distressed: blotchy holes, torn edges, scratches, splatter and drips.
    Grunge,
    /// Wax on paper: only the paper's raised grain takes color (more of it with pressure).
    Wax,
}

/// How a brush responds: ranges are (at no pressure, at full pressure).
struct Feel {
    size: (f32, f32),
    alpha: (f32, f32),
    /// 0 = soft edge, 1 = hard edge.
    hardness: f32,
    /// Dab spacing, as a fraction of the diameter.
    spacing: f32,
    /// How much paper texture shows through (0..1).
    grain: f32,
    /// Size in px of the paper grain (for `grain` and wax); 0: the fine 2 px grain.
    tooth: f32,
    /// Dabs wander off the line by this fraction of the radius.
    scatter: f32,
    /// `None`: a flat stroke (overlaps within it don't darken). `Some(f)`: dabs build up
    /// at this rate.
    build: Option<f32>,
    texture: Texture,
    /// A picture stamped instead of a round dab (a brush of the user's own), and smaller
    /// copies of it (see [`shrunk`]).
    tip: Option<std::sync::Arc<Vec<crate::BrushTip>>>,
    /// The tip turns with the stroke.
    follow: bool,
    /// Random turn of the tip per dab, 0..1 of a full turn.
    spin: f32,
}

impl Feel {
    /// A light touch looks clearly different from a full one: thinner or paler.
    fn reacts(&self) -> bool {
        self.size.0 <= self.size.1 * 0.6 || self.alpha.0 <= self.alpha.1 * 0.5
    }

    /// Answers to pressure as `p` says.
    fn press(&mut self, p: Pressure) {
        match p {
            Pressure::On if !self.reacts() => self.size.0 = self.size.1 * PRESSED_SIZE,
            Pressure::Set(s) => s.put_on(self),
            _ => {}
        }
    }

    /// A round dab whose edge can be softer or sharper.
    fn edged(&self) -> bool {
        self.tip.is_none() && matches!(self.texture, Texture::Plain | Texture::Wax)
    }
}

/// `tip` and ever smaller copies of it (half, a quarter…), for brushes smaller than the
/// picture: one shrunk a lot at once comes out jagged.
fn shrunk(tip: &crate::BrushTip) -> Vec<crate::BrushTip> {
    let mut all = vec![tip.clone()];
    while let Some(t) = all.last().filter(|t| t.size >= 16 && t.size % 2 == 0) {
        let n = t.size / 2;
        let at = |x: u32, y: u32| t.alpha[(y * t.size + x) as usize] as u32;
        let alpha = (0..n * n).map(|i| (i % n * 2, i / n * 2)).map(|(x, y)| ((at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1) + 2) / 4) as u8).collect();
        all.push(crate::BrushTip { size: n, alpha });
    }
    all
}

/// The settings a brush starts from.
const PLAIN: Feel = Feel { size: (1.0, 1.0), alpha: (1.0, 1.0), hardness: 0.85, spacing: 0.08, grain: 0.0, tooth: 0.0, scatter: 0.0, build: None, texture: Texture::Plain, tip: None, follow: false, spin: 0.0 };

/// A brush of the user's own called `name`, starting with `base`'s settings.
pub(crate) fn custom_from_base(name: &str, base: BrushKind) -> crate::CustomBrush {
    let f = feel(base, PaintOp::Paint);
    crate::CustomBrush {
        name: name.to_string(),
        base,
        min_size: (f.size.0 / f.size.1.max(1e-3)).clamp(0.0, 1.0),
        opacity: (f.alpha.0, f.alpha.1),
        hardness: f.hardness,
        spacing: f.spacing.clamp(0.02, 3.0),
        scatter: f.scatter.clamp(0.0, 1.0),
        grain: f.grain,
        build: f.build.is_some(),
        tip: None,
        follow: false,
        spin: 0.0,
    }
}

/// How `custom` paints: its base brush's texture with its own settings.
fn custom_feel(custom: &crate::CustomBrush) -> Feel {
    let base = feel(custom.base, PaintOp::Paint);
    Feel {
        size: (custom.min_size.clamp(0.0, 1.0), 1.0),
        alpha: custom.opacity,
        hardness: custom.hardness,
        spacing: custom.spacing.clamp(0.02, 3.0),
        grain: custom.grain,
        scatter: custom.scatter,
        build: custom.build.then_some(base.build.unwrap_or(0.6)),
        tip: custom.tip.as_ref().map(|t| std::sync::Arc::new(shrunk(t))),
        follow: custom.follow,
        spin: custom.spin.clamp(0.0, 1.0),
        ..base
    }
}

fn feel(kind: BrushKind, op: PaintOp) -> Feel {
    match op {
        PaintOp::Erase => return Feel { size: (0.5, 1.0), hardness: 1.0, spacing: 0.08, ..PLAIN },
        PaintOp::Blur => return Feel { size: (0.6, 1.0), alpha: (0.3, 0.6), hardness: 0.2, spacing: 0.2, ..PLAIN },
        PaintOp::Smudge => return Feel { size: (0.6, 1.0), alpha: (0.4, 0.8), hardness: 0.4, spacing: 0.1, ..PLAIN },
        PaintOp::Clone => return Feel { size: (0.6, 1.0), hardness: 0.6, spacing: 0.08, ..PLAIN },
        PaintOp::Touch(_) => return Feel { size: (0.6, 1.0), alpha: (0.15, 1.0), hardness: 0.0, spacing: 0.08, ..PLAIN },
        PaintOp::Paint => {}
    }
    match kind {
        BrushKind::Pencil => Feel { size: (0.45, 1.0), alpha: (0.15, 0.95), hardness: 0.85, spacing: 0.12, grain: 0.6, build: Some(0.6), ..PLAIN },
        BrushKind::SoftPencil => Feel { size: (0.6, 1.0), alpha: (0.45, 1.0), hardness: 0.5, spacing: 0.08, grain: 0.85, tooth: 2.5, build: Some(0.7), ..PLAIN },
        BrushKind::ColoredPencil => Feel { size: (0.7, 1.0), alpha: (0.6, 0.95), hardness: 0.88, spacing: 0.07, tooth: 2.6, build: Some(0.35), texture: Texture::Wax, ..PLAIN },
        BrushKind::Ink => Feel { size: (0.05, 1.0), hardness: 1.0, spacing: 0.06, ..PLAIN },
        BrushKind::HardPen => Feel { size: (0.85, 1.0), hardness: 1.0, spacing: 0.04, ..PLAIN },
        BrushKind::SoftPen => Feel { size: (0.55, 1.0), alpha: (0.8, 1.0), hardness: 0.3, spacing: 0.05, ..PLAIN },
        BrushKind::Marker => Feel { size: (0.9, 1.0), alpha: (0.5, 0.6), hardness: 1.0, spacing: 0.08, ..PLAIN },
        BrushKind::Paint => Feel { size: (0.7, 1.0), alpha: (0.85, 1.0), hardness: 0.92, spacing: 0.06, grain: 0.3, ..PLAIN },
        BrushKind::DryBrush => Feel { size: (0.4, 1.0), hardness: 1.0, spacing: 0.08, texture: Texture::Bristles { count: 12.0, fiber: 3.0, rag: 0.3, ink: (1.15, 0.35), dry: 22.0 }, ..PLAIN },
        BrushKind::Bristle => Feel { size: (0.35, 1.0), hardness: 1.0, spacing: 0.06, texture: Texture::Bristles { count: 22.0, fiber: 6.0, rag: 0.12, ink: (0.88, 0.7), dry: 60.0 }, ..PLAIN },
        BrushKind::Airbrush => Feel { alpha: (0.04, 0.2), hardness: 0.0, spacing: 0.08, build: Some(1.0), ..PLAIN },
        BrushKind::Watercolor => Feel { size: (0.8, 1.0), alpha: (0.25, 0.4), hardness: 0.3, spacing: 0.08, grain: 0.15, ..PLAIN },
        BrushKind::Charcoal => Feel { size: (0.6, 1.0), alpha: (0.35, 1.0), hardness: 0.6, spacing: 0.1, grain: 0.85, scatter: 0.12, build: Some(0.7), ..PLAIN },
        BrushKind::Grunge => Feel { size: (0.6, 1.0), hardness: 1.0, spacing: 0.1, texture: Texture::Grunge, ..PLAIN },
        // Turned into pixels only for thumbnails, snapshots and fills (see `vector.rs`).
        BrushKind::VectorPen => Feel { size: (0.15, 1.0), hardness: 1.0, spacing: 0.05, ..PLAIN },
    }
}

/// Radius in canvas px of a dab of `spec`'s brush at `pressure` (0..1).
pub fn brush_radius(spec: &BrushSpec, pressure: f32) -> f32 {
    (spec.size * 0.5 * lerp(feel(spec.kind, spec.op).size, pressure.clamp(0.0, 1.0))).max(THINNEST)
}

/// Pen pressure in 0..1; a pressure that isn't a number counts as none.
pub fn clean_pressure(p: f32) -> f32 {
    if p.is_finite() { p.clamp(0.0, 1.0) } else { 0.0 }
}

fn lerp(r: (f32, f32), t: f32) -> f32 {
    r.0 + (r.1 - r.0) * t
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Repeatable noise in 0..1 for a whole-number point.
fn noise2(x: i32, y: i32, salt: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ salt.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    (h & 0xffff) as f32 / 65535.0
}

/// Smooth noise in 0..1: [`noise2`] at whole-number points, blended between them.
fn vnoise(x: f32, y: f32, salt: u32) -> f32 {
    let (xf, yf) = (x.floor(), y.floor());
    let (tx, ty) = (x - xf, y - yf);
    let (sx, sy) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let (xi, yi) = (xf as i32, yf as i32);
    let n = |a: i32, b: i32| noise2(a, b, salt);
    let top = n(xi, yi) + (n(xi + 1, yi) - n(xi, yi)) * sx;
    let bottom = n(xi, yi + 1) + (n(xi + 1, yi + 1) - n(xi, yi + 1)) * sx;
    top + (bottom - top) * sy
}

/// [`vnoise`] with finer detail on top (three octaves), 0..1.
fn fbm(x: f32, y: f32, salt: u32) -> f32 {
    0.57 * vnoise(x, y, salt) + 0.29 * vnoise(x * 2.03 + 17.1, y * 2.03 - 5.3, salt + 1) + 0.14 * vnoise(x * 4.11 - 3.7, y * 4.11 + 9.2, salt + 2)
}

/// Paper texture: smooth-ish noise at 2 px.
fn paper(x: i32, y: i32) -> f32 {
    let (a, b) = (noise2(x >> 1, y >> 1, 7), noise2((x + 1) >> 1, (y + 1) >> 1, 7));
    0.5 * (a + b)
}

/// A stroke being painted. Feed it pen samples with [`Stroke::add`] and end it with
/// [`Stroke::finish`]; it paints into the raster it's given (which must start as a copy
/// of `base`).
pub struct Stroke {
    pub(crate) spec: BrushSpec,
    feel: Feel,
    /// The layer as it was before the stroke.
    pub(crate) base: Raster,
    /// Stroke coverage per pixel so far (paint and erase).
    mask: HashMap<(i32, i32), Box<[f32]>>,
    /// The pen, and with symmetry its copies: where each goes, and how it's getting on.
    pub(crate) pens: Vec<(crate::guides::Copy6, Pen)>,
    /// The one being drawn with.
    pen: Pen,
    dabs: u32,
    /// Clone: the picture painted with, and how far from the pen it's taken.
    pub(crate) source: Option<(Arc<Raster>, [i32; 2])>,
    pub(crate) dirty: BTreeSet<(i32, i32)>,
    /// Canvas size; nothing is painted outside it.
    pub(crate) w: i32,
    pub(crate) h: i32,
    /// Where paint may go (alpha lock, clipping to the layer below).
    pub(crate) limit: Option<PaintLimit>,
    /// Paints whole pixels instead of dabs (see [`crate::pixel`]).
    pub(crate) pixels: Option<crate::pixel::Trail>,
}

/// Where a pen is along its stroke.
#[derive(Clone)]
pub(crate) struct Pen {
    last: Option<Point>,
    /// Distance walked since the last dab.
    carry: f32,
    /// Length of the stroke so far, to the last pen sample.
    travelled: f32,
    /// Which way the pen is moving (unit vector).
    dir: (f32, f32),
    /// Textured brushes wait for the pen to move before the first dab, so its streaks
    /// run the way the stroke does.
    pending: Option<Point>,
    /// Color carried by the smudge tool (premultiplied, 0..1).
    carried: Option<[f32; 4]>,
}

const FRESH: Pen = Pen { last: None, carry: 0.0, travelled: 0.0, dir: (1.0, 0.0), pending: None, carried: None };

impl Stroke {
    pub fn new(spec: BrushSpec, base: &Raster, w: u32, h: u32) -> Self {
        Stroke {
            feel: feel(spec.kind, spec.op),
            spec,
            base: base.clone(),
            mask: HashMap::new(),
            pens: vec![([1.0, 0.0, 0.0, 0.0, 1.0, 0.0], FRESH)],
            pen: FRESH,
            dabs: 0,
            source: None,
            dirty: BTreeSet::new(),
            w: w as i32,
            h: h as i32,
            limit: None,
            pixels: None,
        }
    }

    /// Paints whole pixels with the pixel pen (blur and smudge stay as they are).
    pub fn with_pixels(mut self, pen: Option<crate::pixel::PixelPen>) -> Self {
        self.pixels = pen.filter(|_| !matches!(self.spec.op, PaintOp::Blur | PaintOp::Smudge)).map(crate::pixel::Trail::new);
        self
    }

    /// Draws with these copies of the pen at once (symmetry; see [`crate::Guides::copies`]).
    pub fn with_copies(mut self, copies: Vec<crate::guides::Copy6>) -> Self {
        if !copies.is_empty() && self.source.is_none() {
            self.pens = copies.into_iter().map(|m| (m, FRESH)).collect();
        }
        self
    }

    /// Paints with `picture` as it is `by` px away from the pen (a [`PaintOp::Clone`] stroke).
    pub fn cloning(mut self, picture: Arc<Raster>, by: [i32; 2]) -> Self {
        self.source = Some((picture, by));
        self.pens.truncate(1);
        self
    }

    /// The eraser rubs with the brush's own texture instead of a plain round tip.
    pub fn textured(mut self, custom: Option<&crate::CustomBrush>) -> Self {
        if self.spec.op == PaintOp::Erase && !self.spec.kind.is_vector() {
            self.feel = custom.map_or_else(|| feel(self.spec.kind, PaintOp::Paint), custom_feel);
        }
        self
    }

    /// Paints only where `limit` allows (see [`PaintLimit`]).
    pub fn with_limit(mut self, limit: Option<PaintLimit>) -> Self {
        self.limit = limit;
        self
    }

    /// After a dab in the box (x0, y0, x1, y1): alpha lock gives every pixel back the
    /// alpha it had before the stroke.
    fn keep_alpha(&self, out: &mut Raster, (x0, y0, x1, y1): (i32, i32, i32, i32)) {
        if !self.limit.as_ref().is_some_and(|l| l.keep_alpha) {
            return;
        }
        for y in y0..y1 {
            for x in x0..x1 {
                let (o, n) = (self.base.pixel(x, y), out.pixel(x, y));
                if o == n {
                    continue;
                }
                let v = with_alpha_of(o, n);
                if v != n {
                    let i = ((y.rem_euclid(TILE) * TILE + x.rem_euclid(TILE)) * 4) as usize;
                    out.tile_mut((x.div_euclid(TILE), y.div_euclid(TILE))).px[i..i + 4].copy_from_slice(&v);
                }
            }
        }
    }

    /// Tiles changed since the last call.
    pub fn take_dirty(&mut self) -> Vec<(i32, i32)> {
        std::mem::take(&mut self.dirty).into_iter().collect()
    }

    /// Paints with the user's own brush `custom` (painting strokes only): its settings,
    /// and its tip image if it has one.
    pub fn with_brush(mut self, custom: Option<&crate::CustomBrush>) -> Self {
        if let Some(c) = custom.filter(|_| self.spec.op == PaintOp::Paint) {
            self.feel = custom_feel(c);
        }
        self
    }

    /// Pen pressure turned on for this brush, set by hand, or left as it was made. (Off is
    /// up to the points: see [`Pressure::force`].) Comes after the brush is chosen.
    pub fn with_pressure(mut self, p: Pressure) -> Self {
        self.feel.press(p);
        self
    }

    /// How sharp the edge is, percent (`None`: as the brush was made). Comes after the
    /// brush is chosen; only for brushes that have one (see [`edge_made`]).
    pub fn with_edge(mut self, sharp: Option<u8>) -> Self {
        if let Some(e) = sharp.filter(|_| self.feel.edged()) {
            self.feel.hardness = e.min(100) as f32 / 100.0;
        }
        self
    }

    /// Radius of a dab at `pressure`, canvas px.
    pub fn radius(&self, pressure: f32) -> f32 {
        (self.spec.size * 0.5 * lerp(self.feel.size, pressure.clamp(0.0, 1.0))).max(THINNEST)
    }

    /// The brush's texture follows the stroke's direction.
    fn directional(&self) -> bool {
        if self.feel.tip.is_some() {
            return self.feel.follow;
        }
        matches!(self.feel.texture, Texture::Bristles { .. } | Texture::Grunge)
    }

    /// Adds a pen sample: dabs are painted along the way from the previous one.
    pub fn add(&mut self, out: &mut Raster, p: Point) {
        if !(p.x.is_finite() && p.y.is_finite()) {
            return;
        }
        let p = Point { pressure: clean_pressure(p.pressure), ..p };
        if self.pixels.is_some() {
            crate::pixel::add(self, out, p);
            return;
        }
        self.each_pen(|s, m| {
            let (x, y) = crate::guides::place(m, p.x, p.y);
            s.step(out, Point { x, y, ..p });
        });
    }

    fn each_pen(&mut self, mut f: impl FnMut(&mut Self, &crate::guides::Copy6)) {
        for i in 0..self.pens.len() {
            let m = self.pens[i].0;
            std::mem::swap(&mut self.pen, &mut self.pens[i].1);
            f(self, &m);
            std::mem::swap(&mut self.pen, &mut self.pens[i].1);
        }
    }

    /// One pen moves to `p`.
    fn step(&mut self, out: &mut Raster, p: Point) {
        let Some(last) = self.pen.last else {
            if self.directional() {
                self.pen.pending = Some(p);
            } else {
                self.dab(out, p, 0.0);
            }
            self.pen.last = Some(p);
            return;
        };
        let (dx, dy) = (p.x - last.x, p.y - last.y);
        let dist = (dx * dx + dy * dy).sqrt();
        if dist < 1e-3 {
            return;
        }
        self.pen.dir = (dx / dist, dy / dist);
        if let Some(first) = self.pen.pending.take() {
            self.dab(out, first, 0.0);
        }
        let mut walked = 0.0;
        loop {
            let t = walked / dist;
            let pressure = last.pressure + (p.pressure - last.pressure) * t;
            let step = (self.radius(pressure) * 2.0 * self.feel.spacing).max(0.5);
            let next = walked + step - self.pen.carry;
            if next > dist {
                self.pen.carry += dist - walked;
                break;
            }
            walked = next;
            self.pen.carry = 0.0;
            let t = walked / dist;
            let q = Point { x: last.x + dx * t, y: last.y + dy * t, pressure: last.pressure + (p.pressure - last.pressure) * t };
            self.dab(out, q, self.pen.travelled + walked);
        }
        self.pen.travelled += dist;
        self.pen.last = Some(p);
    }

    /// The pen lifted: paints what's still waiting (a tap with a textured brush).
    pub fn finish(&mut self, out: &mut Raster) {
        self.each_pen(|s, _| {
            if let Some(p) = s.pen.pending.take() {
                s.dab(out, p, 0.0);
            }
        });
    }

    /// One dab at `p`, `at` px along the stroke.
    fn dab(&mut self, out: &mut Raster, p: Point, at: f32) {
        self.dabs += 1;
        let r = self.radius(p.pressure);
        let alpha = self.spec.opacity.clamp(0.0, 1.0) * lerp(self.feel.alpha, p.pressure);
        let (mut cx, mut cy) = (p.x, p.y);
        if self.feel.scatter > 0.0 {
            cx += (noise2(self.dabs as i32, 1, 3) - 0.5) * 2.0 * self.feel.scatter * r;
            cy += (noise2(self.dabs as i32, 2, 3) - 0.5) * 2.0 * self.feel.scatter * r;
        }
        // A tip image's square reaches into its corners, beyond the round dab.
        let reach = if self.feel.tip.is_some() { std::f32::consts::SQRT_2 } else { 1.0 };
        let x0 = ((cx - r * reach - 1.0).floor() as i32).max(0);
        let y0 = ((cy - r * reach - 1.0).floor() as i32).max(0);
        let x1 = ((cx + r * reach + 1.0).ceil() as i32).min(self.w);
        let y1 = ((cy + r * reach + 1.0).ceil() as i32).min(self.h);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let (hard, grain, tooth, texture, pressure) = (self.feel.hardness, self.feel.grain, self.feel.tooth, self.feel.texture, p.pressure);
        let (dx, dy) = self.pen.dir;
        // A tip image: turned with the stroke and/or at random, sized to the brush.
        let tips = self.feel.tip.clone();
        let tip = tips.as_ref().map(|all| &all[((all[0].size as f32 / (2.0 * r)).log2().round().max(0.0) as usize).min(all.len() - 1)]);
        let mut turn = if self.feel.follow { dy.atan2(dx) } else { 0.0 };
        if self.feel.spin > 0.0 {
            turn += (noise2(self.dabs as i32, 3, 5) - 0.5) * self.feel.spin * std::f32::consts::TAU;
        }
        let (sin, cos) = turn.sin_cos();
        let paper_at = |x: i32, y: i32| if tooth > 0.0 { fbm(x as f32 / tooth, y as f32 / tooth, 7) } else { paper(x, y) };
        // The edge fades over `band` px, but over one pixel at least, and then across the
        // dab's true outline: sharp without being jagged, at any size.
        let band = (1.0 - hard.clamp(0.0, 1.0)) * r;
        let crisp = (2.0 - band).clamp(0.0, 1.0);
        let (outer, fade) = (r + 0.5 * crisp, band.max(1.0));
        // Coverage of the dab at a pixel (0..1).
        let covers = |x: i32, y: i32| -> f32 {
            let (fx, fy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let d = (fx * fx + fy * fy).sqrt();
            if d > r * reach + 0.5 {
                return 0.0;
            }
            if let Some(tip) = tip {
                // Into the tip's own square (turned back by `turn`).
                let (lx, ly) = (fx * cos + fy * sin, -fx * sin + fy * cos);
                let c = tip.sample(lx / (2.0 * r) + 0.5, ly / (2.0 * r) + 0.5);
                let g = if grain > 0.0 { 1.0 - grain * (1.0 - paper_at(x, y)).powf(0.7) } else { 1.0 };
                return c * g;
            }
            // Where the pixel is in the stroke: `u` px along it, `v` across (-1..1 edge to edge).
            let u = at + fx * dx + fy * dy;
            let across = fy * dx - fx * dy;
            let v = (across / r).clamp(-1.0, 1.0);
            let side = if across < 0.0 { 0.0 } else { 7.3 };
            match texture {
                Texture::Plain | Texture::Wax => {
                    let t = ((outer - d) / fade).clamp(0.0, 1.0);
                    let edge = lerp((t * t * (3.0 - 2.0 * t), t), crisp);
                    let g = if grain > 0.0 { 1.0 - grain * (1.0 - paper_at(x, y)).powf(0.7) } else { 1.0 };
                    // Wax: the paper's valleys stay bare, fewer of them with more pressure.
                    let wax = if matches!(texture, Texture::Wax) { ((0.25 + 0.4 * pressure - paper_at(x, y)) / 0.2 + 0.5).clamp(0.0, 1.0) } else { 1.0 };
                    (edge * g * wax).max(0.0)
                }
                Texture::Bristles { count, fiber, rag, ink, dry } => {
                    let bite = rag * (0.55 * fbm(u / (r * 0.9), side, 21) + 0.45 * vnoise(u / (r * 0.12), side, 22));
                    let edge = (r * (1.0 - bite) - d + 0.5).clamp(0.0, 1.0);
                    if edge <= 0.0 {
                        return 0.0;
                    }
                    // Each bristle carries its own paint; streaks run along the stroke.
                    let lane = (v + 1.0) * 0.5 * count;
                    let bristle = vnoise(lane, 0.5, 23);
                    let streak = vnoise(u / (r * fiber), lane * 1.7, 24);
                    let paint = lerp(ink, (u / (dry * 2.0 * r)).clamp(0.0, 1.0)) * (0.7 + 0.3 * pressure);
                    // The edges run dry first.
                    let scratch = vnoise(u / (r * 0.35), lane * 3.0, 25);
                    let need = 0.45 * bristle + 0.35 * streak + 0.2 * scratch + 0.25 * v.abs().powi(3);
                    edge * ((paint - need) / 0.08 + 0.5).clamp(0.0, 1.0)
                }
                Texture::Grunge => {
                    let bite = 0.35 * fbm(u / (r * 0.5), side, 31) + 0.15 * vnoise(u / (r * 0.07), side, 32);
                    let edge = (r * (1.0 - bite) - d + 0.5).clamp(0.0, 1.0);
                    if edge <= 0.0 {
                        return 0.0;
                    }
                    // Blotchy holes (fixed on the canvas) and scratches along the stroke.
                    let blotch = fbm(x as f32 / (r * 0.45), y as f32 / (r * 0.45), 33);
                    let scratch = vnoise(u / (r * 2.5), (v + 1.0) * 5.0, 34);
                    edge * (1.0 - smoothstep(0.64, 0.72, blotch)) * (1.0 - smoothstep(0.78, 0.84, scratch))
                }
            }
        };
        // A dab narrower than a pixel covers only part of it.
        let cover = |x: i32, y: i32| covers(x, y).min(2.0 * r);
        // Alpha lock and clipping: less paint where less is allowed. (Worked out first:
        // the dab then changes `self`.)
        let limited: Option<Vec<f32>> = self.limit.as_ref().map(|l| {
            let base = &self.base;
            (y0..y1)
                .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let c = cover(x, y);
                    if c > 0.0 { c * l.allowed(base, x, y) } else { 0.0 }
                })
                .collect()
        });
        let bw = x1 - x0;
        let from_limited = |x: i32, y: i32| limited.as_ref().map_or(0.0, |v| v[((y - y0) * bw + (x - x0)) as usize]);
        let cover: &dyn Fn(i32, i32) -> f32 = if limited.is_some() { &from_limited } else { &cover };
        match self.spec.op {
            PaintOp::Paint | PaintOp::Erase | PaintOp::Clone | PaintOp::Touch(_) => self.dab_masked(out, (x0, y0, x1, y1), alpha, cover),
            PaintOp::Blur => self.dab_blur(out, (x0, y0, x1, y1), alpha, cover),
            PaintOp::Smudge => self.dab_smudge(out, (x0, y0, x1, y1), alpha, cover),
        }
        self.keep_alpha(out, (x0, y0, x1, y1));
        if matches!(texture, Texture::Grunge) && self.feel.tip.is_none() && self.spec.op == PaintOp::Paint {
            self.grunge_extras(out, cx, cy, r, alpha);
        }
    }

    /// Grunge: splatter around the stroke, and now and then a drip running down.
    fn grunge_extras(&mut self, out: &mut Raster, cx: f32, cy: f32, r: f32, alpha: f32) {
        let k = self.dabs as i32;
        let rnd = |i: i32| noise2(k, i, 41);
        if rnd(0) < 0.3 {
            let a = rnd(1) * std::f32::consts::TAU;
            let dist = r * (1.05 + 1.8 * rnd(2).powi(2));
            let rad = (r * (0.03 + 0.13 * rnd(3).powi(3))).max(0.6);
            let (sx, sy) = (cx + a.cos() * dist, cy + a.sin() * dist);
            let dot = |x: i32, y: i32| (rad - (x as f32 + 0.5 - sx).hypot(y as f32 + 0.5 - sy) + 0.5).clamp(0.0, 1.0);
            self.shape(out, [sx - rad, sy - rad, sx + rad, sy + rad], alpha, &dot);
        }
        if rnd(4) < 0.05 {
            let x = cx + (rnd(5) - 0.5) * 1.4 * r;
            let top = cy + r * 0.4;
            let len = r * (0.8 + 3.5 * rnd(6).powi(2));
            let w = (r * (0.05 + 0.08 * rnd(7))).max(0.7);
            let blob = w * 1.6;
            let bottom = top + len;
            // A thin run that thickens toward its drop.
            let drip = |px: i32, py: i32| {
                let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
                let t = ((fy - top) / len).clamp(0.0, 1.0);
                let run = w * (0.6 + 0.4 * t) - (fx - x).hypot(fy - top - t * len) + 0.5;
                let drop = blob - (fx - x).hypot(fy - bottom) + 0.5;
                run.max(drop).clamp(0.0, 1.0)
            };
            self.shape(out, [x - blob, top, x + blob, bottom + blob], alpha, &drip);
        }
    }

    /// Paints all of `area` with the color, evenly whatever the brush.
    pub(crate) fn fill_area(&mut self, out: &mut Raster, area: &crate::Selection) {
        let Some(b) = area.bounds() else { return };
        let build = self.feel.build.take();
        self.shape(out, b, self.spec.opacity.clamp(0.0, 1.0), &|x, y| area.at(x, y));
        self.feel.build = build;
    }

    /// Paints an extra shape (inside the box [x0, y0, x1, y1]) into the stroke.
    pub(crate) fn shape(&mut self, out: &mut Raster, b: [f32; 4], alpha: f32, cover: &dyn Fn(i32, i32) -> f32) {
        let x0 = ((b[0] - 1.0).floor() as i32).max(0);
        let y0 = ((b[1] - 1.0).floor() as i32).max(0);
        let x1 = ((b[2] + 1.0).ceil() as i32).min(self.w);
        let y1 = ((b[3] + 1.0).ceil() as i32).min(self.h);
        if x0 < x1 && y0 < y1 {
            match self.limit.clone() {
                None => self.dab_masked(out, (x0, y0, x1, y1), alpha, cover),
                Some(l) => {
                    let base = self.base.clone();
                    let limited = |x: i32, y: i32| {
                        let c = cover(x, y);
                        if c > 0.0 { c * l.allowed(&base, x, y) } else { 0.0 }
                    };
                    self.dab_masked(out, (x0, y0, x1, y1), alpha, &limited);
                    self.keep_alpha(out, (x0, y0, x1, y1));
                }
            }
        }
    }

    fn dab_masked(&mut self, out: &mut Raster, (x0, y0, x1, y1): (i32, i32, i32, i32), alpha: f32, cover: &dyn Fn(i32, i32) -> f32) {
        let c = self.spec.color;
        let ca = c[3] as f32 / 255.0;
        let src = [c[0] as f32 / 255.0 * ca, c[1] as f32 / 255.0 * ca, c[2] as f32 / 255.0 * ca, ca];
        let erase = self.spec.op == PaintOp::Erase;
        if let PaintOp::Touch(t) = self.spec.op {
            self.touch_up(t, (x0, y0, x1, y1));
        }
        let source = self.source.clone();
        let build = self.feel.build;
        let touch = matches!(self.spec.op, PaintOp::Touch(_));
        for ty in y0.div_euclid(TILE)..=(y1 - 1).div_euclid(TILE) {
            for tx in x0.div_euclid(TILE)..=(x1 - 1).div_euclid(TILE) {
                let at = (tx, ty);
                let mask = self.mask.entry(at).or_insert_with(|| vec![0.0f32; TILE_PX].into_boxed_slice());
                let base = self.base.tiles.get(&at).cloned();
                let (lx0, ly0) = ((x0 - tx * TILE).max(0), (y0 - ty * TILE).max(0));
                let (lx1, ly1) = ((x1 - tx * TILE).min(TILE), (y1 - ty * TILE).min(TILE));
                let mut writes: Vec<(usize, [u8; 4])> = Vec::new();
                for ly in ly0..ly1 {
                    for lx in lx0..lx1 {
                        let (x, y) = (tx * TILE + lx, ty * TILE + ly);
                        let a = alpha * cover(x, y);
                        if a <= 0.0 {
                            continue;
                        }
                        let i = (ly * TILE + lx) as usize;
                        let m = mask[i];
                        let nm = match build {
                            None => m.max(a),
                            Some(f) => m + a * f * (1.0 - m),
                        };
                        if nm <= m + 1e-4 {
                            continue;
                        }
                        mask[i] = nm;
                        let b = match &base {
                            Some(t) => [t.px[i * 4], t.px[i * 4 + 1], t.px[i * 4 + 2], t.px[i * 4 + 3]],
                            None => [0; 4],
                        };
                        let px = if erase {
                            let k = 1.0 - nm;
                            [b[0] as f32 * k, b[1] as f32 * k, b[2] as f32 * k, b[3] as f32 * k]
                        } else {
                            let src = match &source {
                                Some((r, by)) => r.pixel(x + by[0], y + by[1]).map(|v| v as f32 / 255.0),
                                None => src,
                            };
                            let sa = src[3] * nm;
                            // Touching up swaps colors for colors, also on see-through edges.
                            let k = 1.0 - if touch { nm } else { sa };
                            [src[0] * nm * 255.0 + b[0] as f32 * k, src[1] * nm * 255.0 + b[1] as f32 * k, src[2] * nm * 255.0 + b[2] as f32 * k, sa * 255.0 + b[3] as f32 * k]
                        };
                        if erase && b[3] == 0 {
                            continue;
                        }
                        writes.push((i, px.map(|v| v.round().clamp(0.0, 255.0) as u8)));
                    }
                }
                if !writes.is_empty() {
                    let t = out.tile_mut(at);
                    for (i, px) in writes {
                        t.px[i * 4..i * 4 + 4].copy_from_slice(&px);
                    }
                    self.dirty.insert(at);
                }
            }
        }
    }

    /// Makes the tiles in a box ready to be painted with: the layer as it was before the
    /// stroke, adjusted. Each is made once, when the brush first reaches it.
    fn touch_up(&mut self, what: crate::drawing::Touch, (x0, y0, x1, y1): (i32, i32, i32, i32)) {
        let (id, values) = what.adjustment();
        let a = crate::adjust::find(id).expect("in the list");
        let made = &mut self.source.get_or_insert_with(|| (Arc::new(Raster::default()), [0, 0])).0;
        // Sharpening looks at the pixels around too.
        let edge = 6;
        for ty in y0.div_euclid(TILE)..=(y1 - 1).div_euclid(TILE) {
            for tx in x0.div_euclid(TILE)..=(x1 - 1).div_euclid(TILE) {
                if made.tiles.contains_key(&(tx, ty)) || !self.base.tiles.contains_key(&(tx, ty)) {
                    continue;
                }
                let f = Flat::of(&self.base, [tx * TILE - edge, ty * TILE - edge, (tx + 1) * TILE + edge, (ty + 1) * TILE + edge]);
                let side = (TILE + edge * 2) as usize;
                let mut img = halos_effects::Image { w: side, h: side, px: f.px.chunks_exact(4).map(|p| std::array::from_fn(|k| p[k] as f32 / 255.0)).collect() };
                a.work(&mut img, values);
                let mut px = Vec::with_capacity(TILE_BYTES);
                for y in edge as usize..side - edge as usize {
                    for x in edge as usize..side - edge as usize {
                        // It changes colors, never how see-through they are.
                        let alpha = f.px[(y * side + x) * 4 + 3];
                        let p = img.px[y * side + x];
                        px.extend([0, 1, 2].map(|k| (p[k] * 255.0).round().clamp(0.0, alpha as f32) as u8));
                        px.push(alpha);
                    }
                }
                Arc::make_mut(made).put_tile((tx, ty), px);
            }
        }
    }

    /// Reads a block of pixels (premultiplied, 0..1) from `out`, with a 1 px border.
    fn read_block(out: &Raster, x0: i32, y0: i32, x1: i32, y1: i32) -> (Vec<[f32; 4]>, i32) {
        let bw = x1 - x0 + 2;
        let mut v = Vec::with_capacity((bw * (y1 - y0 + 2)) as usize);
        for y in y0 - 1..=y1 {
            for x in x0 - 1..=x1 {
                let p = out.pixel(x, y);
                v.push([p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0, p[3] as f32 / 255.0]);
            }
        }
        (v, bw)
    }

    fn write_px(&mut self, out: &mut Raster, x: i32, y: i32, p: [f32; 4]) {
        let at = (x.div_euclid(TILE), y.div_euclid(TILE));
        let i = ((y.rem_euclid(TILE) * TILE + x.rem_euclid(TILE)) * 4) as usize;
        let t = out.tile_mut(at);
        for (o, v) in t.px[i..i + 4].iter_mut().zip(p) {
            *o = (v * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        self.dirty.insert(at);
    }

    fn dab_blur(&mut self, out: &mut Raster, (x0, y0, x1, y1): (i32, i32, i32, i32), alpha: f32, cover: &dyn Fn(i32, i32) -> f32) {
        let (block, bw) = Self::read_block(out, x0, y0, x1, y1);
        let at = |x: i32, y: i32| block[((y - y0 + 1) * bw + (x - x0 + 1)) as usize];
        for y in y0..y1 {
            for x in x0..x1 {
                let a = alpha * cover(x, y);
                if a <= 0.0 {
                    continue;
                }
                let mut sum = [0.0f32; 4];
                for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (0, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                    let p = at(x + dx, y + dy);
                    for k in 0..4 {
                        sum[k] += p[k] / 9.0;
                    }
                }
                let cur = at(x, y);
                if cur == sum {
                    continue;
                }
                let mixed = std::array::from_fn(|k| cur[k] + (sum[k] - cur[k]) * a);
                self.write_px(out, x, y, mixed);
            }
        }
    }

    fn dab_smudge(&mut self, out: &mut Raster, (x0, y0, x1, y1): (i32, i32, i32, i32), alpha: f32, cover: &dyn Fn(i32, i32) -> f32) {
        let (block, bw) = Self::read_block(out, x0, y0, x1, y1);
        let at = |x: i32, y: i32| block[((y - y0 + 1) * bw + (x - x0 + 1)) as usize];
        // Color under the dab, weighted by its coverage.
        let (mut under, mut wsum) = ([0.0f32; 4], 0.0);
        for y in y0..y1 {
            for x in x0..x1 {
                let c = cover(x, y);
                if c > 0.0 {
                    let p = at(x, y);
                    for k in 0..4 {
                        under[k] += p[k] * c;
                    }
                    wsum += c;
                }
            }
        }
        if wsum <= 0.0 {
            return;
        }
        under = under.map(|v| v / wsum);
        let Some(carried) = self.pen.carried else {
            // The first dab only picks up color.
            self.pen.carried = Some(under);
            return;
        };
        for y in y0..y1 {
            for x in x0..x1 {
                let a = alpha * cover(x, y);
                if a <= 0.0 {
                    continue;
                }
                let cur = at(x, y);
                let mixed: [f32; 4] = std::array::from_fn(|k| cur[k] + (carried[k] - cur[k]) * a);
                if mixed == cur {
                    continue;
                }
                self.write_px(out, x, y, mixed);
            }
        }
        // Keep most of the carried color, pick up some of what's here.
        self.pen.carried = Some(std::array::from_fn(|k| carried[k] * 0.85 + under[k] * 0.15));
    }
}

/// Steadies pen points as they come in.
///
/// Stabilizer (`string` px): the brush trails the pen on a string and moves only when the
/// pen pulls it tight, so wobbles shorter than the string never reach the canvas. The
/// line lags behind the pen by the string's length.
///
/// Weighted (`weight` px): each point moves only part of the way to the pen: a little for
/// small jitters, nearly all the way for real movement. Lines steady without trailing.
#[derive(Debug, Clone, Default)]
pub struct Steady {
    string: f32,
    weight: f32,
    avg: Option<(f32, f32)>,
    brush: Option<(f32, f32)>,
    last: Option<Point>,
}

impl Steady {
    pub fn new(string: f32, weight: f32) -> Self {
        Steady { string: string.max(0.0), weight: weight.max(0.0), ..Default::default() }
    }

    /// The point to draw for pen point `p`, or `None` while the brush stays put.
    pub fn next(&mut self, p: Point) -> Option<Point> {
        self.last = Some(p);
        let (mut x, mut y) = (p.x, p.y);
        if self.weight > 0.0 {
            if let Some((ax, ay)) = self.avg {
                let d = ((x - ax).powi(2) + (y - ay).powi(2)).sqrt();
                let k = 1.0 - (-d / self.weight).exp();
                x = ax + (x - ax) * k;
                y = ay + (y - ay) * k;
            }
            self.avg = Some((x, y));
        }
        if self.string > 0.0 {
            if let Some((bx, by)) = self.brush {
                let d = ((x - bx).powi(2) + (y - by).powi(2)).sqrt();
                if d <= self.string {
                    return None;
                }
                let t = (d - self.string) / d;
                x = bx + (x - bx) * t;
                y = by + (y - by) * t;
            }
            self.brush = Some((x, y));
        }
        Some(Point { x, y, pressure: p.pressure })
    }

    /// When the pen lifts: weighted paint ends where the pen did (no gap at the end).
    /// The stabilizer's line stays where the string left it.
    pub fn finish(&mut self) -> Option<Point> {
        if self.weight > 0.0 && self.string == 0.0 { self.last.take() } else { None }
    }
}

/// Rounds pen samples into a curve as they come in. The pen is sampled a few hundred
/// times a second, so a fast stroke is a chain of straight pieces with corners; each corner
/// becomes a curve through the middles of its two pieces (a quadratic Bézier), and the
/// curve is cut into short pieces for the brush. It lags half a sample behind the pen;
/// [`finish`](Self::finish) draws the rest when it lifts.
#[derive(Debug, Clone, Default)]
pub struct PenCurve {
    /// The last pen sample (the corner of the next curve).
    corner: Option<Point>,
    /// Where the next curve starts.
    from: Option<Point>,
}

impl PenCurve {
    /// Adds a pen sample; the points to draw are pushed onto `out`.
    pub fn push(&mut self, p: Point, out: &mut Vec<Point>) {
        let Some(c) = self.corner else {
            self.corner = Some(p);
            self.from = Some(p);
            out.push(p);
            return;
        };
        if (p.x - c.x).hypot(p.y - c.y) < 0.2 {
            return;
        }
        let a = self.from.unwrap_or(c);
        let m = Point { x: (c.x + p.x) * 0.5, y: (c.y + p.y) * 0.5, pressure: (c.pressure + p.pressure) * 0.5 };
        let len = (c.x - a.x).hypot(c.y - a.y) + (m.x - c.x).hypot(m.y - c.y);
        let n = (len / 1.5).ceil().clamp(1.0, 64.0) as usize;
        for k in 1..=n {
            let t = k as f32 / n as f32;
            let (u0, u1, u2) = ((1.0 - t) * (1.0 - t), 2.0 * (1.0 - t) * t, t * t);
            out.push(Point { x: u0 * a.x + u1 * c.x + u2 * m.x, y: u0 * a.y + u1 * c.y + u2 * m.y, pressure: u0 * a.pressure + u1 * c.pressure + u2 * m.pressure });
        }
        self.from = Some(m);
        self.corner = Some(p);
    }

    /// The pen lifted: the line goes on to where it lifted.
    pub fn finish(&mut self, out: &mut Vec<Point>) {
        if let (Some(a), Some(p)) = (self.from.take(), self.corner.take())
            && a != p
        {
            out.push(p);
        }
    }
}

/// A smooth curve through `points` (Catmull-Rom), for strokes given as a few points.
pub fn smooth(points: &[Point]) -> Vec<Point> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut out = Vec::new();
    for i in 0..points.len() - 1 {
        let p0 = points[i.saturating_sub(1)];
        let (p1, p2) = (points[i], points[i + 1]);
        let p3 = points[(i + 2).min(points.len() - 1)];
        let len = ((p2.x - p1.x).powi(2) + (p2.y - p1.y).powi(2)).sqrt();
        let steps = ((len / 3.0).ceil() as usize).clamp(1, 200);
        for k in 0..steps {
            let t = k as f32 / steps as f32;
            let (t2, t3) = (t * t, t * t * t);
            let cr = |a: f32, b: f32, c: f32, d: f32| 0.5 * (2.0 * b + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (-a + 3.0 * b - 3.0 * c + d) * t3);
            out.push(Point { x: cr(p0.x, p1.x, p2.x, p3.x), y: cr(p0.y, p1.y, p2.y, p3.y), pressure: p1.pressure + (p2.pressure - p1.pressure) * t });
        }
    }
    out.push(*points.last().expect("3+ points"));
    out
}

/// A PNG file of straight RGBA8 pixels.
pub fn png(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    fn crc(data: &[u8]) -> u32 {
        let mut c = 0xffff_ffffu32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let c = crc(&out[start..]);
        out.extend_from_slice(&c.to_be_bytes());
    }
    let mut raw = Vec::with_capacity((w * h * 4 + h) as usize);
    for row in rgba.chunks_exact((w * 4) as usize).take(h as usize) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6));
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Paints a whole stroke through `points` onto `r` (canvas `w`×`h`).
pub fn paint_stroke(r: &mut Raster, spec: BrushSpec, w: u32, h: u32, points: &[Point]) {
    paint_stroke_with(r, spec, None, w, h, points)
}

/// [`paint_stroke`] with the user's own brush `custom` (see [`Stroke::with_brush`]).
pub fn paint_stroke_with(r: &mut Raster, spec: BrushSpec, custom: Option<&crate::CustomBrush>, w: u32, h: u32, points: &[Point]) {
    paint_stroke_in(r, spec, custom, None, w, h, points)
}

/// [`paint_stroke_with`], painting only where `limit` allows (alpha lock, clipping).
pub fn paint_stroke_in(r: &mut Raster, spec: BrushSpec, custom: Option<&crate::CustomBrush>, limit: Option<PaintLimit>, w: u32, h: u32, points: &[Point]) {
    run_stroke(r, Stroke::new(spec, r, w, h).with_brush(custom).with_limit(limit), points);
}

/// A whole stroke, set up as wanted, drawn at once.
pub fn run_stroke(r: &mut Raster, mut s: Stroke, points: &[Point]) {
    let mut out = r.clone();
    for &p in points {
        s.add(&mut out, p);
    }
    s.finish(&mut out);
    out.prune();
    *r = out;
}

/// Bucket fill from (x, y): the connected area of similar color (within `tolerance`,
/// 0..1) becomes `color`, and the soft edge around it is filled behind the lines.
/// Returns false if nothing changed.
pub fn fill(r: &mut Raster, w: u32, h: u32, x: i32, y: i32, color: [u8; 4], tolerance: f32) -> bool {
    fill_guided(r, None, w, h, x, y, color, tolerance, 0)
}

/// The connected area of similar color around (x, y) on `looks`, row by row (`None` off
/// the canvas). It doesn't leak through breaks in a line up to `gap` px wide.
pub fn flood(looks: &Raster, w: i32, h: i32, x: i32, y: i32, tolerance: f32, gap: i32) -> Option<Vec<bool>> {
    if x < 0 || y < 0 || x >= w || y >= h || w <= 0 || h <= 0 {
        return None;
    }
    let flat = flatten_px(looks, w, h);
    let seed = looks.pixel(x, y);
    let n = (w * h) as usize;
    let close: Vec<bool> = flat.chunks_exact(4).map(|p| (0..4).all(|k| (p[k] as f32 - seed[k] as f32).abs() <= tolerance * 255.0)).collect();
    let spread = |ok: &dyn Fn(usize) -> bool| {
        let mut inside = vec![false; n];
        let mut stack = vec![(x, y)];
        inside[(y * w + x) as usize] = true;
        while let Some((cx, cy)) = stack.pop() {
            for (nx, ny) in [(cx - 1, cy), (cx + 1, cy), (cx, cy - 1), (cx, cy + 1)] {
                if nx < 0 || ny < 0 || nx >= w || ny >= h {
                    continue;
                }
                let i = (ny * w + nx) as usize;
                if !inside[i] && ok(i) {
                    inside[i] = true;
                    stack.push((nx, ny));
                }
            }
        }
        inside
    };
    let reach = (gap + 1) / 2;
    if reach > 0 {
        // Only where a disc as wide as the gap fits; then back out to the lines.
        let room = distance(&close, w, h);
        let far = |i: usize| room[i] > reach as f32;
        if far((y * w + x) as usize) {
            let core = spread(&far);
            let near = distance(&core.iter().map(|c| !c).collect::<Vec<_>>(), w, h);
            return Some((0..n).map(|i| core[i] || (close[i] && near[i] <= reach as f32 + 1.0)).collect());
        }
    }
    Some(spread(&|i| close[i]))
}

/// How far each `true` pixel is from the nearest `false` one (about; px).
fn distance(on: &[bool], w: i32, h: i32) -> Vec<f32> {
    const D: f32 = std::f32::consts::SQRT_2;
    let mut d: Vec<f32> = on.iter().map(|o| if *o { f32::MAX / 4.0 } else { 0.0 }).collect();
    let at = |x: i32, y: i32| (y * w + x) as usize;
    let mut pass = |xs: &mut dyn Iterator<Item = i32>, y: i32, s: i32| {
        for x in xs {
            let mut m = d[at(x, y)];
            for (dx, dy, c) in [(-s, 0, 1.0), (0, -s, 1.0), (-s, -s, D), (s, -s, D)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx >= 0 && ny >= 0 && nx < w && ny < h {
                    m = m.min(d[at(nx, ny)] + c);
                }
            }
            d[at(x, y)] = m;
        }
    };
    for y in 0..h {
        pass(&mut (0..w), y, 1);
    }
    for y in (0..h).rev() {
        pass(&mut (0..w).rev(), y, -1);
    }
    d
}

/// The layer's pixels as one flat `w`×`h` RGBA8 buffer (premultiplied).
fn flatten_px(r: &Raster, w: i32, h: i32) -> Vec<u8> {
    let mut flat = vec![0u8; (w * h * 4) as usize];
    for (&(tx, ty), t) in &r.tiles {
        for ly in 0..TILE {
            let y = ty * TILE + ly;
            if y < 0 || y >= h {
                continue;
            }
            for lx in 0..TILE {
                let x = tx * TILE + lx;
                if x < 0 || x >= w {
                    continue;
                }
                let i = ((ly * TILE + lx) * 4) as usize;
                let o = ((y * w + x) * 4) as usize;
                flat[o..o + 4].copy_from_slice(&t.px[i..i + 4]);
            }
        }
    }
    flat
}

/// [`fill`], finding the area on `guide` (the layer as it looks, e.g. with its Vector Pen
/// lines) but painting into `r`. The color goes under the guide's lines, so they stay on
/// top with no gap along their edges.
#[allow(clippy::too_many_arguments)]
pub fn fill_guided(r: &mut Raster, guide: Option<&Raster>, w: u32, h: u32, x: i32, y: i32, color: [u8; 4], tolerance: f32, gap: i32) -> bool {
    let (w, h) = (w as i32, h as i32);
    let ca = color[3] as f32 / 255.0;
    let src = [color[0] as f32 * ca, color[1] as f32 * ca, color[2] as f32 * ca, color[3] as f32];
    let srcu = src.map(|v| v.round() as u8);
    if r.pixel(x, y) == srcu && guide.is_none_or(|g| g.pixel(x, y) == srcu) {
        return false;
    }
    let Some(inside) = flood(guide.unwrap_or(r), w, h, x, y, tolerance, gap) else { return false };
    let own = flatten_px(r, w, h);
    let px = |flat: &[u8], x: i32, y: i32| {
        let o = ((y * w + x) * 4) as usize;
        [flat[o], flat[o + 1], flat[o + 2], flat[o + 3]]
    };
    let mut changed = false;
    for py in 0..h {
        for pxx in 0..w {
            let i = (py * w + pxx) as usize;
            let new = if inside[i] {
                Some(srcu)
            } else {
                // The edge next to the area: fill behind what's there (under the line's soft edge).
                let near = [(pxx - 1, py), (pxx + 1, py), (pxx, py - 1), (pxx, py + 1)].into_iter().any(|(a, b)| a >= 0 && b >= 0 && a < w && b < h && inside[(b * w + a) as usize]);
                near.then(|| {
                    let d = px(&own, pxx, py);
                    let k = 1.0 - d[3] as f32 / 255.0;
                    std::array::from_fn(|c| (d[c] as f32 + src[c] * k).round().clamp(0.0, 255.0) as u8)
                })
            };
            if let Some(n) = new
                && n != px(&own, pxx, py)
            {
                let at = (pxx.div_euclid(TILE), py.div_euclid(TILE));
                let ti = ((py.rem_euclid(TILE) * TILE + pxx.rem_euclid(TILE)) * 4) as usize;
                r.tile_mut(at).px[ti..ti + 4].copy_from_slice(&n);
                changed = true;
            }
        }
    }
    if changed {
        r.prune();
    }
    changed
}

/// One frame's layers, composited and scaled to `out_w` pixels wide, on `paper` (straight
/// RGBA8, opaque). `layers` are bottom first.
pub fn render(layers: &[crate::compose::Sheet], w: u32, h: u32, out_w: u32, paper: &crate::backdrop::Backdrop) -> (Vec<u8>, u32, u32) {
    let out_w = out_w.clamp(1, w.max(1));
    let out_h = ((h as f64 * out_w as f64 / w.max(1) as f64).round() as u32).max(1);
    let scale = w as f32 / out_w as f32;
    // Samples per output pixel along each side (more when shrinking a lot).
    let n = (scale.ceil() as i32).clamp(1, 4);
    let mut img = vec![0u8; (out_w * out_h * 4) as usize];
    use rayon::prelude::*;
    img.par_chunks_mut((out_w * 4) as usize).enumerate().for_each(|(oy, row)| {
        let spot = |o: usize, s: i32| ((o as f32 + (s as f32 + 0.5) / n as f32) * scale) as i32;
        let at: Vec<(i32, i32)> = (0..out_w as usize).flat_map(|ox| (0..n * n).map(move |s| (ox, s))).map(|(ox, s)| (spot(ox, s % n), spot(oy, s / n))).collect();
        let nn = (n * n) as usize;
        let c = crate::compose::colors_at(paper, layers, &at, at.len(), w, h);
        for (o, s) in row.chunks_exact_mut(4).zip(c.chunks_exact(nn)) {
            for k in 0..3 {
                o[k] = (s.iter().map(|c| c[k]).sum::<f32>() / nn as f32 * 255.0).round().clamp(0.0, 255.0) as u8;
            }
            o[3] = 255;
        }
    });
    (img, out_w, out_h)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(kind: BrushKind, op: PaintOp) -> BrushSpec {
        BrushSpec { kind, op, color: [255, 0, 0, 255], size: 10.0, opacity: 1.0 }
    }

    fn line(y: f32) -> Vec<Point> {
        (0..=20).map(|i| Point { x: 10.0 + i as f32 * 10.0, y, pressure: 1.0 }).collect()
    }

    #[test]
    fn a_stroke_paints_tiles_and_erasing_clears_them() {
        let mut r = Raster::default();
        paint_stroke(&mut r, spec(BrushKind::Ink, PaintOp::Paint), 400, 300, &line(50.0));
        assert_eq!(r.pixel(100, 50), [255, 0, 0, 255], "solid red under the line");
        assert_eq!(r.pixel(100, 80), [0; 4]);
        assert_eq!(r.tiles().count(), 2, "only the tiles the line crosses");
        let before = r.clone();
        paint_stroke(&mut r, BrushSpec { size: 16.0, ..spec(BrushKind::Ink, PaintOp::Erase) }, 400, 300, &line(50.0));
        assert_eq!(r.pixel(100, 50)[3], 0);
        assert!(r.is_empty(), "empty tiles are dropped");
        assert_eq!(before.pixel(100, 50), [255, 0, 0, 255], "copies keep their pixels");
    }

    #[test]
    fn flat_brushes_dont_darken_where_a_stroke_crosses_itself() {
        let mut r = Raster::default();
        let mut pts = line(50.0);
        pts.extend(line(50.0).into_iter().rev());
        paint_stroke(&mut r, BrushSpec { opacity: 0.5, ..spec(BrushKind::Ink, PaintOp::Paint) }, 400, 300, &pts);
        assert_eq!(r.pixel(100, 50)[3], 128, "half opacity, even where it went twice");
        let mut air = Raster::default();
        paint_stroke(&mut air, BrushSpec { size: 30.0, ..spec(BrushKind::Airbrush, PaintOp::Paint) }, 400, 300, &pts);
        assert!(air.pixel(100, 50)[3] > 0);
    }

    #[test]
    fn pressure_makes_ink_thicker() {
        let thin = |p: f32| {
            let mut r = Raster::default();
            let pts: Vec<Point> = line(50.0).into_iter().map(|q| Point { pressure: p, ..q }).collect();
            paint_stroke(&mut r, BrushSpec { size: 20.0, ..spec(BrushKind::Ink, PaintOp::Paint) }, 400, 300, &pts);
            (40..60).filter(|&y| r.pixel(100, y)[3] > 128).count()
        };
        assert!(thin(0.1) < thin(1.0), "{} vs {}", thin(0.1), thin(1.0));
    }

    #[test]
    fn fill_stops_at_lines_and_stays_on_the_canvas() {
        let mut r = Raster::default();
        // A box from (20,20) to (120,120).
        let s = BrushSpec { color: [0, 0, 0, 255], size: 4.0, ..spec(BrushKind::Ink, PaintOp::Paint) };
        let p = |x: f32, y: f32| Point { x, y, pressure: 1.0 };
        paint_stroke(&mut r, s, 300, 200, &[p(20.0, 20.0), p(120.0, 20.0), p(120.0, 120.0), p(20.0, 120.0), p(20.0, 20.0)]);
        assert!(fill(&mut r, 300, 200, 60, 60, [0, 0, 255, 255], 0.1));
        assert_eq!(r.pixel(60, 60), [0, 0, 255, 255]);
        assert_eq!(r.pixel(200, 60), [0; 4], "outside the box stays empty");
        assert_eq!(r.pixel(20, 60)[..3], [0, 0, 0], "the line stays");
        assert!(!fill(&mut r, 300, 200, 60, 60, [0, 0, 255, 255], 0.1), "same color again: nothing to do");
        assert!(!fill(&mut r, 300, 200, 500, 60, [0, 0, 255, 255], 0.1), "outside the canvas");
    }

    #[test]
    fn tiles_save_by_content_and_load_back() {
        let mut r = Raster::default();
        paint_stroke(&mut r, spec(BrushKind::Pencil, PaintOp::Paint), 400, 300, &line(50.0));
        let saved: Vec<(TileKey, Vec<u8>)> = r.tiles().map(|(_, t)| (t.key(), encode_tile(t))).collect();
        let text = ron::to_string(&r).unwrap();
        let mut back: Raster = ron::from_str(&text).unwrap();
        assert_eq!(back.tiles().count(), 0);
        let missing = back.resolve(&mut |k| saved.iter().find(|s| s.0 == k).and_then(|s| decode_tile(&s.1)).map(Arc::new));
        assert_eq!(missing, 0);
        assert_eq!(back, r);
    }

    #[test]
    fn smudge_and_blur_move_paint_around() {
        let mut r = Raster::default();
        paint_stroke(&mut r, BrushSpec { size: 20.0, ..spec(BrushKind::Ink, PaintOp::Paint) }, 400, 300, &line(50.0));
        let mut b = r.clone();
        paint_stroke(&mut b, BrushSpec { size: 30.0, ..spec(BrushKind::Ink, PaintOp::Blur) }, 400, 300, &[Point { x: 100.0, y: 61.0, pressure: 1.0 }, Point { x: 110.0, y: 61.0, pressure: 1.0 }]);
        assert!(b.pixel(105, 61)[3] > r.pixel(105, 61)[3], "blur spreads the edge");
        let mut s = r.clone();
        let drag: Vec<Point> = (0..20).map(|i| Point { x: 100.0, y: 50.0 + i as f32 * 2.0, pressure: 1.0 }).collect();
        paint_stroke(&mut s, BrushSpec { size: 16.0, ..spec(BrushKind::Ink, PaintOp::Smudge) }, 400, 300, &drag);
        assert!(s.pixel(100, 75)[3] > 0, "paint dragged down");
    }

    #[test]
    fn steady_pen() {
        let pt = |x: f32, y: f32| Point { x, y, pressure: 1.0 };
        // Off: points pass through.
        let mut s = Steady::new(0.0, 0.0);
        assert_eq!(s.next(pt(3.0, 4.0)).map(|p| (p.x, p.y)), Some((3.0, 4.0)));
        // Stabilizer: wobbles within the string are dropped; a pull drags the brush
        // to a string's length behind the pen.
        let mut s = Steady::new(10.0, 0.0);
        assert!(s.next(pt(0.0, 0.0)).is_some());
        assert!(s.next(pt(6.0, 0.0)).is_none());
        let p = s.next(pt(25.0, 0.0)).expect("pulled");
        assert!((p.x - 15.0).abs() < 1e-4 && p.y == 0.0);
        assert!(s.finish().is_none(), "the stabilized line doesn't jump to the pen");
        // Weighted: a 1 px jitter barely moves the line, a long move follows almost fully.
        let mut s = Steady::new(0.0, 10.0);
        s.next(pt(0.0, 0.0));
        let jitter = s.next(pt(0.0, 1.0)).expect("point");
        assert!(jitter.y < 0.15, "jitter damped: {}", jitter.y);
        let far = s.next(pt(80.0, 0.0)).expect("point");
        assert!(far.x > 79.0, "no trailing on real movement: {}", far.x);
        assert_eq!(s.finish().map(|p| p.x), Some(80.0), "ends where the pen lifted");
    }

    #[test]
    fn pen_samples_are_rounded_into_a_curve() {
        let pt = |x: f32, y: f32| Point { x, y, pressure: 1.0 };
        let mut c = PenCurve::default();
        let mut out = Vec::new();
        for p in [pt(0.0, 0.0), pt(40.0, 0.0), pt(40.0, 40.0)] {
            c.push(p, &mut out);
        }
        c.finish(&mut out);
        assert_eq!(out.first().map(|p| (p.x, p.y)), Some((0.0, 0.0)), "starts where the pen did");
        assert_eq!(out.last().map(|p| (p.x, p.y)), Some((40.0, 40.0)), "ends where it lifted");
        assert!(!out.iter().any(|p| p.x == 40.0 && p.y == 0.0), "the corner is rounded off");
        assert!(out.windows(2).all(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y) <= 20.5), "in short pieces");
    }

    #[test]
    fn moving_and_smoothing() {
        let mut r = Raster::default();
        paint_stroke(&mut r, spec(BrushKind::Ink, PaintOp::Paint), 400, 300, &line(50.0));
        let m = r.translated(7, -20);
        assert_eq!(m.pixel(107, 30), r.pixel(100, 50));
        assert_eq!(r.translated(128, 256).pixel(228, 306), r.pixel(100, 50));
        let pts = [Point { x: 0.0, y: 0.0, pressure: 1.0 }, Point { x: 30.0, y: 30.0, pressure: 1.0 }, Point { x: 60.0, y: 0.0, pressure: 1.0 }];
        let s = smooth(&pts);
        assert!(s.len() > 10);
        assert_eq!(s.first().map(|p| (p.x, p.y)), Some((0.0, 0.0)));
        assert_eq!(s.last().map(|p| (p.x, p.y)), Some((60.0, 0.0)));
        let png = png(&[255, 0, 0, 255, 0, 255, 0, 255], 2, 1);
        assert_eq!(&png[1..4], b"PNG");
    }

    #[test]
    fn render_composites_layers_on_paper() {
        let mut r = Raster::default();
        paint_stroke(&mut r, BrushSpec { color: [0, 0, 0, 255], ..spec(BrushKind::Ink, PaintOp::Paint) }, 400, 300, &line(50.0));
        let (img, w, h) = render(&[crate::compose::Sheet::new(&r, 1.0, Default::default())], 400, 300, 200, &crate::backdrop::Backdrop::color([255, 255, 255]));
        assert_eq!((w, h), (200, 150));
        let at = |x: u32, y: u32| img[((y * w + x) * 4) as usize];
        assert!(at(50, 25) < 60, "the line, darkish after scaling");
        assert_eq!(at(50, 100), 255, "paper");
    }

    /// Draws every brush for a look (`BRUSH_SHEET=path.png cargo test -p halos-core brush_sheet -- --ignored`).
    #[test]
    #[ignore]
    fn brush_sheet() {
        let (w, row) = (1000u32, 90.0f32);
        let h = (BrushKind::ALL.len() as f32 * row) as u32;
        let mut r = Raster::default();
        for (k, b) in BrushKind::ALL.into_iter().enumerate() {
            let y = k as f32 * row + row * 0.5;
            let size = match b { BrushKind::Pencil | BrushKind::SoftPencil | BrushKind::ColoredPencil => 14.0, _ => 34.0 };
            let pts: Vec<Point> = (0..=300).map(|i| {
                let t = i as f32 / 300.0;
                Point { x: 60.0 + t * 880.0, y: y + (t * 3.0).sin() * 8.0, pressure: (t * std::f32::consts::PI).sin().powf(0.35).max(0.15) }
            }).collect();
            paint_stroke(&mut r, BrushSpec { kind: b, op: PaintOp::Paint, color: [10, 10, 10, 255], size, opacity: 1.0 }, w, h, &pts);
        }
        // A tip-image brush (a ragged blot, spun at random), drawn over the last row.
        let mut alpha = vec![0u8; 64 * 64];
        for y in 0..64 {
            for x in 0..64 {
                let (dx, dy) = (x as f32 - 32.0, y as f32 - 32.0);
                let ragged = 22.0 + 8.0 * fbm(x as f32 / 6.0, y as f32 / 6.0, 9);
                alpha[y * 64 + x] = if (dx * dx + dy * dy * 4.0).sqrt() < ragged { (255.0 * (0.5 + 0.5 * noise2(x as i32, y as i32, 4))) as u8 } else { 0 };
            }
        }
        let mut c = crate::CustomBrush::from_base("Blot", BrushKind::Ink);
        (c.tip, c.spacing, c.spin, c.min_size) = (Some(std::sync::Arc::new(crate::BrushTip { size: 64, alpha })), 0.25, 1.0, 0.6);
        let y = h as f32 - row * 0.5;
        let pts: Vec<Point> = (0..=300).map(|i| Point { x: 60.0 + i as f32 / 300.0 * 880.0, y: y + 30.0, pressure: 1.0 }).collect();
        paint_stroke_with(&mut r, BrushSpec { kind: BrushKind::Ink, op: PaintOp::Paint, color: [120, 20, 20, 255], size: 34.0, opacity: 1.0 }, Some(&c), w, h + 60, &pts);
        let (img, iw, ih) = render(&[crate::compose::Sheet::new(&r, 1.0, Default::default())], w, h + 60, w, &crate::backdrop::Backdrop::color([255, 255, 255]));
        std::fs::write(std::env::var("BRUSH_SHEET").expect("BRUSH_SHEET"), png(&img, iw, ih)).unwrap();
    }

    /// Pressure turned on makes an even brush thin with a light touch; off, a light touch
    /// is as thick as a full one; and brushes that already react stay as they are.
    #[test]
    fn pressure_can_be_switched_per_brush() {
        let width = |kind: BrushKind, custom: Option<&crate::CustomBrush>, set: Pressure, p: f32| {
            let mut r = Raster::default();
            let s = Stroke::new(BrushSpec { size: 40.0, ..spec(kind, PaintOp::Paint) }, &r, 400, 100).with_brush(custom).with_pressure(set);
            let pts: Vec<Point> = line(50.0).into_iter().map(|q| Point { pressure: set.force(&spec(kind, PaintOp::Paint), p), ..q }).collect();
            run_stroke(&mut r, s, &pts);
            (0..100).filter(|&y| r.pixel(100, y)[3] > 20).count()
        };
        for kind in [BrushKind::HardPen, BrushKind::Marker, BrushKind::Paint, BrushKind::Watercolor] {
            let full = width(kind, None, Pressure::Own, 1.0);
            assert!(!Pressure::Own.felt(kind, PaintOp::Paint, None), "{kind:?}");
            assert!(width(kind, None, Pressure::Own, 0.1) * 10 > full * 6, "{kind:?} hardly reacts by itself");
            assert!(width(kind, None, Pressure::On, 0.1) * 10 < full * 5, "{kind:?} reacts once turned on");
            assert_eq!(width(kind, None, Pressure::On, 1.0), full, "{kind:?} is as big at full pressure");
        }
        assert!(Pressure::Own.felt(BrushKind::Ink, PaintOp::Paint, None));
        assert_eq!(width(BrushKind::Ink, None, Pressure::On, 0.3), width(BrushKind::Ink, None, Pressure::Own, 0.3));
        assert_eq!(width(BrushKind::Ink, None, Pressure::Off, 0.3), width(BrushKind::Ink, None, Pressure::Own, 1.0));
        // A brush of the user's own made without pressure.
        let even = crate::CustomBrush { min_size: 1.0, ..crate::CustomBrush::from_base("Even", BrushKind::Ink) };
        assert_eq!(width(BrushKind::Ink, Some(&even), Pressure::Own, 0.1), width(BrushKind::Ink, Some(&even), Pressure::Own, 1.0));
        assert!(width(BrushKind::Ink, Some(&even), Pressure::On, 0.1) * 2 < width(BrushKind::Ink, Some(&even), Pressure::On, 1.0));
    }

    /// The three sliders: how light a touch is enough, how thin and how pale it gets.
    #[test]
    fn the_pressure_sliders_shape_the_stroke() {
        // Height and darkness of a light stroke of a 40 px brush.
        let look = |kind: BrushKind, set: Pressure, p: f32| {
            let (mut r, s) = (Raster::default(), BrushSpec { size: 40.0, ..spec(kind, PaintOp::Paint) });
            let pts: Vec<Point> = line(50.0).into_iter().map(|q| Point { pressure: set.force(&s, p), ..q }).collect();
            if kind.is_vector() {
                crate::VectorStroke::new(&pts, s.color, s.size, 1.0, false).unwrap().paint(&mut r, 400, 100);
            } else {
                let stroke = Stroke::new(s, &r, 400, 100).with_pressure(set);
                run_stroke(&mut r, stroke, &pts);
            }
            ((0..100).map(|y| r.pixel(100, y)[3] as f32 / 255.0).sum::<f32>(), r.pixel(100, 50)[3])
        };
        let set = |sensitivity, size, opacity| Pressure::Set(Press { sensitivity, size, opacity });
        for kind in [BrushKind::HardPen, BrushKind::Ink, BrushKind::VectorPen] {
            let at = |s, p| look(kind, s, p).0;
            assert!((at(set(50, 50, 0), 0.0) - 20.0).abs() < 1.2, "{kind:?}: half size at no pressure: {}", at(set(50, 50, 0), 0.0));
            assert!((at(set(50, 0, 0), 0.1) - 40.0).abs() < 1.2, "{kind:?}: pressure leaves the size alone");
            let (firm, even, light) = (at(set(10, 80, 0), 0.4), at(set(50, 80, 0), 0.4), at(set(90, 80, 0), 0.4));
            assert!(firm + 4.0 < even && even + 4.0 < light, "{kind:?}: {firm} {even} {light}");
            for s in [0, 50, 100] {
                assert!((at(set(s, 80, 0), 1.0) - 40.0).abs() < 1.2, "{kind:?}: a full press is always the full size");
            }
        }
        assert_eq!(look(BrushKind::HardPen, set(50, 0, 100), 0.5).1, 128, "half as dark at half pressure");
        assert_eq!(look(BrushKind::HardPen, set(50, 0, 0), 0.5).1, 255);
        // The sliders start where the brush is, and setting them there changes nothing.
        let own = Pressure::Own.press(BrushKind::Ink, PaintOp::Paint, None);
        assert_eq!(own, Press { sensitivity: 50, size: 95, opacity: 0 });
        assert_eq!(look(BrushKind::Ink, Pressure::Set(own), 0.3), look(BrushKind::Ink, Pressure::Own, 0.3));
        assert_eq!(Pressure::On.press(BrushKind::HardPen, PaintOp::Paint, None).size, 80);
    }

    /// Sharp brushes have an edge one pixel wide at any size, and a line that thins out
    /// gets paler once it's narrower than a pixel.
    #[test]
    fn edges_are_sharp_at_any_size_and_follow_the_slider() {
        let edge = |kind: BrushKind, op: PaintOp, size: f32, sharp: Option<u8>| {
            let mut r = Raster::default();
            if op == PaintOp::Erase {
                let full = crate::Selection::ellipse(400, 400, [200.0, 200.0, 900.0, 900.0]);
                let mut s = Stroke::new(spec(BrushKind::HardPen, PaintOp::Paint), &r, 400, 400);
                s.fill_area(&mut r, &full);
            }
            let s = Stroke::new(BrushSpec { size, ..spec(kind, op) }, &r, 400, 400).with_edge(sharp);
            run_stroke(&mut r, s, &[Point { x: 40.0, y: 200.0, pressure: 1.0 }, Point { x: 360.0, y: 200.0, pressure: 1.0 }]);
            (200..400).filter(|&y| (6..250).contains(&r.pixel(200, y)[3])).count()
        };
        for size in [6.0, 40.0, 200.0] {
            for (kind, op) in [(BrushKind::Ink, PaintOp::Paint), (BrushKind::HardPen, PaintOp::Paint), (BrushKind::Marker, PaintOp::Erase)] {
                assert!(edge(kind, op, size, None) <= 1, "{kind:?} {op:?} at {size}: {}", edge(kind, op, size, None));
            }
        }
        let soft = [100, 70, 40, 0].map(|e| edge(BrushKind::Ink, PaintOp::Paint, 100.0, Some(e)));
        assert!(soft.windows(2).all(|w| w[0] + 8 < w[1]), "softer and softer: {soft:?}");
        assert_eq!(edge_made(BrushKind::Ink, PaintOp::Paint, None), Some(100));
        assert_eq!([BrushKind::Bristle, BrushKind::VectorPen].map(|k| edge_made(k, PaintOp::Paint, None)), [None; 2]);
        // Each step thinner covers less, all the way down.
        let ink = |p: f32| {
            let mut r = Raster::default();
            paint_stroke(&mut r, BrushSpec { size: 20.0, ..spec(BrushKind::Ink, PaintOp::Paint) }, 400, 100, &line(50.0).into_iter().map(|q| Point { pressure: p, ..q }).collect::<Vec<_>>());
            (0..100).map(|y| r.pixel(100, y)[3] as u32).sum::<u32>() as f32 / 255.0
        };
        let widths = [0.0, 0.05, 0.1, 0.3, 0.6, 1.0].map(ink);
        assert!(widths.windows(2).all(|w| w[0] < w[1]), "{widths:?}");
        assert!((widths[0] - 1.0).abs() < 0.3 && (widths[5] - 20.0).abs() < 1.0, "{widths:?}");
    }

    #[test]
    fn jumps_in_pressure_are_evened_out() {
        let mut e = EvenPressure::default();
        assert_eq!(e.next(0.2), 0.2, "starts where the pen does");
        let (up, down) = (e.next(1.0), e.next(0.0));
        assert!(up > 0.5 && up < 0.7 && down < 0.2, "{up} {down}");
        let mut mouse = EvenPressure::default();
        assert!((0..5).all(|_| mouse.next(1.0) == 1.0));
    }

    /// A tip picture much bigger than the brush is shrunk evenly: nothing of it gets lost.
    #[test]
    fn a_big_tip_stays_clean_on_a_small_brush() {
        let alpha: Vec<u8> = (0..128 * 128).map(|i| if (i / 2) % 2 == 0 { 255 } else { 0 }).collect();
        let c = crate::CustomBrush { tip: Some(Arc::new(crate::BrushTip { size: 128, alpha })), min_size: 1.0, ..crate::CustomBrush::from_base("Lines", BrushKind::Ink) };
        let mut r = Raster::default();
        paint_stroke_with(&mut r, spec(BrushKind::Ink, PaintOp::Paint), Some(&c), 60, 60, &[Point { x: 30.3, y: 30.1, pressure: 1.0 }]);
        let inside: Vec<u8> = (27..33).flat_map(|y| (27..33).map(move |x| (x, y))).map(|(x, y)| r.pixel(x, y)[3]).collect();
        assert!(inside.iter().all(|a| a.abs_diff(128) < 12), "{inside:?}");
    }

    /// A pressure that isn't a number paints as no pressure, and doesn't spoil the stroke.
    #[test]
    fn pressure_that_is_not_a_number_is_none() {
        let spec = BrushSpec { kind: BrushKind::Ink, op: PaintOp::Paint, color: [0, 0, 0, 255], size: 10.0, opacity: 1.0 };
        let mut r = Raster::default();
        let pts = [Point { x: 10.0, y: 10.0, pressure: 1.0 }, Point { x: 60.0, y: 10.0, pressure: f32::NAN }];
        paint_stroke(&mut r, spec, 100, 40, &pts);
        assert!(r.pixel(30, 10)[3] > 200);
        let v = crate::VectorStroke::new(&[Point { x: 0.0, y: 0.0, pressure: 1.0 }, Point { x: 50.0, y: 30.0, pressure: 1.0 }, Point { x: 100.0, y: 0.0, pressure: f32::NAN }], [0, 0, 0, 255], 4.0, 1.0, false).unwrap();
        assert_eq!(v.points.len(), 3, "the corner is kept");
    }

    /// A brush of the user's own paints with its settings; its tip image is stamped along
    /// the line, turned with the stroke when it follows it.
    #[test]
    fn a_custom_brush_stamps_its_tip() {
        // A tip that's a thin vertical bar: across the line when it doesn't turn.
        let mut alpha = vec![0u8; 32 * 32];
        for y in 0..32 {
            for x in 14..18 {
                alpha[y * 32 + x] = 255;
            }
        }
        let tip = std::sync::Arc::new(crate::BrushTip { size: 32, alpha });
        let mut c = crate::CustomBrush::from_base("Bar", BrushKind::Ink);
        (c.tip, c.spacing, c.min_size) = (Some(tip), 1.0, 1.0);
        let spec = BrushSpec { kind: BrushKind::Ink, op: PaintOp::Paint, color: [0, 0, 0, 255], size: 40.0, opacity: 1.0 };
        let line = [Point { x: 20.0, y: 50.0, pressure: 1.0 }, Point { x: 380.0, y: 50.0, pressure: 1.0 }];
        let mut r = Raster::default();
        paint_stroke_with(&mut r, spec, Some(&c), 400, 100, &line);
        // Bars 40 px apart, each 40 px tall and ~5 px wide.
        assert!(r.pixel(20, 35)[3] > 200 && r.pixel(20, 65)[3] > 200, "a bar across the line");
        assert_eq!(r.pixel(40, 50)[3], 0, "a gap between bars (spacing 1)");
        // Turned with the stroke, the bar lies along it instead: going down, it's horizontal.
        c.follow = true;
        let mut r = Raster::default();
        paint_stroke_with(&mut r, spec, Some(&c), 100, 400, &[Point { x: 50.0, y: 20.0, pressure: 1.0 }, Point { x: 50.0, y: 380.0, pressure: 1.0 }]);
        assert!(r.pixel(35, 20)[3] > 200 && r.pixel(65, 20)[3] > 200, "turned to lie across a downward stroke");
        // Its own settings: no pressure, half size.
        let mut soft = crate::CustomBrush::from_base("Soft", BrushKind::Ink);
        soft.min_size = 0.5;
        let s = Stroke::new(BrushSpec { size: 40.0, ..spec }, &Raster::default(), 100, 100).with_brush(Some(&soft));
        assert_eq!((s.radius(0.0), s.radius(1.0)), (10.0, 20.0));
    }

    #[test]
    fn symmetry_mirrors_a_stroke_and_clone_copies_a_spot() {
        let spec = BrushSpec { kind: BrushKind::HardPen, op: PaintOp::Paint, color: [200, 30, 30, 255], size: 10.0, opacity: 0.5 };
        let g = crate::Guides { kind: crate::GuideKind::Symmetry, ..Default::default() };
        let mut r = Raster::default();
        let mut s = Stroke::new(spec.clone(), &r, 200, 100).with_copies(g.copies(200, 100));
        for x in [30.0, 60.0, 98.0] {
            s.add(&mut r, Point { x, y: 50.0, pressure: 1.0 });
        }
        s.finish(&mut r);
        assert!(r.pixel(45, 50)[3] > 100);
        for x in 25..100 {
            let (a, b) = (r.pixel(x, 50)[3], r.pixel(199 - x, 50)[3]);
            assert!(a.abs_diff(b) < 12, "mirrored at {x}: {a} {b}");
        }
        assert!(r.pixel(99, 50)[3].abs_diff(r.pixel(60, 50)[3]) < 12, "no darker where they meet");

        let mut out = r.clone();
        let source = Arc::new(r.clone());
        let mut s = Stroke::new(BrushSpec { op: PaintOp::Clone, opacity: 1.0, ..spec }, &out, 200, 100).cloning(source, [0, -30]);
        for x in [40.0, 80.0] {
            s.add(&mut out, Point { x, y: 80.0, pressure: 1.0 });
        }
        s.finish(&mut out);
        assert!(out.pixel(60, 80)[3].abs_diff(r.pixel(60, 50)[3]) < 12 && out.pixel(60, 50) == r.pixel(60, 50));
    }

    #[test]
    fn flat_boxes_go_in_and_out() {
        let px: Vec<u8> = (0..300 * 200).flat_map(|i| [(i % 300) as u8, (i / 300) as u8, 7, if i % 11 == 0 { 0 } else { 255 }]).collect();
        let r = Raster::from_rgba(300, 200, &px, -40, 250);
        assert_eq!((r.pixel(-39, 251)[3] > 0, r.pixel(259, 449), r.pixel(260, 449)[3]), (true, [43, 199, 7, 255], 0));
        assert_eq!(Flat::of(&r, [-40, 250, 260, 450]).to_raster(), r);
        assert_eq!(r.cropped(100, 300).bounds(), Some([0.0, 250.0, 100.0, 300.0]));
    }
}
