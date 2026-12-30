//! Rig and Animate: a character's joints, its poses, and its keys over time.
//!
//! The bone in use has a ring around it (drag: turn it left and right), an arc beside it
//! (drag: tilt it forward and back) and its tip (drag: swing it). The ring has a mark at
//! every side that is drawn, and gets faint where Halos has to guess.

use std::hash::{Hash, Hasher};

use egui::{Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2, pos2, vec2};
use egui_phosphor::regular as icon;
use halos_core::character::motion::{self, Mood, Motion};
use halos_core::character::ops::Group;
use halos_core::character::{Channel, Placed, Pose, Posed, Role, SavedPose, puppet, rig};
use halos_core::{Edit, Id, PlayMode, Stage};

use super::anim_paint::{Page, Paint, cover_around};
use super::anim_tasks::{TRAY_FROM_BOTTOM, accent_button, heading, pill, row};
use super::animation::{self, bar_frame, card, current, divider, page, round_button};
use super::cast::{self, change, character, set_stage, stage};
use crate::app::Editor;
use crate::theme;

const HEAD_H: f32 = 34.0;
const ROW_H: f32 = 17.0;
const RULER_H: f32 = 18.0;
const SOUND_H: f32 = 34.0;
const NAMES_W: f32 = 52.0;

/// A pose on the GPU, and what it was made from.
pub struct Shown {
    key: u64,
    tex: egui::TextureHandle,
    /// Where its corners go, canvas px.
    at: [f32; 4],
    ms: f32,
}

/// What the timeline and its menus remember.
pub struct Keys {
    /// First frame shown and how many (0: all of it).
    from: f32,
    span: f32,
    /// The keys in use: a row and a time.
    picked: Option<(Group, i64)>,
    /// Where they are being dragged.
    to: Option<i64>,
    copied: Vec<(Option<Id>, Channel, f32)>,
    ghost: bool,
    strength: f32,
    times: u32,
    words: String,
    pose_name: String,
}

impl Default for Keys {
    fn default() -> Self {
        Keys { from: 0.0, span: 0.0, picked: None, to: None, copied: Vec::new(), ghost: false, strength: 100.0, times: 1, words: String::new(), pose_name: String::new() }
    }
}

enum Grab {
    /// The ring: from where the turn and what it showed were.
    Turn { bone: usize, was: f32, yaw: f32, side: Vec2, reach: f32 },
    Tilt { bone: usize, was: f32, along: Vec2, reach: f32 },
    /// A bone, brought to the pointer with `chain` bones: where its end was.
    Reach { bone: usize, chain: usize, end: [f32; 2] },
    /// The whole character.
    Whole { was: [f32; 2] },
    /// Rig: a joint on the page.
    Joint { bone: usize, end: bool, was: [f32; 2] },
    NewBone { parent: Option<Id>, from: [f32; 2], to: [f32; 2] },
}

pub struct Drag {
    grab: Grab,
    from: Pos2,
    base: Pose,
    pose: Pose,
    moved: bool,
}

/// The ring and arc of a bone on screen.
struct Handles {
    mid: Pos2,
    /// Along the bone, and to its right.
    along: Vec2,
    side: Vec2,
    r: f32,
    arc: Pos2,
    long: f32,
    knob: Pos2,
    tilt: Pos2,
    tip: Pos2,
    yaw: f32,
}

impl Handles {
    fn of(b: &halos_core::character::rig::PosedBone, tilt: f32, pg: Page) -> Handles {
        let (a, tip) = (pg.at(b.from), pg.at(b.to));
        let d = tip - a;
        let len = d.length();
        let along = if len > 1.0 { d / len } else { vec2(0.0, 1.0) };
        let mut side = vec2(-along.y, along.x);
        if side.x < 0.0 || (side.x.abs() < 0.05 && side.y < 0.0) {
            side = -side;
        }
        let r = (len * 0.45).clamp(38.0, 64.0);
        let mid = a + d * 0.5;
        let yaw = b.yaw;
        // The near half of the ring is on the side of the bone's end.
        let down = if along.y < -0.3 { -along } else { along };
        let knob = mid + side * (yaw.to_radians().sin() * r) + down * (yaw.to_radians().cos() * r * 0.32);
        let long = (len * 0.34).clamp(26.0, 48.0);
        let arc = mid + side * (r + 14.0);
        let t = (tilt.clamp(-100.0, 100.0) * 0.8).to_radians();
        let tilt = arc + down * (t.sin() * long) + side * (t.cos() * long * 0.3);
        Handles { mid, along: down, side, r, arc, long, knob, tilt, tip, yaw }
    }

    fn ring(&self, yaw: f32) -> Pos2 {
        let (s, c) = yaw.to_radians().sin_cos();
        self.mid + self.side * (s * self.r) + self.along * (c * self.r * 0.32)
    }

    fn bow(&self, t: f32) -> Pos2 {
        let (s, c) = (t * 0.8).to_radians().sin_cos();
        self.arc + self.along * (s * self.long) + self.side * (c * self.long * 0.3)
    }
}

/// The right-hand side and everything else while Rig or Animate is open.
pub(super) fn show(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, full: Rect) {
    let moving = stage(ed) == Stage::Animate;
    let sound = moving && animation::sound_clips(ed).next().is_some();
    let h = if moving { HEAD_H + RULER_H + ROW_H * 5.0 + if sound { SOUND_H } else { 0.0 } + 18.0 } else { cast::PAGES_H };
    let canvas = Rect::from_min_max(full.min, pos2(full.max.x, (full.max.y - h - 4.0).max(full.min.y + 40.0)));
    let bar = Rect::from_min_max(pos2(full.min.x, full.max.y - h), full.max);
    ready(ed, paint);
    if !moving {
        ed.playing = false;
    }
    stage_canvas(ui, ed, paint, canvas);
    cast::small_bar(ui, ed, paint, canvas);
    if !cast::is(ed) || stage(ed) == Stage::Draw {
        return;
    }
    cast::switch(ui, ed, paint, canvas);
    if !ed.playing {
        cards(ui, ed, paint, canvas);
    }
    if moving {
        timeline(ui, ed, paint, bar, sound);
    } else {
        tray(ui, paint, canvas);
        cast::pages(ui, ed, paint, bar);
    }
    animation::view_button(ui, ed, canvas);
}

/// The puppet follows the drawings and bones.
fn ready(ed: &Editor, paint: &mut Paint) {
    let s = ed.seq();
    let k = &mut paint.cast;
    match &mut k.puppet {
        Some((id, p)) if *id == s.id => {
            p.update(s);
        }
        _ => {
            k.puppet = halos_core::character::Puppet::new(s).map(|p| (s.id, p));
            k.shown.clear();
        }
    }
    let n = character(ed).map_or(0, |c| c.bones.len());
    if k.test.as_ref().is_some_and(|p| p.bones.len() != n) || k.drag.as_ref().is_some_and(|d| d.pose.bones.len() != n) {
        (k.test, k.drag) = (None, None);
    }
}

/// The time whose pose shows, in frames.
fn now(ed: &Editor) -> f32 {
    character(ed).map_or(0.0, |c| puppet::held(c, ed.playhead_frame() as f32))
}

fn pose_now(ed: &Editor, paint: &Paint) -> Option<Pose> {
    let c = character(ed)?;
    if let Some(d) = paint.cast.drag.as_ref().filter(|d| !matches!(d.grab, Grab::Joint { .. } | Grab::NewBone { .. })) {
        return Some(d.pose.clone());
    }
    Some(if stage(ed) == Stage::Animate { Pose::at(c, now(ed)) } else { paint.cast.test.clone().unwrap_or_else(|| Pose::rest(c.bones.len())) })
}

/// Paints a pose on the page as one picture the size it is on screen, made again only when
/// it changes. `slot` keeps pictures shown together apart.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_pose(ctx: &egui::Context, p: &egui::Painter, ed: &Editor, paint: &mut Paint, pg: Page, pose: &Pose, t: Option<f32>, slot: usize, tint: Color32) {
    let Some(c) = character(ed) else { return };
    let (sw, sh) = (ed.seq().width as f32, ed.seq().height as f32);
    let k = &mut paint.cast;
    let Some((_, pup)) = &k.puppet else { return };
    // Slow to paint while it plays: half the size is enough.
    let slow = ed.playing && k.shown.get(&slot).is_some_and(|s| s.ms > 28.0);
    let scale = (pg.scale * ctx.pixels_per_point()).min(8.0) * if slow { 0.5 } else { 1.0 };
    // What's in sight of the page, canvas px.
    let clip = p.clip_rect();
    let q = [clip.left_top(), clip.right_top(), clip.right_bottom(), clip.left_bottom()].map(|q| pg.to_canvas(q));
    let seen = Rect::from_points(&q).intersect(Rect::from_min_size(Pos2::ZERO, vec2(sw, sh)));
    if !seen.is_positive() {
        return;
    }
    // On whole pixels, so moving the canvas a little doesn't blur it.
    let x0 = (seen.left() * scale).floor();
    let y0 = (seen.top() * scale).floor();
    let (w, h) = (((seen.right() * scale).ceil() - x0).clamp(1.0, 8192.0) as u32, ((seen.bottom() * scale).ceil() - y0).clamp(1.0, 8192.0) as u32);
    let mut hs = std::collections::hash_map::DefaultHasher::new();
    (pup.signature(), w, h, scale.to_bits(), x0.to_bits(), y0.to_bits()).hash(&mut hs);
    pose.bones.iter().flatten().chain(&pose.whole).for_each(|v| v.to_bits().hash(&mut hs));
    let loose = t.filter(|_| c.parts.iter().any(|p| p.loose > 0.0));
    loose.map(f32::to_bits).hash(&mut hs);
    let key = hs.finish();
    if k.shown.get(&slot).is_none_or(|s| s.key != key) {
        let since = std::time::Instant::now();
        let view = [scale, -x0, -y0];
        let px = match loose {
            Some(t) => pup.paint_at(c, t, (w, h), view),
            None => pup.paint_pose(c, pose, (w, h), view),
        };
        let img = egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], &px);
        let at = [x0 / scale, y0 / scale, (x0 + w as f32) / scale, (y0 + h as f32) / scale];
        let ms = since.elapsed().as_secs_f32() * 1000.0;
        match k.shown.get_mut(&slot) {
            Some(s) => {
                s.tex.set(img, egui::TextureOptions::LINEAR);
                (s.key, s.at) = (key, at);
                s.ms = if slow { s.ms } else { ms };
            }
            None => {
                let tex = ctx.load_texture("cast_pose", img, egui::TextureOptions::LINEAR);
                k.shown.insert(slot, Shown { key, tex, at, ms });
            }
        }
    }
    let Some(s) = k.shown.get(&slot) else { return };
    let mut m = egui::Mesh::with_texture(s.tex.id());
    for (q, uv) in pg.quad(s.at).into_iter().zip([pos2(0.0, 0.0), pos2(1.0, 0.0), pos2(1.0, 1.0), pos2(0.0, 1.0)]) {
        m.vertices.push(egui::epaint::Vertex { pos: q, uv, color: tint });
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(m));
}

/// The character at time `t` for an export, on a page of its own.
pub fn draw_at(ctx: &egui::Context, p: &egui::Painter, ed: &Editor, paint: &mut Paint, pg: Page, t: i64) {
    ready(ed, paint);
    let Some(c) = character(ed) else { return };
    let t = puppet::held(c, t as f32);
    draw_pose(ctx, p, ed, paint, pg, &Pose::at(c, t), Some(t), 3, Color32::WHITE);
}

fn stage_canvas(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, area: Rect) {
    let p = ui.painter_at(area);
    p.rect_filled(area, CornerRadius::same(6), theme::BG_DEEP);
    let resp = ui.interact(area, egui::Id::unique("anim_canvas"), Sense::click_and_drag());
    let busy = paint.cast.drag.is_some();
    let away = animation::navigate(ui, ed, paint, area, &resp, busy, false);
    let pg = page(ed, area);
    let s = ed.seq();
    ed.backdrops.paint(ui.ctx(), &p, &ed.project, pg.corners(), &s.drawing.background, [s.width, s.height]);
    let inside = ui.painter_at(if pg.is_flat() { area.intersect(pg.rect) } else { area });
    if !away && !ed.playing {
        pointer(ui, ed, paint, pg, &resp);
    }
    let moving = stage(ed) == Stage::Animate;
    let posing = moving || paint.cast.testing;
    if posing {
        let Some(pose) = pose_now(ed, paint) else { return };
        let t = now(ed);
        if moving && paint.cast.keys.ghost && !ed.playing {
            // The poses of the keys before and after.
            let c = character(ed).unwrap();
            let times = c.key_times(None);
            let near = [times.iter().rev().find(|k| (**k as f32) < t), times.iter().find(|k| **k as f32 > t)];
            for (i, at) in near.into_iter().enumerate() {
                if let Some(at) = at.copied() {
                    let g = Pose::at(character(ed).unwrap(), at as f32);
                    draw_pose(ui.ctx(), &inside, ed, paint, pg, &g, None, i + 1, Color32::from_white_alpha(60));
                }
            }
        }
        let still = paint.cast.drag.is_none() && moving;
        draw_pose(ui.ctx(), &inside, ed, paint, pg, &pose, still.then_some(t), 0, Color32::WHITE);
    } else {
        let f = current(ed);
        paint.draw(ui.ctx(), &inside, ed, f, pg, true, false);
    }
    if !pg.is_flat() {
        cover_around(&p, pg, theme::BG_DEEP);
    }
    if ed.playing {
        return;
    }
    if posing { posed_bones(&p, ed, paint, pg) } else { page_bones(&p, ed, paint, pg) }
}

/// The joints on the page being rigged, as they are being dragged.
fn joints(ed: &Editor, paint: &mut Paint) -> Vec<Option<Placed>> {
    let page = current(ed);
    let k = &mut paint.cast;
    let sig = k.puppet.as_ref().map_or(0, |p| p.1.signature());
    if k.joints.as_ref().is_none_or(|j| (j.0, j.1) != (sig, page)) {
        let s = ed.seq();
        let at = character(ed).map(|c| rig::placed(c, &s.drawing, page, s.width, s.height)).unwrap_or_default();
        k.joints = Some((sig, page, at));
    }
    k.joints.as_ref().map(|j| j.2.clone()).unwrap_or_default()
}

fn selected(ed: &Editor) -> Option<usize> {
    character(ed)?.bone_index(ed.project.view.draw.bone?)
}

fn select(ed: &mut Editor, i: Option<usize>) {
    let id = i.and_then(|i| character(ed)?.bones.get(i).map(|b| b.id));
    ed.project.view.draw.bone = id;
}

fn to_segment(q: Pos2, a: Pos2, b: Pos2) -> f32 {
    let d = b - a;
    let t = ((q - a).dot(d) / d.length_sq().max(1e-3)).clamp(0.0, 1.0);
    q.distance(a + d * t)
}

// ---------------------------------------------------------------------------------
// The pointer

fn pointer(ui: &egui::Ui, ed: &mut Editor, paint: &mut Paint, pg: Page, resp: &egui::Response) {
    let (pressed, down, at, alt, shift) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.latest_pos(), i.modifiers.alt, i.modifiers.shift));
    let Some(at) = at else { return };
    let posing = stage(ed) == Stage::Animate || paint.cast.testing;
    if posing {
        if resp.double_clicked() && reset_at(ed, paint, pg, at) {
            return;
        }
        if pressed && resp.contains_pointer() {
            paint.cast.drag = grab(ed, paint, pg, at, alt);
        }
    } else if pressed && resp.contains_pointer() {
        paint.cast.drag = grab_joint(ed, paint, pg, at);
    }
    if paint.cast.drag.is_none() {
        if resp.contains_pointer() && posing {
            hover(ui, ed, paint, pg, at);
        }
        return;
    }
    if down {
        drag_to(ed, paint, pg, at, shift);
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    } else {
        let d = paint.cast.drag.take().unwrap();
        if d.moved {
            finish(ed, paint, d);
        }
    }
}

fn handles(ed: &Editor, paint: &Paint, pg: Page) -> Option<(usize, Handles)> {
    let c = character(ed)?;
    let i = selected(ed)?;
    let pose = pose_now(ed, paint)?;
    let posed = paint.cast.puppet.as_ref()?.1.rig.pose(c, &pose);
    Some((i, Handles::of(&posed.bones[i], pose.bones[i][1], pg)))
}

/// Where the knobs of the ring and the arc are on screen.
#[cfg(test)]
pub(super) fn knobs(ed: &Editor, paint: &Paint, pg: Page) -> Option<(Pos2, Pos2)> {
    handles(ed, paint, pg).map(|(_, h)| (h.knob, h.tilt))
}

#[derive(PartialEq, Clone, Copy)]
enum Over {
    Ring,
    Arc,
    Tip,
}

fn over(h: &Handles, at: Pos2) -> Option<Over> {
    // Close together when the bone points at the viewer: the nearest one.
    let knobs = [(h.knob, Over::Ring), (h.tilt, Over::Arc), (h.tip, Over::Tip)].map(|(q, o)| (at.distance(q), o));
    if let Some((_, o)) = knobs.into_iter().filter(|k| k.0 < 11.0).min_by(|a, b| a.0.total_cmp(&b.0)) {
        return Some(o);
    }
    let near = |f: &dyn Fn(f32) -> Pos2, n: i32, span: f32| (0..=n).map(|i| f((i as f32 / n as f32 * 2.0 - 1.0) * span).distance(at)).fold(f32::MAX, f32::min);
    if near(&|y| h.ring(y), 48, 180.0) < 5.0 {
        Some(Over::Ring)
    } else if near(&|t| h.bow(t), 16, 100.0) < 6.0 {
        Some(Over::Arc)
    } else {
        None
    }
}

fn hover(ui: &egui::Ui, ed: &Editor, paint: &Paint, pg: Page, at: Pos2) {
    let icon = match handles(ed, paint, pg).and_then(|(_, h)| over(&h, at)) {
        Some(Over::Ring) => CursorIcon::ResizeHorizontal,
        Some(Over::Arc) => CursorIcon::ResizeVertical,
        Some(Over::Tip) => CursorIcon::Grab,
        None => return,
    };
    ui.ctx().set_cursor_icon(icon);
}

/// A double click on the ring or the arc puts the bone back as it was drawn.
fn reset_at(ed: &mut Editor, paint: &mut Paint, pg: Page, at: Pos2) -> bool {
    let Some((i, h)) = handles(ed, paint, pg) else { return false };
    let ch = match over(&h, at) {
        Some(Over::Ring) => 2,
        Some(Over::Arc) => 1,
        _ => return false,
    };
    paint.cast.drag = None;
    let Some(base) = pose_now(ed, paint) else { return false };
    let mut pose = base.clone();
    pose.bones[i][ch] = 0.0;
    commit(ed, paint, &base, pose);
    true
}

fn grab(ed: &mut Editor, paint: &mut Paint, pg: Page, at: Pos2, alone: bool) -> Option<Drag> {
    let base = pose_now(ed, paint)?;
    let of = |g: Grab| Some(Drag { grab: g, from: at, base: base.clone(), pose: base.clone(), moved: false });
    let q = pg.to_canvas(at);
    let pup = &paint.cast.puppet.as_ref()?.1;
    let c = character(ed)?;
    let posed = pup.rig.pose(c, &base);
    if let Some((i, h)) = handles(ed, paint, pg) {
        match over(&h, at) {
            Some(Over::Ring) => return of(Grab::Turn { bone: i, was: base.bones[i][2], yaw: h.yaw, side: h.side, reach: h.r }),
            Some(Over::Arc) => return of(Grab::Tilt { bone: i, was: base.bones[i][1], along: h.along, reach: h.long }),
            Some(Over::Tip) if c.bones[i].parent.is_some() => return of(Grab::Reach { bone: i, chain: 1, end: posed.bones[i].to }),
            _ => {}
        }
    }
    // The part under the pointer says which bone; beside the drawing, the nearest one.
    let hit = pup.hit(c, &base, [q.x, q.y]).map(|h| h.1).or_else(|| {
        let far = |b: &rig::PosedBone| to_segment(at, pg.at(b.from), pg.at(b.to));
        posed.bones.iter().enumerate().map(|(i, b)| (i, far(b))).filter(|x| x.1 < 9.0).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0)
    });
    let Some(i) = hit else {
        select(ed, None);
        return None;
    };
    let up = c.bones[i].parent.and_then(|p| c.bone_index(p));
    let leaf = !c.bones.iter().any(|b| b.parent == Some(c.bones[i].id));
    let g = match up {
        None => Grab::Whole { was: [base.get(Channel::MoveX), base.get(Channel::MoveY)] },
        // A hand or a foot: the arm or leg goes along.
        Some(p) if leaf && !alone && pup.rig.bones[p].limb && pup.rig.bones[i].limb => Grab::Reach { bone: p, chain: 2, end: posed.bones[p].to },
        Some(_) => Grab::Reach { bone: i, chain: 1, end: posed.bones[i].to },
    };
    select(ed, Some(i));
    of(g)
}

fn drag_to(ed: &Editor, paint: &mut Paint, pg: Page, at: Pos2, free: bool) {
    let Some(mut d) = paint.cast.drag.take() else { return };
    if !d.moved && at.distance(d.from) < 3.0 {
        paint.cast.drag = Some(d);
        return;
    }
    d.moved = true;
    let (Some(c), Some((_, pup))) = (character(ed), &paint.cast.puppet) else { return };
    let (q, q0) = (pg.to_canvas(at), pg.to_canvas(d.from));
    let by = q - q0;
    match &mut d.grab {
        Grab::Turn { bone, was, yaw, side, reach } => {
            let turned = (at - d.from).dot(*side) / *reach * 60.0;
            let mut v = *was + turned;
            // A drawn side pulls a little.
            if !free && let Some(s) = pup.rig.sides.iter().map(|s| rig::wrap(s.yaw - *yaw - turned)).filter(|x| x.abs() < 5.0).min_by(|a, b| a.abs().total_cmp(&b.abs())) {
                v += s;
            }
            d.pose.bones[*bone][2] = v;
        }
        Grab::Tilt { bone, was, along, reach } => {
            let v = *was + (at - d.from).dot(*along) / *reach * 62.0;
            d.pose.bones[*bone][1] = if !free && v.abs() < 3.0 { 0.0 } else { v.clamp(-170.0, 170.0) };
        }
        Grab::Reach { bone, chain, end } => {
            let goal = if *chain > 1 {
                [end[0] + by.x, end[1] + by.y]
            } else {
                // As far around the joint as the pointer went.
                let a = pup.rig.pose(c, &d.base).bones[*bone].from;
                let turn = |p: Pos2| (p.y - a[1]).atan2(p.x - a[0]);
                let (s, k) = (turn(q) - turn(q0)).sin_cos();
                let v = [end[0] - a[0], end[1] - a[1]];
                [a[0] + v[0] * k - v[1] * s, a[1] + v[0] * s + v[1] * k]
            };
            // From where it was, so it never drifts.
            for (b, ch, v) in pup.rig.reach(c, &d.base, *bone, goal, *chain) {
                d.pose.bones[b][ch] = v;
            }
        }
        Grab::Whole { was } => {
            d.pose.set(Channel::MoveX, was[0] + by.x);
            d.pose.set(Channel::MoveY, was[1] + by.y);
        }
        Grab::Joint { bone, end, was } => {
            let to = [was[0] + by.x, was[1] + by.y];
            let (bone, end) = (*bone, *end);
            let Some(j) = &mut paint.cast.joints else { return };
            // Shown at once; kept when it's let go.
            let mut c2 = c.clone();
            let f = ed.seq().drawing.frames[j.1.min(ed.seq().drawing.frames.len() - 1)].id;
            let before = j.2.clone();
            if j.2.get(bone).is_some_and(|p| p.is_some()) {
                rig::move_joint(&mut c2, &before, f, bone, end, to);
                for (k, b) in c2.bones.iter().enumerate() {
                    if let Some(p) = b.on(f).filter(|p| p.by_hand) {
                        j.2[k] = Some(*p);
                    }
                }
            }
        }
        Grab::NewBone { to, .. } => *to = [q.x, q.y],
    }
    paint.cast.drag = Some(d);
}

fn finish(ed: &mut Editor, paint: &mut Paint, d: Drag) {
    match d.grab {
        Grab::Joint { .. } => {
            let Some((_, page, at)) = paint.cast.joints.take() else { return };
            let f = ed.seq().drawing.frames[page].id;
            change(ed, None, |c| {
                for (b, p) in c.bones.iter_mut().zip(at) {
                    if let Some(p) = p.filter(|p| p.by_hand) {
                        b.place(Placed { frame: f, ..p });
                    }
                }
            });
        }
        Grab::NewBone { parent, from, to } => {
            let f = ed.seq().drawing.frames[current(ed)].id;
            let mut made = None;
            change(ed, None, |c| {
                let mut n = c.bones.len() + 1;
                while c.bone_named(&format!("Bone {n}")).is_some() {
                    n += 1;
                }
                made = c.add_bone(&format!("Bone {n}"), parent, f, from, to).ok();
            });
            paint.cast.adding = false;
            if made.is_some() {
                ed.project.view.draw.bone = made;
                ed.status = "New bone: pick it under Bone for the parts it moves".into();
            }
        }
        _ => commit(ed, paint, &d.base, d.pose),
    }
}

/// Keeps a pose: as keys at the playhead, or as the one being tried in Rig.
fn commit(ed: &mut Editor, paint: &mut Paint, base: &Pose, pose: Pose) {
    if stage(ed) != Stage::Animate {
        paint.cast.test = Some(pose);
        return;
    }
    let at = now(ed) as i64;
    change(ed, None, |c| {
        let ids: Vec<Id> = c.bones.iter().map(|b| b.id).collect();
        for (i, id) in ids.iter().enumerate() {
            for (k, ch) in Channel::BONE.into_iter().enumerate() {
                if (pose.bones[i][k] - base.bones[i][k]).abs() > 1e-3 {
                    c.set(Some(*id), ch, at, pose.bones[i][k], true);
                }
            }
        }
        for ch in Channel::WHOLE {
            if (pose.get(ch) - base.get(ch)).abs() > 1e-3 {
                c.set(None, ch, at, pose.get(ch), true);
            }
        }
    });
}

fn grab_joint(ed: &mut Editor, paint: &mut Paint, pg: Page, at: Pos2) -> Option<Drag> {
    let all = joints(ed, paint);
    let c = character(ed)?;
    let rest = Pose::rest(c.bones.len());
    let q = pg.to_canvas(at);
    let mut near: Option<(f32, usize, bool, [f32; 2])> = None;
    for (i, p) in all.iter().enumerate() {
        let Some(p) = p else { continue };
        for (end, j) in [(true, p.to), (false, p.from)] {
            let far = pg.at(j).distance(at);
            // The bone in use first, when joints are on top of each other.
            let far = if selected(ed) == Some(i) { far - 0.5 } else { far };
            if far < 12.0 && near.is_none_or(|n| far < n.0) {
                near = Some((far, i, end, j));
            }
        }
    }
    let of = |grab| Some(Drag { grab, from: at, base: rest.clone(), pose: rest.clone(), moved: false });
    if paint.cast.adding {
        let (parent, from) = near.map_or((ed.project.view.draw.bone, [q.x, q.y]), |n| (Some(c.bones[n.1].id), n.3));
        return of(Grab::NewBone { parent, from, to: from });
    }
    if let Some((_, i, end, was)) = near {
        select(ed, Some(i));
        return of(Grab::Joint { bone: i, end, was });
    }
    let hit = all.iter().enumerate().filter_map(|(i, p)| p.map(|p| (i, to_segment(at, pg.at(p.from), pg.at(p.to))))).filter(|x| x.1 < 9.0).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0);
    select(ed, hit);
    None
}

// ---------------------------------------------------------------------------------
// Bones on screen

fn draw_bone(p: &egui::Painter, a: Pos2, b: Pos2, on: bool, faint: bool) {
    let d = b - a;
    let len = d.length();
    let c = if on { theme::ON } else { Color32::from_white_alpha(if faint { 90 } else { 170 }) };
    if len > 3.0 {
        // A thin spindle, widest near its start.
        let (u, n) = (d / len, vec2(-d.y, d.x) / len);
        let w = if on { 5.0 } else { 3.2 };
        let at = a + u * (len * 0.18).min(14.0);
        let pts = [a, at + n * w, b, at - n * w];
        p.add(egui::Shape::convex_polygon(pts.to_vec(), c.gamma_multiply(if on { 0.55 } else { 0.4 }), Stroke::NONE));
        // Side by side, as a closed outline would shoot past the thin end.
        for i in 0..4 {
            p.line_segment([pts[i], pts[(i + 1) % 4]], Stroke::new(1.0, Color32::from_black_alpha(if faint { 90 } else { 170 })));
        }
    }
    p.circle(a, if on { 4.5 } else { 3.2 }, c, Stroke::new(1.0, Color32::from_black_alpha(190)));
}

fn page_bones(p: &egui::Painter, ed: &Editor, paint: &mut Paint, pg: Page) {
    let all = joints(ed, paint);
    let on = selected(ed);
    for (i, q) in all.iter().enumerate().filter(|(i, _)| Some(*i) != on).chain(all.iter().enumerate().filter(|(i, _)| Some(*i) == on)) {
        let Some(q) = q else { continue };
        let on = Some(i) == on;
        let (a, b) = (pg.at(q.from), pg.at(q.to));
        draw_bone(p, a, b, on, false);
        p.circle(b, if on { 5.5 } else { 3.2 }, if on { Color32::WHITE } else { Color32::from_white_alpha(200) }, Stroke::new(1.0, Color32::from_black_alpha(190)));
        if on && let Some(c) = character(ed) {
            tag(p, a + (b - a) * 0.5 + vec2(14.0, 0.0), &c.bones[i].name);
        }
    }
    if let Some(Drag { grab: Grab::NewBone { from, to, .. }, .. }) = &paint.cast.drag {
        draw_bone(p, pg.at(*from), pg.at(*to), true, false);
    }
}

fn tag(p: &egui::Painter, at: Pos2, text: &str) {
    let g = p.layout_no_wrap(text.into(), FontId::proportional(11.5), Color32::WHITE);
    let r = Rect::from_min_size(at - vec2(0.0, g.size().y / 2.0), g.size()).expand2(vec2(6.0, 3.0));
    p.rect_filled(r, CornerRadius::same(5), Color32::from_black_alpha(170));
    p.galley(at - vec2(0.0, g.size().y / 2.0), g, Color32::WHITE);
}

fn posed_bones(p: &egui::Painter, ed: &Editor, paint: &Paint, pg: Page) {
    let (Some(c), Some((_, pup)), Some(pose)) = (character(ed), &paint.cast.puppet, pose_now(ed, paint)) else { return };
    let posed: Posed = pup.rig.pose(c, &pose);
    let on = selected(ed);
    for (i, b) in posed.bones.iter().enumerate() {
        if Some(i) != on {
            draw_bone(p, pg.at(b.from), pg.at(b.to), false, true);
        }
    }
    let Some(i) = on else { return };
    let b = &posed.bones[i];
    draw_bone(p, pg.at(b.from), pg.at(b.to), true, false);
    let h = Handles::of(b, pose.bones[i][1], pg);
    let dark = |w: f32| Stroke::new(w, Color32::from_black_alpha(170));
    // The ring: its far half thin, and faint where no drawing is near.
    let steps = 72;
    for back in [true, false] {
        for k in 0..steps {
            let (y0, y1) = (k as f32 / steps as f32 * 360.0, (k + 1) as f32 / steps as f32 * 360.0);
            if (y0.to_radians().cos() < -0.01) != back {
                continue;
            }
            let sure = 1.0 - (pup.guess(y0) / 40.0).clamp(0.0, 1.0);
            let a = (if back { 70.0 } else { 235.0 }) * (0.25 + 0.75 * sure);
            let seg = [h.ring(y0), h.ring(y1)];
            p.line_segment(seg, dark(if back { 2.4 } else { 4.6 }));
            p.line_segment(seg, Stroke::new(if back { 1.0 } else { 2.0 }, Color32::from_white_alpha(a as u8)));
        }
    }
    // A mark at each drawn side.
    for s in &pup.rig.sides {
        let at = h.ring(s.yaw);
        let back = s.yaw.to_radians().cos() < -0.01;
        p.circle(at, 2.4, Color32::from_white_alpha(if back { 110 } else { 230 }), dark(1.0));
    }
    let bow: Vec<Pos2> = (-10..=10).map(|k| h.bow(k as f32 * 10.0)).collect();
    p.add(egui::Shape::line(bow.clone(), dark(4.6)));
    p.add(egui::Shape::line(bow, Stroke::new(2.0, Color32::from_white_alpha(200))));
    p.circle(h.bow(0.0), 2.4, Color32::WHITE, dark(1.0));
    for (at, r) in [(h.knob, 6.0), (h.tilt, 6.0)] {
        p.circle(at, r, theme::ACCENT, Stroke::new(1.5, Color32::WHITE));
    }
    if c.bones[i].parent.is_some() {
        p.circle(h.tip, 5.5, Color32::WHITE, Stroke::new(1.5, Color32::from_black_alpha(200)));
    }
    // What it is while it changes.
    if let Some(d) = paint.cast.drag.as_ref().filter(|d| d.moved) {
        let deg = |v: f32| format!("{:.0}°", rig::wrap(v));
        let text = match &d.grab {
            Grab::Turn { .. } => {
                let side = pup.rig.sides.iter().find(|s| rig::wrap(s.yaw - b.yaw).abs() < 1.0).map(|s| halos_core::character::view_name(s.yaw, 0.0));
                format!("Turn {}{}", deg(d.pose.bones[i][2]), side.map_or(String::new(), |s| format!("  {s}")))
            }
            Grab::Tilt { .. } => format!("Tilt {}", deg(d.pose.bones[i][1])),
            _ => return,
        };
        tag(p, h.mid + vec2(h.r + 60.0, -30.0), &text);
    }
}

// ---------------------------------------------------------------------------------
// Rig's bar over the pages

fn tray(ui: &mut egui::Ui, paint: &mut Paint, canvas: Rect) {
    egui::Area::new(egui::Id::unique("cast_tray")).order(egui::Order::Middle).pivot(Align2::CENTER_BOTTOM).fixed_pos(pos2(canvas.center().x, canvas.bottom() - TRAY_FROM_BOTTOM)).show(ui.ctx(), |ui| {
        bar_frame().show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                let k = &mut paint.cast;
                if pill(ui, icon::ARROWS_OUT_CARDINAL, "Joints", !k.testing && !k.adding).on_hover_text("Drag the joints to where they belong on each page").clicked() {
                    (k.testing, k.adding, k.drag) = (false, false, None);
                }
                if pill(ui, icon::BONE, "Add Bone", k.adding).on_hover_text("Drag out a bone; start on a joint to hang it there").clicked() {
                    (k.adding, k.testing, k.drag) = (true, false, None);
                }
                if pill(ui, icon::PERSON_SIMPLE_TAI_CHI, "Test Pose", k.testing).on_hover_text("Bend and turn it to see that it works; nothing is kept").clicked() {
                    (k.testing, k.adding, k.drag) = (true, false, None);
                }
                if k.testing && k.test.is_some() {
                    divider(ui);
                    if pill(ui, icon::ARROW_COUNTER_CLOCKWISE, "Reset", false).clicked() {
                        k.test = None;
                    }
                }
            });
        });
    });
}

// ---------------------------------------------------------------------------------
// Cards at the right

fn cards(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, canvas: Rect) {
    let pos = pos2(canvas.right() - 12.0, canvas.top() + 12.0);
    let moving = stage(ed) == Stage::Animate;
    let mut y = pos.y;
    if selected(ed).is_some() {
        y = card(ui, "cast_bone", pos, |ui| if moving || paint.cast.testing { pose_card(ui, ed, paint) } else { bone_card(ui, ed, paint) }).bottom() + 8.0;
    }
    if moving {
        let face = character(ed).is_some_and(|c| ed.seq().drawing.layers.iter().any(|l| matches!(c.part(l).role, Role::Eye | Role::Iris | Role::Brow) || c.part(l).role.mouth_shape().is_some()));
        if face {
            card(ui, "cast_face", pos2(pos.x, y), |ui| face_card(ui, ed, paint));
        }
    } else if !paint.cast.testing {
        let tall = (canvas.bottom() - y - 260.0).clamp(80.0, 380.0);
        card(ui, "anim_layers", pos2(pos.x, y), |ui| animation::layers(ui, ed, paint, tall, false));
    }
}

fn title(ui: &mut egui::Ui, glyph: &str, name: &str) {
    ui.label(RichText::new(format!("{glyph}  {name}")).color(theme::TEXT).strong());
    ui.add_space(4.0);
}

/// The bone in use while posing: its angles, typed exactly.
fn pose_card(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    let (Some(i), Some(base)) = (selected(ed), pose_now(ed, paint)) else { return };
    let Some(c) = character(ed) else { return };
    title(ui, icon::BONE, &c.bones[i].name.clone());
    let mut pose = base.clone();
    egui::Grid::new("cast_pose").num_columns(4).spacing([8.0, 6.0]).show(ui, |ui| {
        for (k, (ch, tip)) in [(Channel::Swing, "Drag the tip"), (Channel::Turn, "Drag the ring"), (Channel::Tilt, "Drag the arc"), (Channel::Stretch, "Longer or shorter")].into_iter().enumerate() {
            let j = Channel::BONE.iter().position(|x| *x == ch).unwrap();
            ui.label(RichText::new(ch.label()).color(theme::TEXT_DIM)).on_hover_text(tip);
            let r = ch.range();
            ui.add(egui::DragValue::new(&mut pose.bones[i][j]).range(r[0]..=r[1]).speed(0.6).fixed_decimals(0).suffix(if ch == Channel::Stretch { "%" } else { "°" }));
            if k % 2 == 1 {
                ui.end_row();
            }
        }
    });
    if pose != base {
        if stage(ed) == Stage::Animate {
            // Dragging a number is one step.
            let (at, id) = (now(ed) as i64, character(ed).unwrap().bones[i].id);
            change(ed, Some(id.0.as_u64_pair().0 ^ at as u64), |c| {
                for (k, ch) in Channel::BONE.into_iter().enumerate() {
                    if pose.bones[i][k] != base.bones[i][k] {
                        c.set(Some(id), ch, at, pose.bones[i][k], true);
                    }
                }
            });
        } else {
            paint.cast.test = Some(pose);
        }
        return;
    }
    let shown = paint.cast.puppet.as_ref().map(|(_, p)| (p.rig.pose(character(ed).unwrap(), &base).bones[i], p.guess(p.rig.pose(character(ed).unwrap(), &base).bones[i].yaw)));
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.add(egui::Button::new("Reset").fill(theme::WIDGET)).on_hover_text("As drawn (or double-click the ring or the arc)").clicked() {
            let mut p = base.clone();
            p.bones[i] = [0.0; 4];
            commit(ed, paint, &base, p);
        }
        let mirror = character(ed).is_some_and(|c| c.mirror);
        if let Some((b, far)) = shown.filter(|s| s.1 > 14.0) {
            let yaw = if mirror { rig::wrap(b.yaw).abs() } else { b.yaw.rem_euclid(360.0) }.round();
            if ui.add(egui::Button::new("Draw This Angle").fill(theme::WIDGET)).on_hover_text(format!("The nearest drawing is {far:.0}° away: add a page for {yaw:.0}°")).clicked()
                && let Some(at) = cast::add_page(ed, yaw)
            {
                set_stage(ed, &mut paint.cast, Stage::Draw);
                cast::go_to_page(ed, at);
            }
        }
    });
}

/// The bone in use in Rig: its name and how it bends.
fn bone_card(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    let Some(i) = selected(ed) else { return };
    let page = ed.seq().drawing.frames[current(ed)].id;
    let Some(c) = character(ed) else { return };
    let was = c.bones[i].clone();
    let mut b = was.clone();
    let ups: Vec<(Id, String)> = c.bones[..i].iter().map(|b| (b.id, b.name.clone())).collect();
    title(ui, icon::BONE, "Bone");
    ui.add(egui::TextEdit::singleline(&mut b.name).margin(vec2(8.0, 4.0)).desired_width(f32::INFINITY).char_limit(40)).on_hover_text("Name");
    let mut gone = false;
    let more = paint.cast.more;
    ui.add_space(4.0);
    if b.parent.is_some() {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Hangs from").color(theme::TEXT_DIM));
            let name = ups.iter().find(|u| Some(u.0) == b.parent).map_or("", |u| u.1.as_str());
            egui::ComboBox::from_id_salt("cast_parent").width(130.0).selected_text(name).show_ui(ui, |ui| {
                for (id, n) in &ups {
                    ui.selectable_value(&mut b.parent, Some(*id), n);
                }
            });
        });
        ui.checkbox(&mut b.planted, "Stays planted").on_hover_text("Its end stays where it is when the body moves, like a foot on the ground");
    }
    if ui.add(egui::Button::new(RichText::new(format!("{}  More", if more { icon::CARET_DOWN } else { icon::CARET_RIGHT })).color(theme::TEXT_DIM)).frame(false)).clicked() {
        paint.cast.more = !more;
    }
    if more {
        ui.checkbox(&mut b.smooth, "Bends like one tube").on_hover_text("An elbow or a knee. Off: it turns on top, like a toy's joint");
        ui.add_enabled_ui(b.smooth, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Softness").color(theme::TEXT_DIM));
                ui.spacing_mut().slider_width = 100.0;
                ui.add(egui::Slider::new(&mut b.softness, 0.0..=100.0).suffix("%").fixed_decimals(0));
            });
        });
        ui.horizontal(|ui| {
            let mut on = b.limit.is_some();
            if ui.checkbox(&mut on, "Limit").on_hover_text("How far it can swing").changed() {
                b.limit = on.then_some([-90.0, 90.0]);
            }
            if let Some(l) = &mut b.limit {
                ui.add(egui::DragValue::new(&mut l[0]).range(-180.0..=0.0).suffix("°").fixed_decimals(0));
                ui.add(egui::DragValue::new(&mut l[1]).range(0.0..=180.0).suffix("°").fixed_decimals(0));
            }
        });
        ui.horizontal(|ui| {
            let by_hand = b.on(page).is_some_and(|p| p.by_hand);
            if ui.add_enabled(by_hand, egui::Button::new("Suggest Again").fill(theme::WIDGET)).on_hover_text("Halos works out where it is on this page").clicked() {
                b.at.retain(|p| p.frame != page);
            }
            if b.parent.is_some() && ui.add(egui::Button::new(icon::TRASH).fill(theme::WIDGET)).on_hover_text("Remove the bone").clicked() {
                gone = true;
            }
        });
    }
    if gone {
        change(ed, None, |c| {
            c.remove_bone(was.id);
        });
        ed.project.view.draw.bone = None;
    } else if b != was && !b.name.trim().is_empty() {
        change(ed, Some(was.id.0.as_u64_pair().0 ^ 3), |c| c.bones[i] = b);
    }
}

/// Eyes, brows and mouth.
fn face_card(ui: &mut egui::Ui, ed: &mut Editor, paint: &Paint) {
    let Some(pose) = pose_now(ed, paint) else { return };
    let at = now(ed) as i64;
    let mut set: Vec<(Channel, f32)> = Vec::new();
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{}  Face", icon::SMILEY)).color(theme::TEXT).strong());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            egui::ComboBox::from_id_salt("cast_mood").width(104.0).selected_text("Expression").show_ui(ui, |ui| {
                for m in Mood::ALL {
                    if ui.selectable_label(false, m.label()).clicked() {
                        change(ed, None, |c| motion::mood(c, m, at, true));
                    }
                }
            });
        });
    });
    ui.add_space(4.0);
    ui.horizontal_top(|ui| {
        // Where the eyes look.
        let (r, resp) = ui.allocate_exact_size(vec2(74.0, 74.0), Sense::click_and_drag());
        let resp = resp.on_hover_text("Where the eyes look. Double-click: ahead");
        let p = ui.painter();
        p.rect_filled(r, CornerRadius::same(8), theme::WIDGET);
        p.line_segment([r.left_center() + vec2(8.0, 0.0), r.right_center() - vec2(8.0, 0.0)], Stroke::new(1.0, theme::BORDER));
        p.line_segment([r.center_top() + vec2(0.0, 8.0), r.center_bottom() - vec2(0.0, 8.0)], Stroke::new(1.0, theme::BORDER));
        let half = r.width() / 2.0 - 8.0;
        let at = r.center() + vec2(pose.get(Channel::LookX), pose.get(Channel::LookY)) / 100.0 * half;
        p.circle(at, 6.0, theme::ON, Stroke::new(1.0, Color32::from_black_alpha(160)));
        if resp.double_clicked() {
            set.extend([(Channel::LookX, 0.0), (Channel::LookY, 0.0)]);
        } else if resp.dragged() && let Some(q) = resp.interact_pointer_pos() {
            let v = (q - r.center()) / half * 100.0;
            set.extend([(Channel::LookX, v.x.clamp(-100.0, 100.0).round()), (Channel::LookY, v.y.clamp(-100.0, 100.0).round())]);
        }
        egui::Grid::new("cast_face").num_columns(2).spacing([8.0, 3.0]).show(ui, |ui| {
            ui.spacing_mut().slider_width = 62.0;
            for ch in [Channel::Blink, Channel::Brows, Channel::Smile, Channel::Open] {
                ui.label(RichText::new(ch.label()).size(12.0).color(theme::TEXT_DIM));
                let mut v = pose.get(ch);
                let g = ch.range();
                if ui.add(egui::Slider::new(&mut v, g[0]..=g[1]).fixed_decimals(0)).changed() {
                    set.push((ch, v.round()));
                }
                ui.end_row();
            }
        });
    });
    ui.horizontal(|ui| {
        ui.label(RichText::new("Mouth").color(theme::TEXT_DIM));
        let names = ["As Drawn", "Open", "Wide", "Round", "Closed", "Teeth"];
        let now = (pose.get(Channel::Mouth).round() as usize).min(5);
        egui::ComboBox::from_id_salt("cast_mouth").width(100.0).selected_text(names[now]).show_ui(ui, |ui| {
            for (i, n) in names.iter().enumerate() {
                if ui.selectable_label(now == i, *n).clicked() {
                    set.push((Channel::Mouth, i as f32));
                }
            }
        });
    });
    if let Some((first, _)) = set.first().copied() {
        change(ed, Some(0xFACE_0000 ^ (at as u64) << 8 ^ first as u64), |c| set.iter().for_each(|(ch, v)| c.set(None, *ch, at, *v, true)));
    }
}

// ---------------------------------------------------------------------------------
// The timeline

fn timeline(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, bar: Rect, sound: bool) {
    ui.painter().rect_filled(bar, CornerRadius::same(6), theme::PANEL);
    let inner = bar.shrink2(vec2(10.0, 6.0));
    let head = Rect::from_min_size(inner.min, vec2(inner.width(), HEAD_H));
    ui.scope_builder(egui::UiBuilder::new().max_rect(head).layout(Layout::left_to_right(Align::Center)), |ui| header(ui, ed, paint, sound));
    let rows = Rect::from_min_max(pos2(inner.left(), head.bottom() + 4.0), inner.max);
    lanes(ui, ed, paint, rows, sound);
}

fn header(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, sound: bool) {
    if round_button(ui, if ed.playing { icon::PAUSE } else { icon::PLAY }, ed.playing).on_hover_text("Play / pause (Space)").clicked() {
        ed.playing = !ed.playing;
    }
    let mode = ed.seq().drawing.play;
    let glyph = [icon::REPEAT, icon::ARROWS_LEFT_RIGHT, icon::ARROW_LINE_RIGHT][match mode {
        PlayMode::Loop => 0,
        PlayMode::PingPong => 1,
        PlayMode::Once => 2,
    }];
    if round_button(ui, glyph, false).on_hover_text(format!("{}: click to change how it plays", mode.label())).clicked() {
        let mut d = ed.seq().drawing.clone();
        let k = PlayMode::ALL.iter().position(|m| *m == mode).unwrap_or(0);
        d.play = PlayMode::ALL[(k + 1) % PlayMode::ALL.len()];
        ed.edit(Edit::SetDrawing(d));
    }
    ui.add_space(4.0);
    let Some(c) = character(ed) else { return };
    let (at, kind) = (now(ed) as i64, c.kind);
    ui.label(RichText::new(format!("Frame {}", ed.playhead_frame() + 1)).color(theme::TEXT));
    ui.label(RichText::new("/").color(theme::TEXT_DIM));
    let mut long = c.length;
    if ui.add(egui::DragValue::new(&mut long).range(1..=halos_core::character::MAX_LENGTH).speed(0.5)).on_hover_text("How long the animation is, in frames").changed() {
        change(ed, Some(0x4c45_4e47), |c| c.length = long);
    }
    ui.add_space(4.0);
    animation::fps_menu(ui, ed);
    let Some(c) = character(ed) else { return };
    let (step, blink) = (c.step, c.auto_blink);
    ui.menu_button(["On ones", "On twos", "On threes"].get(step as usize - 1).map_or_else(|| format!("On {step}s"), |s| s.to_string()), |ui| {
        for (n, name) in [(1, "On ones: smooth"), (2, "On twos: hand-drawn"), (3, "On threes: snappy"), (4, "On fours")] {
            if ui.selectable_label(step == n, name).clicked() {
                change(ed, None, |c| c.step = n);
                ui.close();
            }
        }
    })
    .response
    .on_hover_text("How many frames each pose stays");
    divider(ui);

    // Stays open for its numbers.
    let r = ui.button("Movements");
    egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(200.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        let k = &mut paint.cast.keys;
        for m in motion::for_kind(kind) {
            if row(ui, "", m.label(), &format!("{:.1} s", m.seconds())).clicked() {
                let (times, strength, rate) = (if matches!(m, Motion::Blink) { 1 } else { k.times }, k.strength / 100.0, ed.seq().rate);
                let mut said = Ok(0);
                change(ed, None, |c| said = motion::apply(c, m, at, times, strength, rate));
                match said {
                    Ok(end) => ed.status = format!("{} from frame {} to {}", m.label(), at + 1, end + 1),
                    Err(e) => ed.status = e,
                }
                ui.close();
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Times").color(theme::TEXT_DIM));
            ui.add(egui::DragValue::new(&mut k.times).range(1..=100).speed(0.1));
            ui.label(RichText::new("Strength").color(theme::TEXT_DIM));
            ui.add(egui::DragValue::new(&mut k.strength).range(10.0..=300.0).suffix("%").fixed_decimals(0));
        });
        let mut on = blink;
        if ui.checkbox(&mut on, "Blinks on its own").changed() {
            change(ed, None, |c| c.auto_blink = on);
        }
    });
    poses(ui, ed, paint, at);
    lips(ui, ed, paint, at, sound);
    let k = &mut paint.cast.keys;
    if round_button(ui, icon::CIRCLES_THREE, k.ghost).on_hover_text("See the poses before and after").clicked() {
        k.ghost = !k.ghost;
    }
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let there = character(ed).is_some_and(|c| c.key_times(None).contains(&at));
        if ui.add_enabled(there, egui::Button::new(icon::TRASH).fill(theme::WIDGET)).on_hover_text("Delete the keys here  (Del)").clicked() {
            delete_keys(ed, paint);
        }
        if ui.add(egui::Button::new(format!("{}  Key", icon::DIAMOND)).fill(theme::WIDGET)).on_hover_text("Keep the whole pose at this frame. Moving a bone makes its keys by itself").clicked() {
            change(ed, None, |c| {
                let all = c.snapshot(at as f32);
                c.put_pose(&all, at, true);
            });
        }
    });
}

fn poses(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, at: i64) {
    let r = ui.button("Poses");
    egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(210.0);
        ui.spacing_mut().item_spacing.y = 1.0;
        let k = &mut paint.cast.keys;
        if row(ui, icon::COPY, "Copy", "").clicked() {
            k.copied = character(ed).map(|c| c.snapshot(at as f32)).unwrap_or_default();
            ed.status = "Copied the pose".into();
            ui.close();
        }
        let mut put: Option<Vec<(Option<Id>, Channel, f32)>> = None;
        ui.add_enabled_ui(!k.copied.is_empty(), |ui| {
            if row(ui, icon::CLIPBOARD_TEXT, "Paste", "").clicked() {
                put = Some(k.copied.clone());
            }
        });
        if row(ui, icon::FLIP_HORIZONTAL, "Mirror", "").on_hover_text("Left becomes right").clicked() {
            put = character(ed).map(|c| c.mirrored_pose(&c.snapshot(at as f32)));
        }
        if row(ui, icon::ARROW_COUNTER_CLOCKWISE, "As Drawn", "").clicked() {
            put = character(ed).map(|c| c.snapshot(at as f32).into_iter().map(|(b, ch, _)| (b, ch, ch.rest())).collect());
        }
        let kept: Vec<SavedPose> = character(ed).map(|c| c.poses.clone()).unwrap_or_default();
        if !kept.is_empty() {
            heading(ui, "Kept");
            for p in &kept {
                ui.horizontal(|ui| {
                    let w = ui.available_width() - 28.0;
                    ui.allocate_ui(vec2(w, 24.0), |ui| {
                        ui.set_width(w);
                        if row(ui, icon::PERSON_SIMPLE, &p.name, "").clicked() {
                            put = Some(p.values.clone());
                        }
                    });
                    if ui.add(egui::Button::new(RichText::new(icon::X).color(theme::TEXT_DIM)).frame(false)).on_hover_text("Forget this pose").clicked() {
                        change(ed, None, |c| c.poses.retain(|q| q.name != p.name));
                    }
                });
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut k.pose_name).hint_text("Name").margin(vec2(8.0, 4.0)).desired_width(118.0).char_limit(40));
            let name = k.pose_name.trim().to_string();
            if ui.add_enabled(!name.is_empty(), egui::Button::new("Keep")).on_hover_text("Keeps this pose to use again").clicked() {
                change(ed, None, |c| {
                    let values = c.snapshot(at as f32);
                    c.poses.retain(|p| p.name != name);
                    c.poses.push(SavedPose { name, values });
                });
                k.pose_name.clear();
            }
        });
        if let Some(v) = put {
            change(ed, None, |c| {
                // Bones the pose rests come back too.
                for (b, ch, x) in v {
                    if b.is_none_or(|b| c.bone(b).is_some()) && (c.value(b, ch, at as f32) - x).abs() > 1e-3 {
                        c.set(b, ch, at, x, true);
                    }
                }
            });
            ui.close();
        }
    });
}

fn lips(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, at: i64, sound: bool) {
    let r = ui.button("Talk");
    egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(220.0);
        if row(ui, icon::MUSIC_NOTES_PLUS, "Add Sound…", "").clicked() {
            animation::add_sound_dialog(ed);
            ui.close();
        }
        ui.add_enabled_ui(sound, |ui| {
            if row(ui, icon::WAVEFORM, "Follow the Sound", "").on_hover_text("The mouth opens as loud as the voice").clicked() {
                match halos_agent::character_tools::loudness(ed.seq(), &ed.project.media) {
                    Ok(db) => {
                        let mut n = 0;
                        change(ed, None, |c| {
                            c.length = c.length.max(db.len() as i64).min(halos_core::character::MAX_LENGTH);
                            n = motion::talk_loudness(c, &db, 0);
                        });
                        ed.status = if n > 0 { "The mouth follows the sound".into() } else { "That sound is silent".into() };
                    }
                    Err(e) => ed.status = e,
                }
                ui.close();
            }
        });
        heading(ui, "Or type what it says");
        let k = &mut paint.cast.keys;
        ui.add(egui::TextEdit::multiline(&mut k.words).margin(vec2(8.0, 4.0)).desired_rows(2).desired_width(f32::INFINITY));
        if ui.horizontal(|ui| accent_button(ui, "Speak")).inner && !k.words.trim().is_empty() {
            let rate = ed.seq().rate;
            let words = motion::spread(&k.words, None);
            change(ed, None, |c| {
                motion::talk(c, &words, at, rate);
            });
            ui.close();
        }
    });
}

/// Deletes the keys picked on the timeline, or all of them at the playhead.
pub(super) fn delete_keys(ed: &mut Editor, paint: &mut Paint) {
    let at = now(ed) as i64;
    let picked = paint.cast.keys.picked.take();
    change(ed, None, |c| {
        let whole = c.clone();
        match picked {
            Some((g, t)) => c.remove_keys(t, Some(&|k| Group::of(&whole, k) == g)),
            None => c.remove_keys(at, None),
        };
    });
}

fn lanes(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, area: Rect, sound: bool) {
    let Some(c) = character(ed).cloned() else { return };
    let k = &mut paint.cast.keys;
    let field = Rect::from_min_max(pos2(area.left() + NAMES_W, area.top()), area.max);
    let all = c.length as f32;
    if k.span <= 0.0 || k.span >= all {
        (k.from, k.span) = (0.0, 0.0);
    }
    // The wheel zooms around the pointer; Shift+wheel moves along.
    let over = ui.rect_contains_pointer(field);
    if over {
        let (y, x, at) = ui.input(|i| (i.smooth_scroll_delta.y, i.smooth_scroll_delta.x, i.pointer.latest_pos()));
        let span = if k.span > 0.0 { k.span } else { all };
        if y != 0.0 && let Some(at) = at {
            let u = ((at.x - field.left()) / field.width()).clamp(0.0, 1.0);
            let new = (span * (-y / 300.0).exp()).clamp(8.0f32.min(all), all);
            k.from = (k.from + (span - new) * u).clamp(0.0, all - new);
            k.span = new;
        } else if x != 0.0 {
            k.from = (k.from - x / field.width() * span).clamp(0.0, all - span);
            k.span = span;
        }
    }
    let span = if k.span > 0.0 { k.span } else { all.max(1.0) };
    let from = k.from;
    // A frame's marks are in its middle.
    let per = (field.width() - 8.0) / span;
    let x = |f: f32| field.left() + 4.0 + (f + 0.5 - from) * per;
    let frame = |px: f32| (((px - field.left() - 4.0) / per + from).floor() as i64).clamp(0, c.length - 1);
    let p = ui.painter_at(area);
    let clip = ui.painter_at(field);

    // The ruler: drag to move the playhead.
    let ruler = Rect::from_min_size(field.min, vec2(field.width(), RULER_H));
    let resp = ui.interact(ruler, egui::Id::unique("cast_ruler"), Sense::click_and_drag());
    clip.rect_filled(ruler, CornerRadius::same(3), theme::TABS);
    let every = [1.0, 2.0, 5.0, 10.0, 12.0, 24.0, 48.0, 120.0, 240.0, 600.0, 1200.0, 2400.0, 6000.0].into_iter().find(|s| s * per >= 44.0).unwrap_or(12000.0);
    let mut f = (from / every).floor() * every;
    while f < from + span {
        clip.line_segment([pos2(x(f), ruler.bottom() - 5.0), pos2(x(f), ruler.bottom())], Stroke::new(1.0, theme::TEXT_DIM));
        clip.text(pos2(x(f) + 3.0, ruler.center().y), Align2::LEFT_CENTER, format!("{}", f as i64 + 1), FontId::proportional(10.0), theme::TEXT_DIM);
        f += every;
    }
    if (resp.dragged() || resp.clicked() || resp.is_pointer_button_down_on())
        && let Some(q) = resp.interact_pointer_pos()
    {
        ed.playing = false;
        ed.playhead = frame(q.x) as f64;
    }

    let k = &mut paint.cast.keys;
    let mut go = None;
    for (i, g) in Group::ALL.into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(area.left(), ruler.bottom() + i as f32 * ROW_H), vec2(area.width(), ROW_H));
        if i % 2 == 0 {
            p.rect_filled(r, 0.0, Color32::from_white_alpha(4));
        }
        p.text(pos2(r.left() + 2.0, r.center().y), Align2::LEFT_CENTER, g.label(), FontId::proportional(11.0), theme::TEXT_DIM);
        let times = c.key_times(Some(&|t| Group::of(&c, t) == g));
        if times.len() > 1 {
            clip.line_segment([pos2(x(times[0] as f32), r.center().y), pos2(x(*times.last().unwrap() as f32), r.center().y)], Stroke::new(1.0, theme::BORDER));
        }
        let mut last = f32::MIN;
        for t in times {
            let picked = k.picked == Some((g, t));
            let shown = if picked { k.to.unwrap_or(t) } else { t };
            let at = pos2(x(shown as f32), r.center().y);
            // Keys closer than a pixel or two are one mark.
            if at.x < field.left() - 6.0 || at.x > field.right() + 6.0 || (at.x - last < 2.0 && !picked) {
                continue;
            }
            last = at.x;
            let hit = Rect::from_center_size(at, vec2((per * 0.9).clamp(4.0, 12.0), ROW_H));
            let resp = ui.interact(hit, egui::Id::unique(("cast_key", i, t)), Sense::click_and_drag());
            if resp.clicked() || resp.drag_started() {
                k.picked = Some((g, t));
                go = Some(t);
            }
            if resp.dragged() && let Some(q) = resp.interact_pointer_pos() {
                k.to = Some(frame(q.x));
            }
            if resp.drag_stopped() {
                if let Some(to) = k.to.take().filter(|to| *to != t) {
                    k.picked = Some((g, to));
                    go = Some(to);
                    change(ed, None, |c| {
                        let whole = c.clone();
                        c.move_keys(t, to, Some(&|k| Group::of(&whole, k) == g));
                    });
                }
                k.to = None;
            }
            let s = if picked { 5.0 } else { 4.0 };
            let color = if picked { theme::ACCENT } else if resp.hovered() { Color32::WHITE } else { Color32::from_rgb(190, 186, 178) };
            clip.add(egui::Shape::convex_polygon(vec![at - vec2(0.0, s), at + vec2(s, 0.0), at + vec2(0.0, s), at - vec2(s, 0.0)], color, Stroke::NONE));
        }
    }
    if let Some(t) = go {
        ed.playing = false;
        ed.playhead = t as f64;
    }
    let mut bottom = ruler.bottom() + 5.0 * ROW_H;
    if sound {
        let row = Rect::from_min_size(pos2(field.left(), bottom + 3.0), vec2(field.width(), SOUND_H - 6.0));
        bottom = row.bottom();
        p.text(pos2(area.left() + 2.0, row.center().y), Align2::LEFT_CENTER, "Sound", FontId::proportional(11.0), theme::TEXT_DIM);
        let clips: Vec<_> = animation::sound_clips(ed).cloned().collect();
        for s in clips {
            let r = Rect::from_min_max(pos2(x(s.start as f32 - 0.5), row.top()), pos2(x((s.start + s.duration) as f32 - 0.5), row.bottom()));
            clip.rect_filled(r, CornerRadius::same(4), Color32::from_rgb(58, 54, 48));
            let peaks = crate::timeline::clip_peaks(ed, &s);
            crate::timeline::draw_waveform(&clip, &s, r, Color32::from_rgb(214, 200, 176), peaks.as_deref().map(|v| v.as_slice()), ed.seq().rate, r.center().y);
            ui.interact(r.intersect(row), egui::Id::unique(("cast_sound", s.id)), Sense::click()).context_menu(|ui| {
                if ui.button(format!("{}  Remove Sound", icon::TRASH)).clicked() {
                    ed.edit(Edit::RemoveClip { clip: s.id });
                    ui.close();
                }
            });
        }
    }
    let at = x(ed.playhead_frame() as f32);
    clip.line_segment([pos2(at, ruler.top()), pos2(at, bottom)], Stroke::new(1.5, theme::ACCENT));
    clip.add(egui::Shape::convex_polygon(vec![pos2(at - 5.0, ruler.top()), pos2(at + 5.0, ruler.top()), pos2(at, ruler.top() + 8.0)], theme::ACCENT, Stroke::NONE));
}
