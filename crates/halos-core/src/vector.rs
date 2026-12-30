//! Vector Pen strokes: lines kept as paths, not pixels.
//!
//! - A [`VectorStroke`] is a centerline (points with pressure), a color and a size. The app
//!   draws it as a mesh at screen resolution, so it stays crisp at any zoom.
//! - Thumbnails, snapshots and the bucket fill turn it into pixels with the brush engine
//!   ([`VectorStroke::paint`]), and the app's mesh follows the same centerline and widths
//!   ([`VectorStroke::centerline`], [`VectorStroke::radius`]), so both draw the same line.
//! - On a layer, a frame's vector strokes sit above its painted pixels.
//! - The eraser cuts them ([`erase`]); what it touches goes, the rest stays vector.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::drawing::BrushKind;
use crate::paint::{self, BrushSpec, PaintOp, Point, Raster};

/// How far (canvas px) a stored path may stray from the drawn one.
const SIMPLIFY_TOLERANCE: f32 = 0.12;
/// Most points one stroke keeps.
pub const MAX_POINTS: usize = 20_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VectorStroke {
    /// Straight RGBA; its alpha is the stroke's opacity.
    pub color: [u8; 4],
    /// Diameter at full pressure, canvas px.
    pub size: f32,
    /// Drawn as a smooth curve through the points (pen strokes). Otherwise straight
    /// lines join them and corners stay sharp.
    #[serde(default)]
    pub smooth: bool,
    /// The centerline: x, y (canvas px from the top-left) and pressure 0..1.
    pub points: Vec<[f32; 3]>,
}

impl VectorStroke {
    /// A stroke through `points` (as drawn: dense pen samples or a few given points).
    /// `opacity` 0..1 goes into the color's alpha. `None` without points.
    pub fn new(points: &[Point], color: [u8; 4], size: f32, opacity: f32, smooth: bool) -> Option<Self> {
        let pts: Vec<[f32; 3]> = points.iter().filter(|p| p.x.is_finite() && p.y.is_finite()).map(|p| [p.x, p.y, paint::clean_pressure(p.pressure)]).collect();
        if pts.is_empty() {
            return None;
        }
        let a = (color[3] as f32 * opacity.clamp(0.0, 1.0)).round() as u8;
        let mut s = VectorStroke { color: [color[0], color[1], color[2], a], size: size.max(0.1), smooth, points: pts };
        s.simplify();
        Some(s)
    }

    fn spec(&self) -> BrushSpec {
        BrushSpec { kind: BrushKind::VectorPen, op: PaintOp::Paint, color: self.color, size: self.size, opacity: 1.0 }
    }

    /// Half the line's width at `pressure`, canvas px.
    pub fn radius(&self, pressure: f32) -> f32 {
        paint::brush_radius(&self.spec(), pressure)
    }

    /// Drops points the line doesn't need (within [`SIMPLIFY_TOLERANCE`], width included).
    fn simplify(&mut self) {
        let p = &self.points;
        if p.len() < 3 {
            return;
        }
        // Pressure counts as distance by how much it changes the width.
        let k = self.radius(1.0) - self.radius(0.0);
        let mut keep = vec![false; p.len()];
        keep[0] = true;
        keep[p.len() - 1] = true;
        let mut stack = vec![(0, p.len() - 1)];
        while let Some((a, b)) = stack.pop() {
            let (pa, pb) = (p[a], p[b]);
            let d = [pb[0] - pa[0], pb[1] - pa[1], (pb[2] - pa[2]) * k];
            let len2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
            let (mut far, mut at) = (0.0f32, 0);
            for (i, q) in p.iter().enumerate().take(b).skip(a + 1) {
                let v = [q[0] - pa[0], q[1] - pa[1], (q[2] - pa[2]) * k];
                let t = if len2 > 0.0 { ((v[0] * d[0] + v[1] * d[1] + v[2] * d[2]) / len2).clamp(0.0, 1.0) } else { 0.0 };
                let e = [v[0] - d[0] * t, v[1] - d[1] * t, v[2] - d[2] * t];
                let dist = (e[0] * e[0] + e[1] * e[1] + e[2] * e[2]).sqrt();
                if dist > far {
                    (far, at) = (dist, i);
                }
            }
            if far > SIMPLIFY_TOLERANCE {
                keep[at] = true;
                stack.push((a, at));
                stack.push((at, b));
            }
        }
        let mut out: Vec<[f32; 3]> = p.iter().zip(keep).filter(|(_, k)| *k).map(|(q, _)| *q).collect();
        if out.len() > MAX_POINTS {
            let step = out.len().div_ceil(MAX_POINTS);
            let last = *out.last().expect("points");
            out = out.into_iter().step_by(step).collect();
            if out.last() != Some(&last) {
                out.push(last);
            }
        }
        self.points = out;
    }

    /// Points along the line about `step` canvas px apart (at least one).
    pub fn centerline(&self, step: f32) -> Vec<Point> {
        let p = &self.points;
        let pt = |q: [f32; 3]| Point { x: q[0], y: q[1], pressure: q[2] };
        let step = step.max(0.05);
        let mut out = vec![pt(p[0])];
        for i in 0..p.len().saturating_sub(1) {
            let (a, b) = (p[i], p[i + 1]);
            let len = (b[0] - a[0]).hypot(b[1] - a[1]);
            let n = ((len / step).ceil() as usize).clamp(1, 4096);
            if !self.smooth || p.len() < 3 {
                for k in 1..=n {
                    let t = k as f32 / n as f32;
                    out.push(pt(std::array::from_fn(|c| a[c] + (b[c] - a[c]) * t)));
                }
                continue;
            }
            // Centripetal Catmull-Rom: no loops or overshoot where points are unevenly spaced.
            // Past the ends, the end piece is mirrored.
            let before = if i > 0 { p[i - 1] } else { std::array::from_fn(|c| 2.0 * a[c] - b[c]) };
            let after = if i + 2 < p.len() { p[i + 2] } else { std::array::from_fn(|c| 2.0 * b[c] - a[c]) };
            let knot = |u: [f32; 3], v: [f32; 3]| (v[0] - u[0]).hypot(v[1] - u[1]).sqrt().max(1e-4);
            let (t0, t1) = (0.0, knot(before, a));
            let t2 = t1 + knot(a, b);
            let t3 = t2 + knot(b, after);
            for k in 1..=n {
                let t = t1 + (t2 - t1) * k as f32 / n as f32;
                let q: [f32; 3] = std::array::from_fn(|c| {
                    let l = |pa: f32, pb: f32, ta: f32, tb: f32| pa + (pb - pa) * (t - ta) / (tb - ta);
                    let (a1, a2, a3) = (l(before[c], a[c], t0, t1), l(a[c], b[c], t1, t2), l(b[c], after[c], t2, t3));
                    let (b1, b2) = (l(a1, a2, t0, t2), l(a2, a3, t1, t3));
                    l(b1, b2, t1, t2)
                });
                out.push(Point { pressure: q[2].clamp(0.0, 1.0), ..pt(q) });
            }
        }
        out
    }

    /// Bounding box with the line's width: [min x, min y, max x, max y].
    pub fn bounds(&self) -> [f32; 4] {
        let r = self.radius(1.0) + 1.0;
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for q in &self.points {
            b = [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])];
        }
        // Smooth curves can bulge a little past their points.
        let pad = if self.smooth { r * 1.5 + 2.0 } else { r };
        [b[0] - pad, b[1] - pad, b[2] + pad, b[3] + pad]
    }

    /// The line as pixels, painted onto `r` (canvas `w`×`h`).
    pub fn paint(&self, r: &mut Raster, w: u32, h: u32) {
        paint::paint_stroke(r, self.spec(), w, h, &self.centerline(0.5));
    }

    /// The stroke moved by (`dx`, `dy`) canvas px.
    pub fn translated(&self, dx: f32, dy: f32) -> VectorStroke {
        VectorStroke { points: self.points.iter().map(|q| [q[0] + dx, q[1] + dy, q[2]]).collect(), ..self.clone() }
    }

    /// The stroke rotated clockwise by `angle` radians around `(cx, cy)`.
    pub fn rotated(&self, cx: f32, cy: f32, angle: f32) -> VectorStroke {
        if angle.abs() < 1e-6 {
            return self.clone();
        }
        let (sin, cos) = angle.sin_cos();
        VectorStroke {
            points: self
                .points
                .iter()
                .map(|q| {
                    let (dx, dy) = (q[0] - cx, q[1] - cy);
                    [cx + dx * cos - dy * sin, cy + dx * sin + dy * cos, q[2]]
                })
                .collect(),
            ..self.clone()
        }
    }

    /// The stroke scaled by (`sx`, `sy`) around anchor (`ax`, `ay`).
    pub fn scaled(&self, ax: f32, ay: f32, sx: f32, sy: f32) -> VectorStroke {
        if (sx - 1.0).abs() < 1e-6 && (sy - 1.0).abs() < 1e-6 {
            return self.clone();
        }
        let size_scale = (sx.abs() * sy.abs()).sqrt();
        VectorStroke {
            size: (self.size * size_scale).clamp(0.1, *crate::drawing::SIZE_RANGE.end()),
            points: self.points.iter().map(|q| [ax + (q[0] - ax) * sx, ay + (q[1] - ay) * sy, q[2]]).collect(),
            ..self.clone()
        }
    }

    /// Why it can't be stored, if it can't.
    pub fn problem(&self) -> Option<&'static str> {
        if self.points.is_empty() {
            return Some("a vector stroke needs at least one point");
        }
        if self.points.len() > MAX_POINTS {
            return Some("a vector stroke has too many points");
        }
        if !(self.size.is_finite() && self.size > 0.0 && self.size <= *crate::drawing::SIZE_RANGE.end()) {
            return Some("vector stroke size is 0-400 px");
        }
        if self.points.iter().any(|q| !q[0].is_finite() || !q[1].is_finite() || !(0.0..=1.0).contains(&q[2])) {
            return Some("vector stroke points need finite x, y and a pressure of 0-1");
        }
        None
    }
}

/// A layer as it looks in one frame: its pixels with its vector strokes painted on top.
pub fn flatten<'a>(raster: &'a Raster, vectors: &[VectorStroke], w: u32, h: u32) -> Cow<'a, Raster> {
    if vectors.is_empty() {
        return Cow::Borrowed(raster);
    }
    let mut r = raster.clone();
    for v in vectors {
        v.paint(&mut r, w, h);
    }
    Cow::Owned(r)
}

/// One step of the eraser: a round tip moving from `a` to `b` (x, y, radius in canvas
/// px). Every part of a vector stroke it touches is cut away; a stroke cut in the middle
/// becomes two. Returns true if any stroke changed.
pub fn erase(strokes: &mut Vec<VectorStroke>, a: [f32; 3], b: [f32; 3]) -> bool {
    let reach = a[2].max(b[2]);
    let zone = [a[0].min(b[0]) - reach, a[1].min(b[1]) - reach, a[0].max(b[0]) + reach, a[1].max(b[1]) + reach];
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    // Is a point of radius `r` at (x, y) touched by the eraser?
    let touched = |x: f32, y: f32, r: f32| {
        let t = if len2 > 0.0 { (((x - a[0]) * dx + (y - a[1]) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
        let (px, py) = (a[0] + dx * t, a[1] + dy * t);
        let er = a[2] + (b[2] - a[2]) * t;
        (x - px).hypot(y - py) < er + r
    };
    let mut changed = false;
    let mut out = Vec::with_capacity(strokes.len());
    for s in strokes.drain(..) {
        let bb = s.bounds();
        if bb[2] < zone[0] || bb[0] > zone[2] || bb[3] < zone[1] || bb[1] > zone[3] {
            out.push(s);
            continue;
        }
        let dense = s.centerline(0.75);
        let hit: Vec<bool> = dense.iter().map(|p| touched(p.x, p.y, s.radius(p.pressure))).collect();
        if !hit.contains(&true) {
            out.push(s);
            continue;
        }
        changed = true;
        // What's left: the runs of points the eraser didn't touch (one past the end closes
        // the last run).
        let mut run: Vec<[f32; 3]> = Vec::new();
        for i in 0..=dense.len() {
            if i < dense.len() && !hit[i] {
                let p = dense[i];
                run.push([p.x, p.y, p.pressure]);
                continue;
            }
            if run.len() >= 2 {
                let mut piece = VectorStroke { points: std::mem::take(&mut run), ..s.clone() };
                piece.simplify();
                out.push(piece);
            }
            run.clear();
        }
    }
    *strokes = out;
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(x: f32, y: f32) -> Point {
        Point { x, y, pressure: 1.0 }
    }

    #[test]
    fn a_dense_pen_line_keeps_few_points_and_stays_on_course() {
        let arc: Vec<Point> = (0..=400).map(|i| {
            let a = i as f32 / 400.0 * std::f32::consts::PI;
            pt(500.0 + 200.0 * a.cos(), 500.0 - 200.0 * a.sin())
        }).collect();
        let s = VectorStroke::new(&arc, [0, 0, 0, 255], 6.0, 1.0, true).expect("stroke");
        assert!(s.points.len() < 80, "simplified to {} points", s.points.len());
        // The smooth curve through what's kept stays on the drawn arc.
        for p in s.centerline(1.0) {
            let r = (p.x - 500.0).hypot(p.y - 500.0);
            assert!((r - 200.0).abs() < 0.5, "off the arc by {}", r - 200.0);
        }
    }

    #[test]
    fn corners_stay_sharp_unless_smooth() {
        let s = VectorStroke::new(&[pt(0.0, 0.0), pt(100.0, 0.0), pt(100.0, 100.0)], [0, 0, 0, 255], 4.0, 1.0, false).expect("stroke");
        let line = s.centerline(1.0);
        assert!(line.iter().any(|p| p.x == 100.0 && p.y == 0.0), "passes through the corner");
        assert!(line.iter().all(|p| p.x <= 100.0 && p.y >= 0.0), "no overshoot");
    }

    #[test]
    fn paints_a_crisp_line_and_flattens_over_pixels() {
        let s = VectorStroke::new(&[pt(10.0, 50.0), pt(300.0, 50.0)], [255, 0, 0, 255], 10.0, 1.0, false).expect("stroke");
        let base = Raster::default();
        let flat = flatten(&base, std::slice::from_ref(&s), 400, 300);
        assert_eq!(flat.pixel(100, 50), [255, 0, 0, 255]);
        assert_eq!(flat.pixel(100, 56)[3], 0, "hard edge: nothing past the width");
        assert!(matches!(flatten(&base, &[], 400, 300), Cow::Borrowed(_)));
    }

    #[test]
    fn the_eraser_cuts_strokes_in_two() {
        let mut v = vec![VectorStroke::new(&[pt(0.0, 50.0), pt(200.0, 50.0)], [0, 0, 0, 255], 4.0, 1.0, false).expect("stroke")];
        assert!(!erase(&mut v, [100.0, 0.0, 5.0], [100.0, 20.0, 5.0]), "missed: nothing changes");
        assert!(erase(&mut v, [100.0, 40.0, 5.0], [100.0, 60.0, 5.0]));
        assert_eq!(v.len(), 2);
        let ends: Vec<f32> = v.iter().map(|s| s.points.last().expect("points")[0]).collect();
        assert!(ends[0] <= 93.0 && v[1].points[0][0] >= 107.0, "the gap covers the eraser and the line's width: {ends:?}");
        assert!(erase(&mut v, [-10.0, 50.0, 20.0], [210.0, 50.0, 20.0]));
        assert!(v.is_empty(), "all gone");
    }

    #[test]
    fn moving_and_checking() {
        let s = VectorStroke::new(&[pt(1.0, 2.0)], [0, 0, 0, 255], 4.0, 0.5, true).expect("a dot");
        assert_eq!(s.color[3], 128, "opacity goes into the alpha");
        assert_eq!(s.translated(10.0, -2.0).points[0][..2], [11.0, 0.0]);
        assert!(s.problem().is_none());
        assert!(VectorStroke { size: 0.0, ..s.clone() }.problem().is_some());
        assert!(VectorStroke::new(&[], [0; 4], 4.0, 1.0, true).is_none());
    }
}

