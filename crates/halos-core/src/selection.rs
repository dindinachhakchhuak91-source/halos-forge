//! The part of the canvas picked with the Lasso (freehand, rectangle, ellipse or by
//! color): painting, fills, adjustments and copies stay inside it.

use crate::paint::{Raster, TILE};

/// How much of each canvas pixel is picked (0-255), row by row.
#[derive(Clone)]
pub struct Selection {
    pub w: u32,
    pub h: u32,
    cover: Vec<u8>,
    /// Changes with every new selection (for caches of its outline).
    serial: u64,
}

impl PartialEq for Selection {
    fn eq(&self, o: &Self) -> bool {
        self.serial == o.serial || ((self.w, self.h) == (o.w, o.h) && self.cover == o.cover)
    }
}

impl std::fmt::Debug for Selection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Selection({}x{}, {:?})", self.w, self.h, self.bounds())
    }
}

/// How a new area joins the one already picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Join {
    #[default]
    Replace,
    Add,
    Remove,
    Intersect,
}

impl Join {
    pub fn parse(s: &str) -> Option<Join> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "replace" | "new" => Join::Replace,
            "add" => Join::Add,
            "remove" | "subtract" => Join::Remove,
            "intersect" => Join::Intersect,
            _ => return None,
        })
    }
}

fn next_serial() -> u64 {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl Selection {
    fn of(w: u32, h: u32, cover: Vec<u8>) -> Self {
        Selection { w, h, cover, serial: next_serial() }
    }

    /// From how much of each pixel is picked (0-255), row by row.
    pub fn from_cover(w: u32, h: u32, mut cover: Vec<u8>) -> Self {
        cover.resize((w * h) as usize, 0);
        Self::of(w, h, cover)
    }

    pub fn all(w: u32, h: u32) -> Self {
        Self::of(w, h, vec![255; (w * h) as usize])
    }

    /// Inside a closed outline (canvas px); it may cross itself.
    pub fn polygon(w: u32, h: u32, pts: &[[f32; 2]]) -> Self {
        let mut cover = vec![0u8; (w * h) as usize];
        if pts.len() >= 3 && w > 0 && h > 0 {
            // Four lines per row, with exact coverage along each.
            const N: usize = 4;
            let mut row = vec![0.0f32; w as usize];
            let y0 = pts.iter().map(|p| p[1]).fold(f32::MAX, f32::min).floor().clamp(0.0, h as f32) as usize;
            let y1 = pts.iter().map(|p| p[1]).fold(f32::MIN, f32::max).ceil().clamp(0.0, h as f32) as usize;
            let mut hits: Vec<(f32, i32)> = Vec::new();
            for y in y0..y1 {
                row.fill(0.0);
                for k in 0..N {
                    let sy = y as f32 + (k as f32 + 0.5) / N as f32;
                    hits.clear();
                    for (i, a) in pts.iter().enumerate() {
                        let b = pts[(i + 1) % pts.len()];
                        if (a[1] <= sy) != (b[1] <= sy) {
                            let x = a[0] + (sy - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                            hits.push((x.clamp(0.0, w as f32), if a[1] <= sy { 1 } else { -1 }));
                        }
                    }
                    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
                    let mut wind = 0;
                    for i in 0..hits.len() {
                        wind += hits[i].1;
                        if wind != 0 && i + 1 < hits.len() {
                            span(&mut row, hits[i].0, hits[i + 1].0, 1.0 / N as f32);
                        }
                    }
                }
                for (c, v) in cover[y * w as usize..][..w as usize].iter_mut().zip(&row) {
                    *c = (v.min(1.0) * 255.0).round() as u8;
                }
            }
        }
        Self::of(w, h, cover)
    }

    /// A rectangle (x, y, width, height).
    pub fn rect(w: u32, h: u32, r: [f32; 4]) -> Self {
        let [x, y, rw, rh] = r;
        Self::polygon(w, h, &[[x, y], [x + rw, y], [x + rw, y + rh], [x, y + rh]])
    }

    /// An ellipse (center x, y, radius x, y).
    pub fn ellipse(w: u32, h: u32, e: [f32; 4]) -> Self {
        let [cx, cy, rx, ry] = e;
        let n = ((rx.abs().max(ry.abs())).sqrt() * 8.0).clamp(24.0, 400.0) as usize;
        let pts: Vec<[f32; 2]> = (0..n)
            .map(|i| {
                let a = i as f32 / n as f32 * std::f32::consts::TAU;
                [cx + rx * a.cos(), cy + ry * a.sin()]
            })
            .collect();
        Self::polygon(w, h, &pts)
    }

    /// The area around (x, y) of similar color on `looks` (`tolerance` 0..1).
    pub fn by_color(looks: &Raster, w: u32, h: u32, x: i32, y: i32, tolerance: f32) -> Self {
        let mut cover = vec![0u8; (w * h) as usize];
        if let Some(inside) = crate::paint::flood(looks, w as i32, h as i32, x, y, tolerance, 0) {
            for (c, i) in cover.iter_mut().zip(inside) {
                *c = if i { 255 } else { 0 };
            }
        }
        Self::of(w, h, cover)
    }

    /// What's drawn on `r`.
    pub fn of_drawing(r: &Raster, w: u32, h: u32) -> Self {
        let mut cover = vec![0u8; (w * h) as usize];
        for ((tx, ty), t) in r.tiles() {
            for ly in 0..TILE {
                for lx in 0..TILE {
                    let (x, y) = (tx * TILE + lx, ty * TILE + ly);
                    if x >= 0 && y >= 0 && x < w as i32 && y < h as i32 {
                        cover[(y as u32 * w + x as u32) as usize] = t.px()[((ly * TILE + lx) * 4 + 3) as usize];
                    }
                }
            }
        }
        Self::of(w, h, cover)
    }

    /// The picked area as paint: how opaque each pixel is.
    pub fn as_drawing(&self) -> Raster {
        let mut f = crate::paint::Flat::new([0, 0, self.w as i32, self.h as i32]);
        for (p, c) in f.px.chunks_exact_mut(4).zip(&self.cover) {
            p.fill(*c);
        }
        f.to_raster()
    }

    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// 0..1 (nothing outside the canvas).
    #[inline]
    pub fn at(&self, x: i32, y: i32) -> f32 {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return 0.0;
        }
        self.cover[(y as u32 * self.w + x as u32) as usize] as f32 / 255.0
    }

    pub fn is_empty(&self) -> bool {
        self.cover.iter().all(|c| *c == 0)
    }

    /// Every pixel picked or not, none in part (for pixel art).
    pub fn hardened(&self) -> Self {
        Self::of(self.w, self.h, self.cover.iter().map(|c| if *c >= 128 { 255 } else { 0 }).collect())
    }

    pub fn inverted(&self) -> Self {
        Self::of(self.w, self.h, self.cover.iter().map(|c| 255 - c).collect())
    }

    /// `other` joined to this one.
    pub fn joined(&self, other: &Selection, how: Join) -> Self {
        if how == Join::Replace || (self.w, self.h) != (other.w, other.h) {
            return other.clone();
        }
        let f = |a: u8, b: u8| match how {
            Join::Add => a.max(b),
            Join::Remove => a.min(255 - b),
            Join::Intersect => a.min(b),
            Join::Replace => b,
        };
        Self::of(self.w, self.h, self.cover.iter().zip(&other.cover).map(|(a, b)| f(*a, *b)).collect())
    }

    /// With an edge softened over about `radius` px.
    pub fn feathered(&self, radius: f32) -> Self {
        let r = (radius / 3.0).round() as usize;
        if r == 0 {
            return self.clone();
        }
        let (w, h) = (self.w as usize, self.h as usize);
        let mut a: Vec<f32> = self.cover.iter().map(|c| *c as f32).collect();
        let mut line = Vec::new();
        for _ in 0..3 {
            for y in 0..h {
                blur_line(&mut a[y * w..(y + 1) * w], r, &mut line);
            }
            let mut col = vec![0.0; h];
            for x in 0..w {
                for y in 0..h {
                    col[y] = a[y * w + x];
                }
                blur_line(&mut col, r, &mut line);
                for y in 0..h {
                    a[y * w + x] = col[y];
                }
            }
        }
        Self::of(self.w, self.h, a.into_iter().map(|v| v.round().clamp(0.0, 255.0) as u8).collect())
    }

    /// The box around what's picked: [min x, min y, max x, max y].
    pub fn bounds(&self) -> Option<[f32; 4]> {
        let w = self.w as usize;
        let mut b: Option<[usize; 4]> = None;
        for (y, row) in self.cover.chunks_exact(w.max(1)).enumerate() {
            if let Some(x0) = row.iter().position(|c| *c > 0) {
                let x1 = row.iter().rposition(|c| *c > 0).expect("has one") + 1;
                b = Some(b.map_or([x0, y, x1, y + 1], |b| [b[0].min(x0), b[1], b[2].max(x1), y + 1]));
            }
        }
        b.map(|b| b.map(|v| v as f32))
    }

    /// Its outline as straight runs along pixel edges: [x0, y0, x1, y1] each.
    pub fn outline(&self) -> Vec<[f32; 4]> {
        let (w, h) = (self.w as i32, self.h as i32);
        let on = |x: i32, y: i32| x >= 0 && y >= 0 && x < w && y < h && self.cover[(y * w + x) as usize] >= 128;
        let mut out = Vec::new();
        let Some(b) = self.bounds() else { return out };
        let [x0, y0, x1, y1] = b.map(|v| v as i32);
        for y in y0..=y1 {
            let mut start: Option<i32> = None;
            for x in x0..=x1 {
                match (on(x, y) != on(x, y - 1), start) {
                    (true, None) => start = Some(x),
                    (false, Some(s)) => {
                        out.push([s as f32, y as f32, x as f32, y as f32]);
                        start = None;
                    }
                    _ => {}
                }
            }
        }
        for x in x0..=x1 {
            let mut start: Option<i32> = None;
            for y in y0..=y1 {
                match (on(x, y) != on(x - 1, y), start) {
                    (true, None) => start = Some(y),
                    (false, Some(s)) => {
                        out.push([x as f32, s as f32, x as f32, y as f32]);
                        start = None;
                    }
                    _ => {}
                }
            }
        }
        out
    }

    /// `r` split in two: what's picked, and the rest.
    pub fn split(&self, r: &Raster) -> (Raster, Raster) {
        let (mut inside, mut outside) = (Raster::default(), Raster::default());
        for ((tx, ty), t) in r.tiles() {
            let (mut a, mut b) = (t.px().to_vec(), t.px().to_vec());
            for i in 0..(TILE * TILE) as usize {
                let k = self.at(tx * TILE + i as i32 % TILE, ty * TILE + i as i32 / TILE);
                for c in 0..4 {
                    let v = t.px()[i * 4 + c];
                    a[i * 4 + c] = (v as f32 * k).round() as u8;
                    b[i * 4 + c] = v - a[i * 4 + c];
                }
            }
            inside.put_tile((tx, ty), a);
            outside.put_tile((tx, ty), b);
        }
        inside.prune();
        outside.prune();
        (inside, outside)
    }
}

/// Adds `v` to the pixels between `a` and `b`, in part to the ones they end in.
fn span(row: &mut [f32], a: f32, b: f32, v: f32) {
    let (i, j) = (a.floor() as usize, b.floor() as usize);
    if i == j {
        if i < row.len() {
            row[i] += (b - a) * v;
        }
        return;
    }
    row[i] += (i as f32 + 1.0 - a) * v;
    let end = j.min(row.len());
    for p in &mut row[i + 1..end] {
        *p += v;
    }
    if j < row.len() {
        row[j] += (b - j as f32) * v;
    }
}

/// Averages each value with those up to `r` away (nothing past the ends).
fn blur_line(a: &mut [f32], r: usize, tmp: &mut Vec<f32>) {
    tmp.clear();
    tmp.extend_from_slice(a);
    let n = a.len();
    let k = 1.0 / (2 * r + 1) as f32;
    let mut sum: f32 = tmp[..r.min(n)].iter().sum();
    for i in 0..n {
        if i + r < n {
            sum += tmp[i + r];
        }
        a[i] = sum * k;
        if i >= r {
            sum -= tmp[i - r];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_cover_the_right_pixels_and_join() {
        let r = Selection::rect(100, 80, [10.0, 10.0, 20.5, 30.0]);
        assert_eq!((r.at(10, 10), r.at(9, 10), r.at(29, 39)), (1.0, 0.0, 1.0));
        assert!((r.at(30, 20) - 0.5).abs() < 0.01, "half a pixel is half picked");
        assert_eq!(r.bounds(), Some([10.0, 10.0, 31.0, 40.0]));
        let e = Selection::ellipse(100, 80, [50.0, 40.0, 20.0, 10.0]);
        assert_eq!((e.at(50, 40), e.at(31, 31)), (1.0, 0.0), "round corners");
        assert!(r.outline().len() == 4, "a rectangle has four sides: {:?}", r.outline());

        let both = r.joined(&e, Join::Add);
        assert!(both.at(15, 15) == 1.0 && both.at(60, 40) == 1.0);
        let hole = Selection::all(100, 80).joined(&e, Join::Remove);
        assert!(hole.at(50, 40) == 0.0 && hole.at(1, 1) == 1.0);
        assert_eq!(hole.inverted().at(50, 40), 1.0);
        let soft = r.feathered(9.0);
        assert!(soft.at(20, 25) > 0.9 && (0.3..0.7).contains(&soft.at(10, 25)), "the edge fades: {}", soft.at(10, 25));
    }

    #[test]
    fn splitting_shares_the_paint_out() {
        let mut r = Raster::default();
        for x in 0..40 {
            r.put_pixel(x, 5, [200, 0, 0, 200]);
        }
        let (a, b) = Selection::rect(64, 64, [0.0, 0.0, 20.0, 64.0]).split(&r);
        assert_eq!((a.pixel(5, 5)[3], b.pixel(5, 5)[3], a.pixel(30, 5)[3], b.pixel(30, 5)[3]), (200, 0, 0, 200));
        assert_eq!(Selection::of_drawing(&a, 64, 64).bounds(), Some([0.0, 5.0, 20.0, 6.0]));
    }
}
