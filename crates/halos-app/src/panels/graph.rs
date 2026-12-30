//! The Graph tab: for one animated property of the selected clip, the curve the value
//! follows on the stretch the playhead is in (from the keyframe before it to the one
//! after; time across, progress up). Each stretch has its own curve: drag its handles
//! to shape it, right-click the line to add an anchor (right-click an anchor to delete
//! it), or pick a preset. Before the first and after the last keyframe
//! the value holds.

use egui::{Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use egui_phosphor::regular as icon;
use halos_core::{Clip, Ease, Edit, Frame, Id};

use crate::app::Editor;
use crate::theme;

const TRANSFORM: [&str; 5] = ["Position X", "Position Y", "Scale", "Rotation", "Opacity"];
/// Progress shown from `Y_LO` to `Y_HI`, so overshooting curves stay visible.
const Y_LO: f32 = -0.25;
const Y_HI: f32 = 1.25;

#[derive(Clone, Copy, PartialEq)]
enum Prop {
    Transform(usize),
    Mask(Id),
    /// Effect index, param index.
    Effect(usize, usize),
}

/// "Shape Morph · Amount"
fn effect_param_name(c: &Clip, e: usize, p: usize) -> String {
    let kind = &c.effects[e].kind;
    match halos_effects::catalog::effect(kind) {
        Some(spec) => format!("{} \u{b7} {}", spec.name, spec.params.get(p).map_or("?", |x| x.name)),
        None => format!("{kind} \u{b7} {p}"),
    }
}

/// Animated properties of a clip: (name, property).
fn props(c: &Clip) -> Vec<(String, Prop)> {
    let t = &c.transform;
    let mut v: Vec<(String, Prop)> = [&t.pos_x, &t.pos_y, &t.scale, &t.rotation, &t.opacity]
        .iter()
        .enumerate()
        .filter(|(_, p)| p.is_animated())
        .map(|(i, _)| (TRANSFORM[i].to_string(), Prop::Transform(i)))
        .collect();
    v.extend(c.masks.iter().filter(|m| m.path.is_animated()).map(|m| (format!("{} path", m.name), Prop::Mask(m.id))));
    for (e, fx) in c.effects.iter().enumerate() {
        v.extend(fx.params.iter().enumerate().filter(|(_, p)| p.is_animated()).map(|(p, _)| (effect_param_name(c, e, p), Prop::Effect(e, p))));
    }
    v
}

/// The property's keyframes: (time, value shown, curve to the next one).
fn keys(c: &Clip, prop: Prop) -> Vec<(Frame, Option<f32>, Ease)> {
    match prop {
        Prop::Transform(i) => {
            let t = &c.transform;
            [&t.pos_x, &t.pos_y, &t.scale, &t.rotation, &t.opacity][i].keys.iter().map(|k| (k.at, Some(k.value), k.ease)).collect()
        }
        Prop::Mask(id) => c.masks.iter().find(|m| m.id == id).map(|m| m.path.keys.iter().map(|k| (k.at, None, k.ease)).collect()).unwrap_or_default(),
        Prop::Effect(e, p) => c.effects.get(e).and_then(|fx| fx.params.get(p)).map(|p| p.keys.iter().map(|k| (k.at, Some(k.value), k.ease)).collect()).unwrap_or_default(),
    }
}

fn set_ease(c: &mut Clip, prop: Prop, i: usize, ease: Ease) {
    match prop {
        Prop::Transform(p) => {
            let t = &mut c.transform;
            if let Some(k) = [&mut t.pos_x, &mut t.pos_y, &mut t.scale, &mut t.rotation, &mut t.opacity][p].keys.get_mut(i) {
                k.ease = ease;
            }
        }
        Prop::Mask(id) => {
            if let Some(k) = c.masks.iter_mut().find(|m| m.id == id).and_then(|m| m.path.keys.get_mut(i)) {
                k.ease = ease;
            }
        }
        Prop::Effect(e, p) => {
            if let Some(k) = c.effects.get_mut(e).and_then(|fx| fx.params.get_mut(p)).and_then(|p| p.keys.get_mut(i)) {
                k.ease = ease;
            }
        }
    }
}

/// The stretch the playhead is in: `Some(i)` between keyframe i and i+1, `None` before
/// the first or after the last (where the value holds).
fn stretch_at(ks: &[(Frame, Option<f32>, Ease)], rel: Frame) -> Result<usize, bool> {
    match ks.iter().rposition(|k| k.0 <= rel) {
        None => Err(true),
        Some(i) if i + 1 < ks.len() => Ok(i),
        Some(_) => Err(false),
    }
}

/// The Graph tab.
pub fn ui(ui: &mut egui::Ui, ed: &mut Editor) {
    let Some((_, clip)) = ed.single_selected().and_then(|id| ed.seq().find_clip(id)) else {
        ui.label(RichText::new("Select a clip").color(theme::TEXT_DIM));
        return;
    };
    let clip = clip.clone();
    let list = props(&clip);
    if list.is_empty() {
        ui.label(RichText::new(format!("No keyframes yet. Add one with {} in the Timeline bar.", icon::PLUS_CIRCLE)).color(theme::TEXT_DIM));
        return;
    }
    // Which property: remembered; a picked mask shows its path.
    let pick_id = egui::Id::unique("graph_prop");
    let mut pick = ui.data(|d| d.get_temp::<usize>(pick_id)).unwrap_or(0).min(list.len() - 1);
    if let Some((_, m)) = ed.picked_mask()
        && let Some(i) = list.iter().position(|(_, p)| *p == Prop::Mask(m))
    {
        pick = i;
    }
    egui::ComboBox::from_id_salt("graph_prop_pick").selected_text(&list[pick].0).width(ui.available_width().min(220.0)).show_ui(ui, |ui| {
        for (i, (name, _)) in list.iter().enumerate() {
            ui.selectable_value(&mut pick, i, name);
        }
    });
    ui.data_mut(|d| d.insert_temp(pick_id, pick));
    let prop = list[pick].1;
    let ks = keys(&clip, prop);
    let rel = ed.playhead_frame() - clip.start;
    ui.add_space(6.0);

    let i = match stretch_at(&ks, rel) {
        Ok(i) => i,
        Err(before) => {
            let (title, sub) = if before { ("Before K1".to_string(), "The value holds until the first keyframe.") } else { (format!("After K{}", ks.len()), "The value holds after the last keyframe.") };
            ui.label(RichText::new(title).strong());
            ui.label(RichText::new(sub).color(theme::TEXT_DIM));
            graph(ui, None, egui::Id::unique("graph_hold"));
            return;
        }
    };
    let ((a, va, ease), (b, vb, _)) = (ks[i], ks[i + 1]);
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("K{} \u{2192} K{}", i + 1, i + 2)).strong());
        let values = match (va, vb) {
            (Some(x), Some(y)) => format!("{x:.1} \u{2192} {y:.1}  \u{b7}  {} frames", b - a),
            _ => format!("{} frames", b - a),
        };
        ui.label(RichText::new(values).color(theme::TEXT_DIM));
    });
    let id = egui::Id::unique(("graph_seg", clip.id, pick, i));
    let mut new_ease = graph(ui, Some(ease), id);
    // Presets.
    let shown = new_ease.unwrap_or(ease);
    let presets = Ease::presets();
    let name = presets.iter().find(|(_, pe)| *pe == shown).map_or("Custom", |(n, _)| n);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label("Curve");
        egui::ComboBox::from_id_salt(id.with("preset")).selected_text(name).show_ui(ui, |ui| {
            for (n, pe) in presets {
                if ui.selectable_label(shown == pe, n).clicked() {
                    new_ease = Some(pe);
                }
            }
        });
    });
    if let Some(e) = new_ease
        && e != ease
    {
        let mut c = clip.clone();
        set_ease(&mut c, prop, i, e);
        // One undo step per handle drag.
        ed.edit_merging(Edit::ReplaceClip { clip: c }, Some(id.value()));
    }
}

/// Draws a stretch's curve filling the panel's width; `None` is a hold (flat line).
/// Returns the curve after dragging its handles.
fn graph(ui: &mut egui::Ui, ease: Option<Ease>, id: egui::Id) -> Option<Ease> {
    let w = ui.available_width().max(80.0);
    let h = (w * 0.75).min(ui.available_height() - 40.0).max(80.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let rect = rect.shrink2(vec2(8.0, 8.0));
    let p = ui.painter_at(rect.expand(8.0));
    p.rect_filled(rect.expand(8.0), CornerRadius::same(4), theme::BG_DEEP);
    let to_screen = |x: f32, y: f32| pos2(rect.left() + x * rect.width(), rect.bottom() - (y - Y_LO) / (Y_HI - Y_LO) * rect.height());
    let to_curve = |q: Pos2| [(q.x - rect.left()) / rect.width(), Y_LO + (rect.bottom() - q.y) / rect.height() * (Y_HI - Y_LO)];
    // Grid: quarters across, 0 and 1 progress lines.
    for k in 1..4 {
        let x = k as f32 / 4.0;
        p.line_segment([to_screen(x, Y_LO), to_screen(x, Y_HI)], Stroke::new(1.0, theme::BORDER.gamma_multiply(0.5)));
    }
    for y in [0.0, 1.0] {
        p.line_segment([to_screen(0.0, y), to_screen(1.0, y)], Stroke::new(1.0, theme::BORDER));
    }
    let Some(e) = ease else {
        p.line_segment([to_screen(0.0, 0.5), to_screen(1.0, 0.5)], Stroke::new(2.0, theme::TEXT_DIM));
        return None;
    };
    let mut changed = None;
    if e == Ease::Hold {
        let pts = vec![to_screen(0.0, 0.0), to_screen(1.0, 0.0), to_screen(1.0, 1.0)];
        p.add(egui::Shape::line(pts, Stroke::new(2.0, theme::ACCENT)));
    } else {
        let mut cv = e.curve();
        // Right-click on the line adds an anchor there (before the handles and
        // anchors, so those stay on top).
        let bg = ui.interact(rect.expand(8.0), id.with("bg"), Sense::click());
        if bg.secondary_clicked()
            && let Some(ptr) = bg.interact_pointer_pos()
        {
            let u = to_curve(ptr)[0].clamp(0.0, 1.0);
            if to_screen(u, cv.apply(u)).distance(ptr) < 12.0 && cv.insert(u).is_some() {
                changed = Some(cv);
            }
        }
        let nodes = cv.nodes();
        // Handles: two per stretch, each tied to the node at its end of the stretch.
        for i in 0..nodes.len() - 1 {
            let (a, b) = (nodes[i], nodes[i + 1]);
            for j in 0..2 {
                let h = &mut cv.handles[i];
                let pos = to_screen(h[j * 2], h[j * 2 + 1]);
                let r = ui.interact(Rect::from_center_size(pos, vec2(14.0, 14.0)), id.with(("h", i, j)), Sense::drag());
                if r.dragged()
                    && let Some(ptr) = r.interact_pointer_pos()
                {
                    let [x, y] = to_curve(ptr);
                    h[j * 2] = x.clamp(a[0], b[0]);
                    h[j * 2 + 1] = y.clamp(Y_LO, Y_HI);
                    changed = Some(cv);
                }
                if r.hovered() || r.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                }
            }
        }
        // Anchors: drag to move (their handles come along), right-click to delete.
        let mut delete = None;
        for k in 0..cv.n as usize {
            let q = cv.points[k];
            let r = ui.interact(Rect::from_center_size(to_screen(q[0], q[1]), vec2(14.0, 14.0)), id.with(("a", k)), Sense::click_and_drag());
            if r.dragged()
                && let Some(ptr) = r.interact_pointer_pos()
            {
                let [x, y] = to_curve(ptr);
                let nodes = cv.nodes();
                let x = x.clamp(nodes[k][0] + 0.01, nodes[k + 2][0] - 0.01);
                let y = y.clamp(Y_LO, Y_HI);
                let (dx, dy) = (x - q[0], y - q[1]);
                cv.points[k] = [x, y];
                cv.handles[k][2] += dx;
                cv.handles[k][3] += dy;
                cv.handles[k + 1][0] += dx;
                cv.handles[k + 1][1] += dy;
                changed = Some(cv);
            }
            if r.hovered() || r.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
            }
            egui::Popup::context_menu(&r).show(|ui| {
                if ui.button(format!("{}  Delete point", icon::TRASH)).clicked() {
                    delete = Some(k);
                }
            });
        }
        if let Some(k) = delete {
            cv.remove(k);
            changed = Some(cv);
        }

        // Draw: handle lines, the curve, ends, anchors, handles.
        let nodes = cv.nodes();
        for i in 0..nodes.len() - 1 {
            let h = cv.handles[i];
            for (anchor, hx, hy) in [(nodes[i], h[0], h[1]), (nodes[i + 1], h[2], h[3])] {
                p.line_segment([to_screen(anchor[0], anchor[1]), to_screen(hx, hy)], Stroke::new(1.0, Color32::from_white_alpha(120)));
            }
        }
        let pts: Vec<Pos2> = (0..=128).map(|i| i as f32 / 128.0).map(|u| to_screen(u, cv.apply(u))).collect();
        p.add(egui::Shape::line(pts, Stroke::new(2.0, theme::ACCENT)));
        for c in [to_screen(0.0, 0.0), to_screen(1.0, 1.0)] {
            p.circle_filled(c, 3.5, theme::ACCENT);
        }
        for q in &cv.points[..cv.n as usize] {
            let c = to_screen(q[0], q[1]);
            p.rect_filled(Rect::from_center_size(c, vec2(9.0, 9.0)), CornerRadius::same(1), theme::ACCENT);
            p.rect_stroke(Rect::from_center_size(c, vec2(9.0, 9.0)), CornerRadius::same(1), Stroke::new(1.0, Color32::WHITE), StrokeKind::Outside);
        }
        for h in &cv.handles[..nodes.len() - 1] {
            for c in [to_screen(h[0], h[1]), to_screen(h[2], h[3])] {
                p.circle_filled(c, 5.0, Color32::WHITE);
                p.circle_stroke(c, 5.0, Stroke::new(1.0, theme::ACCENT));
            }
        }
    }
    p.rect_stroke(rect.expand(8.0), CornerRadius::same(4), Stroke::new(1.0, theme::BORDER), StrokeKind::Inside);
    changed.map(|c| c.to_ease())
}

#[cfg(test)]
mod tests {
    use super::*;
    use halos_core::{ClipSource, Project, ShapeKind, ShapeStyle};

    #[test]
    fn keyframe_buttons_add_and_remove_at_the_playhead() {
        let mut ed = Editor::new(Project::new("T"));
        let clip = Clip::new("s", ClipSource::Shape { kind: ShapeKind::Rectangle, style: ShapeStyle::default() }, 0, 60);
        let id = clip.id;
        assert!(crate::panels::canvas::add_layer_clip(&mut ed, clip));
        ed.select_only(id);
        assert_eq!(ed.key_at_playhead(), Some(false));
        // First key: every transform property starts animating.
        ed.add_keyframe();
        assert_eq!(ed.key_at_playhead(), Some(true));
        let c = ed.seq().find_clip(id).unwrap().1.clone();
        assert_eq!(props(&c).len(), 5);
        // A second key further on makes a stretch with its own curve.
        ed.playhead = 30.0;
        ed.add_keyframe();
        let c = ed.seq().find_clip(id).unwrap().1.clone();
        assert_eq!(keys(&c, Prop::Transform(2)).len(), 2);
        let mut c2 = c.clone();
        set_ease(&mut c2, Prop::Transform(2), 0, Ease::EASE_OUT);
        assert_eq!(c2.transform.scale.keys[0].ease, Ease::EASE_OUT);
        assert_eq!(c2.transform.pos_x.keys[0].ease, c.transform.pos_x.keys[0].ease, "only that property's stretch changes");
        ed.remove_keyframe();
        assert_eq!(ed.key_at_playhead(), Some(false));
        assert_eq!(keys(ed.seq().find_clip(id).unwrap().1, Prop::Transform(2)).len(), 1);
        let ks = keys(ed.seq().find_clip(id).unwrap().1, Prop::Transform(2));
        assert_eq!(stretch_at(&ks, 0), Err(false), "one key: only the hold after it");
        let two = [(10, None, Ease::Linear), (20, None, Ease::Linear), (30, None, Ease::Linear)];
        assert_eq!(stretch_at(&two, 5), Err(true));
        assert_eq!(stretch_at(&two, 10), Ok(0));
        assert_eq!(stretch_at(&two, 25), Ok(1));
        assert_eq!(stretch_at(&two, 30), Err(false));
        // Playhead off the clip: nothing to key.
        ed.playhead = 200.0;
        assert_eq!(ed.key_at_playhead(), None);
    }
}
