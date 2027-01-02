//! Smooth slow motion: makes the pictures between two video frames from how things move
//! between them, so slowed-down video doesn't stutter.
//!
//! 1. [`Motion::between`] measures where every part of each frame goes in the other (dense
//!    inverse search: small patches matched coarse to fine, then smoothed along the
//!    picture's edges), on a copy about [`WORK`] pixels wide. One pair serves every
//!    in-between moment.
//! 2. [`Motion::frame`] carries that motion to the moment wanted, pulls both frames there
//!    and mixes them. What only one frame shows (behind something that moved) comes from
//!    that frame alone, which is what keeps edges from ghosting. Where neither frame can be
//!    followed (flashes, sprays, very fast action) it eases into a plain fade: soft, not torn.
//!
//! [`Smoother`] does this for the preview and the export: it picks the two frames, and keeps
//! the last pairs' motion.
//!
//! Plain arithmetic on the processor: no AI model, no download, the same on every computer.

use std::sync::Arc;

use rayon::prelude::*;

use crate::{Decoder, RgbaFrame};

/// Motion is measured on a copy whose long side is at most about this many pixels.
const WORK: u32 = 512;
/// Patches are this big and this far apart (pixels of the working copy).
const PATCH: usize = 8;
const STEP: usize = 4;
/// Refinement steps for each patch.
const ITERATIONS: usize = 6;

/// When this much of the surroundings can't be followed, a fade begins to show, and is all
/// that shows.
const DOUBT: (f32, f32) = (0.35, 0.7);

type V2 = [f32; 2];

/// A one-channel picture, 0..255.
#[derive(Clone)]
struct Gray {
    w: usize,
    h: usize,
    px: Vec<f32>,
}

impl Gray {
    /// Brightness of `f`, averaged over `k`×`k` squares.
    fn of(f: &RgbaFrame, k: usize) -> Gray {
        let (fw, fh) = (f.width as usize, f.height as usize);
        let (w, h) = (fw.div_ceil(k), fh.div_ceil(k));
        let mut px = vec![0.0; w * h];
        px.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let rows = y * k..((y + 1) * k).min(fh);
            for (x, out) in row.iter_mut().enumerate() {
                let (x0, x1) = (x * k, ((x + 1) * k).min(fw));
                let mut sum = 0u32;
                for yy in rows.clone() {
                    for p in f.data[(yy * fw + x0) * 4..(yy * fw + x1) * 4].chunks_exact(4) {
                        sum += p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29;
                    }
                }
                *out = sum as f32 / (256 * (x1 - x0) * rows.len()) as f32;
            }
        });
        Gray { w, h, px }
    }

    fn half(&self) -> Gray {
        let (w, h) = (self.w.div_ceil(2), self.h.div_ceil(2));
        let px = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w * 2, i / w * 2);
                let (x1, y1) = ((x + 1).min(self.w - 1), (y + 1).min(self.h - 1));
                (self.px[y * self.w + x] + self.px[y * self.w + x1] + self.px[y1 * self.w + x] + self.px[y1 * self.w + x1]) / 4.0
            })
            .collect();
        Gray { w, h, px }
    }

    fn at(&self, x: f32, y: f32) -> f32 {
        let (i, j, fx, fy) = cell(x, y, self.w, self.h);
        let (i1, j1) = ((i + 1).min(self.w - 1), (j + 1).min(self.h - 1));
        let (p, q) = (&self.px[j * self.w..], &self.px[j1 * self.w..]);
        (p[i] + (p[i1] - p[i]) * fx) * (1.0 - fy) + (q[i] + (q[i1] - q[i]) * fx) * fy
    }
}

/// The pixel at or before a position kept inside `w`×`h`, and how far past it that is.
fn cell(x: f32, y: f32, w: usize, h: usize) -> (usize, usize, f32, f32) {
    let (x, y) = (x.clamp(0.0, (w - 1) as f32), y.clamp(0.0, (h - 1) as f32));
    let (i, j) = (x as usize, y as usize);
    (i, j, x - i as f32, y - j as f32)
}

fn sample(v: &[V2], w: usize, h: usize, x: f32, y: f32) -> V2 {
    let (i, j, fx, fy) = cell(x, y, w, h);
    let (i1, j1) = ((i + 1).min(w - 1), (j + 1).min(h - 1));
    std::array::from_fn(|c| {
        let (a, b, d, e) = (v[j * w + i][c], v[j * w + i1][c], v[j1 * w + i][c], v[j1 * w + i1][c]);
        (a + (b - a) * fx) * (1.0 - fy) + (d + (e - d) * fx) * fy
    })
}

/// One patch of the first frame: its pixels and slopes, ready to be looked for.
struct Patch {
    x: usize,
    y: usize,
    px: [f32; PATCH * PATCH],
    gx: [f32; PATCH * PATCH],
    gy: [f32; PATCH * PATCH],
    mean: f32,
    /// Inverse of the slopes' 2×2 matrix.
    inv: [f32; 3],
}

impl Patch {
    fn new(a: &Gray, x: usize, y: usize) -> Patch {
        let (mut px, mut gx, mut gy) = ([0.0; PATCH * PATCH], [0.0; PATCH * PATCH], [0.0; PATCH * PATCH]);
        let p = |x: usize, y: usize| a.px[y.min(a.h - 1) * a.w + x.min(a.w - 1)];
        // A little is added to the matrix so flat patches stay where they are.
        let (mut sum, mut xx, mut xy, mut yy) = (0.0, 40.0, 0.0, 40.0);
        for j in 0..PATCH {
            for i in 0..PATCH {
                let (k, u, v) = (j * PATCH + i, x + i, y + j);
                px[k] = p(u, v);
                gx[k] = (p(u + 1, v) - p(u.saturating_sub(1), v)) / 2.0;
                gy[k] = (p(u, v + 1) - p(u, v.saturating_sub(1))) / 2.0;
                sum += px[k];
                xx += gx[k] * gx[k];
                xy += gx[k] * gy[k];
                yy += gy[k] * gy[k];
            }
        }
        let det = xx * yy - xy * xy;
        Patch { x, y, px, gx, gy, mean: sum / (PATCH * PATCH) as f32, inv: [yy / det, -xy / det, xx / det] }
    }

    /// The differences from `b` at the offset `u`, without the overall brightness (`.0`),
    /// and how well it fits (`.1`, lower is better).
    fn compare(&self, b: &Gray, u: V2) -> ([f32; PATCH * PATCH], f32) {
        let mut d = [0.0; PATCH * PATCH];
        let (x, y) = (self.x as f32 + u[0], self.y as f32 + u[1]);
        let mut sum = 0.0;
        if x >= 0.0 && y >= 0.0 && x < (b.w as isize - PATCH as isize - 1) as f32 && y < (b.h as isize - PATCH as isize - 1) as f32 {
            // Wholly inside: every pixel has the same weights.
            let (i, j) = (x as usize, y as usize);
            let (fx, fy) = (x - i as f32, y - j as f32);
            let k = [(1.0 - fx) * (1.0 - fy), fx * (1.0 - fy), (1.0 - fx) * fy, fx * fy];
            for (r, out) in d.chunks_exact_mut(PATCH).enumerate() {
                let p = &b.px[(j + r) * b.w + i..][..PATCH + 1];
                let q = &b.px[(j + r + 1) * b.w + i..][..PATCH + 1];
                for (c, o) in out.iter_mut().enumerate() {
                    *o = p[c] * k[0] + p[c + 1] * k[1] + q[c] * k[2] + q[c + 1] * k[3];
                }
            }
        } else {
            for (k, o) in d.iter_mut().enumerate() {
                *o = b.at(x + (k % PATCH) as f32, y + (k / PATCH) as f32);
            }
        }
        for o in &d {
            sum += o;
        }
        let light = sum / (PATCH * PATCH) as f32 - self.mean;
        let mut cost = light * light * 0.25 * (PATCH * PATCH) as f32;
        for (o, p) in d.iter_mut().zip(&self.px) {
            *o -= p + light;
            cost += *o * *o;
        }
        (d, cost)
    }

    /// The best of `from`, moved to where it fits best.
    fn find(&self, b: &Gray, from: &[V2]) -> (V2, f32) {
        let mut best = (from[0], f32::MAX);
        let mut diff = [0.0; PATCH * PATCH];
        for (i, &u) in from.iter().enumerate() {
            if from[..i].iter().any(|o| (o[0] - u[0]).abs() + (o[1] - u[1]).abs() < 0.3) {
                continue;
            }
            let (d, cost) = self.compare(b, u);
            // The first guess comes from the larger picture: others must be clearly better.
            let cost = if i == 0 { cost } else { cost * 1.05 + 8.0 };
            if cost < best.1 {
                (best, diff) = ((u, cost), d);
            }
        }
        let start = best.0;
        for _ in 0..ITERATIONS {
            let (mut sx, mut sy) = (0.0, 0.0);
            for k in 0..PATCH * PATCH {
                sx += self.gx[k] * diff[k];
                sy += self.gy[k] * diff[k];
            }
            let (dx, dy) = (self.inv[0] * sx + self.inv[1] * sy, self.inv[1] * sx + self.inv[2] * sy);
            let u = [best.0[0] - dx, best.0[1] - dy];
            if (u[0] - start[0]).hypot(u[1] - start[1]) > PATCH as f32 {
                break;
            }
            let (d, cost) = self.compare(b, u);
            if cost >= best.1 {
                break;
            }
            (best, diff) = ((u, cost), d);
            if dx * dx + dy * dy < 0.0009 {
                break;
            }
        }
        best
    }
}

/// Where each pixel of `a` is in `b` (as an offset), for pyramids with the largest first.
fn flow(a: &[Gray], b: &[Gray]) -> Vec<V2> {
    let mut coarse: Option<(Vec<V2>, usize, usize)> = None;
    for (a, b) in a.iter().zip(b).rev() {
        let (w, h) = (a.w, a.h);
        let start = match &coarse {
            None => vec![[0.0; 2]; w * h],
            Some((v, cw, ch)) => (0..w * h).into_par_iter().map(|i| sample(v, *cw, *ch, (i % w) as f32 / 2.0 - 0.25, (i / w) as f32 / 2.0 - 0.25).map(|c| c * 2.0)).collect(),
        };
        let (cols, rows) = ((w.saturating_sub(PATCH)).div_ceil(STEP) + 1, (h.saturating_sub(PATCH)).div_ceil(STEP) + 1);
        let corner = |i: usize| ((i % cols * STEP).min(w.saturating_sub(PATCH)), (i / cols * STEP).min(h.saturating_sub(PATCH)));
        let patches: Vec<Patch> = (0..cols * rows).into_par_iter().map(|i| Patch::new(a, corner(i).0, corner(i).1)).collect();
        let near = |p: &Patch, dx: isize, dy: isize| {
            let x = (p.x + PATCH / 2).saturating_add_signed(dx).min(w - 1);
            start[(p.y + PATCH / 2).saturating_add_signed(dy).min(h - 1) * w + x]
        };
        let mut found: Vec<(V2, f32)> = patches.par_iter().map(|p| p.find(b, &[near(p, 0, 0), near(p, -10, 0), near(p, 10, 0), near(p, 0, -10), near(p, 0, 10), [0.0; 2]])).collect();
        // Good matches spread to their neighbors.
        for reach in [1isize, 2] {
            found = (0..patches.len())
                .into_par_iter()
                .map(|i| {
                    let (x, y) = ((i % cols) as isize, (i / cols) as isize);
                    let get = |dx: isize, dy: isize| found[((y + dy).clamp(0, rows as isize - 1) * cols as isize + (x + dx).clamp(0, cols as isize - 1)) as usize].0;
                    patches[i].find(b, &[get(0, 0), get(-reach, 0), get(reach, 0), get(0, -reach), get(0, reach)])
                })
                .collect();
        }
        // Each pixel: the patches over it, those that fit it best counting most.
        let mut dense = vec![[0.0; 2]; w * h];
        dense.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let (r0, r1) = ((y.saturating_sub(PATCH - 1)).div_ceil(STEP), (y / STEP).min(rows - 1));
            for (x, out) in row.iter_mut().enumerate() {
                let (c0, c1) = ((x.saturating_sub(PATCH - 1)).div_ceil(STEP), (x / STEP).min(cols - 1));
                let (mut sum, mut u) = (0.0, [0.0; 2]);
                let here = a.px[y * w + x];
                for r in r0.min(r1)..=r1 {
                    for c in c0.min(c1)..=c1 {
                        let (v, cost) = found[r * cols + c];
                        let d = (b.at(x as f32 + v[0], y as f32 + v[1]) - here).abs();
                        let k = 1.0 / ((d + 1.0) * (d + 1.0) * (1.0 + cost / 400.0));
                        sum += k;
                        u = [u[0] + v[0] * k, u[1] + v[1] * k];
                    }
                }
                *out = u.map(|c| c / sum);
            }
        });
        for gap in [1, 2] {
            dense = calm(a, b, &dense, gap);
        }
        coarse = Some((dense, w, h));
    }
    coarse.expect("at least one size").0
}

/// Smooths motion among pixels that look alike, trusting those that match: keeps its
/// borders on the picture's edges. Looks at 5×5 pixels, `gap` apart.
fn calm(a: &Gray, b: &Gray, v: &[V2], gap: isize) -> Vec<V2> {
    let (w, h) = (a.w, a.h);
    let trust: Vec<f32> = (0..w * h)
        .into_par_iter()
        .map(|i| {
            let d = b.at((i % w) as f32 + v[i][0], (i / w) as f32 + v[i][1]) - a.px[i];
            1.0 / (1.0 + d * d / 30.0)
        })
        .collect();
    (0..w * h)
        .into_par_iter()
        .with_min_len(w)
        .map(|i| {
            let (x, y, here) = ((i % w) as isize, (i / w) as isize, a.px[i]);
            let (mut sum, mut u) = (0.0, [0.0; 2]);
            for dy in -2..=2isize {
                let row = (y + dy * gap).clamp(0, h as isize - 1) * w as isize;
                for dx in -2..=2isize {
                    let j = (row + (x + dx * gap).clamp(0, w as isize - 1)) as usize;
                    let d = a.px[j] - here;
                    let k = trust[j] / (1.0 + d * d / 60.0);
                    sum += k;
                    u = [u[0] + v[j][0] * k, u[1] + v[j][1] * k];
                }
            }
            u.map(|c| c / sum)
        })
        .collect()
}

/// How much of each pixel (0..1) the other frame doesn't show: following the motion there
/// and back ends somewhere else.
fn hidden(w: usize, h: usize, go: &[V2], back: &[V2]) -> Vec<f32> {
    (0..w * h)
        .into_par_iter()
        .map(|i| {
            let u = go[i];
            let (x, y) = ((i % w) as f32 + u[0], (i / w) as f32 + u[1]);
            let v = sample(back, w, h, x, y);
            let miss = (u[0] + v[0]).hypot(u[1] + v[1]);
            let far = u[0].hypot(u[1]) + v[0].hypot(v[1]);
            ((miss - 0.6 - far * 0.05) / (0.8 + far * 0.05)).clamp(0.0, 1.0)
        })
        .collect()
}

/// How things move between two frames.
pub struct Motion {
    /// Size of the working copy, and how many picture pixels one of its pixels is.
    w: usize,
    h: usize,
    k: usize,
    go: Vec<V2>,
    back: Vec<V2>,
    hidden: [Vec<f32>; 2],
    /// Detail that stays in place while things move behind it: logos, captions.
    still: Vec<bool>,
    /// The part (0..1) of the picture that couldn't be followed.
    pub lost: f32,
    /// The frames don't belong together: the video cuts between them.
    pub cut: bool,
}

/// Two frames that show the same picture (video made from fewer frames repeats some).
/// Looks at small squares, so that something small that moves counts.
pub fn same(a: &RgbaFrame, b: &RgbaFrame) -> bool {
    const SQUARE: usize = 16;
    if (a.width, a.height) != (b.width, b.height) {
        return false;
    }
    let row = a.width as usize * 4;
    a.data.par_chunks(row * SQUARE).zip(b.data.par_chunks(row * SQUARE)).all(|(p, q)| {
        (0..row).step_by(SQUARE * 4).all(|x| {
            let end = (x + SQUARE * 4).min(row);
            let (mut sum, mut n) = (0u32, 0u32);
            for (p, q) in p.chunks_exact(row).zip(q.chunks_exact(row)).step_by(2) {
                sum += p[x..end].iter().zip(&q[x..end]).map(|(a, b)| a.abs_diff(*b) as u32).sum::<u32>();
                n += (end - x) as u32;
            }
            sum * 2 <= n * 3
        })
    })
}

impl Motion {
    /// `before` gives the frame before `a`, asked for only when the two are so unlike that
    /// this may be a cut: then the picture jumps much more than it did just before.
    pub fn between(a: &RgbaFrame, b: &RgbaFrame, before: impl FnOnce() -> Option<Arc<RgbaFrame>>) -> Motion {
        let k = a.width.max(a.height).div_ceil(WORK).max(1) as usize;
        let pyramid = |f: &RgbaFrame| {
            let mut v = vec![Gray::of(f, k)];
            while v.len() < 7 && v.last().is_some_and(|g| g.w.min(g.h) >= PATCH * 4) {
                v.push(v[v.len() - 1].half());
            }
            v
        };
        let (pa, pb) = rayon::join(|| pyramid(a), || pyramid(b));
        let (go, back) = rayon::join(|| flow(&pa, &pb), || flow(&pb, &pa));
        let (w, h) = (pa[0].w, pa[0].h);
        let hidden = [hidden(w, h, &go, &back), hidden(w, h, &back, &go)];
        let (lost, off) = stats(&pa[0], &pb[0], &go, &hidden);
        let still = still(&pa[0], &pb[0]);
        let cut = (lost > 0.9 && off > 30.0) || (lost > 0.6 && off > 6.0 && jumps(&pa[0], &pb[0], k, before));
        Motion { w, h, k, go, back, hidden, still, lost, cut }
    }

    /// The picture at `t` (0 = `a`, 1 = `b`), which must be the frames this was made from.
    /// At a cut: the nearer frame.
    pub fn frame(&self, a: &RgbaFrame, b: &RgbaFrame, t: f32) -> RgbaFrame {
        if self.cut {
            return if t < 0.5 { a.clone() } else { b.clone() };
        }
        let (w, h) = (self.w, self.h);
        // The motion as seen at `t`: both frames' pixels carried there.
        let mut at = vec![[0.0f32; 3]; w * h];
        for (v, hidden, far, share, sign) in [(&self.go, &self.hidden[0], t, 1.0 - t, 1.0), (&self.back, &self.hidden[1], 1.0 - t, t, -1.0)] {
            for (i, u) in v.iter().enumerate() {
                let (x, y) = ((i % w) as f32 + u[0] * far, (i / w) as f32 + u[1] * far);
                if x < 0.0 || y < 0.0 || x > (w - 1) as f32 || y > (h - 1) as f32 {
                    continue;
                }
                let k = (share + 0.05) * (1.02 - hidden[i]);
                let (i, j, fx, fy) = cell(x, y, w, h);
                for (i, j, c) in [(i, j, (1.0 - fx) * (1.0 - fy)), (i + 1, j, fx * (1.0 - fy)), (i, j + 1, (1.0 - fx) * fy), (i + 1, j + 1, fx * fy)] {
                    if i < w && j < h {
                        let (o, c) = (&mut at[j * w + i], c * k);
                        *o = [o[0] + u[0] * sign * c, o[1] + u[1] * sign * c, o[2] + c];
                    }
                }
            }
        }
        fill(&mut at, w, h);
        // Then how much of the second frame to use.
        let mut mixed: Vec<[f32; 4]> = at
            .par_iter()
            .enumerate()
            .map(|(i, v)| {
                if self.still[i] {
                    return [0.0, 0.0, t, 0.0];
                }
                let (x, y) = ((i % w) as f32, (i / w) as f32);
                let only = |h: &[f32], x: f32, y: f32| {
                    let (i, j, _, _) = cell(x + 0.5, y + 0.5, w, h.len() / w);
                    h[j * w + i]
                };
                let out = |x: f32, y: f32| x < -0.5 || y < -0.5 || x > w as f32 - 0.5 || y > h as f32 - 0.5;
                let (ax, ay) = (x - v[0] * t, y - v[1] * t);
                let (bx, by) = (x + v[0] * (1.0 - t), y + v[1] * (1.0 - t));
                let (ha, hb) = (only(&self.hidden[0], ax, ay), only(&self.hidden[1], bx, by));
                let (mut ka, mut kb, mut doubt) = ((1.0 - t) * (1.02 - hb), t * (1.02 - ha), ha.min(hb));
                match (out(ax, ay), out(bx, by)) {
                    (true, false) => (ka, doubt) = (0.0, 0.0),
                    (false, true) => (kb, doubt) = (0.0, 0.0),
                    _ => {}
                }
                [v[0], v[1], if ka + kb > 0.0 { kb / (ka + kb) } else { t }, doubt]
            })
            .collect();
        // Doubt counts where much around is doubtful, and has soft borders.
        let doubt = spread(&mixed.iter().map(|m| m[3]).collect::<Vec<_>>(), w, h);
        for ((m, d), still) in mixed.iter_mut().zip(doubt).zip(&self.still) {
            m[3] = if *still { 0.0 } else { ((d - DOUBT.0) / (DOUBT.1 - DOUBT.0)).clamp(0.0, 1.0) };
        }
        let (fw, k) = (a.width as usize, self.k as f32);
        let mut f = RgbaFrame::new(a.width, a.height);
        f.data.par_chunks_mut(fw * 4).enumerate().for_each(|(y, row)| {
            let (_, j, _, fy) = cell(0.0, (y as f32 + 0.5) / k - 0.5, w, h);
            let (p, q) = (&mixed[j * w..][..w], &mixed[(j + 1).min(h - 1) * w..][..w]);
            for (x, out) in row.chunks_exact_mut(4).enumerate() {
                let (i, _, fx, _) = cell((x as f32 + 0.5) / k - 0.5, 0.0, w, h);
                let i1 = (i + 1).min(w - 1);
                let m: [f32; 4] = std::array::from_fn(|c| (p[i][c] + (p[i1][c] - p[i][c]) * fx) * (1.0 - fy) + (q[i][c] + (q[i1][c] - q[i][c]) * fx) * fy);
                let n = (y * fw + x) * 4;
                let (x, y) = (x as f32, y as f32);
                let pa = if m[2] < 0.995 { pixel(a, x - m[0] * k * t, y - m[1] * k * t) } else { [0.0; 4] };
                let pb = if m[2] > 0.005 { pixel(b, x + m[0] * k * (1.0 - t), y + m[1] * k * (1.0 - t)) } else { [0.0; 4] };
                let s = if m[2] >= 0.995 { 1.0 } else if m[2] <= 0.005 { 0.0 } else { m[2] };
                for c in 0..4 {
                    let mut v = pa[c] + (pb[c] - pa[c]) * s;
                    if m[3] > 0.0 {
                        let (a, b) = (a.data[n + c] as f32, b.data[n + c] as f32);
                        v += (a + (b - a) * t - v) * m[3];
                    }
                    out[c] = (v + 0.5) as u8;
                }
            }
        });
        f
    }
}

/// The average of the 17×17 places around each.
fn spread(v: &[f32], w: usize, h: usize) -> Vec<f32> {
    const R: isize = 8;
    // Averages along the rows and turns the picture: twice does both directions.
    let along = |v: &[f32], w: usize, h: usize| {
        let mut out = vec![0.0; w * h];
        out.par_chunks_mut(h).enumerate().for_each(|(x, column)| {
            for (row, o) in v.chunks_exact(w).zip(column) {
                *o = (-R..=R).map(|d| row[x.saturating_add_signed(d).min(w - 1)]).sum::<f32>() / (2 * R + 1) as f32;
            }
        });
        out
    };
    along(&along(v, w, h), h, w)
}

/// Pixels whose surroundings (5×5) have detail and are the same in both frames.
fn still(a: &Gray, b: &Gray) -> Vec<bool> {
    let (w, h) = (a.w, a.h);
    (0..w * h)
        .into_par_iter()
        .with_min_len(w)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            if x < 2 || y < 2 || x + 3 > w || y + 3 > h || (a.px[i] - b.px[i]).abs() > 6.0 {
                return false;
            }
            let (mut change, mut detail) = (0.0, 0.0);
            for j in y - 2..=y + 2 {
                for k in j * w + x - 2..j * w + x + 2 {
                    let (d, s) = (b.px[k] - a.px[k], a.px[k + 1] - a.px[k]);
                    change += d * d;
                    detail += s * s;
                }
            }
            detail > 20.0 * 100.0 && change < detail * 0.04
        })
        .collect()
}

/// How much is hidden on average, and how far matched pixels are off.
fn stats(a: &Gray, b: &Gray, go: &[V2], hidden: &[Vec<f32>; 2]) -> (f32, f32) {
    let (w, n) = (a.w, a.px.len() as f32);
    let lost = (hidden[0].iter().sum::<f32>() + hidden[1].iter().sum::<f32>()) / (2.0 * n);
    let off = (0..a.px.len()).into_par_iter().map(|i| (b.at((i % w) as f32 + go[i][0], (i / w) as f32 + go[i][1]) - a.px[i]).abs()).sum::<f32>() / n;
    (lost, off)
}

fn change(a: &Gray, b: &Gray) -> f32 {
    a.px.iter().zip(&b.px).map(|(a, b)| (a - b).abs()).sum::<f32>() / a.px.len() as f32
}

/// Is `b` much less like `a` than `a` is like the frame before it? (In fast action all of
/// them differ.) Unknown, as at the start of a video, counts as yes.
fn jumps(a: &Gray, b: &Gray, k: usize, before: impl FnOnce() -> Option<Arc<RgbaFrame>>) -> bool {
    let now = change(a, b);
    before().is_none_or(|f| now > 2.4 * change(&Gray::of(&f, k), a).max(1.0))
}

fn small(f: &RgbaFrame) -> usize {
    f.width.max(f.height).div_ceil(WORK / 4).max(1) as usize
}

/// Do two frames belong to different shots? A quick look, without following motion.
fn cuts(a: &RgbaFrame, b: &RgbaFrame, before: impl FnOnce() -> Option<Arc<RgbaFrame>>) -> bool {
    let k = small(a);
    let (ga, gb) = (Gray::of(a, k), Gray::of(b, k));
    change(&ga, &gb) > 15.0 && jumps(&ga, &gb, k, before)
}

/// A mix of two frames without following motion: cheap, but moving things double.
pub fn blend(a: &RgbaFrame, b: &RgbaFrame, t: f32) -> RgbaFrame {
    let k = (t.clamp(0.0, 1.0) * 256.0).round() as u32;
    let mut f = RgbaFrame::new(a.width, a.height);
    f.data.par_chunks_mut(1 << 16).zip(a.data.par_chunks(1 << 16)).zip(b.data.par_chunks(1 << 16)).for_each(|((o, a), b)| {
        for ((o, a), b) in o.iter_mut().zip(a).zip(b) {
            *o = ((*a as u32 * (256 - k) + *b as u32 * k + 128) >> 8) as u8;
        }
    });
    f
}

/// Divides summed motion by its weight; places nothing moved to get it from around them.
fn fill(v: &mut [[f32; 3]], w: usize, h: usize) {
    if w > 1 || h > 1 {
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let mut small = vec![[0.0f32; 3]; cw * ch];
        for (i, p) in v.iter().enumerate() {
            let o = &mut small[i / w / 2 * cw + i % w / 2];
            // Kept small, so that near places count more than far ones.
            *o = std::array::from_fn(|c| o[c] + p[c].clamp(-1e6, 1e6));
        }
        if v.iter().any(|p| p[2] < 0.05) {
            fill(&mut small, cw, ch);
            for (i, p) in v.iter_mut().enumerate() {
                let (x, y) = (i % w, i / w);
                let s = small[y / 2 * cw + x / 2];
                let k = (0.05 - p[2]).max(0.0);
                *p = [p[0] + s[0] * k, p[1] + s[1] * k, p[2] + k];
            }
        }
    }
    for p in v.iter_mut() {
        *p = if p[2] > 0.0 { [p[0] / p[2], p[1] / p[2], 1.0] } else { [0.0, 0.0, 1.0] };
    }
}

/// A pixel between pixels, kept sharp (Catmull-Rom).
fn pixel(f: &RgbaFrame, x: f32, y: f32) -> [f32; 4] {
    let (w, h) = (f.width as usize, f.height as usize);
    let (i, j, fx, fy) = cell(x, y, w, h);
    let at = |x: usize, y: usize| -> [f32; 4] {
        let p = (y * w + x) * 4;
        let p: &[u8; 4] = f.data[p..p + 4].try_into().expect("four bytes");
        p.map(|v| v as f32)
    };
    if fx < 0.01 && fy < 0.01 {
        return at(i, j);
    }
    let cubic = |t: f32| [((2.0 - t) * t - 1.0) * t * 0.5, ((3.0 * t - 5.0) * t * t + 2.0) * 0.5, ((4.0 - 3.0 * t) * t + 1.0) * t * 0.5, (t - 1.0) * t * t * 0.5];
    let (kx, ky) = (cubic(fx), cubic(fy));
    let mut out = [0.0f32; 4];
    let xs = [i.saturating_sub(1), i, (i + 1).min(w - 1), (i + 2).min(w - 1)];
    for (r, ky) in ky.into_iter().enumerate() {
        let y = [j.saturating_sub(1), j, (j + 1).min(h - 1), (j + 2).min(h - 1)][r];
        for (c, kx) in kx.into_iter().enumerate() {
            let p = at(xs[c], y);
            for n in 0..4 {
                out[n] += p[n] * kx * ky;
            }
        }
    }
    out.map(|v| v.clamp(0.0, 255.0))
}

/// How the pictures between two frames are made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Method {
    /// From how things move: [`Motion`].
    Motion,
    /// A mix of both: [`blend`].
    Blend,
}

/// Parts a frame is divided into: how finely in-between moments are told apart.
pub const PARTS: u16 = 256;
/// A video made from fewer frames a second shows each at most this many times. When a
/// picture lasts longer, it is standing still.
const REPEATS: i64 = 3;
/// Pairs kept: two clips can be on screen at once (in a transition).
const PAIRS: usize = 2;

/// Where a pair of frames is from.
#[derive(Clone, PartialEq)]
struct Source {
    path: String,
    rate: (i64, i64),
    size: (u32, u32),
}

struct Pair {
    of: Source,
    method: Method,
    a: Arc<RgbaFrame>,
    b: Arc<RgbaFrame>,
    /// Frame numbers of `a` and `b`: more than 1 apart when the video repeats frames.
    from: i64,
    to: i64,
    between: Between,
}

enum Between {
    /// Both frames are the same.
    Nothing,
    /// The video cuts here: the nearer frame shows.
    Cut,
    Blend,
    Motion(Box<Motion>),
}

/// Makes pictures between video frames, for one consumer (like [`Decoder`]).
#[derive(Default)]
pub struct Smoother {
    pairs: Vec<Pair>,
}

impl Smoother {
    /// The picture `part`/[`PARTS`] of the way from frame `index` to the next (counted at
    /// `rate`, which should be the video's own). `stream`: see [`Decoder::stream_frame`].
    #[allow(clippy::too_many_arguments)]
    pub fn frame(&mut self, d: &Decoder, stream: u128, path: &str, rate: (i64, i64), index: i64, part: u16, w: u32, h: u32, method: Method) -> Option<Arc<RgbaFrame>> {
        let (of, index) = (Source { path: path.into(), rate, size: (w, h) }, index.max(0));
        let at = match self.pairs.iter().position(|p| p.of == of && p.method == method && (p.from..p.to).contains(&index)) {
            Some(i) => i,
            None => {
                let get = |i: i64| {
                    let held = self.pairs.iter().filter(|p| p.of == of).find_map(|p| if p.from == i { Some(&p.a) } else { (p.to == i).then_some(&p.b) });
                    held.cloned().or_else(|| d.stream_frame(stream, path, rate, i, w, h))
                };
                // In the order they are read.
                let before = if index > 0 { get(index - 1) } else { None };
                let a = get(index)?;
                if part == 0 && before.as_ref().is_none_or(|f| !same(f, &a)) {
                    return Some(a);
                }
                let pair = Pair::new(of.clone(), method, index, before, a, get)?;
                self.pairs.insert(0, pair);
                // Of large pictures (4K) only the newest pair is kept.
                self.pairs.truncate(if self.pairs[0].a.bytes() > 16 << 20 { 1 } else { PAIRS });
                0
            }
        };
        self.pairs[..=at].rotate_right(1);
        let p = &self.pairs[0];
        let t = ((index - p.from) as f32 + part as f32 / PARTS as f32) / (p.to - p.from) as f32;
        Some(match &p.between {
            _ if t <= 0.0 => p.a.clone(),
            Between::Nothing => p.a.clone(),
            Between::Cut => if t < 0.5 { p.a.clone() } else { p.b.clone() },
            Between::Blend => Arc::new(blend(&p.a, &p.b, t)),
            Between::Motion(m) => Arc::new(m.frame(&p.a, &p.b, t)),
        })
    }

    /// Lets go of the pairs kept.
    pub fn clear(&mut self) {
        self.pairs.clear();
    }
}

impl Pair {
    /// The pair around frame `index` (`a`, after `before`). Frames that repeat (24 a second
    /// stored as 30, screen recordings) are skipped, or the movement would stop at each.
    fn new(of: Source, method: Method, index: i64, before: Option<Arc<RgbaFrame>>, a: Arc<RgbaFrame>, get: impl Fn(i64) -> Option<Arc<RgbaFrame>>) -> Option<Pair> {
        let (mut b, mut to) = (get(index + 1)?, index + 1);
        while same(&a, &b) {
            if to - index == REPEATS {
                return Some(Pair { of, method, b: a.clone(), a, from: index, to: index + 1, between: Between::Nothing });
            }
            to += 1;
            b = get(to)?;
        }
        let mut from = index;
        let mut before = before;
        while to - from <= REPEATS && before.as_ref().is_some_and(|f| same(f, &a)) {
            from -= 1;
            before = if from > 0 { get(from - 1) } else { None };
        }
        if to - from > REPEATS {
            // It stood still, then moved: only in its last moment.
            if index < to - 1 {
                return Some(Pair { of, method, b: a.clone(), a, from: index, to: index + 1, between: Between::Nothing });
            }
            (from, before) = (index, Some(a.clone()));
        }
        let between = match method {
            Method::Blend => if cuts(&a, &b, || before) { Between::Cut } else { Between::Blend },
            Method::Motion => {
                let m = Motion::between(&a, &b, || before);
                if m.cut { Between::Cut } else { Between::Motion(Box::new(m)) }
            }
        };
        Some(Pair { of, method, a, b, from, to, between })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 320;
    const H: u32 = 180;

    /// A detailed background moved by `bg`, a detailed 60×60 square at `x`, and a small
    /// logo that never moves.
    fn scene(bg: f32, x: f32) -> RgbaFrame {
        let wave = |x: f32, y: f32| 120.0 + 50.0 * (x * 0.21).sin() * (y * 0.17).cos() + 35.0 * (x * 0.07 + y * 0.11).sin();
        let mut f = RgbaFrame::new(W, H);
        for (i, p) in f.data.chunks_exact_mut(4).enumerate() {
            let (px, py) = ((i as u32 % W) as f32, (i as u32 / W) as f32);
            let (ix, iy) = (px - x, py - 60.0);
            // The square's sides cover part of a pixel.
            let cover = (ix + 1.0).clamp(0.0, 1.0) * (60.0 - ix).clamp(0.0, 1.0) * if (0.0..60.0).contains(&iy) { 1.0 } else { 0.0 };
            let back = wave(px - bg, py);
            let front = 190.0 + 30.0 * (ix * 0.19 + (iy * 0.13).sin()).sin() + 30.0 * (iy * 0.23 + ix * 0.05).cos();
            let mut v = back + (front - back) * cover;
            if (10.0..50.0).contains(&px) && (10.0..24.0).contains(&py) {
                v = if (px as u32 / 4 + py as u32 / 4) % 2 == 0 { 250.0 } else { 5.0 };
            }
            p.copy_from_slice(&[v as u8, (v * 0.8) as u8, (255.0 - v) as u8, 255]);
        }
        f
    }

    fn off(a: &RgbaFrame, b: &RgbaFrame, part: impl Fn(u32, u32) -> bool) -> f32 {
        let (mut sum, mut n) = (0.0, 0.0);
        for (i, (p, q)) in a.data.chunks_exact(4).zip(b.data.chunks_exact(4)).enumerate() {
            if part(i as u32 % W, i as u32 / W) {
                sum += p[0].abs_diff(q[0]) as f32;
                n += 1.0;
            }
        }
        sum / n
    }

    #[test]
    fn in_between_pictures_are_where_things_would_be() {
        let (a, b) = (scene(0.0, 100.0), scene(6.0, 120.0));
        let m = Motion::between(&a, &b, || None);
        assert!(!m.cut);
        for t in [0.25, 0.5, 0.75] {
            let real = scene(6.0 * t, 100.0 + 20.0 * t);
            let made = m.frame(&a, &b, t);
            let (all, faded) = (off(&made, &real, |_, _| true), off(&blend(&a, &b, t), &real, |_, _| true));
            assert!(all < 2.5 && all * 3.0 < faded, "at {t}: {all} off, a fade {faded}");
            let square = off(&made, &real, |x, y| (110..150).contains(&x) && (70..110).contains(&y));
            assert!(square < 6.0, "at {t}: the square is {square} off");
            let logo = off(&made, &real, |x, y| (14..46).contains(&x) && (13..21).contains(&y));
            assert!(logo < 1.0, "at {t}: the logo moved, {logo} off");
        }
    }

    #[test]
    fn a_cut_is_not_morphed() {
        let (a, b) = (scene(0.0, 100.0), scene(0.0, 100.0));
        // Another picture altogether.
        let mut c = RgbaFrame::new(W, H);
        for (i, p) in c.data.chunks_exact_mut(4).enumerate() {
            let (x, y) = (i as u32 % W, i as u32 / W);
            let v = if (x / 23 + y / 31) % 2 == 0 { 20 } else { 90 } + ((x * 7 + y * 13) % 17) as u8;
            p.copy_from_slice(&[v, 255 - v, v / 2, 255]);
        }
        let m = Motion::between(&a, &c, || Some(Arc::new(b.clone())));
        assert!(m.cut);
        assert!(m.frame(&a, &c, 0.4) == a && m.frame(&a, &c, 0.6) == c);
        assert!(cuts(&a, &c, || Some(Arc::new(b))));
        // The same change again and again is fast action, not a cut.
        assert!(!cuts(&a, &c, || Some(Arc::new(c.clone()))));
    }

    /// Runs `f` with a video of `frames` at 30 a second.
    fn with_video(name: &str, frames: &[RgbaFrame], f: impl FnOnce(&Decoder, &str)) {
        use std::io::Write;
        if !crate::ffmpeg::available() {
            return;
        }
        let path = std::env::temp_dir().join(format!("halos-smooth-{name}-{}.mkv", std::process::id()));
        let mut child = crate::ffmpeg::command("ffmpeg")
            .args(["-y", "-v", "error", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{W}x{H}"), "-r", "30", "-i", "pipe:0", "-c:v", "ffv1", "-pix_fmt", "bgr0"])
            .arg(&path)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut pipe = child.stdin.take().unwrap();
        frames.iter().for_each(|f| pipe.write_all(&f.data).unwrap());
        drop(pipe);
        assert!(child.wait().unwrap().success());
        let d = Decoder::new(&crate::SharedCache::new(64 << 20));
        f(&d, &path.to_string_lossy());
        d.clear();
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn any_order_gives_the_same_pictures() {
        let frames: Vec<RgbaFrame> = (0..24).map(|i| scene(i as f32 * 3.0, 20.0 + i as f32 * 9.0)).collect();
        with_video("order", &frames, |d, path| {
            let mut s = Smoother::default();
            let mut get = |i: i64, part: u16| s.frame(d, 0, path, (30, 1), i, part, W, H, Method::Motion).unwrap();
            assert_eq!(*get(5, 0), frames[5], "a real frame stays as it is");
            let list: Vec<(i64, u16)> = (4..20).flat_map(|i| [0, 64, 128, 192].map(|p| (i, p))).collect();
            let on: Vec<_> = list.iter().map(|&(i, p)| get(i, p)).collect();
            // Every picture is new, and near the one that would be there.
            for (k, w) in on.windows(2).enumerate() {
                assert!(off(&w[0], &w[1], |_, _| true) > 0.5, "{:?} repeats", list[k]);
            }
            for (f, &(i, p)) in on.iter().zip(&list) {
                let t = i as f32 + p as f32 / 256.0;
                let e = off(f, &scene(t * 3.0, 20.0 + t * 9.0), |_, _| true);
                assert!(e < 2.5, "{i} + {p}/256: {e}");
            }
            // Backwards, and jumping about in a file with rounded times.
            for k in (0..list.len()).rev().chain([40, 3, 61, 17]) {
                assert!(get(list[k].0, list[k].1) == on[k], "{:?}", list[k]);
            }
            // Past the end the last frame stays.
            assert_eq!(*get(23, 128), frames[23]);
            assert_eq!(*get(90, 128), frames[23]);
        });
    }

    #[test]
    fn repeated_frames_are_skipped_but_a_still_shot_stays_still() {
        // Each picture twice; then one that stands still for 8 frames and moves on.
        let pos = [0, 0, 1, 1, 2, 2, 3, 3, 3, 3, 3, 3, 3, 3, 4, 5];
        let frames: Vec<RgbaFrame> = pos.iter().map(|&p| scene(p as f32 * 4.0, 60.0 + p as f32 * 12.0)).collect();
        with_video("repeat", &frames, |d, path| {
            let mut s = Smoother::default();
            let mut get = |i: i64, part: u16| s.frame(d, 0, path, (30, 1), i, part, W, H, Method::Motion).unwrap();
            for (i, part, at) in [(0, 128, 0.25), (1, 0, 0.5), (1, 128, 0.75), (2, 0, 1.0), (3, 0, 1.5), (9, 128, 3.0), (12, 128, 3.0), (13, 0, 3.0), (13, 128, 3.5), (14, 128, 4.5)] {
                let e = off(&get(i, part), &scene(at * 4.0, 60.0 + at * 12.0), |_, _| true);
                assert!(e < 2.5, "{i} + {part}/256 should be at {at}: {e} off");
            }
        });
    }
}
