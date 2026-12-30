//! Drawing guides: a grid, isometric or perspective lines, and symmetry, with drawing
//! assist (strokes follow the lines, or are mirrored).

use serde::{Deserialize, Serialize};

use crate::paint::Point;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuideKind {
    #[default]
    Off,
    Grid,
    Isometric,
    /// Lines to one to three vanishing points.
    Perspective,
    Symmetry,
}

impl GuideKind {
    pub const ALL: [GuideKind; 5] = [GuideKind::Off, GuideKind::Grid, GuideKind::Isometric, GuideKind::Perspective, GuideKind::Symmetry];
    pub fn name(self) -> &'static str {
        ["off", "grid", "isometric", "perspective", "symmetry"][self as usize]
    }
    pub fn label(self) -> &'static str {
        ["Off", "2D Grid", "Isometric", "Perspective", "Symmetry"][self as usize]
    }
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name().eq_ignore_ascii_case(s.trim()))
    }
}

/// How strokes repeat with symmetry on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Symmetry {
    /// Left and right.
    #[default]
    Vertical,
    /// Top and bottom.
    Horizontal,
    /// All four corners.
    Quadrant,
    /// Eight slices around the center.
    Radial,
}

impl Symmetry {
    pub const ALL: [Symmetry; 4] = [Symmetry::Vertical, Symmetry::Horizontal, Symmetry::Quadrant, Symmetry::Radial];
    pub fn name(self) -> &'static str {
        ["vertical", "horizontal", "quadrant", "radial"][self as usize]
    }
    pub fn label(self) -> &'static str {
        ["Vertical", "Horizontal", "Quadrant", "Radial"][self as usize]
    }
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name().eq_ignore_ascii_case(s.trim()))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Guides {
    #[serde(default)]
    pub kind: GuideKind,
    /// Strokes follow the guide.
    pub assist: bool,
    /// Gap between lines, px.
    pub size: f32,
    /// How strong the lines show, percent.
    pub opacity: f32,
    pub color: [u8; 3],
    /// Middle of the guide, as a fraction of the canvas.
    pub center: [f32; 2],
    #[serde(default)]
    pub symmetry: Symmetry,
    /// Symmetry turns the copies around the center instead of mirroring them.
    #[serde(default)]
    pub rotational: bool,
    /// Vanishing points, as fractions of the canvas (they may be off it).
    #[serde(default)]
    pub vanishing: Vec<[f32; 2]>,
}

impl Default for Guides {
    fn default() -> Self {
        Guides { kind: GuideKind::Off, assist: true, size: 80.0, opacity: 50.0, color: [70, 130, 246], center: [0.5, 0.5], symmetry: Symmetry::Vertical, rotational: false, vanishing: vec![[0.5, 0.5]] }
    }
}

/// A copy of the pen: where a point (x, y) goes, `[a, b, c, d, e, f]`: `x' = a x + b y + c`, `y' = d x + e y + f`.
pub type Copy6 = [f32; 6];

const SAME: Copy6 = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];

pub fn place(m: &Copy6, x: f32, y: f32) -> (f32, f32) {
    (m[0] * x + m[1] * y + m[2], m[3] * x + m[4] * y + m[5])
}

impl Guides {
    pub fn is_default(&self) -> bool {
        *self == Guides::default()
    }

    pub fn problem(&self) -> Option<&'static str> {
        let fine = |p: &[f32; 2]| p.iter().all(|v| v.is_finite() && v.abs() <= 100.0);
        if !(4.0..=2000.0).contains(&self.size) || !(0.0..=100.0).contains(&self.opacity) || !fine(&self.center) || self.vanishing.len() > 3 || !self.vanishing.iter().all(fine) {
            return Some("drawing guide is out of range (size 4-2000 px, opacity 0-100, at most 3 vanishing points)");
        }
        None
    }

    fn mid(&self, w: u32, h: u32) -> [f32; 2] {
        [self.center[0] * w as f32, self.center[1] * h as f32]
    }

    /// Where the pen draws: itself, and with symmetry its copies.
    pub fn copies(&self, w: u32, h: u32) -> Vec<Copy6> {
        if self.kind != GuideKind::Symmetry || !self.assist {
            return vec![SAME];
        }
        let [cx, cy] = self.mid(w, h);
        // A 2x2 matrix around the center.
        let around = |a: f32, b: f32, d: f32, e: f32| [a, b, cx - a * cx - b * cy, d, e, cy - d * cx - e * cy];
        let turn = |deg: f32| {
            let (s, c) = deg.to_radians().sin_cos();
            around(c, -s, s, c)
        };
        // Mirrored across a line through the center at `deg`.
        let flip = |deg: f32| {
            let (s, c) = (2.0 * deg).to_radians().sin_cos();
            around(c, s, s, -c)
        };
        match (self.symmetry, self.rotational) {
            (Symmetry::Vertical, false) => vec![SAME, flip(90.0)],
            (Symmetry::Horizontal, false) => vec![SAME, flip(0.0)],
            (Symmetry::Vertical | Symmetry::Horizontal, true) => vec![SAME, turn(180.0)],
            (Symmetry::Quadrant, false) => vec![SAME, flip(90.0), flip(0.0), turn(180.0)],
            (Symmetry::Quadrant, true) => (0..4).map(|i| turn(i as f32 * 90.0)).collect(),
            (Symmetry::Radial, false) => (0..4).flat_map(|i| [turn(i as f32 * 90.0), flip(i as f32 * 45.0)]).collect(),
            (Symmetry::Radial, true) => (0..8).map(|i| turn(i as f32 * 45.0)).collect(),
        }
    }

    /// A vector line and, with symmetry, its copies.
    pub fn copy_line(&self, v: crate::VectorStroke, w: u32, h: u32) -> Vec<crate::VectorStroke> {
        self.copies(w, h)
            .iter()
            .map(|m| crate::VectorStroke { points: v.points.iter().map(|p| place(m, p[0], p[1])).zip(&v.points).map(|((x, y), p)| [x, y, p[2]]).collect(), ..v.clone() })
            .collect()
    }

    /// The way a stroke from `a` toward `b` runs with drawing assist (a unit vector);
    /// `None`: freely.
    pub fn direction(&self, a: [f32; 2], b: [f32; 2], w: u32, h: u32) -> Option<[f32; 2]> {
        if !self.assist {
            return None;
        }
        let d = [b[0] - a[0], b[1] - a[1]];
        let unit = |v: [f32; 2]| {
            let l = v[0].hypot(v[1]);
            (l > 1e-3).then(|| [v[0] / l, v[1] / l])
        };
        let (c30, s30) = (30f32.to_radians().cos(), 0.5);
        let ways: Vec<[f32; 2]> = match self.kind {
            GuideKind::Off | GuideKind::Symmetry => return None,
            GuideKind::Grid => vec![[1.0, 0.0], [0.0, 1.0]],
            GuideKind::Isometric => vec![[0.0, 1.0], [c30, s30], [c30, -s30]],
            GuideKind::Perspective => {
                let mut v: Vec<[f32; 2]> = self.vanishing.iter().filter_map(|p| unit([p[0] * w as f32 - a[0], p[1] * h as f32 - a[1]])).collect();
                // Upright and (with one point) level lines stay so.
                if self.vanishing.len() < 3 {
                    v.push([0.0, 1.0]);
                }
                if self.vanishing.len() < 2 {
                    v.push([1.0, 0.0]);
                }
                v
            }
        };
        ways.into_iter().max_by(|p, q| (p[0] * d[0] + p[1] * d[1]).abs().total_cmp(&(q[0] * d[0] + q[1] * d[1]).abs()))
    }

    /// The lines to show, in canvas px: [x0, y0, x1, y1].
    pub fn lines(&self, w: u32, h: u32) -> Vec<[f32; 4]> {
        let (wf, hf) = (w as f32, h as f32);
        let [cx, cy] = self.mid(w, h);
        // Never more lines than can be told apart.
        let gap = self.size.max((wf.max(hf)) / 400.0);
        let mut out = Vec::new();
        match self.kind {
            GuideKind::Off => {}
            GuideKind::Grid => {
                let mut x = cx.rem_euclid(gap);
                while x <= wf {
                    out.push([x, 0.0, x, hf]);
                    x += gap;
                }
                let mut y = cy.rem_euclid(gap);
                while y <= hf {
                    out.push([0.0, y, wf, y]);
                    y += gap;
                }
            }
            GuideKind::Isometric => {
                let t = 30f32.to_radians().tan();
                let dx = gap * 30f32.to_radians().cos();
                let mut x = cx.rem_euclid(dx);
                while x <= wf {
                    out.push([x, 0.0, x, hf]);
                    x += dx;
                }
                for s in [t, -t] {
                    // y = y0 + s (x - cx)
                    let (lo, hi) = (-(wf.max(cx.abs() + wf)) * t, hf + (wf.max(cx.abs() + wf)) * t);
                    let mut y0 = cy + ((lo - cy) / gap).floor() * gap;
                    while y0 <= hi {
                        if let Some(l) = clip([cx, y0], [1.0, s], wf, hf) {
                            out.push(l);
                        }
                        y0 += gap;
                    }
                }
            }
            GuideKind::Perspective => {
                for v in &self.vanishing {
                    let p = [v[0] * wf, v[1] * hf];
                    let far = [[0.0, 0.0], [wf, 0.0], [0.0, hf], [wf, hf]].map(|c: [f32; 2]| (c[0] - p[0]).hypot(c[1] - p[1])).into_iter().fold(1.0, f32::max);
                    let n = ((std::f32::consts::PI * far / gap).ceil() as usize).clamp(8, 180);
                    for i in 0..n {
                        let a = i as f32 / n as f32 * std::f32::consts::PI;
                        let dir = [a.cos(), a.sin()];
                        let Some(l) = clip(p, dir, wf, hf) else { continue };
                        // Around the point itself the lines would run into a blot: they
                        // stop short of it, every other one sooner.
                        let hole = far * if i % 2 == 0 { 0.03 } else { 0.1 };
                        let along = |x: f32, y: f32| (x - p[0]) * dir[0] + (y - p[1]) * dir[1];
                        let (t0, t1) = (along(l[0], l[1]), along(l[2], l[3]));
                        let (t0, t1) = (t0.min(t1), t0.max(t1));
                        for (from, to) in [(t0, t1.min(-hole)), (t0.max(hole), t1)] {
                            if to > from {
                                out.push([p[0] + dir[0] * from, p[1] + dir[1] * from, p[0] + dir[0] * to, p[1] + dir[1] * to]);
                            }
                        }
                    }
                }
            }
            GuideKind::Symmetry => {
                let ways: &[f32] = match self.symmetry {
                    Symmetry::Vertical => &[90.0],
                    Symmetry::Horizontal => &[0.0],
                    Symmetry::Quadrant => &[0.0, 90.0],
                    Symmetry::Radial => &[0.0, 45.0, 90.0, 135.0],
                };
                out.extend(ways.iter().filter_map(|d| clip([cx, cy], [d.to_radians().cos(), d.to_radians().sin()], wf, hf)));
            }
        }
        out
    }
}

/// The part of an endless line (through `p`, along `d`) on the canvas.
fn clip(p: [f32; 2], d: [f32; 2], w: f32, h: f32) -> Option<[f32; 4]> {
    let (mut t0, mut t1) = (f32::MIN, f32::MAX);
    for (p, d, hi) in [(p[0], d[0], w), (p[1], d[1], h)] {
        if d.abs() < 1e-6 {
            if p < 0.0 || p > hi {
                return None;
            }
            continue;
        }
        let (a, b) = ((0.0 - p) / d, (hi - p) / d);
        t0 = t0.max(a.min(b));
        t1 = t1.min(a.max(b));
    }
    (t0 < t1).then(|| [p[0] + d[0] * t0, p[1] + d[1] * t0, p[0] + d[0] * t1, p[1] + d[1] * t1])
}

/// Drawing assist at work on one stroke: once the pen has gone a little way, the stroke
/// keeps to the nearest guide line.
#[derive(Debug, Clone)]
pub struct Assist {
    guides: Guides,
    size: (u32, u32),
    start: Option<[f32; 2]>,
    way: Option<[f32; 2]>,
}

/// How far the pen goes before its direction is known, px.
const DECIDE: f32 = 6.0;

impl Assist {
    /// `None` when the guide doesn't steer strokes.
    pub fn new(g: &Guides, w: u32, h: u32) -> Option<Assist> {
        (g.assist && matches!(g.kind, GuideKind::Grid | GuideKind::Isometric | GuideKind::Perspective)).then(|| Assist { guides: g.clone(), size: (w, h), start: None, way: None })
    }

    /// The point on the guide line (`None` until the way it goes is known).
    pub fn follow(&mut self, p: Point) -> Option<Point> {
        let s = *self.start.get_or_insert([p.x, p.y]);
        if self.way.is_none() && (p.x - s[0]).hypot(p.y - s[1]) >= DECIDE {
            self.way = self.guides.direction(s, [p.x, p.y], self.size.0, self.size.1);
        }
        let d = self.way?;
        let t = (p.x - s[0]) * d[0] + (p.y - s[1]) * d[1];
        Some(Point { x: s[0] + d[0] * t, y: s[1] + d[1] * t, ..p })
    }

    /// A whole stroke steered at once.
    pub fn steer(mut self, pts: &[Point]) -> Vec<Point> {
        let out: Vec<Point> = pts.iter().filter_map(|p| self.follow(*p)).collect();
        match (pts.first(), out.is_empty()) {
            (Some(f), true) => vec![*f],
            (Some(f), false) => std::iter::once(*f).chain(out).collect(),
            _ => out,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symmetry_places_copies_and_guides_steer() {
        let mut g = Guides { kind: GuideKind::Symmetry, ..Default::default() };
        let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-2 && (a.1 - b.1).abs() < 1e-2;
        let go = |g: &Guides| g.copies(200, 100).iter().map(|m| place(m, 90.0, 40.0)).collect::<Vec<_>>();
        assert!(near(go(&g)[1], (110.0, 40.0)), "mirrored left to right: {:?}", go(&g));
        g.symmetry = Symmetry::Horizontal;
        assert!(near(go(&g)[1], (90.0, 60.0)));
        g.symmetry = Symmetry::Radial;
        let all = go(&g);
        assert_eq!(all.len(), 8);
        for (i, a) in all.iter().enumerate() {
            assert!(((a.0 - 100.0).hypot(a.1 - 50.0) - 200f32.sqrt()).abs() < 1e-2);
            assert!(all[..i].iter().filter(|b| near(**b, *a)).count() <= 1, "the point is on a mirror line, so pairs meet");
        }
        g.assist = false;
        assert_eq!(g.copies(200, 100).len(), 1);

        let g = Guides { kind: GuideKind::Grid, ..Default::default() };
        let pts = [(10.0, 10.0), (30.0, 14.0), (80.0, 5.0)].map(|(x, y)| Point { x, y, pressure: 1.0 });
        let s = Assist::new(&g, 200, 100).unwrap().steer(&pts);
        assert!(s.iter().all(|p| p.y == 10.0) && s.last().unwrap().x == 80.0, "level: {s:?}");
        let g = Guides { kind: GuideKind::Perspective, vanishing: vec![[0.5, 0.5]], ..Default::default() };
        let d = g.direction([0.0, 0.0], [20.0, 9.0], 200, 100).unwrap();
        assert!((d[1] / d[0] - 0.5).abs() < 1e-3, "toward the vanishing point: {d:?}");
        for kind in GuideKind::ALL {
            let g = Guides { kind, ..Default::default() };
            let l = g.lines(200, 100);
            assert_eq!(l.is_empty(), kind == GuideKind::Off, "{kind:?}");
            assert!(l.iter().flatten().all(|v| (-0.1..=200.1).contains(v)));
        }
    }
}
