//! The controls of an Optical Flare in the Effects tab: its look, the light, and the rest
//! folded away.

use egui::{DragValue, RichText};
use halos_core::{Effect, Frame};
use halos_effects::{
    catalog,
    flare::{self, LOOKS, STYLE, p},
};

use crate::panels::{inspector::row, look::key_buttons};
use crate::theme;

/// A number with its stopwatch and keyframe buttons.
fn number(ui: &mut egui::Ui, fx: &mut Effect, i: usize, rel: Frame) {
    let (Some(s), Some(v)) = (catalog::effect(flare::ID).and_then(|e| e.params.get(i)), fx.params.get_mut(i)) else { return };
    // Short enough for the column.
    let name = match i {
        p::STREAK_LENGTH => "Length",
        p::FLICKER_SPEED => "Speed",
        _ => s.name,
    };
    row(ui, name, |ui| {
        key_buttons(ui, v, rel);
        let mut now = v.at(rel as f32);
        let whole = matches!(i, p::RAY_COUNT | p::BLADES);
        let speed = if i == p::ROTATION { 1.0 } else { ((s.max - s.min) / 400.0).clamp(0.05, 1.0) };
        if ui.add(DragValue::new(&mut now).speed(speed).range(s.min..=s.max).fixed_decimals(if whole { 0 } else { 1 }).suffix(format!(" {}", s.unit))).changed() {
            v.set_at(rel, now);
        }
    });
}

pub fn controls(ui: &mut egui::Ui, fx: &mut Effect, rel: Frame) {
    if fx.params.len() < p::COUNT {
        return;
    }
    let now: Vec<f32> = fx.params.iter().map(|v| v.at(rel as f32)).collect();
    let look = flare::look_of(&now);
    row(ui, "Look", |ui| {
        egui::ComboBox::from_id_salt(("fx_flare_look", fx.id)).selected_text(look.map_or("Custom", |i| LOOKS[i].name)).show_ui(ui, |ui| {
            for (i, l) in LOOKS.iter().enumerate() {
                if ui.selectable_label(look == Some(i), l.name).clicked() {
                    STYLE.iter().zip(l.v).for_each(|(k, v)| fx.params[*k].set_at(rel, v));
                }
            }
        });
    });
    for i in [p::X, p::Y, p::BRIGHTNESS, p::SIZE] {
        number(ui, fx, i, rel);
    }
    let mut rgb = [0, 1, 2].map(|i| fx.params[p::COLOR + i].at(rel as f32).round().clamp(0.0, 255.0) as u8);
    row(ui, "Color", |ui| {
        if ui.color_edit_button_srgb(&mut rgb).changed() {
            (0..3).for_each(|i| fx.params[p::COLOR + i].set_at(rel, rgb[i] as f32));
        }
    });
    for (name, list) in [
        ("Parts", &[p::GLOW, p::RAYS, p::STREAK, p::HALO, p::GHOSTS][..]),
        ("More", &[p::ROTATION, p::RAY_COUNT, p::STREAK_LENGTH, p::BLADES, p::FRINGE, p::FLICKER, p::FLICKER_SPEED][..]),
    ] {
        egui::CollapsingHeader::new(RichText::new(name).color(theme::TEXT_DIM)).id_salt((name, fx.id)).show(ui, |ui| {
            list.iter().for_each(|i| number(ui, fx, *i, rel));
        });
    }
}
