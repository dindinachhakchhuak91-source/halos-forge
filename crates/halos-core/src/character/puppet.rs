//! Bends a character's drawings to a pose and paints them.
//!
//! Every part becomes a grid on every side it's drawn from: rows across its bones, each from
//! one edge of the drawing to the other. For a side nobody drew, the grids of the nearest
//! drawn sides are mixed and both drawings are laid over the result, so outlines meet
//! outlines and one side melts into the next.
//!
//! **Joints.** An arm is one tube. Each row has its own side: next to the elbow a forearm
//! shows the side its upper arm does, and the turn builds up toward the wrist, every row
//! made from the drawn sides nearest to it. The middle line goes around the joint in a
//! curve, both halves have the same width where they meet, and where each half is a layer of
//! its own the closed end of the drawing is replaced with clean sleeve, so no line crosses
//! the elbow.
//!
//! The same code paints the app's canvas, exports and AI snapshots.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use rayon::prelude::*;

use super::rig::{Pose, Posed, PosedBone, Rig, add, between, len, mix, rot, smooth, sub, wrap};
use super::{Channel, Character, Role, side_of};
use crate::compose::{LayerBlend, Sheet, merge};
use crate::drawing::Drawing;
use crate::paint::{Flat, Raster};
use crate::{Id, Sequence};

type V2 = [f32; 2];

/// Rows along each bone, and across the parts with none.
const ROWS: usize = 20;
/// Rows of what sticks out past the ends of the bones.
const ENDS: usize = 5;
const COLS: usize = 13;
/// Clear space around a drawing, px, so its edge stays soft.
const PAD: f32 = 1.5;
/// How far around a bone's start the next one still turns with it (0..1 of its length).
const TWIST: f32 = 0.6;

fn dot(a: V2, b: V2) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

fn unit(v: V2) -> V2 {
    let l = len(v);
    if l < 1e-4 { [0.0, 1.0] } else { [v[0] / l, v[1] / l] }
}

/// Across a line going along `t`: right for one going down... always the same hand.
fn across(t: V2) -> V2 {
    [t[1], -t[0]]
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// A part's drawing on one page.
struct Art {
    /// Itself, half and a quarter of the size.
    tex: [Flat; 3],
    /// Alpha is where the white of an eye is.
    white: Option<[Flat; 3]>,
    /// Its main colors: the line and the fill.
    line: [f32; 3],
    /// Box of the paint.
    rect: [f32; 4],
}

/// One side of a part: its drawing with a grid on it. In *side space*: page px, x negated
/// when the page is used mirrored.
struct Skin {
    art: Arc<Art>,
    flip: f32,
    /// Grid points, `COLS` per row.
    pts: Vec<V2>,
    /// Edges of each row from its middle.
    edge: Vec<[f32; 2]>,
    /// How thick the line around it is, px.
    rim: f32,
    /// How far it reaches past the first and the last bone, in bone lengths.
    past: [f32; 2],
    /// Where the clean part begins behind a joint's closed end.
    clean: [f32; 2],
    /// Colors in the middle, just after the start and just before the end.
    ink: [[f32; 3]; 2],
    /// Where the part's bone starts (rigid parts are placed from here).
    base: V2,
    /// Middle and half size of the drawing, from `base`.
    mid: V2,
    half: V2,
}

struct PuppetPart {
    layer: usize,
    id: Id,
    side: Option<super::Side>,
    role: Role,
    bones: Vec<usize>,
    /// Bends along bones, row by row. Otherwise it moves as a whole.
    chain: bool,
    skins: Vec<Option<Skin>>,
    opacity: f32,
    blend: LayerBlend,
    loose: f32,
    /// Lies around the head (hair, a hat): goes around with it.
    round: bool,
    /// (side, over or under).
    order: Vec<(usize, i8)>,
    /// Joined smoothly to the part before the start / after the end.
    joined: [bool; 2],
}

/// A character ready to be posed and painted.
pub struct Puppet {
    pub rig: Rig,
    parts: Vec<PuppetPart>,
    art: HashMap<(Id, Id), (u64, Arc<Art>)>,
    sig: u64,
    size: (u32, u32),
    /// Half the size of the head (or what the face is on), per bone and side, from the
    /// bone's start: middle, half size.
    balls: HashMap<usize, Vec<Option<(V2, V2)>>>,
}

/// A drawn side's share in what's seen.
#[derive(Clone, Copy, Debug)]
struct Share {
    side: usize,
    /// Of the shape, and of the paint.
    shape: f32,
    paint: f32,
    /// Degrees from that side to what's seen.
    off: f32,
}

/// What to paint: triangles of a part.
struct Sheetlet {
    /// Canvas px.
    pts: Vec<V2>,
    /// Rows × [`COLS`].
    rows: usize,
    /// Per side used: the drawing, and per point where in it and how much of it.
    layers: Vec<(Arc<Art>, Vec<V2>, Vec<f32>)>,
    opacity: f32,
    blend: LayerBlend,
    /// Kept inside the white of the eye in this one (an iris).
    inside: Option<usize>,
    /// The mouth when it's opened further than its drawing.
    hole: Option<([f32; 3], [f32; 3])>,
    bounds: [f32; 4],
}

impl Puppet {
    pub fn new(s: &Sequence) -> Option<Puppet> {
        let c = s.drawing.character.as_deref()?;
        let mut p = Puppet { rig: Rig { sides: vec![], bones: vec![], origin: vec![], on_page: vec![], root: [0.0; 2], tall: 1.0 }, parts: vec![], art: HashMap::new(), sig: 0, size: (0, 0), balls: HashMap::new() };
        p.build(c, &s.drawing, s.width, s.height);
        p.sig = signature(s);
        Some(p)
    }

    /// Follows changes of the drawings and the bones. Returns whether there were any.
    pub fn update(&mut self, s: &Sequence) -> bool {
        let sig = signature(s);
        if sig == self.sig {
            return false;
        }
        if let Some(c) = s.drawing.character.as_deref() {
            self.build(c, &s.drawing, s.width, s.height);
        }
        self.sig = sig;
        true
    }

    /// Changes whenever what it paints for the same pose does.
    pub fn signature(&self) -> u64 {
        self.sig
    }

    fn build(&mut self, c: &Character, d: &Drawing, w: u32, h: u32) {
        self.size = (w, h);
        self.rig = Rig::new(c, d, w, h);
        // What each part is, bottom first. Clipped layers are part of the one below them,
        // except an iris on an eye.
        let info: Vec<(usize, super::Part)> = d.layers.iter().enumerate().rev().map(|(i, l)| (i, c.part(l))).collect();
        let own = |i: usize| -> bool {
            let l = &d.layers[i];
            l.adjust.is_none() && (!l.clip || d.clip_base(l.id).is_none() || c.part(l).role == Role::Iris)
        };
        let twin = |i: usize| super::other_side(&d.layers[i].name).and_then(|n| d.layers.iter().position(|l| l.name.trim().eq_ignore_ascii_case(&n))).unwrap_or(i);

        // The drawings, made again only where they changed.
        let used: Vec<usize> = (0..d.layers.len()).filter(|i| own(*i)).collect();
        let jobs: Vec<(usize, usize, u64)> = d.frames.iter().enumerate().filter(|(_, f)| c.view_of(f.id).is_some()).flat_map(|(p, f)| used.iter().map(move |i| (p, f, *i))).map(|(p, f, i)| (p, i, art_sig(d, f, i, c.part(&d.layers[i]).role))).collect();
        let old = std::mem::take(&mut self.art);
        self.art = jobs
            .into_par_iter()
            .filter_map(|(p, i, sig)| {
                let key = (d.frames[p].id, d.layers[i].id);
                if let Some(a) = old.get(&key).filter(|a| a.0 == sig) {
                    return Some((key, a.clone()));
                }
                Some((key, (sig, Arc::new(bake(d, p, i, c, w, h)?))))
            })
            .collect();

        let visible = |i: usize| d.shows(d.layers[i].id);
        let mut parts: Vec<PuppetPart> = Vec::new();
        for (i, p) in info.iter().filter(|(i, _)| own(*i) && visible(*i)) {
            let l = &d.layers[*i];
            let mut bones: Vec<usize> = p.bones.iter().filter_map(|b| c.bone_index(*b)).collect();
            if bones.is_empty() {
                bones.push(0);
            }
            let chain = p.role == Role::Limb || bones.len() > 1;
            // What it joins: the bone before its first one and the one after its last.
            let first = &c.bones[bones[0]];
            let limb = |b: usize| self.rig.bones[b].limb;
            let before = p.role == Role::Limb && first.smooth && self.rig.bones[bones[0]].parent.is_some_and(limb);
            let last = *bones.last().unwrap();
            let after = p.role == Role::Limb && self.next_bone(c, last).is_some();
            let order = self.rig.sides.iter().enumerate().filter_map(|(k, s)| p.order.iter().find(|o| o.0 == d.frames[s.page].id).map(|o| (k, o.1))).collect();
            let art = &self.art;
            let rig = &self.rig;
            let mut part = PuppetPart { layer: *i, id: l.id, side: side_of(&l.name), role: p.role, bones, chain, skins: Vec::new(), opacity: l.opacity / 100.0, blend: l.blend, loose: p.loose / 100.0, round: false, order, joined: [before, after] };
            // What the face is on, for what goes around it.
            let b = part.bones[0];
            let ball = (!chain && p.role == Role::Solid && info.iter().any(|(_, q)| q.role.is_face() && q.bones.first() == Some(&c.bones[b].id)))
                .then(|| d.layers.iter().position(|o| o.name.trim().eq_ignore_ascii_case(&c.bones[b].name) && o.id != l.id && c.part(o).role == Role::Solid))
                .flatten();
            part.round = ball.is_some();
            part.skins = (0..rig.sides.len())
                .into_par_iter()
                .map(|k| {
                    let s = rig.sides[k];
                    let from = if s.mirrored { twin(*i) } else { *i };
                    let a = art.get(&(d.frames[s.page].id, d.layers[from].id))?.1.clone();
                    let under = ball.and_then(|b| art.get(&(d.frames[s.page].id, d.layers[b].id))).map(|a| a.1.clone());
                    Some(self.skin(c, &part, k, a, under.as_deref()))
                })
                .collect();
            if part.skins.iter().any(Option::is_some) {
                parts.push(part);
            }
        }
        // A sleeve and a glove stay themselves: only what has one color is made one.
        let mut parted: Vec<(usize, usize)> = Vec::new();
        for (a, p) in parts.iter().enumerate().filter(|(_, p)| p.joined[0]) {
            let up = self.rig.bones[p.bones[0]].parent.unwrap();
            let Some(b) = parts.iter().position(|q| q.role == Role::Limb && q.bones.last() == Some(&up)) else {
                parted.push((a, usize::MAX));
                continue;
            };
            let same = (0..self.rig.sides.len()).filter_map(|k| Some((parts[b].skins[k].as_ref()?.ink[1], p.skins[k].as_ref()?.ink[0]))).all(|(x, y)| (0..3).map(|k| (x[k] - y[k]).powi(2)).sum::<f32>().sqrt() < 70.0);
            if !same {
                parted.push((a, b));
            }
        }
        let kept: Vec<usize> = parts.iter().enumerate().filter(|(a, p)| p.joined[0] && !parted.iter().any(|x| x.0 == *a)).map(|(_, p)| self.rig.bones[p.bones[0]].parent.unwrap()).collect();
        for (a, _) in &parted {
            parts[*a].joined[0] = false;
        }
        for p in &mut parts {
            p.joined[1] &= kept.contains(p.bones.last().unwrap());
        }
        let redo: Vec<(usize, Vec<Option<Skin>>)> = parts
            .par_iter()
            .enumerate()
            .filter(|(_, p)| p.chain)
            .map(|(i, p)| (i, p.skins.par_iter().enumerate().map(|(k, s)| s.as_ref().map(|s| self.skin(c, p, k, s.art.clone(), None))).collect()))
            .collect();
        for (i, s) in redo {
            parts[i].skins = s;
        }

        // What faces are on.
        self.balls.clear();
        for b in parts.iter().filter(|p| p.role.is_face()).map(|p| p.bones[0]) {
            if self.balls.contains_key(&b) {
                continue;
            }
            let on = parts.iter().filter(|p| p.role == Role::Solid && p.bones.contains(&b)).max_by(|x, y| {
                let area = |p: &PuppetPart| p.skins.iter().flatten().map(|s| s.half[0] * s.half[1]).fold(0.0, f32::max);
                // The head itself rather than its hair.
                let named = |p: &PuppetPart| d.layers[p.layer].name.eq_ignore_ascii_case(&c.bones[b].name);
                named(x).cmp(&named(y)).then(area(x).total_cmp(&area(y)))
            });
            let v = (0..self.rig.sides.len()).map(|k| on.and_then(|p| p.skins[k].as_ref()).map(|s| (s.mid, s.half))).collect();
            self.balls.insert(b, v);
        }
        self.parts = parts;
    }

    /// The bone that goes on where `b` ends, smoothly.
    fn next_bone(&self, c: &Character, b: usize) -> Option<usize> {
        (0..c.bones.len()).find(|i| self.rig.bones[*i].parent == Some(b) && self.rig.bones[*i].limb && c.bones[*i].smooth)
    }

    /// The middle line of a chain: its joints, and one more on each side where it goes on.
    fn line(&self, c: &Character, p: &PuppetPart, at: &dyn Fn(usize) -> (V2, V2)) -> Line {
        let first = p.bones[0];
        let last = *p.bones.last().unwrap();
        let mut nodes: Vec<V2> = p.bones.iter().map(|b| at(*b).0).collect();
        let next = (p.role == Role::Limb).then(|| self.next_bone(c, last)).flatten();
        nodes.push(next.map_or(at(last).1, |n| at(n).0));
        let before = (p.role == Role::Limb && c.bones[first].smooth).then(|| self.rig.bones[first].parent.filter(|b| self.rig.bones[*b].limb)).flatten().map(|b| at(b).0);
        let after = next.map(|n| at(n).1);
        let soft = |b: usize| c.bones[b].softness / 100.0;
        let mut round: Vec<f32> = p.bones.iter().map(|b| soft(*b)).collect();
        round.push(next.map_or(0.0, soft));
        Line { nodes, before, after, round }
    }

    /// Lays the grid on a drawing.
    fn skin(&self, c: &Character, p: &PuppetPart, side: usize, art: Arc<Art>, under: Option<&Art>) -> Skin {
        let s = &self.rig.sides[side];
        let flip = if s.mirrored { -1.0 } else { 1.0 };
        let at = |b: usize| {
            let (f, t) = self.rig.on_page[b][side];
            ([f[0] * flip, f[1]], [t[0] * flip, t[1]])
        };
        let base = at(p.bones[0]).0;
        let [x0, y0, x1, y1] = art.rect;
        let (l, r) = if flip < 0.0 { (-x1, -x0) } else { (x0, x1) };
        let mid = [(l + r) / 2.0 - base[0], (y0 + y1) / 2.0 - base[1]];
        let half = [(r - l) / 2.0, (y1 - y0) / 2.0];
        let ink_at = |q: V2| art.tex[0].get((q[0] * flip).floor() as i32, q[1].floor() as i32);
        let below = |q: V2| under.map_or(0.0, |u| u.tex[0].sample(q[0] * flip, q[1])[3]);
        let paint = |q: V2| ink_at(q)[3] > 10 || below(q) > 10.0;
        let soft = |q: V2| art.tex[0].sample(q[0] * flip, q[1])[3].max(below(q));
        let mut skin = Skin { flip, pts: Vec::new(), edge: Vec::new(), rim: 0.0, past: [0.0; 2], clean: [0.0; 2], ink: [[0.0; 3]; 2], base, mid, half, art: art.clone() };

        // How far in the outline goes: until the color changes.
        let line_at = |m: V2, n: V2, e: [f32; 2]| -> Option<f32> {
            let wide = e[1] - e[0];
            let q = |u: f32| ink_at(add(m, [n[0] * u, n[1] * u]));
            let first = q(e[0] + 2.0);
            if first[3] < 200 || wide < 8.0 {
                return None;
            }
            (2..(wide * 0.3) as i32).map(|u| u as f32).find(|u| { let c = q(e[0] + u); (0..3).map(|k| (c[k] as f32 - first[k] as f32).powi(2)).sum::<f32>() > 1600.0 })
        };
        let rim_of = |v: Vec<f32>, wide: f32| {
            let mut v = v;
            v.sort_by(f32::total_cmp);
            v.get(v.len() / 2).map_or(wide * 0.08, |r| r + 1.5)
        };

        if !p.chain {
            // Down the box, or across it for an eye (its lids close top to bottom).
            let eye = p.role == Role::Eye;
            let (a, b, t) = if eye { ([l, (y0 + y1) / 2.0], [r, (y0 + y1) / 2.0], [1.0, 0.0]) } else { ([(l + r) / 2.0, y0], [(l + r) / 2.0, y1], [0.0, 1.0]) };
            // Lids run left to right: across them is down.
            let n = if eye { [0.0, 1.0] } else { across(t) };
            let reach = if eye { half[1] } else if let Some(u) = under { half[0] + (u.rect[2] - u.rect[0]) } else { half[0] } + 2.0;
            let rows = ROWS * 2;
            let mut e: Vec<[f32; 2]> = (0..rows).map(|i| edges(mix(a, b, (i as f32 + 0.5) / rows as f32), n, reach, f32::MAX, &paint, &soft)).collect();
            if eye {
                for _ in 0..2 {
                    let o = e.clone();
                    for i in 1..e.len() - 1 {
                        e[i] = std::array::from_fn(|k| (o[i - 1][k] + 2.0 * o[i][k] + o[i + 1][k]) / 4.0);
                    }
                }
            } else {
                calm(&mut e);
            }
            let mut pts = vec![(sub(a, [t[0] * PAD, t[1] * PAD]), e[0])];
            pts.extend((0..=rows).map(|i| {
                let (p, q) = (e[i.saturating_sub(1)], e[i.min(rows - 1)]);
                (mix(a, b, i as f32 / rows as f32), if eye { [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0] } else { [p[0].min(q[0]), p[1].max(q[1])] })
            }));
            pts.push((add(b, [t[0] * PAD, t[1] * PAD]), e[rows - 1]));
            let rim = if eye { self.rim(&art, half[1]) } else { rim_of(pts.iter().filter_map(|(m, e)| line_at(*m, n, *e)).collect(), half[0] * 2.0) };
            skin.rim = rim;
            for (m, e) in pts {
                skin.edge.push(e);
                let inner = rim.min((e[1] - e[0]) * 0.35);
                skin.pts.extend(columns(e, inner).map(|u| add(m, [n[0] * u, n[1] * u])));
            }
            return skin;
        }

        let line = self.line(c, p, &at);
        let n = p.bones.len();
        let lens: Vec<f32> = line.nodes.windows(2).map(|w| len(sub(w[1], w[0])).max(1.0)).collect();
        // How far the drawing reaches past the ends.
        let (d0, d1) = (unit(sub(line.nodes[1], line.nodes[0])), unit(sub(line.nodes[n], line.nodes[n - 1])));
        let corners = [[l, y0], [r, y0], [l, y1], [r, y1]];
        let far = |from: V2, d: V2| corners.iter().map(|q| dot(sub(*q, from), d)).fold(0.0, f32::max);
        let width = half[0].max(half[1]) * 2.0 + 4.0;
        let gap = if n > 1 && p.role == Role::Limb { lens.iter().copied().fold(f32::MAX, f32::min) * 0.12 + 3.0 } else { f32::MAX };
        let any = |m: V2, t: V2| {
            let e = edges(m, across(t), width, gap, &paint, &soft);
            e[1] > e[0]
        };
        let reach = |from: V2, d: V2, max: f32| {
            let step = (max / 60.0).max(1.0);
            let mut s = max;
            while s > 0.0 && !any(add(from, [d[0] * s, d[1] * s]), d) {
                s -= step;
            }
            (s + step).max(0.0)
        };
        let lim = |v: f32, l: f32| if p.role == Role::Limb && n > 1 { v.min(l * 0.8) } else { v };
        skin.past = [reach(line.nodes[0], [-d0[0], -d0[1]], lim(far(line.nodes[0], [-d0[0], -d0[1]]), lens[0])) / lens[0], reach(line.nodes[n], d1, lim(far(line.nodes[n], d1), lens[n - 1])) / lens[n - 1]];
        // Colors down the middle, from each end inward.
        for end in 0..2 {
            let color = |u: f32| {
                let (b, s) = if end == 0 { (0, u) } else { (n - 1, 1.0 - u) };
                let (m, t) = line.at(b, s);
                let nn = across(t);
                let e = edges(m, nn, width, gap, &paint, &soft);
                let mut c = [0.0f32; 4];
                for k in 0..7 {
                    let v = lerp(e[0], e[1], 0.26 + 0.08 * k as f32);
                    let q = ink_at(add(m, [nn[0] * v, nn[1] * v]));
                    (0..4).for_each(|i| c[i] += q[i] as f32);
                }
                let a = c[3].max(1.0) / 255.0;
                ([c[0] / a, c[1] / a, c[2] / a], c[3] / 7.0, e[1] - e[0])
            };
            let (want, _, wide) = color(0.38);
            skin.ink[end] = want;
            let mut clean = 0.0;
            let mut u = 0.36;
            while u >= 0.0 {
                let (c, a, w) = color(u);
                let off = (0..3).map(|k| (c[k] - want[k]).powi(2)).sum::<f32>().sqrt();
                if off > 45.0 || a < 200.0 || w < wide * 0.72 {
                    clean = (u + 0.05).min(0.36);
                    break;
                }
                u -= 0.02;
            }
            skin.clean[end] = clean;
        }
        // Where on the drawing each row is.
        let at_row: Vec<(usize, f32)> = rows_of(n, p.joined).into_iter().map(|r| r.on_page(&skin, n, p.joined, lens[0], lens[n - 1])).collect();
        let mut mids: Vec<(V2, V2)> = at_row.iter().map(|(b, s)| line.at(*b, *s)).collect();
        let mut e: Vec<[f32; 2]> = mids.iter().map(|(m, t)| edges(*m, across(*t), width, gap, &paint, &soft)).collect();
        // Rows on the clear edge take their neighbor's width.
        let wide: Vec<usize> = (0..e.len()).filter(|i| e[*i][1] > e[*i][0]).collect();
        for i in 0..e.len() {
            if e[i][1] <= e[i][0]
                && let Some(k) = wide.iter().min_by_key(|k| k.abs_diff(i))
            {
                e[i] = e[*k];
            }
        }
        calm(&mut e);
        skin.rim = rim_of(mids.iter().zip(&e).filter_map(|((m, t), e)| line_at(*m, across(*t), *e)).collect(), half[0].min(half[1]) * 2.0);
        let rim = skin.rim;
        for (m, e) in mids.iter_mut().zip(&e) {
            let nn = across(m.1);
            skin.edge.push(*e);
            skin.pts.extend(columns(*e, rim.min((e[1] - e[0]) * 0.35)).map(|u| add(m.0, [nn[0] * u, nn[1] * u])));
        }
        line.crease(&mut skin.pts, &at_row, &|_| 1.0);
        skin
    }

    /// How thick the lash line of an eye is.
    fn rim(&self, art: &Art, half: f32) -> f32 {
        let Some(w) = &art.white else { return half * 0.2 };
        let [x0, y0, x1, y1] = art.rect;
        let mut v: Vec<f32> = Vec::new();
        for i in 1..8 {
            let x = lerp(x0, x1, i as f32 / 8.0) as i32;
            let top = (y0 as i32..y1 as i32).find(|y| art.tex[0].get(x, *y)[3] > 60);
            let white = (y0 as i32..y1 as i32).find(|y| w[0].get(x, *y)[3] > 128);
            if let (Some(a), Some(b)) = (top, white) {
                v.push((b - a) as f32);
            }
        }
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(half * 0.2).clamp(1.0, half * 0.7) - 0.5
    }

    /// Whose drawings show a part from (`yaw`, `pitch`), and how much of each.
    fn shares(&self, has: &dyn Fn(usize) -> bool, yaw: f32, pitch: f32) -> Vec<Share> {
        let flat: Vec<usize> = (0..self.rig.sides.len()).filter(|k| self.rig.sides[*k].pitch == 0.0 && has(*k)).collect();
        let mut out: Vec<Share> = Vec::with_capacity(3);
        let off = |k: usize| wrap(yaw - self.rig.sides[k].yaw);
        if !flat.is_empty() {
            let yaws: Vec<f32> = flat.iter().map(|k| self.rig.sides[*k].yaw).collect();
            let (a, b, t, away) = between(&yaws, yaw);
            if a != b {
                let paint = smooth(0.455, 0.545, t);
                out.push(Share { side: flat[a], shape: 1.0 - t, paint: 1.0 - paint, off: off(flat[a]) });
                out.push(Share { side: flat[b], shape: t, paint, off: off(flat[b]) });
            } else {
                out.push(Share { side: flat[a], shape: 1.0, paint: 1.0, off: off(flat[a]) });
                // Halfway across a gap nobody drew, the next side takes over softly.
                let next = flat.iter().copied().filter(|k| *k != flat[a] && off(*k) * away <= 0.0).min_by(|x, y| off(*x).abs().total_cmp(&off(*y).abs()));
                if let Some(n) = next {
                    let t = 0.5 * smooth(20.0, 0.0, off(n).abs() - away.abs());
                    if t > 0.0 {
                        (out[0].shape, out[0].paint) = (1.0 - t, 1.0 - t);
                        out.push(Share { side: n, shape: t, paint: t, off: off(n) });
                    }
                }
            }
        }
        // Pages looking up or down.
        let tilted = (0..self.rig.sides.len()).filter(|k| self.rig.sides[*k].pitch * pitch > 0.0 && has(*k)).min_by(|a, b| off(*a).abs().total_cmp(&off(*b).abs()));
        if let Some(k) = tilted {
            let t = (pitch / self.rig.sides[k].pitch).clamp(0.0, 1.0) * smooth(70.0, 20.0, off(k).abs());
            let p = smooth(0.455, 0.545, t);
            for s in &mut out {
                s.shape *= 1.0 - t;
                s.paint *= 1.0 - p;
            }
            if t > 0.0 || out.is_empty() {
                let one = out.is_empty();
                out.push(Share { side: k, shape: if one { 1.0 } else { t }, paint: if one { 1.0 } else { p }, off: off(k) });
            }
        }
        out.retain(|s| s.shape > 1e-3 || s.paint > 1e-3);
        out
    }

    /// Degrees from (`yaw`) to the nearest side that's drawn: past about 45 it's a guess.
    pub fn guess(&self, yaw: f32) -> f32 {
        let yaws: Vec<f32> = self.rig.sides.iter().filter(|s| s.pitch == 0.0).map(|s| s.yaw).collect();
        between(&yaws, yaw).3.abs()
    }

    /// Where the bones are at `t`.
    pub fn posed(&self, c: &Character, t: f32) -> Posed {
        self.rig.pose(c, &Pose::at(c, t))
    }

    /// How far each loose part trails behind at `t`, radians.
    fn sway(&self, c: &Character, t: f32) -> HashMap<Id, f32> {
        let mut out = HashMap::new();
        if !self.parts.iter().any(|p| p.loose > 0.0) || !c.tracks.iter().any(|k| k.value.is_animated()) || t <= 0.0 {
            return out;
        }
        // A pendulum hung from the bone: what it was doing in the last half second.
        let back = 14.min(t.ceil() as i32);
        let past: Vec<Posed> = (0..=back).map(|i| self.posed(c, (t - i as f32).max(0.0))).collect();
        for p in self.parts.iter().filter(|p| p.loose > 0.0) {
            let b = p.bones[0];
            let b = if p.role == Role::Limb { self.rig.bones[b].parent.unwrap_or(b) } else { b };
            let mut s = 0.0;
            for i in 0..back as usize {
                let (n, o) = (&past[i].bones[b], &past[i + 1].bones[b]);
                let turned = wrap((n.angle - o.angle).to_degrees()).to_radians();
                let moved = (n.to[0] - o.to[0]) / self.rig.tall * 3.0 + wrap(n.yaw - o.yaw) / 180.0;
                let k = i as f32;
                s += (moved - turned) * (-k / 5.0).exp() * (k * 0.45).cos();
            }
            out.insert(p.id, (s * p.loose * 1.6).clamp(-0.9, 0.9));
        }
        out
    }

    /// Paints it at `t`: `out_w`×`out_h` premultiplied RGBA8. `view` is how many output px
    /// one canvas px is, and where the canvas's corner goes.
    pub fn paint_at(&self, c: &Character, t: f32, out: (u32, u32), view: [f32; 3]) -> Vec<u8> {
        let t = held(c, t);
        self.paint(c, &Pose::at(c, t), &self.sway(c, t), out, view)
    }

    /// Paints it in `pose`.
    pub fn paint_pose(&self, c: &Character, pose: &Pose, out: (u32, u32), view: [f32; 3]) -> Vec<u8> {
        self.paint(c, pose, &HashMap::new(), out, view)
    }

    fn paint(&self, c: &Character, pose: &Pose, sway: &HashMap<Id, f32>, (w, h): (u32, u32), view: [f32; 3]) -> Vec<u8> {
        let posed = self.rig.pose(c, pose);
        let sheets = self.sheets(c, pose, &posed, sway);
        raster(&sheets, w as usize, h as usize, view, posed.size)
    }

    /// Every part in place, bottom first.
    fn sheets(&self, c: &Character, pose: &Pose, posed: &Posed, sway: &HashMap<Id, f32>) -> Vec<Sheetlet> {
        // Limbs first from the body out: what's joined takes its width from the one before.
        let mut todo: Vec<usize> = (0..self.parts.len()).collect();
        todo.sort_by_key(|i| (!self.parts[*i].chain, self.parts[*i].bones[0]));
        let mut ends: HashMap<usize, [f32; 2]> = HashMap::new();
        let mut made: Vec<(usize, Sheetlet)> = Vec::with_capacity(todo.len());
        let shape = pose.get(Channel::Mouth).round() as usize;
        // The drawn mouth to show for a shape: its own drawing, or the plain one bent.
        let mouth = |i: usize| {
            let Some(m) = self.parts[i].role.mouth_shape() else { return Some(0) };
            let drawn = self.parts.iter().any(|p| shape > 0 && p.role.mouth_shape() == Some(shape));
            let on = if drawn { m == shape } else { m == 0 };
            on.then_some(if drawn { 0 } else { shape })
        };
        for i in todo {
            let p = &self.parts[i];
            let Some(fake) = mouth(i) else { continue };
            let s = sway.get(&p.id).copied().unwrap_or(0.0);
            let sheet = if p.chain { self.chain(c, p, posed, s, &mut ends) } else { self.whole(p, pose, posed, s, fake) };
            if let Some(s) = sheet {
                made.push((i, s));
            }
        }
        made.sort_by_key(|(i, _)| (self.rank(&self.parts[*i], posed), *i));
        // An iris stays in its eye.
        for k in 0..made.len() {
            let p = &self.parts[made[k].0];
            if p.role == Role::Iris {
                let eye = (0..made.len()).filter(|j| {
                    let e = &self.parts[made[*j].0];
                    e.role == Role::Eye && (e.side == p.side || p.side.is_none() || e.side.is_none())
                });
                let near = |j: &usize| {
                    let (a, b) = (made[*j].1.bounds, made[k].1.bounds);
                    len([a[0] + a[2] - b[0] - b[2], a[1] + a[3] - b[1] - b[3]])
                };
                made[k].1.inside = eye.min_by(|a, b| near(a).total_cmp(&near(b)));
                // No eye there: nothing to look out of.
                if made[k].1.inside.is_none() && self.parts.iter().any(|e| e.role == Role::Eye && e.side == p.side) {
                    made[k].1.opacity = 0.0;
                }
            }
        }
        made.into_iter().map(|m| m.1).collect()
    }

    /// What goes over what: -1 behind everything, 0 in the order of the layers, 1 in front.
    fn rank(&self, p: &PuppetPart, posed: &Posed) -> i32 {
        let yaw = posed.bones[p.bones[0]].yaw;
        let nearest = (0..self.rig.sides.len()).min_by(|a, b| wrap(yaw - self.rig.sides[*a].yaw).abs().total_cmp(&wrap(yaw - self.rig.sides[*b].yaw).abs()));
        if let Some(o) = p.order.iter().find(|o| Some(o.0) == nearest) {
            return o.1 as i32 * 4;
        }
        if p.role == Role::Behind {
            return if wrap(yaw).abs() > 108.0 { 2 } else { 0 };
        }
        if p.role != Role::Limb {
            return 0;
        }
        // An arm goes in front or behind as one.
        let mut top = p.bones[0];
        while let Some(b) = self.rig.bones[top].parent.filter(|b| self.rig.bones[*b].limb) {
            top = b;
        }
        let body = self.rig.bones[top].parent.map_or(0.0, |b| posed.bones[b].depth);
        let (mut sum, mut n, mut k) = (0.0, 0.0, 1.0);
        let mut b = Some(top);
        while let Some(i) = b {
            sum += (posed.bones[i].depth - body) * k;
            n += k;
            k += 0.7;
            b = (0..self.rig.bones.len()).find(|j| self.rig.bones[*j].parent == Some(i) && self.rig.bones[*j].limb);
        }
        let d = sum / n / self.rig.tall;
        if d > 0.035 {
            1
        } else if d < -0.035 {
            -1
        } else {
            0
        }
    }

    /// A part that bends along its bones.
    fn chain(&self, c: &Character, p: &PuppetPart, posed: &Posed, sway: f32, ends: &mut HashMap<usize, [f32; 2]>) -> Option<Sheetlet> {
        let has = |k: usize| p.skins[k].is_some();
        let line = self.line(c, p, &|b| (posed.bones[b].from, posed.bones[b].to));
        let n = p.bones.len();
        let up = self.rig.bones[p.bones[0]].parent.filter(|b| p.role == Role::Limb && self.rig.bones[*b].limb && c.bones[p.bones[0]].smooth);
        // The side each row shows: the turn builds up from the joint.
        let own = |j: usize| posed.bones[p.bones[j]].yaw;
        let yaw = |j: usize, s: f32| {
            let from = if j > 0 { own(j - 1) } else { up.map_or(own(0), |u| posed.bones[u].yaw) };
            from + wrap(own(j) - from) * smooth(0.0, TWIST, s)
        };
        let rows = rows_of(n, p.joined);
        let lens: Vec<f32> = line.nodes.windows(2).map(|w| len(sub(w[1], w[0])).max(0.5)).collect();
        let mut pts = Vec::with_capacity(rows.len() * COLS);
        let mut at_row = Vec::with_capacity(rows.len());
        let mut mix_of: Vec<Vec<Share>> = Vec::with_capacity(rows.len());
        let limb = p.role == Role::Limb;
        let start = ends.get(&up.unwrap_or(usize::MAX)).copied().filter(|_| p.joined[0]);
        let mut first: Option<[f32; 2]> = None;
        for (i, r) in rows.iter().enumerate() {
            let (j, s) = r.bone(n);
            let shares = self.shares(&has, yaw(j, s.clamp(0.0, 1.0)), 0.0);
            if shares.is_empty() {
                return None;
            }
            let of = |f: &dyn Fn(&Skin) -> f32| shares.iter().map(|x| f(p.skins[x.side].as_ref().unwrap()) * x.shape).sum::<f32>();
            let past = [of(&|s| s.past[0]), of(&|s| s.past[1])];
            let place = r.in_pose(n, past, p.joined, lens[0], lens[n - 1], [posed.bones[p.bones[0]].ratio, posed.bones[p.bones[n - 1]].ratio], posed.size);
            let (m, t) = line.at(place.0, place.1);
            let nn = across(t);
            let mut e = [of(&|s| s.edge[i][0]), of(&|s| s.edge[i][1])];
            // As wide as what it joins, where it joins it.
            if let Some(w) = start {
                let own = *first.get_or_insert(e);
                let k = 1.0 - smooth(0.0, 0.5, if j == 0 { place.1 } else { 1.0 });
                for x in 0..2 {
                    let r = if own[x].abs() > 0.5 { (w[x] / own[x]).clamp(0.5, 2.0) } else { 1.0 };
                    e[x] *= lerp(1.0, r, k);
                }
            }
            if j == n - 1 && (0.0..=1.0).contains(&s) {
                ends.insert(p.bones[n - 1], e);
            }
            let f = i as f32 / rows.len() as f32;
            let pivot = line.nodes[0];
            let rim = of(&|s| s.rim);
            for u in columns(e, rim.min((e[1] - e[0]) * 0.35)) {
                let q = add(m, [nn[0] * u * posed.size, nn[1] * u * posed.size]);
                pts.push(if sway != 0.0 && limb { add(pivot, rot(sub(q, pivot), sway * f)) } else { q });
            }
            at_row.push(place);
            mix_of.push(shares);
        }
        if sway == 0.0 {
            // Coming toward the viewer it lies over the other half instead.
            let flat = |j: usize| p.bones.get(j).map_or(1.0, |b| posed.bones[*b].ratio);
            line.crease(&mut pts, &at_row, &|i| smooth(0.55, 0.85, flat(i).min(if i > 0 { flat(i - 1) } else { 1.0 })));
        }
        Some(self.sheet(p, pts, rows.len(), &|i| mix_of[i].clone(), None))
    }

    /// A part that keeps its shape: the head, and what's on it.
    fn whole(&self, p: &PuppetPart, pose: &Pose, posed: &Posed, sway: f32, fake: usize) -> Option<Sheetlet> {
        let b = p.bones[0];
        let bone = &posed.bones[b];
        let face = p.role.is_face();
        let has = |k: usize| p.skins[k].is_some();
        let mut shares;
        let mut shown = 1.0;
        let mut slide: Option<Share> = None;
        if face {
            // A side without it stands for "gone": between the two it goes around the edge.
            shares = self.shares(&|_| true, bone.yaw, bone.pitch);
            let known: f32 = shares.iter().filter(|s| has(s.side)).map(|s| s.shape).sum();
            if known < 0.999 {
                shares = self.shares(&has, bone.yaw, 0.0);
                shares.sort_by(|a, b| a.off.abs().total_cmp(&b.off.abs()));
                shares.truncate(1);
                let s = shares.first_mut()?;
                (s.shape, s.paint) = (1.0, 1.0);
                slide = Some(*s);
            } else if shares.len() == 1 && shares[0].off.abs() > 0.5 {
                slide = Some(shares[0]);
            }
        } else {
            shares = self.shares(&has, bone.yaw, bone.pitch);
        }
        if shares.is_empty() {
            return None;
        }
        let of = |f: &dyn Fn(&Skin, usize) -> V2| shares.iter().fold([0.0; 2], |a, x| { let v = f(p.skins[x.side].as_ref().unwrap(), x.side); add(a, [v[0] * x.shape, v[1] * x.shape]) });
        let (mid, half) = (of(&|s, _| s.mid), of(&|s, _| s.half));
        let rows = p.skins[shares[0].side].as_ref().unwrap().edge.len();
        let mut q: Vec<V2> = (0..rows * COLS).map(|i| of(&|s, _| sub(s.pts[i], s.base))).collect();
        let mut center = mid;
        let mut half_now = half;

        // Around the head.
        if face {
            let ball = |k: usize| self.balls.get(&b).and_then(|v| v[k]);
            let known: Vec<(f32, (V2, V2))> = shares.iter().filter_map(|x| Some((x.shape, ball(x.side)?))).collect();
            let total: f32 = known.iter().map(|k| k.0).sum();
            let (bm, bh) = if total > 0.0 { known.iter().fold(([0.0; 2], [0.0; 2]), |a, (w, (m, h))| (add(a.0, [m[0] * w / total, m[1] * w / total]), add(a.1, [h[0] * w / total, h[1] * w / total]))) } else { (mid, [half[0] * 4.0, half[1] * 6.0]) };
            let mut squeeze = [1.0f32, 1.0];
            if let Some(s) = slide {
                let a = ((mid[0] - bm[0]) / bh[0].max(1.0)).clamp(-0.96, 0.96).asin();
                let to = a + s.off.to_radians();
                if to.cos() <= 0.02 || s.off.abs() > 170.0 {
                    return None;
                }
                shown *= smooth(0.02, 0.2, to.cos());
                center[0] = bm[0] + bh[0] * to.sin() * 0.97;
                squeeze[0] = (to.cos() / a.cos().max(0.35)).clamp(0.05, 1.25);
            }
            // Pages looking up and down have it drawn; the rest is made up.
            let drawn: f32 = shares.iter().map(|x| self.rig.sides[x.side].pitch * x.shape).sum();
            let nod = (bone.pitch - drawn).to_radians();
            if nod.abs() > 0.01 {
                let a = ((center[1] - bm[1]) / bh[1].max(1.0)).clamp(-0.96, 0.96).asin();
                let to = a - nod;
                shown *= smooth(0.02, 0.2, to.cos());
                if to.cos() <= 0.02 {
                    return None;
                }
                // Tilting shows less of a side view's face go up and down.
                center[1] += (bm[1] + bh[1] * to.sin() - center[1]) * 0.6;
                squeeze[1] = (to.cos() / a.cos().max(0.35)).clamp(0.2, 1.2);
            }
            for v in &mut q {
                let o = sub(*v, mid);
                *v = [center[0] + o[0] * squeeze[0], center[1] + o[1] * squeeze[1]];
            }
            half_now = [half[0] * squeeze[0], half[1] * squeeze[1]];
        }

        // What sits on the head tips along with it.
        if !face && let Some((_, h)) = self.balls.get(&b).and_then(|v| v[shares[0].side]).filter(|m| m.0 != p.skins[shares[0].side].as_ref().unwrap().mid) {
            let by = -h[1] * bone.pitch.to_radians().sin() * if p.role == Role::Behind { -0.2 } else { 0.22 };
            q.iter_mut().for_each(|v| v[1] += by);
        }

        let mut hole = None;
        let look = [pose.get(Channel::LookX) / 100.0, pose.get(Channel::LookY) / 100.0];
        match p.role {
            Role::Eye => {
                let blink = self.blink(p, pose);
                if blink > 0.0 {
                    close_eye(&mut q, rows, center[1] + half_now[1] * 0.45, blink);
                }
            }
            Role::Iris => {
                // As far as its eye lets it, narrower at the side.
                let eye = self.parts.iter().filter(|e| e.role == Role::Eye && (e.side == p.side || p.side.is_none())).find_map(|e| shares.iter().find_map(|x| e.skins[x.side].as_ref()));
                if let Some(e) = eye {
                    let room = [(e.half[0] - half[0] * 0.55).max(0.0), (e.half[1] - half[1] * 0.55).max(0.0)];
                    let s = [1.0 - 0.22 * look[0] * look[0], 1.0 - 0.16 * look[1] * look[1]];
                    let by = [look[0] * room[0] * half_now[0] / half[0].max(0.1), look[1] * room[1] * half_now[1] / half[1].max(0.1)];
                    for v in &mut q {
                        let o = sub(*v, center);
                        *v = [center[0] + by[0] + o[0] * s[0], center[1] + by[1] + o[1] * s[1]];
                    }
                }
            }
            Role::Brow => {
                let up = pose.get(Channel::Brows) / 100.0 * self.rig.tall * 0.018 - self.blink(p, pose) * self.rig.tall * 0.004;
                q.iter_mut().for_each(|v| v[1] -= up);
            }
            r if r.mouth_shape().is_some() => {
                let open = pose.get(Channel::Open) / 100.0;
                let smile = pose.get(Channel::Smile) / 100.0;
                // Shapes that have no drawing are made from the one there is.
                let (sx, sy, wide_open) = [(1.0, 1.0, 0.0), (0.92, 1.5, 0.62), (1.22, 0.9, 0.24), (0.62, 1.25, 0.6), (0.95, 0.55, 0.0), (1.1, 0.8, 0.26)][fake.min(5)];
                let thin = half[1] < half[0] * 0.3;
                let top = center[1] - half_now[1];
                let gape = (open * 0.7f32).max(wide_open);
                if thin && gape > 0.04 {
                    let art = &p.skins[shares[0].side].as_ref().unwrap().art;
                    hole = Some((art.line, [92.0, 28.0, 38.0]));
                    let (hw, hh) = (half_now[0] * sx * (1.0 - 0.2 * open), (half_now[0] * gape).max(half_now[1]));
                    for (i, v) in q.iter_mut().enumerate() {
                        let (r, k) = (i / COLS, i % COLS);
                        *v = [center[0] + (k as f32 / (COLS - 1) as f32 * 2.0 - 1.0) * hw, top + r as f32 / (rows - 1) as f32 * hh * 2.0];
                    }
                } else {
                    let sy = if thin { 1.0 } else { sy * (1.0 + open * 0.9) };
                    for v in &mut q {
                        *v = [center[0] + (v[0] - center[0]) * sx, top + (v[1] - top) * sy];
                    }
                }
                if smile != 0.0 {
                    let hw = (half_now[0] * sx).max(1.0);
                    for v in &mut q {
                        let u = (v[0] - center[0]) / hw;
                        v[1] -= smile * hw * 0.34 * (u * u - 0.4);
                    }
                }
            }
            _ => {}
        }

        if sway != 0.0 {
            let (top, tall) = (mid[1] - half[1], (half[1] * 2.0).max(1.0));
            let pivot = [mid[0], top];
            for v in &mut q {
                let f = ((v[1] - top) / tall).clamp(0.0, 1.0);
                *v = add(pivot, rot(sub(*v, pivot), sway * f * f));
            }
        }

        // From the bone at rest on this side to the bone in the pose.
        let (f, t) = self.rig.drawn(b, bone.yaw);
        let d = unit(sub(t, f));
        let turn = bone.angle - d[1].atan2(d[0]);
        // A ball looks as tall from above.
        let round = if self.balls.contains_key(&b) { 0.2 } else { 0.7 };
        let long = if bone.ratio > 1.0 { bone.ratio } else { 1.0 - (1.0 - bone.ratio) * round };
        for v in &mut q {
            let a = dot(*v, d);
            let o = add(*v, [d[0] * a * (long - 1.0), d[1] * a * (long - 1.0)]);
            let o = rot(o, turn);
            *v = add(bone.from, [o[0] * posed.size, o[1] * posed.size]);
        }
        let mut s = self.sheet(p, q, rows, &|_| shares.clone(), Some(face));
        if p.role == Role::Iris {
            s.opacity *= smooth(0.97, 0.85, self.blink(p, pose));
        }
        s.opacity *= shown;
        s.hole = hole;
        Some(s)
    }

    fn blink(&self, p: &PuppetPart, pose: &Pose) -> f32 {
        let wink = match p.side {
            Some(super::Side::Left) => pose.get(Channel::WinkLeft),
            Some(super::Side::Right) => pose.get(Channel::WinkRight),
            None => pose.get(Channel::WinkLeft).min(pose.get(Channel::WinkRight)),
        };
        pose.get(Channel::Blink).max(wink) / 100.0
    }

    /// Points in place, with where each is in the drawings that make it.
    fn sheet(&self, p: &PuppetPart, pts: Vec<V2>, rows: usize, shares: &dyn Fn(usize) -> Vec<Share>, whole: Option<bool>) -> Sheetlet {
        let mut layers: Vec<(usize, Vec<V2>, Vec<f32>)> = Vec::new();
        for r in 0..rows {
            for s in shares(r) {
                let i = layers.iter().position(|l| l.0 == s.side).unwrap_or_else(|| {
                    layers.push((s.side, Vec::new(), vec![0.0; rows * COLS]));
                    layers.len() - 1
                });
                (0..COLS).for_each(|k| layers[i].2[r * COLS + k] = s.paint);
            }
        }
        for (side, uv, _) in &mut layers {
            let skin = p.skins[*side].as_ref().unwrap();
            let around = p.round;
            let turned: Vec<f32> = (0..rows).map(|r| shares(r).iter().find(|s| s.side == *side).map_or(0.0, |s| s.off)).collect();
            uv.reserve(rows * COLS);
            for r in 0..rows {
                let row = &skin.pts[r * COLS..(r + 1) * COLS];
                let (a, b) = (row[2], row[COLS - 3]);
                // What's drawn on a round thing moves across it as it turns.
                let roll = if whole == Some(true) { 0.0 } else { turned[r].clamp(-70.0, 70.0).to_radians().sin() * if whole.is_some() { 0.45 } else { 0.55 } };
                for (k, q) in row.iter().enumerate() {
                    let mut q = *q;
                    if roll != 0.0 && (3..COLS - 3).contains(&k) {
                        let l = sub(b, a);
                        let u = dot(sub(q, a), l) / dot(l, l).max(1e-3) * 2.0 - 1.0;
                        // Grid lines run right to left for rows going down.
                        let dir = if l[0] < 0.0 { -1.0 } else { 1.0 };
                        let by = if around {
                            let a = u.clamp(-1.0, 1.0).asin() - dir * turned[r].clamp(-89.0, 89.0).to_radians();
                            (a.clamp(-1.5708, 1.5708).sin() - u) * 0.5
                        } else {
                            -roll * dir * (1.0 - u * u) * 0.5
                        };
                        q = add(q, [l[0] * by, l[1] * by]);
                    }
                    uv.push([q[0] * skin.flip, q[1]]);
                }
            }
        }
        let bounds = pts.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]);
        Sheetlet { pts, rows, layers: layers.into_iter().map(|(k, uv, w)| (p.skins[k].as_ref().unwrap().art.clone(), uv, w)).collect(), opacity: p.opacity, blend: p.blend, inside: None, hole: None, bounds }
    }

    /// The part whose paint is at (x, y), top first: its layer and bone.
    pub fn hit(&self, c: &Character, pose: &Pose, at: V2) -> Option<(Id, usize)> {
        let posed = self.rig.pose(c, pose);
        let near = |b: &PosedBone| {
            let d = sub(b.to, b.from);
            let t = (dot(sub(at, b.from), d) / dot(d, d).max(1e-3)).clamp(0.0, 1.0);
            len(sub(at, add(b.from, [d[0] * t, d[1] * t])))
        };
        let mut order: Vec<usize> = (0..self.parts.len()).collect();
        order.sort_by_key(|i| (self.rank(&self.parts[*i], &posed), *i));
        for i in order.into_iter().rev() {
            let p = &self.parts[i];
            let sheet = if p.chain { self.chain(c, p, &posed, 0.0, &mut HashMap::new()) } else { self.whole(p, pose, &posed, 0.0, 0) };
            let Some(s) = sheet.filter(|s| at[0] >= s.bounds[0] && at[0] <= s.bounds[2] && at[1] >= s.bounds[1] && at[1] <= s.bounds[3]) else { continue };
            let px = raster(&[s], 1, 1, [1.0, 0.5 - at[0], 0.5 - at[1]], posed.size);
            if px[3] > 60 {
                let b = p.bones.iter().copied().min_by(|a, b| near(&posed.bones[*a]).total_cmp(&near(&posed.bones[*b])))?;
                return Some((p.id, b));
            }
        }
        None
    }

    pub fn canvas(&self) -> (u32, u32) {
        self.size
    }
}

/// The moment whose pose is on screen at `t` (poses held on twos or more).
pub fn held(c: &Character, t: f32) -> f32 {
    let k = c.step.max(1) as f32;
    if k <= 1.0 { t } else { (t / k).floor() * k }
}

/// A frame of a character on `paper` as a picture `out_w` wide: straight RGBA8.
pub fn render(s: &Sequence, t: f32, out_w: u32, paper: &crate::backdrop::Backdrop, clear: bool) -> Option<(Vec<u8>, u32, u32)> {
    let c = s.drawing.character.as_deref()?;
    let p = Puppet::new(s)?;
    let w = out_w.clamp(1, 8192);
    let h = ((s.height as f64 * w as f64 / s.width.max(1) as f64).round() as u32).max(1);
    let k = w as f32 / s.width.max(1) as f32;
    let mut px = p.paint_at(c, t, (w, h), [k, 0.0, 0.0]);
    px.par_chunks_mut(w as usize * 4).enumerate().for_each(|(y, row)| {
        for (x, o) in row.chunks_exact_mut(4).enumerate() {
            let a = o[3] as u32;
            if clear {
                if a > 0 {
                    (0..3).for_each(|i| o[i] = (o[i] as u32 * 255 / a).min(255) as u8);
                }
            } else if a < 255 {
                let b = paper.at((x as f32 / k) as i32, (y as f32 / k) as i32, s.width, s.height);
                (0..3).for_each(|i| o[i] = (o[i] as u32 + (b[i] as u32 * (255 - a) + 127) / 255).min(255) as u8);
                o[3] = 255;
            }
        }
    });
    Some((px, w, h))
}

// ---------------------------------------------------------------------------------
// The middle line

struct Line {
    nodes: Vec<V2>,
    before: Option<V2>,
    after: Option<V2>,
    /// How much of the shorter bone each joint's curve takes.
    round: Vec<f32>,
}

impl Line {
    /// The joint at node `i`: directions in and out and how far the curve reaches.
    fn joint(&self, i: usize) -> Option<(V2, V2, f32)> {
        let n = self.nodes.len();
        let prev = if i == 0 { self.before? } else { self.nodes[i - 1] };
        let next = if i == n - 1 { self.after? } else { self.nodes[i + 1] };
        let (a, b) = (sub(self.nodes[i], prev), sub(next, self.nodes[i]));
        Some((unit(a), unit(b), len(a).min(len(b)) * self.round[i].min(0.48)))
    }

    /// The point `s` along bone `j` (outside 0..1: straight on) and the way the line goes.
    fn at(&self, j: usize, s: f32) -> (V2, V2) {
        let (a, b) = (self.nodes[j], self.nodes[j + 1]);
        let d = unit(sub(b, a));
        let l = len(sub(b, a));
        let bend = |(din, dout, r): (V2, V2, f32), t: f32, p: V2| {
            let (u, v) = (sub(p, [din[0] * r, din[1] * r]), add(p, [dout[0] * r, dout[1] * r]));
            let q = mix(mix(u, p, t), mix(p, v, t), t);
            (q, unit(mix(din, dout, t)))
        };
        // Past the end it goes on the way it was going there.
        if let Some(k) = self.joint(j).filter(|k| k.2 > 0.5 && s * l < k.2) {
            let (q, t) = bend(k, 0.5 + 0.5 * (s * l / k.2).max(0.0), a);
            let past = (s * l).min(0.0);
            return (add(q, [t[0] * past, t[1] * past]), t);
        }
        if let Some(k) = self.joint(j + 1).filter(|k| k.2 > 0.5 && (1.0 - s) * l < k.2) {
            let (q, t) = bend(k, 0.5 - 0.5 * ((1.0 - s) * l / k.2).max(0.0), b);
            let past = ((s - 1.0) * l).max(0.0);
            return (add(q, [t[0] * past, t[1] * past]), t);
        }
        (add(a, [d[0] * s * l, d[1] * s * l]), d)
    }

    /// On the inside of a bend the two halves press together instead of crossing.
    fn crease(&self, pts: &mut [V2], rows: &[(usize, f32)], firm: &dyn Fn(usize) -> f32) {
        for i in 0..self.nodes.len() {
            let Some((a, b, _)) = self.joint(i) else { continue };
            let bend = dot(a, b);
            if bend > 0.985 {
                continue;
            }
            // Straight through the joint, and the inside of the bend.
            let on = if bend > -0.98 { unit(add(a, b)) } else { across(b) };
            let inside = unit(sub(b, a));
            let p = self.nodes[i];
            let firm = firm(i);
            for (r, (j, s)) in rows.iter().enumerate() {
                let before = *j + 1 == i && *s <= 1.0;
                let after = *j == i && *s >= 0.0;
                if !before && !after {
                    continue;
                }
                for q in &mut pts[r * COLS..(r + 1) * COLS] {
                    let o = sub(*q, p);
                    let k = dot(o, on);
                    if dot(o, inside) > 0.0 && ((before && k > 0.0) || (after && k < 0.0)) {
                        *q = sub(*q, [on[0] * k * firm, on[1] * k * firm]);
                    }
                }
            }
        }
    }
}

/// A row of a chain's grid.
#[derive(Clone, Copy)]
enum Row {
    /// Before the first bone: 1 is as far as the drawing goes.
    Before(f32),
    Bone(usize, f32),
    After(f32),
}

fn rows_of(n: usize, joined: [bool; 2]) -> Vec<Row> {
    let mut v = Vec::with_capacity(n * ROWS + 2 * ENDS + 2);
    if joined[0] {
        v.push(Row::Before(1.0));
    } else {
        v.extend((1..=ENDS).rev().map(|i| Row::Before(i as f32 / ENDS as f32)));
    }
    for j in 0..n {
        v.extend((0..ROWS).map(|i| Row::Bone(j, i as f32 / ROWS as f32)));
    }
    v.push(Row::Bone(n - 1, 1.0));
    if joined[1] {
        v.push(Row::After(1.0));
    } else {
        v.extend((1..=ENDS).map(|i| Row::After(i as f32 / ENDS as f32)));
    }
    v
}

impl Row {
    fn bone(self, n: usize) -> (usize, f32) {
        match self {
            Row::Before(_) => (0, 0.0),
            Row::Bone(j, s) => (j, s),
            Row::After(_) => (n - 1, 1.0),
        }
    }

    /// Where it is on the drawing. At a joined end it's inside the clean part.
    fn on_page(self, k: &Skin, n: usize, joined: [bool; 2], l0: f32, l1: f32) -> (usize, f32) {
        const IN: f32 = 0.45;
        match self {
            Row::Before(_) if joined[0] => (0, k.clean[0]),
            Row::Before(f) => (0, -(k.past[0] + PAD / l0) * f),
            Row::After(_) if joined[1] => (n - 1, 1.0 - k.clean[1]),
            Row::After(f) => (n - 1, 1.0 + (k.past[1] + PAD / l1) * f),
            Row::Bone(j, mut s) => {
                if joined[0] && j == 0 && s < IN {
                    s = lerp(k.clean[0], IN, s / IN);
                }
                if joined[1] && j == n - 1 && s > 1.0 - IN {
                    s = 1.0 - lerp(k.clean[1], IN, (1.0 - s) / IN);
                }
                (j, s)
            }
        }
    }

    /// Where it goes. What sticks out past the ends shortens less than the bone does.
    fn in_pose(self, n: usize, past: [f32; 2], joined: [bool; 2], l0: f32, l1: f32, ratio: [f32; 2], size: f32) -> (usize, f32) {
        let less = |r: f32| (1.0 - (1.0 - r.min(1.0)) * 0.55) / r.max(0.05);
        match self {
            Row::Before(_) if joined[0] => (0, -1.2 * size.max(0.5) / l0),
            Row::Before(f) => (0, -(past[0] * less(ratio[0]) + PAD * size / l0) * f),
            Row::After(_) if joined[1] => (n - 1, 1.0 + 1.2 * size.max(0.5) / l1),
            Row::After(f) => (n - 1, 1.0 + (past[1] * less(ratio[1]) + PAD * size / l1) * f),
            Row::Bone(j, s) => (j, s),
        }
    }
}

// ---------------------------------------------------------------------------------
// The grid

/// The edges of the paint across a row through `m` along `n`: from the middle to each side,
/// stopping at a gap wider than `gap`.
fn edges(m: V2, n: V2, reach: f32, gap: f32, paint: &dyn Fn(V2) -> bool, soft: &dyn Fn(V2) -> f32) -> [f32; 2] {
    let at = |u: f32| paint(add(m, [n[0] * u, n[1] * u]));
    // Between pixels: where it's half painted.
    let fine = |u: f32, dir: f32| {
        let mut v = u - 1.5;
        while v < u + 1.5 && soft(add(m, [n[0] * v * dir, n[1] * v * dir])) > 127.0 {
            v += 0.125;
        }
        v + 0.5
    };
    let go = |dir: f32| {
        let (mut last, mut u, mut any) = (0.0, 0.0, false);
        while u <= reach {
            if at(u * dir) {
                last = u;
                any = true;
            } else if u - last > gap {
                break;
            }
            u += 1.0;
        }
        any.then(|| fine(last, dir))
    };
    match (go(-1.0), go(1.0)) {
        (Some(a), Some(b)) => [-a, b],
        // All on one side of the middle.
        (Some(a), None) => {
            let mut u = 0.0;
            while !at(-u) && u < a {
                u += 1.0;
            }
            [-a, -u + 0.5]
        }
        (None, Some(b)) => {
            let mut u = 0.0;
            while !at(u) && u < b {
                u += 1.0;
            }
            [u - 0.5, b]
        }
        _ => [0.0, 0.0],
    }
}

/// Evens out the edges a little, never inside the paint.
fn calm(e: &mut [[f32; 2]]) {
    let o = e.to_vec();
    for i in 0..e.len() {
        let (a, b) = (o[i.saturating_sub(1)], o[(i + 1).min(o.len() - 1)]);
        e[i] = [o[i][0].min((a[0] + 2.0 * o[i][0] + b[0]) / 4.0), o[i][1].max((a[1] + 2.0 * o[i][1] + b[1]) / 4.0)];
    }
}

/// Where a row's points are, from its middle. `inner` is how thick its rim is.
fn columns(e: [f32; 2], inner: f32) -> [f32; COLS] {
    let (a, b) = (e[0] + inner, e[1] - inner);
    let mut c = [0.0; COLS];
    c[0] = e[0] - PAD;
    c[1] = e[0];
    for (k, c) in c[2..COLS - 2].iter_mut().enumerate() {
        *c = lerp(a, b, k as f32 / (COLS - 5) as f32);
    }
    c[COLS - 2] = e[1];
    c[COLS - 1] = e[1] + PAD;
    c
}

/// Lowers the upper lid and raises the lower one to `line`, the lashes as thick as drawn.
/// Rows go across the eye, points from the top lid to the lower.
fn close_eye(q: &mut [V2], rows: usize, line: f32, blink: f32) {
    let b = blink.clamp(0.0, 1.0);
    let (first, last) = (q[COLS / 2], q[(rows - 1) * COLS + COLS / 2]);
    for r in 0..rows {
        let row = &mut q[r * COLS..(r + 1) * COLS];
        let (top, low) = (row[2][1], row[COLS - 3][1]);
        // A closed lid sags in the middle.
        let u = (row[COLS / 2][0] - first[0]) / (last[0] - first[0]).abs().max(1.0) * (last[0] - first[0]).signum();
        let deep = 4.0 * u * (1.0 - u);
        let ends = (first[1] + last[1]) / 2.0;
        let to = ends + (line - ends) * deep.clamp(0.0, 1.0);
        let lap = (row[2][1] - row[1][1]) * 0.35 + 0.5;
        let (dt, dl) = ((to - top + lap) * b, (to - low - lap) * b);
        for (k, v) in row.iter_mut().enumerate() {
            v[1] += match k {
                0..=2 => dt,
                k if k >= COLS - 3 => dl,
                _ => {
                    let t = (v[1] - top) / (low - top).abs().max(1e-3);
                    lerp(dt, dl, t.clamp(0.0, 1.0))
                }
            };
        }
    }
}

// ---------------------------------------------------------------------------------
// Drawings

fn art_sig(d: &Drawing, f: &crate::DrawFrame, i: usize, role: Role) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    let mut cel = |id: Id| {
        for c in f.cels.iter().filter(|c| c.layer == id) {
            c.raster.tiles().for_each(|(k, t)| (k, t.serial()).hash(&mut h));
            for v in &c.vectors {
                format!("{v:?}").hash(&mut h);
            }
        }
    };
    let l = &d.layers[i];
    cel(l.id);
    l.mask.iter().for_each(|m| cel(*m));
    let clips: Vec<&crate::DrawLayer> = d.layers[..i].iter().filter(|c| c.clip && d.clip_base(c.id) == Some(l.id)).collect();
    for c in &clips {
        cel(c.id);
        c.mask.iter().for_each(|m| cel(*m));
    }
    for c in clips {
        (c.id, d.shows(c.id), c.opacity.to_bits(), c.blend as u8).hash(&mut h);
        c.adjust.iter().for_each(|t| (&t.what, t.values.iter().map(|v| v.to_bits()).collect::<Vec<_>>()).hash(&mut h));
    }
    (role as u8).hash(&mut h);
    h.finish()
}

fn signature(s: &Sequence) -> u64 {
    let d = &s.drawing;
    let mut h = std::hash::DefaultHasher::new();
    (s.width, s.height).hash(&mut h);
    let Some(c) = d.character.as_deref() else { return 0 };
    for (i, l) in d.layers.iter().enumerate() {
        (l.id, &l.name, d.shows(l.id), l.opacity.to_bits(), l.blend as u8, l.clip).hash(&mut h);
        let p = c.part(l);
        (p.role as u8, &p.bones, p.loose.to_bits(), &p.order).hash(&mut h);
        d.frames.iter().for_each(|f| art_sig(d, f, i, p.role).hash(&mut h));
    }
    c.mirror.hash(&mut h);
    c.views.iter().for_each(|v| (v.frame, v.yaw.to_bits(), v.pitch.to_bits()).hash(&mut h));
    for b in &c.bones {
        (b.id, &b.name, b.parent, b.smooth, b.softness.to_bits(), b.limit.map(|l| l.map(f32::to_bits)), b.planted).hash(&mut h);
        b.at.iter().for_each(|p| (p.frame, p.by_hand, p.from.map(f32::to_bits), p.to.map(f32::to_bits)).hash(&mut h));
    }
    h.finish()
}

/// A layer on a page as one picture, with what's clipped to it.
fn bake(d: &Drawing, page: usize, i: usize, c: &Character, w: u32, h: u32) -> Option<Art> {
    let f = &d.frames[page];
    let l = &d.layers[i];
    let look = d.look(f, l, w, h)?;
    let clips: Vec<_> = d.layers[..i].iter().rev().filter(|x| x.clip && d.clip_base(x.id) == Some(l.id) && d.shows(x.id) && c.part(x).role != Role::Iris).filter_map(|x| d.look(f, x, w, h)).collect();
    let mut sheets = vec![Sheet { opacity: 1.0, blend: LayerBlend::Normal, ..look.sheet() }];
    sheets.extend(clips.iter().map(|c| c.sheet()));
    let r: Raster = if sheets.len() == 1 && look.mask.is_none() { look.raster.into_owned() } else { merge(&sheets) };
    let b = r.bounds()?;
    let rect = [b[0].floor() as i32 - 1, b[1].floor() as i32 - 1, b[2].ceil() as i32 + 2, b[3].ceil() as i32 + 2];
    let tex = Flat::of(&r, rect);
    let (line, white) = colors(&tex);
    let white = (c.part(l).role == Role::Eye).then(|| levels(white_of(&tex, white)));
    // The box of what's clearly there.
    let mut box_ = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    let wide = (rect[2] - rect[0]) as usize;
    for (k, p) in tex.px.chunks_exact(4).enumerate().filter(|(_, p)| p[3] > 10) {
        let _ = p;
        let (x, y) = ((rect[0] + (k % wide) as i32) as f32, (rect[1] + (k / wide) as i32) as f32);
        box_ = [box_[0].min(x), box_[1].min(y), box_[2].max(x + 1.0), box_[3].max(y + 1.0)];
    }
    (box_[0] <= box_[2]).then(|| Art { tex: levels(tex), white, line, rect: box_ })
}

/// The darkest and the most common color.
fn colors(f: &Flat) -> ([f32; 3], [f32; 3]) {
    let mut n: HashMap<[u8; 3], (u32, [u32; 3])> = HashMap::new();
    for p in f.px.chunks_exact(4).filter(|p| p[3] > 240) {
        let e = n.entry([p[0] >> 4, p[1] >> 4, p[2] >> 4]).or_default();
        e.0 += 1;
        (0..3).for_each(|k| e.1[k] += p[k] as u32);
    }
    let all: u32 = n.values().map(|v| v.0).sum();
    let mean = |v: &(u32, [u32; 3])| v.1.map(|s| s as f32 / v.0.max(1) as f32);
    let main = n.iter().max_by_key(|(k, v)| (v.0, **k)).map(|(_, v)| mean(v)).unwrap_or([255.0; 3]);
    let light = |c: [f32; 3]| c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11;
    // A thin eye is mostly line: its white is the most common color that isn't.
    let dark = n.values().filter(|v| v.0 * 200 > all).map(mean).min_by(|a, b| light(*a).total_cmp(&light(*b))).unwrap_or(main);
    let apart = |c: [f32; 3]| (0..3).map(|k| (c[k] - dark[k]).powi(2)).sum::<f32>().sqrt() > 70.0;
    let main = n.values().filter(|v| apart(mean(v))).max_by_key(|v| v.0).filter(|v| v.0 * 12 > all).map(mean).unwrap_or(main);
    (dark, main)
}

/// Where an eye is white (or whatever its main color is).
fn white_of(f: &Flat, main: [f32; 3]) -> Flat {
    let mut o = f.clone();
    for p in o.px.chunks_exact_mut(4) {
        let a = p[3] as f32 / 255.0;
        let off = if a > 0.0 { (0..3).map(|k| (p[k] as f32 / a - main[k]).powi(2)).sum::<f32>().sqrt() } else { 999.0 };
        let v = (a * smooth(130.0, 50.0, off) * 255.0) as u8;
        p.copy_from_slice(&[v; 4]);
    }
    o
}

fn levels(f: Flat) -> [Flat; 3] {
    let half = |f: &Flat| {
        let (x0, y0) = (f.rect[0].div_euclid(2), f.rect[1].div_euclid(2));
        let mut o = Flat::new([x0, y0, f.rect[2].div_euclid(2) + 1, f.rect[3].div_euclid(2) + 1]);
        let wide = o.rect[2] - o.rect[0];
        for (i, p) in o.px.chunks_exact_mut(4).enumerate() {
            let (x, y) = ((x0 + i as i32 % wide) * 2, (y0 + i as i32 / wide) * 2);
            let q = [f.get(x, y), f.get(x + 1, y), f.get(x, y + 1), f.get(x + 1, y + 1)];
            (0..4).for_each(|k| p[k] = ((q.iter().map(|q| q[k] as u32).sum::<u32>() + 2) / 4) as u8);
        }
        o
    };
    let a = half(&f);
    let b = half(&a);
    [f, a, b]
}

// ---------------------------------------------------------------------------------
// Painting

const BAND: usize = 24;

fn raster(sheets: &[Sheetlet], w: usize, h: usize, view: [f32; 3], size: f32) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];
    let k = view[0];
    let place = |p: V2| [p[0] * k + view[1], p[1] * k + view[2]];
    let level = match k * size {
        s if s < 0.3 => 2,
        s if s < 0.62 => 1,
        _ => 0,
    };
    let pts: Vec<Vec<V2>> = sheets.iter().map(|s| s.pts.iter().map(|p| place(*p)).collect()).collect();
    let boxes: Vec<[f32; 4]> = sheets.iter().map(|s| { let (a, b) = (place([s.bounds[0], s.bounds[1]]), place([s.bounds[2], s.bounds[3]])); [a[0], a[1], b[0], b[1]] }).collect();
    out.par_chunks_mut(w * 4 * BAND).enumerate().for_each(|(b, band)| {
        let y0 = b * BAND;
        let rows = band.len() / (w * 4);
        let mut acc: Vec<[f32; 4]> = vec![[0.0; 4]; w * rows];
        let mut tmp: Vec<[f32; 4]> = Vec::new();
        let mut keep: Vec<[f32; 4]> = Vec::new();
        for (i, s) in sheets.iter().enumerate().filter(|(_, s)| s.opacity > 0.0) {
            let bb = boxes[i];
            if bb[3] < y0 as f32 || bb[1] > (y0 + rows) as f32 {
                continue;
            }
            let (x0, x1) = (bb[0].floor().max(0.0) as usize, (bb[2].ceil().max(0.0) as usize).min(w));
            if x0 >= x1 {
                continue;
            }
            let win = Window { x0, y0, w: x1 - x0, h: rows };
            tmp.clear();
            tmp.resize(win.w * rows, [0.0; 4]);
            triangles(s, &pts[i], &win, &mut tmp, level, false);
            if let Some(e) = s.inside {
                keep.clear();
                keep.resize(win.w * rows, [0.0; 4]);
                triangles(&sheets[e], &pts[e], &win, &mut keep, level, true);
                for (t, m) in tmp.iter_mut().zip(&keep) {
                    *t = t.map(|v| v * m[3]);
                }
            }
            for y in 0..rows {
                for (d, p) in acc[y * w + x0..y * w + x1].iter_mut().zip(&tmp[y * win.w..]) {
                    let a = p[3] * s.opacity;
                    if a <= 0.0 {
                        continue;
                    }
                    let da = d[3];
                    let mut c = [p[0] / p[3], p[1] / p[3], p[2] / p[3]].map(|v| v.min(1.0));
                    if s.blend != LayerBlend::Normal && da > 1e-6 {
                        let m = s.blend.mix([d[0] / da, d[1] / da, d[2] / da].map(|v| v.min(1.0)), c);
                        (0..3).for_each(|k| c[k] = c[k] * (1.0 - da) + m[k] * da);
                    }
                    (0..3).for_each(|k| d[k] = c[k] * a + d[k] * (1.0 - a));
                    d[3] = a + da * (1.0 - a);
                }
            }
        }
        for (o, a) in band.chunks_exact_mut(4).zip(&acc) {
            (0..4).for_each(|k| o[k] = (a[k] * 255.0 + 0.5) as u8);
        }
    });
    out
}

struct Window {
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
}

/// A value across a triangle: at the origin, per px right, per px down.
type Plane = [f32; 3];

fn triangles(s: &Sheetlet, pts: &[V2], win: &Window, out: &mut [[f32; 4]], level: usize, white: bool) {
    let shrink = 1.0 / (1 << level) as f32;
    let hole = s.hole.filter(|_| !white);
    let (top, low) = (win.y0 as f32, (win.y0 + win.h) as f32);
    for r in 0..s.rows - 1 {
        for k in 0..COLS - 1 {
            let q = [r * COLS + k, r * COLS + k + 1, (r + 1) * COLS + k + 1, (r + 1) * COLS + k];
            for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                let v = t.map(|i| pts[i]);
                let (ya, yb) = (v[0][1].min(v[1][1]).min(v[2][1]), v[0][1].max(v[1][1]).max(v[2][1]));
                if yb <= top || ya >= low {
                    continue;
                }
                let area = (v[1][0] - v[0][0]) * (v[2][1] - v[0][1]) - (v[2][0] - v[0][0]) * (v[1][1] - v[0][1]);
                if area.abs() < 1e-5 {
                    continue;
                }
                let plane = |f: [f32; 3]| -> Plane {
                    let (d1, d2) = (f[1] - f[0], f[2] - f[0]);
                    let gx = (d1 * (v[2][1] - v[0][1]) - d2 * (v[1][1] - v[0][1])) / area;
                    let gy = (d2 * (v[1][0] - v[0][0]) - d1 * (v[2][0] - v[0][0])) / area;
                    [f[0] - gx * v[0][0] - gy * v[0][1], gx, gy]
                };
                let mut from: [Option<(&Flat, Plane, Plane, Plane)>; 4] = [None; 4];
                if hole.is_none() {
                    let used = s.layers.iter().filter(|l| t.iter().any(|i| l.2[*i] > 0.0)).take(4);
                    for (slot, (art, uv, w)) in from.iter_mut().zip(used) {
                        let tex = if white { art.white.as_ref().unwrap_or(&art.tex) } else { &art.tex };
                        *slot = Some((&tex[level], plane(t.map(|i| uv[i][0] * shrink)), plane(t.map(|i| uv[i][1] * shrink)), plane(t.map(|i| w[i]))));
                    }
                }
                // For a hole: how far across and down the mouth.
                let grid = hole.map(|h| (h, plane(t.map(|i| (i % COLS) as f32 / (COLS - 1) as f32 * 2.0 - 1.0)), plane(t.map(|i| (i / COLS) as f32 / (s.rows - 1) as f32 * 2.0 - 1.0))));
                let y0 = ((ya - 0.5).ceil().max(top)) as usize;
                let y1 = ((yb - 0.5).ceil().min(low)).max(0.0) as usize;
                for y in y0..y1 {
                    let cy = y as f32 + 0.5;
                    let (mut a, mut b) = (f32::MAX, f32::MIN);
                    for (i, j) in [(0, 1), (1, 2), (2, 0)] {
                        let (p, q) = if v[i][1] <= v[j][1] { (v[i], v[j]) } else { (v[j], v[i]) };
                        if p[1] <= cy && cy < q[1] {
                            let x = p[0] + (q[0] - p[0]) * ((cy - p[1]) / (q[1] - p[1]));
                            a = a.min(x);
                            b = b.max(x);
                        }
                    }
                    if a >= b {
                        continue;
                    }
                    let xa = ((a - 0.5).ceil().max(win.x0 as f32)) as usize;
                    let xb = ((b - 0.5).ceil().max(0.0) as usize).min(win.x0 + win.w);
                    let line = (y - win.y0) * win.w;
                    for x in xa..xb {
                        let cx = x as f32 + 0.5;
                        let get = |p: &Plane| p[0] + p[1] * cx + p[2] * cy;
                        let mut c = [0.0f32; 4];
                        if let Some(((rim, dark), u, v)) = &grid {
                            let r = get(u).hypot(get(v));
                            let per = u[1].hypot(u[2]).max(v[1].hypot(v[2])).max(1e-4);
                            let cover = ((1.0 - r) / per + 0.5).clamp(0.0, 1.0);
                            let inner = ((0.86 - r) / per + 0.5).clamp(0.0, 1.0);
                            (0..3).for_each(|k| c[k] = lerp(rim[k], dark[k], inner) * cover);
                            c[3] = cover * 255.0;
                        } else {
                            let mut sum = 0.0;
                            for (tex, u, v, w) in from.iter().flatten() {
                                let w = get(w).max(0.0);
                                if w > 0.0 {
                                    let p = tex.sample(get(u), get(v));
                                    (0..4).for_each(|k| c[k] += p[k] * w);
                                    sum += w;
                                }
                            }
                            if sum > 0.0 {
                                c = c.map(|v| v / sum);
                            }
                        }
                        if c[3] <= 0.0 {
                            continue;
                        }
                        let o = &mut out[line + x - win.x0];
                        let left = 1.0 - c[3] / 255.0;
                        (0..4).for_each(|k| o[k] = c[k] / 255.0 + o[k] * left);
                    }
                }
            }
        }
    }
}
