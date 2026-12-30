//! Finding the subject of a photo, for Select Subject and Remove Background: no model to
//! download, only the picture's own colors. What's at the top and sides is taken for the
//! background; both sides' colors are learned, the best border between them is found on a
//! small copy, and its edge is then fitted to the full-size picture.

use rayon::prelude::*;

use crate::paint::{Flat, Raster};
use crate::Selection;

/// Longest side of the small copy the border is looked for on.
const SMALL: usize = 180;
/// Longest side of the copy the edge is fitted on.
const FINE: usize = 1100;
/// Colors each side is told by.
const COLORS: usize = 6;

/// A picture made smaller: RGB 0..1.
struct Small {
    w: usize,
    h: usize,
    px: Vec<[f32; 3]>,
}

impl Small {
    fn of(f: &Flat, w: usize, h: usize, longest: usize) -> Small {
        let k = (longest as f32 / w.max(h) as f32).min(1.0);
        let (sw, sh) = (((w as f32 * k).round() as usize).max(1), ((h as f32 * k).round() as usize).max(1));
        let px = (0..sw * sh)
            .into_par_iter()
            .map(|i| {
                let (x, y) = (i % sw, i / sw);
                let span = |v: usize, n: usize, of: usize| (v * of / n, ((v + 1) * of / n).max(v * of / n + 1));
                let ((x0, x1), (y0, y1)) = (span(x, sw, w), span(y, sh, h));
                // A few spread out samples are enough.
                let (dx, dy) = (((x1 - x0) / 4).max(1), ((y1 - y0) / 4).max(1));
                let (mut s, mut n) = ([0.0; 3], 0.0);
                for yy in (y0..y1).step_by(dy) {
                    for xx in (x0..x1).step_by(dx) {
                        let p = &f.px[(yy * w + xx) * 4..][..3];
                        (0..3).for_each(|k| s[k] += p[k] as f32 / 255.0);
                        n += 1.0;
                    }
                }
                s.map(|v| v / n)
            })
            .collect();
        Small { w: sw, h: sh, px }
    }
}

/// One side's colors: middle, spread and share of each.
struct Colors(Vec<([f32; 3], [f32; 3], f32)>);

impl Colors {
    fn learn(px: &[[f32; 3]]) -> Option<Colors> {
        if px.len() < COLORS {
            return None;
        }
        let far = |a: &[f32; 3], b: &[f32; 3]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>();
        // Starts from colors as unlike each other as there are.
        let mut mid = vec![px[px.len() / 2]];
        while mid.len() < COLORS {
            let next = px.iter().step_by((px.len() / 4000).max(1)).max_by(|a, b| {
                let d = |p| mid.iter().map(|m| far(p, m)).fold(f32::MAX, f32::min);
                d(a).total_cmp(&d(b))
            })?;
            mid.push(*next);
        }
        let mut out = Vec::new();
        for _ in 0..8 {
            let mut sum = vec![([0.0f32; 3], [0.0f32; 3], 0.0f32); mid.len()];
            for p in px {
                let k = (0..mid.len()).min_by(|a, b| far(p, &mid[*a]).total_cmp(&far(p, &mid[*b])))?;
                for c in 0..3 {
                    sum[k].0[c] += p[c];
                    sum[k].1[c] += p[c] * p[c];
                }
                sum[k].2 += 1.0;
            }
            out.clear();
            for (k, (s, q, n)) in sum.into_iter().enumerate().filter(|s| s.1.2 > 0.0) {
                mid[k] = s.map(|v| v / n);
                let spread = std::array::from_fn(|c| (q[c] / n - mid[k][c].powi(2)).max(0.0) + 0.0012);
                out.push((mid[k], spread, n / px.len() as f32));
            }
        }
        Some(Colors(out))
    }

    /// How unlikely `p` is here.
    fn unlikely(&self, p: &[f32; 3]) -> f32 {
        let one = |(m, s, share): &([f32; 3], [f32; 3], f32)| (0..3).map(|k| (p[k] - m[k]).powi(2) / s[k] + s[k].ln()).sum::<f32>() * 0.5 - share.ln();
        self.0.iter().map(one).fold(f32::MAX, f32::min)
    }
}

/// The cheapest border: `cost[i]` is what pixel `i` costs as (background, subject), and
/// `link` what a border between neighbors costs (right, down). Returns who's the subject.
fn cut(w: usize, h: usize, cost: &[(f32, f32)], link: &[(f32, f32)]) -> Vec<bool> {
    let n = w * h;
    // What each pixel still has to give (+) or take (-), and what each link still carries:
    // right, left, down, up.
    let mut own: Vec<f32> = cost.iter().map(|c| c.0 - c.1).collect();
    let mut open = vec![[0.0f32; 4]; n];
    for i in 0..n {
        if i % w + 1 < w {
            (open[i][0], open[i + 1][1]) = (link[i].0, link[i].0);
        }
        if i + w < n {
            (open[i][2], open[i + w][3]) = (link[i].1, link[i].1);
        }
    }
    let step = |i: usize, d: usize| match d {
        0 => i + 1,
        1 => i - 1,
        2 => i + w,
        _ => i - w,
    };
    const NONE: u32 = u32::MAX;
    const TINY: f32 = 1e-4;
    let mut depth = vec![NONE; n];
    let mut next = vec![0u8; n];
    loop {
        // How far each pixel is from one that can take.
        depth.fill(NONE);
        let mut line: Vec<usize> = (0..n).filter(|i| own[*i] < -TINY).collect();
        line.iter().for_each(|i| depth[*i] = 0);
        let mut k = 0;
        while k < line.len() {
            let i = line[k];
            k += 1;
            for d in 0..4 {
                let edge = [i % w + 1 < w, i % w > 0, i + w < n, i >= w][d];
                if !edge {
                    continue;
                }
                let q = step(i, d);
                if depth[q] == NONE && open[q][d ^ 1] > TINY {
                    depth[q] = depth[i] + 1;
                    line.push(q);
                }
            }
        }
        // Then all that can flow along the shortest ways does.
        next.fill(0);
        let mut moved = false;
        for s in 0..n {
            while own[s] > TINY && depth[s] != NONE {
                let mut path: Vec<(usize, usize)> = Vec::new();
                let mut i = s;
                loop {
                    if own[i] < -TINY && !path.is_empty() {
                        let much = path.iter().map(|(p, d)| open[*p][*d]).fold(own[s].min(-own[i]), f32::min);
                        for (p, d) in &path {
                            open[*p][*d] -= much;
                            open[step(*p, *d)][d ^ 1] += much;
                        }
                        own[s] -= much;
                        own[i] += much;
                        moved = true;
                        break;
                    }
                    let mut went = false;
                    while (next[i] as usize) < 4 {
                        let d = next[i] as usize;
                        if open[i][d] > TINY {
                            let q = step(i, d);
                            if depth[q] != NONE && depth[q] + 1 == depth[i] {
                                path.push((i, d));
                                i = q;
                                went = true;
                                break;
                            }
                        }
                        next[i] += 1;
                    }
                    if !went {
                        depth[i] = NONE;
                        match path.pop() {
                            Some((p, _)) => {
                                next[p] += 1;
                                i = p;
                            }
                            None => break,
                        }
                    }
                }
            }
        }
        if !moved {
            break;
        }
    }
    // The subject is what's still joined to a pixel with something left to give.
    let mut in_it = vec![false; n];
    let mut line: Vec<usize> = (0..n).filter(|i| own[*i] > TINY).collect();
    line.iter().for_each(|i| in_it[*i] = true);
    while let Some(i) = line.pop() {
        for d in 0..4 {
            if open[i][d] > TINY {
                let q = step(i, d);
                if !in_it[q] {
                    in_it[q] = true;
                    line.push(q);
                }
            }
        }
    }
    in_it
}

/// Drops specks and closes small holes.
fn tidy(m: &mut [bool], w: usize) {
    let n = m.len();
    for (what, least) in [(true, 0.12), (false, 0.004)] {
        let mut seen = vec![false; n];
        let mut parts: Vec<Vec<usize>> = Vec::new();
        for s in 0..n {
            if seen[s] || m[s] != what {
                continue;
            }
            seen[s] = true;
            let (mut part, mut k) = (vec![s], 0);
            while k < part.len() {
                let i = part[k];
                k += 1;
                for q in [(i % w + 1 < w).then(|| i + 1), (i % w > 0).then(|| i - 1), (i + w < n).then(|| i + w), i.checked_sub(w)].into_iter().flatten() {
                    if !seen[q] && m[q] == what {
                        seen[q] = true;
                        part.push(q);
                    }
                }
            }
            parts.push(part);
        }
        // Next to the largest piece for the subject, next to the picture for holes.
        let of = if what { parts.iter().map(Vec::len).max().unwrap_or(0) } else { n };
        for p in parts.iter().filter(|p| (p.len() as f32) < of as f32 * least) {
            p.iter().for_each(|i| m[*i] = !what);
        }
    }
}

/// Average over a box `r` px each way.
fn average(v: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let pass = |v: &[f32], w: usize| -> Vec<f32> {
        let mut out = vec![0.0; v.len()];
        out.par_chunks_mut(w).zip(v.par_chunks(w)).for_each(|(o, row)| {
            let mut sum = vec![0.0f64; w + 1];
            for x in 0..w {
                sum[x + 1] = sum[x] + row[x] as f64;
            }
            for (x, o) in o.iter_mut().enumerate() {
                let (a, b) = (x.saturating_sub(r), (x + r + 1).min(w));
                *o = ((sum[b] - sum[a]) / (b - a) as f64) as f32;
            }
        });
        out
    };
    let turned = |v: &[f32], w: usize, h: usize| -> Vec<f32> { (0..w * h).into_par_iter().map(|i| v[(i % h) * w + i / h]).collect() };
    let across = pass(v, w);
    turned(&pass(&turned(&across, w, h), h), h, w)
}

/// `v` (`w`×`h`) at the point (x, y), each 0..1 of its size.
fn between(v: &[f32], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let (x, y) = ((x * w as f32 - 0.5).clamp(0.0, w as f32 - 1.0), (y * h as f32 - 0.5).clamp(0.0, h as f32 - 1.0));
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let top = v[y0 * w + x0] * (1.0 - fx) + v[y0 * w + x1] * fx;
    let low = v[y1 * w + x0] * (1.0 - fx) + v[y1 * w + x1] * fx;
    top * (1.0 - fy) + low * fy
}

/// The subject of the picture `r` (`w`×`h`). `None` when nothing stands out.
pub fn subject(r: &Raster, w: u32, h: u32) -> Option<Selection> {
    let drawn = Selection::of_drawing(r, w, h);
    let b = drawn.bounds()?;
    let (iw, ih) = (w as usize, h as usize);
    let f = Flat::of(r, [0, 0, w as i32, h as i32]);
    // Already cut out: the subject is what's there.
    let bare = f.px.par_chunks_exact(4).filter(|p| p[3] < 16).count();
    if bare * 50 > iw * ih && (b[2] - b[0]) * (b[3] - b[1]) > 16.0 {
        return Some(drawn);
    }
    let s = Small::of(&f, iw, ih, SMALL);
    let (sw, sh) = (s.w, s.h);
    if sw < 8 || sh < 8 {
        return None;
    }
    // The top and the upper sides: what's usually behind. Subjects often reach the bottom.
    let rim = (sw.min(sh) / 28).max(1);
    // Further down each side for as long as its color only drifts: a jump is the subject.
    let reach = [0, sw - rim].map(|x0| {
        let row = |y: usize| -> [f32; 3] { std::array::from_fn(|k| (x0..x0 + rim).map(|x| s.px[y * sw + x][k]).sum::<f32>() / rim as f32) };
        let mut y = sh * 7 / 10;
        let mut last = row(y - 1);
        while y < sh {
            let c = row(y);
            if (0..3).map(|k| (c[k] - last[k]).powi(2)).sum::<f32>().sqrt() > 0.09 {
                break;
            }
            last = std::array::from_fn(|k| last[k] * 0.7 + c[k] * 0.3);
            y += 1;
        }
        y
    });
    let behind = |i: usize| {
        let (x, y) = (i % sw, i / sw);
        y < rim || (x < rim && y < reach[0]) || (x >= sw - rim && y < reach[1])
    };
    // The middle is more likely the subject, the rim the background.
    let lean = |i: usize| {
        let (x, y) = ((i % sw) as f32 / sw as f32 * 2.0 - 1.0, (i / sw) as f32 / sh as f32 * 2.0 - 1.1);
        let d = (x * x + y.min(0.0).powi(2)).sqrt();
        if behind(i) { -6.0 } else { (0.75 - d) * 1.6 }
    };
    let unlike = |a: usize, b: usize| (0..3).map(|k| (s.px[a][k] - s.px[b][k]).powi(2)).sum::<f32>();
    let (mut sum, mut n) = (0.0, 0.0);
    for i in 0..sw * sh {
        for q in [(i % sw + 1 < sw).then(|| i + 1), (i + sw < sw * sh).then(|| i + sw)].into_iter().flatten() {
            sum += unlike(i, q);
            n += 1.0;
        }
    }
    let beta = 1.0 / (2.0 * sum / n + 1e-5);
    let border = |a: usize, b: usize| 2.0 + 14.0 * (-beta * unlike(a, b)).exp();
    let link: Vec<(f32, f32)> = (0..sw * sh).map(|i| (if i % sw + 1 < sw { border(i, i + 1) } else { 0.0 }, if i + sw < sw * sh { border(i, i + sw) } else { 0.0 })).collect();
    let mut m: Vec<bool> = (0..sw * sh).map(|i| !behind(i)).collect();
    // First only what's really unlike the rim, so its colors aren't learned as the subject's.
    let rim_colors = Colors::learn(&(0..sw * sh).filter(|i| behind(*i)).map(|i| s.px[i]).collect::<Vec<_>>())?;
    let mut strange: Vec<f32> = s.px.iter().map(|p| rim_colors.unlikely(p)).collect();
    let usual = {
        let mut v: Vec<f32> = (0..sw * sh).filter(|i| behind(*i)).map(|i| strange[i]).collect();
        v.sort_unstable_by(f32::total_cmp);
        v[v.len() * 9 / 10]
    };
    strange.iter_mut().for_each(|v| *v -= usual);
    if strange.iter().filter(|v| **v > 1.0).count() * 200 < sw * sh {
        return None;
    }
    m.iter_mut().zip(&strange).for_each(|(m, v)| *m &= *v > 0.5);
    for _ in 0..4 {
        let pick = |on: bool| (0..sw * sh).filter(|i| m[*i] == on).map(|i| s.px[i]).collect::<Vec<_>>();
        let (Some(back), Some(front)) = (Colors::learn(&pick(false)), Colors::learn(&pick(true))) else { break };
        let cost: Vec<(f32, f32)> = (0..sw * sh)
            .map(|i| {
                let l = lean(i);
                let k = |v: f32| v.min(40.0);
                (k(back.unlikely(&s.px[i])) + l.max(0.0), k(front.unlikely(&s.px[i])) - l.min(0.0))
            })
            .collect();
        let new = cut(sw, sh, &cost, &link);
        if new == m {
            break;
        }
        m = new;
    }
    tidy(&mut m, sw);
    let share = m.iter().filter(|v| **v).count() as f32 / m.len() as f32;
    if !(0.004..0.985).contains(&share) {
        return None;
    }

    // The edge follows the picture's own (a guided filter).
    let g = Small::of(&f, iw, ih, FINE);
    let (gw, gh) = (g.w, g.h);
    let gray = |p: &[f32; 3]| 0.3 * p[0] + 0.59 * p[1] + 0.11 * p[2];
    let i: Vec<f32> = g.px.iter().map(gray).collect();
    let rough: Vec<f32> = m.iter().map(|v| f32::from(*v)).collect();
    let p: Vec<f32> = (0..gw * gh).into_par_iter().map(|k| between(&rough, sw, sh, (k % gw) as f32 / gw as f32 + 0.5 / gw as f32, (k / gw) as f32 / gh as f32 + 0.5 / gh as f32)).collect();
    let radius = (gw.max(gh) / SMALL).max(1) * 2;
    let mean = |v: &[f32]| average(v, gw, gh, radius);
    let product = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).collect::<Vec<f32>>();
    let (mi, mp, mip, mii) = (mean(&i), mean(&p), mean(&product(&i, &p)), mean(&product(&i, &i)));
    let a: Vec<f32> = (0..gw * gh).map(|k| (mip[k] - mi[k] * mp[k]) / (mii[k] - mi[k] * mi[k] + 4e-4)).collect();
    let c: Vec<f32> = (0..gw * gh).map(|k| mp[k] - a[k] * mi[k]).collect();
    let (a, c) = (mean(&a), mean(&c));
    let cover: Vec<u8> = (0..iw * ih)
        .into_par_iter()
        .map(|k| {
            let (x, y) = (((k % iw) as f32 + 0.5) / w as f32, ((k / iw) as f32 + 0.5) / h as f32);
            let q = &f.px[k * 4..k * 4 + 4];
            let v = between(&a, gw, gh, x, y) * gray(&[q[0], q[1], q[2]].map(|v| v as f32 / 255.0)) + between(&c, gw, gh, x, y);
            let t = ((v - 0.25) / 0.5).clamp(0.0, 1.0);
            (t * t * (3.0 - 2.0 * t) * q[3] as f32).round() as u8
        })
        .collect();
    Some(Selection::from_cover(w, h, cover)).filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: u32, h: u32, c: impl Fn(f32, f32) -> [u8; 3]) -> Raster {
        let px: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let c = c((i % w) as f32, (i / w) as f32);
                let n = ((i.wrapping_mul(2_654_435_761)) >> 28) as u8;
                [c[0].saturating_add(n), c[1].saturating_add(n), c[2].saturating_add(n), 255]
            })
            .collect();
        Raster::from_rgba(w, h, &px, 0, 0)
    }

    #[test]
    fn the_subject_stands_out_from_what_is_behind_it() {
        let (w, h) = (640u32, 480u32);
        let inside = |x: f32, y: f32| ((x - 320.0) / 110.0).powi(2) + ((y - 200.0) / 120.0).powi(2) < 1.0 || (y > 300.0 && (x - 320.0).abs() < 170.0);
        // Someone in front of a wall that gets darker, down to the bottom edge.
        let r = picture(w, h, |x, y| if inside(x, y) { if y > 300.0 { [160, 40, 50] } else { [214, 170, 140] } } else { [70, 110 + (y / 8.0) as u8, 150 + (x / 12.0) as u8] });
        let s = subject(&r, w, h).unwrap();
        let wrong = (0..h as i32).flat_map(|y| (0..w as i32).map(move |x| (x, y))).filter(|(x, y)| (s.at(*x, *y) > 0.5) != inside(*x as f32, *y as f32)).count();
        assert!((wrong as f32) < (w * h) as f32 * 0.012, "{wrong} pixels wrong");
        // One plain color has no subject; a cut out picture is its own.
        assert!(subject(&picture(200, 200, |_, _| [90, 90, 90]), 200, 200).is_none());
        let dot = Raster::from_rgba(50, 50, &[200, 30, 30, 255].repeat(2500), 20, 20);
        assert_eq!(subject(&dot, 200, 200).unwrap().bounds(), Some([20.0, 20.0, 70.0, 70.0]));
    }
}
