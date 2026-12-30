//! Bending drawings: free distort (four corners), warp (a net of points) and liquify
//! (pushing paint around with a brush).

use crate::paint::{Flat, Raster};

/// Where the points of the box around a drawing go. `(u, v)` runs 0..1 across the box.
#[derive(Debug, Clone, PartialEq)]
pub enum Bend {
    /// Corners: top left, top right, bottom right, bottom left (in perspective).
    Corners([[f32; 2]; 4]),
    /// A 4×4 net, row by row: a smooth surface pulled by the points.
    Net([[f32; 2]; 16]),
}

impl Bend {
    /// The box as it is, ready to bend.
    pub fn corners(b: [f32; 4]) -> Bend {
        Bend::Corners([[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]])
    }

    pub fn net(b: [f32; 4]) -> Bend {
        Bend::Net(std::array::from_fn(|i| [b[0] + (b[2] - b[0]) * (i % 4) as f32 / 3.0, b[1] + (b[3] - b[1]) * (i / 4) as f32 / 3.0]))
    }

    pub fn points(&self) -> &[[f32; 2]] {
        match self {
            Bend::Corners(c) => c,
            Bend::Net(n) => n,
        }
    }

    pub fn points_mut(&mut self) -> &mut [[f32; 2]] {
        match self {
            Bend::Corners(c) => c,
            Bend::Net(n) => n,
        }
    }

    /// Where (u, v) goes.
    pub fn at(&self, u: f32, v: f32) -> [f32; 2] {
        match self {
            Bend::Corners([a, b, c, d]) => {
                // The square onto the four corners, in perspective.
                let (dx1, dx2, sx) = (b[0] - c[0], d[0] - c[0], a[0] - b[0] + c[0] - d[0]);
                let (dy1, dy2, sy) = (b[1] - c[1], d[1] - c[1], a[1] - b[1] + c[1] - d[1]);
                let det = dx1 * dy2 - dx2 * dy1;
                let (g, h) = if det.abs() < 1e-6 { (0.0, 0.0) } else { ((sx * dy2 - dx2 * sy) / det, (dx1 * sy - sx * dy1) / det) };
                let w = g * u + h * v + 1.0;
                if w < 0.05 || g < -0.95 || h < -0.95 || g + h < -0.95 {
                    // Folded over itself: no perspective fits, so blend the corners.
                    let m = |k: usize| (a[k] * (1.0 - u) + b[k] * u) * (1.0 - v) + (d[k] * (1.0 - u) + c[k] * u) * v;
                    return [m(0), m(1)];
                }
                let f = |k: usize, g: f32, h: f32| ((b[k] - a[k] + g * b[k]) * u + (d[k] - a[k] + h * d[k]) * v + a[k]) / w;
                [f(0, g, h), f(1, g, h)]
            }
            Bend::Net(p) => {
                // A cubic through the points, so the surface touches every one.
                let weights = |t: f32| -> [f32; 4] {
                    let t = t * 3.0;
                    std::array::from_fn(|i| (0..4).filter(|j| *j != i).map(|j| (t - j as f32) / (i as f32 - j as f32)).product())
                };
                let (wu, wv) = (weights(u), weights(v));
                let mut o = [0.0; 2];
                for (j, wv) in wv.iter().enumerate() {
                    for (i, wu) in wu.iter().enumerate() {
                        for k in 0..2 {
                            o[k] += p[j * 4 + i][k] * wu * wv;
                        }
                    }
                }
                o
            }
        }
    }
}

/// Cells along each side a bent picture is drawn with.
pub const CELLS: usize = 24;

/// `r` with the box `b` around it bent to `bend`.
pub fn bent(r: &Raster, b: [f32; 4], bend: &Bend) -> Raster {
    let src = Flat::of(r, [b[0].floor() as i32 - 1, b[1].floor() as i32 - 1, b[2].ceil() as i32 + 1, b[3].ceil() as i32 + 1]);
    // One pixel more all round, so edges come out smooth.
    let (bw, bh) = ((b[2] - b[0]).max(1.0), (b[3] - b[1]).max(1.0));
    let (mu, mv) = (1.0 / bw, 1.0 / bh);
    let grid: Vec<([f32; 2], [f32; 2])> = (0..=CELLS)
        .flat_map(|j| (0..=CELLS).map(move |i| (i, j)))
        .map(|(i, j)| {
            let u = -mu + (1.0 + 2.0 * mu) * i as f32 / CELLS as f32;
            let v = -mv + (1.0 + 2.0 * mv) * j as f32 / CELLS as f32;
            (bend.at(u, v), [b[0] + u * bw, b[1] + v * bh])
        })
        .collect();
    let mut lo = [f32::MAX; 2];
    let mut hi = [f32::MIN; 2];
    for (p, _) in &grid {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    // A runaway corner can't ask for an endless picture.
    let lim = 16384.0;
    let out_box = [lo[0].clamp(-lim, lim).floor() as i32, lo[1].clamp(-lim, lim).floor() as i32, hi[0].clamp(-lim, lim).ceil() as i32 + 1, hi[1].clamp(-lim, lim).ceil() as i32 + 1];
    if (out_box[2] - out_box[0]) as i64 * (out_box[3] - out_box[1]) as i64 > 120_000_000 {
        return r.clone();
    }
    let mut out = Flat::new(out_box);
    let n = CELLS + 1;
    for j in 0..CELLS {
        for i in 0..CELLS {
            let k = j * n + i;
            for t in [[k, k + 1, k + n + 1], [k, k + n + 1, k + n]] {
                triangle(&mut out, &src, t.map(|i| grid[i]));
            }
        }
    }
    out.to_raster()
}

/// Draws a triangle of `src`: each corner is (where it goes, where it comes from).
fn triangle(out: &mut Flat, src: &Flat, t: [([f32; 2], [f32; 2]); 3]) {
    let [(a, sa), (b, sb), (c, sc)] = t;
    let det = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
    if det.abs() < 1e-6 {
        return;
    }
    let min = |k: usize| a[k].min(b[k]).min(c[k]).floor() as i32;
    let max = |k: usize| a[k].max(b[k]).max(c[k]).ceil() as i32;
    // How much source goes in one pixel: average several samples when shrinking.
    let area = ((sb[0] - sa[0]) * (sc[1] - sa[1]) - (sc[0] - sa[0]) * (sb[1] - sa[1])).abs() / det.abs();
    let n = area.sqrt().ceil().clamp(1.0, 4.0) as i32;
    let [x0, y0, x1, y1] = out.rect;
    for y in min(1).max(y0)..=max(1).min(y1 - 1) {
        for x in min(0).max(x0)..=max(0).min(x1 - 1) {
            let place = |px: f32, py: f32| {
                let v = ((px - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (py - a[1])) / det;
                let w = ((b[0] - a[0]) * (py - a[1]) - (px - a[0]) * (b[1] - a[1])) / det;
                (v, w)
            };
            let (v, w) = place(x as f32 + 0.5, y as f32 + 0.5);
            const E: f32 = -1e-4;
            if v < E || w < E || v + w > 1.0 - E {
                continue;
            }
            let mut acc = [0.0f32; 4];
            for j in 0..n {
                for i in 0..n {
                    let (v, w) = if n == 1 { (v, w) } else { place(x as f32 + (i as f32 + 0.5) / n as f32, y as f32 + (j as f32 + 0.5) / n as f32) };
                    let s = src.sample(sa[0] + (sb[0] - sa[0]) * v + (sc[0] - sa[0]) * w, sa[1] + (sb[1] - sa[1]) * v + (sc[1] - sa[1]) * w);
                    for k in 0..4 {
                        acc[k] += s[k];
                    }
                }
            }
            out.put(x, y, acc.map(|v| (v / (n * n) as f32).round().clamp(0.0, 255.0) as u8));
        }
    }
}

/// What the Liquify brush does to the paint under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiquifyMode {
    /// Drags paint along with the pen.
    #[default]
    Push,
    TwirlRight,
    TwirlLeft,
    Pinch,
    Expand,
    /// Jagged shards.
    Crystals,
    /// Pulls paint to a line along the stroke.
    Edge,
    /// Brings back how it was before liquifying.
    Reconstruct,
}

impl LiquifyMode {
    pub const ALL: [LiquifyMode; 8] = [LiquifyMode::Push, LiquifyMode::TwirlRight, LiquifyMode::TwirlLeft, LiquifyMode::Pinch, LiquifyMode::Expand, LiquifyMode::Crystals, LiquifyMode::Edge, LiquifyMode::Reconstruct];

    pub fn name(self) -> &'static str {
        match self {
            LiquifyMode::Push => "push",
            LiquifyMode::TwirlRight => "twirl_right",
            LiquifyMode::TwirlLeft => "twirl_left",
            LiquifyMode::Pinch => "pinch",
            LiquifyMode::Expand => "expand",
            LiquifyMode::Crystals => "crystals",
            LiquifyMode::Edge => "edge",
            LiquifyMode::Reconstruct => "reconstruct",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LiquifyMode::Push => "Push",
            LiquifyMode::TwirlRight => "Twirl Right",
            LiquifyMode::TwirlLeft => "Twirl Left",
            LiquifyMode::Pinch => "Pinch",
            LiquifyMode::Expand => "Expand",
            LiquifyMode::Crystals => "Crystals",
            LiquifyMode::Edge => "Edge",
            LiquifyMode::Reconstruct => "Reconstruct",
        }
    }

    pub fn parse(s: &str) -> Option<LiquifyMode> {
        let s = s.trim().replace([' ', '-'], "_");
        LiquifyMode::ALL.into_iter().find(|m| m.name().eq_ignore_ascii_case(&s))
    }
}

/// Liquify at work on one drawing: how far each pixel's paint has moved, always taken
/// from the drawing as it was, so long pushing doesn't blur it.
pub struct Liquify {
    base: Flat,
    /// Where each pixel's paint comes from, relative to the pixel.
    from: Vec<[f32; 2]>,
    last: Option<[f32; 2]>,
}

impl Liquify {
    pub fn new(r: &Raster, w: u32, h: u32) -> Self {
        Liquify { base: Flat::of(r, [0, 0, w as i32, h as i32]), from: vec![[0.0; 2]; (w * h) as usize], last: None }
    }

    /// The pen touches down or lifts.
    pub fn lift(&mut self) {
        self.last = None;
    }

    /// The brush (`size` px across) goes to (x, y); `strength` 0..1. Changes `out`, which
    /// shows the drawing.
    #[allow(clippy::too_many_arguments)]
    pub fn drag(&mut self, out: &mut Raster, mode: LiquifyMode, x: f32, y: f32, size: f32, strength: f32, limit: Option<&crate::paint::PaintLimit>) {
        if !(x.is_finite() && y.is_finite()) {
            return;
        }
        let r = (size * 0.5).max(2.0);
        let start = self.last.unwrap_or([x, y]);
        let (dx, dy) = (x - start[0], y - start[1]);
        let dist = dx.hypot(dy);
        if mode == LiquifyMode::Push && self.last.is_none() {
            self.last = Some([x, y]);
            return;
        }
        let step = (r * 0.2).max(1.0);
        if self.last.is_some() && dist < step.min(2.0) && matches!(mode, LiquifyMode::Push | LiquifyMode::Edge) {
            return;
        }
        let n = (dist / step).ceil().max(1.0) as usize;
        for i in 1..=n {
            let t = i as f32 / n as f32;
            self.dab(mode, [start[0] + dx * t, start[1] + dy * t], [dx / n as f32, dy / n as f32], r, strength.clamp(0.0, 1.0));
        }
        self.last = Some([x, y]);
        self.show(out, [start[0].min(x) - r, start[1].min(y) - r, start[0].max(x) + r, start[1].max(y) + r], limit);
    }

    fn dab(&mut self, mode: LiquifyMode, c: [f32; 2], step: [f32; 2], r: f32, k: f32) {
        let (w, h) = (self.base.rect[2], self.base.rect[3]);
        let x0 = ((c[0] - r).floor() as i32).max(0);
        let y0 = ((c[1] - r).floor() as i32).max(0);
        let x1 = ((c[0] + r).ceil() as i32).min(w);
        let y1 = ((c[1] + r).ceil() as i32).min(h);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let from = &self.from;
        let moved = |x: f32, y: f32| -> [f32; 2] {
            // How far the paint at a point between pixels has moved.
            let (fx, fy) = ((x - 0.5).clamp(0.0, (w - 1) as f32), (y - 0.5).clamp(0.0, (h - 1) as f32));
            let (ix, iy) = (fx.floor() as i32, fy.floor() as i32);
            let (tx, ty) = (fx - ix as f32, fy - iy as f32);
            let at = |x: i32, y: i32| from[(y.min(h - 1) * w + x.min(w - 1)) as usize];
            let (a, b, c, d) = (at(ix, iy), at(ix + 1, iy), at(ix, iy + 1), at(ix + 1, iy + 1));
            std::array::from_fn(|k| (a[k] * (1.0 - tx) + b[k] * tx) * (1.0 - ty) + (c[k] * (1.0 - tx) + d[k] * tx) * ty)
        };
        let along = step[0].hypot(step[1]);
        let mut new = Vec::with_capacity(((x1 - x0) * (y1 - y0)) as usize);
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let (ox, oy) = (px - c[0], py - c[1]);
                let d = ox.hypot(oy) / r;
                let old = from[(y * w + x) as usize];
                if d >= 1.0 {
                    new.push(old);
                    continue;
                }
                let f = (1.0 - d * d).powi(2) * k;
                // The point this pixel takes its paint from now.
                let (qx, qy) = match mode {
                    LiquifyMode::Push => (px - step[0] * f, py - step[1] * f),
                    LiquifyMode::TwirlRight | LiquifyMode::TwirlLeft => {
                        let a = 0.12 * f * if mode == LiquifyMode::TwirlRight { -1.0 } else { 1.0 };
                        let (s, co) = a.sin_cos();
                        (c[0] + ox * co - oy * s, c[1] + ox * s + oy * co)
                    }
                    LiquifyMode::Pinch => (px + ox * 0.08 * f, py + oy * 0.08 * f),
                    LiquifyMode::Expand => (px - ox * 0.08 * f, py - oy * 0.08 * f),
                    LiquifyMode::Crystals => {
                        let cell = (r / 6.0).max(3.0);
                        let (cx, cy) = ((px / cell).floor(), (py / cell).floor());
                        let n = |s: f32| ((cx * 127.1 + cy * 311.7 + s).sin() * 43758.547).fract();
                        (px + n(0.0) * f * 2.5, py + n(74.7) * f * 2.5)
                    }
                    LiquifyMode::Edge => {
                        if along < 1e-3 {
                            (px, py)
                        } else {
                            let nrm = [-step[1] / along, step[0] / along];
                            let off = ox * nrm[0] + oy * nrm[1];
                            (px + nrm[0] * off * 0.08 * f, py + nrm[1] * off * 0.08 * f)
                        }
                    }
                    LiquifyMode::Reconstruct => {
                        let keep = 1.0 - 0.15 * f;
                        new.push([old[0] * keep, old[1] * keep]);
                        continue;
                    }
                };
                let m = moved(qx, qy);
                new.push([qx - px + m[0], qy - py + m[1]]);
            }
        }
        let bw = (x1 - x0) as usize;
        for (j, row) in new.chunks_exact(bw).enumerate() {
            let o = (y0 as usize + j) * w as usize + x0 as usize;
            self.from[o..o + bw].copy_from_slice(row);
        }
    }

    /// Redraws the box `b` of `out` from the drawing as it was.
    fn show(&self, out: &mut Raster, b: [f32; 4], limit: Option<&crate::paint::PaintLimit>) {
        let (w, h) = (self.base.rect[2], self.base.rect[3]);
        let rect = [(b[0].floor() as i32).max(0), (b[1].floor() as i32).max(0), (b[2].ceil() as i32).min(w), (b[3].ceil() as i32).min(h)];
        if rect[0] >= rect[2] || rect[1] >= rect[3] {
            return;
        }
        let mut f = Flat::new(rect);
        for y in rect[1]..rect[3] {
            for x in rect[0]..rect[2] {
                let m = self.from[(y * w + x) as usize];
                let was = self.base.get(x, y);
                let mut p = if m[0].abs() < 1e-3 && m[1].abs() < 1e-3 { was } else { self.base.sample(x as f32 + 0.5 + m[0], y as f32 + 0.5 + m[1]).map(|v| v.round().clamp(0.0, 255.0) as u8) };
                if let Some(l) = limit
                    && p != was
                {
                    p = l.held(was, p, x, y);
                }
                f.put(x, y, p);
            }
        }
        out.put_flat(&f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block() -> Raster {
        let mut f = Flat::new([40, 40, 80, 80]);
        for y in 40..80 {
            for x in 40..80 {
                f.put(x, y, [200, 40, 10, 255]);
            }
        }
        f.to_raster()
    }

    #[test]
    fn an_unbent_box_keeps_the_picture_and_corners_go_where_put() {
        let r = block();
        let b = r.bounds().unwrap();
        for bend in [Bend::corners(b), Bend::net(b)] {
            let same = bent(&r, b, &bend);
            for (x, y) in [(41, 41), (60, 60), (78, 78), (39, 60), (81, 60)] {
                assert_eq!(same.pixel(x, y), r.pixel(x, y), "{x},{y}");
            }
        }
        // The right side pulled out: wider at the right, still solid inside.
        let q = Bend::Corners([[40.0, 40.0], [140.0, 20.0], [140.0, 100.0], [40.0, 80.0]]);
        let out = bent(&r, b, &q);
        assert_eq!((out.pixel(130, 30)[3], out.pixel(130, 95)[3], out.pixel(50, 30)[3]), (255, 255, 0));
        for (i, c) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].into_iter().enumerate() {
            let p = q.at(c.0, c.1);
            assert!((p[0] - q.points()[i][0]).abs() < 0.01 && (p[1] - q.points()[i][1]).abs() < 0.01);
        }
        // No holes between the cells.
        let holes: Vec<_> = (32..88).flat_map(|y| (100..137).map(move |x| (x, y))).filter(|(x, y)| out.pixel(*x, *y)[3] < 254).map(|(x, y)| (x, y, out.pixel(x, y)[3])).collect();
        assert!(holes.is_empty(), "{holes:?}");
    }

    #[test]
    fn liquify_pushes_paint_and_reconstruct_brings_it_back() {
        let r = block();
        let mut out = r.clone();
        let mut l = Liquify::new(&r, 200, 200);
        for x in 0..=10 {
            l.drag(&mut out, LiquifyMode::Push, 70.0 + x as f32 * 3.0, 60.0, 50.0, 1.0, None);
        }
        l.lift();
        assert!(out.pixel(90, 60)[3] > 200, "paint went right with the brush");
        assert_eq!(out.pixel(150, 60)[3], 0);
        assert_eq!(out.pixel(45, 45), r.pixel(45, 45), "untouched away from the brush");
        for _ in 0..80 {
            for x in 0..=6 {
                l.drag(&mut out, LiquifyMode::Reconstruct, 60.0 + x as f32 * 8.0, 60.0, 80.0, 1.0, None);
            }
        }
        assert!(out.pixel(90, 60)[3] < 60, "back to how it was: {:?}", out.pixel(90, 60));
    }
}
