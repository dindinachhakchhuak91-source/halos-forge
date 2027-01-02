//! Keyframeable values.
//!
//! A [`Param`] is either a constant (`keys` empty) or animated by keyframes. Keyframe
//! times are frames relative to the clip's start, so moving a clip moves its animation.

use serde::{Deserialize, Serialize};

use crate::time::Frame;

/// How a value travels from one keyframe to the next.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum Ease {
    Linear,
    #[default]
    EaseInOut,
    /// Jump to the next value when its keyframe is reached.
    Hold,
    /// A custom curve: cubic bezier from (0,0) to (1,1) with handles (x1,y1) and (x2,y2)
    /// (time across, progress up), as drawn in the graph editor. y may leave 0..1 to
    /// overshoot.
    Bezier([f32; 4]),
    /// A custom curve with extra anchors (added in the graph editor).
    Curve(Curve),
}

/// Most anchors a curve can have between its ends.
pub const CURVE_POINTS: usize = 8;

/// A chain of cubic beziers from (0,0) to (1,1) through `n` anchors, each stretch with
/// its own two handles, all in (time, progress) units. Fixed-size so keyframes stay
/// `Copy`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    pub n: u8,
    pub points: [[f32; 2]; CURVE_POINTS],
    /// Stretch i (from node i to node i+1): handles [x1, y1, x2, y2].
    pub handles: [[f32; 4]; CURVE_POINTS + 1],
}

impl Curve {
    pub fn from_handles(h: [f32; 4]) -> Self {
        let mut handles = [[0.0; 4]; CURVE_POINTS + 1];
        handles[0] = h;
        Curve { n: 0, points: [[0.0; 2]; CURVE_POINTS], handles }
    }

    /// The ends and anchors in order: (0,0), anchors..., (1,1).
    pub fn nodes(&self) -> Vec<[f32; 2]> {
        let mut v = vec![[0.0, 0.0]];
        v.extend_from_slice(&self.points[..self.n as usize]);
        v.push([1.0, 1.0]);
        v
    }

    /// The stretch containing time `u` and the bezier parameter there.
    fn locate(&self, u: f32) -> (usize, f32) {
        let nodes = self.nodes();
        let i = (0..nodes.len() - 1).find(|&i| u <= nodes[i + 1][0]).unwrap_or(nodes.len() - 2);
        let (a, b, h) = (nodes[i], nodes[i + 1], self.handles[i]);
        let (x1, x2) = (h[0].clamp(a[0], b[0]), h[2].clamp(a[0], b[0]));
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        for _ in 0..24 {
            let mid = (lo + hi) / 2.0;
            if cubic(mid, a[0], x1, x2, b[0]) < u { lo = mid } else { hi = mid }
        }
        (i, (lo + hi) / 2.0)
    }

    pub fn apply(&self, u: f32) -> f32 {
        let (i, t) = self.locate(u);
        let nodes = self.nodes();
        let h = self.handles[i];
        cubic(t, nodes[i][1], h[1], h[3], nodes[i + 1][1])
    }

    /// Adds an anchor on the curve at time `u` without changing its shape. Returns the
    /// new anchor's index, or `None` when full or too close to another anchor.
    pub fn insert(&mut self, u: f32) -> Option<usize> {
        if self.n as usize >= CURVE_POINTS {
            return None;
        }
        let nodes = self.nodes();
        if nodes.iter().any(|q| (q[0] - u).abs() < 0.02) {
            return None;
        }
        let (i, t) = self.locate(u);
        let (a, b, h) = (nodes[i], nodes[i + 1], self.handles[i]);
        // De Casteljau split.
        let lerp = |p: [f32; 2], q: [f32; 2]| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
        let (p1, p2) = ([h[0], h[1]], [h[2], h[3]]);
        let (q0, q1, q2) = (lerp(a, p1), lerp(p1, p2), lerp(p2, b));
        let (r0, r1) = (lerp(q0, q1), lerp(q1, q2));
        let s = lerp(r0, r1);
        let n = self.n as usize;
        self.points.copy_within(i..n, i + 1);
        self.points[i] = s;
        self.handles.copy_within(i..=n, i + 1);
        self.handles[i] = [q0[0], q0[1], r0[0], r0[1]];
        self.handles[i + 1] = [r1[0], r1[1], q2[0], q2[1]];
        self.n += 1;
        Some(i)
    }

    /// Removes anchor `k`, joining its two stretches.
    pub fn remove(&mut self, k: usize) {
        let n = self.n as usize;
        if k >= n {
            return;
        }
        self.handles[k] = [self.handles[k][0], self.handles[k][1], self.handles[k + 1][2], self.handles[k + 1][3]];
        self.handles.copy_within(k + 2..=n, k + 1);
        self.points.copy_within(k + 1..n, k);
        self.n -= 1;
    }

    /// A smooth curve passing through extra anchors at (time, progress) points, e.g.
    /// overshooting to 1.14 and settling for a bounce. `None` with too many points or
    /// points closer than 0.02 apart.
    pub fn through(points: &[[f32; 2]]) -> Option<Curve> {
        let mut c = Ease::EaseInOut.curve();
        for &[t, p] in points {
            let k = c.insert(t.clamp(0.01, 0.99))?;
            let dy = p - c.points[k][1];
            c.points[k][1] = p;
            c.handles[k][3] += dy;
            c.handles[k + 1][1] += dy;
        }
        Some(c)
    }

    /// As an `Ease`: a plain bezier when there are no anchors.
    pub fn to_ease(self) -> Ease {
        if self.n == 0 { Ease::Bezier(self.handles[0]) } else { Ease::Curve(self) }
    }
}

fn cubic(t: f32, p0: f32, p1: f32, p2: f32, p3: f32) -> f32 {
    let m = 1.0 - t;
    m * m * m * p0 + 3.0 * m * m * t * p1 + 3.0 * m * t * t * p2 + t * t * t * p3
}

impl Ease {
    pub const EASE_IN: Ease = Ease::Bezier([0.42, 0.0, 1.0, 1.0]);
    pub const EASE_OUT: Ease = Ease::Bezier([0.0, 0.0, 0.58, 1.0]);
    /// Goes a little past the end, then settles back.
    pub const OVERSHOOT: Ease = Ease::Bezier([0.34, 1.56, 0.64, 1.0]);

    /// Overshoots, swings back under, and settles: a springy bounce.
    pub fn bounce() -> Ease {
        Curve::through(&[[0.42, 1.14], [0.6, 0.95], [0.78, 1.02]]).map_or(Ease::OVERSHOOT, Curve::to_ease)
    }

    /// The named curves offered in the Graph tab and to AI agents.
    pub fn presets() -> [(&'static str, Ease); 7] {
        [("Linear", Ease::Linear), ("Ease in-out", Ease::EaseInOut), ("Ease in", Ease::EASE_IN), ("Ease out", Ease::EASE_OUT), ("Overshoot", Ease::OVERSHOOT), ("Bounce", Ease::bounce()), ("Hold", Ease::Hold)]
    }

    /// Progress (0 at the first keyframe, 1 at the next) at time fraction `u`.
    pub fn apply(self, u: f32) -> f32 {
        let u = u.clamp(0.0, 1.0);
        match self {
            Ease::Linear => u,
            Ease::EaseInOut => u * u * (3.0 - 2.0 * u),
            Ease::Hold => 0.0,
            Ease::Bezier(h) => bezier_y_at_x(h, u),
            Ease::Curve(c) => c.apply(u),
        }
    }

    /// The curve's handles (Hold has none: it's drawn as a step).
    pub fn handles(self) -> [f32; 4] {
        match self {
            Ease::Linear => [1.0 / 3.0, 1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0],
            // Smoothstep is exactly this cubic.
            Ease::EaseInOut => [1.0 / 3.0, 0.0, 2.0 / 3.0, 1.0],
            Ease::Hold => [1.0 / 3.0, 0.0, 2.0 / 3.0, 0.0],
            Ease::Bezier(h) => h,
            Ease::Curve(c) => c.handles[0],
        }
    }

    /// As an editable curve (Hold becomes its step-like handles).
    pub fn curve(self) -> Curve {
        match self {
            Ease::Curve(c) => c,
            e => Curve::from_handles(e.handles()),
        }
    }
}

/// y of the cubic bezier (0,0),(x1,y1),(x2,y2),(1,1) where its x is `x`.
fn bezier_y_at_x(h: [f32; 4], x: f32) -> f32 {
    let [x1, y1, x2, y2] = [h[0].clamp(0.0, 1.0), h[1], h[2].clamp(0.0, 1.0), h[3]];
    let b = |t: f32, p1: f32, p2: f32| {
        let m = 1.0 - t;
        3.0 * m * m * t * p1 + 3.0 * m * t * t * p2 + t * t * t
    };
    // x(t) is monotonic when x1, x2 are in 0..1: bisect for t.
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if b(mid, x1, x2) < x { lo = mid } else { hi = mid }
    }
    b((lo + hi) / 2.0, y1, y2)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Keyframe {
    pub at: Frame,
    pub value: f32,
    #[serde(default)]
    pub ease: Ease,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Param {
    /// Used when there are no keyframes.
    pub value: f32,
    /// Sorted by `at`. Empty means "not animated".
    #[serde(default)]
    pub keys: Vec<Keyframe>,
}

impl Param {
    pub fn new(value: f32) -> Self {
        Param { value, keys: Vec::new() }
    }

    pub fn is_animated(&self) -> bool {
        !self.keys.is_empty()
    }

    /// Value at a (possibly fractional) time relative to the clip start.
    pub fn at(&self, t: f32) -> f32 {
        let k = &self.keys;
        match k.len() {
            0 => self.value,
            1 => k[0].value,
            _ => {
                if t <= k[0].at as f32 {
                    return k[0].value;
                }
                if t >= k[k.len() - 1].at as f32 {
                    return k[k.len() - 1].value;
                }
                let i = k.partition_point(|key| key.at as f32 <= t) - 1;
                let (a, b) = (k[i], k[i + 1]);
                let span = (b.at - a.at).max(1) as f32;
                let u = ((t - a.at as f32) / span).clamp(0.0, 1.0);
                a.value + (b.value - a.value) * a.ease.apply(u)
            }
        }
    }

    pub fn key_index(&self, at: Frame) -> Option<usize> {
        self.keys.iter().position(|k| k.at == at)
    }

    /// Sets the value as seen at `at`: updates/creates a keyframe when animated,
    /// otherwise changes the constant.
    pub fn set_at(&mut self, at: Frame, value: f32) {
        if !self.is_animated() {
            self.value = value;
            return;
        }
        match self.key_index(at) {
            Some(i) => self.keys[i].value = value,
            None => {
                let i = self.keys.partition_point(|k| k.at < at);
                let ease = self.keys.get(i.saturating_sub(1)).map(|k| k.ease).unwrap_or_default();
                self.keys.insert(i, Keyframe { at, value, ease });
            }
        }
    }

    /// Stopwatch: turn animation on (first keyframe at `at`) or off (keep the current value).
    pub fn toggle_animation(&mut self, at: Frame) {
        if self.is_animated() {
            self.value = self.at(at as f32);
            self.keys.clear();
        } else {
            self.keys.push(Keyframe { at, value: self.value, ease: Ease::default() });
        }
    }

    /// Adds a keyframe at `at` with the current value there, or removes the one already there.
    pub fn toggle_key(&mut self, at: Frame) {
        match self.key_index(at) {
            Some(i) => {
                let v = self.keys[i].value;
                self.keys.remove(i);
                if self.keys.is_empty() {
                    self.value = v;
                }
            }
            None => {
                let v = self.at(at as f32);
                let i = self.keys.partition_point(|k| k.at < at);
                self.keys.insert(i, Keyframe { at, value: v, ease: Ease::default() });
            }
        }
    }

    /// Moves keyframes by `delta` frames (used when a clip's start is trimmed or split).
    pub fn shift(&mut self, delta: Frame) {
        for k in &mut self.keys {
            k.at += delta;
        }
    }

    /// Moves the keyframe at `from`, with its value and curve, to `to`, in the place of one
    /// that is there. False if there is none at `from`.
    pub fn move_key(&mut self, from: Frame, to: Frame) -> bool {
        let Some(i) = self.key_index(from) else { return false };
        let k = self.keys.remove(i);
        self.keys.retain(|k| k.at != to);
        self.keys.insert(self.keys.partition_point(|k| k.at < to), Keyframe { at: to, ..k });
        true
    }

    pub fn prev_key(&self, at: Frame) -> Option<Frame> {
        self.keys.iter().rev().find(|k| k.at < at).map(|k| k.at)
    }

    pub fn next_key(&self, at: Frame) -> Option<Frame> {
        self.keys.iter().find(|k| k.at > at).map(|k| k.at)
    }
}

impl From<f32> for Param {
    fn from(v: f32) -> Self {
        Param::new(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_and_keyed() {
        let mut p = Param::new(5.0);
        assert_eq!(p.at(100.0), 5.0);
        p.toggle_animation(0);
        p.set_at(10, 15.0);
        assert_eq!(p.at(-3.0), 5.0);
        assert_eq!(p.at(20.0), 15.0);
        let mid = p.at(5.0);
        assert!((mid - 10.0).abs() < 1e-4, "ease in-out is symmetric at the midpoint: {mid}");
        p.keys[0].ease = Ease::Linear;
        assert!((p.at(2.5) - 7.5).abs() < 1e-4);
        p.keys[0].ease = Ease::Hold;
        assert_eq!(p.at(9.0), 5.0);
        // Presets drawn as curves give the same values.
        for e in [Ease::Linear, Ease::EaseInOut] {
            for i in 0..=10 {
                let u = i as f32 / 10.0;
                assert!((Ease::Bezier(e.handles()).apply(u) - e.apply(u)).abs() < 1e-3, "{e:?} at {u}");
            }
        }
        // Adding an anchor keeps the shape; removing it gives the stretch back.
        let mut c = Ease::EaseInOut.curve();
        assert_eq!(c.insert(0.3), Some(0));
        assert_eq!(c.insert(0.7), Some(1));
        for i in 0..=20 {
            let u = i as f32 / 20.0;
            assert!((c.apply(u) - Ease::EaseInOut.apply(u)).abs() < 2e-3, "at {u}");
        }
        c.points[0][1] = 0.8; // drag an anchor up
        assert!((c.apply(0.3) - 0.8).abs() < 1e-3);
        c.remove(0);
        c.remove(0);
        assert_eq!(c.to_ease(), Ease::Bezier(c.handles[0]));
        assert_eq!(c.n, 0);
        // Ease in starts slow, ease out starts fast.
        assert!(Ease::EASE_IN.apply(0.25) < 0.25 && Ease::EASE_OUT.apply(0.25) > 0.25);
    }

    #[test]
    fn toggles() {
        let mut p = Param::new(1.0);
        p.toggle_key(4);
        assert!(p.is_animated());
        p.toggle_key(4);
        assert!(!p.is_animated());
        assert_eq!(p.value, 1.0);
        p.toggle_animation(0);
        p.set_at(10, 3.0);
        p.toggle_animation(5);
        assert!(!p.is_animated());
        assert!((p.value - 2.0).abs() < 1e-4);
    }
}
