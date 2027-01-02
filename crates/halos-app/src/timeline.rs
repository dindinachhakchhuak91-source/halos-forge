//! The timeline: ruler, track headers, clips, playhead, and editing interactions.
//!
//! Interactions are previewed while dragging and committed as a single [`Edit`] on release,
//! so each drag is one undo step.

use egui_phosphor::regular as icon;
use halos_core::{Clip, ClipMove, ClipSource, Edit, Frame, FrameRate, Id, MediaKind, Sequence, Track, TrackKind};
use egui::{Align2, Color32, CornerRadius, CursorIcon, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};

use crate::app::Editor;
use crate::panels::browser::{EffectDrag, TransitionDrag, dropped};
use crate::panels::media::MediaDrag;
use crate::theme;

const HEADER_W: f32 = 118.0;
const RULER_H: f32 = 26.0;
const TRACK_H: f32 = 30.0;
const TRACK_GAP: f32 = 3.0;
/// Height of a mask row under a track (one per mask of its clips).
const MASK_H: f32 = 20.0;
const EDGE_GRAB: f32 = 6.0;
const SNAP_PX: f32 = 8.0;
const HSCROLL_H: f32 = 14.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Select,
    Razor,
}

#[derive(Debug, Clone, Copy)]
enum Drag {
    Playhead,
    /// Moving the selection. `clip` is the clip under the pointer (the anchor); `start`
    /// and `track` are where the anchor would land. Other selected clips follow by the
    /// same time offset.
    Move { clip: Id, grab: Frame, start: Frame, track: Id },
    /// Ctrl+drag rubber-band selection, in screen coordinates.
    Marquee { origin: Pos2, current: Pos2 },
    TrimStart { clip: Id, start: Frame },
    TrimEnd { clip: Id, end: Frame },
    /// Pulling a transition's end: it gets longer or shorter.
    Transition { clip: Id, at_start: bool, key: u64 },
    /// Moving the keyframes at `from` to `to` (relative to the clip's start): of all its
    /// values, or of a mask's path. `grab`: how far from it the pointer took it, in frames.
    Key { clip: Id, mask: Option<Id>, from: Frame, to: Frame, grab: f32 },
}

impl Drag {
    /// Where the keyframe `at` of this clip (or its mask) shows while it is dragged.
    fn key_place(this: Option<Drag>, clip: Id, mask: Option<Id>, at: Frame) -> Frame {
        match this {
            Some(Drag::Key { clip: c, mask: m, from, to, .. }) if (c, m, from) == (clip, mask, at) => to,
            _ => at,
        }
    }
}

/// (anchor clip, start, track) of a Move drag.
type MoveTarget = (Id, Frame, Id);

pub struct TimelineView {
    /// Horizontal zoom.
    pub px_per_frame: f32,
    /// First visible frame (may be fractional while scrolling).
    pub scroll: f32,
    /// Vertical scroll of the track list, in pixels.
    pub scroll_y: f32,
    pub tool: Tool,
    pub snapping: bool,
    pub fit_request: bool,
    drag: Option<Drag>,
    /// Last Move-drag target checked for overlaps: ((anchor, start, track), ok). The check
    /// copies the sequence, so it only reruns when the target changes, not every frame.
    move_check: std::cell::Cell<Option<(MoveTarget, bool)>>,
    /// Track whose name is being edited in its header: (track, text typed so far).
    renaming: Option<(Id, String)>,
    /// Tracks whose mask rows are folded away.
    folded: std::collections::HashSet<Id>,
}

impl Default for TimelineView {
    fn default() -> Self {
        TimelineView { px_per_frame: 1.0, scroll: -12.0, scroll_y: 0.0, tool: Tool::Select, snapping: true, fit_request: true, drag: None, move_check: Default::default(), renaming: None, folded: Default::default() }
    }
}

/// Screen geometry for the current frame.
struct Geo {
    lanes: Rect,
    ruler: Rect,
    ppf: f32,
    scroll: f32,
    /// Where a track added at the bottom would appear (for "new audio track" drop ghosts).
    new_row: Rect,
}

impl Geo {
    fn x(&self, f: f32) -> f32 {
        self.lanes.left() + (f - self.scroll) * self.ppf
    }
    fn frame(&self, x: f32) -> f32 {
        (x - self.lanes.left()) / self.ppf + self.scroll
    }
}

/// Tracks in display order: highest video track at the top, then A1, A2, ...
fn display_order(tracks: &[Track]) -> Vec<usize> {
    let mut v: Vec<usize> = tracks.iter().enumerate().filter(|(_, t)| t.kind == TrackKind::Video).map(|(i, _)| i).collect();
    v.reverse();
    v.extend(tracks.iter().enumerate().filter(|(_, t)| t.kind == TrackKind::Audio).map(|(i, _)| i));
    v
}

pub fn ui(ui: &mut egui::Ui, ed: &mut Editor) {
    toolbar(ui, ed);
    ui.add_space(2.0);

    let full = ui.available_rect_before_wrap();
    ui.allocate_rect(full, Sense::hover());
    let order = display_order(&ed.seq().tracks);
    let ruler = Rect::from_min_size(pos2(full.left() + HEADER_W, full.top()), vec2(full.width() - HEADER_W, RULER_H));
    // Everything above the horizontal scrollbar.
    let body_max = pos2(full.right(), full.bottom() - HSCROLL_H);
    let lanes = Rect::from_min_max(pos2(ruler.left(), ruler.bottom()), body_max);
    // Headers + lanes, below the fixed ruler. This is what scrolls vertically.
    let tracks_area = Rect::from_min_max(pos2(full.left(), ruler.bottom()), body_max);
    let hbar = Rect::from_min_max(pos2(lanes.left(), body_max.y), full.max);
    // Video tracks get one row per mask under them (as many as their clip with the most masks).
    let mask_counts: Vec<usize> = order
        .iter()
        .map(|&ti| {
            let t = &ed.seq().tracks[ti];
            if ed.timeline.folded.contains(&t.id) { 0 } else { mask_rows_of(t) }
        })
        .collect();
    let content_h = 8.0 + order.iter().zip(&mask_counts).map(|(_, &n)| TRACK_H + TRACK_GAP + n as f32 * (MASK_H + 1.0)).sum::<f32>();
    let max_scroll_y = (content_h - tracks_area.height()).max(0.0);

    let fps = ed.seq().rate.as_f64() as f32;
    if ed.timeline.fit_request && lanes.width() > 50.0 {
        let dur = ed.seq().duration().max(fps as Frame * 10) as f32;
        ed.timeline.px_per_frame = (lanes.width() - 40.0) / (dur * 1.05);
        ed.timeline.scroll = -12.0 / ed.timeline.px_per_frame;
        ed.timeline.fit_request = false;
    }

    // Ctrl+wheel zooms, wheel scrolls the tracks vertically, Shift+wheel (or a
    // trackpad's sideways swipe) scrolls horizontally.
    if ui.rect_contains_pointer(full) {
        let (zoom, scroll, shift, pointer) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta, i.modifiers.shift, i.pointer.hover_pos()));
        let geo = Geo { lanes, ruler, ppf: ed.timeline.px_per_frame, scroll: ed.timeline.scroll, new_row: Rect::NOTHING };
        if zoom != 1.0 {
            let anchor = pointer.map(|p| geo.frame(p.x)).unwrap_or(0.0);
            let ppf = (ed.timeline.px_per_frame * zoom).clamp(0.02, 40.0);
            ed.timeline.px_per_frame = ppf;
            ed.timeline.scroll = anchor - (pointer.map(|p| p.x).unwrap_or(lanes.left()) - lanes.left()) / ppf;
        } else {
            // egui may already turn Shift+wheel into horizontal delta; handle both cases.
            let (dx, dy) = if shift { (scroll.x + scroll.y, 0.0) } else { (scroll.x, scroll.y) };
            ed.timeline.scroll -= dx / ed.timeline.px_per_frame;
            ed.timeline.scroll_y -= dy;
        }
        ed.timeline.scroll = ed.timeline.scroll.max(-40.0 / ed.timeline.px_per_frame);
    }
    ed.timeline.scroll_y = ed.timeline.scroll_y.clamp(0.0, max_scroll_y);

    // Track rows and their mask rows, top to bottom; only those at least partly visible
    // below the ruler are kept.
    let mut rows: Vec<(usize, Rect)> = Vec::new();
    let mut mask_rows: Vec<MaskRow> = Vec::new();
    let visible = |r: &Rect| r.bottom() > tracks_area.top() && r.top() < tracks_area.bottom();
    let mut y = tracks_area.top() + 4.0 - ed.timeline.scroll_y;
    for (&ti, &n) in order.iter().zip(&mask_counts) {
        let r = Rect::from_min_size(pos2(full.left(), y), vec2(full.width(), TRACK_H));
        if visible(&r) {
            rows.push((ti, r));
        }
        y += TRACK_H;
        for index in 0..n {
            y += 1.0;
            let r = Rect::from_min_size(pos2(full.left(), y), vec2(full.width(), MASK_H));
            if visible(&r) {
                mask_rows.push(MaskRow { ti, index, rect: r });
            }
            y += MASK_H;
        }
        y += TRACK_GAP;
    }
    let new_row = Rect::from_min_size(pos2(full.left(), y), vec2(full.width(), TRACK_H));
    let geo = Geo { lanes, ruler, ppf: ed.timeline.px_per_frame, scroll: ed.timeline.scroll, new_row };

    let painter = ui.painter_at(full);
    painter.rect_filled(full, CornerRadius::ZERO, theme::PANEL);
    draw_ruler(&painter, &geo, ed);
    track_headers(ui, ed, &rows, tracks_area);
    mask_headers(&ui.painter_at(tracks_area), ed, &mask_rows);

    interact(ui, ed, &geo, &rows, &mask_rows);
    // Picking a clip lets go of the transition.
    if !ed.selection.is_empty() {
        ed.selected_transition = None;
    }
    vertical_scrollbar(ui, ed, tracks_area, content_h, max_scroll_y);
    horizontal_scrollbar(ui, ed, hbar, lanes.width());

    let lanes_painter = ui.painter_at(lanes.expand2(vec2(0.0, 0.0)));
    for &(ti, r) in &rows {
        let lane = Rect::from_min_max(pos2(lanes.left(), r.top()), pos2(lanes.right(), r.bottom()));
        let shades = theme::track_shades(ed.seq().tracks[ti].color_rgb());
        lanes_painter.rect_filled(lane, CornerRadius::ZERO, shades.lane);
        draw_track_clips(&lanes_painter, &geo, ed, ti, lane);
    }
    for mr in &mask_rows {
        draw_mask_row(&lanes_painter, &geo, ed, mr, lanes);
    }
    draw_drag_ghost(&lanes_painter, &geo, ed, &rows);
    draw_marquee(&lanes_painter, ed);
    draw_drop_ghost(ui, &lanes_painter, &geo, ed, &rows);
    draw_effect_drop(ui, &lanes_painter, &geo, ed, &rows);
    draw_transition_spots(ui, &lanes_painter, &geo, ed, &rows);
    draw_playhead(&ui.painter_at(Rect::from_min_max(ruler.min, lanes.max)), &geo, ed);
    if max_scroll_y > 0.0 {
        draw_scrollbar(ui, ed, tracks_area, content_h, max_scroll_y);
    }
    draw_hscrollbar(ui, ed, hbar, lanes.width());
}

/// Horizontal scroll range in frames: (first scrollable frame, total length, visible length).
fn hscroll_range(ed: &Editor, view_w: f32) -> (f32, f32, f32) {
    let ppf = ed.timeline.px_per_frame;
    let fps = ed.seq().rate.as_f64() as f32;
    let view = view_w / ppf;
    let start = -40.0 / ppf;
    let dur = ed.seq().duration() as f32;
    // Room past the last clip to keep editing, and never less than what's on screen.
    let end = (dur + (dur * 0.1).max(5.0 * fps)).max(ed.timeline.scroll + view);
    (start, end - start, view)
}

fn hscroll_rects(ed: &Editor, bar: Rect, view_w: f32) -> (Rect, Rect) {
    let (start, total, view) = hscroll_range(ed, view_w);
    let track = Rect::from_min_max(pos2(bar.left() + 2.0, bar.top() + 4.0), pos2(bar.right() - 10.0, bar.bottom() - 3.0));
    let thumb_w = (track.width() * (view / total).min(1.0)).max(30.0).min(track.width());
    let room = (total - view).max(0.0);
    let t = if room > 0.0 { ((ed.timeline.scroll - start) / room).clamp(0.0, 1.0) } else { 0.0 };
    let left = track.left() + (track.width() - thumb_w) * t;
    (track, Rect::from_min_size(pos2(left, track.top()), vec2(thumb_w, track.height())))
}

/// Drag the thumb to scroll through time; click the bar to jump there.
fn horizontal_scrollbar(ui: &mut egui::Ui, ed: &mut Editor, bar: Rect, view_w: f32) {
    let (track, thumb) = hscroll_rects(ed, bar, view_w);
    let (start, total, view) = hscroll_range(ed, view_w);
    let room = (total - view).max(0.0);
    let resp = ui.interact(track.expand2(vec2(0.0, 3.0)), egui::Id::unique("timeline_hscroll"), Sense::click_and_drag());
    let slack = (track.width() - thumb.width()).max(1.0);
    if resp.dragged() {
        ed.timeline.scroll = (ed.timeline.scroll + resp.drag_delta().x * room / slack).max(start);
    } else if resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            let t = ((p.x - track.left() - thumb.width() / 2.0) / slack).clamp(0.0, 1.0);
            ed.timeline.scroll = start + t * room;
        }
    }
}

fn draw_hscrollbar(ui: &egui::Ui, ed: &Editor, bar: Rect, view_w: f32) {
    let (track, thumb) = hscroll_rects(ed, bar, view_w);
    let hovered = ui.rect_contains_pointer(track.expand2(vec2(0.0, 3.0)));
    let p = ui.painter();
    p.rect_filled(track, CornerRadius::same(3), theme::BG_DEEP);
    p.rect_filled(thumb, CornerRadius::same(3), if hovered { theme::ACCENT_SOFT } else { theme::WIDGET_HOVER });
}

fn scrollbar_rects(area: Rect, content_h: f32, scroll_y: f32, max_scroll_y: f32) -> (Rect, Rect) {
    let track = Rect::from_min_max(pos2(area.right() - 8.0, area.top() + 2.0), pos2(area.right() - 2.0, area.bottom() - 2.0));
    let thumb_h = (track.height() * area.height() / content_h).max(24.0).min(track.height());
    let t = if max_scroll_y > 0.0 { scroll_y / max_scroll_y } else { 0.0 };
    let top = track.top() + (track.height() - thumb_h) * t;
    (track, Rect::from_min_size(pos2(track.left(), top), vec2(track.width(), thumb_h)))
}

/// Lets the scrollbar thumb be dragged. Registered after the timeline area so it wins.
fn vertical_scrollbar(ui: &mut egui::Ui, ed: &mut Editor, area: Rect, content_h: f32, max_scroll_y: f32) {
    if max_scroll_y <= 0.0 {
        return;
    }
    let (track, thumb) = scrollbar_rects(area, content_h, ed.timeline.scroll_y, max_scroll_y);
    let resp = ui.interact(track.expand2(vec2(3.0, 0.0)), egui::Id::unique("timeline_vscroll"), Sense::click_and_drag());
    if resp.dragged() {
        let per_px = max_scroll_y / (track.height() - thumb.height()).max(1.0);
        ed.timeline.scroll_y = (ed.timeline.scroll_y + resp.drag_delta().y * per_px).clamp(0.0, max_scroll_y);
    } else if resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            let t = ((p.y - track.top() - thumb.height() / 2.0) / (track.height() - thumb.height()).max(1.0)).clamp(0.0, 1.0);
            ed.timeline.scroll_y = t * max_scroll_y;
        }
    }
}

fn draw_scrollbar(ui: &egui::Ui, ed: &Editor, area: Rect, content_h: f32, max_scroll_y: f32) {
    let (track, thumb) = scrollbar_rects(area, content_h, ed.timeline.scroll_y, max_scroll_y);
    let hovered = ui.rect_contains_pointer(track.expand2(vec2(3.0, 0.0)));
    let p = ui.painter();
    p.rect_filled(track, CornerRadius::same(3), theme::BG_DEEP);
    p.rect_filled(thumb, CornerRadius::same(3), if hovered { theme::ACCENT_SOFT } else { theme::WIDGET_HOVER });
}

fn toolbar(ui: &mut egui::Ui, ed: &mut Editor) {
    ui.horizontal(|ui| {
        let tl = &mut ed.timeline;
        let tool_btn = |ui: &mut egui::Ui, on: bool, glyph: &str, tip: &str| {
            let (fill, ink) = if on { (theme::ON, theme::ON_INK) } else { (theme::WIDGET, theme::TEXT) };
            ui.add(egui::Button::new(RichText::new(glyph).size(15.0).color(ink)).fill(fill).min_size(vec2(28.0, 24.0))).on_hover_text(tip).clicked()
        };
        if tool_btn(ui, tl.tool == Tool::Select, icon::CURSOR, "Selection tool (V)") {
            tl.tool = Tool::Select;
        }
        if tool_btn(ui, tl.tool == Tool::Razor, icon::SCISSORS, "Razor tool (B): click a clip to cut it") {
            tl.tool = Tool::Razor;
        }
        ui.separator();
        if tool_btn(ui, tl.snapping, icon::MAGNET, "Snapping") {
            tl.snapping = !tl.snapping;
        }
        ui.separator();
        if tool_btn(ui, false, icon::ARROW_COUNTER_CLOCKWISE, "Undo (Ctrl+Z)") {
            ed.undo();
        }
        if tool_btn(ui, false, icon::ARROW_CLOCKWISE, "Redo (Ctrl+Y)") {
            ed.redo();
        }
        if tool_btn(ui, false, icon::ALIGN_CENTER_HORIZONTAL, "Cut at playhead (C)") {
            ed.split_at_playhead();
        }
        if tool_btn(ui, false, icon::TRASH, "Delete selected (Del) — Shift+Del ripple deletes") {
            ed.delete_selected(false);
        }
        ui.separator();
        // Keyframes at the playhead: on the picked mask's path, else the clip's transform.
        let here = ed.key_at_playhead();
        let key_btn = |ui: &mut egui::Ui, enabled: bool, glyph: &str, tip: &str| {
            ui.add_enabled(enabled, egui::Button::new(RichText::new(glyph).size(15.0)).min_size(vec2(28.0, 24.0))).on_hover_text(tip).on_disabled_hover_text(tip).clicked()
        };
        if key_btn(ui, here == Some(false), icon::PLUS_CIRCLE, "Add keyframe at the playhead (to the picked mask, or the clip's transform)") {
            ed.add_keyframe();
        }
        if key_btn(ui, here == Some(true), icon::MINUS_CIRCLE, "Remove the keyframe at the playhead") {
            ed.remove_keyframe();
        }
        if tool_btn(ui, false, icon::BEZIER_CURVE, "Graph: the curve to the next keyframe, where the playhead is") {
            ed.show_graph = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let tl = &mut ed.timeline;
            if ui.small_button(icon::PLUS).clicked() {
                tl.px_per_frame = (tl.px_per_frame * 1.25).min(40.0);
            }
            let mut z = tl.px_per_frame.ln();
            if ui.add(egui::Slider::new(&mut z, 0.02f32.ln()..=40f32.ln()).show_value(false)).changed() {
                tl.px_per_frame = z.exp();
            }
            if ui.small_button(icon::MINUS).clicked() {
                tl.px_per_frame = (tl.px_per_frame / 1.25).max(0.02);
            }
            if ui.small_button("Fit").on_hover_text("Zoom to fit the sequence").clicked() {
                tl.fit_request = true;
            }
        });
    });
}

fn draw_ruler(p: &egui::Painter, geo: &Geo, ed: &Editor) {
    let rate = ed.seq().rate;
    let fps = rate.as_f64() as f32;
    p.rect_filled(geo.ruler, CornerRadius::ZERO, theme::PANEL);
    // Pick a label step (in seconds) that leaves ~100 px between labels.
    let steps = [1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0];
    let step_s = steps.into_iter().find(|s| s * fps * geo.ppf >= 100.0).unwrap_or(3600.0);
    let step_f = step_s * fps;
    let minor = step_f / 5.0;
    let first = (geo.frame(geo.ruler.left()) / minor).floor() as i64;
    let last = (geo.frame(geo.ruler.right()) / minor).ceil() as i64;
    for i in first.max(0)..=last {
        let f = i as f32 * minor;
        let x = geo.x(f);
        let major = i % 5 == 0;
        let h = if major { 10.0 } else { 5.0 };
        p.line_segment([pos2(x, geo.ruler.bottom() - h), pos2(x, geo.ruler.bottom())], Stroke::new(1.0, theme::TEXT_DIM.gamma_multiply(0.6)));
        if major {
            p.text(pos2(x + 3.0, geo.ruler.top() + 3.0), Align2::LEFT_TOP, rate.timecode(f.round() as Frame), FontId::monospace(10.0), theme::TEXT_DIM);
        }
    }
}

/// Things asked for from a track header's menu, applied after the headers are drawn.
enum TrackOp {
    StartRename(Id),
    Rename(Id, String),
    CancelRename,
    /// New track of the same kind next to `Id`; `true` = above it on screen.
    Add(Id, bool),
    Delete(Id),
    Color(Id, Option<[u8; 3]>),
    /// A full-frame solid color clip on this track at the playhead.
    AddSolid(Id, [u8; 4]),
    /// Show or hide the track's mask rows.
    FoldMasks(Id),
}

fn track_headers(ui: &mut egui::Ui, ed: &mut Editor, rows: &[(usize, Rect)], clip: Rect) {
    let mut ops = Vec::new();
    for &(ti, r) in rows {
        let head = Rect::from_min_size(r.min, vec2(HEADER_W - 4.0, r.height()));
        let t = &ed.seq().tracks[ti];
        let shades = theme::track_shades(t.color_rgb());
        let hp = ui.painter_at(clip);
        hp.rect_filled(head, CornerRadius::same(3), shades.header);
        // Color strip on the left edge of the header.
        hp.rect_filled(Rect::from_min_size(head.min, vec2(3.0, head.height())), CornerRadius { nw: 3, sw: 3, ne: 0, se: 0 }, shades.color);
        let current_color = t.color;
        let (id, kind, track_name) = (t.id, t.kind, t.name.clone());
        let (mut enabled, mut solo, mut locked) = (t.enabled, t.solo, t.locked);
        // The header background: right-click for the track menu, double-click to rename.
        // Registered before the buttons so they stay clickable on top of it.
        let head_resp = ui.interact(clip.intersect(head), egui::Id::unique(("track_head", id)), Sense::click());
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(head.shrink2(vec2(6.0, 3.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        // Rows partly scrolled under the ruler must not draw (or be clickable) over it.
        child.set_clip_rect(clip.intersect(head));
        child.spacing_mut().item_spacing.x = 4.0;
        let renaming = ed.timeline.renaming.as_mut().filter(|(rid, _)| *rid == id);
        if let Some((_, buf)) = renaming {
            let resp = crate::app::rename_field(&mut child, buf, HEADER_W - 16.0, Some(FontId::proportional(12.0)));
            if resp.lost_focus() {
                let cancel = child.input(|i| i.key_pressed(egui::Key::Escape));
                ops.push(if cancel { TrackOp::CancelRename } else { TrackOp::Rename(id, buf.clone()) });
            }
            continue;
        }
        // Fold/unfold the mask rows under the track (only when it has masks).
        if mask_rows_of(&ed.seq().tracks[ti]) > 0 {
            let open = !ed.timeline.folded.contains(&id);
            let caret = egui::Button::new(RichText::new(if open { icon::CARET_DOWN } else { icon::CARET_RIGHT }).size(11.0).color(theme::TEXT_DIM)).frame(false).min_size(vec2(12.0, 12.0));
            if child.add(caret).on_hover_text(if open { "Hide masks" } else { "Show masks" }).clicked() {
                ops.push(TrackOp::FoldMasks(id));
            }
        }
        let name_resp = child.add(egui::Label::new(RichText::new(track_name).strong().size(12.0)).sense(Sense::click()).truncate());
        child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let toggle = |ui: &mut egui::Ui, on: bool, text: &str, tip: &str| {
                let color = if on { theme::ON } else { theme::TEXT_DIM.gamma_multiply(0.7) };
                ui.add(egui::Button::new(RichText::new(text).size(13.5).color(color)).frame(false)).on_hover_text(tip).clicked()
            };
            match kind {
                TrackKind::Video => {
                    if toggle(ui, enabled, if enabled { icon::EYE } else { icon::EYE_SLASH }, "Show / hide track") {
                        enabled = !enabled;
                    }
                }
                TrackKind::Audio => {
                    if toggle(ui, solo, "S", "Solo") {
                        solo = !solo;
                    }
                    if toggle(ui, !enabled, if enabled { icon::SPEAKER_HIGH } else { icon::SPEAKER_SLASH }, "Mute") {
                        enabled = !enabled;
                    }
                }
            }
            if toggle(ui, locked, if locked { icon::LOCK } else { icon::LOCK_OPEN }, "Lock track") {
                locked = !locked;
            }
        });
        if head_resp.double_clicked() || name_resp.double_clicked() {
            ops.push(TrackOp::StartRename(id));
        }
        let menu = |ui: &mut egui::Ui, ops: &mut Vec<TrackOp>| {
            let what = if kind == TrackKind::Video { "Video" } else { "Audio" };
            if ui.button(format!("{}  Rename", icon::PENCIL_SIMPLE)).clicked() {
                ops.push(TrackOp::StartRename(id));
                ui.close();
            }
            ui.menu_button(format!("{}  Track Color", icon::PALETTE), |ui| {
                // A grid of swatches; the current one is outlined.
                let now = current_color.unwrap_or(if kind == TrackKind::Video { Track::DEFAULT_VIDEO_COLOR } else { Track::DEFAULT_AUDIO_COLOR });
                egui::Grid::new(("track_colors", id)).spacing([4.0, 4.0]).show(ui, |ui| {
                    for (i, (name, c)) in theme::TRACK_COLORS.iter().enumerate() {
                        let (r, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                        ui.painter().rect_filled(r.shrink(2.0), CornerRadius::same(4), theme::rgb(*c));
                        if *c == now {
                            ui.painter().rect_stroke(r, CornerRadius::same(5), Stroke::new(1.5, Color32::WHITE), StrokeKind::Inside);
                        } else if resp.hovered() {
                            ui.painter().rect_stroke(r, CornerRadius::same(5), Stroke::new(1.0, theme::TEXT_DIM), StrokeKind::Inside);
                        }
                        if resp.on_hover_text(*name).clicked() {
                            ops.push(TrackOp::Color(id, Some(*c)));
                            ui.close();
                        }
                        if i % 6 == 5 {
                            ui.end_row();
                        }
                    }
                });
                if ui.add_enabled(current_color.is_some(), egui::Button::new("Reset to Default")).clicked() {
                    ops.push(TrackOp::Color(id, None));
                    ui.close();
                }
            });
            ui.separator();
            if ui.button(format!("{}  Add {what} Track Above", icon::ARROW_LINE_UP)).clicked() {
                ops.push(TrackOp::Add(id, true));
                ui.close();
            }
            if ui.button(format!("{}  Add {what} Track Below", icon::ARROW_LINE_DOWN)).clicked() {
                ops.push(TrackOp::Add(id, false));
                ui.close();
            }
            if kind == TrackKind::Video {
                ui.separator();
                ui.menu_button(format!("{}  Add Solid Color", icon::PAINT_BUCKET), |ui| {
                    // Any color from the picker; it remembers the last one picked.
                    let key = egui::Id::unique("solid_color_pick");
                    let mut color = ui.data(|d| d.get_temp::<Color32>(key)).unwrap_or(Color32::BLACK);
                    egui::color_picker::color_picker_color32(ui, &mut color, egui::color_picker::Alpha::OnlyBlend);
                    ui.data_mut(|d| d.insert_temp(key, color));
                    ui.add_space(4.0);
                    if ui.add(egui::Button::new(format!("{}  Add", icon::PLUS)).min_size(vec2(ui.available_width(), 24.0))).clicked() {
                        ops.push(TrackOp::AddSolid(id, color.to_srgba_unmultiplied()));
                        ui.close();
                    }
                });
            }
            ui.separator();
            if ui.button(format!("{}  Delete Track", icon::TRASH)).on_hover_text("Removes the track and its clips (Ctrl+Z undoes it)").clicked() {
                ops.push(TrackOp::Delete(id));
                ui.close();
            }
        };
        head_resp.context_menu(|ui| menu(ui, &mut ops));
        name_resp.context_menu(|ui| menu(ui, &mut ops));
        let t = &ed.seq().tracks[ti];
        if (enabled, solo, locked) != (t.enabled, t.solo, t.locked) {
            // Through the edit history: undoable, and marks the project unsaved.
            let name = t.name.clone();
            ed.edit(Edit::SetTrack { track: id, name, locked, enabled, solo });
        }
    }
    for op in ops {
        track_op(ed, op);
    }
}

fn track_op(ed: &mut Editor, op: TrackOp) {
    match op {
        TrackOp::FoldMasks(id) => {
            if !ed.timeline.folded.remove(&id) {
                ed.timeline.folded.insert(id);
            }
        }
        TrackOp::StartRename(id) => {
            let name = ed.seq().track(id).map(|t| t.name.clone()).unwrap_or_default();
            ed.timeline.renaming = Some((id, name));
        }
        TrackOp::CancelRename => ed.timeline.renaming = None,
        TrackOp::Rename(id, name) => {
            ed.timeline.renaming = None;
            let name = name.trim().to_string();
            let Some(t) = ed.seq().track(id) else { return };
            if name.is_empty() || name == t.name {
                return;
            }
            let (locked, enabled, solo) = (t.locked, t.enabled, t.solo);
            ed.edit(Edit::SetTrack { track: id, name, locked, enabled, solo });
        }
        TrackOp::Add(id, above) => {
            let Some(i) = ed.seq().tracks.iter().position(|t| t.id == id) else { return };
            let kind = ed.seq().tracks[i].kind;
            // Video tracks are stored V1 first but drawn V1 at the bottom, so "above" on
            // screen is the next index; audio tracks are drawn in stored order.
            let index = match (kind, above) {
                (TrackKind::Video, true) | (TrackKind::Audio, false) => i + 1,
                _ => i,
            };
            // A default-style name: the sequence renumbers it after its position.
            let track = Track::new(kind, if kind == TrackKind::Video { "V0" } else { "A0" });
            let new_id = track.id;
            if ed.edit(Edit::InsertTrack { track, index }) {
                let name = ed.seq().track(new_id).map(|t| t.name.clone()).unwrap_or_default();
                ed.status = format!("Added track {name}");
            }
        }
        TrackOp::Color(id, color) => {
            if ed.seq().track(id).is_some_and(|t| t.color != color) {
                ed.edit(Edit::SetTrackColor { track: id, color });
            }
        }
        TrackOp::AddSolid(id, rgba) => {
            let Some(t) = ed.seq().track(id) else { return };
            let (start, dur) = (ed.playhead_frame(), ed.seq().rate.seconds_to_frames(5.0));
            if t.locked {
                ed.status = format!("{} is locked", t.name);
                return;
            }
            if !t.is_free(start, dur, None) {
                ed.status = format!("No room on {} at the playhead for a 5 s solid — move the playhead or use another track", t.name);
                return;
            }
            let clip = Clip::new("Solid", ClipSource::Color { rgba }, start, dur);
            let cid = clip.id;
            let name = t.name.clone();
            if ed.edit(Edit::AddClip { track: id, clip }) {
                ed.select_only(cid);
                ed.status = format!("Added a solid color on {name} — change it in the Inspector");
            }
        }
        TrackOp::Delete(id) => {
            let Some(t) = ed.seq().track(id) else { return };
            let (name, n) = (t.name.clone(), t.clips.len());
            if ed.edit(Edit::RemoveTrack { track: id }) {
                ed.status = match n {
                    0 => format!("Deleted track {name} — Ctrl+Z to undo"),
                    n => format!("Deleted track {name} and its {n} clip(s) — Ctrl+Z to undo"),
                };
            }
        }
    }
}

/// Snaps `f` to nearby edit points (playhead, clip edges) when snapping is on.
fn snap(ed: &Editor, geo: &Geo, f: Frame, ignore: &[Id]) -> Frame {
    if !ed.timeline.snapping {
        return f;
    }
    let mut best = f;
    let mut best_d = SNAP_PX / geo.ppf;
    let mut consider = |p: Frame| {
        let d = (p - f).abs() as f32;
        if d < best_d {
            best_d = d;
            best = p;
        }
    };
    consider(0);
    consider(ed.playhead_frame());
    for c in ed.seq().tracks.iter().flat_map(|t| &t.clips).filter(|c| !ignore.contains(&c.id)) {
        consider(c.start);
        consider(c.end());
    }
    best
}

/// How near to a keyframe's diamond the pointer takes it, in pixels.
const KEY_PX: f32 = 7.0;

/// A row under a track showing mask number `index` of each of its clips.
struct MaskRow {
    ti: usize,
    index: usize,
    rect: Rect,
}

/// How many mask rows a track needs: the most masks any of its clips has.
fn mask_rows_of(track: &Track) -> usize {
    if track.kind != TrackKind::Video {
        return 0;
    }
    track.clips.iter().map(|c| c.masks.len()).max().unwrap_or(0)
}

/// The (clip, mask) under `x` in a mask row.
fn mask_at(ed: &Editor, geo: &Geo, mr: &MaskRow, x: f32) -> Option<(Id, Id)> {
    let f = geo.frame(x);
    let track = ed.seq().tracks.get(mr.ti)?;
    let c = track.clips.iter().find(|c| f >= c.start as f32 && f < c.end() as f32)?;
    c.masks.get(mr.index).map(|m| (c.id, m.id))
}

/// The path keyframe under `pos` on a mask row: (clip, mask, keyframe time on the sequence).
fn mask_key_at(ed: &Editor, geo: &Geo, mask_rows: &[MaskRow], pos: Pos2) -> Option<(Id, Id, Frame)> {
    let mr = mask_rows.iter().find(|m| pos.y >= m.rect.top() && pos.y <= m.rect.bottom())?;
    let (clip, mask) = mask_at(ed, geo, mr, pos.x)?;
    let (_, c) = ed.seq().find_clip(clip)?;
    let far = |at: Frame| (geo.x((c.start + at) as f32) - pos.x).abs();
    let keys = c.masks.iter().find(|m| m.id == mask)?.path.keys.iter().map(|k| k.at);
    keys.min_by(|a, b| far(*a).total_cmp(&far(*b))).filter(|at| far(*at) <= KEY_PX).map(|at| (clip, mask, c.start + at))
}

fn mask_headers(p: &egui::Painter, ed: &Editor, mask_rows: &[MaskRow]) {
    for mr in mask_rows {
        let shades = theme::track_shades(ed.seq().tracks[mr.ti].color_rgb());
        // Indented under its track's header.
        let head = Rect::from_min_max(pos2(mr.rect.left() + 12.0, mr.rect.top()), pos2(mr.rect.left() + HEADER_W - 4.0, mr.rect.bottom()));
        p.rect_filled(head, CornerRadius::same(3), shades.header.gamma_multiply(0.75));
        p.text(
            head.left_center() + vec2(8.0, 0.0),
            Align2::LEFT_CENTER,
            format!("{}  Mask {}", icon::PEN_NIB, mr.index + 1),
            FontId::proportional(11.0),
            theme::TEXT_DIM,
        );
    }
}

/// One mask row: a bar for each clip that has that mask, with its name and keyframes.
fn draw_mask_row(p: &egui::Painter, geo: &Geo, ed: &Editor, mr: &MaskRow, lanes: Rect) {
    let lane = Rect::from_min_max(pos2(lanes.left(), mr.rect.top()), pos2(lanes.right(), mr.rect.bottom()));
    let shades = theme::track_shades(ed.seq().tracks[mr.ti].color_rgb());
    p.rect_filled(lane, CornerRadius::ZERO, shades.lane.gamma_multiply(0.8));
    let picked = ed.picked_mask();
    let yellow = Color32::from_rgb(255, 214, 10);
    for c in &ed.seq().tracks[mr.ti].clips {
        let Some(m) = c.masks.get(mr.index) else { continue };
        let r = clip_rect(geo, lane, c.start, c.end());
        if r.right() < lane.left() || r.left() > lane.right() {
            continue;
        }
        let on = picked == Some((c.id, m.id));
        p.rect_filled(r, CornerRadius::same(3), if on { Color32::from_rgb(120, 98, 20) } else { Color32::from_rgb(70, 60, 22) });
        p.rect_stroke(r, CornerRadius::same(3), Stroke::new(if on { 1.5 } else { 1.0 }, if on { yellow } else { yellow.gamma_multiply(0.45) }), StrokeKind::Inside);
        let text_clip = p.with_clip_rect(r.shrink(1.0).intersect(lane));
        text_clip.text(r.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, format!("{}  {}", icon::PEN_NIB, m.name), FontId::proportional(11.0), Color32::from_rgb(255, 236, 170));
        // Path keyframes.
        for k in &m.path.keys {
            let x = geo.x((c.start + Drag::key_place(ed.timeline.drag, c.id, Some(m.id), k.at)) as f32);
            if x >= r.left() && x <= r.right() {
                let ctr = pos2(x, r.center().y);
                let d = 4.0;
                p.add(egui::Shape::convex_polygon(vec![ctr - vec2(0.0, d), ctr + vec2(d, 0.0), ctr + vec2(0.0, d), ctr - vec2(d, 0.0)], yellow, Stroke::NONE));
            }
        }
    }
}

fn row_at(rows: &[(usize, Rect)], y: f32) -> Option<usize> {
    rows.iter().find(|(_, r)| y >= r.top() && y <= r.bottom()).map(|(ti, _)| *ti)
}

#[derive(Clone, Copy)]
enum Hit {
    Body(Id),
    StartEdge(Id),
    EndEdge(Id),
}

impl Hit {
    fn clip(self) -> Id {
        match self {
            Hit::Body(c) | Hit::StartEdge(c) | Hit::EndEdge(c) => c,
        }
    }
}

fn hit_test(ed: &Editor, geo: &Geo, rows: &[(usize, Rect)], pos: Pos2) -> Option<Hit> {
    let ti = row_at(rows, pos.y)?;
    let track = &ed.seq().tracks[ti];
    for c in &track.clips {
        let (x0, x1) = (geo.x(c.start as f32), geo.x(c.end() as f32));
        if pos.x < x0 - 1.0 || pos.x > x1 + 1.0 {
            continue;
        }
        let grab = EDGE_GRAB.min((x1 - x0) / 3.0);
        return Some(if pos.x <= x0 + grab {
            Hit::StartEdge(c.id)
        } else if pos.x >= x1 - grab {
            Hit::EndEdge(c.id)
        } else {
            Hit::Body(c.id)
        });
    }
    None
}

/// Longest the clip may be given its source media (stills and titles are unlimited).
fn source_len(ed: &Editor, clip: &Clip) -> Option<Frame> {
    match clip.source {
        ClipSource::Media(m) => ed.project.media(m).and_then(|m| m.duration_frames(ed.seq().rate)),
        _ => None,
    }
}

/// The clips a Move drag affects: the whole selection if the anchor is part of it.
fn move_group(ed: &Editor, anchor: Id) -> Vec<Id> {
    if ed.is_selected(anchor) && ed.selection.len() > 1 { ed.selection.clone() } else { vec![anchor] }
}

/// How many tracks `group` changes when its clip on `home` is dragged to `to`, held back so
/// none of them leaves the tracks there are. Only clips of the dragged kind change track: a
/// video's linked sound stays on its own.
fn track_shift(ed: &Editor, group: &[Id], home: Id, to: Id) -> isize {
    let Some(kind) = ed.seq().track(home).map(|t| t.kind) else { return 0 };
    let tracks: Vec<&Track> = ed.seq().tracks_of(kind).collect();
    let at = |id: Id| tracks.iter().position(|t| t.id == id).map(|i| i as isize);
    let (Some(from), Some(to)) = (at(home), at(to)) else { return 0 };
    let used = || tracks.iter().enumerate().filter(|(_, t)| t.clips.iter().any(|c| group.contains(&c.id))).map(|(i, _)| i as isize);
    let (first, last) = (used().min().unwrap_or(from), used().max().unwrap_or(from));
    (to - from).clamp(-first, tracks.len() as isize - 1 - last)
}

/// The edit a Move drag would commit: the group moves together in time, and its clips of the
/// dragged kind by the same number of tracks.
fn group_moves(ed: &Editor, anchor: Id, start: Frame, track: Id) -> Vec<ClipMove> {
    let Some((home, a)) = ed.seq().find_clip(anchor) else { return vec![] };
    let group = move_group(ed, anchor);
    let delta = start - a.start;
    let shift = track_shift(ed, &group, home.id, track);
    let tracks: Vec<Id> = ed.seq().tracks_of(home.kind).map(|t| t.id).collect();
    let moved = |t: &Track| if t.kind == home.kind { tracks.iter().position(|id| *id == t.id).and_then(|i| tracks.get(i.checked_add_signed(shift)?)).copied() } else { None };
    group
        .iter()
        .filter_map(|&id| ed.seq().find_clip(id).map(|(t, c)| ClipMove { clip: id, track: moved(t).unwrap_or(t.id), start: c.start + delta }))
        .collect()
}

/// Right-click menu for the selected clips.
fn clip_menu(ui: &mut egui::Ui, ed: &mut Editor) {
    if ed.selection.is_empty() {
        if ui.add_enabled(!ed.clipboard.is_empty(), egui::Button::new(format!("{}  Paste", icon::CLIPBOARD))).clicked() {
            ed.paste_clips();
            ui.close();
        }
        if ui.button(format!("{}  Add Adjustment Layer", icon::SLIDERS_HORIZONTAL)).on_hover_text("Color and effects for everything below it").clicked() {
            ed.add_adjustment();
            ui.close();
        }
        return;
    }
    let clips: Vec<Clip> = ed.selection.iter().filter_map(|id| ed.seq().find_clip(*id).map(|(_, c)| c.clone())).collect();
    let links: Vec<Id> = clips.iter().filter_map(|c| c.link).collect();
    let one_group = clips.len() > 1 && links.len() == clips.len() && links.iter().all(|l| *l == links[0]);
    if !links.is_empty() && ui.button(format!("{}  Unlink Video and Audio", icon::LINK_BREAK)).on_hover_text("Edit picture and sound separately").clicked() {
        // Unlink every clip in the touched groups, so no half-linked clip is left behind.
        let edits: Vec<Edit> = ed
            .seq()
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .filter(|c| c.link.is_some_and(|l| links.contains(&l)))
            .map(|c| Edit::ReplaceClip { clip: Clip { link: None, ..c.clone() } })
            .collect();
        if ed.edit(Edit::Batch(edits)) {
            ed.status = "Unlinked — picture and sound now move separately".into();
        }
        ui.close();
    }
    if clips.len() > 1 && !one_group && ui.button(format!("{}  Link Selected Clips", icon::LINK)).on_hover_text("Move, trim and cut them together").clicked() {
        let link = Some(Id::new());
        let edits: Vec<Edit> = clips.iter().map(|c| Edit::ReplaceClip { clip: Clip { link, ..c.clone() } }).collect();
        if ed.edit(Edit::Batch(edits)) {
            ed.status = format!("Linked {} clips", ed.selection.len());
        }
        ui.close();
    }
    if !links.is_empty() || clips.len() > 1 {
        ui.separator();
    }
    let ctx = ui.ctx().clone();
    let entry = |ui: &mut egui::Ui, on: bool, glyph: &str, name: &str| {
        let hit = ui.add_enabled(on, egui::Button::new(format!("{glyph}  {name}"))).clicked();
        if hit {
            ui.close();
        }
        hit
    };
    let copied = !ed.clipboard.is_empty();
    if entry(ui, true, icon::COPY, "Copy") {
        ed.copy_clips(&ctx);
    }
    if entry(ui, copied, icon::CLIPBOARD, "Paste") {
        ed.paste_clips();
    }
    if entry(ui, copied, icon::PAINT_BRUSH, "Paste Look") {
        ed.paste_look();
    }
    if entry(ui, true, icon::COPY_SIMPLE, "Duplicate") {
        ed.duplicate_clips();
    }
    ui.separator();
    let is_media = |c: &Clip| matches!(c.source, ClipSource::Media(_)) && !c.freeze;
    if let Some(c) = clips.iter().find(|c| is_media(c)) {
        ui.menu_button(format!("{}  Speed", icon::GAUGE), |ui| {
            for s in [25.0, 50.0, 100.0, 150.0, 200.0, 400.0] {
                if ui.selectable_label(c.speed == s, format!("{}×", s / 100.0)).clicked() {
                    ed.set_speed(c.id, s, c.reverse);
                    ui.close();
                }
            }
            ui.separator();
            if ui.selectable_label(c.reverse, "Reverse").clicked() {
                ed.set_speed(c.id, c.speed, !c.reverse);
                ui.close();
            }
            if let Some(v) = clips.iter().find(|c| is_media(c) && ed.is_video(c)) {
                let on = v.smooth().is_some();
                let item = ui.add_enabled(on || v.speed < 100.0, egui::Button::selectable(on, "Smooth Slow-Mo"));
                if item.on_disabled_hover_text("For speeds below 100 %").clicked() {
                    ed.set_smooth(v.id, (!on).then_some(halos_core::Smooth::Motion));
                    ui.close();
                }
            }
        });
    }
    if entry(ui, true, icon::SNOWFLAKE, "Freeze Frame") {
        ed.freeze_frame();
    }
    let off = clips.iter().all(|c| c.disabled);
    if entry(ui, true, if off { icon::EYE } else { icon::EYE_SLASH }, if off { "Turn On" } else { "Turn Off" }) {
        ed.set_enabled(off);
    }
    ui.separator();
    if ui.button(format!("{}  Cut at Playhead", icon::SCISSORS)).clicked() {
        ed.split_at_playhead();
        ui.close();
    }
    if ui.button(format!("{}  Delete", icon::TRASH)).clicked() {
        ed.delete_selected(false);
        ui.close();
    }
    if ui.button(format!("{}  Ripple Delete", icon::ARROW_LINE_LEFT)).on_hover_text("Delete and close the gap").clicked() {
        ed.delete_selected(true);
        ui.close();
    }
}

/// Trims `clip`'s start (or end) edge from `from` to `to`, and the same edge of its
/// selected linked clips that sit at the same place, so picture and sound stay in sync.
/// (After Alt+click only the one clip is selected and is trimmed alone.)
fn linked_trims(ed: &Editor, clip: Id, start_edge: bool, from: Frame, to: Frame) -> Vec<Edit> {
    let mut ids = vec![clip];
    ids.extend(ed.with_links(clip).into_iter().skip(1).filter(|id| ed.is_selected(*id)));
    ids.into_iter()
        .filter_map(|id| ed.seq().find_clip(id).map(|(_, c)| c))
        .filter(|c| if start_edge { c.start == from } else { c.end() == from })
        .map(|c| if start_edge { Edit::Trim { clip: c.id, new_start: to, new_end: c.end() } } else { Edit::Trim { clip: c.id, new_start: c.start, new_end: to } })
        .collect()
}

/// Whether the moves can be applied (checked on a scratch copy).
fn moves_ok(seq: &Sequence, moves: &[ClipMove]) -> bool {
    let mut scratch = seq.clone();
    halos_core::edit::apply(&mut scratch, &Edit::MoveMany { moves: moves.to_vec() }).is_ok()
}

fn marquee_rect(a: Pos2, b: Pos2) -> Rect {
    Rect::from_two_pos(a, b)
}

/// Clips on visible, unlocked tracks touched by the marquee.
fn clips_in_marquee(ed: &Editor, geo: &Geo, rows: &[(usize, Rect)], m: Rect) -> Vec<Id> {
    let mut out = Vec::new();
    for &(ti, r) in rows {
        let track = &ed.seq().tracks[ti];
        if track.locked {
            continue;
        }
        let lane = Rect::from_min_max(pos2(geo.lanes.left(), r.top()), pos2(geo.lanes.right(), r.bottom()));
        for c in &track.clips {
            let cr = clip_rect(geo, lane, c.start, c.end()).intersect(geo.lanes);
            if cr.is_positive() && cr.intersects(m) {
                out.push(c.id);
            }
        }
    }
    out
}

fn interact(ui: &mut egui::Ui, ed: &mut Editor, geo: &Geo, rows: &[(usize, Rect)], mask_rows: &[MaskRow]) {
    let area = Rect::from_min_max(geo.ruler.min, geo.lanes.max);
    let resp = ui.interact(area, egui::Id::unique("timeline_area"), Sense::click_and_drag());
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let ctrl = ui.input(|i| i.modifiers.command);
    // Alt+click / Alt+drag works on one clip without its linked video or sound.
    let alt = ui.input(|i| i.modifiers.alt);

    // Cursor feedback.
    if let Some(pos) = pointer.filter(|p| geo.lanes.contains(*p)) {
        if matches!(ed.timeline.drag, Some(Drag::Marquee { .. })) || (ctrl && ed.timeline.drag.is_none()) {
            // Normal arrow while box-selecting.
        } else if matches!(ed.timeline.drag, Some(Drag::Move { .. })) {
            // Shown as a hand (see the cursor mapping at the end of `HalosApp::ui`).
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if matches!(ed.timeline.drag, Some(Drag::Key { .. })) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        } else if ed.timeline.tool == Tool::Razor {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        } else if let (None, Some(t)) = (ed.timeline.drag, transition_at(ed, geo, rows, pos)) {
            if t.end && !t.locked {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
        } else if matches!(ed.timeline.drag, Some(Drag::Transition { .. })) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        } else if ed.timeline.drag.is_none() && (key_at(ed, geo, rows, pos).is_some() || mask_key_at(ed, geo, mask_rows, pos).is_some()) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        } else if matches!(hit_test(ed, geo, rows, pos), Some(Hit::StartEdge(_) | Hit::EndEdge(_))) || matches!(ed.timeline.drag, Some(Drag::TrimStart { .. } | Drag::TrimEnd { .. })) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
    }

    // Clicks.
    if resp.clicked() {
        ed.selected_transition = None;
        if let Some(pos) = resp.interact_pointer_pos() {
            if let Some(t) = transition_at(ed, geo, rows, pos).filter(|_| ed.timeline.tool == Tool::Select && !ctrl) {
                ed.pick_transition(t.clip, t.at_start);
            } else if geo.ruler.contains(pos) {
                ed.playhead = geo.frame(pos.x).max(0.0).floor() as f64;
            } else if let Some((clip, at)) = key_at(ed, geo, rows, pos).filter(|_| ed.timeline.tool == Tool::Select && !ctrl) {
                // A keyframe diamond: go to it.
                ed.select_only(clip);
                ed.playhead = at as f64;
            } else if let Some(mr) = mask_rows.iter().find(|m| pos.y >= m.rect.top() && pos.y <= m.rect.bottom()) {
                // A mask row: pick that clip's mask (as clicking its line on the picture does).
                // On a keyframe of its path: go to it, too.
                if let Some((_, _, at)) = mask_key_at(ed, geo, mask_rows, pos).filter(|_| ed.timeline.tool == Tool::Select) {
                    ed.playhead = at as f64;
                }
                match mask_at(ed, geo, mr, pos.x) {
                    Some((clip, mask)) => {
                        ed.select_only(clip);
                        ed.selected_mask = Some((clip, mask));
                    }
                    None => {
                        ed.selection.clear();
                        ed.selected_mask = None;
                    }
                }
            } else {
                match hit_test(ed, geo, rows, pos) {
                    Some(Hit::Body(id) | Hit::StartEdge(id) | Hit::EndEdge(id)) => {
                        if ctrl {
                            ed.toggle_selected(id);
                            ed.status = format!("{} clip(s) selected", ed.selection.len());
                        } else if alt && ed.timeline.tool == Tool::Select {
                            ed.select_single(id);
                            ed.status = "Selected one side only — its linked clip stays put".into();
                        } else if ed.timeline.tool == Tool::Razor {
                            let at = snap(ed, geo, geo.frame(pos.x).round() as Frame, &[]);
                            if ed.edit(Edit::Split { clip: id, at }) {
                                ed.status = format!("Cut at {}", ed.seq().rate.timecode(at));
                            }
                        } else {
                            ed.select_only(id);
                        }
                    }
                    None if !ctrl => ed.selection.clear(),
                    None => {}
                }
            }
        }
    }

    // Right-click a clip: select it (unless it already is) and show the clip menu.
    if resp.secondary_clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        if let Some(mr) = mask_rows.iter().find(|m| pos.y >= m.rect.top() && pos.y <= m.rect.bottom()) {
            // A mask row: pick that mask for its menu.
            match mask_at(ed, geo, mr, pos.x) {
                Some((clip, mask)) => {
                    ed.select_only(clip);
                    ed.selected_mask = Some((clip, mask));
                }
                None => {
                    ed.selection.clear();
                    ed.selected_mask = None;
                }
            }
        } else if let Some(t) = transition_at(ed, geo, rows, pos) {
            ed.pick_transition(t.clip, t.at_start);
        } else {
            ed.selected_mask = None;
            ed.selected_transition = None;
            match hit_test(ed, geo, rows, pos) {
                Some(Hit::Body(id) | Hit::StartEdge(id) | Hit::EndEdge(id)) if !ed.is_selected(id) => {
                    if alt { ed.select_single(id) } else { ed.select_only(id) }
                }
                Some(_) => {}
                None => ed.selection.clear(),
            }
        }
    }
    resp.context_menu(|ui| {
        if ed.picked_mask().is_some() {
            if crate::panels::inspector::mask_menu(ui) {
                ed.delete_picked_mask();
            }
        } else if let Some(t) = ed.picked_transition() {
            transition_menu(ui, ed, t);
        } else {
            clip_menu(ui, ed);
        }
    });

    // Drag start.
    if resp.drag_started() {
        ed.timeline.move_check.set(None);
        let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or_default();
        ed.timeline.drag = if geo.ruler.contains(origin) {
            Some(Drag::Playhead)
        } else if ctrl && geo.lanes.contains(origin) {
            ed.selection.clear();
            Some(Drag::Marquee { origin, current: origin })
        } else if let Some(t) = transition_at(ed, geo, rows, origin).filter(|_| ed.timeline.tool == Tool::Select) {
            ed.pick_transition(t.clip, t.at_start);
            if t.locked {
                ed.status = "Track is locked".into();
            }
            let key = egui::Id::unique(("pull_transition", ui.input(|i| i.time).to_bits())).value();
            (t.end && !t.locked).then_some(Drag::Transition { clip: t.clip, at_start: t.at_start, key })
        } else if let Some((clip, mask, at)) =
            key_at(ed, geo, rows, origin).map(|(c, at)| (c, None, at)).or_else(|| mask_key_at(ed, geo, mask_rows, origin).map(|(c, m, at)| (c, Some(m), at))).filter(|_| ed.timeline.tool == Tool::Select)
        {
            // A keyframe: it moves in time, the clip stays.
            ed.select_only(clip);
            if let Some(m) = mask {
                ed.selected_mask = Some((clip, m));
            }
            match ed.seq().find_clip(clip) {
                Some((track, c)) if !track.locked => Some(Drag::Key { clip, mask, from: at - c.start, to: at - c.start, grab: geo.frame(origin.x) - at as f32 }),
                _ => {
                    ed.status = "Track is locked".into();
                    None
                }
            }
        } else if ed.timeline.tool == Tool::Select {
            hit_test(ed, geo, rows, origin).and_then(|hit| {
                let id = match hit {
                    Hit::Body(id) | Hit::StartEdge(id) | Hit::EndEdge(id) => id,
                };
                // Dragging an already-selected clip moves the whole selection;
                // anything else (or trimming) works on just that clip.
                if alt {
                    ed.select_single(id);
                } else if !(matches!(hit, Hit::Body(_)) && ed.is_selected(id)) {
                    ed.select_only(id);
                }
                let (track, c) = ed.seq().find_clip(id)?;
                if track.locked {
                    ed.status = "Track is locked".into();
                    return None;
                }
                Some(match hit {
                    Hit::Body(_) => Drag::Move { clip: id, grab: geo.frame(origin.x).round() as Frame - c.start, start: c.start, track: track.id },
                    Hit::StartEdge(_) => Drag::TrimStart { clip: id, start: c.start },
                    Hit::EndEdge(_) => Drag::TrimEnd { clip: id, end: c.end() },
                })
            })
        } else {
            None
        };
    }

    // Drag update.
    if resp.dragged() {
        if let (Some(pos), Some(drag)) = (resp.interact_pointer_pos(), ed.timeline.drag) {
            let f = geo.frame(pos.x).round() as Frame;
            ed.timeline.drag = Some(match drag {
                Drag::Playhead => {
                    ed.playhead = geo.frame(pos.x).max(0.0).floor() as f64;
                    Drag::Playhead
                }
                Drag::Marquee { origin, .. } => {
                    let current = pos.clamp(geo.lanes.min, geo.lanes.max);
                    let hit = clips_in_marquee(ed, geo, rows, marquee_rect(origin, current));
                    let mut sel: Vec<Id> = Vec::new();
                    for id in hit.into_iter().flat_map(|id| ed.with_links(id)) {
                        if !sel.contains(&id) {
                            sel.push(id);
                        }
                    }
                    ed.selection = sel;
                    Drag::Marquee { origin, current }
                }
                Drag::Move { clip, grab, track, .. } => {
                    let Some((home, c)) = ed.seq().find_clip(clip) else { return };
                    let (dur, kind) = (c.duration, home.kind);
                    let group = move_group(ed, clip);
                    // Earliest start in the group, so the group can't go below frame 0.
                    let group_min = group.iter().filter_map(|id| ed.seq().find_clip(*id)).map(|(_, g)| g.start).min().unwrap_or(c.start);
                    let min_start = c.start - group_min;
                    // Snap whichever anchor edge lands closer to an edit point.
                    let raw = (f - grab).max(min_start);
                    let s1 = snap(ed, geo, raw, &group);
                    let s2 = snap(ed, geo, raw + dur, &group) - dur;
                    let start = if (s1 - raw).abs() <= (s2 - raw).abs() && s1 != raw { s1 } else if s2 != raw { s2 } else { raw };
                    let to = row_at(rows, pos.y).map(|ti| &ed.seq().tracks[ti]).filter(|t| t.kind == kind).map(|t| t.id).unwrap_or(track);
                    // As far as the whole group can go.
                    let shift = track_shift(ed, &group, home.id, to);
                    let tracks: Vec<Id> = ed.seq().tracks_of(kind).map(|t| t.id).collect();
                    let track = tracks.iter().position(|id| *id == home.id).and_then(|i| tracks.get(i.checked_add_signed(shift)?)).copied().unwrap_or(home.id);
                    Drag::Move { clip, grab, start: start.max(min_start), track }
                }
                Drag::Transition { clip, at_start, key } => {
                    let Some((track, _)) = ed.seq().find_clip(clip) else { return };
                    let tr = halos_core::ops::transition_of(track, clip, at_start).cloned();
                    if let (Some(tr), Some(duration)) = (tr, pulled_length(track, clip, at_start, f))
                        && tr.duration != duration
                    {
                        ed.status = format!("Transition: {:.2} s", ed.seq().rate.frames_to_seconds(duration));
                        ed.change_transition(clip, at_start, Some(halos_core::Transition { duration, ..tr }), Some(key));
                    }
                    Drag::Transition { clip, at_start, key }
                }
                Drag::Key { clip, mask, from, grab, .. } => {
                    let Some((_, c)) = ed.seq().find_clip(clip) else { return };
                    // Inside the clip; on the playhead or another clip's edge when it is near.
                    let at = snap(ed, geo, (geo.frame(pos.x) - grab).round() as Frame, &[clip]).clamp(c.start, c.end() - 1);
                    let to = at - c.start;
                    ed.status = format!("Keyframe: {}", ed.seq().rate.timecode(at));
                    Drag::Key { clip, mask, from, to, grab }
                }
                Drag::TrimStart { clip, .. } => {
                    let Some((_, c)) = ed.seq().find_clip(clip) else { return };
                    let min = c.trim_limits(source_len(ed, c)).0;
                    Drag::TrimStart { clip, start: snap(ed, geo, f, &[clip]).clamp(min, c.end() - 1) }
                }
                Drag::TrimEnd { clip, .. } => {
                    let Some((_, c)) = ed.seq().find_clip(clip) else { return };
                    let max = c.trim_limits(source_len(ed, c)).1.max(c.start + 1);
                    Drag::TrimEnd { clip, end: snap(ed, geo, f, &[clip]).clamp(c.start + 1, max) }
                }
            });
        }
    }

    // Drag end: commit as one edit.
    if resp.drag_stopped() {
        if let Some(drag) = ed.timeline.drag.take() {
            let current = |ed: &Editor, id| ed.seq().find_clip(id).map(|(t, c)| (t.id, c.start, c.end()));
            match drag {
                Drag::Playhead | Drag::Transition { .. } => {}
                Drag::Marquee { .. } => {
                    let n = ed.selection.len();
                    ed.status = match n {
                        0 => "No clips in selection".into(),
                        1 => "1 clip selected".into(),
                        n => format!("{n} clips selected — drag to move, Del to delete, C to cut, Esc to clear"),
                    };
                }
                Drag::Move { clip, start, track, .. } => {
                    if current(ed, clip).is_some_and(|(t, s, _)| (t, s) != (track, start)) {
                        let moves = group_moves(ed, clip, start, track);
                        let n = moves.len();
                        if ed.edit(Edit::MoveMany { moves }) && n > 1 {
                            ed.status = format!("Moved {n} clips");
                        }
                    }
                }
                Drag::Key { clip, mask, from, to, .. } => {
                    if let Some(mut c) = ed.seq().find_clip(clip).filter(|_| to != from).map(|(_, c)| c.clone())
                        && c.move_keys(mask, from, to)
                    {
                        let at = c.start + to;
                        if ed.edit(Edit::ReplaceClip { clip: c }) {
                            ed.status = format!("Keyframe moved to {}", ed.seq().rate.timecode(at));
                        }
                    }
                }
                Drag::TrimStart { clip, start } => {
                    if let Some((_, s0, _)) = current(ed, clip).filter(|(_, s, _)| *s != start) {
                        let edits = linked_trims(ed, clip, true, s0, start);
                        ed.edit(Edit::Batch(edits));
                    }
                }
                Drag::TrimEnd { clip, end } => {
                    if let Some((_, _, e0)) = current(ed, clip).filter(|(_, _, e)| *e != end) {
                        let edits = linked_trims(ed, clip, false, e0, end);
                        ed.edit(Edit::Batch(edits));
                    }
                }
            }
        }
    }

    // Media dropped from the Media tab.
    if let Some(payload) = dropped::<MediaDrag>(&resp) {
        if let Some(pos) = pointer {
            drop_media(ed, geo, rows, payload.0, pos);
        }
    }
    // An effect dropped on a clip.
    if let Some(fx) = dropped::<EffectDrag>(&resp)
        && let Some(clip) = pointer.and_then(|pos| hit_test(ed, geo, rows, pos)).map(Hit::clip)
    {
        crate::panels::browser::drop_effect(ed, clip, fx.0);
    }
    // A transition dropped on a clip: on the nearest +.
    if let Some(tr) = dropped::<TransitionDrag>(&resp)
        && let Some((_, spot)) = pointer.and_then(|pos| transition_target(ed, geo, rows, pos))
    {
        ed.put_transition(spot.clip, spot.at_start, tr.0);
    }
}

/// Where a media item would land if dropped at `pos`: (track, clip).
/// Which track a dropped media item goes to.
#[derive(Clone, Copy, PartialEq)]
enum DropTrack {
    Existing(Id),
    /// No audio track can take it: a new one is added at the bottom.
    NewAudio,
}

/// Where a media item would land if dropped at `pos`.
///
/// Video and images go on the video track under the pointer. Audio goes on the audio
/// track under the pointer; dropped anywhere else it takes the first audio track that is
/// free there, and if there is none (or no audio track at all) a new one is made.
fn drop_target(ed: &Editor, geo: &Geo, rows: &[(usize, Rect)], media: Id, pos: Pos2) -> Option<(DropTrack, Clip)> {
    let m = ed.project.media(media)?;
    let rate = ed.seq().rate;
    let duration = m.duration_frames(rate).unwrap_or_else(|| rate.seconds_to_frames(5.0));
    let start = snap(ed, geo, geo.frame(pos.x).round().max(0.0) as Frame, &[]);
    let clip = Clip::new(m.name.clone(), ClipSource::Media(m.id), start, duration);
    let under = row_at(rows, pos.y).map(|ti| &ed.seq().tracks[ti]);
    let target = if m.kind == MediaKind::Audio {
        match under.filter(|t| t.kind == TrackKind::Audio) {
            Some(t) if t.locked => return None,
            Some(t) => DropTrack::Existing(t.id),
            None => ed
                .seq()
                .tracks_of(TrackKind::Audio)
                .find(|t| !t.locked && t.is_free(start, duration, None))
                .map(|t| DropTrack::Existing(t.id))
                .unwrap_or(DropTrack::NewAudio),
        }
    } else {
        let t = under.filter(|t| t.kind == TrackKind::Video && !t.locked)?;
        DropTrack::Existing(t.id)
    };
    Some((target, clip))
}

/// The audio track for a video's sound: the first free unlocked audio track over the
/// clip's time range, or `None` if a new one is needed.
fn free_audio_track(ed: &Editor, start: Frame, duration: Frame) -> Option<Id> {
    ed.seq().tracks_of(TrackKind::Audio).find(|t| !t.locked && t.is_free(start, duration, None)).map(|t| t.id)
}

fn drop_media(ed: &mut Editor, geo: &Geo, rows: &[(usize, Rect)], media: Id, pos: Pos2) {
    let has_sound = ed.project.media(media).is_some_and(|m| m.kind == MediaKind::Video && m.has_audio);
    if has_sound && let Some((DropTrack::Existing(vtrack), mut vclip)) = drop_target(ed, geo, rows, media, pos) {
        // Picture on the video track, sound on its own audio track, linked so they move,
        // trim and cut together (Alt+click edits one side alone).
        let link = Id::new();
        vclip.link = Some(link);
        let mut aclip = vclip.clone();
        aclip.id = Id::new();
        let mut edits = Vec::new();
        let atrack = match free_audio_track(ed, vclip.start, vclip.duration) {
            Some(t) => t,
            None => {
                let t = Track::new(TrackKind::Audio, "A0");
                let id = t.id;
                edits.push(Edit::AddTrack { track: t });
                id
            }
        };
        let vid = vclip.id;
        edits.push(Edit::AddClip { track: vtrack, clip: vclip });
        edits.push(Edit::AddClip { track: atrack, clip: aclip });
        if ed.edit(Edit::Batch(edits)) {
            ed.select_only(vid);
            let a = ed.seq().track(atrack).map(|t| t.name.clone()).unwrap_or_default();
            ed.status = format!("Added video with its sound on {a} (linked — Alt+click to edit one side)");
        }
        return;
    }
    match drop_target(ed, geo, rows, media, pos) {
        Some((DropTrack::Existing(track), clip)) => {
            let id = clip.id;
            if ed.edit(Edit::AddClip { track, clip }) {
                ed.select_only(id);
                ed.status = "Added clip".into();
            }
        }
        Some((DropTrack::NewAudio, clip)) => {
            // One undo step: the new track and the clip on it.
            let track = Track::new(TrackKind::Audio, "A0");
            let (tid, id) = (track.id, clip.id);
            if ed.edit(Edit::Batch(vec![Edit::AddTrack { track }, Edit::AddClip { track: tid, clip }])) {
                ed.select_only(id);
                let name = ed.seq().track(tid).map(|t| t.name.clone()).unwrap_or_default();
                ed.status = format!("Added clip on new audio track {name}");
            }
        }
        None => ed.status = "Drop video and images on a video track (audio can go anywhere)".into(),
    }
}

fn clip_rect(geo: &Geo, lane: Rect, start: Frame, end: Frame) -> Rect {
    Rect::from_min_max(pos2(geo.x(start as f32), lane.top() + 1.0), pos2(geo.x(end as f32), lane.bottom() - 1.0))
}

fn draw_track_clips(p: &egui::Painter, geo: &Geo, ed: &Editor, ti: usize, lane: Rect) {
    let track = &ed.seq().tracks[ti];
    let dragging: Vec<Id> = match ed.timeline.drag {
        Some(Drag::Move { clip, .. }) => move_group(ed, clip),
        Some(Drag::TrimStart { clip, .. } | Drag::TrimEnd { clip, .. }) => vec![clip],
        _ => vec![],
    };
    // Clips are sorted and never overlap, so their ends are sorted too: skip straight
    // to the first visible clip and stop after the last one.
    let (first_f, last_f) = (geo.frame(lane.left()).floor() as Frame, geo.frame(lane.right()).ceil() as Frame);
    let first = track.clips.partition_point(|c| c.end() < first_f);
    for c in track.clips[first..].iter().take_while(|c| c.start <= last_f) {
        let r = clip_rect(geo, lane, c.start, c.end());
        let faded = dragging.contains(&c.id);
        draw_clip(p, ed, c, track, r, faded);
    }
    if dragging.is_empty() {
        let picked = ed.picked_transition();
        for t in track.transitions().filter(|t| t.end >= first_f && t.start <= last_f) {
            let is = |c: Option<&Clip>, start: bool| c.is_some_and(|c| picked == Some((c.id, start)));
            draw_transition(p, &t, track.kind, transition_rect(geo, lane, &t), is(t.to, true) || is(t.from, false));
        }
    }
}

/// A clip's name on the timeline, with marks for linked, frozen and retimed clips.
fn clip_label(c: &Clip) -> String {
    let mut s = String::new();
    if c.link.is_some() {
        s += icon::LINK_SIMPLE;
        s += "  ";
    }
    if c.freeze {
        s += icon::SNOWFLAKE;
        s += "  ";
    }
    s += &c.name;
    if c.speed != 100.0 || c.reverse {
        s += &format!("  {}{:.0}%", if c.reverse { "-" } else { "" }, c.speed);
    }
    s
}

/// Where a transition is drawn and clicked. Under it the clips' edges stay free to trim.
fn transition_rect(geo: &Geo, lane: Rect, t: &halos_core::TransitionSpan) -> Rect {
    let r = clip_rect(geo, lane, t.start, t.end);
    let r = Rect::from_min_max(r.min + vec2(0.0, 2.0), pos2(r.right(), r.top() + r.height() * 0.66));
    if r.width() < 10.0 { Rect::from_center_size(r.center(), vec2(10.0, r.height())) } else { r }
}

/// A transition under the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
struct TransitionHit {
    clip: Id,
    at_start: bool,
    /// On an end that can be pulled.
    end: bool,
    locked: bool,
}

fn transition_at(ed: &Editor, geo: &Geo, rows: &[(usize, Rect)], pos: Pos2) -> Option<TransitionHit> {
    let &(ti, row) = rows.iter().find(|(_, r)| pos.y >= r.top() && pos.y <= r.bottom())?;
    let track = &ed.seq().tracks[ti];
    track.transitions().find_map(|t| {
        let r = transition_rect(geo, row, &t);
        let hit = r.expand2(vec2(3.0, 0.0)).contains(pos) && geo.lanes.contains(pos);
        let (clip, at_start) = t.to.map(|c| (c.id, true)).or(t.from.map(|c| (c.id, false)))?;
        // A fade from or to nothing is fixed at the clip's own edge.
        let near = |x: f32| (pos.x - x).abs() <= 5.0_f32.min(r.width() / 3.0).max(3.0);
        let end = (t.from.is_some() && near(r.left())) || (t.to.is_some() && near(r.right()));
        hit.then_some(TransitionHit { clip, at_start, end, locked: track.locked })
    })
}

/// How long a transition is with one end pulled to frame `f`. On a cut both ends move.
fn pulled_length(track: &Track, clip: Id, at_start: bool, f: Frame) -> Option<Frame> {
    let c = track.clips.iter().find(|c| c.id == clip)?;
    let (d, most) = match track.before(clip).filter(|_| at_start) {
        Some(p) => (2 * (f - c.start).abs(), 2 * p.duration.min(c.duration)),
        None if at_start => (f - c.start, c.duration),
        None => (c.end() - f, c.duration),
    };
    Some(d.clamp(1, most.max(1)))
}

/// Right-click menu of the picked transition.
fn transition_menu(ui: &mut egui::Ui, ed: &mut Editor, (clip, at_start): (Id, bool)) {
    let Some(tr) = ed.seq().find_clip(clip).and_then(|(t, _)| halos_core::ops::transition_of(t, clip, at_start)).cloned() else { return };
    let rate = ed.seq().rate;
    for (secs, label) in [(0.25, "0.25 s"), (0.5, "0.5 s"), (1.0, "1 s"), (2.0, "2 s")] {
        let duration = rate.seconds_to_frames(secs).max(1);
        if ui.selectable_label(tr.duration == duration, label).clicked() {
            ed.change_transition(clip, at_start, Some(halos_core::Transition { duration, ..tr.clone() }), None);
            ui.close();
        }
    }
    ui.separator();
    if ui.button(format!("{}  Delete Transition", icon::TRASH)).clicked() {
        ed.delete_selected(false);
        ui.close();
    }
}

/// A transition over the clips it joins: a light band, with a line from one to the next.
fn draw_transition(p: &egui::Painter, t: &halos_core::TransitionSpan, kind: TrackKind, r: Rect, picked: bool) {
    let p = p.with_clip_rect(r.expand(1.0).intersect(p.clip_rect()));
    p.rect_filled(r, CornerRadius::same(3), Color32::from_black_alpha(140));
    let (a, b) = match (t.from, t.to) {
        (Some(_), None) => (r.left_top(), r.right_bottom()),
        _ => (r.left_bottom(), r.right_top()),
    };
    p.line_segment([a, b], Stroke::new(1.2, Color32::from_white_alpha(170)));
    let edge = if picked { Stroke::new(2.0, theme::ACCENT) } else { Stroke::new(1.0, Color32::from_white_alpha(130)) };
    p.rect_stroke(r, CornerRadius::same(3), edge, StrokeKind::Inside);
    let name = if kind == TrackKind::Audio { "Fade" } else { halos_effects::catalog::transition(&t.transition.kind).map_or("", |s| s.name) };
    if r.width() > 60.0 && r.height() > 14.0 {
        let g = p.layout_no_wrap(name.to_owned(), FontId::proportional(10.5), Color32::WHITE);
        if g.size().x < r.width() - 12.0 {
            let at = Align2::CENTER_CENTER.anchor_size(r.center(), g.size());
            p.rect_filled(at.expand2(vec2(5.0, 1.0)), CornerRadius::same(6), Color32::from_black_alpha(190));
            p.galley(at.min, g, Color32::WHITE);
        }
    }
}

fn draw_clip(p: &egui::Painter, ed: &Editor, c: &Clip, track: &Track, r: Rect, faded: bool) {
    let selected = ed.is_selected(c.id);
    let radius = CornerRadius::same(4);
    let shades = theme::track_shades(track.color_rgb());
    let base = match (&c.source, track.kind) {
        (_, TrackKind::Audio) => shades.audio_clip,
        (ClipSource::Title { .. } | ClipSource::Shape { .. } | ClipSource::Adjustment, _) => shades.title_clip,
        _ => shades.clip,
    };
    let mut fill = base;
    if !track.enabled || c.disabled {
        fill = fill.gamma_multiply(0.45);
    }
    if faded {
        fill = fill.gamma_multiply(0.4);
    }
    p.rect_filled(r, radius, fill);
    let inner = r.shrink2(vec2(6.0, 0.0));
    let text_p = p.with_clip_rect(r.intersect(p.clip_rect()));

    match track.kind {
        TrackKind::Video => {
            let mut x = inner.left();
            if let ClipSource::Media(mid) = c.source {
                if let Some(m) = ed.project.media(mid) {
                    let thumb = Rect::from_min_size(pos2(r.left() + 2.0, r.top() + 2.0), vec2((r.height() - 4.0) * 16.0 / 9.0, r.height() - 4.0));
                    if thumb.width() < r.width() * 0.5 {
                        match ed.thumbs.get(m) {
                            Some(tex) => {
                                let uv = crate::panels::media::cover_uv(tex.resolution_vec2(), thumb);
                                text_p.image(tex.id(), thumb, uv, Color32::WHITE);
                            }
                            None => crate::panels::media::paint_thumb(&text_p, thumb, m),
                        }
                        x = thumb.right() + 6.0;
                    }
                }
            } else {
                let glyph = match &c.source {
                    ClipSource::Shape { kind, .. } => crate::panels::canvas::shape_icon(*kind),
                    ClipSource::Color { .. } => icon::PAINT_BUCKET,
                    ClipSource::Adjustment => icon::SLIDERS_HORIZONTAL,
                    _ => icon::TEXT_T,
                };
                text_p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, glyph, FontId::proportional(13.0), Color32::WHITE);
                x += 14.0;
            }
            let name = clip_label(c);
            text_p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, name, FontId::proportional(11.5), Color32::WHITE);
        }
        TrackKind::Audio => {
            let peaks = clip_peaks(ed, c);
            draw_waveform(&text_p, c, r, shades.wave, peaks.as_deref().map(|v| v.as_slice()), ed.seq().rate, r.center().y + 4.0);
            draw_gain_line(&text_p, c, r);
            let name = clip_label(c);
            text_p.text(pos2(inner.left(), r.top() + 2.0), Align2::LEFT_TOP, name, FontId::proportional(10.5), Color32::from_white_alpha(220));
        }
    }

    let stroke = if selected { Stroke::new(1.5, Color32::WHITE) } else { Stroke::new(1.0, shades.color) };
    p.rect_stroke(r, radius, stroke, StrokeKind::Inside);
    // Keyframes: diamonds along the bottom (the one under the playhead is filled gold).
    if track.kind == TrackKind::Video {
        let here = ed.playhead_frame() - c.start;
        let kp = p.with_clip_rect(r.intersect(p.clip_rect()));
        for at in c.key_times() {
            let at = Drag::key_place(ed.timeline.drag, c.id, None, at);
            let ctr = key_diamond_pos(r, at, r.width() / c.duration.max(1) as f32);
            let d = 4.0;
            let shape = vec![ctr - vec2(0.0, d), ctr + vec2(d, 0.0), ctr + vec2(0.0, d), ctr - vec2(d, 0.0)];
            let fill = if at == here { Color32::from_rgb(255, 214, 10) } else { Color32::WHITE };
            kp.add(egui::Shape::convex_polygon(shape, fill, Stroke::new(1.0, Color32::from_black_alpha(160))));
        }
    }
    if track.kind == TrackKind::Video && r.width() > 24.0 {
        // Trim handles like the mockup's end-of-clip circles.
        p.circle_stroke(pos2(r.right() - 6.0, r.center().y), 3.0, Stroke::new(1.0, Color32::from_white_alpha(200)));
    }
}

/// Where the diamond of a keyframe `at` frames into a clip drawn in `r` goes.
fn key_diamond_pos(r: Rect, at: Frame, px_per_frame: f32) -> Pos2 {
    pos2(r.left() + (at as f32 + 0.5) * px_per_frame, r.bottom() - 7.0)
}

/// The keyframe diamond under `pos` on a clip: (clip, keyframe time on the sequence).
fn key_at(ed: &Editor, geo: &Geo, rows: &[(usize, Rect)], pos: Pos2) -> Option<(Id, Frame)> {
    let ti = row_at(rows, pos.y)?;
    let lane = rows.iter().find(|(t, _)| *t == ti)?.1;
    let track = &ed.seq().tracks[ti];
    if track.kind != TrackKind::Video {
        return None;
    }
    track.clips.iter().find_map(|c| {
        let r = clip_rect(geo, Rect::from_min_max(pos2(geo.lanes.left(), lane.top()), pos2(geo.lanes.right(), lane.bottom())), c.start, c.end());
        if !r.contains(pos) {
            return None;
        }
        let ppf = r.width() / c.duration.max(1) as f32;
        // The nearest, where they are close together.
        let far = |at: Frame| key_diamond_pos(r, at, ppf).distance(pos);
        c.key_times().into_iter().min_by(|a, b| far(*a).total_cmp(&far(*b))).filter(|at| far(*at) <= KEY_PX).map(|at| (c.id, c.start + at))
    })
}

/// The sound's peaks for an audio clip (read in the background: `None` until then, or
/// when it has no sound).
pub(crate) fn clip_peaks(ed: &Editor, c: &Clip) -> Option<crate::waves::Peaks> {
    let ClipSource::Media(id) = c.source else { return None };
    ed.waves.get(ed.project.media(id)?)
}

/// A clip's waveform: bars of the loudest peak under each few pixels, mirrored around
/// the middle. Without peaks (still being read, or silent) just the middle line.
pub(crate) fn draw_waveform(p: &egui::Painter, c: &Clip, r: Rect, wave: Color32, peaks: Option<&[f32]>, rate: FrameRate, mid: f32) {
    // As tall as fits on both sides of the middle line, less a small margin.
    let max_h = ((mid - r.top()).min(r.bottom() - mid) - 3.0).max(1.0);
    let color = wave.gamma_multiply(0.85);
    let x0 = (r.left().max(p.clip_rect().left()) / WAVE_STEP).floor() * WAVE_STEP;
    let x1 = r.right().min(p.clip_rect().right());
    if x1 <= x0 {
        return;
    }
    let Some(peaks) = peaks else {
        p.rect_filled(Rect::from_min_max(pos2(x0.max(r.left()), mid - 0.5), pos2(x1, mid + 0.5)), 0.0, color.gamma_multiply(0.6));
        return;
    };
    // Bars are pixel-aligned rectangles batched into ONE mesh per clip: drawing each bar
    // as its own anti-aliased line made thousands of shapes per frame.
    const BAR_W: f32 = 2.0;
    let frames_per_px = c.duration as f64 / r.width().max(1.0) as f64;
    let mut mesh = egui::Mesh::default();
    mesh.reserve_triangles(((x1 - x0) / WAVE_STEP) as usize * 2 + 2);
    mesh.reserve_vertices(((x1 - x0) / WAVE_STEP) as usize * 4 + 4);
    let mut x = x0.max(r.left());
    while x < x1 {
        let t0 = c.start as f64 + (x - r.left()) as f64 * frames_per_px;
        let peak = crate::waves::peak_between(peaks, c, rate, t0, t0 + WAVE_STEP as f64 * frames_per_px);
        let a = (max_h * peak).round().max(0.5);
        mesh.add_colored_rect(Rect::from_min_max(pos2(x, mid - a), pos2((x + BAR_W).min(x1), mid + a)), color);
        x += WAVE_STEP;
    }
    p.add(mesh);
}

const WAVE_STEP: f32 = 3.0;

fn draw_gain_line(p: &egui::Painter, c: &Clip, r: Rect) {
    if c.gain_keys.is_empty() {
        return;
    }
    let geo_x = |at: Frame| r.left() + r.width() * at as f32 / c.duration.max(1) as f32;
    let y_of = |db: f32| r.top() + 4.0 + (r.height() - 8.0) * (db / -24.0).clamp(0.0, 1.0);
    let mut pts = vec![pos2(r.left(), y_of(c.gain_keys[0].db))];
    pts.extend(c.gain_keys.iter().map(|k| pos2(geo_x(k.at), y_of(k.db))));
    pts.push(pos2(r.right(), y_of(c.gain_keys.last().unwrap().db)));
    p.add(egui::Shape::line(pts.clone(), Stroke::new(1.2, Color32::WHITE)));
    for pt in &pts[1..pts.len() - 1] {
        p.circle_filled(*pt, 3.0, Color32::WHITE);
    }
}

fn draw_drag_ghost(p: &egui::Painter, geo: &Geo, ed: &Editor, rows: &[(usize, Rect)]) {
    let Some(drag) = ed.timeline.drag else { return };
    // (clip, track, new start, new end) for every clip being changed.
    let (ghosts, ok): (Vec<(&Clip, Id, Frame, Frame)>, bool) = match drag {
        Drag::Move { clip, start, track, .. } => {
            let moves = group_moves(ed, clip, start, track);
            let key = (clip, start, track);
            let ok = match ed.timeline.move_check.get() {
                Some((k, ok)) if k == key => ok,
                _ => {
                    let ok = moves_ok(ed.seq(), &moves);
                    ed.timeline.move_check.set(Some((key, ok)));
                    ok
                }
            };
            let g = moves.iter().filter_map(|m| ed.seq().find_clip(m.clip).map(|(_, c)| (c, m.track, m.start, m.start + c.duration))).collect();
            (g, ok)
        }
        Drag::TrimStart { clip, start } => {
            let Some((t, c)) = ed.seq().find_clip(clip) else { return };
            (vec![(c, t.id, start, c.end())], t.is_free(start, c.end() - start, Some(clip)))
        }
        Drag::TrimEnd { clip, end } => {
            let Some((t, c)) = ed.seq().find_clip(clip) else { return };
            (vec![(c, t.id, c.start, end)], t.is_free(c.start, end - c.start, Some(clip)))
        }
        Drag::Playhead | Drag::Marquee { .. } | Drag::Transition { .. } | Drag::Key { .. } => return,
    };
    let color = if ok { theme::ON } else { theme::ACCENT };
    let rate = ed.seq().rate;
    for (i, (clip, track_id, start, end)) in ghosts.into_iter().enumerate() {
        let Some(&(ti, row)) = rows.iter().find(|(ti, _)| ed.seq().tracks[*ti].id == track_id) else { continue };
        let track = &ed.seq().tracks[ti];
        let lane = Rect::from_min_max(pos2(geo.lanes.left(), row.top()), pos2(geo.lanes.right(), row.bottom()));
        let mut ghost = clip.clone();
        ghost.source_in += start - clip.start;
        ghost.start = start;
        ghost.duration = end - start;
        let r = clip_rect(geo, lane, start, end);
        draw_clip(p, ed, &ghost, track, r, false);
        p.rect_stroke(r, CornerRadius::same(4), Stroke::new(2.0, color), StrokeKind::Outside);
        if i == 0 {
            p.text(pos2(r.left(), r.top() - 2.0), Align2::LEFT_BOTTOM, rate.timecode(start), FontId::monospace(10.0), color);
        }
    }
}

fn draw_marquee(p: &egui::Painter, ed: &Editor) {
    if let Some(Drag::Marquee { origin, current }) = ed.timeline.drag {
        let r = marquee_rect(origin, current);
        p.rect_filled(r, CornerRadius::same(2), theme::ON.gamma_multiply(0.15));
        p.rect_stroke(r, CornerRadius::same(2), Stroke::new(1.0, theme::ON), StrokeKind::Inside);
    }
}

/// While an effect is dragged over a clip: outline the clip it would go on.
fn draw_effect_drop(ui: &egui::Ui, p: &egui::Painter, geo: &Geo, ed: &Editor, rows: &[(usize, Rect)]) {
    if !egui::DragAndDrop::has_payload_of_type::<EffectDrag>(ui.ctx()) {
        return;
    }
    let Some(pos) = ui.input(|i| i.pointer.hover_pos()).filter(|p| geo.lanes.contains(*p)) else { return };
    let Some(id) = hit_test(ed, geo, rows, pos).map(Hit::clip) else { return };
    let Some(&(ti, row)) = rows.iter().find(|(ti, _)| ed.seq().tracks[*ti].clips.iter().any(|c| c.id == id)) else { return };
    let track = &ed.seq().tracks[ti];
    let Some(c) = track.clips.iter().find(|c| c.id == id) else { return };
    let lane = Rect::from_min_max(pos2(geo.lanes.left(), row.top()), pos2(geo.lanes.right(), row.bottom()));
    let r = clip_rect(geo, lane, c.start, c.end());
    let ok = track.kind == TrackKind::Video && !track.locked;
    let color = if ok { theme::ON } else { theme::ACCENT };
    p.rect_filled(r, CornerRadius::same(4), color.gamma_multiply(0.2));
    p.rect_stroke(r, CornerRadius::same(4), Stroke::new(2.0, color), StrokeKind::Inside);
    if !ok {
        ui.ctx().set_cursor_icon(CursorIcon::NoDrop);
    }
}

/// A place for a transition: a cut between two touching clips, or a clip's free start or end.
#[derive(Debug, Clone, Copy, PartialEq)]
struct TransitionSpot {
    clip: Id,
    at_start: bool,
    /// The clip before it in a cut.
    joins: Option<Id>,
}

fn transition_spots(track: &Track) -> impl Iterator<Item = TransitionSpot> + '_ {
    track.clips.iter().enumerate().flat_map(|(i, c)| {
        let joins = i.checked_sub(1).map(|j| &track.clips[j]).filter(|p| p.end() == c.start).map(|p| p.id);
        let start = TransitionSpot { clip: c.id, at_start: true, joins };
        let free_end = track.clips.get(i + 1).is_none_or(|n| n.start != c.end());
        [Some(start), free_end.then_some(TransitionSpot { clip: c.id, at_start: false, joins: None })].into_iter().flatten()
    })
}

/// Where a spot's + is drawn: on a cut, or just inside a free edge.
fn spot_x(geo: &Geo, track: &Track, s: &TransitionSpot) -> f32 {
    let Some(c) = track.clips.iter().find(|c| c.id == s.clip) else { return geo.lanes.left() };
    let (a, b) = (geo.x(c.start as f32), geo.x(c.end() as f32));
    let inside = 13.0_f32.min((b - a) / 4.0);
    match (s.at_start, s.joins) {
        (true, Some(_)) => a,
        (true, None) => a + inside,
        _ => b - inside,
    }
}

/// The spot a transition dropped at `pos` goes to, with its track's place in the sequence:
/// the nearest one, anywhere on a clip or close by a +.
fn transition_target(ed: &Editor, geo: &Geo, rows: &[(usize, Rect)], pos: Pos2) -> Option<(usize, TransitionSpot)> {
    let ti = row_at(rows, pos.y)?;
    let track = &ed.seq().tracks[ti];
    if track.locked {
        return None;
    }
    let away = |s: &TransitionSpot| (spot_x(geo, track, s) - pos.x).abs();
    let spot = transition_spots(track).min_by(|a, b| away(a).total_cmp(&away(b)))?;
    (away(&spot) < 22.0 || hit_test(ed, geo, rows, pos).is_some()).then_some((ti, spot))
}

/// While a transition is dragged: a + everywhere it can go, and how long it would be at the
/// one it would land on.
fn draw_transition_spots(ui: &egui::Ui, p: &egui::Painter, geo: &Geo, ed: &Editor, rows: &[(usize, Rect)]) {
    if !egui::DragAndDrop::has_payload_of_type::<TransitionDrag>(ui.ctx()) {
        return;
    }
    let pos = ui.input(|i| i.pointer.hover_pos()).filter(|q| geo.lanes.contains(*q));
    let target = pos.and_then(|q| transition_target(ed, geo, rows, q));
    if target.is_none() && pos.is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::NoDrop);
    }
    // `dim`: on a track the mouse is not on, while it is on another.
    let plus = |at: Pos2, on: bool, dim: bool| {
        let (r, fill, ink) = match (on, dim) {
            (true, _) => (11.0, theme::ACCENT, Color32::WHITE),
            (_, false) => (8.5, theme::ON, theme::ON_INK),
            _ => (6.5, theme::TEXT_DIM, theme::ON_INK),
        };
        p.circle(at, r, fill, Stroke::new(1.5, Color32::from_black_alpha(170)));
        let arm = r * 0.48;
        for d in [vec2(arm, 0.0), vec2(0.0, arm)] {
            p.line_segment([at - d, at + d], Stroke::new(2.0, ink));
        }
    };
    let under = pos.and_then(|q| row_at(rows, q.y));
    for &(ti, row) in rows {
        let track = &ed.seq().tracks[ti];
        // Sound tracks only join in when the mouse is on them.
        if track.locked || (track.kind == TrackKind::Audio && under != Some(ti)) {
            continue;
        }
        let picked = target.filter(|t| t.0 == ti).map(|t| t.1);
        let picked_x = picked.map(|s| spot_x(geo, track, &s));
        // Where clips are too short for all of them, some are left out; zooming in shows them.
        let mut last = f32::NEG_INFINITY;
        for s in transition_spots(track) {
            let x = spot_x(geo, track, &s);
            if x < geo.lanes.left() - 12.0 || x > geo.lanes.right() + 12.0 || x - last < 19.0 || picked_x.is_some_and(|q| (q - x).abs() < 21.0) {
                continue;
            }
            last = x;
            plus(pos2(x, row.center().y), false, under.is_some_and(|u| u != ti));
        }
        let Some((s, x)) = picked.zip(picked_x) else { continue };
        if let Some(c) = track.clips.iter().find(|c| c.id == s.clip) {
            let before = s.joins.and_then(|j| track.clips.iter().find(|c| c.id == j));
            let full = crate::editing::transition_length(ed.seq());
            let (from, to) = match before {
                Some(b) => {
                    let d = full.min(2 * b.duration.min(c.duration));
                    (c.start - d / 2, c.start - d / 2 + d)
                }
                None if s.at_start => (c.start, c.start + full.min(c.duration)),
                None => (c.end() - full.min(c.duration), c.end()),
            };
            let r = clip_rect(geo, row, from, to);
            p.rect_filled(r, CornerRadius::same(4), theme::ON.gamma_multiply(0.3));
            p.rect_stroke(r, CornerRadius::same(4), Stroke::new(1.5, theme::ON), StrokeKind::Inside);
        }
        plus(pos2(x, row.center().y), true, false);
    }
}

fn draw_drop_ghost(ui: &egui::Ui, p: &egui::Painter, geo: &Geo, ed: &Editor, rows: &[(usize, Rect)]) {
    let Some(payload) = egui::DragAndDrop::payload::<MediaDrag>(ui.ctx()) else { return };
    let Some(pos) = ui.input(|i| i.pointer.hover_pos()).filter(|p| geo.lanes.contains(*p)) else { return };
    let Some((target, clip)) = drop_target(ed, geo, rows, payload.0, pos) else {
        ui.ctx().set_cursor_icon(CursorIcon::NoDrop);
        return;
    };
    let (row, ok) = match target {
        DropTrack::Existing(track) => {
            let Some(&(_, row)) = rows.iter().find(|(ti, _)| ed.seq().tracks[*ti].id == track) else { return };
            (row, ed.seq().track(track).is_some_and(|t| t.is_free(clip.start, clip.duration, None)))
        }
        DropTrack::NewAudio => {
            // Preview the track that will be made, just below the last one.
            let lane = Rect::from_min_max(pos2(geo.lanes.left(), geo.new_row.top()), pos2(geo.lanes.right(), geo.new_row.bottom()));
            p.rect_filled(lane, CornerRadius::ZERO, theme::ON.gamma_multiply(0.08));
            p.text(pos2(lane.left() + 6.0, lane.top() - 1.0), Align2::LEFT_BOTTOM, "New audio track", FontId::proportional(10.0), theme::ON);
            (geo.new_row, true)
        }
    };
    let ghost = |row: Rect, ok: bool, label: &str| {
        let lane = Rect::from_min_max(pos2(geo.lanes.left(), row.top()), pos2(geo.lanes.right(), row.bottom()));
        let r = clip_rect(geo, lane, clip.start, clip.end());
        let color = if ok { theme::ON } else { theme::ACCENT };
        p.rect_filled(r, CornerRadius::same(4), color.gamma_multiply(0.35));
        p.rect_stroke(r, CornerRadius::same(4), Stroke::new(1.5, color), StrokeKind::Inside);
        p.text(r.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, label, FontId::proportional(11.0), Color32::WHITE);
    };
    ghost(row, ok, &clip.name);
    // A video with sound: show where its sound will go too.
    let has_sound = ed.project.media(payload.0).is_some_and(|m| m.kind == MediaKind::Video && m.has_audio);
    if has_sound && matches!(target, DropTrack::Existing(_)) {
        let arow = match free_audio_track(ed, clip.start, clip.duration) {
            Some(t) => rows.iter().find(|(ti, _)| ed.seq().tracks[*ti].id == t).map(|(_, r)| *r),
            None => {
                let lane = Rect::from_min_max(pos2(geo.lanes.left(), geo.new_row.top()), pos2(geo.lanes.right(), geo.new_row.bottom()));
                p.rect_filled(lane, CornerRadius::ZERO, theme::ON.gamma_multiply(0.08));
                p.text(pos2(lane.left() + 6.0, lane.top() - 1.0), Align2::LEFT_BOTTOM, "New audio track", FontId::proportional(10.0), theme::ON);
                Some(geo.new_row)
            }
        };
        if let Some(arow) = arow {
            ghost(arow, ok, &format!("{}  {}", icon::LINK_SIMPLE, clip.name));
        }
    }
}

fn draw_playhead(p: &egui::Painter, geo: &Geo, ed: &Editor) {
    let f = ed.playhead_frame();
    let x = geo.x(f as f32);
    if x < geo.lanes.left() || x > geo.lanes.right() {
        return;
    }
    p.line_segment([pos2(x, geo.ruler.top()), pos2(x, geo.lanes.bottom())], Stroke::new(1.5, theme::ACCENT));
    let label = ed.seq().rate.timecode(f);
    let galley = p.layout_no_wrap(label, FontId::monospace(10.0), Color32::WHITE);
    let tag_size = galley.size() + vec2(10.0, 4.0);
    // Keep the timecode tag fully visible at the very start/end of the view.
    let tag_x = x.clamp(geo.lanes.left() + tag_size.x / 2.0, geo.lanes.right() - tag_size.x / 2.0);
    let tag = Rect::from_center_size(pos2(tag_x, geo.ruler.top() + 8.0), tag_size);
    p.rect_filled(tag, CornerRadius::same(3), theme::ACCENT);
    p.galley(tag.min + vec2(5.0, 2.0), galley, Color32::WHITE);
    let tri = vec![pos2(x - 5.0, tag.bottom()), pos2(x + 5.0, tag.bottom()), pos2(x, tag.bottom() + 6.0)];
    p.add(egui::Shape::convex_polygon(tri, theme::ACCENT, Stroke::NONE));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solids(spans: &[(Frame, Frame)]) -> (Editor, Vec<Id>) {
        let mut ed = Editor::new(halos_core::Project::new("T"));
        let track = ed.seq().tracks.last().unwrap().id; // V1, the top one
        let clips: Vec<Clip> = spans.iter().map(|(s, d)| Clip::new("c", ClipSource::Color { rgba: [255; 4] }, *s, *d)).collect();
        let ids = clips.iter().map(|c| c.id).collect();
        ed.edit(Edit::Batch(clips.into_iter().map(|clip| Edit::AddClip { track, clip }).collect()));
        (ed, ids)
    }

    #[test]
    fn transitions_go_at_the_start_the_cuts_and_the_end() {
        let (ed, id) = solids(&[(0, 60), (60, 60), (200, 60)]);
        let got: Vec<_> = transition_spots(&ed.seq().tracks.last().unwrap()).map(|s| (s.clip, s.at_start, s.joins)).collect();
        assert_eq!(got, [(id[0], true, None), (id[1], true, Some(id[0])), (id[1], false, None), (id[2], true, None), (id[2], false, None)], "one for a cut, two around a gap");
    }

    #[test]
    fn a_dragged_effect_lands_on_the_clip() {
        use egui::{Event, Modifiers, PointerButton};
        let (mut ed, id) = solids(&[(0, 100)]);
        (ed.timeline.fit_request, ed.timeline.px_per_frame, ed.timeline.scroll) = (false, 4.0, -10.0);
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx);
        let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let (away, at) = (pos2(20.0, 300.0), pos2(300.0, 84.0));
        for (k, events) in [vec![], vec![Event::PointerMoved(away), button(away, true)], vec![Event::PointerMoved(at)], vec![button(at, false)]].into_iter().enumerate() {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 400.0))), time: Some(k as f64 * 0.05), events, ..Default::default() };
            ctx.run_ui(input, |ui| super::ui(ui, &mut ed)).textures_delta.clear();
            if k == 1 {
                egui::DragAndDrop::set_payload(&ctx, EffectDrag("gaussian_blur"));
            }
        }
        assert_eq!(ed.seq().find_clip(id[0]).unwrap().1.effects.len(), 1);
    }

    /// Drags clips up and down with the mouse, the way a person does.
    #[test]
    fn linked_clips_and_groups_change_track() {
        use egui::{Event, Modifiers, PointerButton};
        // A video on the lowest video track with its sound, and a solid on the track above it.
        let build = || {
            let mut p = halos_core::Project::new("T");
            let seq = &mut p.sequences[0];
            while seq.tracks_of(TrackKind::Video).count() < 3 {
                halos_core::edit::apply(seq, &Edit::AddTrack { track: Track::new(TrackKind::Video, "V") }).unwrap();
            }
            halos_core::edit::apply(seq, &Edit::AddTrack { track: Track::new(TrackKind::Audio, "A") }).unwrap();
            let order = display_order(&seq.tracks);
            let rows: Vec<Id> = order.iter().map(|i| seq.tracks[*i].id).collect();
            let sound = order.iter().map(|i| &seq.tracks[*i]).find(|t| t.kind == TrackKind::Audio).unwrap().id;
            let link = Some(Id::new());
            let mut clips = [0, 0, 200].map(|at| Clip::new("c", ClipSource::Color { rgba: [255; 4] }, at, 100));
            (clips[0].link, clips[1].link) = (link, link);
            let ids = [clips[0].id, clips[1].id, clips[2].id];
            for (clip, track) in clips.into_iter().zip([rows[2], sound, rows[1]]) {
                seq.tracks.iter_mut().find(|t| t.id == track).unwrap().clips.push(clip);
            }
            let mut ed = Editor::new(p);
            (ed.timeline.fit_request, ed.timeline.px_per_frame, ed.timeline.scroll, ed.timeline.snapping) = (false, 2.0, -10.0, false);
            (ed, ids, rows)
        };
        // Drags from one row to another (0 = the top one), `by` frames sideways.
        let drag = |ed: &mut Editor, x: f32, from: usize, to: usize, by: f32| {
            let ctx = egui::Context::default();
            theme::install_fonts(&ctx);
            let y = |row: usize| 84.0 + row as f32 * (TRACK_H + TRACK_GAP);
            let (a, b) = (pos2(HEADER_W + (x + 10.0) * 2.0, y(from)), pos2(HEADER_W + (x + by + 10.0) * 2.0, y(to)));
            let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            for (k, events) in [vec![], vec![Event::PointerMoved(a)], vec![button(a, true)], vec![Event::PointerMoved(a.lerp(b, 0.5))], vec![Event::PointerMoved(b)], vec![button(b, false)], vec![]].into_iter().enumerate() {
                let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 500.0))), time: Some(k as f64 * 0.05), events, ..Default::default() };
                ctx.run_ui(input, |ui| super::ui(ui, ed)).textures_delta.clear();
            }
        };
        let place = |ed: &Editor, id: Id| ed.seq().find_clip(id).map(|(t, c)| (t.id, c.start)).unwrap();

        // The linked video goes to the top track; its sound stays where it was.
        let (mut ed, [v, a, _], rows) = build();
        let sound = place(&ed, a).0;
        drag(&mut ed, 50.0, 2, 0, 0.0);
        assert_eq!((place(&ed, v), place(&ed, a)), ((rows[0], 0), (sound, 0)));
        // And back down, later in time: the sound follows in time only.
        drag(&mut ed, 50.0, 0, 2, 20.0);
        assert_eq!((place(&ed, v), place(&ed, a)), ((rows[2], 20), (sound, 20)));
        ed.undo();
        assert_eq!((place(&ed, v), place(&ed, a)), ((rows[0], 0), (sound, 0)), "one undo step");

        // Two clips on neighboring tracks keep their distance and stop at the top track.
        let (mut ed, [v, a, s], rows) = build();
        let sound = place(&ed, a).0;
        ed.selection = vec![v, a, s];
        drag(&mut ed, 50.0, 2, 0, 0.0);
        assert_eq!((place(&ed, v), place(&ed, s), place(&ed, a)), ((rows[1], 0), (rows[0], 200), (sound, 0)));
    }

    /// Drags a transition over the timeline and lets go on each +, on a clip's body and on nothing.
    #[test]
    fn a_dragged_transition_lands_on_the_nearest_plus() {
        use egui::{Event, Modifiers, PointerButton};
        let drop = |x: f32, y_track: f32| {
            let (mut ed, id) = solids(&[(0, 100), (100, 100)]);
            (ed.timeline.fit_request, ed.timeline.px_per_frame, ed.timeline.scroll) = (false, 4.0, -10.0);
            let ctx = egui::Context::default();
            theme::install_fonts(&ctx);
            let mut time = 0.0;
            let mut frame = |ed: &mut Editor, events: Vec<Event>| {
                time += 0.05;
                let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 400.0))), time: Some(time), events, ..Default::default() };
                ctx.run_ui(input, |ui| super::ui(ui, ed)).textures_delta.clear();
            };
            frame(&mut ed, vec![]);
            let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            let away = pos2(20.0, 300.0); // clear of the scrollbar and the tracks
            frame(&mut ed, vec![Event::PointerMoved(away), button(away, true)]);
            egui::DragAndDrop::set_payload(&ctx, TransitionDrag("wipe"));
            let at = pos2(HEADER_W + (x + 10.0) * 4.0, y_track);
            frame(&mut ed, vec![Event::PointerMoved(at)]);
            assert!(ed.seq().tracks.last().unwrap().transitions().next().is_none(), "nothing before letting go");
            frame(&mut ed, vec![button(at, false)]);
            let got: Vec<_> = ed.seq().tracks.last().unwrap().transitions().map(|t| (t.from.map(|c| c.id), t.to.map(|c| c.id))).collect();
            (got, id)
        };
        let lane = 84.0;
        let (got, id) = drop(3.0, lane);
        assert_eq!(got, [(None, Some(id[0]))], "at the start");
        let (got, id) = drop(100.0, lane);
        assert_eq!(got, [(Some(id[0]), Some(id[1]))], "at the cut");
        let (got, id) = drop(70.0, lane);
        assert_eq!(got, [(Some(id[0]), Some(id[1]))], "on a clip, nearer its end");
        let (got, id) = drop(199.0, lane);
        assert_eq!(got, [(Some(id[1]), None)], "at the end");
        assert!(drop(230.0, lane).0.is_empty(), "past the clips");
        assert!(drop(100.0, 200.0).0.is_empty(), "under the tracks with clips");
    }

    #[test]
    fn a_transition_is_picked_pulled_and_deleted() {
        use egui::{Event, Modifiers, PointerButton};
        let (mut ed, id) = solids(&[(0, 100), (100, 100)]);
        (ed.timeline.fit_request, ed.timeline.px_per_frame, ed.timeline.scroll) = (false, 4.0, -10.0);
        ed.put_transition(id[1], true, "wipe");
        ed.selected_transition = None;
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx);
        let mut time = 0.0;
        let mut frame = |ed: &mut Editor, events: Vec<Event>| {
            time += 0.05;
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 400.0))), time: Some(time), events, ..Default::default() };
            ctx.run_ui(input, |ui| super::ui(ui, ed)).textures_delta.clear();
        };
        let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        // The upper part of the top track's row.
        let at = |f: f32| pos2(HEADER_W + (f + 10.0) * 4.0, 76.0);
        let length = |ed: &Editor| ed.seq().tracks.last().unwrap().transitions().next().map(|t| (t.start, t.end));
        let (a, b) = length(&ed).unwrap();
        assert_eq!((a + b) / 2, 100);
        frame(&mut ed, vec![]);
        for press in [true, false] {
            frame(&mut ed, vec![Event::PointerMoved(at(104.0)), button(at(104.0), press)]);
        }
        assert_eq!(ed.picked_transition(), Some((id[1], true)));
        assert!(ed.selection.is_empty());
        // Its right end, 10 frames further.
        frame(&mut ed, vec![Event::PointerMoved(at(b as f32)), button(at(b as f32), true)]);
        for k in 1..=10 {
            frame(&mut ed, vec![Event::PointerMoved(at((b + k) as f32))]);
        }
        frame(&mut ed, vec![button(at((b + 10) as f32), false)]);
        assert_eq!(length(&ed), Some((a - 10, b + 10)), "both ends move");
        ed.undo();
        assert_eq!(length(&ed), Some((a, b)), "one undo step");
        ed.delete_selected(false);
        assert_eq!((length(&ed), ed.seq().tracks.last().unwrap().clips.len()), (None, 2), "only the transition goes");
        // A clip still gets picked, and lets go of a transition.
        ed.put_transition(id[1], true, "wipe");
        for press in [true, false] {
            frame(&mut ed, vec![Event::PointerMoved(at(40.0)), button(at(40.0), press)]);
        }
        assert_eq!((ed.selection.clone(), ed.picked_transition()), (vec![id[0]], None));
    }

    /// Keyframes are dragged along the clip, and along a mask's row; the clip stays.
    #[test]
    fn keyframes_are_dragged_in_time() {
        use egui::{Event, Modifiers, PointerButton};
        let (mut ed, id) = solids(&[(20, 100)]);
        (ed.timeline.fit_request, ed.timeline.px_per_frame, ed.timeline.scroll, ed.timeline.snapping) = (false, 4.0, -10.0, false);
        let mut c = ed.seq().find_clip(id[0]).unwrap().1.clone();
        for p in [&mut c.transform.pos_x, &mut c.transform.scale] {
            p.toggle_animation(10);
            p.set_at(50, 7.0);
        }
        c.transform.rotation.toggle_animation(80);
        let mut m = halos_core::Mask::new("M");
        m.path.toggle_animation(30);
        let mask = m.id;
        c.masks.push(m);
        ed.edit(Edit::ReplaceClip { clip: c });
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx);
        let mut time = 0.0;
        let mut drag = |ed: &mut Editor, a: Pos2, b: Pos2| {
            let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            let steps = (1..=5).map(|k| vec![Event::PointerMoved(a.lerp(b, k as f32 / 5.0))]);
            for events in [vec![], vec![Event::PointerMoved(a)], vec![button(a, true)]].into_iter().chain(steps).chain([vec![button(b, false)], vec![]]) {
                time += 0.05;
                let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 400.0))), time: Some(time), events, ..Default::default() };
                ctx.run_ui(input, |ui| super::ui(ui, ed)).textures_delta.clear();
            }
        };
        let clip = |ed: &Editor| ed.seq().find_clip(id[0]).unwrap().1.clone();
        let times = |p: &halos_core::Param| p.keys.iter().map(|k| k.at).collect::<Vec<_>>();
        drag(&mut ed, pos2(0.0, 0.0), pos2(0.0, 0.0)); // lays it out
        // Where the row is: its diamonds are 7 px over the clip's bottom.
        let top = 84.0 - TRACK_H / 2.0;
        let y = (0..TRACK_H as i32).map(|k| top + k as f32).find(|y| {
            let mut at = clip(&ed).transform.pos_x.clone();
            at.move_key(50, 60);
            drag(&mut ed, pos2(HEADER_W + 80.5 * 4.0, *y), pos2(HEADER_W + 90.5 * 4.0, *y));
            let hit = times(&clip(&ed).transform.pos_x) == times(&at);
            if !hit {
                ed.undo();
            }
            hit
        });
        assert!(y.is_some(), "the keyframe can be taken with the mouse");
        let (y, c) = (y.unwrap() + 4.0, clip(&ed));
        assert_eq!((c.start, c.duration), (20, 100), "the clip stays");
        assert_eq!((times(&c.transform.scale), times(&c.transform.rotation)), (vec![10, 60], vec![80]), "all at that time move, others don't");
        assert_eq!(c.transform.scale.at(60.0), 7.0, "with its value");
        ed.undo();
        assert_eq!(times(&clip(&ed).transform.scale), [10, 50], "one undo step");
        // Past another keyframe, and not out of the clip.
        drag(&mut ed, pos2(HEADER_W + 40.5 * 4.0, y), pos2(HEADER_W + 200.0 * 4.0, y));
        assert_eq!(times(&clip(&ed).transform.scale), [50, 99]);
        ed.undo();
        // The mask's own row, right under the track.
        let hit = (3..40).any(|k| {
            let y = top + TRACK_H + k as f32;
            drag(&mut ed, pos2(HEADER_W + 60.0 * 4.0, y), pos2(HEADER_W + 75.0 * 4.0, y));
            clip(&ed).masks[0].path.keys[0].at == 45
        });
        assert!(hit && ed.picked_mask() == Some((id[0], mask)));
        assert_eq!((clip(&ed).start, times(&clip(&ed).transform.scale)), (20, vec![10, 50]));
    }

    #[test]
    fn add_solid_fills_a_free_spot_only() {
        let mut ed = Editor::new(halos_core::Project::new("T"));
        let v1 = ed.seq().tracks[0].id;
        track_op(&mut ed, TrackOp::AddSolid(v1, [255, 0, 0, 255]));
        let t = ed.seq().track(v1).unwrap();
        assert_eq!(t.clips.len(), 1);
        assert!(matches!(t.clips[0].source, ClipSource::Color { rgba: [255, 0, 0, 255] }));
        assert_eq!(t.clips[0].duration, ed.seq().rate.seconds_to_frames(5.0));
        assert!(ed.selection.contains(&t.clips[0].id));
        // Same spot again: refused, nothing changes.
        track_op(&mut ed, TrackOp::AddSolid(v1, [0, 0, 255, 255]));
        assert_eq!(ed.seq().track(v1).unwrap().clips.len(), 1);
        assert!(ed.status.starts_with("No room"));
    }
}
