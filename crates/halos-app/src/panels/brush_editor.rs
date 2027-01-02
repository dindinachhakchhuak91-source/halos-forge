//! The brush editor: makes a brush of the user's own (New brush in the brush list) or
//! changes one (its pencil button). A brush starts from a built-in one, has its own
//! settings and can stamp a picture (its tip) along the line. A live sample stroke shows
//! it as it changes.

use std::sync::Arc;

use egui::{Align, Color32, CornerRadius, Layout, RichText, Sense, Stroke, vec2};
use halos_core::{BrushKind, BrushLibrary, BrushTip, CustomBrush};

use halos_core::paint::Pressure;

use super::brush_list::{Look, sample};
use crate::app::Editor;
use crate::theme;

/// Width of the dialog's contents.
const WIDTH: f32 = 360.0;

/// A brush being made or changed in the editor.
pub struct Draft {
    pub brush: CustomBrush,
    /// The name of the brush being changed (`None`: a new brush).
    replace: Option<String>,
    /// Why the last save or picture didn't work.
    error: Option<String>,
    /// Delete was pressed once: a second press deletes.
    confirm_delete: bool,
}

impl Draft {
    /// A new brush starting from `base`, with a name no brush has yet.
    pub fn new_brush(lib: &BrushLibrary, base: BrushKind) -> Draft {
        let base = if base.is_vector() { BrushKind::Ink } else { base };
        let name = lib.free_name(&format!("My {}", base.label()));
        Draft { brush: CustomBrush::from_base(&name, base), replace: None, error: None, confirm_delete: false }
    }

    /// Changes the user's brush `c`.
    pub fn edit(c: &CustomBrush) -> Draft {
        Draft { brush: c.clone(), replace: Some(c.name.clone()), error: None, confirm_delete: false }
    }

    pub fn is_new(&self) -> bool {
        self.replace.is_none()
    }

    /// Starts again from `base`'s settings, keeping the name and the tip.
    fn rebase(&mut self, base: BrushKind) {
        let mut b = CustomBrush::from_base(&self.brush.name, base);
        b.name = self.brush.name.clone();
        b.tip = self.brush.tip.take();
        b.follow = self.brush.follow;
        b.spin = self.brush.spin;
        self.brush = b;
    }

    /// Uses the picture at `path` as the tip.
    fn load_tip(&mut self, path: &std::path::Path) {
        match tip_from_file(path) {
            Ok(t) => {
                self.brush.tip = Some(Arc::new(t));
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }
}

/// A brush tip from a PNG file.
pub fn tip_from_file(path: &std::path::Path) -> Result<BrushTip, String> {
    let img = image::open(path).map_err(|e| format!("can't read {}: {e}", path.display()))?.to_rgba8();
    BrushTip::from_rgba(img.width(), img.height(), img.as_raw())
}

/// What the user chose in the editor this frame.
enum Outcome {
    Save,
    Delete,
    Cancel,
}

/// The editor, over everything, while `ed.brush_draft` is set. Saving puts the brush in
/// the library, saves it and picks it; deleting removes it.
pub fn show(ctx: &egui::Context, ed: &mut Editor) {
    let Some(draft) = ed.brush_draft.as_mut() else { return };
    let mut outcome = None;
    let modal = egui::Modal::new(egui::Id::unique("brush_editor"))
        .frame(egui::Frame::new().fill(theme::PANEL).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(10).inner_margin(18))
        .show(ctx, |ui| contents(ui, draft, &mut outcome));
    if modal.should_close() && outcome.is_none() {
        outcome = Some(Outcome::Cancel);
    }
    match outcome {
        None => {}
        Some(Outcome::Cancel) => ed.brush_draft = None,
        Some(Outcome::Save) => {
            let draft = ed.brush_draft.as_mut().expect("open");
            draft.brush.name = draft.brush.name.trim().to_string();
            match ed.brushes.put(draft.brush.clone(), draft.replace.as_deref()) {
                Err(e) => draft.error = Some(e),
                Ok(()) => {
                    let brush = draft.brush.clone();
                    ed.brush_draft = None;
                    ed.project.view.draw.use_custom(&brush);
                    ed.status = match ed.brushes.save() {
                        Ok(()) => format!("Saved brush \"{}\"", brush.name),
                        Err(e) => e,
                    };
                }
            }
        }
        Some(Outcome::Delete) => {
            let draft = ed.brush_draft.take().expect("open");
            let name = draft.replace.unwrap_or(draft.brush.name);
            ed.brushes.remove(&name);
            let draw = &mut ed.project.view.draw;
            if draw.custom.as_deref().is_some_and(|c| c.trim().eq_ignore_ascii_case(name.trim())) {
                let base = draw.brush;
                draw.use_brush(base);
            }
            ed.status = match ed.brushes.save() {
                Ok(()) => format!("Deleted brush \"{name}\""),
                Err(e) => e,
            };
        }
    }
}

fn contents(ui: &mut egui::Ui, d: &mut Draft, outcome: &mut Option<Outcome>) {
    ui.set_width(WIDTH);
    ui.spacing_mut().slider_width = 170.0;
    ui.label(RichText::new(if d.is_new() { "New brush" } else { "Edit brush" }).size(16.0).color(Color32::WHITE).strong());
    ui.add_space(10.0);

    // The sample stroke, on a dark card.
    let (r, _) = ui.allocate_exact_size(vec2(WIDTH, 64.0), Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, CornerRadius::same(8), theme::BG_DEEP);
    sample(ui, &p, r.shrink2(vec2(12.0, 6.0)), Look::Own(&d.brush), (Pressure::Own, None), Some("brush_editor"));
    ui.add_space(10.0);

    let (mut new_base, mut picked) = (None, None);
    let b = &mut d.brush;
    egui::Grid::new("brush_editor_grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
        ui.label("Name");
        let name = ui.add(egui::TextEdit::singleline(&mut b.name).desired_width(200.0).char_limit(40));
        if d.error.is_some() && name.changed() {
            d.error = None;
        }
        ui.end_row();

        ui.label("Starts from");
        let mut base = b.base;
        egui::ComboBox::from_id_salt("brush_editor_base").selected_text(base.label()).width(200.0).show_ui(ui, |ui| {
            for k in BrushKind::ALL.into_iter().filter(|k| !k.is_vector()) {
                ui.selectable_value(&mut base, k, k.label());
            }
        });
        ui.end_row();
        if base != b.base {
            new_base = Some(base);
        }

        ui.label("Tip");
        ui.horizontal(|ui| {
            let has = b.tip.is_some();
            if ui.button(if has { "Change picture…" } else { "Picture…" }).on_hover_text("Stamp a picture along the line: a dark mark on white, or a PNG with transparency").clicked()
                && let Some(path) = rfd::FileDialog::new().add_filter("Picture", &["png"]).pick_file()
            {
                picked = Some(path);
            }
            if has && ui.button("Round").on_hover_text("Back to a round tip").clicked() {
                b.tip = None;
            }
        });
        ui.end_row();

        if b.tip.is_some() {
            ui.label("");
            ui.checkbox(&mut b.follow, "Turn with the stroke");
            ui.end_row();
            ui.label("Spin");
            percent(ui, &mut b.spin).on_hover_text("Random turn of each stamp");
            ui.end_row();
        } else {
            ui.label("Hardness");
            percent(ui, &mut b.hardness).on_hover_text("Soft or hard edge");
            ui.end_row();
        }

        ui.label("Min size");
        percent(ui, &mut b.min_size).on_hover_text("Size with a light touch");
        ui.end_row();
        ui.label("Opacity");
        ui.vertical(|ui| {
            percent(ui, &mut b.opacity.0).on_hover_text("Opacity with a light touch");
            percent(ui, &mut b.opacity.1).on_hover_text("Opacity pressing hard");
        });
        ui.end_row();
        ui.label("Spacing");
        let mut spacing = b.spacing * 100.0;
        if ui.add(egui::Slider::new(&mut spacing, 2.0..=300.0).logarithmic(true).suffix("%").fixed_decimals(0)).on_hover_text("Gap between stamps, of the brush size").changed() {
            b.spacing = (spacing / 100.0).clamp(0.02, 3.0);
        }
        ui.end_row();
        ui.label("Scatter");
        percent(ui, &mut b.scatter).on_hover_text("How far stamps wander off the line");
        ui.end_row();
        ui.label("Grain");
        percent(ui, &mut b.grain).on_hover_text("Paper texture showing through");
        ui.end_row();
        ui.label("");
        ui.checkbox(&mut b.build, "Builds up").on_hover_text("Going over the line darkens it, like a pencil");
        ui.end_row();
    });
    if let Some(base) = new_base {
        d.rebase(base);
    }
    if let Some(path) = picked {
        d.load_tip(&path);
    }

    if let Some(e) = &d.error {
        ui.add_space(6.0);
        ui.label(RichText::new(e).color(Color32::from_rgb(240, 110, 110)).size(12.0));
    }
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        if !d.is_new() {
            let text = if d.confirm_delete { "Delete it?" } else { "Delete" };
            if ui.button(RichText::new(text).color(Color32::from_rgb(240, 110, 110))).clicked() {
                if d.confirm_delete {
                    *outcome = Some(Outcome::Delete);
                }
                d.confirm_delete = true;
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let save = egui::Button::new(RichText::new(if d.is_new() { "Create" } else { "Save" }).color(Color32::WHITE)).fill(theme::ACCENT);
            if ui.add(save).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                *outcome = Some(Outcome::Save);
            }
            if ui.button("Cancel").clicked() {
                *outcome = Some(Outcome::Cancel);
            }
        });
    });
}

/// A 0..1 value as a 0-100% slider.
fn percent(ui: &mut egui::Ui, v: &mut f32) -> egui::Response {
    let mut pct = *v * 100.0;
    let resp = ui.add(egui::Slider::new(&mut pct, 0.0..=100.0).suffix("%").fixed_decimals(0));
    if resp.changed() {
        *v = (pct / 100.0).clamp(0.0, 1.0);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_brush_gets_a_free_name_and_keeps_its_tip_when_rebased() {
        let mut lib = BrushLibrary::default();
        let d = Draft::new_brush(&lib, BrushKind::Pencil);
        assert_eq!(d.brush.base, BrushKind::Pencil);
        lib.put(d.brush.clone(), None).unwrap();
        let mut d2 = Draft::new_brush(&lib, BrushKind::Pencil);
        assert_ne!(d2.brush.name, d.brush.name, "names don't clash");
        assert_eq!(Draft::new_brush(&lib, BrushKind::VectorPen).brush.base, BrushKind::Ink, "the vector pen can't be a base");

        let tip = BrushTip { size: 2, alpha: vec![255; 4] };
        d2.brush.tip = Some(Arc::new(tip));
        let name = d2.brush.name.clone();
        d2.rebase(BrushKind::Charcoal);
        assert_eq!((d2.brush.base, d2.brush.name.as_str()), (BrushKind::Charcoal, name.as_str()));
        assert!(d2.brush.tip.is_some());
        assert!(d2.brush.problem().is_none());
    }

    /// Runs one frame of the editor over a 1600×900 window, with `events`.
    fn frame(ctx: &egui::Context, ed: &mut Editor, events: Vec<egui::Event>) {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1600.0, 900.0))), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| show(ui.ctx(), ed));
        out.textures_delta.clear();
    }

    fn key(k: egui::Key) -> egui::Event {
        egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    #[test]
    fn the_editor_draws_saves_and_picks_the_brush_and_esc_cancels() {
        let ctx = egui::Context::default();
        let mut ed = Editor::new(halos_core::Project::new("Brushes"));
        ed.brush_draft = Some(Draft::new_brush(&ed.brushes, BrushKind::Charcoal));
        for _ in 0..3 {
            frame(&ctx, &mut ed, vec![]);
        }
        assert!(ed.brush_draft.is_some(), "stays open until a choice");
        frame(&ctx, &mut ed, vec![key(egui::Key::Enter)]);
        assert!(ed.brush_draft.is_none(), "Enter saves");
        assert_eq!(ed.brushes.custom.len(), 1);
        let name = ed.brushes.custom[0].name.clone();
        assert_eq!((name.as_str(), ed.brushes.custom[0].base), ("My Charcoal", BrushKind::Charcoal));
        assert_eq!(ed.project.view.draw.custom.as_deref(), Some(name.as_str()), "and picks it");

        // Editing one with a tip picture draws its tip settings; Esc leaves it as it was.
        let mut c = ed.brushes.custom[0].clone();
        c.tip = Some(Arc::new(BrushTip { size: 2, alpha: vec![255; 4] }));
        ed.brushes.put(c.clone(), Some(&name)).unwrap();
        ed.brush_draft = Some(Draft::edit(&c));
        ed.brush_draft.as_mut().unwrap().brush.scatter = 0.9;
        frame(&ctx, &mut ed, vec![]);
        frame(&ctx, &mut ed, vec![key(egui::Key::Escape)]);
        assert!(ed.brush_draft.is_none(), "Esc closes");
        assert_eq!(ed.brushes.custom[0], c, "nothing changed");
    }
}

