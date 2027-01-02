//! Effects and Transitions browsers (left panel tabs). Titles are made with the Tray's
//! Text tool.

use egui_phosphor::regular as icon;
use halos_core::{Clip, Edit, TrackKind};
use egui::{RichText, Sense};

use crate::app::Editor;
use crate::theme;

/// An effect being dragged from the Effects list (its catalog id). Dropped on a clip in
/// the timeline or on the picture, it is added to that clip.
pub struct EffectDrag(pub &'static str);

/// A transition being dragged from the Transitions list (its catalog id).
pub struct TransitionDrag(pub &'static str);

fn search_box(ui: &mut egui::Ui, id: &str) -> String {
    let key = egui::Id::unique(("search", id));
    let mut q: String = ui.data_mut(|d| d.get_temp(key).unwrap_or_default());
    ui.add(egui::TextEdit::singleline(&mut q).hint_text(format!("{}  Search", icon::MAGNIFYING_GLASS)).desired_width(f32::INFINITY));
    ui.data_mut(|d| d.insert_temp(key, q.clone()));
    q.to_lowercase()
}

/// Starts dragging `payload` with the left button. The others drag nothing (the right one
/// is for menus).
pub fn drag_out<T: std::any::Any + Send + Sync>(resp: &egui::Response, payload: T) {
    if resp.drag_started() && !resp.drag_started_by(egui::PointerButton::Primary) {
        resp.ctx.stop_dragging();
    } else {
        resp.dnd_set_drag_payload(payload);
    }
}

/// What was let go of here, if it is a `T`. (Asking egui directly for the wrong type throws
/// the payload away, so the next question would find nothing.)
pub fn dropped<T: std::any::Any + Send + Sync>(resp: &egui::Response) -> Option<std::sync::Arc<T>> {
    egui::DragAndDrop::has_payload_of_type::<T>(&resp.ctx).then(|| resp.dnd_release_payload::<T>()).flatten()
}

/// The name of what's being dragged follows the pointer.
fn drag_ghost(ui: &egui::Ui, resp: &egui::Response, id: &str, text: String) {
    if resp.dragged_by(egui::PointerButton::Primary)
        && let Some(pos) = ui.ctx().pointer_interact_pos()
    {
        egui::Area::new(egui::Id::unique(("fx_drag_ghost", id)))
            .order(egui::Order::Tooltip)
            .fixed_pos(pos + egui::vec2(14.0, 6.0))
            .interactable(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| ui.label(text));
            });
    }
}

pub fn effects(ui: &mut egui::Ui, ed: &mut Editor) {
    use halos_effects::catalog;
    ui.add_space(4.0);
    let q = search_box(ui, "effects");
    ui.label(RichText::new("Drag an effect onto a clip, or click it to add it to the selection.").size(11.0).color(theme::TEXT_DIM));
    for cat in catalog::CATEGORIES {
        let matches: Vec<_> = catalog::EFFECTS.iter().filter(|e| e.category == *cat && (q.is_empty() || e.name.to_lowercase().contains(&q))).collect();
        if matches.is_empty() {
            continue;
        }
        egui::CollapsingHeader::new(RichText::new(*cat).strong())
            .default_open(*cat == "Shape" || !q.is_empty())
            .id_salt(("fx_cat", *cat, !q.is_empty()))
            .show(ui, |ui| {
                for e in matches {
                    let ready = catalog::is_ready(e.id);
                    let text = RichText::new(format!("{}  {}", icon::MAGIC_WAND, e.name)).size(12.5);
                    let button = egui::Button::new(if ready { text } else { text.color(theme::TEXT_DIM) }).frame(false).min_size(egui::vec2(ui.available_width(), 22.0));
                    let resp = ui.add_enabled(ready, button.sense(Sense::click_and_drag()));
                    if ready {
                        drag_out(&resp, EffectDrag(e.id));
                        drag_ghost(ui, &resp, e.id, format!("{}  {}", icon::MAGIC_WAND, e.name));
                        if resp.on_hover_text(e.about).clicked() {
                            add_effect(ed, e.id);
                        }
                    } else {
                        resp.on_disabled_hover_text(format!("{}\n\nNot working yet.", e.about));
                    }
                }
            });
    }
}

/// Audio effects go on audio clips, the rest on video clips.
fn fits(id: &str, kind: TrackKind) -> bool {
    let audio = halos_effects::catalog::effect(id).is_some_and(|e| e.is_audio());
    audio == (kind == TrackKind::Audio)
}

/// Adds a catalog effect to every selected clip it works on (one undo step).
pub fn add_effect(ed: &mut Editor, id: &str) {
    let name = halos_effects::catalog::effect(id).map_or(id, |e| e.name);
    let clips: Vec<Clip> = ed.selection.iter().filter_map(|c| ed.seq().find_clip(*c)).filter(|(t, _)| fits(id, t.kind)).map(|(_, c)| c.clone()).collect();
    if clips.is_empty() {
        let kind = if fits(id, TrackKind::Audio) { "an audio" } else { "a video" };
        ed.status = format!("Select a clip on {kind} track to add {name}");
        return;
    }
    add_effect_to(ed, clips, id);
}

/// An effect dropped on `clip`: added to it (or to the sound or picture linked to it, if
/// that's what it works on), and the clip selected so the Effects tab shows its settings.
pub fn drop_effect(ed: &mut Editor, clip: halos_core::Id, id: &str) {
    let name = halos_effects::catalog::effect(id).map_or(id, |e| e.name);
    let target = ed.with_links(clip).into_iter().find(|c| ed.seq().find_clip(*c).is_some_and(|(t, _)| fits(id, t.kind)));
    match target.and_then(|c| ed.seq().find_clip(c)) {
        None => ed.status = format!("{name} works on {}", if fits(id, TrackKind::Audio) { "audio clips" } else { "video, title and shape clips" }),
        Some((t, _)) if t.locked => ed.status = format!("Unlock {} to add {name}", t.name),
        Some((_, c)) => {
            let c = c.clone();
            ed.select_only(c.id);
            add_effect_to(ed, vec![c], id);
        }
    }
}

fn add_effect_to(ed: &mut Editor, clips: Vec<Clip>, id: &str) {
    let name = halos_effects::catalog::effect(id).map_or(id, |e| e.name);
    let mut edits = Vec::new();
    for mut c in clips {
        let Some(fx) = halos_agent::tools::new_effect(id, None) else { return };
        c.effects.push(fx);
        edits.push(Edit::ReplaceClip { clip: c });
    }
    let n = edits.len();
    if ed.edit(Edit::Batch(edits)) {
        ed.status = if id == halos_core::SHAPE_MORPH {
            format!("Added {name}: see the Effects tab (keyframe Amount for an animated morph)")
        } else {
            format!("Added {name} to {n} clip(s)")
        };
    }
}

pub fn transitions(ui: &mut egui::Ui, ed: &mut Editor) {
    ui.add_space(4.0);
    let q = search_box(ui, "transitions");
    ui.label(RichText::new("Drag one onto a + on the timeline, or click it to add it at the cut nearest the playhead.").size(11.0).color(theme::TEXT_DIM));
    ui.add_space(4.0);
    for s in halos_effects::catalog::TRANSITIONS.iter().filter(|s| q.is_empty() || s.name.to_lowercase().contains(&q)) {
        let label = format!("{}  {}", icon::INTERSECT_SQUARE, s.name);
        let resp = ui.add(egui::Button::new(RichText::new(&label).size(12.5)).frame(false).min_size(egui::vec2(ui.available_width(), 22.0)).sense(Sense::click_and_drag()));
        drag_out(&resp, TransitionDrag(s.id));
        drag_ghost(ui, &resp, s.id, label);
        if resp.on_hover_text(s.about).clicked() {
            ed.add_transition(s.id);
        }
    }
}
