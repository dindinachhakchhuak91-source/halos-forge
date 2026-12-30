//! What the kinds of sound, the effects and the quick fixes look like: their icons and the
//! waves. What they do is in `halos_core::sound_fx` and `halos_audio`.

use egui::{Color32, Mesh, Rect, pos2};
use egui_phosphor::regular as icon;
use halos_core::sound::{Kind, SoundTrack};
use halos_core::sound_fx::EFFECTS;

use crate::theme;

pub fn glyph(k: Kind) -> &'static str {
    match k {
        Kind::Voice => icon::MICROPHONE,
        Kind::Music => icon::MUSIC_NOTES,
        Kind::Ambience => icon::WIND,
        Kind::Effects => icon::LIGHTNING,
    }
}

pub fn track_glyph(t: &SoundTrack) -> &'static str {
    if t.group { icon::TREE_STRUCTURE } else { glyph(t.kind) }
}

pub fn color(rgb: [u8; 3]) -> Color32 {
    theme::track_shades(rgb).color
}

pub const FIX_GLYPHS: [&str; 4] = [icon::BROOM, icon::SPARKLE, icon::EQUALS, icon::ARROW_FAT_LINES_DOWN];

/// One for each of [`EFFECTS`].
pub const EFFECT_GLYPHS: [&str; EFFECTS.len()] = [
    icon::CHART_LINE, icon::ARROWS_IN_LINE_VERTICAL, icon::ARROW_LINE_UP, icon::DOOR, icon::STACK, icon::FUNNEL, icon::FLAME, icon::SLIDERS_HORIZONTAL, icon::PULSE, icon::ARROWS_OUT_LINE_VERTICAL, icon::LIGHTNING, icon::SPARKLE, icon::ARROWS_MERGE, icon::CHURCH, icon::REPEAT, icon::ARROWS_OUT_LINE_HORIZONTAL, icon::HEADPHONES, icon::HOUSE_LINE, icon::MAP_PIN, icon::USERS, icon::AIRPLANE_TAKEOFF, icon::WAVE_SINE, icon::VIBRATE, icon::ARROWS_LEFT_RIGHT, icon::WAVE_TRIANGLE, icon::WAVE_SQUARE, icon::USER_SOUND, icon::USERS_THREE, icon::PIANO_KEYS, icon::ROBOT, icon::MAGNET, icon::PHONE, icon::GRID_NINE, icon::BROOM, icon::PLUG, icon::HOUSE_LINE, icon::SNOWFLAKE, icon::CURSOR_CLICK, icon::WIND, icon::BANDAIDS, icon::EAR, icon::DROP, icon::ARROWS_SPLIT, icon::VINYL_RECORD, icon::CIRCLES_THREE, icon::PLUGS_CONNECTED,
];

/// A sound's wave over `r`: `peak` gives its loudest point (0 to 1), so many points from the left.
pub fn wave(p: &egui::Painter, r: Rect, color: Color32, peak: impl Fn(f32) -> f32) {
    wave_in(p, r, r, Color32::from_gray(18), color, peak);
}

/// The same, drawing only what is inside `seen`.
pub fn wave_in(p: &egui::Painter, r: Rect, seen: Rect, back: Color32, color: Color32, peak: impl Fn(f32) -> f32) {
    // Peaks behind, and the body of the sound brighter in front, in one mesh.
    let mut mesh = Mesh::default();
    let (peak_c, body_c) = (theme::mix(back, color, 0.62), theme::mix(color, Color32::WHITE, 0.18));
    let mut bar = |x: f32, h: f32, c: Color32| {
        let i = mesh.vertices.len() as u32;
        for (dx, y) in [(0.0, -h), (1.0, -h), (1.0, h), (0.0, h)] {
            mesh.colored_vertex(pos2(x + dx, r.center().y + y), c);
        }
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i, i + 2, i + 3);
    };
    let half = r.height() / 2.0;
    let mut x = r.left().max(seen.left()).floor();
    while x < r.right().min(seen.right()) {
        // Quiet parts are drawn a little taller, so a soft voice still shows.
        let v = peak(x - r.left()).clamp(0.0, 1.0).powf(0.72);
        bar(x, (v * half).max(0.5), peak_c);
        bar(x, (v * half * 0.52).max(0.5), body_c);
        x += 1.0;
    }
    p.add(egui::Shape::mesh(mesh));
}
