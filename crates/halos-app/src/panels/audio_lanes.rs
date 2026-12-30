//! The tracks of the Audio Edit page: the ruler, the headers, and the sounds with their
//! waves, pitches, fades and lines; and what the mouse does with them.

use egui::{Align, Align2, Color32, CornerRadius, FontId, Layout, Mesh, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};
use egui_phosphor::regular as icon;
use halos_audio::filters::S;
use halos_audio::pcm::PEAK;
use halos_audio::spectrum;
use halos_core::Id;
use halos_core::sound::*;
use halos_core::sound_fx::bend;

use super::animation::TRAY_H;
use super::audio::{Clock, GAP, HEADER_W, Page, RULER_H, Tool};
use super::audio_act::{Area, line_place, line_value};
use super::audio_look::{color as tint, track_glyph, wave_in};
use super::audio_panels::Panel;
use super::audio_side as side;
use crate::theme;

/// How near the mouse has to be to an edge, a point or a fade, in points.
const NEAR: f32 = 7.0;
const NAME_H: f32 = 18.0;

/// What is being dragged.
#[derive(Debug, Clone)]
pub enum Grab {
    /// Sounds: where each was (track, start), the one under the mouse, and where the mouse
    /// took it.
    Move { was: Vec<(Id, usize, f64)>, lead: Id, at: f64 },
    /// One end of a sound, trimmed or (`stretch`) made longer. How it was.
    End { was: Box<Sound>, left: bool, stretch: bool },
    Fade { id: Id, left: bool },
    Range { from: f64, track: usize },
    /// Sounds under a box; the ones picked before it.
    Box { from: Pos2, had: Vec<Id> },
    Point { track: Id, of: LineOf, at: f64 },
    /// Drawing around something in the pitches of a sound: (second of the file, Hz).
    Around { sound: Id, path: Vec<(f64, f32)> },
    Track(Id),
    Mark(usize),
}

/// Seconds to points and back.
#[derive(Clone, Copy)]
pub struct Scale {
    pub left: f32,
    pub from: f64,
    pub per_s: f64,
}

impl Scale {
    /// Far outside it stays just outside, so nothing is drawn miles wide.
    pub fn x(&self, t: f64) -> f32 {
        (self.left as f64 + ((t - self.from) * self.per_s).clamp(-6000.0, 20000.0)) as f32
    }

    pub fn t(&self, x: f32) -> f64 {
        (self.from + (x - self.left) as f64 / self.per_s).max(0.0)
    }

    /// Seconds in so many points.
    pub fn secs(&self, points: f32) -> f64 {
        points as f64 / self.per_s
    }
}

impl Page {
    /// The most it zooms in: single samples.
    pub fn most(&self) -> f64 {
        (self.room * 48000.0 * 12.0 / 900.0).max(2.0)
    }

    /// Zooms around the playhead when it can be seen, or else the middle.
    pub fn zoom_by(&mut self, k: f64) {
        let shown = self.room / self.zoom;
        let u = ((self.playhead - self.from) / shown).clamp(0.0, 1.0);
        let u = if (self.from..self.from + shown).contains(&self.playhead) { u } else { 0.5 };
        let t = self.from + shown * u;
        self.zoom = (self.zoom * k).clamp(1.0, self.most());
        self.from = t - self.room / self.zoom * u;
    }

    /// How many seconds are "all": a little more than there is, and still while dragging.
    fn make_room(&mut self, held: bool) {
        let mut want = (self.length() * 1.06).max(20.0);
        if self.recording() {
            want = want.max(self.playhead + 10.0);
        }
        let now = self.room;
        if self.grab.is_some() {
            // What is dragged past the end makes room, and nothing gets narrower under the
            // mouse; let go, it all shows again if it did before.
            if want > now {
                self.whole |= self.zoom < 1.001;
                (self.room, self.zoom) = (want, self.zoom * want / now);
            }
            return;
        }
        if !held && std::mem::take(&mut self.whole) {
            (self.room, self.zoom) = (want, 1.0);
            return;
        }
        if held && !self.recording() || (want - now).abs() < now * 0.004 || self.recording() && want < now {
            return;
        }
        self.room = if self.recording() { want * 1.3 } else { want };
        // What is on screen stays as wide as it is.
        if self.zoom > 1.001 {
            self.zoom = (self.zoom * self.room / now).clamp(1.0, self.most());
        }
    }

    pub fn track_at(&self, y: f32) -> usize {
        (((y - self.rows.0) / self.rows.1).max(0.0) as usize).min(self.doc.tracks.len().saturating_sub(1))
    }

    /// Where something dragged to `t` stops.
    pub fn stop_at(&mut self, t: f64, near: f64, skip: &[Id]) -> f64 {
        self.snapped = None;
        if !self.snap {
            return t;
        }
        let playhead = if self.playing() { -1.0 } else { self.playhead };
        let to = self.doc.snap(t, near, skip, playhead, self.clock == Clock::Bars);
        if to != t {
            self.snapped = Some(to);
        }
        to
    }

    /// The first and last moment a sound can start and end, as far as its file goes.
    pub fn limits(&mut self, s: &Sound) -> (f64, f64) {
        if s.repeat {
            return (0.0, f64::INFINITY);
        }
        let mut files = vec![(s.media, s.offset)];
        if !s.takes.is_empty() {
            files = s.takes.iter().map(|k| (k.media, k.offset)).collect();
        }
        let (mut before, mut after) = (f64::INFINITY, f64::INFINITY);
        for (media, offset) in files {
            before = before.min(offset);
            if let Ok(p) = self.pcm(media) {
                after = after.min((p.secs() - offset - s.len * s.rate()).max(0.0));
            }
        }
        let (b, a) = if s.reverse { (after, before) } else { (before, after) };
        ((s.start - b / s.rate()).max(0.0), s.end() + a / s.rate())
    }

    fn locked(&self, id: Id) -> bool {
        self.doc.find(id).is_none_or(|(t, k)| self.doc.tracks[t].locked || self.doc.tracks[t].sounds[k].locked)
    }
}

/// A stretch of a sound that is read from one file, straight on.
pub struct Seg {
    /// Seconds of the edit.
    pub a: f64,
    pub b: f64,
    pub media: Id,
    /// The second of the file at `a`, and seconds of the file per second heard (backwards:
    /// below 0).
    pub from: f64,
    pub rate: f64,
}

/// What a sound reads, piece by piece: its takes, and its file again when it repeats.
pub fn segs(s: &Sound, secs: impl Fn(Id) -> Option<f64>) -> Vec<Seg> {
    let mut out = Vec::new();
    let one = [(1.0f32, usize::MAX)];
    let parts: &[(f32, usize)] = if s.takes.is_empty() || s.parts.is_empty() { &one } else { &s.parts };
    let (r, mut u0) = (s.rate(), 0.0f64);
    for (u1, k) in parts {
        let (media, offset) = s.takes.get(*k).map_or((s.media, s.offset), |t| (t.media, t.offset));
        let (a, b) = (s.start + u0 * s.len, s.start + *u1 as f64 * s.len);
        u0 = *u1 as f64;
        // Seconds heard until its file begins again.
        let again = secs(media).filter(|_| s.repeat).map(|f| (f - offset).max(0.05) / r).unwrap_or(f64::INFINITY);
        let mut t = a;
        while t < b - 1e-9 && out.len() < 2000 {
            let turn = ((t - s.start) / again + 1e-9).floor().max(0.0);
            let turn = if turn.is_finite() { turn } else { 0.0 };
            let into = if again.is_finite() { t - s.start - turn * again } else { t - s.start };
            let end = if again.is_finite() { b.min(s.start + (turn + 1.0) * again) } else { b };
            let (from, rate) = if s.reverse { (offset + (s.len - into) * r, -r) } else { (offset + into * r, r) };
            out.push(Seg { a: t, b: end, media, from, rate });
            t = end;
        }
    }
    out
}

pub fn lanes(ui: &mut egui::Ui, page: &mut Page, area: Rect) {
    let wave = Rect::from_min_max(pos2(area.left() + HEADER_W + GAP, area.top()), area.max);
    if wave.width() < 40.0 {
        return;
    }
    let (held, mouse) = ui.input(|i| (i.pointer.any_down(), i.pointer.hover_pos()));
    page.make_room(held);
    let fit = wave.width() as f64 / page.room;
    // The wheel moves along (with Shift, or sideways) and zooms (with Ctrl) around the mouse.
    if let Some(at) = mouse.filter(|p| wave.contains(*p) && ui.ctx().layer_id_at(*p).is_none_or(|l| l == ui.layer_id())) {
        let (zoom, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta()));
        if zoom != 1.0 {
            let s = Scale { left: wave.left(), from: page.from, per_s: fit * page.zoom };
            let t = s.t(at.x);
            page.zoom = (page.zoom * zoom as f64).clamp(1.0, page.most());
            page.from = t - (at.x - wave.left()) as f64 / (fit * page.zoom);
        }
        page.from -= scroll.x as f64 / (fit * page.zoom);
    }
    // Dragged past the edge: it moves along.
    if held
        && page.zoom > 1.0
        && (page.grab.is_some() || page.scrub)
        && !matches!(page.grab, Some(Grab::Track(_)))
        && let Some(at) = mouse
    {
        let over = (at.x - wave.right()).max(0.0) - (wave.left() - at.x).max(0.0);
        if over != 0.0 {
            let dt = ui.input(|i| i.stable_dt).min(0.1) as f64;
            page.from += (over.clamp(-120.0, 120.0) * 8.0) as f64 * dt / (fit * page.zoom);
            ui.ctx().request_repaint();
        }
    }
    let shown = page.room / page.zoom;
    if page.follow && page.playing() && !held && !(page.from..page.from + shown * 0.94).contains(&page.playhead) {
        page.from = page.playhead - shown * 0.06;
    }
    page.from = page.from.clamp(0.0, page.room - shown);
    let s = Scale { left: wave.left(), from: page.from, per_s: fit * page.zoom };

    page.scale = Some(s);
    ruler(ui, page, Rect::from_min_size(wave.min, vec2(wave.width(), RULER_H)), s);
    // Over the headers: how many there are, and a new one.
    let head = Rect::from_min_size(area.min, vec2(HEADER_W, RULER_H));
    let n = page.doc.tracks.len();
    ui.painter().text(head.left_center() + vec2(4.0, 0.0), Align2::LEFT_CENTER, if n == 1 { "1 track".into() } else { format!("{n} tracks") }, FontId::proportional(12.0), theme::TEXT_DIM);
    let plus = ui.put(Rect::from_min_size(head.right_top() - vec2(30.0, -7.0), vec2(28.0, 22.0)), egui::Button::new(RichText::new(icon::PLUS).size(13.0))).on_hover_text("New track");
    egui::Popup::menu(&plus).show(|ui| side::track_menu(ui, page));

    // Tracks share the height there is, within reason; more of them scroll.
    let room = Rect::from_min_max(pos2(area.left(), area.top() + RULER_H + GAP), area.max);
    let under_tray = if page.tray { TRAY_H + 20.0 } else { 10.0 };
    let n = page.doc.tracks.len() as f32;
    let row_h = (((room.height() - under_tray) / n - GAP).clamp(58.0, 116.0) * page.tall).max(58.0);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(room));
    let bars = egui::ScrollArea::vertical().id_salt("audio_tracks").auto_shrink([false, false]).scroll_source(egui::scroll_area::ScrollSource { drag: egui::scroll_area::DragScroll::Never, ..Default::default() }).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
    bars.show(&mut inner, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        page.rows = (ui.cursor().top(), row_h + GAP);
        for i in 0..page.doc.tracks.len() {
            let (row, _) = ui.allocate_exact_size(vec2(room.width(), row_h + GAP), Sense::hover());
            if !row.intersects(room) && page.grab.is_none() {
                continue;
            }
            let row = Rect::from_min_size(row.min, vec2(row.width(), row_h));
            header(ui, page, i, Rect::from_min_size(row.min, vec2(HEADER_W, row_h)));
            lane(ui, page, i, Rect::from_min_max(pos2(wave.left(), row.top()), row.max), s);
        }
        ui.allocate_space(vec2(1.0, under_tray));
    });
    drag(ui, page, s);

    // The picked part and the playhead run over every track.
    let p = ui.painter().with_clip_rect(wave.intersect(ui.clip_rect()));
    let bottom = (page.rows.0 + n * (row_h + GAP) - GAP).min(area.bottom());
    if let Some((a, b)) = page.range {
        let tracks: Vec<usize> = if page.span.is_empty() { (0..page.doc.tracks.len()).collect() } else { page.span.clone() };
        for i in tracks {
            let top = page.rows.0 + i as f32 * page.rows.1;
            let r = Rect::from_min_max(pos2(s.x(a), top.max(room.top())), pos2(s.x(b), (top + row_h).min(bottom)));
            if r.height() > 0.0 {
                p.rect_filled(r, CornerRadius::ZERO, Color32::from_white_alpha(26));
                for x in [r.left(), r.right()] {
                    p.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], Stroke::new(1.0, theme::ON));
                }
            }
        }
        // And where it is, on the ruler.
        p.rect_filled(Rect::from_min_max(pos2(s.x(a), wave.top() + RULER_H - 3.0), pos2(s.x(b), wave.top() + RULER_H)), CornerRadius::same(1), Color32::from_white_alpha(120));
    }
    if page.marks {
        // Down over the tracks only while working on them.
        for m in page.doc.marks.iter().filter(|_| page.panel == Some(Panel::Markers)) {
            let x = s.x(m.at);
            p.line_segment([pos2(x, wave.top() + RULER_H), pos2(x, bottom)], Stroke::new(1.0, Color32::from_white_alpha(if m.kind == MarkKind::Marker { 30 } else { 60 })));
        }
    }
    if let (Some(Grab::Box { from, .. }), Some(at)) = (&page.grab, mouse) {
        let r = Rect::from_two_pos(*from, at);
        p.rect(r, CornerRadius::same(2), Color32::from_white_alpha(14), Stroke::new(1.0, theme::TEXT_DIM), StrokeKind::Inside);
    }
    if let Some(t) = page.snapped.filter(|_| page.grab.is_some()) {
        p.line_segment([pos2(s.x(t), wave.top() + RULER_H), pos2(s.x(t), bottom)], Stroke::new(1.0, theme::ON));
    }
    let x = s.x(page.playhead);
    p.line_segment([pos2(x, wave.top() + 18.0), pos2(x, bottom)], Stroke::new(1.5, theme::ACCENT));
    let top = wave.top() + 16.0;
    p.add(egui::Shape::convex_polygon(vec![pos2(x - 6.0, top), pos2(x + 6.0, top), pos2(x + 6.0, top + 7.0), pos2(x, top + 14.0), pos2(x - 6.0, top + 7.0)], theme::ACCENT, Stroke::NONE));
}

fn ruler(ui: &mut egui::Ui, page: &mut Page, r: Rect, s: Scale) {
    let resp = ui.interact(r, egui::Id::unique("audio_ruler"), Sense::click_and_drag());
    if let Some(at) = resp.interact_pointer_pos().filter(|_| page.grab.is_none() && !page.recording()) {
        let t = page.stop_at(s.t(at.x), s.secs(5.0), &[]);
        if resp.drag_stopped() || resp.clicked() {
            page.scrub = false;
            page.go(t);
        } else {
            page.scrub = true;
            page.playhead = t.min(page.length());
        }
    }
    let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    if page.looped {
        let (a, b) = page.range.unwrap_or((0.0, page.length()));
        p.rect_filled(Rect::from_min_max(pos2(s.x(a), r.top() + 12.0), pos2(s.x(b), r.top() + 15.0)), CornerRadius::same(2), theme::ON);
    }
    if page.marks {
        marks(ui, page, r, s, &p);
    }
    // A label about every 90 points, at a round number of seconds or bars.
    let bars = page.clock == Clock::Bars;
    let unit = if bars { 240.0 / page.doc.tempo.max(1.0) as f64 } else { 1.0 };
    let steps: &[f64] = if bars { &[0.25, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0, 512.0] } else { &[0.0001, 0.0002, 0.0005, 0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0] };
    let step = steps.iter().map(|k| k * unit).find(|k| k * s.per_s >= 88.0).unwrap_or(7200.0);
    let digits = if step >= 1.0 { 0 } else if step >= 0.01 { 2 } else { 4 };
    let mut i = (s.from / step).floor() as u64;
    while s.x(i as f64 * step) < r.right() {
        let t = i as f64 * step;
        for k in 0..4 {
            let x = s.x(t + step * k as f64 / 4.0);
            p.line_segment([pos2(x, r.bottom() - if k == 0 { 8.0 } else { 4.0 }), pos2(x, r.bottom())], Stroke::new(1.0, theme::WIDGET_HOVER));
        }
        let label = if bars {
            let beat = (t / unit * 4.0).round() as u64;
            if beat.is_multiple_of(4) { format!("{}", beat / 4 + 1) } else { format!("{}.{}", beat / 4 + 1, beat % 4 + 1) }
        } else {
            let (m, sec) = ((t + 1e-6) as u64 / 60, (t + 1e-6) % 60.0);
            let m = if m >= 60 { format!("{}:{:02}", m / 60, m % 60) } else { format!("{m}") };
            if digits == 0 { format!("{m}:{:02}", sec as u64) } else { format!("{m}:{sec:0w$.digits$}", w = digits + 3) }
        };
        p.text(pos2(s.x(t) + 5.0, r.bottom() - 13.0), Align2::LEFT_CENTER, label, FontId::proportional(11.0), theme::TEXT_DIM);
        i += 1;
    }
}

/// Flags along the top of the ruler; chapters have their names, as far as the next one.
fn marks(ui: &mut egui::Ui, page: &mut Page, r: Rect, s: Scale, p: &egui::Painter) {
    let mut go = None;
    let mut gone = None;
    for (i, m) in page.doc.marks.iter().enumerate() {
        let x = s.x(m.at);
        if m.len > 0.0 {
            p.rect_filled(Rect::from_min_max(pos2(x, r.bottom() - 3.0), pos2(s.x(m.at + m.len), r.bottom())), CornerRadius::same(1), theme::TEXT_DIM);
        }
        let b = Rect::from_min_size(pos2(x, r.top()), vec2(11.0, 11.0));
        if !r.contains(b.center()) {
            continue;
        }
        let c = if m.kind == MarkKind::Chapter { theme::ON } else { theme::TEXT_DIM };
        p.add(egui::Shape::convex_polygon(vec![b.left_top(), b.right_top(), pos2(b.right() - 3.0, b.center().y), b.right_bottom(), b.left_bottom()], c, Stroke::NONE));
        p.line_segment([b.left_top(), pos2(x, r.bottom())], Stroke::new(1.0, c));
        let next = page.doc.marks[i + 1..].iter().find(|n| s.x(n.at) > b.right()).map_or(r.right(), |n| s.x(n.at)).min(r.right());
        let room = next - b.right() - 8.0;
        if m.kind == MarkKind::Chapter && room > 24.0 {
            let mut job = egui::text::LayoutJob::simple_singleline(m.name.clone(), FontId::proportional(10.5), c);
            job.wrap = egui::text::TextWrapping::truncate_at_width(room);
            let text = p.layout_job(job);
            p.galley(pos2(b.right() + 4.0, b.center().y - text.size().y / 2.0), text, c);
        }
        let resp = ui.interact(b, egui::Id::unique(("audio_marker", i)), Sense::click_and_drag()).on_hover_text(format!("{}\nDrag to move, right-click to remove", m.name));
        if resp.clicked() {
            go = Some(m.at);
        }
        if resp.secondary_clicked() {
            gone = Some(i);
        }
        if resp.drag_started() {
            page.grab = Some(Grab::Mark(i));
        }
    }
    if let Some(t) = go {
        page.go(t);
    }
    if let Some(i) = gone {
        page.doc.marks.remove(i);
    }
}

/// A small lettered switch.
pub fn letter(ui: &mut egui::Ui, text: &str, on: &mut bool, lit: (Color32, Color32), tip: &str) {
    let (r, resp) = ui.allocate_exact_size(vec2(22.0, 20.0), Sense::click());
    let fill = if *on { lit.0 } else if resp.hovered() { theme::WIDGET_HOVER } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(r, CornerRadius::same(5), fill);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, text, FontId::proportional(11.5), if *on { lit.1 } else { theme::TEXT_DIM });
    if resp.on_hover_text(tip).clicked() {
        *on = !*on;
    }
}

/// Mute, play alone, and ready to record.
pub fn switches(ui: &mut egui::Ui, t: &mut SoundTrack, record: bool) {
    let on = (theme::ON, theme::ON_INK);
    letter(ui, "M", &mut t.mute, on, "Mute");
    letter(ui, "S", &mut t.solo, on, "Solo: hear only this");
    if record && !t.group {
        letter(ui, icon::RECORD, &mut t.armed, (theme::ACCENT, Color32::WHITE), "Ready to record");
    }
}

/// A name being changed in place. True once it is done.
fn renaming(ui: &mut egui::Ui, r: Rect, text: &mut String) -> bool {
    let id = egui::Id::unique("audio_rename");
    let resp = ui.put(r, egui::TextEdit::singleline(text).id(id).font(FontId::proportional(12.5)).margin(egui::Margin::symmetric(4, 2)));
    if !resp.has_focus() && !resp.lost_focus() {
        resp.request_focus();
    }
    resp.lost_focus()
}

fn header(ui: &mut egui::Ui, page: &mut Page, i: usize, r: Rect) {
    let id = page.doc.tracks[i].id;
    let resp = ui.interact(r, egui::Id::unique(("audio_header", id)), Sense::click_and_drag());
    if resp.clicked() || resp.secondary_clicked() {
        page.pick(i, None);
    }
    if resp.double_clicked() {
        page.rename = Some((id, page.doc.tracks[i].name.clone()));
    }
    if resp.drag_started() {
        page.pick(i, None);
        page.grab = Some(Grab::Track(id));
    }
    egui::Popup::context_menu(&resp).show(|ui| side::track_items(ui, page, i));
    let picked = page.track == i;
    let heard = page.heard(i);
    let level = page.level(i);
    let up = page.doc.tracks[i].into.and_then(|g| page.doc.tracks.iter().find(|t| t.id == g)).map(|g| tint(g.tint()));
    let t = &mut page.doc.tracks[i];
    let color = tint(t.tint());
    let fill = if picked { theme::WIDGET } else if resp.hovered() || resp.dragged() { Color32::from_gray(35) } else { theme::PANEL };
    ui.painter().rect_filled(r, CornerRadius::same(8), fill);
    if let Some(c) = up {
        // In a group: its color along the edge.
        ui.painter().rect_filled(Rect::from_min_max(r.min + vec2(1.0, 8.0), pos2(r.left() + 3.5, r.bottom() - 8.0)), CornerRadius::same(1), c);
    }
    let top = r.top() + (r.height() - 50.0) / 2.0;
    ui.painter().text(pos2(r.left() + 18.0, top + 11.0), Align2::CENTER_CENTER, track_glyph(t), FontId::proportional(16.0), if heard { color } else { theme::TEXT_DIM });
    let small = format!("{}{}", if t.locked { icon::LOCK_SIMPLE } else { "" }, if t.frozen { icon::SNOWFLAKE } else { "" });
    if page.rename.as_ref().is_some_and(|n| n.0 == id) {
        let text = &mut page.rename.as_mut().expect("just looked").1;
        if renaming(ui, Rect::from_min_size(pos2(r.left() + 30.0, top), vec2(r.width() - 48.0, 22.0)), text) {
            let (_, name) = page.rename.take().expect("just looked");
            if !name.trim().is_empty() && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                t.name = name.trim().into();
            }
        }
    } else {
        let end = r.right() - if small.is_empty() { 16.0 } else { 40.0 };
        let mut job = egui::text::LayoutJob::simple_singleline(t.name.clone(), FontId::proportional(13.5), if heard { theme::TEXT } else { theme::TEXT_DIM });
        job.wrap = egui::text::TextWrapping::truncate_at_width(end - r.left() - 34.0);
        let text = ui.painter().layout_job(job);
        ui.painter().galley(pos2(r.left() + 34.0, top + 11.0 - text.size().y / 2.0), text, theme::TEXT);
        ui.painter().text(pos2(r.right() - 17.0, top + 11.0), Align2::RIGHT_CENTER, small, FontId::proportional(12.0), theme::TEXT_DIM);
    }
    let row = Rect::from_min_size(pos2(r.left() + 9.0, top + 28.0), vec2(r.width() - 26.0, 22.0));
    let mut ui2 = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)));
    ui2.spacing_mut().item_spacing.x = 3.0;
    switches(&mut ui2, t, true);
    ui2.add_space(5.0);
    let w = ui2.available_width() - 4.0;
    volume_line(&mut ui2, w, &mut t.volume);
    side::meter(ui.painter(), Rect::from_min_max(pos2(r.right() - 11.0, r.top() + 8.0), pos2(r.right() - 7.0, r.bottom() - 8.0)), level);
}

/// A thin volume slider; double-click for 0 dB.
fn volume_line(ui: &mut egui::Ui, w: f32, db: &mut f32) {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 20.0), Sense::click_and_drag());
    if let Some(at) = resp.interact_pointer_pos() {
        *db = side::fader_db(((at.x - r.left()) / r.width()).clamp(0.0, 1.0));
    }
    if resp.double_clicked() {
        *db = 0.0;
    }
    let x = r.left() + side::fader_at(*db) * r.width();
    let line = |a: f32, b: f32| Rect::from_min_max(pos2(a, r.center().y - 1.5), pos2(b, r.center().y + 1.5));
    ui.painter().rect_filled(line(r.left(), r.right()), CornerRadius::same(2), theme::WIDGET_HOVER);
    ui.painter().rect_filled(line(r.left(), x), CornerRadius::same(2), theme::TEXT_DIM);
    ui.painter().circle_filled(pos2(x, r.center().y), if resp.hovered() || resp.dragged() { 5.5 } else { 4.5 }, theme::ON);
    resp.on_hover_text(format!("Volume {}", side::db(*db)));
}

// ---------------------------------------------------------------------------------
// The mouse on the tracks

/// What is under the mouse on a track.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Under {
    Nothing,
    Body(Id),
    End(Id, bool),
    Fade(Id, bool),
}

fn under(page: &Page, i: usize, at: Pos2, r: Rect, s: Scale) -> Under {
    let t = s.t(at.x);
    let near = s.secs(NEAR);
    let sounds = &page.doc.tracks[i].sounds;
    // The ends of the picked one can also be taken from just outside.
    let hit = sounds.iter().rev().find(|c| c.holds(t)).or_else(|| sounds.iter().find(|c| page.sounds.contains(&c.id) && (c.start - near..c.end() + near).contains(&t)));
    let Some(c) = hit else { return Under::Nothing };
    let wide = (c.len * s.per_s) as f32;
    let handles = page.tool == Tool::Fade || page.tool == Tool::Select && page.sounds.contains(&c.id);
    if handles && wide > 24.0 && at.y < r.top() + NAME_H + 9.0 && at.y > r.top() + NAME_H - 8.0 {
        let (l, e) = (s.x(c.start + c.fade_in as f64), s.x(c.end() - c.fade_out as f64));
        if (at.x - l).abs() < NEAR && (at.x - l).abs() <= (at.x - e).abs() {
            return Under::Fade(c.id, true);
        }
        if (at.x - e).abs() < NEAR {
            return Under::Fade(c.id, false);
        }
    }
    let edge = near.min(c.len / 4.0);
    match page.tool {
        Tool::Fade => Under::Fade(c.id, t < c.start + c.len / 2.0),
        Tool::Stretch => Under::End(c.id, t < c.start + c.len / 2.0),
        Tool::Select if t < c.start + edge => Under::End(c.id, true),
        Tool::Select if t > c.end() - edge => Under::End(c.id, false),
        _ => Under::Body(c.id),
    }
}

/// The body of the pitches of a sound: where in it the mouse is.
fn pitch_at(at: Pos2, r: Rect, s: Scale, c: &Sound) -> (f64, f32) {
    let body = body_of(r);
    let u = ((body.bottom() - at.y) / body.height()).clamp(0.0, 1.0);
    (c.source_at(s.t(at.x).clamp(c.start, c.end())), spectrum::hz_at(u))
}

fn body_of(lane: Rect) -> Rect {
    Rect::from_min_max(lane.min + vec2(0.0, NAME_H), lane.max - vec2(0.0, 4.0))
}

fn lane(ui: &mut egui::Ui, page: &mut Page, i: usize, r: Rect, s: Scale) {
    let tid = page.doc.tracks[i].id;
    let resp = ui.interact(r, egui::Id::unique(("audio_lane", tid)), Sense::click_and_drag());
    let (press, mods) = ui.input(|i| (i.pointer.press_origin(), i.modifiers));
    let painting = page.spectrum && page.tool == Tool::Range;
    if resp.secondary_clicked()
        && let Some(at) = resp.interact_pointer_pos()
    {
        if page.tool == Tool::Volume {
            if let Some(k) = point_at(page, i, at, r, s) {
                let of = page.line_of;
                page.doc.tracks[i].line_mut(of).remove(k);
            }
        } else {
            match under(page, i, at, r, s) {
                Under::Nothing => page.pick(i, None),
                Under::Body(id) | Under::End(id, _) | Under::Fade(id, _) if page.sounds.contains(&id) => {
                    page.track = i;
                    page.sounds.retain(|s| *s != id);
                    page.sounds.insert(0, id);
                }
                Under::Body(id) | Under::End(id, _) | Under::Fade(id, _) => page.pick(i, Some(id)),
            }
        }
    }
    if page.tool != Tool::Volume {
        egui::Popup::context_menu(&resp).show(|ui| if page.sounds.is_empty() { side::track_items(ui, page, i) } else { side::sound_items(ui, page) });
    }
    if let Some(at) = resp.hover_pos().filter(|_| page.grab.is_none()) {
        use egui::CursorIcon as C;
        let c = match (page.tool, under(page, i, at, r, s)) {
            _ if painting => C::Crosshair,
            (Tool::Range | Tool::Erase, _) => C::Text,
            (Tool::Volume, _) => C::Crosshair,
            (Tool::Cut, Under::Body(_)) => C::VerticalText,
            (_, Under::End(..)) => C::ResizeHorizontal,
            (_, Under::Fade(..)) => C::Grab,
            _ => C::Default,
        };
        if c != C::Default {
            ui.ctx().set_cursor_icon(c);
        }
    }
    if resp.clicked()
        && let Some(at) = resp.interact_pointer_pos()
    {
        click(page, i, at, r, s, mods, painting);
        if resp.double_clicked() && page.tool == Tool::Select && !page.sounds.is_empty() {
            (page.card, page.side) = (true, super::audio::Side::Sound);
        }
    }
    if resp.drag_started_by(egui::PointerButton::Primary)
        && let Some(at) = press
    {
        page.grab = start(page, i, at, r, s, mods, painting);
        page.snapped = None;
    }
    draw(ui, page, i, r, s, &resp);
}

fn click(page: &mut Page, i: usize, at: Pos2, r: Rect, s: Scale, mods: egui::Modifiers, painting: bool) {
    let t = s.t(at.x);
    let hit = match under(page, i, at, r, s) {
        Under::Nothing => None,
        Under::Body(id) | Under::End(id, _) | Under::Fade(id, _) => Some(id),
    };
    if painting {
        page.area = None;
        page.pick(i, hit);
        if let Some(c) = hit.and_then(|id| page.doc.sound(id)).cloned().filter(|_| page.mend == 3) {
            let (at, hz) = pitch_at(at, r, s, &c);
            page.pick_alike(&c, at, hz);
        }
        return;
    }
    match page.tool {
        Tool::Range | Tool::Erase => {
            page.range = None;
            page.track = i;
            page.go(t);
        }
        Tool::Volume => {
            page.track = i;
            if point_at(page, i, at, r, s).is_none() {
                let of = page.line_of;
                let v = value_at(page, i, at, r);
                // The first point: the rest of the line stays level, at what it was.
                page.doc.tracks[i].set_point(of, t, v, 0.0);
            }
        }
        Tool::Cut if hit.is_some() => {
            let to = page.stop_at(t, s.secs(5.0), &[]);
            let id = hit.unwrap_or_default();
            page.pick(i, Some(id));
            match page.doc.cut(id, to) {
                Some(new) => page.pick(i, Some(new)),
                None if page.locked(id) => page.said = "It is locked".into(),
                None => {}
            }
        }
        _ => match hit {
            Some(id) if mods.command || mods.shift => {
                page.track = i;
                if let Some(k) = page.sounds.iter().position(|s| *s == id) {
                    page.sounds.remove(k);
                } else {
                    page.sounds.insert(0, id);
                }
            }
            Some(_) => page.pick(i, hit),
            None => {
                page.pick(i, None);
                page.go(t);
            }
        },
    }
}

/// What a drag that starts here does.
fn start(page: &mut Page, i: usize, at: Pos2, r: Rect, s: Scale, mods: egui::Modifiers, painting: bool) -> Option<Grab> {
    let t = s.t(at.x);
    let u = under(page, i, at, r, s);
    if painting {
        let (Under::Body(id) | Under::End(id, _) | Under::Fade(id, _)) = u else { return None };
        page.pick(i, Some(id));
        if page.mend == 3 {
            return None;
        }
        // Strokes of the brush add up; a box or a lasso starts again.
        if page.mend != 2 || page.area.as_ref().is_some_and(|a| a.sound != id) {
            page.area = None;
        }
        let c = page.doc.sound(id)?;
        return Some(Grab::Around { sound: id, path: vec![pitch_at(at, r, s, c)] });
    }
    match page.tool {
        Tool::Range | Tool::Erase => {
            // Near one end of the picked part: that end goes along.
            let near = s.secs(NEAR);
            let from = match page.range {
                Some((a, b)) if (t - a).abs() < near => b,
                Some((a, b)) if (t - b).abs() < near => a,
                _ => page.stop_at(t, s.secs(6.0), &[]),
            };
            page.track = i;
            page.sounds.clear();
            Some(Grab::Range { from, track: i })
        }
        Tool::Volume => {
            page.track = i;
            let (of, id) = (page.line_of, page.doc.tracks[i].id);
            let k = point_at(page, i, at, r, s);
            let at = match k {
                Some(k) => page.doc.tracks[i].line(of)?[k].0,
                None => {
                    let v = value_at(page, i, at, r);
                    page.doc.tracks[i].set_point(of, t, v, 0.0);
                    t
                }
            };
            Some(Grab::Point { track: id, of, at })
        }
        Tool::Cut => None,
        _ => match u {
            Under::Nothing if page.tool == Tool::Select => {
                let had = if mods.command || mods.shift { page.sounds.clone() } else { Vec::new() };
                Some(Grab::Box { from: at, had })
            }
            Under::Nothing => None,
            Under::Body(id) | Under::End(id, _) | Under::Fade(id, _) if page.locked(id) => {
                page.pick(i, Some(id));
                page.said = "It is locked".into();
                None
            }
            Under::Fade(id, left) => {
                page.pick(i, Some(id));
                Some(Grab::Fade { id, left })
            }
            Under::End(id, left) => {
                page.pick(i, Some(id));
                let was = Box::new(page.doc.sound(id)?.clone());
                Some(Grab::End { was, left, stretch: page.tool == Tool::Stretch })
            }
            Under::Body(id) => {
                if !page.sounds.contains(&id) {
                    page.pick(i, Some(id));
                }
                let mut lead = id;
                if mods.alt {
                    // The copies are dragged; the ones they were made of stay.
                    let mut new = Vec::new();
                    for id in page.sounds.clone() {
                        let Some((ti, k)) = page.doc.find(id) else { continue };
                        let mut c = page.doc.tracks[ti].sounds[k].clone();
                        c.id = Id::new();
                        if id == lead {
                            lead = c.id;
                        }
                        new.push(c.id);
                        page.doc.tracks[ti].sounds.push(c);
                    }
                    page.sounds = new;
                }
                let was = page.sounds.iter().filter_map(|id| page.doc.find(*id).map(|(t, k)| (*id, t, page.doc.tracks[t].sounds[k].start))).collect();
                Some(Grab::Move { was, lead, at: t })
            }
        },
    }
}

/// Goes on with what is being dragged, and lets go of it.
fn drag(ui: &mut egui::Ui, page: &mut Page, s: Scale) {
    let Some(grab) = page.grab.clone() else { return };
    let (at, down, mods) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down(), i.modifiers));
    let Some(at) = at else {
        page.grab = None;
        return;
    };
    let t = s.t(at.x);
    let near = s.secs(NEAR);
    match grab {
        Grab::Move { was, lead, at: from } => {
            let Some(&(_, track, start)) = was.iter().find(|w| w.0 == lead) else { return };
            let Some((now_track, k)) = page.doc.find(lead) else { return };
            let c = page.doc.tracks[now_track].sounds[k].clone();
            let ids: Vec<Id> = was.iter().map(|w| w.0).collect();
            let want = (start + t - from).max(0.0);
            // Whichever end is nearer to something stops there.
            let a = page.stop_at(want, near, &ids);
            let sa = page.snapped;
            let b = page.stop_at(want + c.len, near, &ids) - c.len;
            let to = if sa.is_some() && (page.snapped.is_none() || (a - want).abs() <= (b - want).abs()) {
                page.snapped = sa;
                a
            } else {
                b
            };
            // With Shift it stays where it is in time.
            let to = if mods.shift { page.snapped = None; start } else { to };
            let by = to.max(0.0) - c.start;
            let over = (track as isize + page.track_at(at.y) as isize - page.track_at(at.y - (at.y - page.rows.0) + (track as f32 + 0.5) * page.rows.1) as isize).clamp(0, page.doc.tracks.len() as isize - 1);
            let down = over - now_track as isize;
            if down != 0 && page.doc.move_by(&ids, by, down) {
                page.track = page.doc.find(lead).map_or(page.track, |f| f.0);
            } else if by.abs() > 1e-9 && !page.doc.move_by(&ids, by, 0) {
                page.said = "It is locked".into();
            }
        }
        Grab::End { was, left, stretch } => {
            let id = was.id;
            let to = page.stop_at(t, near, &[id]);
            let mut c = *was;
            if stretch {
                let end = c.end();
                let len = if left { end - to } else { to - c.start }.max(0.02);
                let percent = c.speed as f64 * c.len / len;
                c.set_speed(percent as f32);
                if left {
                    c.start = (end - c.len).max(0.0);
                }
                page.said = format!("Speed {:.0}%", c.speed);
            } else {
                let (first, last) = page.limits(&c);
                if left { c.trim_start(to.max(first)) } else { c.trim_end(to.min(last)) }
            }
            if let Some(x) = page.doc.sound_mut(id) {
                *x = c;
            }
        }
        Grab::Fade { id, left } => {
            if let Some(c) = page.doc.sound_mut(id) {
                let into = if left { t - c.start } else { c.end() - t }.clamp(0.0, c.len) as f32;
                let into = if into * (s.per_s as f32) < 3.0 { 0.0 } else { into };
                let most = c.len as f32;
                if left {
                    c.fade_in = into;
                    c.fade_out = c.fade_out.min(most - into);
                } else {
                    c.fade_out = into;
                    c.fade_in = c.fade_in.min(most - into);
                }
                page.said = format!("Fade {into:.2} s");
            }
        }
        Grab::Range { from, track } => {
            let to = page.stop_at(t, near, &[]);
            let over = page.track_at(at.y);
            page.range = Some((from.min(to), from.max(to))).filter(|r| r.1 - r.0 > 1e-4);
            page.span = (track.min(over)..=track.max(over)).filter(|i| !page.doc.tracks[*i].group).collect();
            if !down && page.tool == Tool::Erase {
                page.part("Silence");
                page.range = None;
            }
        }
        Grab::Box { from, had } => {
            let (a, b) = (s.t(from.x.min(at.x)), s.t(from.x.max(at.x)));
            let (top, bottom) = (page.track_at(from.y.min(at.y)), page.track_at(from.y.max(at.y)));
            let mut all = had;
            for i in top..=bottom {
                all.extend(page.doc.tracks[i].sounds.iter().filter(|c| c.start < b && c.end() > a).map(|c| c.id));
            }
            let mut seen = std::collections::HashSet::new();
            all.retain(|id| seen.insert(*id));
            if !down && all.is_empty() {
                page.pick(page.track_at(from.y), None);
            }
            if let Some(f) = all.first().and_then(|id| page.doc.find(*id)) {
                page.track = f.0;
            }
            page.sounds = all;
        }
        Grab::Point { track, of, at: was } => {
            if let Some(i) = page.doc.track_index(track) {
                let r = Rect::from_min_size(pos2(s.left, page.rows.0 + i as f32 * page.rows.1), vec2(100.0, page.rows.1 - GAP));
                let v = value_at(page, i, at, r);
                let line = page.doc.tracks[i].line_mut(of);
                if let Some(k) = line.iter().position(|p| (p.0 - was).abs() < 1e-9) {
                    // It stays between its neighbors.
                    let lo = if k > 0 { line[k - 1].0 + 0.001 } else { 0.0 };
                    let hi = line.get(k + 1).map_or(f64::INFINITY, |p| p.0 - 0.001);
                    let to = if mods.shift { was } else { t.clamp(lo, hi.max(lo)) };
                    line[k] = (to, v);
                    page.grab = Some(Grab::Point { track, of, at: to });
                    page.said = line_value(&page.doc, i, of, v);
                }
            }
        }
        Grab::Around { sound, mut path } => {
            if let Some((i, k)) = page.doc.find(sound) {
                let c = page.doc.tracks[i].sounds[k].clone();
                let r = Rect::from_min_size(pos2(s.left, page.rows.0 + i as f32 * page.rows.1), vec2(100.0, page.rows.1 - GAP));
                let q = pitch_at(at, r, s, &c);
                let far = |a: (f64, f32), b: (f64, f32)| ((a.0 - b.0) / c.rate() * s.per_s).abs() as f32 + (spectrum::place(a.1) - spectrum::place(b.1)).abs() * r.height();
                if page.mend == 0 {
                    path.truncate(1);
                    path.push(q);
                } else if path.last().is_none_or(|l| far(*l, q) > 2.5) {
                    path.push(q);
                }
                if down {
                    page.grab = Some(Grab::Around { sound, path });
                } else if path.len() > 1 {
                    let brush = (s.secs(9.0) * c.rate(), 9.0 / body_of(r).height() * (spectrum::HIGH / spectrum::LOW).log2());
                    let (shape, brush) = match page.mend {
                        0 => (vec![path[0], (path[1].0, path[0].1), path[1], (path[0].0, path[1].1)], (0.0, 0.0)),
                        1 => (path, (0.0, 0.0)),
                        _ => (path, brush),
                    };
                    page.area.get_or_insert_with(|| Area { sound, shapes: Vec::new() }).shapes.push(Mend { kind: MendKind::Heal, shape, brush, db: 0.0 });
                }
            }
        }
        Grab::Track(id) => {
            if let Some(i) = page.doc.track_index(id) {
                let to = page.track_at(at.y);
                if to != i {
                    let t = page.doc.tracks.remove(i);
                    page.doc.tracks.insert(to, t);
                    (page.track, page.effect) = (to, None);
                }
            }
        }
        Grab::Mark(i) => {
            let to = page.stop_at(t, near, &[]);
            if let Some(m) = page.doc.marks.get_mut(i) {
                m.at = to;
                if !down {
                    page.doc.marks.sort_by(|a, b| a.at.total_cmp(&b.at));
                }
            }
        }
    }
    if !down {
        (page.grab, page.snapped) = (None, None);
    }
}

// ---------------------------------------------------------------------------------
// Lines

fn line_y(r: Rect, u: f32) -> f32 {
    r.bottom() - 8.0 - u * (r.height() - 26.0)
}

/// The value of the line's control at the mouse's height.
fn value_at(page: &Page, i: usize, at: Pos2, r: Rect) -> f32 {
    let u = ((r.bottom() - 8.0 - at.y) / (r.height() - 26.0)).clamp(0.0, 1.0);
    line_place(&page.doc.tracks[i], page.line_of).1(u)
}

/// The line's point under the mouse.
fn point_at(page: &Page, i: usize, at: Pos2, r: Rect, s: Scale) -> Option<usize> {
    let t = &page.doc.tracks[i];
    let to_u = line_place(t, page.line_of).0;
    let far = |p: &(f64, f32)| pos2(s.x(p.0), line_y(r, to_u(p.1))).distance(at);
    t.line(page.line_of)?.iter().enumerate().map(|(k, p)| (k, far(p))).filter(|x| x.1 < 9.0).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0)
}

/// What the line changes over time, with a point at every change.
fn line_points(p: &egui::Painter, page: &Page, i: usize, r: Rect, s: Scale) {
    let t = &page.doc.tracks[i];
    let (to_u, _, rest) = line_place(t, page.line_of);
    let y = |v: f32| line_y(r, to_u(v));
    let line = t.line(page.line_of).unwrap_or(&[]);
    let stepped = page.line_of == LineOf::Mute;
    let first = line.first().map_or(rest, |l| l.1);
    let mut pts = vec![pos2(r.left(), y(first))];
    let mut last = first;
    for &(t, v) in line {
        if stepped {
            pts.push(pos2(s.x(t), y(last)));
        }
        pts.push(pos2(s.x(t), y(v)));
        last = v;
    }
    pts.push(pos2(r.right().max(pts[pts.len() - 1].x), y(last)));
    p.add(egui::Shape::line(pts.iter().map(|q| *q + Vec2::Y).collect(), Stroke::new(3.0, Color32::from_black_alpha(120))));
    p.add(egui::Shape::line(pts, Stroke::new(1.6, theme::ON)));
    // Written ones have many points: only those with room are drawn.
    let mut free = f32::NEG_INFINITY;
    for &(t, v) in line {
        let x = s.x(t);
        if x > free && x > r.left() - 5.0 && x < r.right() + 5.0 {
            p.circle(pos2(x, y(v)), 4.0, theme::ON, Stroke::new(1.2, theme::ON_INK));
            free = x + 6.0;
        }
    }
}

// ---------------------------------------------------------------------------------
// Drawing

fn draw(ui: &mut egui::Ui, page: &mut Page, i: usize, r: Rect, s: Scale, resp: &egui::Response) {
    let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    p.rect_filled(r, CornerRadius::same(6), Color32::from_gray(if page.track == i { 24 } else { 20 }));
    let t = &page.doc.tracks[i];
    let color = tint(t.tint());
    if t.group {
        let n: Vec<&str> = page.doc.tracks.iter().filter(|m| m.into == Some(t.id)).map(|m| m.name.as_str()).collect();
        let text = if n.is_empty() { "Set a track's Output to this group to put it in".into() } else { n.join(", ") };
        p.text(r.center(), Align2::CENTER_CENTER, text, FontId::proportional(12.5), theme::TEXT_DIM);
        if page.tool == Tool::Volume {
            line_points(&p, page, i, r, s);
        }
        return;
    }
    let taking = page.engine.taking.as_ref().and_then(|k| k.wave(t.id)).map(|(a, w)| (a, w.to_vec()));
    if t.sounds.is_empty() && taking.is_none() {
        p.text(r.center(), Align2::CENTER_CENTER, "Drop a sound here, or record", FontId::proportional(12.5), theme::TEXT_DIM);
    }
    let heard = page.heard(i);
    let sounds = t.sounds.clone();
    for c in &sounds {
        if s.x(c.end()) < r.left() || s.x(c.start) > r.right() {
            continue;
        }
        sound(ui, &p, page, c, r, s, color, heard && !c.muted);
    }
    if page.doc.crossfade {
        crossfades(&p, &sounds, r, s);
    }
    if let Some((a, w)) = taking {
        let b = Rect::from_min_max(pos2(s.x(a), r.top()), pos2(s.x(a + w.len() as f64 / 50.0), r.bottom()));
        let back = theme::mix(Color32::from_gray(18), theme::ACCENT, 0.3);
        p.rect_filled(b, CornerRadius::same(6), back);
        wave_in(&p, body_of(b), r, back, theme::ACCENT_TEXT, |x| {
            let k = |x: f32| ((s.t(b.left() + x) - a) * 50.0).max(0.0) as usize;
            w.get(k(x)..k(x + 1.0).max(k(x) + 1).min(w.len())).map_or(0.0, |v| v.iter().copied().fold(0.0, f32::max))
        });
    }
    if page.tool == Tool::Volume {
        line_points(&p, page, i, r, s);
    }
    if page.tool == Tool::Cut
        && let Some(at) = resp.hover_pos()
        && sounds.iter().any(|c| c.holds(s.t(at.x)))
    {
        p.line_segment([pos2(at.x, r.top()), pos2(at.x, r.bottom())], Stroke::new(1.0, theme::ON));
    }
}

/// One sound: its name, its wave (or its pitches) and its fades.
#[allow(clippy::too_many_arguments)]
fn sound(ui: &mut egui::Ui, p: &egui::Painter, page: &mut Page, c: &Sound, lane: Rect, s: Scale, color: Color32, heard: bool) {
    let b = Rect::from_min_max(pos2(s.x(c.start), lane.top()), pos2((s.x(c.end()) - 1.0).max(s.x(c.start) + 1.0), lane.bottom()));
    let picked = page.sounds.contains(&c.id);
    let color = if heard { color } else { Color32::from_gray(105) };
    let back = theme::mix(Color32::from_gray(18), color, if picked { 0.34 } else { 0.22 });
    p.rect_filled(b, CornerRadius::same(6), back);
    let body = body_of(b);
    let mut waits = None;
    let gain = 10f32.powf(c.volume / 20.0);
    let secs: Vec<(Id, f64)> = std::iter::once(c.media).chain(c.takes.iter().map(|k| k.media)).filter_map(|m| page.pcm(m).ok().map(|p| (m, p.secs()))).collect();
    for g in segs(c, |m| secs.iter().find(|x| x.0 == m).map(|x| x.1)) {
        let r = Rect::from_min_max(pos2(s.x(g.a), body.top()), pos2(s.x(g.b), body.bottom()));
        if r.right() < lane.left() || r.left() > lane.right() {
            continue;
        }
        let pcm = match page.pcm(g.media) {
            Ok(p) => p,
            Err(e) => {
                waits = Some(e);
                continue;
            }
        };
        let seen = r.intersect(lane);
        let file = |x: f32| g.from + (s.from + (x - s.left) as f64 / s.per_s - g.a) * g.rate;
        if page.spectrum {
            pitches(p, page, &g, &pcm, r, seen, if heard { color } else { Color32::from_gray(120) }, s);
        } else if g.rate.abs() / s.per_s * 48000.0 > PEAK as f64 * 0.75 {
            let end = pcm.secs();
            wave_in(p, r, seen, back, color, |x| {
                let (f0, f1) = (file(r.left() + x), file(r.left() + x + 1.0));
                if f0.max(f1) < 0.0 || f0.min(f1) > end { 0.0 } else { (pcm.peak_between(f0, f1) * gain * c.fade(s.from + (r.left() + x - s.left) as f64 / s.per_s - c.start)).min(1.0) }
            });
        } else {
            samples(p, &pcm, r, seen, back, color, file, |x| gain * c.fade(s.from + (x - s.left) as f64 / s.per_s - c.start));
        }
        if g.a > c.start + 1e-6 {
            // Where one take goes over into the next, or it starts again.
            p.line_segment([pos2(r.left(), body.top()), pos2(r.left(), body.bottom())], Stroke::new(1.0, Color32::from_white_alpha(50)));
        }
    }
    if page.spectrum {
        area(p, page, c, lane, s);
    }
    let seen = b.intersect(lane);
    if let Some(e) = waits.filter(|_| seen.width() > 60.0) {
        let text = match e {
            Ok(at) => format!("Reading {:.0}%", at * 100.0),
            Err(e) => e,
        };
        let mut job = egui::text::LayoutJob::simple_singleline(text, FontId::proportional(11.5), theme::TEXT_DIM);
        job.wrap = egui::text::TextWrapping::truncate_at_width(seen.width() - 12.0);
        let text = p.layout_job(job);
        p.galley(seen.center() - text.size() / 2.0 + vec2(0.0, NAME_H / 2.0), text, theme::TEXT_DIM);
    }
    // What a fade takes away is dark, under its line.
    let handles = page.tool == Tool::Fade || picked && page.tool == Tool::Select;
    for (len, left) in [(c.fade_in, true), (c.fade_out, false)] {
        let w = (len as f64 * s.per_s) as f32;
        let (edge, inside) = if left { (c.start, c.start + len as f64) } else { (c.end(), c.end() - len as f64) };
        if w >= 3.0 {
            let (x0, x1) = (s.x(edge.min(inside)).max(lane.left()), s.x(edge.max(inside)).min(lane.right()));
            let n = ((x1 - x0) / 4.0).clamp(1.0, 400.0) as u32;
            let mut dark = Mesh::default();
            let mut line = Vec::new();
            for k in 0..=if x1 > x0 { n } else { 0 } {
                let x = x0 + (x1 - x0) * k as f32 / n as f32;
                let t = s.from + (x - s.left) as f64 / s.per_s;
                let y = body.bottom() - body.height() * bend(c.shape, (((t - edge) / (inside - edge)) as f32).clamp(0.0, 1.0));
                dark.colored_vertex(pos2(x, body.top()), Color32::from_black_alpha(90));
                dark.colored_vertex(pos2(x, y), Color32::from_black_alpha(90));
                if k > 0 {
                    dark.add_triangle(k * 2 - 2, k * 2 - 1, k * 2);
                    dark.add_triangle(k * 2 - 1, k * 2, k * 2 + 1);
                }
                line.push(pos2(x, y));
            }
            p.add(egui::Shape::mesh(dark));
            p.add(egui::Shape::line(line, Stroke::new(1.0, Color32::from_white_alpha(130))));
        }
        if handles && b.width() > 24.0 {
            p.circle(pos2(s.x(inside), body.top()), 3.5, theme::ON, Stroke::new(1.0, theme::ON_INK));
        }
    }
    let left = b.left().max(lane.left()) + 7.0;
    let right = b.right().min(lane.right());
    if page.rename.as_ref().is_some_and(|n| n.0 == c.id) {
        let at = Rect::from_min_size(pos2(left - 3.0, b.top()), vec2((right - left).clamp(90.0, 220.0), 20.0));
        let text = &mut page.rename.as_mut().expect("just looked").1;
        if renaming(ui, at, text) {
            let (id, name) = page.rename.take().expect("just looked");
            if !name.trim().is_empty()
                && !ui.input(|i| i.key_pressed(egui::Key::Escape))
                && let Some(x) = page.doc.sound_mut(id)
            {
                x.name = name.trim().into();
            }
        }
    } else if right - left > 22.0 {
        // Cut short with dots when the sound is.
        let mut name = c.name.clone();
        if c.locked {
            name = format!("{} {name}", icon::LOCK_SIMPLE);
        }
        if c.speed != 100.0 {
            name += &format!("  {:.0}%", c.speed);
        }
        if c.pitch != 0.0 {
            name += &format!("  {:+.0} st", c.pitch);
        }
        if c.takes.len() > 1 {
            name += &format!("  {} {}", icon::STACK_SIMPLE, c.takes.len());
        }
        let mut job = egui::text::LayoutJob::simple_singleline(name, FontId::proportional(11.5), if heard { Color32::from_gray(228) } else { theme::TEXT_DIM });
        job.wrap = egui::text::TextWrapping::truncate_at_width(right - left - 3.0);
        let text = p.layout_job(job);
        p.galley(pos2(left, b.top() + NAME_H / 2.0 + 1.0 - text.size().y / 2.0), text, Color32::WHITE);
    }
    if picked {
        p.rect_stroke(b, CornerRadius::same(6), Stroke::new(1.5, theme::ON), StrokeKind::Inside);
    }
}

/// Zoomed in: the wave itself, up and down, and then a point for each sample.
#[allow(clippy::too_many_arguments)]
fn samples(p: &egui::Painter, pcm: &halos_audio::pcm::Pcm, r: Rect, seen: Rect, back: Color32, color: Color32, file: impl Fn(f32) -> f64, gain: impl Fn(f32) -> f32) {
    let (f0, f1) = (file(seen.left()) * 48000.0, file(seen.right()) * 48000.0);
    let (a, b) = ((f0.min(f1).floor() as i64) - 2, (f0.max(f1).ceil() as i64) + 2);
    let mut x: Vec<S> = vec![[0.0; 2]; ((b - a).clamp(1, 2_000_000)) as usize];
    pcm.read(a, &mut x);
    let one = |i: i64| x.get((i - a).max(0) as usize).map_or(0.0, |s| (s[0] + s[1]) / 2.0);
    let mid = r.center().y;
    let half = r.height() / 2.0;
    let per = (f1 - f0).abs() / seen.width().max(1.0) as f64;
    let ink = theme::mix(color, Color32::WHITE, 0.18);
    p.line_segment([pos2(seen.left(), mid), pos2(seen.right(), mid)], Stroke::new(1.0, theme::mix(back, color, 0.3)));
    if per > 3.0 {
        let mut mesh = Mesh::default();
        let mut px = seen.left().floor();
        while px < seen.right() {
            let (u, v) = (file(px) * 48000.0, file(px + 1.0) * 48000.0);
            let g = gain(px);
            let (lo, hi) = (u.min(v).floor() as i64..=u.max(v).ceil() as i64).map(one).fold((1.0f32, -1.0f32), |m, v| (m.0.min(v), m.1.max(v)));
            let (y0, y1) = (mid - (hi * g).clamp(-1.0, 1.0) * half - 0.5, mid - (lo * g).clamp(-1.0, 1.0) * half + 0.5);
            let i = mesh.vertices.len() as u32;
            for q in [pos2(px, y0), pos2(px + 1.0, y0), pos2(px + 1.0, y1), pos2(px, y1)] {
                mesh.colored_vertex(q, ink);
            }
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i, i + 2, i + 3);
            px += 1.0;
        }
        p.add(egui::Shape::mesh(mesh));
    } else {
        let at = |i: i64| seen.left() + ((i as f64 - f0) / (f1 - f0) * seen.width() as f64) as f32;
        let pts: Vec<Pos2> = (a..=b).map(|i| { let px = at(i); pos2(px, mid - (one(i) * gain(px)).clamp(-1.0, 1.0) * half) }).collect();
        if per < 0.15 {
            for q in &pts {
                p.circle_filled(*q, 2.2, ink);
            }
        }
        p.add(egui::Shape::line(pts, Stroke::new(1.3, ink)));
    }
}

/// The pitches of a stretch of a file: pictures of a fitting length, side by side.
#[allow(clippy::too_many_arguments)]
fn pitches(p: &egui::Painter, page: &mut Page, g: &Seg, pcm: &std::sync::Arc<halos_audio::pcm::Pcm>, r: Rect, seen: Rect, color: Color32, s: Scale) {
    p.rect_filled(r, CornerRadius::ZERO, Color32::from_gray(13));
    let per = s.per_s / g.rate.abs();
    let level = ((512.0 / per).log2().round() as i32).clamp(-5, 14);
    let secs = 2f64.powi(level);
    let file = |x: f32| g.from + (s.from + (x - s.left) as f64 / s.per_s - g.a) * g.rate;
    let (f0, f1) = (file(seen.left()), file(seen.right()));
    let (a, b) = (f0.min(f1).max(0.0), f0.max(f1).min(pcm.secs()));
    let x = |f: f64| (seen.left() as f64 + (f - f0) / (f1 - f0) * seen.width() as f64) as f32;
    for k in (a / secs).floor() as i64..=(b / secs).floor() as i64 {
        let Some(tex) = page.tile(g.media, pcm, level, k, color) else { continue };
        let (u, v) = (k as f64 * secs, (k + 1) as f64 * secs);
        let (u0, v0) = (u.max(a), v.min(b));
        if v0 <= u0 {
            continue;
        }
        let at = |f: f64| ((f - u) / secs) as f32;
        let (q0, q1) = (x(u0), x(v0));
        let (left, right, l, m) = if q0 < q1 { (q0, q1, at(u0), at(v0)) } else { (q1, q0, at(v0), at(u0)) };
        p.image(tex, Rect::from_min_max(pos2(left, r.top()), pos2(right, r.bottom())), Rect::from_min_max(pos2(l, 0.0), pos2(m, 1.0)), Color32::WHITE);
    }
}

/// What was mended (faint), and what is picked to be mended now.
fn area(p: &egui::Painter, page: &Page, c: &Sound, lane: Rect, s: Scale) {
    let body = body_of(lane);
    let at = |q: &(f64, f32)| pos2(s.x(c.heard_at(q.0)), body.bottom() - spectrum::place(q.1).clamp(0.0, 1.0) * body.height());
    let shape = |m: &Mend, ink: Color32, fill: Color32| {
        let pts: Vec<Pos2> = m.shape.iter().map(at).collect();
        if m.brush.0 > 0.0 {
            let w = (m.brush.1 / (spectrum::HIGH / spectrum::LOW).log2() * body.height() * 2.0).max(2.0);
            p.add(egui::Shape::line(pts, Stroke::new(w, fill)));
        } else {
            if m.shape.len() == 4 {
                p.rect_filled(Rect::from_points(&pts), CornerRadius::ZERO, fill);
            }
            p.add(egui::Shape::closed_line(pts, Stroke::new(1.0, ink)));
        }
    };
    for m in &c.mends {
        shape(m, Color32::from_white_alpha(46), Color32::from_white_alpha(10));
    }
    if let Some(a) = page.area.as_ref().filter(|a| a.sound == c.id) {
        a.shapes.iter().for_each(|m| shape(m, theme::ON, Color32::from_white_alpha(60)));
    }
    if let Some(Grab::Around { sound, path }) = page.grab.as_ref().filter(|g| matches!(g, Grab::Around { sound, .. } if *sound == c.id)) {
        let _ = sound;
        let pts: Vec<Pos2> = path.iter().map(at).collect();
        match (page.mend, &pts[..]) {
            (0, [a, b, ..]) => {
                p.rect(Rect::from_two_pos(*a, *b), CornerRadius::ZERO, Color32::from_white_alpha(40), Stroke::new(1.0, theme::ON), StrokeKind::Inside);
            }
            (2, _) => {
                p.add(egui::Shape::line(pts, Stroke::new(18.0, Color32::from_white_alpha(70))));
            }
            _ => {
                p.add(egui::Shape::line(pts, Stroke::new(1.2, theme::ON)));
            }
        }
    }
}

/// Where two sounds overlap they blend: the one goes as the other comes.
fn crossfades(p: &egui::Painter, sounds: &[Sound], lane: Rect, s: Scale) {
    for w in sounds.windows(2) {
        let (a, b) = (w[1].start, w[0].end().min(w[1].end()));
        if b - a < 0.002 || (b - a) * s.per_s < 5.0 {
            continue;
        }
        let r = Rect::from_min_max(pos2(s.x(a), lane.top() + NAME_H), pos2(s.x(b), lane.bottom() - 4.0));
        if !r.intersects(lane) {
            continue;
        }
        p.rect_filled(r, CornerRadius::ZERO, Color32::from_black_alpha(60));
        for back in [false, true] {
            let line = (0..=20).map(|k| {
                let u = k as f32 / 20.0;
                let v = ((if back { 1.0 - u } else { u }) * std::f32::consts::FRAC_PI_2).sin();
                pos2(r.left() + u * r.width(), r.bottom() - v * r.height())
            });
            p.add(egui::Shape::line(line.collect(), Stroke::new(1.0, Color32::from_white_alpha(130))));
        }
    }
}
