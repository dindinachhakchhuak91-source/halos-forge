//! The Animation workspace: drawing and painting, one picture or frame by frame.
//!
//! - Middle: the canvas (a page the size of the sequence), with the Tray floating at its
//!   bottom (Hand | Brush, Smudge, Eraser, Fill, Blur, pick a color | color) and the options
//!   of the tool in use over it.
//! - Top left: actions, adjustments, selection, transform, the frames on or off, undo and
//!   redo (see `anim_tasks.rs`). Left edge: brush size and opacity.
//! - Top right: the Layers card, which folds up to its title.
//! - Bottom: the frame bar, and under it a sound bar once the animation has sound. Hidden,
//!   this is a plain drawing app.
//!
//! Frames, layers and onion skin live in the sequence's `Drawing` (undoable); the tool,
//! color and active layer in `project.view.draw`.

use egui::{Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};
use egui_phosphor::regular as icon;
use halos_core::drawing::{DrawState, SmoothingKind};
use halos_core::paint::Press;
use halos_core::{BrushKind, Clip, ClipSource, DrawTool, Drawing, Edit, FrameRate, Id, LayerBlend, LayerItem, MediaKind, PlayMode, SeqKind, TrackKind};

use crate::app::Editor;
use crate::keymap::Action;
use crate::panels::anim_paint::{Page, Paint, cover_around, rot_vec};
use crate::panels::{anim_tasks, image};
use crate::theme;

/// Width of one sequence frame in the frame bar.
const CELL: f32 = 46.0;
const HEADER_H: f32 = 34.0;
const FRAMES_H: f32 = 58.0;
const SOUND_H: f32 = 44.0;

/// Height of the Tray.
pub(super) const TRAY_H: f32 = 44.0;

/// How the canvas is looked at (zoom 1 = the page fits). Nothing here changes the drawing.
#[derive(Debug, Clone, Copy)]
pub struct View {
    pub zoom: f32,
    pub pan: Vec2,
    /// Turned by this much (radians, clockwise).
    pub turn: f32,
    /// Mirrored left to right.
    pub flip: bool,
}

impl Default for View {
    fn default() -> Self {
        View { zoom: 1.0, pan: Vec2::ZERO, turn: 0.0, flip: false }
    }
}

pub fn show(ui: &mut egui::Ui, ed: &mut Editor) {
    // The app opens the animation's own sequence with this workspace (`sync_sequence`).
    if !ed.seq().kind.is_drawing() {
        return;
    }
    let full = ui.available_rect_before_wrap();
    ui.allocate_rect(full, Sense::hover());
    let picture = image::is_image(ed);
    let cast = super::cast::is(ed);
    if cast && super::cast::stage(ed) != halos_core::Stage::Draw {
        let mut paint = std::mem::take(&mut ed.anim_paint);
        super::cast_pose::show(ui, ed, &mut paint, full);
        ed.anim_paint = paint;
        return;
    }
    image::settle_tool(ed);
    let has_sound = sound_clips(ed).next().is_some();
    let frames = frames_shown(ed);
    let tl_h = if cast { super::cast::PAGES_H } else { HEADER_H + FRAMES_H + if has_sound { SOUND_H } else { 0.0 } + 18.0 };
    let canvas = if frames || cast { Rect::from_min_max(full.min, pos2(full.max.x, (full.max.y - tl_h - 4.0).max(full.min.y + 40.0))) } else { full };
    let bar = Rect::from_min_max(pos2(full.min.x, full.max.y - tl_h), full.max);

    // The painter lives in the editor; taken out while the panels borrow the editor.
    let mut paint = std::mem::take(&mut ed.anim_paint);
    if picture {
        image::take_dropped(ui, ed, &mut paint);
        if image::starting(ed, &paint) {
            image::start_page(ui, ed, &mut paint, full);
            ed.anim_paint = paint;
            return;
        }
    }
    if !ui.ctx().egui_wants_keyboard_input() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        anim_tasks::enter(ed, &mut paint);
    }
    if !ui.ctx().egui_wants_keyboard_input() && ui.input(|i| i.key_pressed(egui::Key::Backspace)) {
        paint.pen_back(ed, false);
    }
    paint.pen.settle(ed);
    anim_tasks::prepare(ui.ctx(), ed, &mut paint);
    super::photo::work(ui.ctx(), ed, &mut paint);
    // For photos the right side is a column of its own, beside the canvas.
    let side = super::photo::editing(ed).then(|| Rect::from_min_max(pos2(canvas.right() - super::photo::COLUMN, canvas.top()), canvas.max));
    let canvas = side.map_or(canvas, |s| Rect::from_min_max(canvas.min, pos2(s.left() - 6.0, canvas.bottom())));
    canvas_area(ui, ed, &mut paint, canvas);
    super::photo::busy_note(&ui.painter_at(canvas), canvas, &paint);
    // How far up the Tray is: 0 hidden below the canvas, 1 out.
    let tray = spring(ui, egui::Id::unique("anim_tray_shown"), if ed.project.view.draw.tray_open { 1.0 } else { 0.0 });
    let press = if tray > 0.001 { tool_bar(ui, ed, &mut paint, canvas, tray) } else { None };
    let over = anim_tasks::options(ui, ed, &mut paint, canvas, tray);
    if let Some(button) = press {
        press_panel(ui, ed, canvas, button, over);
    }
    side_bar(ui, ed, &mut paint, canvas);
    anim_tasks::top_bar(ui, ed, &mut paint, canvas);
    match side {
        Some(s) => super::photo::column(ui, ed, &mut paint, s),
        None => {
            (paint.without, paint.rough) = (None, false);
            layers_card(ui, ed, &mut paint, canvas);
        }
    }
    if picture {
        image::mode_switch(ui, ed, &mut paint, canvas);
    }
    if cast {
        super::cast::switch(ui, ed, &mut paint, canvas);
    }
    view_button(ui, ed, canvas);
    anim_tasks::reference_window(ui, ed, &mut paint, canvas);
    if frames {
        timeline(ui, ed, &mut paint, bar, has_sound);
    } else {
        // One picture, or a character's pages: nothing to play.
        ed.playing = false;
        if cast && super::cast::is(ed) && super::cast::stage(ed) == halos_core::Stage::Draw {
            super::cast::pages(ui, ed, &mut paint, bar);
        }
    }
    ed.anim_paint = paint;
}

/// The frame bar shows: never for a picture in the Image workspace.
fn frames_shown(ed: &Editor) -> bool {
    ed.project.view.draw.frames_open && ed.seq().kind == SeqKind::Animation
}

// ---------------------------------------------------------------------------------
// Canvas

fn page_rect(ed: &Editor, area: Rect) -> Rect {
    let (w, h) = (ed.seq().width.max(1) as f32, ed.seq().height.max(1) as f32);
    // Fitted, the page's corners stay clear of the bars around it.
    let room = area.shrink2(vec2(62.0f32.min(area.width() * 0.1), 62.0f32.min(area.height() * 0.1)));
    let fit = (room.width() / w).min(room.height() / h).max(0.01);
    let s = fit * ed.anim_view.zoom;
    Rect::from_center_size(area.center() + ed.anim_view.pan, vec2(w * s, h * s))
}

/// Where the page is on screen.
pub(super) fn page(ed: &Editor, area: Rect) -> Page {
    Page { turn: ed.anim_view.turn, flip: ed.anim_view.flip, ..Page::flat(page_rect(ed, area), ed.seq().width) }
}

/// Zooms the canvas by `factor` and turns it by `turn`, keeping the point at `at` where it is.
fn move_view(v: &mut View, area: Rect, at: egui::Pos2, factor: f32, turn: f32) {
    let new = (v.zoom * factor).clamp(0.1, 32.0);
    let c = area.center() + v.pan;
    let from = rot_vec(c - at, turn) * (new / v.zoom);
    v.pan = at + from - area.center();
    v.zoom = new;
    v.turn = (v.turn + turn + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    if v.turn.abs() < 1e-3 {
        v.turn = 0.0;
    }
}

/// Fingers on the canvas: two move, zoom and turn it. A quick tap with two undoes, with
/// three redoes.
fn fingers(ui: &egui::Ui, ed: &mut Editor, paint: &mut Paint, area: Rect) -> bool {
    let (touch, now) = ui.input(|i| (i.multi_touch(), i.time));
    let Some(t) = touch else {
        if let Some((since, n, moved)) = paint.fingers.take()
            && now - since < 0.35
            && !moved
        {
            if n == 2 { ed.undo() } else { ed.redo() }
        }
        return false;
    };
    // The first finger may have begun a stroke.
    paint.cancel();
    let (since, n, moved) = paint.fingers.unwrap_or((now, 0, false));
    let moves = t.center_pos.distance(t.start_pos) > 12.0 || (t.zoom_delta - 1.0).abs() > 0.02 || t.rotation_delta.abs() > 0.02;
    paint.fingers = Some((since, n.max(t.num_touches), moved || moves));
    if moved || moves {
        ed.anim_view.pan += t.translation_delta;
        move_view(&mut ed.anim_view, area, t.center_pos, t.zoom_delta, t.rotation_delta);
    }
    true
}

/// Where a color dragged from the color button was let go of, until the canvas takes it.
fn color_drop_id() -> egui::Id {
    egui::Id::unique("anim_color_drop")
}

/// Moves, zooms and turns the canvas (with the hand if `hand`), unless something is being
/// drawn. True while that's what the pointer or the fingers do.
pub(super) fn navigate(ui: &egui::Ui, ed: &mut Editor, paint: &mut Paint, area: Rect, resp: &egui::Response, drawing: bool, hand: bool) -> bool {
    let touching = fingers(ui, ed, paint, area);

    // Move the canvas: drag with the hand tool, or with the middle button with any tool.
    // With Shift it turns instead.
    let middle = ui.input(|i| i.pointer.middle_down());
    if resp.dragged() && (hand || middle) && !drawing && !touching {
        let d = resp.drag_delta();
        if ui.input(|i| i.modifiers.shift)
            && let Some(at) = resp.interact_pointer_pos()
        {
            let c = area.center();
            let turn = (at - c).angle() - (at - d - c).angle();
            move_view(&mut ed.anim_view, area, c, 1.0, turn);
        } else {
            ed.anim_view.pan += d;
        }
    }
    // Zoom around the pointer: mouse wheel, Ctrl+wheel or pinch.
    if resp.hovered() && !drawing && !touching {
        let (zoom, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta.y));
        let factor = zoom * (scroll / 400.0).exp();
        if (factor - 1.0).abs() > 1e-4
            && let Some(at) = resp.hover_pos()
        {
            move_view(&mut ed.anim_view, area, at, factor, 0.0);
        }
    }
    middle || touching
}

fn canvas_area(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, area: Rect) {
    let p = ui.painter_at(area);
    p.rect_filled(area, CornerRadius::same(6), theme::BG_DEEP);
    let resp = ui.interact(area, egui::Id::unique("anim_canvas"), Sense::click_and_drag());
    let tool = ed.project.view.draw.tool;
    if matches!(tool, DrawTool::Brush | DrawTool::Eraser | DrawTool::Fill | DrawTool::Blur | DrawTool::Smudge | DrawTool::Shape | DrawTool::Gradient) {
        paint.opt.last_tool = tool;
    }
    if tool != DrawTool::Liquify {
        paint.liquify = None;
    }
    let away = navigate(ui, ed, paint, area, &resp, paint.is_drawing(), tool == DrawTool::Hand);
    if tool == DrawTool::Hand && resp.double_clicked() {
        ed.anim_view = View::default();
    }

    let pg = page(ed, area);
    if pg.is_flat() {
        p.rect_filled(pg.rect.translate(vec2(0.0, 3.0)).expand(1.0), CornerRadius::same(3), Color32::from_black_alpha(90));
    }
    let s = ed.seq();
    ed.backdrops.paint(ui.ctx(), &p, &ed.project, pg.corners(), &s.drawing.background, [s.width, s.height]);

    // Draw (pen and mouse), then show the frame with what was just drawn.
    let frame = current(ed);
    let holds = |ed: &Editor, paint: &mut Paint, frame: usize| {
        if ed.project.view.draw.tool == DrawTool::Select {
            paint.hold_drawing(ed, frame);
        } else {
            (paint.xf, paint.xf_of) = (None, None);
        }
    };
    holds(ed, paint, frame);
    if !away {
        paint.input(ui, ed, pg, resp.contains_pointer(), frame);
    }
    if let Some(at) = ui.data_mut(|d| d.remove_temp::<egui::Pos2>(color_drop_id()))
        && area.contains(at)
    {
        paint.drop_color(ed, pg, at, frame);
    }
    let frame = current(ed);
    image::copies_around(ui.ctx(), &p, ed, paint, pg, area);
    let clip = if pg.is_flat() { area.intersect(pg.rect) } else { area };
    if super::cast::is(ed) {
        super::cast::lines(&ui.painter_at(clip), ed, paint, pg);
    }
    paint.draw(ui.ctx(), &ui.painter_at(clip), ed, frame, pg, ed.playing, false);
    if !pg.is_flat() {
        cover_around(&p, pg, theme::BG_DEEP);
    }
    holds(ed, paint, frame);
    paint.overlays(ui.ctx(), &p, ed, pg);
    let tool = ed.project.view.draw.tool;
    if tool == DrawTool::Select && !ed.playing && !paint.busy() {
        paint.draw_selection(&p, pg);
    }

    // Brush size: [ and ] while over the canvas.
    if resp.hovered() {
        let (smaller, bigger) = ui.input(|i| (i.key_pressed(egui::Key::OpenBracket), i.key_pressed(egui::Key::CloseBracket)));
        if image::is_pixels(ed) {
            let s = &mut ed.project.view.draw.pixel.size;
            *s = (*s + u32::from(bigger)).saturating_sub(u32::from(smaller)).clamp(1, halos_core::pixel::PEN_MAX);
        }
        let s = &mut ed.project.view.draw.size;
        if smaller {
            *s = (*s / 1.25).max(*halos_core::drawing::SIZE_RANGE.start()).round().max(1.0);
        }
        if bigger {
            *s = (*s * 1.25).min(*halos_core::drawing::SIZE_RANGE.end()).round();
        }
    }

    if resp.hovered() || paint.is_drawing() {
        let at = resp.hover_pos().or(ui.input(|i| i.pointer.latest_pos()));
        let icon = match paint.cursor(ed, pg, at) {
            _ if away => CursorIcon::Grabbing,
            Some(CursorIcon::Grab) if tool == DrawTool::Hand && resp.dragged() => CursorIcon::Grabbing,
            Some(c) => c,
            None => CursorIcon::None,
        };
        ui.ctx().set_cursor_icon(icon);
        // Pixel art: the pixels the pen would paint.
        if icon == CursorIcon::None
            && image::is_pixels(ed)
            && let Some(at) = at
        {
            let q = pg.to_canvas(at);
            let b = halos_core::pixel::tip_box(q.x, q.y, ed.project.view.draw.pixel.size);
            let line = pg.quad(b.map(|v| v as f32)).to_vec();
            p.add(egui::Shape::closed_line(line.clone(), Stroke::new(3.0, Color32::from_black_alpha(150))));
            p.add(egui::Shape::closed_line(line, Stroke::new(1.2, Color32::WHITE)));
            if pg.scale < 3.0 {
                // Too small to find: a ring around it.
                p.circle_stroke(at, 7.0, Stroke::new(1.0, Color32::from_white_alpha(150)));
            }
        } else if icon == CursorIcon::None
            // The brush's size circle around the pointer (never falls back to '+').
            && let Some(at) = at
        {
            let r = (ed.project.view.draw.size * 0.5 * pg.scale).max(2.0);
            p.circle_stroke(at, r, Stroke::new(2.0, Color32::from_black_alpha(130)));
            p.circle_stroke(at, r, Stroke::new(1.0, Color32::WHITE));
            if r >= 8.0 {
                p.circle_filled(at, 1.2, Color32::from_black_alpha(130));
                p.circle_filled(at, 0.8, Color32::WHITE);
            }
        }
    }
}

/// How far the canvas is zoomed and turned, at the bottom right; a click fits it again.
/// Shown when the frame bar (which has the zoom too) is hidden, or the view is turned.
pub(super) fn view_button(ui: &mut egui::Ui, ed: &mut Editor, canvas: Rect) {
    let v = ed.anim_view;
    let turned = v.turn != 0.0 || v.flip;
    if frames_shown(ed) && !turned {
        return;
    }
    egui::Area::new(egui::Id::unique("anim_view_button")).order(egui::Order::Middle).pivot(Align2::RIGHT_BOTTOM).fixed_pos(canvas.right_bottom() - vec2(12.0, 12.0)).show(ui.ctx(), |ui| {
        bar_frame().show(ui, |ui| {
            // A picture's real size on screen is 100%; an animation is measured by the fit.
            let real = page(ed, canvas).scale * ui.ctx().pixels_per_point();
            let mut text = format!("{:.0}%", if image::is_image(ed) { real } else { v.zoom } * 100.0);
            if v.turn != 0.0 {
                text += &format!("  {:.0}°", v.turn.to_degrees());
            }
            if v.flip {
                text += &format!("  {}", icon::FLIP_HORIZONTAL);
            }
            if ui.add(egui::Button::new(RichText::new(text).size(12.0)).frame(false).min_size(vec2(44.0, 20.0))).on_hover_text("Fit the canvas. Shift+drag with the Hand turns it").clicked() {
                ed.anim_view = View::default();
            }
        });
    });
}

/// An upright slider in the middle of the side bar.
pub(super) fn upright(ui: &mut egui::Ui, s: egui::Slider<'_>) -> egui::Response {
    let long = ui.spacing().slider_width;
    let (r, _) = ui.allocate_exact_size(vec2(32.0, long), Sense::hover());
    let thick = ui.spacing().interact_size.y.max(16.0);
    ui.put(Rect::from_center_size(r.center(), vec2(thick, long)), s)
}

/// The canvas's left edge, for tools with a brush: its size, opacity and (when it has a
/// plain one) how sharp its edge is, upright.
fn side_bar(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, canvas: Rect) {
    let tool = ed.project.view.draw.tool;
    let brushy = matches!(tool, DrawTool::Brush | DrawTool::Eraser | DrawTool::Blur | DrawTool::Smudge | DrawTool::Clone | DrawTool::Liquify | DrawTool::Shape | DrawTool::Heal | DrawTool::Touch | DrawTool::Pen);
    let pixels = image::is_pixels(ed);
    if !brushy {
        return;
    }
    let pos = pos2(canvas.left() + 12.0, canvas.center().y + 24.0);
    let edge = if pixels { None } else { ed.project.view.draw.edge_made(tool, &ed.brushes) };
    let (mut sizing, mut edged) = (false, false);
    egui::Area::new(egui::Id::unique("anim_brush_sliders")).order(egui::Order::Middle).pivot(Align2::LEFT_CENTER).fixed_pos(pos).show(ui.ctx(), |ui| {
        bar_frame().inner_margin(egui::Margin::symmetric(4, 8)).show(ui, |ui| {
            // Shorter on a small window, so the bar at the top left stays clear.
            ui.spacing_mut().slider_width = if edge.is_some() { ((canvas.height() - 352.0) / 3.0).clamp(40.0, 104.0) } else { ((canvas.height() - 330.0) / 2.0).clamp(44.0, 130.0) };
            ui.spacing_mut().item_spacing = vec2(0.0, 3.0);
            ui.set_width(32.0);
            ui.vertical_centered(|ui| {
                let d = &mut ed.project.view.draw;
                let mut size = if pixels { d.pixel.size as f32 } else { d.size };
                let range = if pixels { 1.0..=halos_core::pixel::PEN_MAX as f32 } else { halos_core::drawing::SIZE_RANGE };
                let r = upright(ui, egui::Slider::new(&mut size, range).vertical().logarithmic(true).show_value(false)).on_hover_text(format!("Size {size:.0} px  ([ and ])"));
                if r.changed() {
                    if pixels { d.pixel.size = size.round() as u32 } else { d.size = size }
                }
                sizing = r.dragged();
                ui.label(RichText::new(format!("{size:.0}")).size(10.5).color(theme::TEXT_DIM));
                if tool == DrawTool::Heal {
                    return;
                }
                ui.add_space(6.0);
                let (v, name) = if tool == DrawTool::Liquify { (&mut paint.opt.strength, "Strength") } else { (&mut d.opacity, if tool == DrawTool::Touch { "Strength" } else { "Opacity" }) };
                upright(ui, egui::Slider::new(v, 1.0..=100.0).vertical().show_value(false)).on_hover_text(format!("{name} {v:.0}%"));
                ui.label(RichText::new(format!("{v:.0}%")).size(10.5).color(theme::TEXT_DIM));
                let Some(made) = edge else { return };
                ui.add_space(6.0);
                let key = d.pressure_key(tool);
                let mut v = ed.brushes.edge(&key).unwrap_or(made);
                let r = upright(ui, egui::Slider::new(&mut v, 0..=100).vertical().show_value(false));
                if r.changed() {
                    ed.brushes.set_edge(&key, (v != made).then_some(v));
                }
                edged = r.drag_stopped() || (r.changed() && !r.dragged());
                let held = r.dragged();
                r.on_hover_text(if v == made { format!("Edge {v}%: soft to sharp") } else { format!("Edge {v}%: soft to sharp (made with {made}%)") });
                ui.label(RichText::new(if held { format!("{v}%") } else { "Edge".into() }).size(10.5).color(theme::TEXT_DIM));
            });
        });
    });
    if edged {
        save_brushes(ed);
    }
    if sizing {
        // The brush at its real size while it's being changed.
        let d = &ed.project.view.draw;
        let r = (if pixels { d.pixel.size as f32 } else { d.size } * 0.5 * page(ed, canvas).scale).max(1.0);
        let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("anim_size_preview"))).with_clip_rect(canvas);
        if pixels {
            let b = Rect::from_center_size(canvas.center(), Vec2::splat(r * 2.0));
            p.rect_filled(b, 0.0, Color32::from_black_alpha(40));
            p.rect_stroke(b, 0.0, Stroke::new(1.5, Color32::WHITE), StrokeKind::Middle);
            return;
        }
        p.circle_filled(canvas.center(), r, Color32::from_black_alpha(40));
        p.circle_stroke(canvas.center(), r, Stroke::new(2.5, Color32::from_black_alpha(130)));
        p.circle_stroke(canvas.center(), r, Stroke::new(1.2, Color32::WHITE));
    }
}

// ---------------------------------------------------------------------------------
// Tool bar

/// The tools as (tool, glyph, tip), in bar order. `None` is a divider.
const TOOLS: [Option<(DrawTool, &str, &str)>; 8] = [
    Some((DrawTool::Hand, icon::HAND, "Hand: drag to move the canvas, Shift+drag to turn it, double-click to fit  (H)")),
    None,
    Some((DrawTool::Brush, icon::PAINT_BRUSH, "Brush")),
    Some((DrawTool::Smudge, icon::HAND_POINTING, "Smudge  (S)")),
    Some((DrawTool::Eraser, icon::ERASER, "Eraser  (E)")),
    Some((DrawTool::Fill, icon::PAINT_BUCKET, "Fill  (G)")),
    Some((DrawTool::Blur, icon::DROP_HALF, "Blur")),
    Some((DrawTool::Eyedropper, icon::EYEDROPPER, "Pick a color  (I, or Alt+click)")),
];

/// The same for the Image workspace, with shapes and gradients.
pub(super) const PEN_TIP: &str = "Pen: click points to draw a path, then fill, outline, select or mask it  (P)";

const IMAGE_TOOLS: [Option<(DrawTool, &str, &str)>; 11] = [
    TOOLS[0],
    None,
    Some((DrawTool::Brush, icon::PAINT_BRUSH, "Brush")),
    TOOLS[4],
    TOOLS[5],
    Some((DrawTool::Pen, icon::PEN_NIB, PEN_TIP)),
    Some((DrawTool::Shape, icon::SHAPES, "Shapes: line, rectangle, ellipse")),
    Some((DrawTool::Gradient, icon::GRADIENT, "Gradient: drag from one color to the other")),
    TOOLS[3],
    TOOLS[6],
    TOOLS[7],
];

/// Space between the items of the Tray.
pub(super) const TRAY_GAP: f32 = 2.0;

/// The Tray, `up` of the way out of the canvas's bottom edge (0 hidden, 1 in place).
/// Returns the pressure settings' button while they're open.
fn tool_bar(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, canvas: Rect, up: f32) -> Option<Rect> {
    let mut press = None;
    // The Tray stays centered on the canvas. The menu's options spring out of it, so the
    // bar grows at both ends with a small bounce, and folds back the same way.
    let more_id = egui::Id::unique("anim_tray_more");
    let width_id = egui::Id::unique("anim_tray_width");
    let opts_w_id = egui::Id::unique("anim_tray_options_width");
    let (mut more, width, opts_w) = ui.data(|d| (d.get_temp::<bool>(more_id).unwrap_or(false), d.get_temp::<f32>(width_id), d.get_temp::<f32>(opts_w_id).unwrap_or(200.0)));
    // How far out the options are: 0 folded, 1 out (a little past 1 while bouncing).
    let out = spring(ui, egui::Id::unique("anim_tray_spring"), if more { 1.0 } else { 0.0 });
    let shown_w = if out > 0.001 { TRAY_GAP + opts_w * out } else { 0.0 };
    let bottom = canvas.bottom() - 12.0 + (1.0 - up) * (TRAY_H + 16.0);
    let (pivot, pos) = match width {
        Some(w) => (Align2::LEFT_BOTTOM, pos2(canvas.center().x - (w + shown_w) / 2.0, bottom)),
        None => (Align2::CENTER_BOTTOM, pos2(canvas.center().x, bottom)),
    };
    egui::Area::new(egui::Id::unique("anim_tool_bar")).order(egui::Order::Middle).pivot(pivot).fixed_pos(pos).constrain(false).interactable(ed.project.view.draw.tray_open).show(ui.ctx(), |ui| {
        // On its way in or out it stays over the canvas, and fades.
        ui.set_clip_rect(ui.clip_rect().intersect(canvas));
        ui.set_opacity(up.clamp(0.0, 1.0));
        bar_frame().show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = TRAY_GAP;
            ui.horizontal(|ui| {
                let left = ui.min_rect().left();
                let pixels = image::is_pixels(ed);
                if pixels {
                    image::pixel_tools(ui, ed);
                }
                let photo = super::photo::editing(ed);
                if photo {
                    super::photo::tools(ui, ed, paint);
                }
                let tools: &[_] = if pixels || photo { &[] } else if image::is_image(ed) { &IMAGE_TOOLS } else { &TOOLS };
                for t in tools.iter().copied() {
                    match t {
                        Some((DrawTool::Brush, ..)) => super::brush_list::brush_button(ui, ed),
                        Some((tool, glyph, tip)) => {
                            if round_button(ui, glyph, ed.project.view.draw.tool == tool).on_hover_text(tip).clicked() {
                                ed.project.view.draw.tool = tool;
                            }
                        }
                        None => divider(ui),
                    }
                }
                divider(ui);
                color_button(ui, ed);
                divider(ui);
                let tip = if more { "Fewer options" } else if pixels { "More: pen pressure, background" } else { "More: pen smoothing, pressure, background" };
                if menu_button(ui, more, out).on_hover_text(tip).clicked() {
                    more = !more;
                }
                // The width of the Tray without its options (frame margin and border included).
                let w = ui.min_rect().right() - left + 12.0;
                if out > 0.001 {
                    // The options are laid out at full width and shown through a window
                    // as wide as they are out, fading in as they come.
                    let (slot, _) = ui.allocate_exact_size(vec2(opts_w * out, 32.0), Sense::hover());
                    let full = Rect::from_min_size(slot.min, vec2(1000.0, slot.height()));
                    let mut opts = ui.new_child(egui::UiBuilder::new().max_rect(full).layout(Layout::left_to_right(Align::Center)));
                    opts.set_clip_rect(slot.intersect(ui.clip_rect()));
                    opts.set_opacity((out * 1.4).clamp(0.0, 1.0) * up.clamp(0.0, 1.0));
                    opts.spacing_mut().item_spacing.x = TRAY_GAP;
                    divider(&mut opts);
                    if !pixels {
                        smoothing_option(&mut opts, &mut ed.project.view.draw);
                        divider(&mut opts);
                    }
                    pressure_option(&mut opts, ed);
                    press = press_button(&mut opts, ed).filter(|_| more && up > 0.99);
                    divider(&mut opts);
                    super::background::background_option(&mut opts, ed);
                    opts.add_space(2.0);
                    let measured = opts.min_rect().width();
                    ui.data_mut(|d| d.insert_temp(opts_w_id, measured));
                }
                ui.data_mut(|d| {
                    d.insert_temp(more_id, more);
                    d.insert_temp(width_id, w);
                });
            });
        });
    });
    press
}

/// The Tray's menu button: four little squares in a window-pane grid, lit while the
/// options are out. `turn` (0 folded, 1 out) turns the grid up to 45°, so out it stands
/// as a diamond; it rides the Tray's spring, so it bounces too.
pub(super) fn menu_button(ui: &mut egui::Ui, open: bool, turn: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    let fill = if open {
        theme::ACCENT_SOFT
    } else if resp.hovered() {
        theme::WIDGET_HOVER
    } else {
        Color32::TRANSPARENT
    };
    let p = ui.painter();
    p.circle_filled(r.center(), 15.0, fill);
    let color = if open { Color32::WHITE } else { theme::TEXT };
    let (side, gap) = (5.5_f32, 2.0_f32);
    let c = r.center();
    let rot = egui::emath::Rot2::from_angle(turn * std::f32::consts::FRAC_PI_4);
    let h = side * 0.5;
    for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let at = vec2(dx, dy) * (side + gap) * 0.5;
        let corners = [vec2(-h, -h), vec2(h, -h), vec2(h, h), vec2(-h, h)].map(|k| c + rot * (at + k));
        p.add(egui::Shape::convex_polygon(corners.to_vec(), color, Stroke::NONE));
    }
    resp
}

/// Moves a value toward `target` on a spring that overshoots a little and settles, kept
/// under `id` between frames. Repaints until it comes to rest.
pub(super) fn spring(ui: &egui::Ui, id: egui::Id, target: f32) -> f32 {
    // Stiffness and damping: underdamped, about 10% overshoot, settled in ~0.4 s.
    const K: f32 = 420.0;
    const C: f32 = 24.0;
    let (mut x, mut v) = ui.data(|d| d.get_temp::<(f32, f32)>(id).unwrap_or((target, 0.0)));
    let dt = ui.input(|i| i.stable_dt).min(1.0 / 20.0);
    let steps = (dt * 240.0).ceil().max(1.0);
    let h = dt / steps;
    for _ in 0..steps as usize {
        v += (K * (target - x) - C * v) * h;
        x += v * h;
    }
    if (target - x).abs() < 1e-3 && v.abs() < 1e-2 {
        (x, v) = (target, 0.0);
    } else {
        ui.ctx().request_repaint();
    }
    ui.data_mut(|d| d.insert_temp(id, (x, v)));
    x
}

fn smoothing_icon(k: SmoothingKind) -> &'static str {
    match k {
        SmoothingKind::Stabilizer => icon::PATH,
        SmoothingKind::Weighted => icon::BARBELL,
    }
}

/// Pen smoothing in the Tray: one button for the stabilizer or weighted paint (one at a
/// time), and its strength. A click turns it on or off; holding (or a right-click) opens
/// the list to switch, like the Brush button.
fn smoothing_option(ui: &mut egui::Ui, d: &mut DrawState) {
    let on = d.smoothing_on();
    let kind = on.unwrap_or(d.smoothing);
    let resp = round_button(ui, smoothing_icon(kind), on.is_some());
    corner_mark(ui, resp.rect, on.is_some());
    let id = resp.id.with("smoothing");
    let (mut open, by_hold, click) = hold_menu(ui, &resp, id);
    if !open {
        let state = if on.is_some() { "on" } else { "off" };
        resp.clone().on_hover_text(format!("{}: {state}. Hold to switch", kind.label()));
    }
    if click {
        d.use_smoothing(if on.is_some() { None } else { Some(kind) });
    }
    let mut menu_rect = None;
    if open {
        let shown = egui::Popup::from_response(&resp)
            .open(true)
            .kind(egui::PopupKind::Menu)
            .align(egui::RectAlign::TOP_START)
            .layout(Layout::top_down_justified(Align::Min))
            .gap(10.0)
            .show(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let release = ui.input(|i| i.pointer.any_released().then(|| i.pointer.interact_pos()).flatten());
                for k in SmoothingKind::ALL {
                    let item = smoothing_item(ui, k, k == kind);
                    if item.clicked() || (by_hold && release.is_some_and(|p| item.rect.contains(p))) {
                        d.use_smoothing(Some(k));
                        open = false;
                    }
                }
            });
        menu_rect = shown.map(|s| s.response.rect);
    }
    hold_menu_end(ui, id, resp.rect, menu_rect, open, by_hold);

    ui.add_space(2.0);
    // Strength as a number: drag sideways to change it, click to type it.
    ui.add_enabled_ui(on.is_some(), |ui| {
        ui.spacing_mut().interact_size = vec2(34.0, 24.0);
        let v = egui::DragValue::new(&mut d.smoothing_mut(kind).amount).range(1.0..=100.0).speed(0.4).fixed_decimals(0);
        ui.add(v).on_hover_text("Strength: drag, or click to type").on_disabled_hover_text(format!("{} is off", kind.label()));
    });
}

/// Pen pressure for the brush in use (or the eraser, blur…), remembered for each: on, a
/// light touch is thin or pale; off, every touch is a full one.
fn pressure_option(ui: &mut egui::Ui, ed: &mut Editor) {
    let pixels = image::is_pixels(ed);
    let on = pressure_is_on(ed);
    let key = ed.project.view.draw.pressure_key(ed.project.view.draw.tool);
    let name = pressure_name(ed);
    let r = round_button(ui, "", on);
    // A stroke that swells while pressure is on, and an even one while it's off.
    let c = r.rect.center();
    let color = if on { theme::ON_INK } else { theme::TEXT };
    for i in 0..=22 {
        let t = i as f32 / 22.0;
        let at = c + vec2(-8.5 + 17.0 * t, -(t * std::f32::consts::TAU).sin() * 3.6);
        let thick = if on { 0.5 + 2.7 * (t * std::f32::consts::PI).sin().powi(2) } else { 1.0 };
        ui.painter().circle_filled(at, thick, color);
    }
    let tip = format!("Pen pressure for {name}: {}", if on { "on" } else { "off" });
    if r.on_hover_text(tip).clicked() {
        // Turned on, its settings come along.
        ui.data_mut(|d| d.insert_temp(press_open_id(), !on));
        if pixels {
            ed.project.view.draw.pixel.pressure = !on;
            return;
        }
        ed.brushes.set_pressure(&key, Some(!on));
        save_brushes(ed);
    }
}

fn save_brushes(ed: &mut Editor) {
    if let Err(e) = ed.brushes.save() {
        ed.status = e;
    }
}

/// The brush in use (or the eraser, blur…) answers to pen pressure.
fn pressure_is_on(ed: &Editor) -> bool {
    let d = &ed.project.view.draw;
    if image::is_pixels(ed) { d.pixel.pressure } else { d.pressure_felt(d.tool, &ed.brushes) }
}

/// What the pen pressure setting in the Tray is for.
fn pressure_name(ed: &Editor) -> String {
    let d = &ed.project.view.draw;
    match (d.pressure_key(d.tool).strip_prefix("tool:"), &d.custom) {
        _ if image::is_pixels(ed) => "the pixel pen".into(),
        (Some(tool), _) => format!("the {tool} tool"),
        (None, Some(c)) => c.clone(),
        (None, None) => d.brush.label().to_string(),
    }
}

/// Where the three pressure sliders stand for the brush in use.
fn press_now(ed: &Editor) -> Press {
    let d = &ed.project.view.draw;
    if image::is_pixels(ed) { d.pixel.press } else { d.press(d.tool, &ed.brushes) }
}

/// Whether the pressure settings are open.
pub(super) fn press_open_id() -> egui::Id {
    egui::Id::unique("anim_press_open")
}

/// Opens the pressure settings: three lines with a knob each, standing where the sliders
/// do. Dim while pressure is off. Returns where the button is while they're open.
fn press_button(ui: &mut egui::Ui, ed: &Editor) -> Option<Rect> {
    let on = pressure_is_on(ed);
    let mut open = on && ui.data(|d| d.get_temp(press_open_id()).unwrap_or(false));
    let (r, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), if on { Sense::click() } else { Sense::hover() });
    let fill = if open {
        theme::ACCENT_SOFT
    } else if on && resp.hovered() {
        theme::WIDGET_HOVER
    } else {
        Color32::TRANSPARENT
    };
    let (p, c) = (ui.painter(), r.center());
    p.circle_filled(c, 15.0, fill);
    let color = if open { Color32::WHITE } else if on { theme::TEXT } else { theme::TEXT_DIM.gamma_multiply(0.5) };
    let s = press_now(ed);
    for (i, v) in [s.sensitivity, s.size, s.opacity].into_iter().enumerate() {
        let y = c.y + (i as f32 - 1.0) * 5.5;
        let x = c.x - 6.0 + 12.0 * v as f32 / 100.0;
        // The line stops short of its knob, so the knob stands out.
        for (a, b) in [(c.x - 8.5, x - 3.2), (x + 3.2, c.x + 8.5)] {
            if b > a {
                p.line_segment([pos2(a, y), pos2(b, y)], Stroke::new(1.3, color));
            }
        }
        p.circle_filled(pos2(x, y), 2.2, color);
    }
    if resp.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(press_open_id(), open));
    }
    resp.on_hover_text(if on { "Pressure settings" } else { "Turn pen pressure on to set it" });
    open.then_some(r)
}

/// The pressure settings over their `button`: three lines with a knob on each. They stay
/// open while drawing, to try them out. `over`: the tool's own options, kept clear.
fn press_panel(ui: &mut egui::Ui, ed: &mut Editor, canvas: Rect, button: Rect, over: Option<Rect>) {
    const WIDE: f32 = 236.0;
    let x = button.center().x;
    let bottom = over.filter(|o| o.right() > x - WIDE / 2.0 - 16.0).map_or(button.top() - 14.0, |o| o.top() - 8.0);
    let pixels = image::is_pixels(ed);
    let d = &ed.project.view.draw;
    let key = d.pressure_key(d.tool);
    // A vector line has one opacity all along.
    let vector = !pixels && d.brush.is_vector() && !key.starts_with("tool:");
    let was = press_now(ed);
    let (mut s, mut done, mut reset) = (was, false, false);
    egui::Area::new(egui::Id::unique("anim_press")).order(egui::Order::Middle).pivot(Align2::CENTER_BOTTOM).fixed_pos(pos2(x, bottom)).constrain_to(canvas).show(ui.ctx(), |ui| {
        bar_frame().inner_margin(egui::Margin::symmetric(14, 10)).corner_radius(CornerRadius::same(14)).show(ui, |ui| {
            ui.set_width(WIDE - 28.0);
            ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
            ui.horizontal(|ui| {
                let mut name = pressure_name(ed);
                if let Some(first) = name.get(..1) {
                    name = first.to_uppercase() + &name[1..];
                }
                ui.add(egui::Label::new(RichText::new(name).size(12.5).color(theme::TEXT)).truncate());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let b = egui::Button::new(RichText::new("Reset").size(11.5).color(theme::TEXT_DIM)).frame(false);
                    reset = ui.add(b).on_hover_text("Back to how the brush was made").clicked();
                });
            });
            let rows: [(&str, &mut u8, &str); 3] = [
                ("Sensitivity", &mut s.sensitivity, "How light a touch is enough. Lower: press harder"),
                ("Size", &mut s.size, if pixels { "How much a light touch shrinks the tip (or thins the pattern)" } else { "How much thinner a light touch is" }),
                ("Opacity", &mut s.opacity, if vector { "A vector line has one opacity all along" } else { "How much paler a light touch is" }),
            ];
            for (i, (label, v, tip)) in rows.into_iter().enumerate() {
                ui.add_enabled_ui(!(vector && i == 2), |ui| {
                    ui.horizontal(|ui| {
                        let (r, name) = ui.allocate_exact_size(vec2(64.0, 20.0), Sense::hover());
                        let dim = if ui.is_enabled() { theme::TEXT_DIM } else { theme::TEXT_DIM.gamma_multiply(0.5) };
                        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, label, FontId::proportional(12.0), dim);
                        name.on_hover_text(tip);
                        ui.spacing_mut().slider_width = 98.0;
                        let line = ui.add(egui::Slider::new(v, 0..=100).show_value(false).handle_shape(egui::style::HandleShape::Circle));
                        done |= line.drag_stopped() || (line.changed() && !line.dragged());
                        line.on_hover_text(tip).on_disabled_hover_text(tip);
                        let (r, _) = ui.allocate_exact_size(vec2(32.0, 20.0), Sense::hover());
                        ui.painter().text(r.right_center(), Align2::RIGHT_CENTER, format!("{v}%"), FontId::proportional(11.5), dim);
                    });
                });
            }
        });
    });
    if reset {
        if pixels {
            ed.project.view.draw.pixel.press = Press::default();
        } else {
            ed.brushes.press.remove(&key.trim().to_lowercase());
            ed.brushes.set_pressure(&key, Some(true));
            save_brushes(ed);
        }
        return;
    }
    if s != was {
        if pixels {
            ed.project.view.draw.pixel.press = s;
        } else {
            ed.brushes.set_press(&key, s);
        }
    }
    if done && !pixels {
        save_brushes(ed);
    }
}

/// One pen smoothing in its list: icon, name, and what it does.
fn smoothing_item(ui: &mut egui::Ui, k: SmoothingKind, on: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(176.0, 42.0), Sense::click());
    let p = ui.painter_at(r);
    let fill = if on {
        theme::ACCENT_SOFT
    } else if resp.hovered() {
        theme::WIDGET_HOVER
    } else {
        Color32::TRANSPARENT
    };
    p.rect_filled(r, CornerRadius::same(6), fill);
    let bright = on || resp.hovered();
    p.text(pos2(r.left() + 20.0, r.center().y), Align2::CENTER_CENTER, smoothing_icon(k), FontId::proportional(17.0), if bright { Color32::WHITE } else { theme::TEXT });
    p.text(pos2(r.left() + 38.0, r.top() + 7.0), Align2::LEFT_TOP, k.label(), FontId::proportional(13.0), if bright { Color32::WHITE } else { theme::TEXT });
    p.text(pos2(r.left() + 38.0, r.bottom() - 7.0), Align2::LEFT_BOTTOM, k.about(), FontId::proportional(11.0), theme::TEXT_DIM);
    resp
}

/// The small corner triangle on a Tray button that has a list behind it.
pub(super) fn corner_mark(ui: &egui::Ui, r: Rect, on: bool) {
    let (x, y, s) = (r.right() - 7.0, r.bottom() - 7.0, 4.5);
    ui.painter().add(egui::Shape::convex_polygon(vec![pos2(x, y), pos2(x - s, y), pos2(x, y - s)], if on { theme::ON_INK } else { theme::TEXT_DIM }, Stroke::NONE));
}

/// A Tray button's list (state kept under `id`): pressing and holding the button opens
/// it, and so does a right-click. Returns whether it's open, whether it was opened by the
/// press still held (then releasing over an item picks it), and whether the button got a
/// plain click (not one that ends a hold or closes the list).
pub(super) fn hold_menu(ui: &egui::Ui, resp: &egui::Response, id: egui::Id) -> (bool, bool, bool) {
    let (mut open, mut by_hold) = ui.data(|d| d.get_temp::<(bool, bool)>(id).unwrap_or_default());
    let (now, pressed_at) = ui.input(|i| (i.time, i.pointer.press_start_time()));
    if resp.is_pointer_button_down_on() && !open {
        let held = now - pressed_at.unwrap_or(now);
        if held >= HOLD_SECS {
            open = true;
            by_hold = true;
        } else {
            // Wake up when the hold time is reached (no repaints otherwise).
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(HOLD_SECS - held));
        }
    }
    let mut click = false;
    if resp.clicked() {
        if by_hold {
            // The release that ends the hold isn't a click.
        } else if open {
            open = false;
        } else {
            click = true;
        }
    }
    // Not `secondary_clicked`: that is also a long touch, which already opened it.
    if resp.clicked_by(egui::PointerButton::Secondary) {
        open = !open;
        by_hold = false;
    }
    (open, by_hold, click)
}

/// Ends a frame of a [`hold_menu`]: releasing the hold leaves the list open for a click;
/// a press anywhere else, or Esc, closes it.
pub(super) fn hold_menu_end(ui: &egui::Ui, id: egui::Id, button: Rect, menu: Option<Rect>, mut open: bool, mut by_hold: bool) {
    if by_hold && ui.input(|i| i.pointer.any_released()) {
        by_hold = false;
    }
    let outside = ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !button.contains(p) && !menu.is_some_and(|m| m.contains(p))));
    if open && (outside || ui.input(|i| i.key_pressed(egui::Key::Escape))) {
        open = false;
    }
    if !open {
        by_hold = false;
    }
    ui.data_mut(|d| d.insert_temp(id, (open, by_hold)));
}

pub(super) fn bar_frame() -> egui::Frame {
    egui::Frame::new().fill(theme::PANEL).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(CornerRadius::same(18)).inner_margin(egui::Margin::same(5)).shadow(egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(110) })
}

pub(super) fn divider(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(9.0, 26.0), Sense::hover());
    ui.painter().line_segment([pos2(r.center().x, r.top() + 4.0), pos2(r.center().x, r.bottom() - 4.0)], Stroke::new(1.0, theme::BORDER));
}

/// A round icon button, filled with the accent when `on`.
pub(super) fn round_button(ui: &mut egui::Ui, glyph: &str, on: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    let fill = if on {
        theme::ON
    } else if resp.hovered() {
        theme::WIDGET_HOVER
    } else {
        Color32::TRANSPARENT
    };
    let p = ui.painter();
    p.circle_filled(r.center(), 15.0, fill);
    let color = if on { theme::ON_INK } else { theme::TEXT };
    p.text(r.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(17.0), color);
    resp
}

pub(super) fn brush_icon(b: BrushKind) -> &'static str {
    match b {
        BrushKind::Pencil => icon::PENCIL_SIMPLE,
        BrushKind::SoftPencil => icon::PENCIL,
        BrushKind::ColoredPencil => icon::PENCIL_LINE,
        BrushKind::DryBrush => icon::PAINT_BRUSH_HOUSEHOLD,
        BrushKind::Bristle => icon::BROOM,
        BrushKind::Grunge => icon::PAINT_ROLLER,
        BrushKind::Ink => icon::PEN_NIB,
        BrushKind::HardPen => icon::PEN,
        BrushKind::SoftPen => icon::PEN_NIB_STRAIGHT,
        BrushKind::Marker => icon::HIGHLIGHTER,
        BrushKind::Paint => icon::PAINT_BRUSH_BROAD,
        BrushKind::Airbrush => icon::SPRAY_BOTTLE,
        BrushKind::Watercolor => icon::DROP,
        BrushKind::Charcoal => icon::SCRIBBLE,
        BrushKind::VectorPen => icon::BEZIER_CURVE,
    }
}

/// How long the Brush button must be held to open the list of brushes.
const HOLD_SECS: f64 = 0.35;

fn rgba(c: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

/// The color in use. A click opens the colors; dragging it onto the canvas fills there.
fn color_button(ui: &mut egui::Ui, ed: &mut Editor) {
    let (r, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click_and_drag());
    let c = ed.project.view.draw.color;
    let solid = rgba([c[0], c[1], c[2], 255]);
    let p = ui.painter();
    p.circle_filled(r.center(), 12.0, solid);
    p.circle_stroke(r.center(), 12.5, Stroke::new(2.0, if resp.hovered() { Color32::WHITE } else { theme::TEXT_DIM }));
    if let Some(at) = ui.input(|i| i.pointer.latest_pos()) {
        let away = !r.expand(14.0).contains(at);
        if resp.dragged() && away {
            let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("anim_color_drag")));
            p.circle_filled(at, 13.0, solid);
            p.circle_stroke(at, 13.5, Stroke::new(2.0, Color32::WHITE));
        }
        if resp.drag_stopped() && away && ui.ctx().layer_id_at(at).is_none_or(|l| l.order == egui::Order::Background) {
            ui.data_mut(|d| d.insert_temp(color_drop_id(), at));
            ui.ctx().request_repaint();
        }
    }
    let resp = resp.on_hover_text("Color. Drag it onto the canvas to fill  (X: the color before)");
    egui::Popup::from_toggle_button_response(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).gap(10.0).show(|ui| super::anim_color::show(ui, ed));
}

// ---------------------------------------------------------------------------------
// Layers card

const CARD_W: f32 = 250.0;
/// Height of a row in the Layers card.
const ROW_H: f32 = 34.0;
/// Indent per group level (and for a clipped layer).
const INDENT: f32 = 14.0;

/// Layer or group being renamed in the card: (its id, text typed so far).
fn renaming_id() -> egui::Id {
    egui::Id::unique("anim_layer_renaming")
}

/// The rows picked in the card (Ctrl+click picks more than one).
fn picked_id() -> egui::Id {
    egui::Id::unique("anim_layers_picked")
}

/// Groups folded up in the card.
fn folded_id() -> egui::Id {
    egui::Id::unique("anim_layers_folded")
}

fn picked(ctx: &egui::Context) -> Vec<LayerItem> {
    ctx.data(|m| m.get_temp::<Vec<LayerItem>>(picked_id())).unwrap_or_default()
}

fn set_picked(ctx: &egui::Context, items: Vec<LayerItem>) {
    ctx.data_mut(|m| m.insert_temp(picked_id(), items));
}

/// The rows Ctrl+G works on: the picked ones still there, else the active layer.
fn picked_rows(ctx: &egui::Context, ed: &Editor) -> Vec<LayerItem> {
    let d = &ed.seq().drawing;
    let rows: Vec<LayerItem> = d.rows().into_iter().map(|(i, _)| i).collect();
    let p: Vec<LayerItem> = picked(ctx).into_iter().filter(|i| rows.contains(i)).collect();
    if !p.is_empty() {
        return p;
    }
    ed.project.view.draw.active_layer(d).map(LayerItem::Layer).into_iter().collect()
}

/// Ctrl+G: one group picked → takes it apart; otherwise puts the picked layers and
/// groups in a new group.
/// Does what a shortcut stands for in this workspace. `false` when it means the same here
/// as everywhere.
pub fn run(ctx: &egui::Context, ed: &mut Editor, action: Action) -> bool {
    let mut paint = std::mem::take(&mut ed.anim_paint);
    let done = run_with(ctx, ed, &mut paint, action);
    ed.anim_paint = paint;
    done
}

fn run_with(ctx: &egui::Context, ed: &mut Editor, paint: &mut Paint, action: Action) -> bool {
    let drawing = paint.is_drawing();
    let has_area = ed.project.view.draw.selection.is_some();
    if image::starting(ed, paint) && action != Action::Deselect {
        // Nothing to work on yet.
        return false;
    }
    if super::cast::is(ed) {
        use halos_core::Stage;
        let stage = super::cast::stage(ed);
        match action {
            Action::Undo | Action::Redo if stage != Stage::Draw => paint.cast.drag = None,
            Action::NewFrame | Action::DuplicateFrame => return true,
            // Pages go only through their own menu.
            Action::Delete if stage == Stage::Animate => {
                super::cast_pose::delete_keys(ed, paint);
                return true;
            }
            Action::PlayPause => return stage != Stage::Animate,
            Action::MirrorView | Action::ZoomIn | Action::ZoomOut | Action::ZoomToFit => {}
            // The drawing tools are for Draw.
            Action::Delete | Action::CopyClips | Action::CutClips | Action::PasteClips | Action::SelectAll | Action::InvertArea | Action::DeselectArea | Action::GroupLayers | Action::DuplicateLayer | Action::MergeDown | Action::PathTool | Action::LassoTool | Action::TransformTool if stage != Stage::Draw => return true,
            Action::Deselect if stage != Stage::Draw => {
                (paint.cast.drag, paint.cast.adding, ed.project.view.draw.bone) = (None, false, None);
                return true;
            }
            _ => {}
        }
    }
    let pixels = image::is_pixels(ed);
    match action {
        // Not in the middle of a stroke.
        Action::Undo | Action::Redo if drawing => paint.cancel(),
        Action::Undo if paint.pen_back(ed, true) => {}
        Action::Delete if paint.pen_back(ed, false) => {}
        Action::PathTool if super::pen::can(ed) => ed.project.view.draw.tool = DrawTool::Pen,
        Action::CopyClips => anim_tasks::copy(ed, paint, ctx, false),
        Action::CutClips => anim_tasks::copy(ed, paint, ctx, true),
        Action::PasteClips => anim_tasks::paste(ed, paint, ctx),
        Action::SelectAll => anim_tasks::select_all(ed, paint),
        Action::Deselect => {
            paint.escape(ed);
        }
        Action::DeselectArea => paint.select(ed, None),
        Action::InvertArea => anim_tasks::invert_selection(ed, paint),
        // Erases what's selected; without a selection it removes the frame, if there are more.
        Action::Delete if has_area => anim_tasks::clear(ed),
        Action::Delete if frames_shown(ed) => delete_current_frame(ed),
        Action::Delete => anim_tasks::clear(ed),
        // Groups the layers picked in the Layers card, or takes the picked group apart.
        Action::GroupLayers => group_picked_layers(ctx, ed),
        Action::DuplicateLayer => anim_tasks::duplicate_layer(ed),
        Action::MergeDown => anim_tasks::merge_down(ed),
        Action::NewFrame | Action::DuplicateFrame if image::is_image(ed) => {}
        Action::NewFrame => add_blank_frame(ed),
        Action::DuplicateFrame => duplicate_current_frame(ed),
        Action::PlayPause if !frames_shown(ed) => {}
        Action::BrushTool | Action::SmudgeTool if pixels => {
            let d = &mut ed.project.view.draw;
            d.tool = DrawTool::Brush;
            d.pixel.ink = if action == Action::BrushTool { Default::default() } else { halos_core::pixel::Ink::Darken };
        }
        Action::BrushTool => ed.project.view.draw.tool = DrawTool::Brush,
        Action::EraserTool => ed.project.view.draw.tool = DrawTool::Eraser,
        Action::SmudgeTool => ed.project.view.draw.tool = DrawTool::Smudge,
        Action::FillTool => ed.project.view.draw.tool = DrawTool::Fill,
        Action::PickColor => ed.project.view.draw.tool = DrawTool::Eyedropper,
        Action::HandTool => ed.project.view.draw.tool = DrawTool::Hand,
        Action::LassoTool => anim_tasks::toggle_tool(ed, paint, DrawTool::Lasso),
        Action::TransformTool => anim_tasks::toggle_tool(ed, paint, DrawTool::Select),
        Action::SwapColor => anim_tasks::swap_color(ed),
        Action::MirrorView => ed.anim_view.flip = !ed.anim_view.flip,
        Action::ZoomIn => ed.anim_view.zoom = (ed.anim_view.zoom * 1.25).min(32.0),
        Action::ZoomOut => ed.anim_view.zoom = (ed.anim_view.zoom / 1.25).max(0.1),
        Action::ZoomToFit => ed.anim_view = View::default(),
        _ => return false,
    }
    true
}

pub fn group_picked_layers(ctx: &egui::Context, ed: &mut Editor) {
    let items = picked_rows(ctx, ed);
    let mut d = ed.seq().drawing.clone();
    match items.as_slice() {
        [] => {}
        [LayerItem::Group(g)] => {
            let name = d.group(*g).map(|g| g.name.clone()).unwrap_or_default();
            if d.ungroup(*g) && ed.edit(Edit::SetDrawing(d)) {
                set_picked(ctx, Vec::new());
                ed.status = format!("Ungrouped {name}");
            }
        }
        _ => {
            if let Some(g) = d.group_items(&items, None) {
                let name = d.group(g).map(|g| g.name.clone()).unwrap_or_default();
                if ed.edit(Edit::SetDrawing(d)) {
                    set_picked(ctx, vec![LayerItem::Group(g)]);
                    ed.project.view.draw.layers_open = true;
                    ed.status = format!("Grouped as {name}  (Ctrl+G again to ungroup)");
                }
            }
        }
    }
}

fn layers_card(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, canvas: Rect) {
    let pos = pos2(canvas.right() - 12.0, canvas.top() + 12.0);
    // Room left for the Colors card under it.
    let below = if ed.project.view.draw.colors_open { 200.0 + if super::cast::is(ed) { 74.0 } else { 0.0 } } else { 44.0 };
    let top = card(ui, "anim_layers", pos, |ui| layers(ui, ed, paint, (canvas.height() - 170.0 - below).clamp(80.0, 420.0), false));
    let pos = pos2(pos.x, top.bottom() + 8.0);
    card(ui, "anim_colors", pos, |ui| super::anim_color::card(ui, ed, paint, (canvas.bottom() - pos.y - 130.0).clamp(60.0, 300.0)));
}

/// A card floating at the right of the canvas, its top right corner at `pos`.
pub(super) fn card(ui: &egui::Ui, id: &'static str, pos: egui::Pos2, add: impl FnOnce(&mut egui::Ui)) -> Rect {
    let area = egui::Area::new(egui::Id::unique(id)).order(egui::Order::Middle).pivot(Align2::RIGHT_TOP).fixed_pos(pos);
    let shown = area.show(ui.ctx(), |ui| {
        egui::Frame::new().fill(theme::PANEL).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(CornerRadius::same(10)).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
            ui.set_width(CARD_W);
            add(ui);
        });
    });
    shown.response.rect
}

/// The layers with what can be done to them, the list at most `tall`. Docked in the photo
/// column it can't be folded.
pub(super) fn layers(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, tall: f32, docked: bool) {
            let open = docked || ed.project.view.draw.layers_open;
            ui.horizontal(|ui| {
                let caret = if open { icon::CARET_UP } else { icon::CARET_DOWN };
                let head = ui.add(egui::Button::new(RichText::new(format!("{}  {}", icon::STACK, if super::cast::is(ed) { "Parts" } else { "Layers" })).color(theme::TEXT).strong()).frame(false));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !docked && (ui.add(egui::Button::new(caret).frame(false)).on_hover_text(if open { "Fold" } else { "Show layers" }).clicked() || head.clicked()) {
                        ed.project.view.draw.layers_open = !open;
                    }
                    if ui.add(egui::Button::new(icon::PLUS).frame(false)).on_hover_text("New layer").clicked() {
                        add_layer(ed);
                    }
                    if open {
                        let resp = ui.add(egui::Button::new(icon::DOTS_THREE).frame(false)).on_hover_text("What to do with the layer in use");
                        egui::Popup::menu(&resp).show(|ui| {
                            let d = ed.seq().drawing.clone();
                            if let Some(l) = ed.project.view.draw.active_layer(&d).and_then(|id| d.layers.iter().find(|l| l.id == id)) {
                                let picked = picked(ui.ctx());
                                layer_menu(ui, ed, paint, &d, l, &picked);
                            }
                        });
                    }
                    let n = picked_rows(ui.ctx(), ed).len();
                    let one_group = matches!(picked_rows(ui.ctx(), ed).as_slice(), [LayerItem::Group(_)]);
                    let tip = if one_group { "Ungroup  (Ctrl+G)" } else if n > 1 { "Group picked layers  (Ctrl+G)" } else { "Group  (Ctrl+G; Ctrl+click picks more layers)" };
                    if open && ui.add(egui::Button::new(icon::FOLDER_SIMPLE).frame(false)).on_hover_text(tip).clicked() {
                        group_picked_layers(ui.ctx(), ed);
                    }
                });
            });
            if !open {
                return;
            }
            ui.add_space(4.0);
            // Rows drag to reorder, so the list scrolls with the wheel and its bar only.
            egui::ScrollArea::vertical().id_salt("anim_layer_list").max_height(tall).auto_shrink([false, true]).scroll_source(egui::scroll_area::ScrollSource { drag: egui::scroll_area::DragScroll::Never, ..Default::default() }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                layer_rows(ui, ed, paint);
            });
            // How the active layer mixes with what's under it; in Rig, what it is on the character.
            let d = ed.seq().drawing.clone();
            if super::cast::is(ed) && super::cast::stage(ed) != halos_core::Stage::Draw {
                if let Some(id) = ed.project.view.draw.active_layer(&d) {
                    super::cast::part_rows(ui, ed, id);
                }
            } else if let Some(id) = ed.project.view.draw.active_layer(&d)
                && let Some(i) = d.layer_index(id)
            {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Blend").color(theme::TEXT_DIM));
                    ui.add_space(11.0);
                    if let Some(b) = anim_tasks::blend_menu(ui, d.layers[i].blend) {
                        let mut nd = d.clone();
                        nd.layers[i].blend = b;
                        ed.edit(Edit::SetDrawing(nd));
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Opacity").color(theme::TEXT_DIM));
                    ui.spacing_mut().slider_width = CARD_W - 110.0;
                    let mut v = d.layers[i].opacity;
                    if ui.add(egui::Slider::new(&mut v, 0.0..=100.0).suffix("%").fixed_decimals(0)).changed() {
                        let mut nd = d.clone();
                        nd.layers[i].opacity = v.round();
                        ed.edit_merging(Edit::SetDrawing(nd), Some(id.0.as_u64_pair().0));
                    }
                });
            }
}

/// Where a dragged row would land: just above `above` (`None`: at the bottom) in group
/// `parent`, and the line showing it (y, indent).
struct Drop {
    parent: Option<Id>,
    above: Option<LayerItem>,
    y: f32,
    indent: usize,
}

/// The gap a row dragged to height `y` falls into, between the shown rows.
fn drop_at(d: &Drawing, shown: &[(LayerItem, Rect, usize)], y: f32) -> Option<Drop> {
    let k = shown.iter().take_while(|(_, r, _)| r.center().y < y).count();
    let last = shown.last()?;
    Some(match shown.get(k) {
        Some(&(item, r, depth)) => Drop { parent: d.parent(item), above: Some(item), y: r.top() - 0.5, indent: depth },
        None => Drop { parent: None, above: None, y: last.1.bottom() + 0.5, indent: 0 },
    })
}

/// Every row: groups (with what's in them, unless folded) and layers, top first. Rows
/// drag up and down.
fn layer_rows(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    let d = ed.seq().drawing.clone();
    let folded: Vec<Id> = ui.data(|m| m.get_temp::<Vec<Id>>(folded_id())).unwrap_or_default();
    let rows: Vec<(LayerItem, usize)> = d.rows().into_iter().filter(|(i, _)| !d.ancestors(*i).iter().any(|g| folded.contains(g))).collect();
    let picked = picked(ui.ctx());
    let mut shown: Vec<(LayerItem, Rect, usize)> = Vec::new();
    let (mut dragging, mut dropped) = (None, None);
    for &(item, depth) in &rows {
        let resp = match item {
            LayerItem::Layer(id) => {
                let l = d.layers[d.layer_index(id).expect("listed")].clone();
                layer_row(ui, ed, paint, &d, &l, depth, &picked)
            }
            LayerItem::Group(g) => {
                let g = d.group(g).expect("listed").clone();
                group_row(ui, ed, &d, &g, depth, &picked, folded.contains(&g.id))
            }
        };
        if resp.dragged() {
            dragging = Some(item);
        }
        if resp.drag_stopped() {
            dropped = Some(item);
        }
        shown.push((item, resp.rect, depth));
    }
    let pointer_y = ui.input(|i| i.pointer.latest_pos()).map(|p| p.y);
    if let (Some(item), Some(y)) = (dragging, pointer_y) {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        if let Some(drop) = drop_at(&d, &shown, y) {
            let x0 = ui.min_rect().left() + 6.0 + drop.indent as f32 * INDENT;
            let ok = d.clone().move_item(item, drop.parent, drop.above);
            if ok {
                ui.painter().line_segment([pos2(x0, drop.y), pos2(ui.min_rect().right() - 4.0, drop.y)], Stroke::new(2.0, theme::ON));
                ui.painter().circle_filled(pos2(x0, drop.y), 3.0, theme::ON);
            }
        }
    }
    if let (Some(item), Some(y)) = (dropped, pointer_y)
        && let Some(drop) = drop_at(&d, &shown, y)
    {
        let mut nd = d.clone();
        if nd.move_item(item, drop.parent, drop.above) {
            ed.edit(Edit::SetDrawing(nd));
        }
    }
}

/// A small toggle in a row: `glyph` bright when on, faint when off.
fn row_toggle(ui: &mut egui::Ui, glyph: &str, on: bool, tip: &str) -> bool {
    let color = if on { theme::ON } else { theme::TEXT_DIM.gamma_multiply(0.55) };
    ui.add(egui::Button::new(RichText::new(glyph).color(color)).frame(false).min_size(vec2(18.0, 18.0))).on_hover_text(tip).clicked()
}

/// A row's background, `depth` groups in (and one step more for a clipped layer):
/// picked or active rows are highlighted.
fn row_frame(ui: &mut egui::Ui, depth: usize, clipped: bool, on: bool, id: Id) -> (Rect, egui::Response) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
    // Keyed on the layer or group, so a drag holds on while rows move.
    let resp = ui.interact(row, egui::Id::unique(("anim_layer_row", id.0)), Sense::click_and_drag());
    let fill = if on {
        theme::ACCENT_SOFT
    } else if resp.hovered() {
        theme::WIDGET
    } else {
        Color32::TRANSPARENT
    };
    let r = Rect::from_min_max(pos2(row.left() + (depth + clipped as usize) as f32 * INDENT, row.top()), row.max);
    ui.painter().rect_filled(r, CornerRadius::same(6), fill);
    // Lines down the left show what's in a group.
    for k in 0..depth {
        let x = row.left() + k as f32 * INDENT + INDENT * 0.5;
        ui.painter().line_segment([pos2(x, row.top()), pos2(x, row.bottom())], Stroke::new(1.0, theme::BORDER));
    }
    if resp.drag_started() {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    }
    (r, resp)
}

/// A click on a row: picks it (Ctrl+click adds it to, or takes it from, the picked rows).
fn pick_on_click(ui: &egui::Ui, resp: &egui::Response, item: LayerItem, picked: &[LayerItem]) -> bool {
    if !resp.clicked() {
        return false;
    }
    let add = ui.input(|i| i.modifiers.command);
    let mut p = picked.to_vec();
    if add {
        if let Some(k) = p.iter().position(|x| *x == item) {
            p.remove(k);
        } else {
            p.push(item);
        }
    } else {
        p = vec![item];
    }
    let now_in = p.contains(&item);
    set_picked(ui.ctx(), p);
    now_in
}

/// The name, or the box to rename it in. Returns the new name when one was typed.
fn name_or_rename(ui: &mut egui::Ui, id: Id, name: &str, dim: bool, width: f32) -> Option<String> {
    let renaming: Option<(Id, String)> = ui.data(|m| m.get_temp(renaming_id()));
    match renaming.filter(|(r, _)| *r == id) {
        Some((_, mut text)) => {
            let te = ui.add(egui::TextEdit::singleline(&mut text).desired_width(width));
            te.request_focus();
            if te.lost_focus() {
                ui.data_mut(|m| m.remove::<(Id, String)>(renaming_id()));
                if !ui.input(|i| i.key_pressed(egui::Key::Escape)) && !text.trim().is_empty() && text.trim() != name {
                    return Some(text.trim().to_string());
                }
            } else {
                ui.data_mut(|m| m.insert_temp(renaming_id(), (id, text)));
            }
            None
        }
        None => {
            let color = if dim { theme::TEXT_DIM } else { theme::TEXT };
            ui.add(egui::Label::new(RichText::new(name).color(color)).truncate().selectable(false));
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn layer_row(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, d: &Drawing, l: &halos_core::DrawLayer, depth: usize, picked: &[LayerItem]) -> egui::Response {
    let item = LayerItem::Layer(l.id);
    let active = ed.project.view.draw.active_layer(d) == Some(l.id);
    // A clipped layer sits indented over the layer it paints on, like a sub layer.
    let clipped = d.clip_base(l.id).is_some();
    let (r, resp) = row_frame(ui, depth, clipped, active || picked.contains(&item), l.id);
    if pick_on_click(ui, &resp, item, picked) {
        (ed.project.view.draw.layer, ed.project.view.draw.on_mask) = (Some(l.id), false);
    }
    if resp.double_clicked() {
        ui.data_mut(|m| m.insert_temp(renaming_id(), (l.id, l.name.clone())));
    }
    let i = d.layer_index(l.id).expect("listed");
    let mut change: Option<Drawing> = None;
    let flip = |f: &dyn Fn(&mut halos_core::DrawLayer)| {
        let mut nd = d.clone();
        f(&mut nd.layers[i]);
        nd
    };
    ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink2(vec2(4.0, 0.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        if clipped {
            ui.label(RichText::new(icon::ARROW_ELBOW_LEFT_DOWN).color(theme::ON).size(12.0)).on_hover_text("Clipped to the layer below");
        }
        let eye = if l.visible { icon::EYE } else { icon::EYE_SLASH };
        let eye_color = if l.visible { theme::TEXT } else { theme::TEXT_DIM };
        if ui.add(egui::Button::new(RichText::new(eye).color(eye_color)).frame(false)).on_hover_text(if l.visible { "Hide" } else { "Show" }).clicked() {
            change = Some(flip(&|l| l.visible = !l.visible));
        }
        // What's on it in this frame, on its paper.
        let (w, h) = (ed.seq().width, ed.seq().height);
        let (slot, _) = ui.allocate_exact_size(vec2(36.0, ROW_H - 8.0), Sense::hover());
        let a = w as f32 / h.max(1) as f32;
        let fit = if slot.width() / slot.height() > a { vec2(slot.height() * a, slot.height()) } else { vec2(slot.width(), slot.width() / a) };
        let small = Rect::from_center_size(slot.center(), fit);
        let paper = d.background.base_color();
        if let Some(t) = &l.adjust {
            ui.painter().text(slot.center(), Align2::CENTER_CENTER, anim_tasks::adjust_icon(&t.what), FontId::proportional(17.0), theme::TEXT);
        } else {
            ui.painter().rect_filled(small, CornerRadius::same(2), Color32::from_rgb(paper[0], paper[1], paper[2]));
        }
        if l.adjust.is_none()
            && ui.is_rect_visible(small)
            && let Some(t) = paint.layer_thumb(ui.ctx(), d, current(ed), l.id, w, h)
        {
            ui.painter().image(t, small, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        if let Some(m) = l.mask {
            let (slot, r) = ui.allocate_exact_size(vec2(32.0, ROW_H - 8.0), Sense::click());
            let small = Rect::from_center_size(slot.center(), fit * (slot.width() - 4.0).min(fit.x) / fit.x);
            ui.painter().rect_filled(small, CornerRadius::same(2), Color32::WHITE);
            if ui.is_rect_visible(small)
                && let Some(t) = paint.mask_thumb(ui.ctx(), d, current(ed), m, w, h)
            {
                ui.painter().image(t, small, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            super::photo::mask_frame(ui.painter(), small, active && (ed.project.view.draw.on_mask || l.adjust.is_some()));
            if r.on_hover_text("Its mask: black is hidden. Click to paint on it").clicked() {
                let v = &mut ed.project.view.draw;
                (v.layer, v.on_mask) = (Some(l.id), true);
                if v.mask_target(d, v.tool).is_none() {
                    v.tool = DrawTool::Brush;
                }
            }
        }
        ui.add_space(2.0);
        // Marks for what's special about it.
        let mut marks: Vec<(String, String)> = Vec::new();
        if l.still {
            marks.push((icon::PUSH_PIN.into(), "The same on every frame".into()));
        }
        if l.reference {
            marks.push((icon::TARGET.into(), "Reference: Fill goes by the lines on this layer".into()));
        }
        if l.blend != LayerBlend::Normal {
            let label = l.blend.label();
            marks.push((label.split_whitespace().filter_map(|w| w.chars().next()).collect(), format!("Blend: {label}")));
        }
        // For photos, what's rarely used shows only while it's on (the menu has it all).
        let calm = super::photo::editing(ed);
        let toggles = 2.0 + if calm { f32::from(l.clip) + f32::from(l.alpha_lock) } else { 2.0 };
        let room = (r.width() - toggles * 20.0 - 62.0 - 15.0 * marks.len() as f32 - if clipped { 16.0 } else { 0.0 } - if l.mask.is_some() { 34.0 } else { 0.0 }).max(30.0);
        if let Some(name) = name_or_rename(ui, l.id, &l.name, !d.shows(l.id), room) {
            change = Some(flip(&|x| x.name = name.clone()));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            let lock = if l.locked { icon::LOCK } else { icon::LOCK_OPEN };
            if row_toggle(ui, lock, l.locked, if l.locked { "Unlock" } else { "Lock" }) {
                change = Some(flip(&|l| l.locked = !l.locked));
            }
            let can_clip = d.layers[i + 1..].iter().take_while(|b| b.group == l.group).any(|b| !b.clip);
            let clip_tip = if l.clip { "Clipped to the layer below: paint only over its drawing. Click to unclip" } else if can_clip { "Clip to the layer below: paint only over its drawing" } else { "Clip to the layer below (there's no layer below in this group)" };
            if (!calm || l.clip) && row_toggle(ui, icon::ARROW_DOWN, l.clip, clip_tip) {
                change = Some(flip(&|l| l.clip = !l.clip));
            }
            let alpha_tip = if l.alpha_lock { "Alpha lock on: paint only over what's drawn here. Click to turn off" } else { "Alpha lock: paint only over what's already drawn on this layer" };
            if (!calm || l.alpha_lock) && row_toggle(ui, icon::CHECKERBOARD, l.alpha_lock, alpha_tip) {
                change = Some(flip(&|l| l.alpha_lock = !l.alpha_lock));
            }
            for (m, tip) in marks {
                ui.label(RichText::new(m).size(11.0).color(theme::ACCENT_TEXT)).on_hover_text(tip);
            }
        });
    });
    resp.context_menu(|ui| layer_menu(ui, ed, paint, d, l, picked));
    if let Some(nd) = change {
        ed.edit(Edit::SetDrawing(nd));
    }
    resp
}

/// Everything that can be done with a layer.
fn layer_menu(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, d: &Drawing, l: &halos_core::DrawLayer, picked: &[LayerItem]) {
    let item = LayerItem::Layer(l.id);
    let i = d.layer_index(l.id).expect("listed");
    let mut change: Option<Drawing> = None;
    let flip = |f: &dyn Fn(&mut halos_core::DrawLayer)| {
        let mut nd = d.clone();
        f(&mut nd.layers[i]);
        nd
    };
    ui.set_width(206.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    use anim_tasks::row;
    let on = |b: bool| if b { icon::CHECK } else { "" };
    if row(ui, icon::PENCIL_SIMPLE, "Rename", "").clicked() {
        ui.data_mut(|m| m.insert_temp(renaming_id(), (l.id, l.name.clone())));
    }
    if row(ui, icon::COPY, "Duplicate", "Ctrl+J").clicked() {
        ed.project.view.draw.layer = Some(l.id);
        anim_tasks::duplicate_layer(ed);
    }
    if row(ui, icon::CARET_DOUBLE_DOWN, "Merge Down", "Ctrl+E").clicked() {
        ed.project.view.draw.layer = Some(l.id);
        anim_tasks::merge_down(ed);
    }
    if d.layers.len() > 1 && row(ui, icon::STACK_SIMPLE, "Flatten All", "").clicked() {
        anim_tasks::flatten(ed);
    }
    ui.separator();
    let art = l.adjust.is_none();
    if l.mask.is_none() && row(ui, icon::MASK_HAPPY, "Add Mask", "").on_hover_text("Hides parts without erasing them. With a selection, only that stays").clicked() {
        super::photo::add_mask(ed, paint, l.id);
    }
    if l.mask.is_some() && row(ui, icon::SELECTION_INVERSE, "Invert Mask", "").clicked() {
        super::photo::invert_mask(ed, l.id);
    }
    if l.mask.is_some() && art {
        let (w, h) = (ed.seq().width, ed.seq().height);
        if row(ui, icon::CHECK, "Apply Mask", "").on_hover_text("Erases what it hides").clicked() {
            let mut nd = d.clone();
            nd.bake_mask(l.id, w, h);
            change = Some(nd);
        }
        if row(ui, icon::X, "Remove Mask", "").on_hover_text("Everything shows again").clicked() {
            let mut nd = d.clone();
            nd.drop_mask(l.id);
            change = Some(nd);
        }
    }
    if art && row(ui, icon::SELECTION_ALL, "Select What's Drawn", "").clicked() {
        ed.project.view.draw.layer = Some(l.id);
        anim_tasks::select_contents(ed, paint);
    }
    if art && row(ui, icon::PAINT_BUCKET, "Fill with Color", "").clicked() {
        ed.project.view.draw.layer = Some(l.id);
        anim_tasks::fill_layer(ed);
    }
    if art && row(ui, icon::CIRCLE_HALF, "Invert Colors", "").clicked() {
        ed.project.view.draw.layer = Some(l.id);
        anim_tasks::adjust_now(ed, paint, "invert");
    }
    if art && row(ui, icon::EMPTY, "Clear", "").clicked() {
        ed.project.view.draw.layer = Some(l.id);
        anim_tasks::clear(ed);
    }
    ui.separator();
    if art && row(ui, icon::CHECKERBOARD, "Alpha Lock", on(l.alpha_lock)).clicked() {
        change = Some(flip(&|l| l.alpha_lock = !l.alpha_lock));
    }
    if row(ui, icon::ARROW_DOWN, "Clip to Layer Below", on(l.clip)).clicked() {
        change = Some(flip(&|l| l.clip = !l.clip));
    }
    if art && row(ui, icon::TARGET, "Reference for Fill", on(l.reference)).on_hover_text("Fill on any layer goes by the lines on this one").clicked() {
        change = Some(flip(&|l| l.reference = !l.reference));
    }
    if !image::is_image(ed) && row(ui, icon::PUSH_PIN, "Same on Every Frame", on(l.still)).on_hover_text("A background or foreground that stays while the rest moves").clicked() {
        let mut nd = d.clone();
        if nd.set_still(l.id, !l.still, current(ed)) {
            change = Some(nd);
        }
    }
    ui.separator();
    if row(ui, icon::FOLDER_SIMPLE, "Group", "Ctrl+G").clicked() {
        let mut nd = d.clone();
        let items = if picked.contains(&item) { picked.to_vec() } else { vec![item] };
        if let Some(g) = nd.group_items(&items, None) {
            set_picked(ui.ctx(), vec![LayerItem::Group(g)]);
            change = Some(nd);
        }
    }
    let mut nd = d.clone();
    if nd.step_item(item, true) && row(ui, icon::ARROW_UP, "Move Up", "").clicked() {
        change = Some(nd);
    }
    let mut nd = d.clone();
    if nd.step_item(item, false) && row(ui, icon::ARROW_DOWN, "Move Down", "").clicked() {
        change = Some(nd);
    }
    let mut nd = d.clone();
    if nd.remove_layer(l.id) && row(ui, icon::TRASH, "Delete", "").clicked() {
        change = Some(nd);
    }
    if let Some(nd) = change {
        ed.edit(Edit::SetDrawing(nd));
    }
}

fn group_row(ui: &mut egui::Ui, ed: &mut Editor, d: &Drawing, g: &halos_core::LayerGroup, depth: usize, picked: &[LayerItem], folded: bool) -> egui::Response {
    let item = LayerItem::Group(g.id);
    let (r, resp) = row_frame(ui, depth, false, picked.contains(&item), g.id);
    pick_on_click(ui, &resp, item, picked);
    if resp.double_clicked() {
        ui.data_mut(|m| m.insert_temp(renaming_id(), (g.id, g.name.clone())));
    }
    let mut change: Option<Drawing> = None;
    let edit_group = |f: &dyn Fn(&mut halos_core::LayerGroup)| {
        let mut nd = d.clone();
        f(nd.group_mut(g.id).expect("listed"));
        nd
    };
    ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink2(vec2(4.0, 0.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let caret = if folded { icon::CARET_RIGHT } else { icon::CARET_DOWN };
        if ui.add(egui::Button::new(RichText::new(caret).color(theme::TEXT_DIM)).frame(false)).on_hover_text(if folded { "Show its layers" } else { "Fold" }).clicked() {
            ui.data_mut(|m| {
                let f = m.get_temp_mut_or_default::<Vec<Id>>(folded_id());
                if folded {
                    f.retain(|x| *x != g.id);
                } else {
                    f.push(g.id);
                }
            });
        }
        let eye = if g.visible { icon::EYE } else { icon::EYE_SLASH };
        let eye_color = if g.visible { theme::TEXT } else { theme::TEXT_DIM };
        if ui.add(egui::Button::new(RichText::new(eye).color(eye_color)).frame(false)).on_hover_text(if g.visible { "Hide group" } else { "Show group" }).clicked() {
            change = Some(edit_group(&|g| g.visible = !g.visible));
        }
        ui.label(RichText::new(if folded { icon::FOLDER_SIMPLE } else { icon::FOLDER_OPEN }).color(theme::TEXT_DIM));
        let dim = !g.visible || d.ancestors(item).iter().any(|a| d.group(*a).is_some_and(|a| !a.visible));
        if let Some(name) = name_or_rename(ui, g.id, &g.name, dim, (r.width() - 90.0).max(30.0)) {
            change = Some(edit_group(&|g| g.name = name.clone()));
        }
    });
    resp.context_menu(|ui| {
        if ui.button(format!("{}  Rename", icon::PENCIL_SIMPLE)).clicked() {
            ui.data_mut(|m| m.insert_temp(renaming_id(), (g.id, g.name.clone())));
            ui.close();
        }
        if ui.button(format!("{}  Ungroup  (Ctrl+G)", icon::FOLDER_SIMPLE_DASHED)).clicked() {
            let mut nd = d.clone();
            nd.ungroup(g.id);
            set_picked(ui.ctx(), Vec::new());
            change = Some(nd);
            ui.close();
        }
        ui.separator();
        let mut nd = d.clone();
        if ui.add_enabled(nd.step_item(item, true), egui::Button::new(format!("{}  Move Up", icon::ARROW_UP))).clicked() {
            change = Some(nd);
            ui.close();
        }
        let mut nd = d.clone();
        if ui.add_enabled(nd.step_item(item, false), egui::Button::new(format!("{}  Move Down", icon::ARROW_DOWN))).clicked() {
            change = Some(nd);
            ui.close();
        }
        ui.separator();
        let mut nd = d.clone();
        if ui.add_enabled(nd.remove_group(g.id), egui::Button::new(format!("{}  Delete Group", icon::TRASH))).on_hover_text("Deletes the group and its layers").clicked() {
            change = Some(nd);
            ui.close();
        }
    });
    if let Some(nd) = change {
        ed.edit(Edit::SetDrawing(nd));
    }
    resp
}

/// New layer above the active one (in its group), made active.
fn add_layer(ed: &mut Editor) {
    let mut d = ed.seq().drawing.clone();
    let at = ed.project.view.draw.active_layer(&d).and_then(|id| d.layer_index(id)).unwrap_or(0);
    let id = d.insert_layer(at, None);
    if ed.edit(Edit::SetDrawing(d)) {
        ed.project.view.draw.layer = Some(id);
        ed.project.view.draw.layers_open = true;
    }
}

// ---------------------------------------------------------------------------------
// Frame bar and sound bar

/// Audio clips: the animation's sound.
pub(super) fn sound_clips(ed: &Editor) -> impl Iterator<Item = &Clip> {
    ed.seq().tracks.iter().filter(|t| t.kind == TrackKind::Audio).flat_map(|t| t.clips.iter())
}

/// Index of the frame under the playhead.
pub(super) fn current(ed: &Editor) -> usize {
    ed.project.view.draw.frame_shown(&ed.seq().drawing, ed.playhead_frame())
}

/// Deletes frame `index` (the last frame stays) and goes to the one before it.
fn delete_frame(ed: &mut Editor, index: usize) {
    let mut d = ed.seq().drawing.clone();
    if !d.remove_frame(index) {
        return;
    }
    let go = index.saturating_sub(1).min(d.frames.len() - 1);
    ed.edit(Edit::SetDrawing(d));
    go_to(ed, go);
    ed.status = format!("Deleted frame {}", index + 1);
}

/// The Delete key in the Animation workspace: deletes the current frame.
pub fn delete_current_frame(ed: &mut Editor) {
    let i = current(ed);
    delete_frame(ed, i);
}

/// Inserts a blank frame after the current frame and jumps to it.
pub fn add_blank_frame(ed: &mut Editor) {
    let mut d = ed.seq().drawing.clone();
    let at = d.insert_frame(current(ed) + 1, 1);
    if ed.edit(Edit::SetDrawing(d)) {
        go_to(ed, at);
    }
}

/// Inserts a duplicate of the current frame after it and jumps to it.
pub fn duplicate_current_frame(ed: &mut Editor) {
    let mut d = ed.seq().drawing.clone();
    if let Some(at) = d.duplicate_frame(current(ed))
        && ed.edit(Edit::SetDrawing(d))
    {
        go_to(ed, at);
    }
}

/// Copies all layers from frame `from` into frame `to` as one undo step.
fn copy_frame_into(ed: &mut Editor, from: usize, to: usize) {
    let mut d = ed.seq().drawing.clone();
    if d.copy_frame(from, to) && ed.edit(Edit::SetDrawing(d)) {
        ed.status = format!("Copied frame {} into frame {}", from + 1, to + 1);
    }
}

fn go_to(ed: &mut Editor, index: usize) {
    ed.playing = false;
    ed.playhead = ed.seq().drawing.start_of(index) as f64;
}

#[derive(Clone, Default)]
struct PageState {
    page: usize,
    last_cur: usize,
    text: String,
    init: bool,
}

/// Splits frames into pages that fit cleanly across `strip_w` without horizontal scrolling.
fn frame_pages(d: &Drawing, strip_w: f32) -> Vec<(usize, usize)> {
    let page_w = (strip_w - 2.0 * CELL - 8.0).max(CELL);
    let mut pages = Vec::new();
    let mut start = 0usize;
    let mut used = 0.0_f32;
    for (i, f) in d.frames.iter().enumerate() {
        let w = f.hold.max(1) as f32 * CELL;
        if i > start && used + w > page_w {
            pages.push((start, i));
            start = i;
            used = w;
        } else {
            used += w;
        }
    }
    pages.push((start, d.frames.len()));
    pages
}

fn page_of(pages: &[(usize, usize)], frame: usize) -> usize {
    pages.iter().position(|&(a, b)| frame >= a && frame < b).unwrap_or_else(|| pages.len().saturating_sub(1))
}

fn timeline(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, bar: Rect, has_sound: bool) {
    ui.painter().rect_filled(bar, CornerRadius::same(6), theme::PANEL);
    let inner = bar.shrink2(vec2(10.0, 6.0));
    let head = Rect::from_min_size(inner.min, vec2(inner.width(), HEADER_H));
    let strip = Rect::from_min_max(pos2(inner.left(), head.bottom() + 4.0), inner.max);

    let seq_id = ed.seq().id;
    let cur = current(ed);
    let pages = frame_pages(&ed.seq().drawing, strip.width());
    let total_pages = pages.len().max(1);
    let state_id = egui::Id::unique(("anim_timeline_page", seq_id));
    let mut st = ui.data(|d| d.get_temp::<PageState>(state_id).unwrap_or_default());
    if !st.init || cur != st.last_cur {
        st.page = page_of(&pages, cur);
        st.last_cur = cur;
        st.text = (st.page + 1).to_string();
        st.init = true;
    } else if st.page >= total_pages {
        st.page = total_pages - 1;
        st.text = (st.page + 1).to_string();
    }

    ui.scope_builder(egui::UiBuilder::new().max_rect(head).layout(Layout::left_to_right(Align::Center)), |ui| header(ui, ed, has_sound, &mut st, total_pages));
    let range = pages[st.page];
    let is_last = st.page + 1 == total_pages;
    ui.data_mut(|d| d.insert_temp(state_id, st));

    ui.scope_builder(egui::UiBuilder::new().max_rect(strip), |ui| {
        egui::ScrollArea::horizontal().id_salt("anim_frames").auto_shrink([false, true]).show(ui, |ui| frames_and_sound_page(ui, ed, paint, strip, has_sound, range, is_last));
    });
}

fn header(ui: &mut egui::Ui, ed: &mut Editor, has_sound: bool, st: &mut PageState, total_pages: usize) {
    let (n, cur) = (ed.seq().drawing.frames.len(), current(ed));
    let play = if ed.playing { icon::PAUSE } else { icon::PLAY };
    if round_button(ui, play, ed.playing).on_hover_text("Play / pause (Space)").clicked() {
        ed.playing = !ed.playing;
    }
    let mode = ed.seq().drawing.play;
    let glyph = match mode {
        PlayMode::Loop => icon::REPEAT,
        PlayMode::PingPong => icon::ARROWS_LEFT_RIGHT,
        PlayMode::Once => icon::ARROW_LINE_RIGHT,
    };
    if round_button(ui, glyph, false).on_hover_text(format!("{}: click to change how it plays", mode.label())).clicked() {
        let mut d = ed.seq().drawing.clone();
        let k = PlayMode::ALL.iter().position(|m| *m == mode).unwrap_or(0);
        d.play = PlayMode::ALL[(k + 1) % PlayMode::ALL.len()];
        ed.edit(Edit::SetDrawing(d));
    }
    ui.add_space(6.0);
    ui.label(RichText::new(format!("Frame {} / {n}", cur + 1)).color(theme::TEXT));
    ui.add_space(10.0);

    fps_menu(ui, ed);

    // Onion skin: toggle, and a menu for how many frames and how strong.
    let onion = ed.seq().drawing.onion.clone();
    let b = egui::Button::new(RichText::new(format!("{}  Onion", icon::CIRCLES_THREE)).color(if onion.on { Color32::WHITE } else { theme::TEXT })).fill(if onion.on { theme::ACCENT_SOFT } else { theme::WIDGET });
    if ui.add(b).on_hover_text("Onion skin: see the frames before and after").clicked() {
        let mut d = ed.seq().drawing.clone();
        d.onion.on = !onion.on;
        ed.edit(Edit::SetDrawing(d));
    }
    ui.menu_button(icon::CARET_DOWN, |ui| {
        let mut o = onion.clone();
        egui::Grid::new("onion_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("Before");
            ui.add(egui::Slider::new(&mut o.before, 0..=halos_core::drawing::ONION_MAX));
            ui.end_row();
            ui.label("After");
            ui.add(egui::Slider::new(&mut o.after, 0..=halos_core::drawing::ONION_MAX));
            ui.end_row();
            ui.label("Opacity");
            ui.add(egui::Slider::new(&mut o.opacity, 0.0..=100.0).suffix("%").fixed_decimals(0));
            ui.end_row();
        });
        if o != onion {
            let mut d = ed.seq().drawing.clone();
            o.opacity = o.opacity.round();
            d.onion = o;
            ed.edit_merging(Edit::SetDrawing(d), Some(0x0010_4140));
        }
    });

    if !has_sound {
        ui.add_space(6.0);
        if ui.add(egui::Button::new(icon::MUSIC_NOTES_PLUS).fill(theme::WIDGET)).on_hover_text("Add sound (music or a voice to animate to)").clicked() {
            add_sound_dialog(ed);
        }
    }
    ui.add_space(6.0);
    if ui
        .add_enabled(cur > 0, egui::Button::new(format!("{} {}", icon::ARROW_LEFT, icon::COPY)).fill(theme::WIDGET))
        .on_hover_text("Copy previous frame (all layers)")
        .on_disabled_hover_text("No previous frame")
        .clicked()
    {
        copy_frame_into(ed, cur - 1, cur);
    }
    if ui
        .add_enabled(cur + 1 < n, egui::Button::new(format!("{} {}", icon::COPY, icon::ARROW_RIGHT)).fill(theme::WIDGET))
        .on_hover_text("Copy next frame (all layers)")
        .on_disabled_hover_text("No next frame")
        .clicked()
    {
        copy_frame_into(ed, cur + 1, cur);
    }

    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let z = (ed.anim_view.zoom * 100.0).round();
        let zbtn = ui.add(egui::Button::new(format!("{z}%")).fill(theme::WIDGET)).on_hover_text("Fit the canvas");
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("anim_zoom_btn"), zbtn.rect));
        if zbtn.clicked() {
            ed.anim_view = View::default();
        }
        ui.add_space(10.0);
        page_controls(ui, st, total_pages);
    });
}

/// Frames per second.
pub(super) fn fps_menu(ui: &mut egui::Ui, ed: &mut Editor) {
    let rate = ed.seq().rate;
    let fps = if rate.den == 1 { format!("{}", rate.num) } else { format!("{:.2}", rate.as_f64()) };
    let set_rate = |ed: &mut Editor, r: FrameRate, merge: Option<u64>| {
        let s = ed.seq();
        let e = Edit::SetSequenceSettings { name: s.name.clone(), width: s.width, height: s.height, rate: r };
        ed.edit_merging(e, merge);
    };
    ui.menu_button(format!("{fps} fps"), |ui| {
        for r in FrameRate::ANIMATION_CHOICES {
            if ui.selectable_label(rate == FrameRate::animation(r), format!("{r} fps")).clicked() {
                set_rate(ed, FrameRate::animation(r), None);
                ui.close();
            }
        }
        ui.separator();
        // Any whole rate from 1 to 120: drag, or click to type.
        ui.horizontal(|ui| {
            ui.label("Custom");
            let mut v = rate.as_f64().round() as i64;
            let range = FrameRate::ANIMATION_RANGE;
            let r = ui.add(egui::DragValue::new(&mut v).range(range.clone()).speed(0.2).suffix(" fps")).on_hover_text(format!("{}-{} frames per second", range.start(), range.end()));
            if r.changed() && FrameRate::animation(v) != rate {
                // Dragging is one undo step.
                set_rate(ed, FrameRate::animation(v), Some(0x0046_5053));
            }
        });
    });
}

/// Compact `<< < [1] > >>` page switcher in the header (laid out right-to-left from `zoom` so `>>` never overlaps it).
fn page_controls(ui: &mut egui::Ui, st: &mut PageState, total_pages: usize) {
    ui.spacing_mut().item_spacing.x = 3.0;
    let nav = |ui: &mut egui::Ui, id: &str, enabled: bool, glyph: &str, tip: &str| {
        let r = ui.add_enabled(enabled, egui::Button::new(RichText::new(glyph).size(12.0)).fill(theme::WIDGET).min_size(vec2(22.0, 22.0))).on_hover_text(tip);
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique(id), r.rect));
        r.clicked()
    };
    if nav(ui, "anim_page_last", st.page + 1 < total_pages, icon::CARET_DOUBLE_RIGHT, "Last page") {
        st.page = total_pages - 1;
        st.text = total_pages.to_string();
    }
    if nav(ui, "anim_page_next", st.page + 1 < total_pages, icon::CARET_RIGHT, "Next page") {
        st.page += 1;
        st.text = (st.page + 1).to_string();
    }
    let edit = ui
        .add(
            egui::TextEdit::singleline(&mut st.text)
                .id(egui::Id::unique("anim_page_input"))
                .desired_width(26.0)
                .align(Align2::CENTER_CENTER)
                .background_color(theme::WIDGET),
        )
        .on_hover_text(format!("Page {} of {total_pages} — type a number and press Enter", st.page + 1));
    st.text.retain(|c| c.is_ascii_digit());
    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if enter || edit.lost_focus() {
        if let Ok(p) = st.text.trim().parse::<usize>()
            && p >= 1
        {
            st.page = (p - 1).min(total_pages - 1);
        }
        st.text = (st.page + 1).to_string();
    } else if !edit.has_focus() {
        st.text = (st.page + 1).to_string();
    }
    if nav(ui, "anim_page_prev", st.page > 0, icon::CARET_LEFT, "Previous page") {
        st.page -= 1;
        st.text = (st.page + 1).to_string();
    }
    if nav(ui, "anim_page_first", st.page > 0, icon::CARET_DOUBLE_LEFT, "First page") {
        st.page = 0;
        st.text = "1".into();
    }
}

#[cfg(test)]
fn frames_and_sound(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, strip: Rect, has_sound: bool) {
    let n = ed.seq().drawing.frames.len();
    frames_and_sound_page(ui, ed, paint, strip, has_sound, (0, n), true);
}

fn frames_and_sound_page(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, strip: Rect, has_sound: bool, (start_idx, end_idx): (usize, usize), show_add: bool) {
    let d = ed.seq().drawing.clone();
    let (cw, ch) = (ed.seq().width, ed.seq().height);
    paint.keep_thumbs(&d);
    // The background under each frame's little page.
    let paper = ed.backdrops.backdrop(&ed.project, &d.background);
    let paper_fill = {
        let c = d.background.base_color();
        Color32::from_rgb(c[0], c[1], c[2])
    };
    let cur = current(ed);
    let sound_end = sound_clips(ed).map(Clip::end).max().unwrap_or(0);
    let page_t0 = d.start_of(start_idx);
    let page_t1 = if end_idx < d.frames.len() { d.start_of(end_idx) } else { d.len() };
    let len = (page_t1.saturating_sub(page_t0)).max(if show_add { sound_end.saturating_sub(page_t0) } else { 0 });
    let extra = if show_add { 2.0 * CELL + 8.0 } else { 8.0 };
    let content_w = (len as f32 * CELL + extra).max(strip.width());
    let h = FRAMES_H + if has_sound { SOUND_H } else { 0.0 };
    let (area, _) = ui.allocate_exact_size(vec2(content_w, h), Sense::hover());
    let x0 = area.left();
    let mut change: Option<Drawing> = None;
    let mut go: Option<usize> = None;

    // Frames on this page. They drag sideways to change their order.
    let (mut dragging, mut dropped) = (None, None);
    let mut spans: Vec<Rect> = Vec::new();
    for i in start_idx..end_idx {
        let f = &d.frames[i];
        let start = d.start_of(i) - page_t0;
        let r = Rect::from_min_size(pos2(x0 + start as f32 * CELL, area.top()), vec2(f.hold.max(1) as f32 * CELL - 4.0, FRAMES_H - 6.0));
        let resp = ui.interact(r, egui::Id::unique(("anim_frame", f.id)), Sense::click_and_drag());
        spans.push(r);
        if resp.dragged_by(egui::PointerButton::Primary) {
            dragging = Some(i);
        }
        if resp.drag_stopped_by(egui::PointerButton::Primary) {
            dropped = Some(i);
        }
        let on = i == cur;
        let p = ui.painter();
        p.rect_filled(r, CornerRadius::same(6), if resp.hovered() { theme::WIDGET_HOVER } else { theme::WIDGET });
        // A tiny page for the drawing, then the number.
        let page = Rect::from_min_size(r.min + vec2(5.0, 5.0), vec2(CELL - 14.0, r.height() - 24.0));
        p.rect_filled(page, CornerRadius::same(2), paper_fill);
        if ui.is_rect_visible(page)
            && let Some(t) = paint.thumb(ui.ctx(), &d, i, cw, ch, &paper)
        {
            // The drawing, fitted in the little page.
            let a = cw as f32 / ch.max(1) as f32;
            let fit = if page.width() / page.height() > a { vec2(page.height() * a, page.height()) } else { vec2(page.width(), page.width() / a) };
            p.image(t, Rect::from_center_size(page.center(), fit), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        p.text(pos2(page.center().x, r.bottom() - 9.0), Align2::CENTER_CENTER, format!("{}", i + 1), FontId::proportional(11.0), if on { Color32::WHITE } else { theme::TEXT_DIM });
        if f.hold > 1 {
            // Held frames: a line across the time they stay on.
            let y = page.center().y;
            p.line_segment([pos2(page.right() + 4.0, y), pos2(r.right() - 8.0, y)], Stroke::new(2.0, theme::TEXT_DIM));
            p.text(pos2(r.right() - 6.0, r.bottom() - 9.0), Align2::RIGHT_CENTER, format!("×{}", f.hold), FontId::proportional(11.0), theme::TEXT_DIM);
        }
        if on {
            p.rect_stroke(r, CornerRadius::same(6), Stroke::new(2.0, theme::ACCENT), StrokeKind::Inside);
            if ed.playing {
                ui.scroll_to_rect(r, None);
            }
        }
        if resp.clicked() {
            go = Some(i);
        }
        resp.context_menu(|ui| {
            if ui.button(format!("{}  Duplicate", icon::COPY)).clicked() {
                let mut nd = d.clone();
                go = nd.duplicate_frame(i);
                change = Some(nd);
                ui.close();
            }
            if ui.button(format!("{}  Hold Longer", icon::PLUS)).clicked() {
                let mut nd = d.clone();
                nd.frames[i].hold += 1;
                change = Some(nd);
                ui.close();
            }
            if ui.add_enabled(f.hold > 1, egui::Button::new(format!("{}  Hold Shorter", icon::MINUS))).clicked() {
                let mut nd = d.clone();
                nd.frames[i].hold -= 1;
                change = Some(nd);
                ui.close();
            }
            ui.separator();
            if ui.add_enabled(d.frames.len() > 1, egui::Button::new(format!("{}  Delete", icon::TRASH)).shortcut_text("Del")).clicked() {
                delete_frame(ed, i);
                ui.close();
            }
        });
    }
    if let (Some(from), Some(x)) = (dragging.or(dropped), ui.input(|i| i.pointer.latest_pos()).map(|p| p.x)) {
        // The gap the pointer is over.
        let gap = start_idx + spans.iter().take_while(|r| r.center().x < x).count();
        let to = if gap > from { gap - 1 } else { gap };
        if dragging.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            if to != from {
                let k = gap - start_idx;
                let x = spans.get(k).map_or_else(|| spans.last().map_or(x0, |r| r.right() + 2.0), |r| r.left() - 2.0);
                ui.painter().line_segment([pos2(x, area.top()), pos2(x, area.top() + FRAMES_H - 6.0)], Stroke::new(2.5, theme::ON));
            }
        } else if to != from {
            let mut nd = d.clone();
            if nd.move_frame(from, to) {
                change = Some(nd);
                go = Some(to);
            }
        }
    }
    if show_add {
        // "+": a new blank frame after the current one.
        let add_x = x0 + page_t1.saturating_sub(page_t0) as f32 * CELL;
        let plus = Rect::from_min_size(pos2(add_x, area.top()), vec2(CELL - 4.0, FRAMES_H - 6.0));
        let resp = ui.interact(plus, egui::Id::unique("anim_add_frame"), Sense::click()).on_hover_text("New blank frame (N)");
        // Duplicate "+": a new frame copying the current frame (in front of "+", with no outer box).
        let dup = Rect::from_min_size(pos2(add_x + CELL, area.top()), vec2(CELL - 4.0, FRAMES_H - 6.0));
        let dup_resp = ui.interact(dup, egui::Id::unique("anim_dup_frame"), Sense::click()).on_hover_text("Duplicate frame: new frame copying the previous frame (Shift+N)");
        let p = ui.painter();
        p.rect_stroke(plus, CornerRadius::same(6), Stroke::new(1.0, if resp.hovered() { theme::ON } else { theme::BORDER }), StrokeKind::Inside);
        p.text(plus.center(), Align2::CENTER_CENTER, icon::PLUS, FontId::proportional(18.0), if resp.hovered() { Color32::WHITE } else { theme::TEXT_DIM });
        if resp.clicked() {
            let mut nd = d.clone();
            let at = nd.insert_frame(cur + 1, 1);
            change = Some(nd);
            go = Some(at);
        }

        let dup_color = if dup_resp.hovered() { Color32::WHITE } else { theme::TEXT_DIM };
        let back = Rect::from_center_size(dup.center() - vec2(3.0, 3.0), vec2(15.0, 18.0));
        let front = Rect::from_center_size(dup.center() + vec2(3.0, 3.0), vec2(15.0, 18.0));
        p.rect_stroke(back, CornerRadius::same(2), Stroke::new(1.2, dup_color), StrokeKind::Inside);
        p.rect_filled(front, CornerRadius::same(2), theme::PANEL);
        p.rect_stroke(front, CornerRadius::same(2), Stroke::new(1.2, dup_color), StrokeKind::Inside);
        p.text(front.center(), Align2::CENTER_CENTER, icon::PLUS, FontId::proportional(11.0), dup_color);
        if dup_resp.clicked() {
            let mut nd = d.clone();
            go = nd.duplicate_frame(cur);
            change = Some(nd);
        }
    }

    // Sound, lined up with this page's frames.
    if has_sound {
        let row = Rect::from_min_size(pos2(x0, area.top() + FRAMES_H), vec2(content_w, SOUND_H - 4.0));
        let clips: Vec<Clip> = sound_clips(ed).cloned().collect();
        for c in &clips {
            let r = Rect::from_min_size(pos2(x0 + (c.start as f32 - page_t0 as f32) * CELL, row.top()), vec2(c.duration as f32 * CELL - 2.0, row.height()));
            if r.right() < row.left() || r.left() > row.right() {
                continue;
            }
            let resp = ui.interact(r, egui::Id::unique(("anim_sound", c.id)), Sense::click());
            let p = ui.painter_at(row);
            let fill = Color32::from_rgb(58, 54, 48);
            p.rect_filled(r, CornerRadius::same(6), fill);
            let peaks = crate::timeline::clip_peaks(ed, c);
            crate::timeline::draw_waveform(&p, c, r, Color32::from_rgb(214, 200, 176), peaks.as_deref().map(|v| v.as_slice()), ed.seq().rate, r.center().y);
            // The name on a backing of the clip's color, so the wave doesn't run through it.
            let galley = p.layout_no_wrap(format!("{}  {}", icon::MUSIC_NOTES, c.name), FontId::proportional(11.0), theme::TEXT);
            let at = pos2(r.left() + 8.0, r.center().y - galley.size().y / 2.0);
            p.rect_filled(Rect::from_min_size(at, galley.size()).expand2(vec2(5.0, 2.0)), CornerRadius::same(4), fill.gamma_multiply(0.92));
            p.galley(at, galley, theme::TEXT);
            resp.context_menu(|ui| {
                if ui.button(format!("{}  Remove Sound", icon::TRASH)).clicked() {
                    ed.edit(Edit::RemoveClip { clip: c.id });
                    ui.close();
                }
            });
        }
    }

    if let Some(nd) = change {
        ed.edit(Edit::SetDrawing(nd));
    }
    if let Some(i) = go {
        go_to(ed, i);
    }
}

/// Pick an audio file and put it under the animation from frame 1.
pub(super) fn add_sound_dialog(ed: &mut Editor) {
    let Some(path) = rfd::FileDialog::new().add_filter("Sound", &["wav", "mp3", "aac", "m4a", "flac", "ogg"]).pick_file() else { return };
    add_sound(ed, path);
}

pub fn add_sound(ed: &mut Editor, path: std::path::PathBuf) {
    let Some(mid) = crate::panels::media::import_one(ed, path.clone()) else {
        ed.status = "That isn't a sound file Halos can read".into();
        return;
    };
    // Its real length, so the clip covers the whole sound.
    if let Some(m) = ed.project.media_mut(mid)
        && !m.probed
        && let Ok(pr) = halos_media::probe(&path.to_string_lossy())
    {
        m.duration_secs = pr.duration;
        m.has_audio = pr.has_audio;
        m.probed = true;
    }
    let Some(m) = ed.project.media(mid).cloned() else { return };
    if m.kind != MediaKind::Audio {
        ed.status = "Pick a sound file".into();
        return;
    }
    let rate = ed.seq().rate;
    let dur = m.duration_frames(rate).unwrap_or(rate.seconds_to_frames(10.0)).max(1);
    let clip = Clip::new(m.name.clone(), ClipSource::Media(mid), 0, dur);
    let edit = halos_core::add_audio(ed.seq(), clip);
    if ed.edit(edit) {
        ed.status = format!("Added sound: {}", m.name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_line_up_with_the_playhead() {
        let mut p = halos_core::Project::new("A");
        let a = p.ensure_animation();
        let mut ed = Editor::new(p);
        ed.switch_to(a);
        let mut d = ed.seq().drawing.clone();
        d.insert_frame(1, 2);
        d.insert_frame(2, 1);
        assert!(ed.edit(Edit::SetDrawing(d)));
        go_to(&mut ed, 2);
        assert_eq!((ed.playhead, current(&ed)), (3.0, 2));
        assert_eq!(ed.seq().duration(), 4, "the drawing sets how long the animation plays");
        // The video edit keeps its own playhead and undo history.
        ed.switch_to(0);
        assert_eq!((ed.playhead, ed.history.can_undo(), ed.seq().duration()), (0.0, false, 0));
        ed.switch_to(a);
        assert_eq!((ed.playhead, ed.history.can_undo()), (3.0, true));
    }

    /// Ctrl+G groups the picked layers, again on the group alone takes it apart, and on
    /// the group with another layer groups them again. The card draws groups and
    /// clipped layers.
    #[test]
    fn ctrl_g_groups_ungroups_and_regroups_and_the_card_draws() {
        let mut p = halos_core::Project::new("A");
        let a = p.ensure_animation();
        let mut ed = Editor::new(p);
        ed.switch_to(a);
        add_layer(&mut ed);
        add_layer(&mut ed);
        let ctx = egui::Context::default();
        let ids: Vec<Id> = ed.seq().drawing.layers.iter().map(|l| l.id).collect();
        set_picked(&ctx, vec![LayerItem::Layer(ids[0]), LayerItem::Layer(ids[1])]);
        group_picked_layers(&ctx, &mut ed);
        let g = ed.seq().drawing.groups[0].id;
        assert_eq!(picked(&ctx), vec![LayerItem::Group(g)], "the new group is picked");
        assert_eq!(ed.seq().drawing.rows().len(), 4);
        // The card, with a clipped layer in the group.
        let mut d = ed.seq().drawing.clone();
        d.layers[0].clip = true;
        d.layers[2].alpha_lock = true;
        assert!(ed.edit(Edit::SetDrawing(d)));
        for _ in 0..2 {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1400.0, 800.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| layers_card(ui, &mut ed, &mut Paint::default(), Rect::from_min_size(egui::Pos2::ZERO, vec2(1400.0, 700.0))));
            out.textures_delta.clear();
        }
        // Ctrl+G on the group alone: ungrouped.
        group_picked_layers(&ctx, &mut ed);
        assert!(ed.seq().drawing.groups.is_empty());
        // The group again, picked with the third layer: grouped again, all three.
        set_picked(&ctx, vec![LayerItem::Layer(ids[0]), LayerItem::Layer(ids[1])]);
        group_picked_layers(&ctx, &mut ed);
        let g = ed.seq().drawing.groups[0].id;
        set_picked(&ctx, vec![LayerItem::Group(g), LayerItem::Layer(ids[2])]);
        group_picked_layers(&ctx, &mut ed);
        let d = &ed.seq().drawing;
        assert_eq!(d.groups.len(), 2, "a new group around the group and the layer");
        assert_eq!(d.ancestors(LayerItem::Layer(ids[0])).len(), 2);
        assert_eq!(d.ancestors(LayerItem::Layer(ids[2])).len(), 1);
        assert!(d.problem().is_none());
    }

    /// Pressing on the bottom row, dragging it above the top row and letting go moves
    /// that layer to the top; a Ctrl+click picks a second row.
    #[test]
    fn dragging_a_row_reorders_the_layers_and_ctrl_click_picks_more() {
        let mut p = halos_core::Project::new("A");
        let a = p.ensure_animation();
        let mut ed = Editor::new(p);
        ed.switch_to(a);
        add_layer(&mut ed);
        add_layer(&mut ed);
        let names = |ed: &Editor| ed.seq().drawing.layers.iter().map(|l| l.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&ed), ["Layer 3", "Layer 2", "Layer 1"]);
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1400.0, 800.0));
        let run = |ed: &mut Editor, events: Vec<egui::Event>, mods: egui::Modifiers| {
            let mut events = events;
            events.insert(0, egui::Event::ModifiersChanged(mods));
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| layers_card(ui, ed, &mut Paint::default(), Rect::from_min_size(egui::Pos2::ZERO, vec2(1400.0, 700.0))));
            out.textures_delta.clear();
        };
        // An area's first frame only measures it: let it settle.
        for _ in 0..3 {
            run(&mut ed, vec![], egui::Modifiers::NONE);
        }
        let row = |id: Id| ctx.read_response(egui::Id::unique(("anim_layer_row", id.0))).expect("drawn").rect;
        let ids: Vec<Id> = ed.seq().drawing.layers.iter().map(|l| l.id).collect();
        let (top, bottom) = (row(ids[0]), row(ids[2]));
        let press = |p: egui::Pos2, down: bool| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: down, modifiers: egui::Modifiers::NONE };
        // Grab the bottom row by its name (away from its buttons) and drag it up.
        let from = pos2(bottom.left() + 70.0, bottom.center().y);
        let to = pos2(from.x, top.top() + 3.0);
        run(&mut ed, vec![egui::Event::PointerMoved(from)], egui::Modifiers::NONE);
        run(&mut ed, vec![press(from, true)], egui::Modifiers::NONE);
        for k in 1..=6 {
            let t = k as f32 / 6.0;
            run(&mut ed, vec![egui::Event::PointerMoved(from + (to - from) * t)], egui::Modifiers::NONE);
        }
        run(&mut ed, vec![press(to, false)], egui::Modifiers::NONE);
        // Row positions are read from the frame before: two frames to settle.
        run(&mut ed, vec![], egui::Modifiers::NONE);
        run(&mut ed, vec![], egui::Modifiers::NONE);
        assert_eq!(names(&ed), ["Layer 1", "Layer 3", "Layer 2"], "the bottom layer went to the top");

        // A click picks a row; a Ctrl+click picks another too.
        let click = |p: egui::Pos2, m: egui::Modifiers| vec![egui::Event::PointerMoved(p), egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: true, modifiers: m }, egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: false, modifiers: m }];
        let (r1, r2) = (row(ids[0]), row(ids[1]));
        run(&mut ed, click(pos2(r1.left() + 70.0, r1.center().y), egui::Modifiers::NONE), egui::Modifiers::NONE);
        let ctrl = egui::Modifiers::COMMAND;
        run(&mut ed, click(pos2(r2.left() + 70.0, r2.center().y), ctrl), ctrl);
        assert_eq!(picked(&ctx), vec![LayerItem::Layer(ids[0]), LayerItem::Layer(ids[1])]);
    }

    #[test]
    fn brush_cursor_is_circle_scaled_by_size_and_header_copies_frames() {
        let mut p = halos_core::Project::new("A");
        let a = p.ensure_animation();
        let mut ed = Editor::new(p);
        ed.switch_to(a);
        ed.project.view.draw.tool = DrawTool::Brush;
        ed.project.view.draw.size = 12.0; // default size: < 3 px radius at 1080p fit zoom, must still be a circle

        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 600.0));
        let mut paint = Paint::default();
        let hover_at = pos2(450.0, 260.0);
        let run_canvas = |ed: &mut Editor, paint: &mut Paint| {
            let input = egui::RawInput { screen_rect: Some(screen), events: vec![egui::Event::PointerMoved(hover_at)], ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                canvas_area(ui, ed, paint, Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 500.0)));
            });
            out.textures_delta.clear();
            (out.platform_output.cursor_icon, out.shapes)
        };
        // Let the canvas rect register for one frame so PointerMoved hovers it.
        let _ = run_canvas(&mut ed, &mut paint);
        let (icon_small, shapes_small) = run_canvas(&mut ed, &mut paint);
        assert_eq!(icon_small, CursorIcon::None, "no '+' crosshair when using brush");

        ed.project.view.draw.size = 120.0;
        let (icon_big, shapes_big) = run_canvas(&mut ed, &mut paint);
        assert_eq!(icon_big, CursorIcon::None);
        let max_circle_r = |shapes: &[egui::epaint::ClippedShape]| -> f32 {
            shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    egui::Shape::Circle(c) => Some(c.radius),
                    _ => None,
                })
                .fold(0.0f32, f32::max)
        };
        assert!(max_circle_r(&shapes_big) > max_circle_r(&shapes_small) * 3.0, "cursor circle grows with brush size");

        // Header draws and copy_frame_into copies all layers from prev/next frames.
        use halos_core::paint::{BrushSpec, PaintOp, Point, Raster, paint_stroke};
        let mut d = ed.seq().drawing.clone();
        let l1 = d.layers[0].id;
        let l2 = d.insert_layer(0, None);
        d.insert_frame(1, 1);
        d.insert_frame(2, 1);
        let (mut r1, mut r2) = (Raster::default(), Raster::default());
        paint_stroke(&mut r1, BrushSpec { kind: BrushKind::Ink, op: PaintOp::Paint, color: [200, 10, 10, 255], size: 8.0, opacity: 1.0 }, 64, 64, &[Point { x: 4.0, y: 4.0, pressure: 1.0 }]);
        paint_stroke(&mut r2, BrushSpec { kind: BrushKind::Ink, op: PaintOp::Paint, color: [10, 200, 10, 255], size: 8.0, opacity: 1.0 }, 64, 64, &[Point { x: 8.0, y: 8.0, pressure: 1.0 }]);
        d.frames[0].set_cel(l1, r1);
        d.frames[2].set_cel(l2, r2);
        assert!(ed.edit(Edit::SetDrawing(d)));
        go_to(&mut ed, 1);
        copy_frame_into(&mut ed, 0, 1);
        assert_eq!(ed.seq().drawing.frames[1].cel(l1).unwrap().pixel(4, 4), [200, 10, 10, 255]);
        copy_frame_into(&mut ed, 2, 1);
        assert_eq!(ed.seq().drawing.frames[1].cel(l2).unwrap().pixel(8, 8), [10, 200, 10, 255]);
        let mut st = PageState::default();
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            header(ui, &mut ed, false, &mut st, 1);
        });
        out.textures_delta.clear();
    }

    #[test]
    fn select_tool_draws_box_and_rotates_via_top_handle() {
        use halos_core::paint::{BrushSpec, PaintOp, Point, Raster, paint_stroke};
        let mut p = halos_core::Project::new("A");
        let a = p.ensure_animation();
        let mut ed = Editor::new(p);
        ed.switch_to(a);
        ed.project.view.draw.tool = DrawTool::Select;
        let lid = ed.seq().drawing.layers[0].id;
        // Horizontal bar centered around (960, 540).
        let mut r = Raster::default();
        paint_stroke(
            &mut r,
            BrushSpec { kind: BrushKind::Ink, op: PaintOp::Paint, color: [10, 10, 10, 255], size: 16.0, opacity: 1.0 },
            1920,
            1080,
            &[Point { x: 760.0, y: 540.0, pressure: 1.0 }, Point { x: 1160.0, y: 540.0, pressure: 1.0 }],
        );
        assert!(ed.edit(Edit::SetCel { frame: ed.seq().drawing.frames[0].id, layer: lid, raster: r, vectors: None }));

        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 600.0));
        let area = Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 500.0));
        let mut paint = Paint::default();
        let run = |ed: &mut Editor, paint: &mut Paint, events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                canvas_area(ui, ed, paint, area);
            });
            out.textures_delta.clear();
            (out.platform_output.cursor_icon, out.shapes)
        };
        // Settle canvas rect and verify selection box + rotate handle icon are drawn.
        let (_, shapes) = run(&mut ed, &mut paint, vec![]);
        let (_, shapes2) = run(&mut ed, &mut paint, vec![]);
        let has_rotate_icon = shapes2.iter().any(|cs| matches!(&cs.shape, egui::Shape::Text(t) if t.galley.text() == icon::ARROW_CLOCKWISE));
        assert!(has_rotate_icon && !shapes.is_empty(), "selection box and rotate icon drawn");

        let pg = Page::flat(page_rect(&ed, area), 1920);
        let b = ed.seq().drawing.frames[0].layer_bounds(lid).unwrap();
        let center_s = pg.rect.min + vec2((b[0] + b[2]) * 0.5, (b[1] + b[3]) * 0.5) * pg.scale;
        let top_mid_s = pg.rect.min + vec2((b[0] + b[2]) * 0.5, b[1]) * pg.scale;
        let handle_s = top_mid_s + vec2(0.0, -24.0);

        // Hover over rotate handle -> Grab cursor.
        let (icon, _) = run(&mut ed, &mut paint, vec![egui::Event::PointerMoved(handle_s)]);
        assert_eq!(icon, CursorIcon::Grab);

        // Drag rotate handle 90° clockwise (from top to right of center).
        let right_s = center_s + vec2(center_s.y - handle_s.y, 0.0);
        run(&mut ed, &mut paint, vec![egui::Event::PointerButton { pos: handle_s, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }]);
        run(&mut ed, &mut paint, vec![egui::Event::PointerMoved(right_s)]);
        assert!(paint.is_rotating());
        run(&mut ed, &mut paint, vec![egui::Event::PointerButton { pos: right_s, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);

        // Drawing should now be rotated vertically around (960, 540).
        let cel = ed.seq().drawing.frames[0].cel(lid).unwrap();
        assert!(cel.pixel(960, 680)[3] > 100, "rotated vertically");
        assert_eq!(cel.pixel(1100, 540)[3], 0);
    }

    #[test]
    fn select_tool_resizes_via_corners_and_uniform_with_shift() {
        use halos_core::paint::{BrushSpec, PaintOp, Point, Raster, paint_stroke};
        let mut p = halos_core::Project::new("A");
        let a = p.ensure_animation();
        let mut ed = Editor::new(p);
        ed.switch_to(a);
        ed.project.view.draw.tool = DrawTool::Select;
        let lid = ed.seq().drawing.layers[0].id;
        let fid = ed.seq().drawing.frames[0].id;
        let mut r = Raster::default();
        paint_stroke(
            &mut r,
            BrushSpec { kind: BrushKind::Ink, op: PaintOp::Paint, color: [10, 10, 10, 255], size: 20.0, opacity: 1.0 },
            1920,
            1080,
            &[Point { x: 860.0, y: 490.0, pressure: 1.0 }, Point { x: 1060.0, y: 590.0, pressure: 1.0 }],
        );
        assert!(ed.edit(Edit::SetCel { frame: fid, layer: lid, raster: r, vectors: None }));

        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 600.0));
        let area = Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 500.0));
        let mut paint = Paint::default();
        let run = |ed: &mut Editor, paint: &mut Paint, events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| canvas_area(ui, ed, paint, area));
            out.textures_delta.clear();
            out.platform_output.cursor_icon
        };
        run(&mut ed, &mut paint, vec![]);
        run(&mut ed, &mut paint, vec![]);

        let pg = Page::flat(page_rect(&ed, area), 1920);
        let b0 = ed.seq().drawing.frames[0].layer_bounds(lid).unwrap();
        let (w0, h0) = (b0[2] - b0[0], b0[3] - b0[1]);
        let br_s = pg.rect.min + vec2(b0[2], b0[3]) * pg.scale;

        // Hover bottom-right corner -> diagonal resize cursor.
        let icon = run(&mut ed, &mut paint, vec![egui::Event::PointerMoved(br_s)]);
        assert_eq!(icon, CursorIcon::ResizeNwSe);

        // Drag bottom-right corner wider (without Shift) -> non-uniform resize.
        let wider_s = pg.rect.min + vec2(b0[2] + w0 * 0.5, b0[3]) * pg.scale;
        run(&mut ed, &mut paint, vec![egui::Event::PointerButton { pos: br_s, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }]);
        run(&mut ed, &mut paint, vec![egui::Event::PointerMoved(wider_s)]);
        assert!(paint.active_corner() == Some(2));
        run(&mut ed, &mut paint, vec![egui::Event::PointerButton { pos: wider_s, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);
        let b1 = ed.seq().drawing.frames[0].layer_bounds(lid).unwrap();
        assert!((b1[2] - b1[0]) > w0 * 1.35, "free resize grew width: {b0:?} -> {b1:?}");
        assert!(((b1[3] - b1[1]) - h0).abs() < 6.0, "free resize kept height near original: {b0:?} -> {b1:?}");

        // Undo, then drag bottom-right corner horizontally while holding Shift -> all sides scale equally.
        ed.undo();
        run(&mut ed, &mut paint, vec![]);
        let shift = egui::Modifiers { shift: true, ..Default::default() };
        let mut shift_raw = |mut ev: Vec<egui::Event>| {
            ev.insert(0, egui::Event::ModifiersChanged(shift));
            let input = egui::RawInput { screen_rect: Some(screen), events: ev, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| canvas_area(ui, &mut ed, &mut paint, area));
            out.textures_delta.clear();
        };
        shift_raw(vec![egui::Event::PointerButton { pos: br_s, button: egui::PointerButton::Primary, pressed: true, modifiers: shift }]);
        shift_raw(vec![egui::Event::PointerMoved(wider_s)]);
        shift_raw(vec![egui::Event::PointerButton { pos: wider_s, button: egui::PointerButton::Primary, pressed: false, modifiers: shift }]);
        let b2 = ed.seq().drawing.frames[0].layer_bounds(lid).unwrap();
        let (w2, h2) = (b2[2] - b2[0], b2[3] - b2[1]);
        assert!(((w2 / w0) - (h2 / h0)).abs() < 0.08, "Shift resized all sides equally: w ratio {} vs h ratio {}", w2 / w0, h2 / h0);
    }

    #[test]
    fn dup_plus_button_creates_duplicate_frame_in_front_of_plus() {
        use halos_core::paint::{BrushSpec, PaintOp, Point, Raster, paint_stroke};
        let mut p = halos_core::Project::new("A");
        let a = p.ensure_animation();
        let mut ed = Editor::new(p);
        ed.switch_to(a);
        let lid = ed.seq().drawing.layers[0].id;
        let mut r = Raster::default();
        paint_stroke(&mut r, BrushSpec { kind: BrushKind::Ink, op: PaintOp::Paint, color: [50, 120, 220, 255], size: 10.0, opacity: 1.0 }, 200, 200, &[Point { x: 20.0, y: 20.0, pressure: 1.0 }]);
        assert!(ed.edit(Edit::SetCel { frame: ed.seq().drawing.frames[0].id, layer: lid, raster: r, vectors: None }));

        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 200.0));
        let strip = Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 120.0));
        let mut paint = Paint::default();
        let mut run = |ed: &mut Editor, events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                egui::Area::new(egui::Id::unique("test_strip")).fixed_pos(egui::Pos2::ZERO).show(ui.ctx(), |ui| {
                    frames_and_sound(ui, ed, &mut paint, strip, false);
                });
            });
            out.textures_delta.clear();
        };
        for _ in 0..3 {
            run(&mut ed, vec![]);
        }
        let dup_rect = ctx.read_response(egui::Id::unique("anim_dup_frame")).expect("dup+ drawn").rect;
        let plus_rect = ctx.read_response(egui::Id::unique("anim_add_frame")).expect("+ drawn").rect;
        assert!(dup_rect.left() > plus_rect.right(), "duplicate+ is after +");

        let pt = dup_rect.center();
        run(&mut ed, vec![
            egui::Event::PointerMoved(pt),
            egui::Event::PointerButton { pos: pt, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
            egui::Event::PointerButton { pos: pt, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
        ]);
        assert_eq!(ed.seq().drawing.frames.len(), 2);
        assert_eq!(current(&ed), 1, "moved to new duplicate frame");
        assert_eq!(ed.seq().drawing.frames[1].cel(lid).unwrap().pixel(20, 20), [50, 120, 220, 255]);

        // Shortcut actions: N adds a blank frame, Shift+N duplicates the current frame.
        add_blank_frame(&mut ed);
        assert_eq!((ed.seq().drawing.frames.len(), current(&ed)), (3, 2));
        assert!(ed.seq().drawing.frames[2].cel(lid).is_none());
        go_to(&mut ed, 1);
        duplicate_current_frame(&mut ed);
        assert_eq!((ed.seq().drawing.frames.len(), current(&ed)), (4, 2));
        assert_eq!(ed.seq().drawing.frames[2].cel(lid).unwrap().pixel(20, 20), [50, 120, 220, 255]);
    }

    #[test]
    fn timeline_pages_split_and_navigate() {
        let mut p = halos_core::Project::new("A");
        let a = p.ensure_animation();
        let mut ed = Editor::new(p);
        ed.switch_to(a);
        let mut d = ed.seq().drawing.clone();
        for i in 1..40 {
            d.insert_frame(i, 1);
        }
        assert!(ed.edit(Edit::SetDrawing(d)));

        let ctx = egui::Context::default();
        // Bar width ~700 fits ~12 frames per page (`700 - 20 - 100 = 580 -> 12 frames/page` -> 4 pages).
        let bar = Rect::from_min_size(egui::Pos2::ZERO, vec2(700.0, 110.0));
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 200.0));
        let mut paint = Paint::default();
        let mut run = |ed: &mut Editor, events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| timeline(ui, ed, &mut paint, bar, false));
            out.textures_delta.clear();
        };
        let click = |pt: egui::Pos2| {
            vec![
                egui::Event::PointerMoved(pt),
                egui::Event::PointerButton { pos: pt, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
                egui::Event::PointerButton { pos: pt, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
            ]
        };
        run(&mut ed, vec![]);
        run(&mut ed, vec![]);
        let pages = frame_pages(&ed.seq().drawing, bar.width() - 20.0);
        assert!(pages.len() >= 3, "expected >=3 pages, got {pages:?}");
        let st_id = egui::Id::unique(("anim_timeline_page", ed.seq().id));
        assert_eq!(ctx.data(|d| d.get_temp::<PageState>(st_id).unwrap().page), 0);

        // Next (`>`), Last (`>>`), First (`<<`), Prev (`<`) navigation.
        let next_r = ctx.data(|d| d.get_temp::<Rect>(egui::Id::unique("anim_page_next")).unwrap());
        let last_r = ctx.data(|d| d.get_temp::<Rect>(egui::Id::unique("anim_page_last")).unwrap());
        let first_r = ctx.data(|d| d.get_temp::<Rect>(egui::Id::unique("anim_page_first")).unwrap());
        let prev_r = ctx.data(|d| d.get_temp::<Rect>(egui::Id::unique("anim_page_prev")).unwrap());
        let input_r0 = ctx.read_response(egui::Id::unique("anim_page_input")).expect("page input").rect;
        let zoom_r = ctx.data(|d| d.get_temp::<Rect>(egui::Id::unique("anim_zoom_btn")).unwrap());
        assert!(first_r.left() < prev_r.left() && prev_r.left() < input_r0.left() && input_r0.left() < next_r.left() && next_r.left() < last_r.left(), "controls must lay out left-to-right: << < 1 > >>");
        assert!(last_r.right() + 6.0 <= zoom_r.left(), "page controls must not overlap zoom button: last={last_r:?}, zoom={zoom_r:?}");

        run(&mut ed, click(next_r.center()));
        run(&mut ed, vec![]);
        assert_eq!(ctx.data(|d| d.get_temp::<PageState>(st_id).unwrap().page), 1);

        run(&mut ed, click(last_r.center()));
        run(&mut ed, vec![]);
        assert_eq!(ctx.data(|d| d.get_temp::<PageState>(st_id).unwrap().page), pages.len() - 1);

        run(&mut ed, click(prev_r.center()));
        run(&mut ed, vec![]);
        assert_eq!(ctx.data(|d| d.get_temp::<PageState>(st_id).unwrap().page), pages.len() - 2);

        run(&mut ed, click(first_r.center()));
        run(&mut ed, vec![]);
        assert_eq!(ctx.data(|d| d.get_temp::<PageState>(st_id).unwrap().page), 0);

        // Jumping to a frame on another page auto-follows to that page.
        go_to(&mut ed, 39);
        run(&mut ed, vec![]);
        assert_eq!(ctx.data(|d| d.get_temp::<PageState>(st_id).unwrap().page), pages.len() - 1);

        // Typing a page number ("2") and pressing Enter navigates to page 2.
        let input_r = ctx.read_response(egui::Id::unique("anim_page_input")).expect("page input").rect;
        run(&mut ed, click(input_r.center()));
        run(&mut ed, vec![
            egui::Event::Key { key: egui::Key::Backspace, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE },
            egui::Event::Text("2".into()),
            egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE },
        ]);
        run(&mut ed, vec![]);
        assert_eq!(ctx.data(|d| d.get_temp::<PageState>(st_id).unwrap().page), 1);
    }
}

