//! Vector geometry: bezier paths, keyframeable mask paths, shape layers, and turning
//! outlines into triangles for drawing.
//!
//! Coordinates are in sequence pixels relative to the layer's center, with y pointing
//! down (the same space as a clip's position before its transform is applied).

use serde::{Deserialize, Serialize};

use crate::anim::Ease;
use crate::model::Id;
use crate::time::Frame;

/// One point of a bezier path. Handles are offsets from `pos`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PathPoint {
    pub pos: [f32; 2],
    /// Handle shaping the curve coming into this point.
    #[serde(default)]
    pub handle_in: [f32; 2],
    /// Handle shaping the curve leaving this point.
    #[serde(default)]
    pub handle_out: [f32; 2],
}

impl PathPoint {
    /// A sharp corner (no handles).
    pub fn corner(x: f32, y: f32) -> Self {
        PathPoint { pos: [x, y], handle_in: [0.0; 2], handle_out: [0.0; 2] }
    }

    fn lerp(&self, o: &PathPoint, u: f32) -> PathPoint {
        PathPoint { pos: lerp2(self.pos, o.pos, u), handle_in: lerp2(self.handle_in, o.handle_in, u), handle_out: lerp2(self.handle_out, o.handle_out, u) }
    }
}

fn lerp2(a: [f32; 2], b: [f32; 2], u: f32) -> [f32; 2] {
    [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u]
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct BezierPath {
    pub points: Vec<PathPoint>,
    pub closed: bool,
}

impl BezierPath {
    /// The path as straight line pieces (curves split into `steps` pieces each).
    pub fn flatten(&self, steps: usize) -> Vec<[f32; 2]> {
        let n = self.points.len();
        let mut out = Vec::with_capacity(n * steps.max(1));
        let segments = if self.closed { n } else { n.saturating_sub(1) };
        if n > 0 {
            out.push(self.points[0].pos);
        }
        for i in 0..segments {
            let (a, b) = (&self.points[i], &self.points[(i + 1) % n]);
            let p0 = a.pos;
            let p1 = [a.pos[0] + a.handle_out[0], a.pos[1] + a.handle_out[1]];
            let p2 = [b.pos[0] + b.handle_in[0], b.pos[1] + b.handle_in[1]];
            let p3 = b.pos;
            let straight = a.handle_out == [0.0; 2] && b.handle_in == [0.0; 2];
            let k = if straight { 1 } else { steps.max(1) };
            for s in 1..=k {
                let t = s as f32 / k as f32;
                let mt = 1.0 - t;
                let (w0, w1, w2, w3) = (mt * mt * mt, 3.0 * mt * mt * t, 3.0 * mt * t * t, t * t * t);
                out.push([w0 * p0[0] + w1 * p1[0] + w2 * p2[0] + w3 * p3[0], w0 * p0[1] + w1 * p1[1] + w2 * p2[1] + w3 * p3[1]]);
            }
        }
        // A closed path ends where it started: drop the repeated first point.
        if self.closed && out.len() > 1 {
            out.pop();
        }
        out
    }

    /// Number of curve pieces (point to next point).
    pub fn segments(&self) -> usize {
        let n = self.points.len();
        if self.closed { n } else { n.saturating_sub(1) }
    }

    /// The four bezier controls of piece `i`.
    fn controls(&self, i: usize) -> [[f32; 2]; 4] {
        let n = self.points.len();
        let (a, b) = (&self.points[i], &self.points[(i + 1) % n]);
        [a.pos, [a.pos[0] + a.handle_out[0], a.pos[1] + a.handle_out[1]], [b.pos[0] + b.handle_in[0], b.pos[1] + b.handle_in[1]], b.pos]
    }

    /// The point at `t` (0..1) along piece `i`.
    pub fn point_on(&self, i: usize, t: f32) -> [f32; 2] {
        let [p0, p1, p2, p3] = self.controls(i);
        let m = 1.0 - t;
        let (w0, w1, w2, w3) = (m * m * m, 3.0 * m * m * t, 3.0 * m * t * t, t * t * t);
        [w0 * p0[0] + w1 * p1[0] + w2 * p2[0] + w3 * p3[0], w0 * p0[1] + w1 * p1[1] + w2 * p2[1] + w3 * p3[1]]
    }

    /// Adds a point at `t` along piece `i` without changing the path's shape. Returns
    /// the new point's index.
    pub fn split(&mut self, i: usize, t: f32) -> usize {
        let n = self.points.len();
        let [p0, p1, p2, p3] = self.controls(i);
        let lerp = |p: [f32; 2], q: [f32; 2]| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
        let (q0, q1, q2) = (lerp(p0, p1), lerp(p1, p2), lerp(p2, p3));
        let (r0, r1) = (lerp(q0, q1), lerp(q1, q2));
        let s = lerp(r0, r1);
        let rel = |q: [f32; 2]| [q[0] - s[0], q[1] - s[1]];
        let straight = self.points[i].handle_out == [0.0; 2] && self.points[(i + 1) % n].handle_in == [0.0; 2];
        let new = if straight {
            PathPoint { pos: s, handle_in: [0.0; 2], handle_out: [0.0; 2] }
        } else {
            self.points[i].handle_out = [q0[0] - p0[0], q0[1] - p0[1]];
            self.points[(i + 1) % n].handle_in = [q2[0] - p3[0], q2[1] - p3[1]];
            PathPoint { pos: s, handle_in: rel(r0), handle_out: rel(r1) }
        };
        self.points.insert(i + 1, new);
        i + 1
    }

    /// Removes point `i` (a path keeps at least two points).
    pub fn remove(&mut self, i: usize) -> bool {
        if self.points.len() <= 2 || i >= self.points.len() {
            return false;
        }
        self.points.remove(i);
        if self.closed && self.points.len() < 3 {
            self.closed = false;
        }
        true
    }

    /// Blend towards `o` (same number of points) by `u`.
    fn lerp(&self, o: &BezierPath, u: f32) -> BezierPath {
        if self.points.len() != o.points.len() {
            return if u < 0.5 { self.clone() } else { o.clone() };
        }
        BezierPath { points: self.points.iter().zip(&o.points).map(|(a, b)| a.lerp(b, u)).collect(), closed: self.closed }
    }
}

/// A path keyframe: the whole path at a time relative to the clip start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PathKey {
    pub at: Frame,
    pub path: BezierPath,
    #[serde(default)]
    pub ease: Ease,
}

/// A path that can be animated, like [`crate::Param`] but for whole paths. Every
/// keyframe has the same number of points, so shapes morph point by point.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AnimPath {
    /// Used when there are no keyframes.
    pub path: BezierPath,
    /// Sorted by `at`. Empty means "not animated".
    #[serde(default)]
    pub keys: Vec<PathKey>,
}

impl AnimPath {
    pub fn new(path: BezierPath) -> Self {
        AnimPath { path, keys: Vec::new() }
    }

    pub fn is_animated(&self) -> bool {
        !self.keys.is_empty()
    }

    /// The path at a (possibly fractional) time relative to the clip start.
    pub fn at(&self, t: f32) -> BezierPath {
        let k = &self.keys;
        match k.len() {
            0 => self.path.clone(),
            1 => k[0].path.clone(),
            _ => {
                if t <= k[0].at as f32 {
                    return k[0].path.clone();
                }
                if t >= k[k.len() - 1].at as f32 {
                    return k[k.len() - 1].path.clone();
                }
                let i = k.partition_point(|key| key.at as f32 <= t) - 1;
                let (a, b) = (&k[i], &k[i + 1]);
                let u = ((t - a.at as f32) / (b.at - a.at).max(1) as f32).clamp(0.0, 1.0);
                let u = a.ease.apply(u);
                a.path.lerp(&b.path, u)
            }
        }
    }

    pub fn key_index(&self, at: Frame) -> Option<usize> {
        self.keys.iter().position(|k| k.at == at)
    }

    /// Sets the path as seen at `at`: updates or adds a keyframe when animated,
    /// otherwise changes the path itself.
    pub fn set_at(&mut self, at: Frame, path: BezierPath) {
        if !self.is_animated() {
            self.path = path;
            return;
        }
        match self.key_index(at) {
            Some(i) => self.keys[i].path = path,
            None => {
                let i = self.keys.partition_point(|k| k.at < at);
                let ease = self.keys.get(i.saturating_sub(1)).map(|k| k.ease).unwrap_or_default();
                self.keys.insert(i, PathKey { at, path, ease });
            }
        }
    }

    /// Stopwatch: start animating (first keyframe at `at`) or stop (keep the path there).
    pub fn toggle_animation(&mut self, at: Frame) {
        if self.is_animated() {
            self.path = self.at(at as f32);
            self.keys.clear();
        } else {
            self.keys.push(PathKey { at, path: self.path.clone(), ease: Ease::default() });
        }
    }

    /// Adds a keyframe at `at` holding the current path, or removes the one there.
    pub fn toggle_key(&mut self, at: Frame) {
        match self.key_index(at) {
            Some(i) => {
                let p = self.keys.remove(i).path;
                if self.keys.is_empty() {
                    self.path = p;
                }
            }
            None => {
                let p = self.at(at as f32);
                let i = self.keys.partition_point(|k| k.at < at);
                self.keys.insert(i, PathKey { at, path: p, ease: Ease::default() });
            }
        }
    }

    /// Runs `f` on the path and on every keyframe's path (adding or removing a point
    /// must happen everywhere so keyframes keep matching).
    pub fn edit_all(&mut self, mut f: impl FnMut(&mut BezierPath)) {
        f(&mut self.path);
        for k in &mut self.keys {
            f(&mut k.path);
        }
    }

    pub fn shift(&mut self, delta: Frame) {
        for k in &mut self.keys {
            k.at += delta;
        }
    }

    pub fn scale_keys(&mut self, f: f64) {
        for k in &mut self.keys {
            k.at = (k.at as f64 * f).round() as Frame;
        }
    }

    /// Like [`crate::Param::move_key`].
    pub fn move_key(&mut self, from: Frame, to: Frame) -> bool {
        let Some(i) = self.key_index(from) else { return false };
        let k = self.keys.remove(i);
        self.keys.retain(|k| k.at != to);
        self.keys.insert(self.keys.partition_point(|k| k.at < to), PathKey { at: to, ..k });
        true
    }

    pub fn prev_key(&self, at: Frame) -> Option<Frame> {
        self.keys.iter().rev().find(|k| k.at < at).map(|k| k.at)
    }

    pub fn next_key(&self, at: Frame) -> Option<Frame> {
        self.keys.iter().find(|k| k.at > at).map(|k| k.at)
    }
}

/// A mask drawn with the pen tool: only the part of the clip inside it is shown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mask {
    pub id: Id,
    pub name: String,
    /// The outline, in the clip's own pixels (it moves with the clip). Keyframeable.
    pub path: AnimPath,
    /// Show what's outside the path instead of inside.
    #[serde(default)]
    pub invert: bool,
    /// Soft edge width in the clip's pixels (centered on the path); 0 = hard edge.
    #[serde(default)]
    pub feather: f32,
    /// Paint the inside of the path with `fill_color` (over the clip).
    #[serde(default)]
    pub fill: bool,
    #[serde(default = "mask_fill_color")]
    pub fill_color: [u8; 4],
    /// Draw the path as a visible line.
    #[serde(default)]
    pub stroke: bool,
    #[serde(default = "mask_stroke_width")]
    pub stroke_width: f32,
    #[serde(default = "mask_stroke_color")]
    pub stroke_color: [u8; 4],
    /// A rotoscope: an outline of circles that follows something through the clip, used in
    /// place of `path` (see [`crate::roto`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roto: Option<crate::roto::Roto>,
}

fn mask_fill_color() -> [u8; 4] {
    [255, 255, 255, 64]
}

fn mask_stroke_width() -> f32 {
    4.0
}

fn mask_stroke_color() -> [u8; 4] {
    [255, 255, 255, 255]
}

impl Mask {
    pub fn new(name: impl Into<String>) -> Self {
        Mask {
            id: Id::new(),
            name: name.into(),
            path: AnimPath::default(),
            invert: false,
            feather: 0.0,
            fill: false,
            fill_color: mask_fill_color(),
            stroke: false,
            stroke_width: mask_stroke_width(),
            stroke_color: mask_stroke_color(),
            roto: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ShapeKind {
    #[default]
    Rectangle,
    Ellipse,
    Triangle,
    Line,
    Polygon,
    Star,
    Arrow,
}

impl ShapeKind {
    pub const ALL: [ShapeKind; 7] = [ShapeKind::Rectangle, ShapeKind::Ellipse, ShapeKind::Triangle, ShapeKind::Line, ShapeKind::Polygon, ShapeKind::Star, ShapeKind::Arrow];

    pub fn label(self) -> &'static str {
        match self {
            ShapeKind::Rectangle => "Rectangle",
            ShapeKind::Ellipse => "Ellipse",
            ShapeKind::Triangle => "Triangle",
            ShapeKind::Line => "Line",
            ShapeKind::Polygon => "Polygon",
            ShapeKind::Star => "Star",
            ShapeKind::Arrow => "Arrow",
        }
    }
}

/// How a shape's inside is painted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FillKind {
    #[default]
    Solid,
    /// Two colors blended along `gradient_angle`.
    Linear,
    /// Two colors blended from the center outwards.
    Radial,
    /// A picture or video from the media pool.
    Media,
}

impl FillKind {
    pub const ALL: [FillKind; 4] = [FillKind::Solid, FillKind::Linear, FillKind::Radial, FillKind::Media];
    pub fn label(self) -> &'static str {
        match self {
            FillKind::Solid => "Solid",
            FillKind::Linear => "Linear gradient",
            FillKind::Radial => "Radial gradient",
            FillKind::Media => "Picture / video",
        }
    }
}

fn gradient_end() -> [u8; 4] {
    [0, 0, 0, 255]
}

fn yes() -> bool {
    true
}

/// Size and look of a shape layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShapeStyle {
    /// Size in sequence pixels. For a line: from (-w/2, -h/2) to (w/2, h/2), so either
    /// can be negative.
    pub width: f32,
    pub height: f32,
    pub fill: bool,
    pub fill_color: [u8; 4],
    /// How the inside is painted.
    #[serde(default)]
    pub fill_kind: FillKind,
    /// Gradient end color (`fill_color` is the start).
    #[serde(default = "gradient_end")]
    pub fill_color2: [u8; 4],
    /// Linear gradient direction in degrees (0 = left to right, 90 = top to bottom).
    #[serde(default)]
    pub gradient_angle: f32,
    /// Picture or video filling the shape (`FillKind::Media`), cropped to cover it.
    #[serde(default)]
    pub fill_media: Option<Id>,
    /// Soft edge width in pixels (centered on the outline); 0 = hard edge.
    #[serde(default)]
    pub feather: f32,
    /// Fill everything except the shape instead of the shape.
    #[serde(default)]
    pub invert: bool,
    /// Draw the outline (when `stroke_width` > 0).
    #[serde(default = "yes")]
    pub stroke: bool,
    pub stroke_width: f32,
    pub stroke_color: [u8; 4],
    /// Rectangle corner rounding, in pixels.
    pub corner_radius: f32,
    /// Polygon sides or star points.
    pub sides: u32,
    /// Star: inner radius as a fraction of the outer one.
    pub inner_ratio: f32,
}

impl Default for ShapeStyle {
    fn default() -> Self {
        ShapeStyle {
            width: 400.0,
            height: 400.0,
            fill: true,
            fill_color: [255, 255, 255, 255],
            fill_kind: FillKind::Solid,
            fill_color2: gradient_end(),
            gradient_angle: 0.0,
            fill_media: None,
            feather: 0.0,
            invert: false,
            stroke: true,
            stroke_width: 0.0,
            stroke_color: [0, 0, 0, 255],
            corner_radius: 0.0,
            sides: 5,
            inner_ratio: 0.45,
        }
    }
}

impl ShapeStyle {
    /// A default style for `kind` of the given size.
    pub fn new(kind: ShapeKind, width: f32, height: f32) -> Self {
        let mut s = ShapeStyle { width, height, ..ShapeStyle::default() };
        if kind == ShapeKind::Line {
            // A line has no inside: draw it with a stroke.
            s.fill = false;
            s.stroke_width = 8.0;
            s.stroke_color = [255, 255, 255, 255];
        }
        if kind == ShapeKind::Polygon {
            s.sides = 6;
        }
        s
    }

    /// The outline as points around the center (closed unless it's a line).
    pub fn outline(&self, kind: ShapeKind) -> Vec<[f32; 2]> {
        let (hw, hh) = (self.width.abs() / 2.0, self.height.abs() / 2.0);
        let ring = |n: usize, start: f32, r: &dyn Fn(usize) -> f32| -> Vec<[f32; 2]> {
            (0..n)
                .map(|i| {
                    let a = start + i as f32 * std::f32::consts::TAU / n as f32;
                    let k = r(i);
                    [a.cos() * hw * k, a.sin() * hh * k]
                })
                .collect()
        };
        let up = -std::f32::consts::FRAC_PI_2;
        match kind {
            ShapeKind::Rectangle => {
                let r = self.corner_radius.clamp(0.0, hw.min(hh));
                if r < 0.5 {
                    return vec![[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]];
                }
                // Each corner as a quarter circle.
                let mut v = Vec::new();
                for (cx, cy, a0) in [(hw - r, -hh + r, -90.0f32), (hw - r, hh - r, 0.0), (-hw + r, hh - r, 90.0), (-hw + r, -hh + r, 180.0)] {
                    for s in 0..=6 {
                        let a = (a0 + s as f32 * 15.0).to_radians();
                        v.push([cx + a.cos() * r, cy + a.sin() * r]);
                    }
                }
                v
            }
            ShapeKind::Ellipse => {
                // Enough pieces to look round at any size, without wasting vertices.
                let n = ((hw.max(hh) * 0.5) as usize).clamp(24, 128);
                ring(n, 0.0, &|_| 1.0)
            }
            ShapeKind::Triangle => vec![[0.0, -hh], [hw, hh], [-hw, hh]],
            ShapeKind::Line => vec![[-self.width / 2.0, -self.height / 2.0], [self.width / 2.0, self.height / 2.0]],
            ShapeKind::Polygon => ring(self.sides.clamp(3, 64) as usize, up, &|_| 1.0),
            ShapeKind::Star => {
                let inner = self.inner_ratio.clamp(0.05, 1.0);
                ring(self.sides.clamp(3, 64) as usize * 2, up, &|i| if i % 2 == 0 { 1.0 } else { inner })
            }
            ShapeKind::Arrow => {
                // Pointing right: shaft 40% of the height, head 35% of the width.
                let (sh, head) = (hh * 0.4, hw * 2.0 * 0.35);
                let x = hw - head;
                vec![[-hw, -sh], [x, -sh], [x, -hh], [hw, 0.0], [x, hh], [x, sh], [-hw, sh]]
            }
        }
    }
}

/// Splits a simple polygon (any shape, not only convex; either winding) into
/// triangles, as index triples into `pts`. Uses ear clipping; for a self-crossing
/// outline it falls back to a fan so something is still drawn.
pub fn triangulate(pts: &[[f32; 2]]) -> Vec<[u32; 3]> {
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }
    let area: f32 = (0..n).map(|i| cross_z(pts[i], pts[(i + 1) % n])).sum::<f32>() / 2.0;
    let ccw = area > 0.0;
    let mut idx: Vec<usize> = (0..n).collect();
    let mut out = Vec::with_capacity(n - 2);
    let mut guard = 0;
    while idx.len() > 3 && guard < n * n {
        guard += 1;
        let m = idx.len();
        let mut clipped = false;
        for i in 0..m {
            let (ia, ib, ic) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
            let (a, b, c) = (pts[ia], pts[ib], pts[ic]);
            let turn = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            // Must be a convex corner for this winding.
            if (turn > 0.0) != ccw || turn.abs() < 1e-9 {
                continue;
            }
            // No other corner inside the ear.
            if idx.iter().any(|&j| j != ia && j != ib && j != ic && in_triangle(pts[j], a, b, c)) {
                continue;
            }
            out.push([ia as u32, ib as u32, ic as u32]);
            idx.remove(i);
            clipped = true;
            break;
        }
        if !clipped {
            // Degenerate or self-crossing: drop a corner that adds nothing, else fan.
            if let Some(i) = (0..m).find(|&i| {
                let (a, b, c) = (pts[idx[(i + m - 1) % m]], pts[idx[i]], pts[idx[(i + 1) % m]]);
                ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() < 1e-9
            }) {
                idx.remove(i);
                continue;
            }
            for i in 1..idx.len() - 1 {
                out.push([idx[0] as u32, idx[i] as u32, idx[i + 1] as u32]);
            }
            return out;
        }
    }
    if idx.len() == 3 {
        out.push([idx[0] as u32, idx[1] as u32, idx[2] as u32]);
    }
    out
}

fn cross_z(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[1] - a[1] * b[0]
}

fn in_triangle(p: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> bool {
    let s = |p1: [f32; 2], p2: [f32; 2], p3: [f32; 2]| (p1[0] - p3[0]) * (p2[1] - p3[1]) - (p2[0] - p3[0]) * (p1[1] - p3[1]);
    let (d1, d2, d3) = (s(p, a, b), s(p, b, c), s(p, c, a));
    let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(neg && pos)
}

/// The Shape Morph effect's id (see `halos_effects::catalog`). Its params: 0 = target
/// shape (index into [`MORPH_TARGETS`]), 1 = amount in percent (may go past 100 or
/// below 0 with overshooting curves).
pub const SHAPE_MORPH: &str = "shape_morph";

/// Shapes the Shape Morph effect can turn a shape into.
pub const MORPH_TARGETS: [&str; 7] = ["Circle", "Square", "Rounded Square", "Triangle", "Diamond", "Star", "Hexagon"];

/// Points around a closed outline (enough that curves stay smooth when morphing).
const MORPH_POINTS: usize = 96;

/// A morph target's outline, fitted in a `w`×`h` box around the center.
pub fn morph_target(index: usize, w: f32, h: f32) -> Vec<[f32; 2]> {
    let mut s = ShapeStyle::new(ShapeKind::Rectangle, w, h);
    let kind = match index {
        0 => ShapeKind::Ellipse,
        1 => ShapeKind::Rectangle,
        2 => {
            s.corner_radius = w.abs().min(h.abs()) * 0.22;
            ShapeKind::Rectangle
        }
        3 => ShapeKind::Triangle,
        4 => {
            s.sides = 4;
            ShapeKind::Polygon
        }
        5 => {
            s.sides = 5;
            s.inner_ratio = 0.45;
            ShapeKind::Star
        }
        _ => {
            s.sides = 6;
            ShapeKind::Polygon
        }
    };
    s.outline(kind)
}

/// `n` points evenly spaced along a closed outline, going clockwise on screen and
/// starting where the outline crosses straight up from the center, so two outlines
/// line up point for point.
fn resample(poly: &[[f32; 2]], n: usize) -> Vec<[f32; 2]> {
    let mut p: Vec<[f32; 2]> = poly.to_vec();
    // Clockwise on screen (y down) is a positive shoelace sum.
    let area: f32 = (0..p.len()).map(|i| {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        a[0] * b[1] - b[0] * a[1]
    }).sum();
    if area < 0.0 {
        p.reverse();
    }
    let len = p.len();
    let seg = |i: usize| {
        let (a, b) = (p[i], p[(i + 1) % len]);
        ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt()
    };
    // Start at the top: where the outline crosses x = 0 going right, highest up.
    let mut start = (0usize, 0.0f32, f32::MAX);
    for i in 0..len {
        let (a, b) = (p[i], p[(i + 1) % len]);
        if (a[0] <= 0.0 && b[0] > 0.0) || (a[0] < 0.0 && b[0] >= 0.0) {
            let t = -a[0] / (b[0] - a[0]);
            let y = a[1] + (b[1] - a[1]) * t;
            if y < start.2 {
                start = (i, t, y);
            }
        }
    }
    let total: f32 = (0..len).map(seg).sum();
    if total <= 0.0 {
        return vec![p[0]; n];
    }
    let step = total / n as f32;
    let mut out = Vec::with_capacity(n);
    let (mut i, mut t) = (start.0, start.1);
    for _ in 0..n {
        let (a, b) = (p[i], p[(i + 1) % len]);
        out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        // Walk `step` along the outline.
        let mut left = step;
        loop {
            let l = seg(i);
            let rest = l * (1.0 - t);
            if left <= rest || l == 0.0 && left <= 0.0 {
                t += if l > 0.0 { left / l } else { 0.0 };
                break;
            }
            left -= rest;
            i = (i + 1) % len;
            t = 0.0;
        }
    }
    out
}

/// Blends one closed outline into another: 0 = `from`, 1 = `to`. Values past 0..1
/// overshoot, for bouncy motion.
pub fn morph(from: &[[f32; 2]], to: &[[f32; 2]], t: f32) -> Vec<[f32; 2]> {
    if from.len() < 3 || to.len() < 3 {
        return from.to_vec();
    }
    let (a, b) = (resample(from, MORPH_POINTS), resample(to, MORPH_POINTS));
    a.iter().zip(&b).map(|(p, q)| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]).collect()
}

/// A shape clip's outline at time `rel` (frames from its start), after its enabled
/// Shape Morph effects.
pub fn shape_outline(kind: ShapeKind, style: &ShapeStyle, effects: &[crate::Effect], rel: f32) -> Vec<[f32; 2]> {
    let mut out = style.outline(kind);
    if kind == ShapeKind::Line {
        return out;
    }
    for e in effects.iter().filter(|e| e.enabled && e.kind == SHAPE_MORPH) {
        let target = e.params.first().map_or(0.0, |p| p.at(rel)).round().max(0.0) as usize;
        let amount = e.params.get(1).map_or(100.0, |p| p.at(rel)) / 100.0;
        if amount != 0.0 {
            out = morph(&out, &morph_target(target, style.width, style.height), amount);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area_of(pts: &[[f32; 2]], tris: &[[u32; 3]]) -> f32 {
        tris.iter()
            .map(|t| {
                let (a, b, c) = (pts[t[0] as usize], pts[t[1] as usize], pts[t[2] as usize]);
                ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() / 2.0
            })
            .sum()
    }

    #[test]
    fn star_triangulates_to_its_own_area() {
        let s = ShapeStyle::new(ShapeKind::Star, 200.0, 200.0);
        let pts = s.outline(ShapeKind::Star);
        let tris = triangulate(&pts);
        assert_eq!(tris.len(), pts.len() - 2);
        let poly: f32 = (0..pts.len()).map(|i| cross_z(pts[i], pts[(i + 1) % pts.len()])).sum::<f32>().abs() / 2.0;
        assert!((area_of(&pts, &tris) - poly).abs() < 0.5, "a non-convex outline is covered exactly once");
    }

    #[test]
    fn both_windings_work() {
        let l = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [5.0, 3.0], [0.0, 10.0]];
        let mut r = l.clone();
        r.reverse();
        for p in [l, r] {
            let t = triangulate(&p);
            assert_eq!(t.len(), 3);
            assert!((area_of(&p, &t) - 65.0).abs() < 1e-3);
        }
    }

    #[test]
    fn path_keyframes_morph_and_hold_point_counts() {
        let sq = |s: f32| BezierPath { points: vec![PathPoint::corner(0.0, 0.0), PathPoint::corner(s, 0.0), PathPoint::corner(s, s)], closed: true };
        let mut a = AnimPath::new(sq(10.0));
        a.toggle_animation(0);
        a.set_at(10, sq(20.0));
        assert_eq!(a.keys.len(), 2);
        let mid = a.at(5.0);
        assert!(mid.points[1].pos[0] > 10.0 && mid.points[1].pos[0] < 20.0);
        // Adding a point adds it to every keyframe.
        a.edit_all(|p| p.points.push(PathPoint::corner(0.0, 5.0)));
        assert!(a.keys.iter().all(|k| k.path.points.len() == 4));
        a.toggle_animation(10);
        assert!(!a.is_animated());
        assert_eq!(a.path.points[1].pos[0], 20.0, "stopping keeps the path at the playhead");
    }

    #[test]
    fn curves_flatten_through_their_ends() {
        let p = BezierPath {
            points: vec![PathPoint { pos: [0.0, 0.0], handle_in: [0.0; 2], handle_out: [5.0, -5.0] }, PathPoint { pos: [10.0, 0.0], handle_in: [-5.0, -5.0], handle_out: [0.0; 2] }],
            closed: false,
        };
        let f = p.flatten(8);
        assert_eq!(f.len(), 9);
        assert_eq!(f[0], [0.0, 0.0]);
        assert!((f[8][0] - 10.0).abs() < 1e-4);
        assert!(f[4][1] < 0.0, "the curve bends towards the handles");
    }

    #[test]
    fn splitting_a_path_keeps_its_shape() {
        let mut p = BezierPath { points: vec![PathPoint::corner(0.0, 0.0), PathPoint::corner(100.0, 0.0), PathPoint::corner(50.0, 80.0)], closed: true };
        p.points[0].handle_out = [30.0, -40.0];
        p.points[1].handle_in = [-30.0, -40.0];
        let before: Vec<[f32; 2]> = (0..=10).map(|k| p.point_on(0, k as f32 / 10.0)).collect();
        let mid = p.point_on(0, 0.4);
        assert_eq!(p.split(0, 0.4), 1);
        assert!((p.points[1].pos[0] - mid[0]).abs() < 1e-3 && (p.points[1].pos[1] - mid[1]).abs() < 1e-3);
        // The two new pieces trace the old one.
        for q in before {
            let d = (0..=200).flat_map(|k| [p.point_on(0, k as f32 / 200.0), p.point_on(1, k as f32 / 200.0)]).map(|r| ((r[0] - q[0]).powi(2) + (r[1] - q[1]).powi(2)).sqrt()).fold(f32::MAX, f32::min);
            assert!(d < 1.0, "{q:?} off by {d}");
        }
        // Straight pieces stay straight.
        let i = p.split(2, 0.5);
        assert_eq!(p.points[i].handle_in, [0.0; 2]);
        assert!(p.remove(i) && p.remove(1));
        assert_eq!(p.points.len(), 3);
    }

    #[test]
    fn morphing_lines_up_and_reaches_the_target() {
        let sq = morph_target(1, 200.0, 200.0);
        let circle = morph_target(0, 200.0, 200.0);
        let r = |p: [f32; 2]| (p[0] * p[0] + p[1] * p[1]).sqrt();
        let end = morph(&sq, &circle, 1.0);
        assert_eq!(end.len(), MORPH_POINTS);
        assert!(end.iter().all(|&p| (r(p) - 100.0).abs() < 1.5), "on the circle");
        // Both start at the top center and go clockwise: point 0 is up, a quarter is right.
        assert!(end[0][1] < -99.0 && end[0][0].abs() < 1.0);
        assert!(end[MORPH_POINTS / 4][0] > 99.0);
        // Halfway the square's corners are pulled in, its sides pushed... both between.
        let mid = morph(&sq, &circle, 0.5);
        let corner = mid.iter().map(|&p| r(p)).fold(0.0f32, f32::max);
        assert!(corner < 141.0 && corner > 100.0, "{corner}");
        // Overshoot goes past the circle.
        let over = morph(&sq, &circle, 1.2);
        assert!(over.iter().map(|&p| r(p)).fold(0.0f32, f32::max) < corner);
        // The effect on a clip, animated.
        let style = ShapeStyle::new(ShapeKind::Rectangle, 200.0, 200.0);
        let fx = crate::Effect { id: Id::new(), kind: SHAPE_MORPH.into(), enabled: true, params: vec![crate::Param::new(0.0), crate::Param::new(0.0)], text: String::new() };
        assert_eq!(shape_outline(ShapeKind::Rectangle, &style, std::slice::from_ref(&fx), 0.0), style.outline(ShapeKind::Rectangle));
        let mut on = fx.clone();
        on.params[1] = crate::Param::new(100.0);
        let o = shape_outline(ShapeKind::Rectangle, &style, &[on], 0.0);
        assert!(o.iter().all(|&p| (r(p) - 100.0).abs() < 1.5));
    }
}
