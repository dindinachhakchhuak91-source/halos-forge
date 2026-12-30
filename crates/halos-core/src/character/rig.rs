//! Where a character's bones are, on every page and in space, and what a pose does.
//!
//! Joints seen on several pages place them in space: across on the Front page is x, across
//! on the Side page is depth. Poses turn the bones in space, so an arm shortens as it comes
//! toward you, and what's nearer goes in front. What the pages have that space alone
//! doesn't explain (hand drawings never quite agree) is kept as an offset per page, so a
//! character at rest looks exactly as drawn.
//!
//! x goes right, y down, z toward the viewer. Angles: turning by `yaw` takes the front (z)
//! toward the right (x).

use super::{Bone, Channel, Character, Placed, Role, other_side};
use crate::drawing::Drawing;
use crate::paint::Raster;

type V2 = [f32; 2];
type V3 = [f32; 3];
pub(crate) type M3 = [[f32; 3]; 3];

pub(crate) const UNIT: M3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

fn mul(a: &M3, b: &M3) -> M3 {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

fn turn3(m: &M3, v: V3) -> V3 {
    std::array::from_fn(|i| (0..3).map(|k| m[i][k] * v[k]).sum())
}

/// Around `axis` (unit length), right-handed.
fn around(axis: V3, a: f32) -> M3 {
    let (s, c) = a.sin_cos();
    let [x, y, z] = axis;
    let t = 1.0 - c;
    [[t * x * x + c, t * x * y - s * z, t * x * z + s * y], [t * x * y + s * z, t * y * y + c, t * y * z - s * x], [t * x * z - s * y, t * y * z + s * x, t * z * z + c]]
}

fn yawed(deg: f32) -> M3 {
    around([0.0, 1.0, 0.0], deg.to_radians())
}

pub(crate) fn sub(a: V2, b: V2) -> V2 {
    [a[0] - b[0], a[1] - b[1]]
}

pub(crate) fn add(a: V2, b: V2) -> V2 {
    [a[0] + b[0], a[1] + b[1]]
}

pub(crate) fn mix(a: V2, b: V2, t: f32) -> V2 {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

pub(crate) fn len(v: V2) -> f32 {
    v[0].hypot(v[1])
}

pub(crate) fn rot(v: V2, a: f32) -> V2 {
    let (s, c) = a.sin_cos();
    [v[0] * c - v[1] * s, v[0] * s + v[1] * c]
}

fn sub3(a: V3, b: V3) -> V3 {
    std::array::from_fn(|k| a[k] - b[k])
}

/// `a` in -180..180.
pub fn wrap(a: f32) -> f32 {
    (a + 180.0).rem_euclid(360.0) - 180.0
}

fn wrap_rad(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

pub(crate) fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A side the character is known from: a page, or a page mirrored.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    /// Index of the page among the drawing's frames.
    pub page: usize,
    pub yaw: f32,
    pub pitch: f32,
    pub mirrored: bool,
}

/// The sides of a character: its pages, and their mirror images for the other side.
pub fn sides(c: &Character, d: &Drawing) -> Vec<Shown> {
    let mut v: Vec<Shown> = c.views.iter().filter_map(|v| Some(Shown { page: d.frame_index(v.frame)?, yaw: wrap(v.yaw), pitch: v.pitch, mirrored: false })).collect();
    if c.mirror {
        let extra: Vec<Shown> = v.iter().filter(|s| s.pitch == 0.0 && s.yaw.abs() > 1.0 && s.yaw.abs() < 179.0 && !v.iter().any(|o| o.pitch == 0.0 && (wrap(o.yaw + s.yaw)).abs() < 1.0)).map(|s| Shown { yaw: -s.yaw, mirrored: true, ..*s }).collect();
        v.extend(extra);
    }
    v
}

/// The two entries around `yaw` and how far it is from the first to the second, and how
/// far `yaw` is outside of them all.
pub(crate) fn between(yaws: &[f32], yaw: f32) -> (usize, usize, f32, f32) {
    let yaw = wrap(yaw);
    // Nearest going down and going up around the circle.
    let mut lo = (usize::MAX, f32::MAX);
    let mut hi = (usize::MAX, f32::MAX);
    for (i, y) in yaws.iter().enumerate() {
        let down = (yaw - y).rem_euclid(360.0);
        let up = (y - yaw).rem_euclid(360.0);
        if down < lo.1 {
            lo = (i, down);
        }
        if up < hi.1 {
            hi = (i, up);
        }
    }
    if lo.0 == usize::MAX || lo.0 == hi.0 {
        let i = lo.0.min(yaws.len().saturating_sub(1));
        return (i, i, 0.0, yaws.get(i).map_or(0.0, |y| wrap(yaw - y)));
    }
    let gap = lo.1 + hi.1;
    if gap <= 136.0 {
        return (lo.0, hi.0, lo.1 / gap.max(1e-3), 0.0);
    }
    // Nothing was drawn in between: the nearer one, and the rest is a guess.
    if lo.1 <= hi.1 { (lo.0, lo.0, 0.0, lo.1) } else { (hi.0, hi.0, 0.0, -hi.1) }
}

#[derive(Debug, Clone)]
pub struct RigBone {
    pub parent: Option<usize>,
    pub from3: V3,
    pub to3: V3,
    /// (yaw, from, to) of the sides it was placed on, from the first bone's start.
    seen: Vec<(f32, V2, V2)>,
    /// Bends as a tube, so a turn is a twist along it.
    pub limb: bool,
}

/// The bones of a character at rest.
#[derive(Debug, Clone)]
pub struct Rig {
    pub sides: Vec<Shown>,
    pub bones: Vec<RigBone>,
    /// Canvas position of the first bone's start on each side, on its page.
    pub origin: Vec<V2>,
    /// Each bone's start and end on each side, page px (mirrored sides: on the page as
    /// drawn, of the bone's other-side twin).
    pub on_page: Vec<Vec<(V2, V2)>>,
    /// Where the character stands.
    pub root: V2,
    /// About how tall it is, px.
    pub tall: f32,
}

/// What each channel is at one moment.
#[derive(Debug, Clone, PartialEq)]
pub struct Pose {
    /// Swing, tilt, turn, stretch of each bone.
    pub bones: Vec<[f32; 4]>,
    pub whole: [f32; 12],
}

impl Pose {
    pub fn rest(bones: usize) -> Pose {
        Pose { bones: vec![[0.0; 4]; bones], whole: Channel::WHOLE.map(Channel::rest) }
    }

    pub fn at(c: &Character, t: f32) -> Pose {
        let mut p = Pose::rest(c.bones.len());
        for k in &c.tracks {
            let v = k.value.at(t);
            match k.bone {
                Some(b) => {
                    if let (Some(i), Some(j)) = (c.bone_index(b), Channel::BONE.iter().position(|x| *x == k.channel)) {
                        p.bones[i][j] = v;
                    }
                }
                None => {
                    if let Some(j) = Channel::WHOLE.iter().position(|x| *x == k.channel) {
                        p.whole[j] = v;
                    }
                }
            }
        }
        if c.auto_blink {
            // Every few seconds at 24-30 fps, never quite regular.
            let n = (t / 83.0).floor();
            let at = t - n * 83.0 - 40.0 - (n * 7.31).sin() * 22.0;
            let shut = [0.6f32, 1.0, 1.0, 0.7, 0.3];
            if (0.0..5.0).contains(&at) {
                let j = Channel::Blink as usize - Channel::MoveX as usize;
                p.whole[j] = p.whole[j].max(shut[at as usize] * 100.0);
            }
        }
        p
    }

    pub fn get(&self, c: Channel) -> f32 {
        Channel::WHOLE.iter().position(|x| *x == c).map_or(0.0, |i| self.whole[i])
    }

    pub fn set(&mut self, c: Channel, v: f32) {
        if let Some(i) = Channel::WHOLE.iter().position(|x| *x == c) {
            self.whole[i] = v;
        }
    }
}

/// One bone in a pose, in canvas px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PosedBone {
    pub from: V2,
    pub to: V2,
    /// The way it points on screen, radians.
    pub angle: f32,
    /// The same if it hung from its parent as drawn.
    pub straight: f32,
    /// Length on screen over the length drawn on the side it shows.
    pub ratio: f32,
    /// The side it shows, degrees.
    pub yaw: f32,
    pub pitch: f32,
    /// Toward the viewer, px, at its middle.
    pub depth: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Posed {
    pub bones: Vec<PosedBone>,
    pub size: f32,
}

impl Rig {
    pub fn new(c: &Character, d: &Drawing, w: u32, h: u32) -> Rig {
        let sides = sides(c, d);
        let pages: Vec<Vec<Option<Placed>>> = (0..d.frames.len()).map(|i| placed(c, d, i, w, h)).collect();
        let twin: Vec<usize> = c.bones.iter().enumerate().map(|(i, b)| other_side(&b.name).and_then(|n| c.bones.iter().position(|o| o.name.eq_ignore_ascii_case(&n))).unwrap_or(i)).collect();
        let raw = |s: &Shown, b: usize| pages[s.page][if s.mirrored { twin[b] } else { b }];
        // The first bone holds everything together: known on every side.
        let middle = ([w as f32 / 2.0, h as f32 * 0.6], [w as f32 / 2.0, h as f32 * 0.4]);
        let some_root = pages.iter().find_map(|p| p.first().copied().flatten()).map_or(middle, |p| (p.from, p.to));
        let origin: Vec<V2> = sides.iter().map(|s| raw(s, 0).map_or(some_root.0, |p| p.from)).collect();
        let mut bones = Vec::with_capacity(c.bones.len());
        for (i, b) in c.bones.iter().enumerate() {
            let seen: Vec<(f32, V2, V2)> = sides
                .iter()
                .enumerate()
                .filter(|(_, s)| s.pitch == 0.0)
                .filter_map(|(k, s)| {
                    let p = raw(s, i).or_else(|| (i == 0).then_some(Placed { frame: b.id, from: some_root.0, to: some_root.1, by_hand: false }))?;
                    let m = if s.mirrored { -1.0 } else { 1.0 };
                    let rel = |q: V2| [(q[0] - origin[k][0]) * m, q[1] - origin[k][1]];
                    Some((s.yaw, rel(p.from), rel(p.to)))
                })
                .collect();
            let parent = b.parent.and_then(|p| c.bone_index(p));
            let limb = c.parts.iter().any(|p| p.role == Role::Limb && p.bones.contains(&b.id)) || d.layers.iter().any(|l| !c.parts.iter().any(|p| p.layer == l.id) && c.guess_part(l).role == Role::Limb && c.guess_part(l).bones.contains(&b.id));
            let (from3, to3) = if seen.is_empty() {
                // Placed nowhere: a short one at the end of its parent.
                let p: Option<&RigBone> = parent.map(|p: usize| &bones[p]);
                let a = p.map_or([0.0; 3], |p| p.to3);
                (a, [a[0], a[1] - h as f32 * 0.05, a[2]])
            } else {
                (in_space(seen.iter().map(|s| (s.0, s.1))), in_space(seen.iter().map(|s| (s.0, s.2))))
            };
            bones.push(RigBone { parent, from3, to3, seen, limb });
        }
        let root = c.views.iter().position(|v| v.yaw == 0.0 && v.pitch == 0.0).and_then(|i| origin.get(i)).or(origin.first()).copied().unwrap_or(some_root.0);
        let mut rig = Rig { sides, bones, origin, on_page: Vec::new(), root, tall: h as f32 };
        let on_page: Vec<Vec<(V2, V2)>> = (0..rig.bones.len())
            .map(|b| {
                rig.sides
                    .iter()
                    .enumerate()
                    .map(|(k, s)| {
                        let exact = raw(s, b).map(|p| (p.from, p.to));
                        exact.unwrap_or_else(|| {
                            let (f, t) = rig.drawn(b, s.yaw);
                            let m = if s.mirrored { -1.0 } else { 1.0 };
                            let o = rig.origin[k];
                            ([o[0] + f[0] * m, o[1] + f[1]], [o[0] + t[0] * m, o[1] + t[1]])
                        })
                    })
                    .collect()
            })
            .collect();
        rig.on_page = on_page;
        let ys = rig.bones.iter().flat_map(|b| [b.from3[1], b.to3[1]]);
        let (lo, hi) = ys.fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)));
        rig.tall = (hi - lo).max(20.0);
        rig
    }

    /// Start and end of bone `b` at rest seen from `yaw`, from the first bone's start.
    pub fn drawn(&self, b: usize, yaw: f32) -> (V2, V2) {
        let k = &self.bones[b];
        let m = yawed(yaw);
        let flat = |p: V3, m: &M3| {
            let q = turn3(m, p);
            [q[0], q[1]]
        };
        let (mut f, mut t) = (flat(k.from3, &m), flat(k.to3, &m));
        if !k.seen.is_empty() {
            let yaws: Vec<f32> = k.seen.iter().map(|s| s.0).collect();
            let (i, j, u, _) = between(&yaws, yaw);
            let off = |i: usize| {
                let s = &k.seen[i];
                let m = yawed(s.0);
                (sub(s.1, flat(k.from3, &m)), sub(s.2, flat(k.to3, &m)))
            };
            let (a, c) = (off(i), off(j));
            f = add(f, mix(a.0, c.0, u));
            t = add(t, mix(a.1, c.1, u));
        }
        (f, t)
    }

    /// Where every bone goes in `pose`.
    pub fn pose(&self, c: &Character, pose: &Pose) -> Posed {
        let first = self.posed(c, pose);
        if !c.bones.iter().any(|b| b.planted) {
            return first;
        }
        // Planted ends stay where they'd be with the body unmoved: bend the legs to reach.
        let mut still = pose.clone();
        still.set(Channel::MoveX, 0.0);
        still.set(Channel::MoveY, 0.0);
        let turn = pose.bones[0][2];
        still.bones[0] = [0.0, 0.0, turn, 0.0];
        let ground = self.posed(c, &still);
        let mut p = pose.clone();
        for (i, b) in c.bones.iter().enumerate().filter(|(_, b)| b.planted) {
            // The ankle, for a foot at the end of a leg; else the bone's own end.
            let (reach, goal) = match self.bones[i].parent.filter(|p| self.bones[*p].limb && self.bones[*p].parent.is_some_and(|g| self.bones[g].limb)) {
                Some(up) => (up, ground.bones[i].from),
                None => (i, ground.bones[i].to),
            };
            let _ = b;
            for (b, ch, v) in self.reach(c, &p, reach, goal, 2) {
                p.bones[b][ch] = v;
            }
        }
        self.posed(c, &p)
    }

    fn posed(&self, c: &Character, pose: &Pose) -> Posed {
        let size = pose.get(Channel::Size) / 100.0;
        let mut out: Vec<PosedBone> = Vec::with_capacity(self.bones.len());
        // Per bone: how it's turned; the same without the twists of limbs; their sum; the
        // start in space; how far it rolled on screen.
        struct Now {
            r: M3,
            q: M3,
            twist: f32,
            base: f32,
            from3: V3,
            roll: f32,
            stretch: f32,
        }
        let mut now: Vec<Now> = Vec::with_capacity(self.bones.len());
        for (i, k) in self.bones.iter().enumerate() {
            let [mut swing, tilt, turn, stretch] = pose.bones.get(i).copied().unwrap_or_default();
            if let Some(l) = c.bones.get(i).and_then(|b| b.limit) {
                swing = swing.clamp(l[0].min(l[1]), l[1].max(l[0]));
            }
            let d3 = sub3(k.to3, k.from3);
            let n = (d3[0] * d3[0] + d3[1] * d3[1] + d3[2] * d3[2]).sqrt().max(1e-3);
            let mut axis = d3.map(|v| v / n);
            if axis[1] < -0.05 {
                axis = axis.map(|v| -v);
            }
            if !k.limb || axis[1] > 0.93 {
                axis = [0.0, 1.0, 0.0];
            }
            // Forward is forward whether the bone points up or down.
            let tilt = if d3[1] < 0.0 { -tilt } else { tilt };
            let bend = mul(&around([0.0, 0.0, 1.0], swing.to_radians()), &around([1.0, 0.0, 0.0], tilt.to_radians()));
            let spin = around(axis, turn.to_radians());
            let up = k.parent.map(|p| &now[p]);
            let (pr, pq) = up.map_or((UNIT, UNIT), |u| (u.r, u.q));
            let r = mul(&mul(&pr, &bend), &spin);
            let q0 = mul(&pq, &bend);
            let (q, twist) = if k.limb { (q0, up.map_or(0.0, |u| u.twist) + turn) } else { (mul(&q0, &spin), 0.0) };
            // The viewer as the bone sees them. Looking right along it says nothing about
            // its side: then it shows its parent's.
            let v = [q[2][0], q[2][1], q[2][2]];
            let sure = smooth(0.2, 0.55, v[0].hypot(v[2]));
            let seen = (-v[0]).atan2(v[2]).to_degrees();
            let above = up.map_or(turn, |u| u.base + if k.limb { 0.0 } else { turn });
            let base = above + wrap(seen - above) * sure;
            let yaw = base + twist;
            let pitch = v[1].clamp(-1.0, 1.0).asin().to_degrees();

            let (rest_from, rest_to) = self.drawn(i, yaw);
            let flat3 = turn3(&yawed(yaw), d3);
            let rest_dir = sub(rest_to, rest_from);
            let p3 = turn3(&r, d3);
            // Offsets of the drawing from space roll along with the bone.
            let own = [p3[0], p3[1]];
            let guess = up.map_or(0.0, |u| u.roll) + swing.to_radians();
            let roll0 = if len(own) > n * 0.2 && len([flat3[0], flat3[1]]) > n * 0.2 { wrap_rad(own[1].atan2(own[0]) - flat3[1].atan2(flat3[0])) } else { guess };
            let dir = add(own, rot(sub(rest_dir, [flat3[0], flat3[1]]), roll0));
            let rest_len = len(rest_dir).max(1.0);
            let long = 1.0 + stretch / 100.0;
            let mut ratio = (len(dir) / rest_len).clamp(0.12, 1.6);
            // A hand or a foot is as thick as it's long.
            if k.limb && !self.bones.iter().any(|o| o.parent == Some(i)) {
                ratio = 1.0 - (1.0 - ratio) * 0.5;
            }
            let ratio = ratio * long;
            let angle = if len(dir) > rest_len * 0.08 { dir[1].atan2(dir[0]) } else { rest_dir[1].atan2(rest_dir[0]) + guess };
            let roll = wrap_rad(angle - rest_dir[1].atan2(rest_dir[0]));

            let (from, from3) = match k.parent {
                None => ([self.root[0] + pose.get(Channel::MoveX), self.root[1] + pose.get(Channel::MoveY)], [0.0; 3]),
                Some(p) => {
                    let (u, pb) = (&now[p], &out[p]);
                    let o3 = sub3(k.from3, self.bones[p].from3);
                    let o = turn3(&u.r, o3);
                    let flat = turn3(&yawed(pb.yaw), o3);
                    let drawn = sub(self.drawn(i, pb.yaw).0, self.drawn(p, pb.yaw).0);
                    let mut by = add([o[0], o[1]], rot(sub(drawn, [flat[0], flat[1]]), u.roll));
                    if u.stretch != 1.0 {
                        // What sits along the parent moves out as it gets longer.
                        let a = [pb.angle.cos(), pb.angle.sin()];
                        let along = (by[0] * a[0] + by[1] * a[1]) * (u.stretch - 1.0);
                        by = add(by, [a[0] * along, a[1] * along]);
                    }
                    (add(pb.from, [by[0] * size, by[1] * size]), std::array::from_fn(|k| u.from3[k] + o[k]))
                }
            };
            let straight = match k.parent {
                None => angle,
                Some(p) => {
                    let (a, b) = (self.drawn(p, out[p].yaw), self.drawn(i, out[p].yaw));
                    let (a, b) = (sub(a.1, a.0), sub(b.1, b.0));
                    out[p].angle + wrap_rad(b[1].atan2(b[0]) - a[1].atan2(a[0]))
                }
            };
            let l = rest_len * ratio * size;
            out.push(PosedBone { from, to: add(from, [angle.cos() * l, angle.sin() * l]), angle, straight, ratio, yaw, pitch, depth: from3[2] + p3[2] * 0.5 });
            now.push(Now { r, q, twist, base, from3, roll, stretch: long });
        }
        Posed { bones: out, size }
    }

    /// Changes to bone `b` and up to `chain - 1` limb bones above it that bring its end to
    /// `goal`: (bone, 0 swing / 1 tilt, new value).
    pub fn reach(&self, c: &Character, pose: &Pose, b: usize, goal: V2, chain: usize) -> Vec<(usize, usize, f32)> {
        let mut who = vec![b];
        while who.len() < chain
            && let Some(p) = self.bones[*who.last().unwrap()].parent
            && self.bones[p].limb
        {
            who.push(p);
        }
        let mut p = pose.clone();
        let one = who.len() == 1;
        // How far off: for one bone the direction is what counts, for more the place.
        let miss = |p: &Pose| -> V2 {
            let q = self.posed(c, p).bones[b];
            if one {
                let want = sub(goal, q.from);
                let l = len(sub(q.to, q.from)).max(1.0);
                return [wrap_rad(want[1].atan2(want[0]) - q.angle) * l, 0.0];
            }
            sub(goal, q.to)
        };
        for _ in 0..24 {
            let e = miss(&p);
            if len(e) < 0.3 {
                break;
            }
            // Damped least squares; tilting only as far as swinging can't do it.
            let knobs: Vec<(usize, usize, f32)> = who.iter().flat_map(|w| [(*w, 0, 1.0), (*w, 1, 0.35)]).collect();
            let j: Vec<V2> = knobs
                .iter()
                .map(|(w, ch, _)| {
                    let mut q = p.clone();
                    q.bones[*w][*ch] += 0.5;
                    let g = miss(&q);
                    [(e[0] - g[0]) / 0.5, (e[1] - g[1]) / 0.5]
                })
                .collect();
            let (mut a, mut bb, mut d) = (0.0, 0.0, 0.0);
            for (g, k) in j.iter().zip(&knobs) {
                let w = k.2 * k.2;
                a += g[0] * g[0] * w;
                bb += g[0] * g[1] * w;
                d += g[1] * g[1] * w;
            }
            let damp = 0.02 * (a + d) + 1e-3;
            (a, d) = (a + damp, d + damp);
            let det = a * d - bb * bb;
            if det.abs() < 1e-9 {
                break;
            }
            let y = [(d * e[0] - bb * e[1]) / det, (a * e[1] - bb * e[0]) / det];
            for (g, (w, ch, k)) in j.iter().zip(&knobs) {
                let step = (g[0] * y[0] + g[1] * y[1]) * k * k;
                let v = &mut p.bones[*w][*ch];
                *v += step.clamp(-25.0, 25.0);
                if *ch == 0
                    && let Some(l) = c.bones[*w].limit
                {
                    *v = v.clamp(l[0].min(l[1]), l[1].max(l[0]));
                }
            }
        }
        who.iter().flat_map(|w| [(*w, 0, p.bones[*w][0]), (*w, 1, p.bones[*w][1])]).collect()
    }
}

/// The point in space that looks most like where it is on each side: (yaw, place).
fn in_space(seen: impl Iterator<Item = (f32, V2)>) -> V3 {
    let (mut cc, mut cs, mut ss, mut xc, mut xs, mut y, mut n) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for (yaw, p) in seen {
        let (s, c) = yaw.to_radians().sin_cos();
        cc += c * c;
        cs += c * s;
        ss += s * s;
        xc += p[0] * c;
        xs += p[0] * s;
        y += p[1];
        n += 1.0;
    }
    // Pulled a little to the middle, for what one side alone can't tell.
    let (a, d) = (cc + 1e-3, ss + 1e-3);
    let det = a * d - cs * cs;
    [(xc * d - xs * cs) / det, y / n.max(1.0), (xs * a - xc * cs) / det]
}

/// Points with paint, thinned out.
fn dots(r: &Raster) -> Vec<V2> {
    let t = crate::paint::TILE;
    let mut v = Vec::new();
    for ((tx, ty), tile) in r.tiles() {
        for y in (1..t).step_by(3) {
            for x in (1..t).step_by(3) {
                if tile.px()[((y * t + x) * 4 + 3) as usize] > 100 {
                    v.push([(tx * t + x) as f32, (ty * t + y) as f32]);
                }
            }
        }
    }
    v
}

/// Where bones are on page `i`: as placed by hand, else worked out from the drawing.
/// `None` for bones that page doesn't show.
pub fn placed(c: &Character, d: &Drawing, i: usize, w: u32, h: u32) -> Vec<Option<Placed>> {
    let Some(f) = d.frames.get(i) else { return vec![None; c.bones.len()] };
    let mut art: std::collections::HashMap<&str, Vec<V2>> = Default::default();
    let mut dots_of = |name: &str| -> Option<(&str, bool)> {
        let l = d.layers.iter().find(|l| l.name.trim().eq_ignore_ascii_case(name))?;
        let v = art.entry(l.name.as_str()).or_insert_with(|| f.looks(l.id, w, h).map(|r| dots(&r)).unwrap_or_default());
        (v.len() > 8).then_some((l.name.as_str(), c.part(l).role == Role::Limb))
    };
    let how: Vec<Option<(&str, bool, f32, f32)>> = c
        .bones
        .iter()
        .map(|b| {
            let t = c.kind.bones().iter().find(|t| t.0.eq_ignore_ascii_case(&b.name));
            // Drawn on a layer of its own, or a stretch of a longer part.
            dots_of(&b.name).filter(|_| t.is_none_or(|t| !t.2.eq_ignore_ascii_case(&b.name))).map(|(n, l)| if l { (n, l, 0.0, 1.0) } else { (n, l, 0.96, 0.0) }).or_else(|| t.and_then(|t| dots_of(t.2).map(|(n, l)| (n, l, t.3, t.4))))
        })
        .collect();
    let mut out: Vec<Option<Placed>> = Vec::with_capacity(c.bones.len());
    for (k, b) in c.bones.iter().enumerate() {
        if let Some(p) = b.on(f.id).filter(|p| p.by_hand) {
            out.push(Some(*p));
            continue;
        }
        let up = b.parent.and_then(|p| c.bone_index(p));
        let guess = how[k].and_then(|(name, limb, from, to)| {
            let v = &art[name];
            if !limb {
                let (y0, y1) = v.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[1]), b.max(p[1])));
                let at = |u: f32| {
                    let y = y0 + (y1 - y0) * u;
                    let row = v.iter().filter(|p| (p[1] - y).abs() < (y1 - y0) * 0.04 + 2.0);
                    let (lo, hi) = row.fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[0]), b.max(p[0])));
                    let all = v.iter().map(|p| p[0]).sum::<f32>() / v.len() as f32;
                    [if lo <= hi && (0.2..0.8).contains(&u) { (lo + hi) / 2.0 } else { all }, y]
                };
                return Some((at(from), at(to)));
            }
            // The end nearest to what it hangs from is where a limb starts.
            let top = up.and_then(|p| out[p]);
            let anchor = top.map(|p: Placed| if c.bones[k].name.contains("Thigh") || c.bones[k].name.contains("Back") { p.from } else { p.to });
            let far = |q: V2| v.iter().copied().max_by(|a, b| len(sub(*a, q)).total_cmp(&len(sub(*b, q)))).unwrap_or(q);
            let one = far(v[0]);
            let two = far(one);
            let start = if from > 0.0 {
                // Further down the same part: from where its first bone began.
                let first = c.bones.iter().position(|o| how[c.bone_index(o.id).unwrap()].is_some_and(|h| h.0 == name && h.2 == 0.0));
                let a = first.and_then(|f| out.get(f).copied().flatten()).map_or(one, |p| p.from);
                if len(sub(one, a)) < len(sub(two, a)) { one } else { two }
            } else {
                match anchor {
                    Some(a) if len(sub(one, a)) > len(sub(two, a)) => two,
                    Some(_) => one,
                    None if one[1] > two[1] => two,
                    None => one,
                }
            };
            let long = len(sub(far(start), start)).max(1.0);
            let at = |u: f32| {
                let r = u.clamp(0.07, 0.96) * long;
                let (mut s, mut n) = ([0.0; 2], 0.0);
                for p in v.iter().filter(|p| (len(sub(**p, start)) - r).abs() < long * 0.03 + 2.0) {
                    s = add(s, *p);
                    n += 1.0;
                }
                if n > 0.0 { [s[0] / n, s[1] / n] } else { start }
            };
            Some((at(from), at(to)))
        });
        let p = guess.map(|(from, to)| {
            // A smooth joint is one point.
            let from = match up.and_then(|u| out[u]) {
                Some(u) if b.smooth && how[k].is_some_and(|h| h.1) && up.is_some_and(|u| how[u].is_some_and(|h| h.1)) && len(sub(u.to, from)) < len(sub(to, from)).max(30.0) * 0.6 => u.to,
                _ => from,
            };
            Placed { frame: f.id, from, to, by_hand: false }
        });
        out.push(p.or_else(|| b.on(f.id).copied()));
    }
    out
}

/// Puts the start or the end of a bone somewhere on a page, along with the other bones'
/// ends that are at the same joint.
pub fn move_joint(c: &mut Character, now: &[Option<Placed>], frame: crate::Id, bone: usize, end: bool, to: V2) {
    let Some(p) = now.get(bone).copied().flatten() else { return };
    let was = if end { p.to } else { p.from };
    for (i, q) in now.iter().enumerate() {
        let Some(mut q) = *q else { continue };
        let family = i == bone || c.bones[i].parent == Some(c.bones[bone].id) || c.bones[bone].parent == Some(c.bones[i].id) || (c.bones[i].parent == c.bones[bone].parent && !end);
        if !family {
            continue;
        }
        let (a, b) = (len(sub(q.from, was)) < 1.5 && (i != bone || !end), len(sub(q.to, was)) < 1.5 && (i != bone || end));
        if a {
            q.from = to;
        }
        if b {
            q.to = to;
        }
        if a || b {
            c.bones[i].place(Placed { frame, by_hand: true, ..q });
        }
    }
}

/// Bones placed nowhere yet, for a note to the user.
pub fn unplaced<'a>(c: &'a Character, r: &Rig) -> Vec<&'a Bone> {
    c.bones.iter().zip(&r.bones).filter(|(_, r)| r.seen.is_empty()).map(|(b, _)| b).collect()
}
