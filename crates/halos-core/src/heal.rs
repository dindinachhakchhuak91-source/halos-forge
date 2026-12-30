//! Filling a spot in from the picture around it: the Heal brush, and removing what's
//! selected. The hole is filled with small patches found elsewhere nearby, from a tiny
//! copy of the picture up to full size, so that both shapes and fine texture carry on.

use rayon::prelude::*;

use crate::paint::{Flat, PaintLimit, Raster, limit_change};
use crate::Selection;

/// Patches are this many pixels each way from their middle.
const R: i32 = 3;
/// The picture around a hole that's looked at, at least and at most (px each side).
const AROUND: (f32, f32) = (32.0, 420.0);
/// Holes larger than this many pixels are only looked for on the half-size copy.
const SEARCHED: usize = 500_000;

/// A block of the picture at one size.
struct Block {
    w: i32,
    h: i32,
    /// RGB 0..255.
    px: Vec<[f32; 3]>,
    /// To be filled in.
    hole: Vec<bool>,
    /// Nothing is drawn there: neither filled in nor copied from.
    bare: Vec<bool>,
}

impl Block {
    fn half(&self) -> Block {
        let (w, h) = ((self.w + 1) / 2, (self.h + 1) / 2);
        let mut b = Block { w, h, px: Vec::new(), hole: Vec::new(), bare: Vec::new() };
        for y in 0..h {
            for x in 0..w {
                let (mut sum, mut n, mut hole, mut bare) = ([0.0f32; 3], 0.0f32, 0, 0);
                for (ox, oy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let i = ((y * 2 + oy).min(self.h - 1) * self.w + (x * 2 + ox).min(self.w - 1)) as usize;
                    if self.bare[i] {
                        bare += 1;
                    } else if self.hole[i] {
                        hole += 1;
                    } else {
                        (0..3).for_each(|k| sum[k] += self.px[i][k]);
                        n += 1.0;
                    }
                }
                b.px.push(sum.map(|v| v / n.max(1.0)));
                b.hole.push(hole > 0);
                b.bare.push(hole == 0 && bare > 0);
            }
        }
        b
    }

    /// Which pixels a whole patch can be copied from.
    fn sources(&self) -> Vec<bool> {
        let (w, h) = (self.w as usize, self.h as usize);
        // Counts of unusable pixels above and left of each corner.
        let mut sum = vec![0u32; (w + 1) * (h + 1)];
        for y in 0..h {
            for x in 0..w {
                let bad = u32::from(self.hole[y * w + x] || self.bare[y * w + x]);
                sum[(y + 1) * (w + 1) + x + 1] = bad + sum[y * (w + 1) + x + 1] + sum[(y + 1) * (w + 1) + x] - sum[y * (w + 1) + x];
            }
        }
        let r = R as usize;
        (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                if x < r || y < r || x + r >= w || y + r >= h {
                    return false;
                }
                let at = |x: usize, y: usize| sum[y * (w + 1) + x];
                at(x + r + 1, y + r + 1) + at(x - r, y - r) == at(x + r + 1, y - r) + at(x - r, y + r + 1)
            })
            .collect()
    }

    /// How unlike the patches around `a` and `b` are; stops counting past `most`.
    fn unlike(&self, a: i32, b: i32, most: f32) -> f32 {
        let (ax, ay, bx, by) = (a % self.w, a / self.w, b % self.w, b / self.w);
        let mut sum = 0.0;
        for oy in -R..=R {
            let y = ay + oy;
            if y < 0 || y >= self.h {
                continue;
            }
            for ox in -R..=R {
                let x = ax + ox;
                if x < 0 || x >= self.w {
                    continue;
                }
                let i = (y * self.w + x) as usize;
                if self.bare[i] {
                    continue;
                }
                let (p, q) = (self.px[i], self.px[((by + oy) * self.w + bx + ox) as usize]);
                // What's really there counts for more than what was only filled in.
                let k = if self.hole[i] { 1.0 } else { 2.5 };
                sum += k * ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2));
            }
            if sum > most {
                return sum;
            }
        }
        sum
    }

    /// Fills the hole roughly: each pixel from its known neighbors, edges first.
    fn rough(&mut self) {
        let mut open: Vec<usize> = (0..self.px.len()).filter(|i| self.hole[*i]).collect();
        let mut known: Vec<bool> = (0..self.px.len()).map(|i| !self.hole[i] && !self.bare[i]).collect();
        while !open.is_empty() {
            let mut done = Vec::new();
            for &i in &open {
                let (x, y) = (i as i32 % self.w, i as i32 / self.w);
                let (mut s, mut n) = ([0.0; 3], 0.0);
                for (ox, oy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, 1), (1, -1), (-1, 1)] {
                    let (qx, qy) = (x + ox, y + oy);
                    if qx >= 0 && qy >= 0 && qx < self.w && qy < self.h && known[(qy * self.w + qx) as usize] {
                        let q = self.px[(qy * self.w + qx) as usize];
                        (0..3).for_each(|k| s[k] += q[k]);
                        n += 1.0;
                    }
                }
                if n > 0.0 {
                    done.push((i, s.map(|v| v / n)));
                }
            }
            if done.is_empty() {
                return;
            }
            for (i, c) in done {
                (self.px[i], known[i]) = (c, true);
            }
            open.retain(|i| !known[*i]);
        }
    }
}

fn random(a: u32, b: u32) -> u32 {
    let mut h = a.wrapping_mul(0x9e37_79b1) ^ b.wrapping_mul(0x85eb_ca77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^ (h >> 13)
}

/// Fills `b`'s hole. `from` is where the half-size copy found each pixel's patch.
/// Returns the same for this size (-1: none), or `None` with nothing to copy from.
fn fill(b: &mut Block, from: Option<(&Block, &[i32])>, rounds: u32) -> Option<Vec<i32>> {
    let source = b.sources();
    let list: Vec<i32> = (0..source.len() as i32).filter(|i| source[*i as usize]).collect();
    if list.is_empty() {
        return None;
    }
    let (w, h) = (b.w, b.h);
    // Every pixel whose patch reaches into the hole.
    let mut near = vec![false; b.px.len()];
    for i in (0..b.px.len()).filter(|i| b.hole[*i]) {
        let (x, y) = (i as i32 % w, i as i32 / w);
        for qy in (y - R).max(0)..=(y + R).min(h - 1) {
            near[(qy * w + (x - R).max(0)) as usize..=(qy * w + (x + R).min(w - 1)) as usize].fill(true);
        }
    }
    let targets: Vec<i32> = (0..b.px.len() as i32).filter(|i| near[*i as usize]).collect();
    let mut map = vec![-1i32; b.px.len()];
    for &t in &targets {
        let guess = from.and_then(|(s, m)| {
            let (x, y) = (t % w, t / w);
            let g = m[((y / 2) * s.w + x / 2) as usize];
            let q = ((g / s.w) * 2 + y % 2) * w + (g % s.w) * 2 + x % 2;
            (g >= 0 && (g % s.w) * 2 + 1 < w && q < source.len() as i32 && source[q as usize]).then_some(q)
        });
        map[t as usize] = guess.unwrap_or_else(|| list[random(t as u32, 7) as usize % list.len()]);
    }
    if from.is_some() {
        vote(b, &map);
    } else {
        b.rough();
    }
    for round in 0..rounds {
        for step in [4, 1, 1] {
            let found: Vec<i32> = targets
                .par_iter()
                .map(|&t| {
                    let (x, y) = (t % w, t / w);
                    let mut best = map[t as usize];
                    let mut score = b.unlike(t, best, f32::MAX);
                    let mut attempt = |q: i32, best: &mut i32| {
                        if q != *best && source[q as usize] {
                            let s = b.unlike(t, q, score);
                            if s < score {
                                (score, *best) = (s, q);
                            }
                        }
                    };
                    // What works for a neighbor often works here.
                    for (ox, oy) in [(-step, 0), (step, 0), (0, -step), (0, step)] {
                        let (qx, qy) = (x + ox, y + oy);
                        if qx < 0 || qy < 0 || qx >= w || qy >= h {
                            continue;
                        }
                        let m = map[(qy * w + qx) as usize];
                        if m >= 0 && (0..w).contains(&(m % w - ox)) && (0..h).contains(&(m / w - oy)) {
                            attempt(m - oy * w - ox, &mut best);
                        }
                    }
                    // And now and then somewhere else is better, first far then near.
                    let mut reach = w.max(h);
                    let mut k = round * 97 + step as u32 * 31;
                    while reach > 1 {
                        let r = random(t as u32, k);
                        let qx = best % w + (r & 0xffff) as i32 % (reach * 2 + 1) - reach;
                        let qy = best / w + (r >> 16) as i32 % (reach * 2 + 1) - reach;
                        if (0..w).contains(&qx) && (0..h).contains(&qy) {
                            attempt(qy * w + qx, &mut best);
                        }
                        (reach, k) = (reach / 2, k + 1);
                    }
                    best
                })
                .collect();
            for (t, m) in targets.iter().zip(found) {
                map[*t as usize] = m;
            }
        }
        vote(b, &map);
    }
    Some(map)
}

/// Each pixel of the hole gets the average of what the patches over it say, the best
/// fitting ones above all.
fn vote(b: &mut Block, map: &[i32]) {
    let (w, h) = (b.w, b.h);
    let hole: Vec<i32> = (0..b.px.len() as i32).filter(|i| b.hole[*i as usize]).collect();
    let score: Vec<f32> = map.par_iter().enumerate().map(|(t, m)| if *m < 0 { 0.0 } else { b.unlike(t as i32, *m, f32::MAX) }).collect();
    let made: Vec<[f32; 3]> = hole
        .par_iter()
        .map(|&i| {
            let (x, y) = (i % w, i / w);
            let around = || (-R..=R).flat_map(|oy| (-R..=R).map(move |ox| (ox, oy))).filter(|(ox, oy)| (0..w).contains(&(x + ox)) && (0..h).contains(&(y + oy))).map(|(ox, oy)| (ox, oy, ((y + oy) * w + x + ox) as usize)).filter(|q| map[q.2] >= 0);
            let best = around().map(|q| score[q.2]).fold(f32::MAX, f32::min).max(400.0);
            let (mut s, mut n) = ([0.0; 3], 0.0);
            for (ox, oy, q) in around() {
                let k = (-2.5 * (score[q] / best - 1.0).min(20.0)).exp() / (1.0 + (ox * ox + oy * oy) as f32 * 0.3);
                let c = b.px[(map[q] - oy * w - ox) as usize];
                (0..3).for_each(|c2| s[c2] += c[c2] * k);
                n += k;
            }
            if n > 0.0 { s.map(|v| v / n) } else { b.px[i as usize] }
        })
        .collect();
    for (i, c) in hole.into_iter().zip(made) {
        b.px[i as usize] = c;
    }
}

/// `r` (a layer of a `w`×`h` canvas) with what `spot` covers filled in from around it,
/// where `limit` allows. `None` when there's nothing to fill in, or to fill it with.
pub fn heal(r: &Raster, w: u32, h: u32, spot: &Selection, limit: Option<&PaintLimit>) -> Option<Raster> {
    let b = spot.bounds()?;
    let all = [0.0, 0.0, w as f32, h as f32];
    let pad = ((b[2] - b[0]).max(b[3] - b[1]) * 1.2).clamp(AROUND.0, AROUND.1);
    let rect = [(b[0] - pad).max(all[0]), (b[1] - pad).max(all[1]), (b[2] + pad).min(all[2]), (b[3] + pad).min(all[3])].map(|v| v as i32);
    let mut flat = Flat::of(r, rect);
    let (bw, bh) = (rect[2] - rect[0], rect[3] - rect[1]);
    let at = |i: usize| (rect[0] + i as i32 % bw, rect[1] + i as i32 / bw);
    let mut top = Block { w: bw, h: bh, px: Vec::with_capacity(flat.px.len() / 4), hole: Vec::new(), bare: Vec::new() };
    for (i, p) in flat.px.chunks_exact(4).enumerate() {
        let (x, y) = at(i);
        let a = p[3].max(1) as f32 / 255.0;
        top.px.push([p[0] as f32 / a, p[1] as f32 / a, p[2] as f32 / a]);
        top.bare.push(p[3] < 8);
        top.hole.push(p[3] >= 8 && spot.at(x, y) > 0.02);
    }
    if !top.hole.iter().any(|h| *h) {
        return None;
    }
    let mut sizes = vec![top];
    while sizes.len() < 8 {
        let last = sizes.last().expect("one");
        let next = last.half();
        // Small enough once the hole is a few pixels, or there'd be nothing to copy.
        if last.w.min(last.h) < 40 || !next.sources().iter().any(|s| *s) || last.hole.iter().filter(|h| **h).count() < 24 {
            break;
        }
        sizes.push(next);
    }
    let mut found: Option<(Block, Vec<i32>)> = None;
    while let Some(mut b) = sizes.pop() {
        let large = b.hole.iter().filter(|h| **h).count() > SEARCHED;
        let rounds = if found.is_none() { 6 } else if large { 0 } else if sizes.is_empty() { 2 } else { 3 };
        let map = fill(&mut b, found.as_ref().map(|(s, m)| (s, m.as_slice())), rounds)?;
        found = Some((b, map));
    }
    let done = found?.0;
    for (i, p) in flat.px.chunks_exact_mut(4).enumerate().filter(|(i, _)| done.hole[*i]) {
        let (x, y) = at(i);
        let (k, a) = (spot.at(x, y), p[3] as f32 / 255.0);
        for c in 0..3 {
            p[c] = (p[c] as f32 + (done.px[i][c] * a - p[c] as f32) * k).round().clamp(0.0, p[3] as f32) as u8;
        }
    }
    let mut out = r.clone();
    out.put_flat(&flat);
    if let Some(l) = limit {
        limit_change(r, &mut out, l);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Diagonal stripes over a slow change of color, as a photo of something woven.
    fn stripes(w: u32, h: u32) -> Raster {
        let px: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let (x, y) = (i % w, i / w);
                let v = if (x + y) % 12 < 6 { 60 } else { 180 };
                [v, v, (v + x / 8).min(255), 255].map(|v| v as u8)
            })
            .collect();
        Raster::from_rgba(w, h, &px, 0, 0)
    }

    #[test]
    fn a_blot_is_replaced_by_the_pattern_around_it() {
        let (w, h) = (240, 200);
        let clean = stripes(w, h);
        let spot = Selection::ellipse(w, h, [120.0, 100.0, 16.0, 16.0]);
        let mut dirty = clean.clone();
        for (x, y) in (0..h as i32).flat_map(|y| (0..w as i32).map(move |x| (x, y))) {
            if (x - 120).pow(2) + (y - 100).pow(2) < 14 * 14 {
                dirty.put_pixel(x, y, [255, 0, 0, 255]);
            }
        }
        let out = heal(&dirty, w, h, &spot, None).unwrap();
        let (mut off, mut n) = (0.0, 0.0);
        for (x, y) in (86..114).flat_map(|y| (106..134).map(move |x| (x, y))) {
            let (a, b) = (out.pixel(x, y), clean.pixel(x, y));
            off += (0..3).map(|k| (a[k] as f32 - b[k] as f32).abs()).sum::<f32>() / 3.0;
            n += 1.0;
        }
        assert!(off / n < 14.0, "close to what was there: {}", off / n);
        assert_eq!(out.pixel(20, 20), dirty.pixel(20, 20), "the rest stays");
        // Only where it may; and with nothing around there's nothing to do.
        let l = PaintLimit { select: Some(std::sync::Arc::new(Selection::rect(w, h, [0.0, 0.0, 120.0, 200.0]))), ..Default::default() };
        let half = heal(&dirty, w, h, &spot, Some(&l)).unwrap();
        assert!(half.pixel(128, 100) == [255, 0, 0, 255] && half.pixel(112, 100) != [255, 0, 0, 255]);
        assert!(heal(&dirty, w, h, &Selection::all(w, h), None).is_none());
        assert!(heal(&Raster::default(), w, h, &spot, None).is_none());
    }
}
