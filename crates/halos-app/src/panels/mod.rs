pub mod anim_color;
pub mod anim_input;
pub mod anim_paint;
pub mod anim_tasks;
#[cfg(test)]
mod anim_tests;
#[cfg(test)]
mod audio_tests;
pub mod animation;
pub mod audio;
pub mod audio_act;
pub mod audio_desk;
pub mod audio_lanes;
pub mod audio_look;
pub mod audio_panels;
pub mod audio_side;
pub mod audio_voice;
pub mod audio_windows;
pub mod background;
pub mod browser;
pub mod brush_editor;
pub mod brush_list;
pub mod canvas;
pub mod cast;
#[cfg(test)]
mod cast_tests;
pub mod cast_pose;
pub mod compressor;
pub mod export_page;
pub mod flare;
pub mod graph;
pub mod image;
mod pen;
mod photo;
pub mod inspector;
pub mod look;
pub mod media;
pub mod monitor;
pub mod roto;
pub mod shortcuts;

use egui::RichText;

use crate::app::Workspace;
use crate::theme;

/// Shown for workspaces that later phases will fill in.
pub fn placeholder_workspace(ui: &mut egui::Ui, ws: Workspace) {
    let (phase, what) = match ws {
        Workspace::Converter => ("a later update", "Convert video, audio and image files between formats."),
        Workspace::Compressor => ("a later update", "Shrink video, audio and image files to a target size or quality."),
        _ => ("", ""),
    };
    ui.add_space(ui.available_height() * 0.38);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(ws.label()).size(26.0).strong());
        ui.label(RichText::new(format!("Coming in {phase}")).size(14.0).color(theme::TEXT_DIM));
        ui.add_space(8.0);
        ui.label(RichText::new(what).color(theme::TEXT_DIM));
    });
}

/// Small dim section heading.
pub fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(11.0).color(theme::TEXT_DIM).strong());
}
