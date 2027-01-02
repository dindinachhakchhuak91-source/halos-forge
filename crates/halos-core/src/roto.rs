//! Rotoscoping: an outline of circles that follows somebody or something through a clip.
//!
//! Every circle has a number of its own and keeps it from picture to picture, so that it
//! stays on the same part of the body, can be corrected by hand, and the correction can
//! carry on to the pictures around it. There are more circles where the shape needs them.
//!
//! Outlines are kept by *source* frame (in the sequence's frame rate), so cutting, moving,
//! slowing or reversing the clip never puts them out of step with the picture.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::time::Frame;

/// One circle of an outline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dot {
    pub id: u32,
    /// In the clip's own pixels around its center, as with any mask.
    pub pos: [f32; 2],
    /// How wide the edge fades here, in the same pixels; 0 is sharp.
    pub soft: f32,
}

/// A closed line of circles. Rings inside others cut holes (even-odd).
pub type Ring = Vec<Dot>;

/// The outline in one picture. No rings: it isn't in the picture.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Outline {
    pub rings: Vec<Ring>,
    /// Drawn or corrected by hand: following the subject again leaves it alone and
    /// learns from it.
    pub hand: bool,
}

/// An outline through time.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Roto {
    pub frames: BTreeMap<Frame, Arc<Outline>>,
    /// Fitted to the subject already: what is changed since then is meant exactly so, while
    /// a first outline may be drawn roughly.
    pub fitted: bool,
}

fn add(a: [f32; 2], b: [f32; 2], k: f32) -> [f32; 2] {
    [a[0] + b[0] * k, a[1] + b[1] * k]
}

fn sub(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The smooth line through the circles from `i` to the next one, `u` from 0 to 1.
fn curve(r: &[Dot], i: usize, u: f32) -> [f32; 2] {
    let n = r.len();
    let p = [r[(i + n - 1) % n].pos, r[i % n].pos, r[(i + 1) % n].pos, r[(i + 2) % n].pos];
    // Spaced by distance, so that close circles next to far ones make no loops.
    let gap = |a, b| dist(a, b).sqrt().max(1e-3);
    let (d0, d1, d2) = (gap(p[0], p[1]), gap(p[1], p[2]), gap(p[2], p[3]));
    let tangent = |a: [f32; 2], b: [f32; 2], c: [f32; 2], da: f32, db: f32| {
        [0, 1].map(|k| ((b[k] - a[k]) / da - (c[k] - a[k]) / (da + db) + (c[k] - b[k]) / db) * d1)
    };
    let (m1, m2) = (tangent(p[0], p[1], p[2], d0, d1), tangent(p[1], p[2], p[3], d1, d2));
    let (u2, u3) = (u * u, u * u * u);
    [0, 1].map(|k| (2.0 * u3 - 3.0 * u2 + 1.0) * p[1][k] + (u3 - 2.0 * u2 + u) * m1[k] + (3.0 * u2 - 2.0 * u3) * p[2][k] + (u3 - u2) * m2[k])
}

/// A ring as short straight pieces, each corner with how soft the edge is there.
/// `unit` is how long a piece may be.
pub fn line(r: &[Dot], unit: f32) -> Vec<([f32; 2], f32)> {
    let n = r.len();
    if n < 3 {
        return r.iter().map(|d| (d.pos, d.soft)).collect();
    }
    let mut out = Vec::with_capacity(n * 4);
    for i in 0..n {
        let (a, b) = (&r[i], &r[(i + 1) % n]);
        let steps = (dist(a.pos, b.pos) / unit.max(0.1)).ceil().clamp(1.0, 8.0) as usize;
        out.extend((0..steps).map(|s| {
            let u = s as f32 / steps as f32;
            (curve(r, i, u), a.soft + (b.soft - a.soft) * u)
        }));
    }
    out
}

/// Twice the area a closed line goes around, with its direction as the sign.
fn area2(p: &[[f32; 2]]) -> f32 {
    (0..p.len()).map(|i| p[i][0] * p[(i + 1) % p.len()][1] - p[(i + 1) % p.len()][0] * p[i][1]).sum()
}

/// Is `q` inside the closed line `p`?
fn inside(p: &[[f32; 2]], q: [f32; 2]) -> bool {
    let mut c = false;
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        if (a[1] > q[1]) != (b[1] > q[1]) && q[0] < a[0] + (q[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]) {
            c = !c;
        }
    }
    c
}

impl Outline {
    /// From points somebody put down.
    pub fn drawn(points: &[[f32; 2]]) -> Self {
        let ring = points.iter().enumerate().map(|(i, p)| Dot { id: i as u32 + 1, pos: *p, soft: 0.0 }).collect();
        Self { rings: vec![ring], hand: true }
    }

    pub fn find(&self, id: u32) -> Option<&Dot> {
        self.rings.iter().flatten().find(|d| d.id == id)
    }

    fn find_mut(&mut self, id: u32) -> Option<&mut Dot> {
        self.rings.iter_mut().flatten().find(|d| d.id == id)
    }

    pub fn dots(&self) -> usize {
        self.rings.iter().map(Vec::len).sum()
    }

    fn top_id(&self) -> u32 {
        self.rings.iter().flatten().map(|d| d.id).max().unwrap_or(0)
    }

    /// Is ring `i` a hole in another one?
    pub fn is_hole(&self, i: usize) -> bool {
        let Some(q) = self.rings[i].first().map(|d| d.pos) else { return false };
        let around = |r: &Ring| inside(&r.iter().map(|d| d.pos).collect::<Vec<_>>(), q);
        self.rings.iter().enumerate().filter(|(j, r)| *j != i && around(r)).count() % 2 == 1
    }

    /// The place on the outline nearest to `q`: its ring, the circle before it, how far to
    /// the next one (0 to 1), and the distance.
    pub fn nearest(&self, q: [f32; 2]) -> Option<(usize, usize, f32, f32)> {
        let mut best: Option<(usize, usize, f32, f32)> = None;
        for (k, r) in self.rings.iter().enumerate().filter(|(_, r)| r.len() >= 3) {
            for i in 0..r.len() {
                let mut a = r[i].pos;
                for s in 1..=8 {
                    let b = curve(r, i, s as f32 / 8.0);
                    let (e, f) = (sub(b, a), sub(q, a));
                    let t = ((e[0] * f[0] + e[1] * f[1]) / (e[0] * e[0] + e[1] * e[1]).max(1e-9)).clamp(0.0, 1.0);
                    let d = dist(add(a, e, t), q);
                    if best.is_none_or(|b| d < b.3) {
                        best = Some((k, i, (s as f32 - 1.0 + t) / 8.0, d));
                    }
                    a = b;
                }
            }
        }
        best
    }

    /// The outline part of the way to `to`: circles in both move, and those in only one of
    /// them go along with their neighbors.
    fn toward(&self, to: &Outline, u: f32) -> Outline {
        let (near, far, u) = if u < 0.5 { (self, to, u) } else { (to, self, 1.0 - u) };
        if near.rings.is_empty() || far.rings.is_empty() {
            return near.clone();
        }
        let there: HashMap<u32, &Dot> = far.rings.iter().flatten().map(|d| (d.id, d)).collect();
        let rings = near
            .rings
            .iter()
            .map(|r| {
                let n = r.len();
                let moves: Vec<Option<([f32; 2], f32)>> = r.iter().map(|d| there.get(&d.id).map(|t| (sub(t.pos, d.pos), t.soft - d.soft))).collect();
                (0..n)
                    .map(|i| {
                        let (d, s) = moves[i].unwrap_or_else(|| {
                            let side = |step: usize| (1..n).find_map(|k| moves[(i + k * step) % n].map(|m| (m, k as f32)));
                            match (side(1), side(n - 1)) {
                                (Some((a, da)), Some((b, db))) => {
                                    let w = db / (da + db);
                                    ([0, 1].map(|k| a.0[k] * w + b.0[k] * (1.0 - w)), a.1 * w + b.1 * (1.0 - w))
                                }
                                _ => ([0.0; 2], 0.0),
                            }
                        });
                        Dot { id: r[i].id, pos: add(r[i].pos, d, u), soft: (r[i].soft + s * u).max(0.0) }
                    })
                    .collect()
            })
            .collect();
        Outline { rings, hand: false }
    }
}

impl Roto {
    /// An outline drawn on one picture, not followed yet.
    pub fn drawn(at: Frame, points: &[[f32; 2]]) -> Self {
        Self { frames: [(at, Arc::new(Outline::drawn(points)))].into(), fitted: false }
    }

    /// Has the subject been followed?
    pub fn followed(&self) -> bool {
        self.frames.len() > 1
    }

    /// The outline at a source time (fractions are between two pictures).
    pub fn at(&self, t: f64) -> Option<Arc<Outline>> {
        let before = self.frames.range(..=t.floor() as Frame).next_back();
        let after = self.frames.range(t.floor() as Frame + 1..).next();
        match (before, after) {
            (Some((a, o)), Some((b, p))) if t > *a as f64 + 1e-4 => Some(Arc::new(o.toward(p, ((t - *a as f64) / (b - a) as f64) as f32))),
            (Some((_, o)), _) | (None, Some((_, o))) => Some(o.clone()),
            (None, None) => None,
        }
    }

    /// Puts in outlines that were found following the one at `at`. What was corrected by
    /// hand elsewhere stays; everything else between the first and last of them goes.
    pub fn take(&mut self, at: Frame, found: BTreeMap<Frame, Outline>) {
        let (Some(a), Some(b)) = (found.keys().next().copied(), found.keys().next_back().copied()) else { return };
        self.frames.retain(|k, o| !(a..=b).contains(k) || (o.hand && *k != at));
        for (k, o) in found {
            self.frames.entry(k).or_insert(Arc::new(o));
        }
        self.fitted = true;
    }

    /// The first number free for a new circle.
    pub fn new_id(&self) -> u32 {
        self.frames.values().map(|o| o.top_id()).max().unwrap_or(0) + 1
    }

    /// How much of a correction at `at` reaches frame `f`: all of it there, less and less
    /// away from it, and nothing of it at the next frame corrected by hand.
    fn share(&self, at: Frame, f: Frame, reach: Frame) -> f32 {
        if f == at {
            return 1.0;
        }
        let hand = |o: &Arc<Outline>| o.hand;
        let end = if f > at {
            self.frames.range(at + 1..).find(|(_, o)| hand(o)).map_or(reach + 1, |(k, _)| (k - at).min(reach + 1))
        } else {
            self.frames.range(..at).rev().find(|(_, o)| hand(o)).map_or(reach + 1, |(k, _)| (at - k).min(reach + 1))
        };
        let u = ((f - at).abs() as f32 / end as f32).min(1.0);
        1.0 - u * u * (3.0 - 2.0 * u)
    }

    /// Changes the outline at `at` with `f`, which is told how much of the change belongs
    /// in each picture (1 at `at`, less up to `reach` frames away).
    fn correct(&mut self, at: Frame, reach: Frame, f: impl Fn(&mut Outline, f32)) {
        let Some(now) = self.at(at as f64) else { return };
        self.frames.entry(at).or_insert(now);
        let near: Vec<(Frame, f32)> = self.frames.range(at - reach..=at + reach).map(|(k, _)| (*k, self.share(at, *k, reach))).filter(|(_, s)| *s > 0.0).collect();
        for (k, s) in near {
            let o = Arc::make_mut(self.frames.get_mut(&k).expect("just listed"));
            f(o, s);
            o.hand |= k == at;
        }
    }

    /// Moves circle `id` by `by`, and with `wide` the circles beside it too, a little less
    /// each. The pictures up to `reach` frames away follow.
    pub fn shift(&mut self, at: Frame, id: u32, by: [f32; 2], wide: usize, reach: Frame) {
        self.correct(at, reach, |o, share| {
            for r in &mut o.rings {
                let n = r.len();
                let Some(i) = r.iter().position(|d| d.id == id) else { continue };
                for d in r.iter_mut().enumerate().filter_map(|(j, d)| {
                    let away = i.abs_diff(j).min(n - i.abs_diff(j));
                    (away <= wide).then_some((away, d))
                }) {
                    let k = d.0 as f32 / (wide + 1) as f32;
                    d.1.pos = add(d.1.pos, by, share * (1.0 - k * k * (3.0 - 2.0 * k)));
                }
            }
        });
    }

    /// Makes the edge at circle `id` this soft.
    pub fn soften(&mut self, at: Frame, id: u32, soft: f32, reach: Frame) {
        let Some(was) = self.at(at as f64).and_then(|o| o.find(id).map(|d| d.soft)) else { return };
        self.correct(at, reach, |o, share| {
            if let Some(d) = o.find_mut(id) {
                d.soft = (d.soft + (soft - was) * share).max(0.0);
            }
        });
    }

    /// A new circle on the line at ring `ring`, `u` of the way from circle `i` to the next.
    /// It is there in the pictures around as well, as long as its neighbors are.
    pub fn insert(&mut self, at: Frame, ring: usize, i: usize, u: f32, reach: Frame) -> Option<u32> {
        let o = self.at(at as f64)?;
        let r = o.rings.get(ring).filter(|r| r.len() >= 3 && i < r.len())?;
        let (a, b, id) = (r[i].id, r[(i + 1) % r.len()].id, self.new_id());
        self.correct(at, reach, |o, _| {
            for r in &mut o.rings {
                let n = r.len();
                if let Some(i) = (0..n).find(|i| r[*i].id == a && r[(i + 1) % n].id == b) {
                    let d = Dot { id, pos: curve(r, i, u), soft: r[i].soft + (r[(i + 1) % n].soft - r[i].soft) * u };
                    r.insert(i + 1, d);
                }
            }
        });
        Some(id)
    }

    /// Takes circle `id` away; the last three of a ring take the ring with them.
    pub fn remove(&mut self, at: Frame, id: u32, reach: Frame) {
        self.correct(at, reach, |o, _| {
            for r in o.rings.iter_mut().filter(|r| r.iter().any(|d| d.id == id)) {
                if r.len() > 3 { r.retain(|d| d.id != id) } else { r.clear() }
            }
            o.rings.retain(|r| !r.is_empty());
        });
    }

    /// Puts an outline drawn anew at `at`. Circles where old ones were keep their numbers.
    pub fn redraw(&mut self, at: Frame, rings: &[Vec<[f32; 2]>]) {
        let old = self.at(at as f64);
        let mut id = self.new_id();
        let mut free: Vec<Dot> = old.iter().flat_map(|o| o.rings.iter().flatten().copied()).collect();
        let rings = rings
            .iter()
            .map(|r| {
                r.iter()
                    .map(|p| match free.iter().position(|d| dist(d.pos, *p) < 1.0) {
                        Some(i) => Dot { pos: *p, ..free.swap_remove(i) },
                        None => {
                            id += 1;
                            Dot { id: id - 1, pos: *p, soft: 0.0 }
                        }
                    })
                    .collect()
            })
            .collect();
        self.frames.insert(at, Arc::new(Outline { rings, hand: true }));
    }

    /// For when the sequence's frame rate changes.
    pub fn scale(&mut self, f: f64) {
        self.frames = std::mem::take(&mut self.frames).into_iter().map(|(k, o)| ((k as f64 * f).round() as Frame, o)).collect();
    }
}

/// How finely circles follow a shape.
#[derive(Debug, Clone, Copy)]
pub struct Fit {
    /// How far the line may be from the shape before another circle is put there.
    pub miss: f32,
    /// Circles are never closer than this.
    pub gap: f32,
}

/// A closed line measured along its length.
struct Shape {
    p: Vec<[f32; 2]>,
    /// The direction out of it at every point.
    out: Vec<[f32; 2]>,
}

impl Shape {
    /// `line` with a point every `step`, always going around the same way.
    fn new(line: &[[f32; 2]], step: f32, ccw: bool) -> Self {
        let n = line.len();
        let whole: f32 = (0..n).map(|i| dist(line[i], line[(i + 1) % n])).sum();
        let count = ((whole / step) as usize).clamp(12, 900);
        let step = whole / count as f32;
        let mut p = Vec::with_capacity(count);
        let (mut along, mut next) = (0.0, 0.0);
        for i in 0..n {
            let (a, b) = (line[i], line[(i + 1) % n]);
            let d = dist(a, b);
            while next < along + d && p.len() < count {
                p.push(add(a, sub(b, a), (next - along) / d));
                next += step;
            }
            along += d;
        }
        if (area2(&p) > 0.0) != ccw {
            p.reverse();
        }
        let n = p.len();
        let k = 3.min(n / 4);
        let out = (0..n)
            .map(|i| {
                let e = sub(p[(i + k) % n], p[(i + n - k) % n]);
                let l = e[0].hypot(e[1]).max(1e-6);
                [e[1] / l, -e[0] / l]
            })
            .collect();
        Self { p, out }
    }

    fn len(&self) -> usize {
        self.p.len()
    }

    /// The farthest the line between the circles at `a` and `b` is from the shape between
    /// them, and where.
    fn worst(&self, dots: &[(usize, Dot)], i: usize, ring: &[Dot]) -> (f32, usize) {
        let n = self.len();
        let (a, b) = (dots[i].0, dots[(i + 1) % dots.len()].0);
        let run = if dots.len() == 1 { n } else { (b + n - a) % n };
        let c: Vec<[f32; 2]> = (0..=12).map(|s| curve(ring, i, s as f32 / 12.0)).collect();
        let mut w = (0.0, a);
        for k in 1..run {
            let q = self.p[(a + k) % n];
            let d = c
                .windows(2)
                .map(|e| {
                    let (v, f) = (sub(e[1], e[0]), sub(q, e[0]));
                    let t = ((v[0] * f[0] + v[1] * f[1]) / (v[0] * v[0] + v[1] * v[1]).max(1e-9)).clamp(0.0, 1.0);
                    dist(add(e[0], v, t), q)
                })
                .fold(f32::MAX, f32::min);
            if d > w.0 {
                w = (d, (a + k) % n);
            }
        }
        w
    }
}

/// Puts circles on a ring's shape where there are too few and takes away those that
/// nobody would miss. `dots` are in order along the shape.
fn settle(s: &Shape, mut dots: Vec<(usize, Dot)>, fit: Fit, id: &mut u32) -> Ring {
    let n = s.len();
    let apart = |a: usize, b: usize| ((b + n - a) % n).min((a + n - b) % n);
    let step = dist(s.p[0], s.p[1]).max(1e-3);
    let gap = ((fit.gap / step) as usize).max(1);
    if dots.len() < 4 {
        for k in 0..4 {
            let at = k * n / 4;
            if dots.iter().all(|d| apart(d.0, at) > gap) {
                *id += 1;
                dots.push((at, Dot { id: *id - 1, pos: s.p[at], soft: 0.0 }));
            }
        }
        dots.sort_by_key(|d| d.0);
    }
    let ring = |d: &[(usize, Dot)]| d.iter().map(|d| d.1).collect::<Ring>();
    // More circles, where the line is farthest off first.
    for _ in 0..12 {
        let r = ring(&dots);
        let mut new: Vec<usize> = Vec::new();
        for i in 0..dots.len() {
            let (off, at) = s.worst(&dots, i, &r);
            let (a, b) = (dots[i].0, dots[(i + 1) % dots.len()].0);
            if off > fit.miss && apart(a, at) >= gap && apart(at, b) >= gap {
                new.push(at);
            }
        }
        if new.is_empty() || dots.len() > 240 {
            break;
        }
        dots.extend(new.into_iter().map(|at| {
            *id += 1;
            (at, Dot { id: *id - 1, pos: s.p[at], soft: 0.0 })
        }));
        dots.sort_by_key(|d| d.0);
    }
    // Fewer, where the line would be as good without.
    let mut i = 0;
    while i < dots.len() && dots.len() > 6 {
        let m = dots.len();
        let mut less = dots.clone();
        less.remove(i);
        let crowded = apart(dots[i].0, dots[(i + 1) % m].0) * 2 < gap;
        let before = (i + m - 2) % (m - 1);
        // Well below what would bring it back at once.
        if crowded || s.worst(&less, before, &ring(&less)).0 < fit.miss * 0.35 {
            dots = less;
        }
        // The one after a circle that went stays, so that whole stretches never go at once.
        i += 1;
    }
    ring(&dots)
}

/// Where each circle of `r` has gone on the shape `s`: the same way around, and to a part
/// that lies and faces alike.
fn carry(r: &Ring, s: &Shape, mut by: [f32; 2], scale: f32) -> Vec<(usize, Dot)> {
    let (m, n) = (r.len(), s.len());
    let was: Vec<[f32; 2]> = r.iter().map(|d| d.pos).collect();
    let out: Vec<[f32; 2]> = (0..m)
        .map(|i| {
            let e = sub(was[(i + 1) % m], was[(i + m - 1) % m]);
            let l = e[0].hypot(e[1]).max(1e-6);
            [e[1] / l, -e[0] / l]
        })
        .collect();
    let cost_by = |by: [f32; 2], i: usize, j: usize| {
        let d = dist(add(was[i], by, 1.0), s.p[j]) / scale;
        let face = 1.0 - (out[i][0] * s.out[j][0] + out[i][1] * s.out[j][1]);
        d * d + face * 0.5
    };
    // The move shared by most of it, to a fraction of a pixel. Each part only says how far
    // it went outwards or inwards: along its own line a move can't be seen.
    for _ in 0..3 {
        let (mut a, mut b, mut c, mut x, mut y) = (1e-3, 0.0, 1e-3, 0.0, 0.0);
        for i in 0..m {
            let j = (0..n).min_by(|j, k| cost_by(by, i, *j).total_cmp(&cost_by(by, i, *k))).expect("not empty");
            let (d, o) = (sub(s.p[j], add(was[i], by, 1.0)), s.out[j]);
            let far = d[0] * o[0] + d[1] * o[1];
            let w = 1.0 / (1.0 + (far / (scale * 0.1)).powi(2));
            a += w * o[0] * o[0];
            b += w * o[0] * o[1];
            c += w * o[1] * o[1];
            x += w * o[0] * far;
            y += w * o[1] * far;
        }
        let det = a * c - b * b;
        by = add(by, [(c * x - b * y) / det, (a * y - b * x) / det], 1.0);
    }
    let cost = |i: usize, j: usize| cost_by(by, i, j);
    // Begin at the circle whose place is clearest.
    let (first, start, _) = (0..m).map(|i| (0..n).map(|j| (i, j, cost(i, j))).min_by(|a, b| a.2.total_cmp(&b.2)).expect("not empty")).min_by(|a, b| a.2.total_cmp(&b.2)).expect("not empty");
    // The cheapest way for all others to follow in order.
    let mut best = vec![f32::MAX; n];
    best[0] = 0.0;
    let mut from = vec![0u16; m * n];
    for k in 1..m {
        let mut next = vec![f32::MAX; n];
        let (mut low, mut at) = (f32::MAX, 0);
        for j in 0..n {
            if best[j] < low {
                (low, at) = (best[j], j);
            }
            next[j] = low + cost((first + k) % m, (start + j) % n);
            from[k * n + j] = at as u16;
        }
        best = next;
    }
    let mut j = (0..n).min_by(|a, b| best[*a].total_cmp(&best[*b])).expect("not empty");
    let mut all = Vec::with_capacity(m);
    for k in (0..m).rev() {
        all.push((j, k));
        if k > 0 {
            j = from[k * n + j] as usize;
        }
    }
    all.reverse();
    // Two in the same place: one is enough.
    all.dedup_by_key(|a| a.0);
    let mut dots: Vec<(usize, Dot)> = all
        .into_iter()
        .map(|(j, k)| {
            let (j, i) = ((start + j) % n, (first + k) % m);
            // Exactly abreast of where it was, not at the nearest point of the line, or it
            // would creep along with every picture.
            let want = add(was[i], by, 1.0);
            let on = |a: [f32; 2], b: [f32; 2]| {
                let (e, f) = (sub(b, a), sub(want, a));
                add(a, e, ((e[0] * f[0] + e[1] * f[1]) / (e[0] * e[0] + e[1] * e[1]).max(1e-9)).clamp(0.0, 1.0))
            };
            let (p, q) = (on(s.p[(j + n - 1) % n], s.p[j]), on(s.p[j], s.p[(j + 1) % n]));
            (j, Dot { pos: if dist(p, want) < dist(q, want) { p } else { q }, ..r[i] })
        })
        .collect();
    dots.sort_by_key(|d| d.0);
    dots
}

/// The outline of a new picture: `shapes` are the closed lines around what is seen there.
/// Circles of `last`, the outline of the picture before, go with the part they were on;
/// new ones come where the shape needs more, numbered from `id`.
pub fn follow(last: Option<&Outline>, shapes: &[Vec<[f32; 2]>], soft: impl Fn([f32; 2]) -> f32, fit: Fit, id: &mut u32) -> Outline {
    let box_of = |p: &mut dyn Iterator<Item = [f32; 2]>| p.fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, q| [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])]);
    let mut free: Vec<(bool, &Ring, [f32; 4])> = last.map(|o| (0..o.rings.len()).filter(|i| o.rings[*i].len() >= 3).map(|i| (o.is_hole(i), &o.rings[i], box_of(&mut o.rings[i].iter().map(|d| d.pos)))).collect()).unwrap_or_default();
    let hole = |i: usize| shapes.iter().enumerate().filter(|(j, s)| *j != i && inside(s, shapes[i][0])).count() % 2 == 1;
    let mut order: Vec<usize> = (0..shapes.len()).filter(|i| shapes[*i].len() >= 3).collect();
    order.sort_by(|a, b| area2(&shapes[*b]).abs().total_cmp(&area2(&shapes[*a]).abs()));
    let mut rings = Vec::new();
    for i in order {
        let (is_hole, b) = (hole(i), box_of(&mut shapes[i].iter().copied()));
        // The ring that covered most of the same place.
        let shared = |a: &[f32; 4]| {
            let w = (a[2].min(b[2]) - a[0].max(b[0])).max(0.0) * (a[3].min(b[3]) - a[1].max(b[1])).max(0.0);
            w / ((a[2] - a[0]) * (a[3] - a[1]) + (b[2] - b[0]) * (b[3] - b[1]) - w).max(1e-3)
        };
        let was = (0..free.len()).filter(|k| free[*k].0 == is_hole).max_by(|x, y| shared(&free[*x].2).total_cmp(&shared(&free[*y].2))).filter(|k| shared(&free[*k].2) > 0.05);
        let ccw = was.map(|k| area2(&free[k].1.iter().map(|d| d.pos).collect::<Vec<_>>()) > 0.0).unwrap_or(true);
        let s = Shape::new(&shapes[i], (fit.gap / 3.0).max(0.5), ccw);
        let dots = match was {
            Some(k) => {
                let (_, r, a) = free.swap_remove(k);
                // Most of a move is shared by everything. Sides that hardly moved say how
                // little it is, when only an arm goes up.
                let less = |p: f32, q: f32| if p * q <= 0.0 { 0.0 } else if p.abs() < q.abs() { p } else { q };
                let by = [less(b[0] - a[0], b[2] - a[2]), less(b[1] - a[1], b[3] - a[3])];
                carry(r, &s, by, ((b[2] - b[0]).max(b[3] - b[1]) * 0.1).max(fit.gap))
            }
            None => Vec::new(),
        };
        let mut r = settle(&s, dots, fit, id);
        // One odd place doesn't make the edge soft: the middle one of five along the line.
        let n = r.len();
        let all: Vec<f32> = r.iter().map(|d| soft(d.pos)).collect();
        for (i, d) in r.iter_mut().enumerate() {
            let mut five: Vec<f32> = (n + i - 2..=n + i + 2).map(|k| all[k % n]).collect();
            five.sort_by(f32::total_cmp);
            d.soft = five[2];
        }
        rings.push(r);
    }
    Outline { rings, hand: false }
}

/// Takes the trembling out of `b`, between the pictures before and after it: circles that
/// were on their way anyway go straight, and those that really turned are left alone.
/// `small` is how far off is trembling.
pub fn steady(a: &Outline, b: &mut Outline, c: &Outline, small: f32) {
    let before: HashMap<u32, [f32; 2]> = a.rings.iter().flatten().map(|d| (d.id, d.pos)).collect();
    let after: HashMap<u32, [f32; 2]> = c.rings.iter().flatten().map(|d| (d.id, d.pos)).collect();
    for d in b.rings.iter_mut().flatten() {
        if let (Some(p), Some(q)) = (before.get(&d.id), after.get(&d.id)) {
            let off = sub([(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0], d.pos);
            let k = 1.0 - (off[0].hypot(off[1]) / small).min(1.0);
            d.pos = add(d.pos, off, k * 0.66);
        }
    }
}

// Kept small: a minute of outlines is thousands of them. Whole numbers, tenths of a pixel.
impl Serialize for Outline {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let tenth = |v: f32| (v * 10.0).round() as i32;
        let rings: Vec<Vec<i32>> = self.rings.iter().map(|r| r.iter().flat_map(|d| [d.id as i32, tenth(d.pos[0]), tenth(d.pos[1]), tenth(d.soft)]).collect()).collect();
        (self.hand as u8, rings).serialize(s)
    }
}

impl<'de> Deserialize<'de> for Outline {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let (hand, rings) = <(u8, Vec<Vec<i32>>)>::deserialize(d)?;
        let v = |v: i32| v as f32 / 10.0;
        Ok(Outline { hand: hand != 0, rings: rings.iter().map(|r| r.chunks_exact(4).map(|c| Dot { id: c[0] as u32, pos: [v(c[1]), v(c[2])], soft: v(c[3]).max(0.0) }).collect()).collect() })
    }
}

impl Serialize for Roto {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        (self.fitted as u8, self.frames.iter().map(|(k, o)| (k, &**o)).collect::<Vec<_>>()).serialize(s)
    }
}

impl<'de> Deserialize<'de> for Roto {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let (fitted, frames) = <(u8, Vec<(Frame, Outline)>)>::deserialize(d)?;
        Ok(Roto { frames: frames.into_iter().map(|(k, o)| (k, Arc::new(o))).collect(), fitted: fitted != 0 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIT: Fit = Fit { miss: 1.5, gap: 6.0 };

    /// A body with an arm of length `arm` to the right, at `x`.
    fn body(x: f32, arm: f32) -> Vec<[f32; 2]> {
        let mut p: Vec<[f32; 2]> = (0..90).map(|i| (i as f32 * 4.0).to_radians()).map(|a| [x + 60.0 * a.cos(), 100.0 * a.sin()]).collect();
        if arm > 0.0 {
            let (a, b) = (p[3], p[87]);
            p.splice(0..4, []);
            p.truncate(84);
            p.extend([[b[0], b[1]], [b[0] + arm, b[1]], [a[0] + arm, a[1]], [a[0], a[1]]]);
        }
        p
    }

    fn off(o: &Outline, shape: &[[f32; 2]]) -> f32 {
        shape.iter().map(|q| o.nearest(*q).unwrap().3).fold(0.0, f32::max)
    }

    #[test]
    fn circles_fit_and_multiply_only_where_the_shape_needs_them() {
        let mut id = 1;
        let round = follow(None, &[body(0.0, 0.0)], |_| 2.0, FIT, &mut id);
        let armed = follow(Some(&round), &[body(0.0, 80.0)], |_| 2.0, FIT, &mut id);
        assert!(off(&round, &body(0.0, 0.0)) < 2.5 && off(&armed, &body(0.0, 80.0)) < 7.0, "{} {}", off(&round, &body(0.0, 0.0)), off(&armed, &body(0.0, 80.0)));
        assert!(round.dots() < 30 && armed.dots() > round.dots(), "{} {}", round.dots(), armed.dots());
        let right = armed.rings[0].iter().filter(|d| d.pos[0] > 62.0).count();
        assert!(right >= 3, "the arm has circles of its own: {right}");
        assert!(armed.rings[0].iter().all(|d| d.soft == 2.0));
        // And go again with the arm.
        let mut o = armed.clone();
        for _ in 0..4 {
            o = follow(Some(&o), &[body(0.0, 0.0)], |_| 0.0, FIT, &mut id);
        }
        assert!(o.dots() <= round.dots() + 6 && off(&o, &body(0.0, 0.0)) < 2.5, "{}", o.dots());
    }

    #[test]
    fn circles_stay_on_the_same_part_while_it_moves() {
        let mut id = 1;
        let first = follow(None, &[body(0.0, 80.0)], |_| 0.0, FIT, &mut id);
        let mut o = first.clone();
        for i in 1..=10 {
            o = follow(Some(&o), &[body(i as f32 * 9.0, 80.0)], |_| 0.0, FIT, &mut id);
        }
        let same: Vec<f32> = first.rings[0].iter().filter_map(|d| o.find(d.id).map(|e| dist(add(d.pos, [90.0, 0.0], 1.0), e.pos))).collect();
        assert!(same.len() * 10 >= first.dots() * 8, "{} of {} still there", same.len(), first.dots());
        assert!(same.iter().all(|d| *d < 9.0), "{same:?}");
    }

    #[test]
    fn holes_are_rings_of_their_own() {
        let mut id = 1;
        let hole: Vec<[f32; 2]> = body(0.0, 0.0).iter().map(|p| [p[0] * 0.3, p[1] * 0.3]).collect();
        let o = follow(None, &[hole, body(0.0, 0.0)], |_| 0.0, FIT, &mut id);
        assert_eq!((o.rings.len(), o.is_hole(0), o.is_hole(1)), (2, false, true));
    }

    fn walk() -> Roto {
        let mut id = 1;
        let mut r = Roto::default();
        let mut last: Option<Outline> = None;
        for i in 0..40 {
            let o = follow(last.as_ref(), &[body(i as f32, 0.0)], |_| 0.0, FIT, &mut id);
            r.frames.insert(i, Arc::new(o.clone()));
            last = Some(o);
        }
        r
    }

    #[test]
    fn a_correction_carries_on_and_fades_and_keeps_others() {
        let mut r = walk();
        let id = r.frames[&10].rings[0][3].id;
        let was = r.clone();
        r.shift(10, id, [20.0, 0.0], 0, 8);
        let moved = |r: &Roto, f: Frame| r.frames[&f].find(id).unwrap().pos[0] - was.frames[&f].find(id).unwrap().pos[0];
        assert!((moved(&r, 10) - 20.0).abs() < 1e-3 && moved(&r, 12) > moved(&r, 15) && moved(&r, 15) > 0.0 && moved(&r, 19) == 0.0 && moved(&r, 0) == 0.0);
        assert!(r.frames[&10].hand && !r.frames[&11].hand);
        // The next correction leaves the first one as it is.
        r.shift(14, id, [-5.0, 0.0], 0, 8);
        assert!((moved(&r, 10) - 20.0).abs() < 1e-3);
        // Circles can be added, made soft and taken away.
        let n = r.frames[&20].dots();
        let new = r.insert(20, 0, 2, 0.5, 5).unwrap();
        assert_eq!((r.frames[&20].dots(), r.frames[&23].find(new).is_some(), r.frames[&30].find(new).is_some()), (n + 1, true, false));
        r.soften(20, new, 12.0, 5);
        assert!(r.frames[&20].find(new).unwrap().soft == 12.0 && r.frames[&22].find(new).unwrap().soft > 1.0);
        r.remove(20, new, 5);
        assert!(r.frames.values().all(|o| o.find(new).is_none()));
    }

    #[test]
    fn between_pictures_it_is_between_outlines() {
        let mut r = walk();
        r.frames.retain(|k, _| k % 2 == 0);
        let id = r.frames[&10].rings[0][0].id;
        let x = |t: f64| r.at(t).unwrap().find(id).unwrap().pos[0];
        assert!(x(10.0) < x(10.5) && x(10.5) < x(11.0) && x(11.0) < x(12.0), "{} {} {}", x(10.0), x(11.0), x(12.0));
        assert_eq!(r.at(500.0).unwrap(), r.at(38.0).unwrap(), "held after the last");
        assert!(Roto::default().at(3.0).is_none());
    }

    #[test]
    fn it_is_saved_small_and_whole() {
        let r = walk();
        let t = serde_json::to_string(&r).unwrap();
        let back: Roto = serde_json::from_str(&t).unwrap();
        assert_eq!((back.frames.len(), back.frames[&7].dots()), (40, r.frames[&7].dots()));
        assert!(t.len() < r.frames.values().map(|o| o.dots()).sum::<usize>() * 22, "{}", t.len());
        assert!(dist(back.frames[&7].rings[0][1].pos, r.frames[&7].rings[0][1].pos) < 0.1);
    }
}
