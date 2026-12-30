//! Help → Keyboard Shortcuts: a separate window listing every shortcut, where each one
//! can be changed, reset or cleared. Changes are saved immediately.

use egui::{RichText, vec2};
use egui_phosphor::regular as icon;

use crate::keymap::{Action, Binding, Keymap};
use crate::theme;

#[derive(Default)]
pub struct ShortcutsWindow {
    pub open: bool,
    /// The action waiting for its new key combination.
    capturing: Option<Action>,
    search: String,
    /// Feedback about the last change (conflicts, save errors).
    notice: String,
}

impl ShortcutsWindow {
    pub fn show(&mut self, ctx: &egui::Context, keymap: &mut Keymap) {
        if !self.open {
            self.capturing = None;
            return;
        }
        let builder = egui::ViewportBuilder::default()
            .with_title("Keyboard Shortcuts — Halos Forge")
            .with_inner_size([600.0, 680.0])
            .with_min_inner_size([460.0, 360.0])
            .with_icon(theme::app_icon_cached());
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("halos_shortcuts"), builder, |ui, _class| {
            if ui.input(|i| i.viewport().close_requested()) {
                self.open = false;
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::symmetric(16, 12)))
                .show(ui, |ui| self.contents(ui, keymap));
        });
    }

    fn contents(&mut self, ui: &mut egui::Ui, keymap: &mut Keymap) {
        self.capture_keys(ui, keymap);

        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{}  Keyboard Shortcuts", icon::KEYBOARD)).size(18.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(format!("{}  Reset All", icon::ARROW_COUNTER_CLOCKWISE)).on_hover_text("Restore every shortcut to its default").clicked() {
                    keymap.reset_all();
                    self.capturing = None;
                    self.saved(keymap, "All shortcuts reset to defaults.".into());
                }
            });
        });
        ui.label(RichText::new("Click a shortcut, then press the new key combination. Esc cancels.").color(theme::TEXT_DIM));
        ui.add_space(6.0);
        ui.add(egui::TextEdit::singleline(&mut self.search).hint_text(format!("{}  Search actions or keys", icon::MAGNIFYING_GLASS)).desired_width(f32::INFINITY));
        ui.add_space(6.0);

        // Notice bar at the bottom, list fills the rest.
        egui::Panel::bottom("shortcuts_notice").frame(egui::Frame::new()).show(ui, |ui| {
            ui.add_space(6.0);
            let text = if self.notice.is_empty() { Keymap::path().map(|p| format!("Your shortcuts are stored in {}", p.display())).unwrap_or_default() } else { self.notice.clone() };
            ui.label(RichText::new(text).size(11.0).color(theme::TEXT_DIM));
        });
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.list(ui, keymap));
    }

    fn list(&mut self, ui: &mut egui::Ui, keymap: &mut Keymap) {
        let q = self.search.to_lowercase();
        let mut category = "";
        for &a in Action::ALL {
            let text = keymap.text(a);
            if !q.is_empty() && !a.label().to_lowercase().contains(&q) && !text.to_lowercase().contains(&q) {
                continue;
            }
            if a.category() != category {
                category = a.category();
                ui.add_space(8.0);
                ui.label(RichText::new(category.to_uppercase()).size(11.0).strong().color(theme::TEXT_DIM));
                ui.separator();
            }
            ui.horizontal(|ui| {
                ui.set_min_height(28.0);
                ui.label(a.label());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Clear and reset, then the shortcut itself (right-to-left order).
                    if ui.add_enabled(keymap.get(a).is_some(), egui::Button::new(icon::X).frame(false)).on_hover_text("Remove this shortcut").clicked() {
                        keymap.set(a, None);
                        self.saved(keymap, format!("Removed the shortcut for {}.", a.label()));
                    }
                    if ui.add_enabled(!keymap.is_default(a), egui::Button::new(icon::ARROW_COUNTER_CLOCKWISE).frame(false)).on_hover_text("Reset to default").clicked() {
                        let stolen = keymap.reset(a);
                        self.saved(keymap, conflict_msg(a, stolen));
                    }
                    let capturing = self.capturing == Some(a);
                    let (label, color) = if capturing {
                        ("Press keys…".to_string(), egui::Color32::WHITE)
                    } else if text.is_empty() {
                        ("—".to_string(), theme::TEXT_DIM)
                    } else {
                        (text, theme::TEXT)
                    };
                    let btn = egui::Button::new(RichText::new(label).monospace().color(color))
                        .min_size(vec2(170.0, 24.0))
                        .selected(capturing);
                    if ui.add(btn).on_hover_text("Click, then press a new key combination").clicked() {
                        self.capturing = if capturing { None } else { Some(a) };
                    }
                });
            });
        }
    }

    /// While waiting for a key, the next key press (with its modifiers) becomes the shortcut.
    fn capture_keys(&mut self, ui: &mut egui::Ui, keymap: &mut Keymap) {
        let Some(action) = self.capturing else { return };
        let pressed = ui.input_mut(|i| {
            let found = i.events.iter().find_map(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                _ => None,
            });
            // Don't let the same key also type into the search box or click a button.
            if found.is_some() {
                i.events.retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_)));
            }
            found
        });
        let Some((key, mods)) = pressed else { return };
        self.capturing = None;
        if key == egui::Key::Escape && mods.is_none() {
            self.notice = "Cancelled.".into();
            return;
        }
        let stolen = keymap.set(action, Some(Binding::from_event(key, mods)));
        self.saved(keymap, conflict_msg(action, stolen));
    }

    fn saved(&mut self, keymap: &Keymap, msg: String) {
        self.notice = match keymap.save() {
            Ok(_) => msg,
            Err(e) => format!("{msg}  (Couldn't save: {e})"),
        };
    }
}

fn conflict_msg(a: Action, stolen: Option<Action>) -> String {
    match stolen {
        Some(other) => format!("{} updated. That key was used by \"{}\", which now has no shortcut.", a.label(), other.label()),
        None => format!("{} updated.", a.label()),
    }
}
