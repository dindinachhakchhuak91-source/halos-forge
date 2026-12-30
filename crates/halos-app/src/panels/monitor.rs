//! The Sequence monitor: the picture at the playhead (see `canvas`), transport
//! controls and the seek bar, plus fullscreen playback.

use egui_phosphor::regular as icon;
use egui::{Color32, CornerRadius, RichText, Sense, pos2, vec2};

use crate::panels::canvas;

use crate::app::Editor;
use crate::theme;

pub fn ui(ui: &mut egui::Ui, ed: &mut Editor) {
    // Header row: preview resolution. Hidden in fullscreen.
    if !ed.fullscreen {
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let sizes = [(1.0, "Full"), (0.5, "50%"), (0.25, "25%")];
                let name = sizes.iter().find(|(q, _)| *q == ed.quality).map_or("Full", |x| x.1);
                egui::ComboBox::from_id_salt("quality").width(60.0).selected_text(name).show_ui(ui, |ui| {
                    for (q, n) in sizes {
                        ui.selectable_value(&mut ed.quality, q, n);
                    }
                }).response.on_hover_text("Preview resolution. Lower plays smoother; exports are always full.");
                egui::ComboBox::from_id_salt("fit").width(56.0).selected_text("Fit").show_ui(ui, |ui| {
                    let _ = ui.selectable_label(true, "Fit");
                });
            });
        });
    }

    if ed.fullscreen {
        fullscreen(ui, ed);
        return;
    }

    // Video area, letterboxed to the sequence aspect ratio.
    let controls_h = 54.0;
    let avail = ui.available_size() - vec2(0.0, controls_h);
    let (area, area_resp) = ui.allocate_exact_size(vec2(ui.available_width(), avail.y.max(10.0)), Sense::click_and_drag());
    let p = ui.painter_at(area);
    p.rect_filled(area, CornerRadius::ZERO, theme::BG_DEEP);
    if let Some(x) = &mut ed.export {
        // The picture is being drawn at full size for the export: show progress.
        let mut cancel = false;
        let inner = egui::Rect::from_center_size(area.center(), vec2(area.width().min(360.0), 80.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(format!("Exporting  {} / {}", x.next - x.from, x.to - x.from)).color(theme::TEXT));
                ui.add(egui::ProgressBar::new(x.progress()).desired_width(inner.width()).desired_height(6.0));
                ui.add_space(4.0);
                cancel = ui.button("Cancel").clicked();
            });
        });
        if cancel {
            x.cancel();
        }
        return;
    }
    let frame = fit_frame(ed, area);
    let hits = canvas::paint_frame(&p, frame, ed);
    ed.picture_rect = Some(frame);
    // Canvas tools: select/move, pen masks, shapes, text.
    canvas::interact(ui, ed, frame, &area_resp, &hits);
    // An AI snapshot, and playback, show the picture alone: selection outlines, masks
    // and tool previews come back when playback stops.
    if !ed.clean_picture && !ed.playing {
        canvas::overlay(ui, ed, frame, area, &hits);
    }

    ui.add_space(4.0);
    transport(ui, ed);
    scrub_bar(ui, ed);
}

/// The largest rect with the sequence's aspect ratio that fits in `area`, centered.
pub fn fit_frame(ed: &Editor, area: egui::Rect) -> egui::Rect {
    let aspect = ed.seq().width as f32 / ed.seq().height as f32;
    let mut size = vec2(area.width(), area.width() / aspect);
    if size.y > area.height() {
        size = vec2(area.height() * aspect, area.height());
    }
    egui::Rect::from_center_size(area.center(), size.max(vec2(1.0, 1.0)))
}

/// Seconds without mouse or keyboard input before the fullscreen controls hide.
const CONTROLS_HIDE_AFTER: f64 = 2.0;

fn activity_id() -> egui::Id {
    egui::Id::unique("fullscreen_activity")
}

/// Marks "the user just did something": shows the fullscreen controls (for 2 s).
pub fn show_fullscreen_controls(ctx: &egui::Context) {
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|d| d.insert_temp(activity_id(), now));
}

/// Fullscreen: the picture edge to edge on black, with the controls laid over its
/// bottom. They fade out after 2 s without mouse or keyboard input (the cursor hides
/// too) and come back on any mouse move, click, scroll or key press.
fn fullscreen(ui: &mut egui::Ui, ed: &mut Editor) {
    let ctx = ui.ctx().clone();
    let area = ui.max_rect();
    let area_resp = ui.allocate_rect(area, Sense::click());
    if area_resp.double_clicked() {
        ed.fullscreen = false;
    }
    let p = ui.painter_at(area);
    p.rect_filled(area, CornerRadius::ZERO, Color32::BLACK);
    let frame = fit_frame(ed, area);
    canvas::paint_frame(&p, frame, ed);
    ed.picture_rect = Some(frame);

    let active = ctx.input(|i| {
        i.events.iter().any(|e| {
            matches!(
                e,
                egui::Event::PointerMoved(_) | egui::Event::PointerButton { .. } | egui::Event::MouseWheel { .. } | egui::Event::Key { .. } | egui::Event::Text(_)
            )
        })
    });
    let controls_h = 64.0;
    let bar = egui::Rect::from_min_max(pos2(area.left(), area.bottom() - controls_h), area.max);
    // Keep them up while the pointer is on them (e.g. dragging the scrub bar).
    let over_controls = ctx.input(|i| i.pointer.hover_pos()).is_some_and(|p| bar.contains(p));
    if active || over_controls {
        show_fullscreen_controls(&ctx);
    }
    let now = ctx.input(|i| i.time);
    let last = ctx.data(|d| d.get_temp::<f64>(activity_id())).unwrap_or(now);
    let idle = now - last;
    let visible = idle < CONTROLS_HIDE_AFTER;
    if visible {
        // Wake up exactly when they should hide; no repaints in between.
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(CONTROLS_HIDE_AFTER - idle + 0.01));
    } else {
        ctx.set_cursor_icon(egui::CursorIcon::None);
    }
    let alpha = ctx.animate_bool_with_time(egui::Id::unique("fullscreen_controls_fade"), visible, 0.25);
    if alpha <= 0.0 {
        return;
    }
    // Dark band behind the controls so they read over bright footage.
    p.rect_filled(bar, CornerRadius::ZERO, Color32::from_black_alpha((170.0 * alpha) as u8));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(12.0, 8.0))).layout(egui::Layout::top_down(egui::Align::Min)));
    child.set_opacity(alpha);
    transport(&mut child, ed);
    scrub_bar(&mut child, ed);
}

/// Timecode, play controls, duration and the fullscreen button.
fn transport(ui: &mut egui::Ui, ed: &mut Editor) {
    let rate = ed.seq().rate;
    let duration = ed.seq().duration().max(1);
    ui.horizontal(|ui| {
        ui.label(RichText::new(rate.timecode(ed.playhead_frame())).color(theme::TEXT).monospace());
        let center_w = 170.0;
        ui.add_space(((ui.available_width() - center_w) / 2.0 - 70.0).max(0.0));
        let b = |s: &str| egui::Button::new(RichText::new(s).size(17.0)).frame(false).min_size(vec2(28.0, 26.0));
        if ui.add(b(icon::SKIP_BACK)).on_hover_text("Go to start (Home)").clicked() {
            ed.playhead = 0.0;
        }
        if ui.add(b(icon::REWIND)).on_hover_text("Back 1 s").clicked() {
            ed.playhead = (ed.playhead - rate.as_f64()).max(0.0);
        }
        if ui.add(b(if ed.playing { icon::PAUSE } else { icon::PLAY })).on_hover_text("Play / pause (Space)").clicked() {
            ed.playing = !ed.playing;
        }
        if ui.add(b(icon::FAST_FORWARD)).on_hover_text("Forward 1 s").clicked() {
            ed.playhead += rate.as_f64();
        }
        if ui.add(b(icon::SKIP_FORWARD)).on_hover_text("Go to end (End)").clicked() {
            ed.playhead = duration as f64;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (glyph, tip) = if ed.fullscreen { (icon::CORNERS_IN, "Exit fullscreen (Esc)") } else { (icon::CORNERS_OUT, "Fullscreen (double-click the picture)") };
            if ui.add(egui::Button::new(RichText::new(glyph).size(17.0)).frame(false).min_size(vec2(28.0, 26.0))).on_hover_text(tip).clicked() {
                ed.fullscreen = !ed.fullscreen;
            }
            ui.add_space(6.0);
            ui.label(RichText::new(rate.timecode(duration)).color(theme::TEXT_DIM).monospace());
        });
    });

}

/// The thin seek bar under the transport.
fn scrub_bar(ui: &mut egui::Ui, ed: &mut Editor) {
    let duration = ed.seq().duration().max(1);
    let (bar, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 12.0), Sense::click_and_drag());
    let p = ui.painter();
    let line = egui::Rect::from_center_size(bar.center(), vec2(bar.width(), 3.0));
    p.rect_filled(line, CornerRadius::same(2), theme::WIDGET);
    let t = (ed.playhead / duration as f64).clamp(0.0, 1.0) as f32;
    let x = bar.left() + bar.width() * t;
    p.rect_filled(egui::Rect::from_min_max(line.min, pos2(x, line.max.y)), CornerRadius::same(2), theme::ACCENT);
    p.circle_filled(pos2(x, bar.center().y), 5.0, theme::ACCENT);
    if let Some(pos) = resp.interact_pointer_pos() {
        ed.playhead = (((pos.x - bar.left()) / bar.width()).clamp(0.0, 1.0) as f64 * duration as f64).floor();
    }
}
