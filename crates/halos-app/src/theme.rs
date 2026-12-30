//! Colors, fonts and egui style: neutral dark grays, warm white for what is on, and the
//! logo's red for the few things that must stand out.

use egui::{Color32, CornerRadius, Stroke, Visuals, vec2};

/// Behind everything: the bars, the gaps between panels, around the picture. All the grays
/// are neutral, so they don't change how the colors of a picture look.
pub const BG_DEEP: Color32 = Color32::from_rgb(15, 15, 15);
pub const BG: Color32 = Color32::from_rgb(15, 15, 15);
pub const PANEL: Color32 = Color32::from_rgb(29, 29, 29);
/// Behind the tabs of a panel, so the open one stands out and joins its card.
pub const TABS: Color32 = Color32::from_rgb(20, 20, 20);
pub const WIDGET: Color32 = Color32::from_rgb(45, 45, 45);
pub const WIDGET_HOVER: Color32 = Color32::from_rgb(60, 60, 60);
pub const BORDER: Color32 = Color32::from_rgb(48, 48, 48);
pub const TEXT: Color32 = Color32::from_rgb(226, 224, 220);
pub const TEXT_DIM: Color32 = Color32::from_rgb(150, 148, 144);

/// The logo's red, for the few things to find at a glance: the playhead, the main button,
/// keyframes, handles on the picture. White reads on it.
pub const ACCENT: Color32 = Color32::from_rgb(222, 48, 42);
/// The same red for small text and icons on a panel.
pub const ACCENT_TEXT: Color32 = Color32::from_rgb(243, 102, 92);
/// A picked row, page or item: a raised gray, with white text.
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(72, 71, 69);
/// A tool or switch that is on: warm white, with [`ON_INK`] on it.
pub const ON: Color32 = Color32::from_rgb(238, 234, 226);
pub const ON_INK: Color32 = Color32::from_rgb(20, 20, 20);
/// Levels that are fine, and what to look at.
pub const GOOD: Color32 = Color32::from_rgb(98, 176, 112);
pub const CARE: Color32 = Color32::from_rgb(222, 184, 84);

/// Colors offered in a track's "Track Color" menu.
pub const TRACK_COLORS: [(&str, [u8; 3]); 12] = [
    ("Blue", [59, 130, 246]),
    ("Sky", [14, 165, 233]),
    ("Cyan", [6, 182, 212]),
    ("Teal", [20, 184, 166]),
    ("Green", [34, 197, 94]),
    ("Lime", [132, 204, 22]),
    ("Yellow", [234, 179, 8]),
    ("Orange", [249, 115, 22]),
    ("Red", [239, 68, 68]),
    ("Pink", [236, 72, 153]),
    ("Purple", [139, 92, 246]),
    ("Gray", [113, 113, 122]),
];

pub fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// `a` blended towards `b` by `t` (0 = a, 1 = b). Opaque result.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// Shades of a track color used on the timeline.
pub struct TrackShades {
    /// Track color itself: header strip, clip outlines.
    pub color: Color32,
    pub header: Color32,
    pub lane: Color32,
    pub clip: Color32,
    /// Title clips: a lighter clip shade so they stand out from footage.
    pub title_clip: Color32,
    pub audio_clip: Color32,
    pub wave: Color32,
}

pub fn track_shades(c: [u8; 3]) -> TrackShades {
    // A little quieter than picked, so a full timeline doesn't shout over the picture.
    let gray = (c[0] as f32 * 0.3 + c[1] as f32 * 0.59 + c[2] as f32 * 0.11) as u8;
    let color = mix(rgb(c), Color32::from_gray(gray), 0.22);
    let black = Color32::from_gray(12);
    TrackShades {
        color,
        header: mix(PANEL, color, 0.08),
        lane: mix(Color32::from_gray(21), color, 0.02),
        // Dark enough for white clip names to stay readable on any palette color.
        clip: mix(black, color, 0.5),
        title_clip: mix(black, color, 0.62),
        audio_clip: mix(black, color, 0.38),
        wave: mix(color, Color32::WHITE, 0.25),
    }
}

pub fn apply(ctx: &egui::Context) {
    let mut v = Visuals::dark();
    v.override_text_color = Some(TEXT);
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.window_stroke = Stroke::new(1.0, BORDER);
    v.extreme_bg_color = BG_DEEP;
    v.faint_bg_color = BG;
    v.selection.bg_fill = ACCENT_SOFT;
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    v.hyperlink_color = ACCENT_TEXT;
    v.text_cursor.stroke = Stroke::new(1.5, ON);
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.42 };
    let shade = |blur, y, a| egui::Shadow { offset: [0, y], blur, spread: 0, color: Color32::from_black_alpha(a) };
    v.window_shadow = shade(32, 12, 150);
    v.popup_shadow = shade(20, 8, 130);

    let r = CornerRadius::same(6);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    for (w, fill) in [
        (&mut v.widgets.noninteractive, PANEL),
        (&mut v.widgets.inactive, WIDGET),
        (&mut v.widgets.hovered, WIDGET_HOVER),
        (&mut v.widgets.active, ACCENT_SOFT),
        (&mut v.widgets.open, WIDGET_HOVER),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.corner_radius = r;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.hovered.bg_stroke = Stroke::NONE;
    v.widgets.active.bg_stroke = Stroke::NONE;
    // Slider handles, checkmarks, arrows.
    v.widgets.inactive.fg_stroke = Stroke::new(1.5, ON);
    for w in [&mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.fg_stroke = Stroke::new(1.5, Color32::WHITE);
        w.expansion = 0.0;
    }
    ctx.set_visuals(v);

    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(6.0, 5.0);
        s.spacing.button_padding = vec2(9.0, 4.0);
        s.spacing.interact_size.y = 24.0;
        s.spacing.menu_margin = egui::Margin::same(7);
    });
}

/// A stable pseudo-random hue for placeholder thumbnails, derived from a name.
pub fn hue_of(name: &str) -> f32 {
    let mut h: u32 = 2166136261;
    for b in name.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    (h % 360) as f32 / 360.0
}

pub fn hsv(h: f32, s: f32, v: f32) -> Color32 {
    egui::ecolor::Hsva::new(h, s, v, 1.0).into()
}

/// Fonts titles draw with, loaded the first time a title uses them (fonts are large,
/// so only the faces in use are kept).
struct TitleFonts {
    defs: egui::FontDefinitions,
    /// Loaded faces: their family name and the pass from which they can be drawn.
    loaded: std::collections::HashMap<std::path::PathBuf, (String, u64)>,
    /// Files that could not be read.
    broken: std::collections::HashSet<std::path::PathBuf>,
}

/// The fonts `ctx` has (each egui context has its own).
fn title_fonts(ctx: &egui::Context) -> std::sync::Arc<std::sync::Mutex<Option<TitleFonts>>> {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<std::sync::Arc<std::sync::Mutex<Option<TitleFonts>>>>(egui::Id::unique("title_fonts")).clone())
}

/// Font family for a title's text: `font` (a family name or font file) in the weight and
/// slant asked for, or the nearest face it has. The first time a face is asked for it is
/// loaded, and this frame draws it in the UI font instead ([`fonts_settled`] says when
/// every face asked for is ready).
pub fn title_family(ctx: &egui::Context, font: &str, bold: bool, italic: bool) -> egui::FontFamily {
    use halos_core::fonts::face_file;
    let Some(path) = face_file(font, bold, italic).or_else(|| face_file("Segoe UI", bold, italic)) else {
        return egui::FontFamily::Proportional;
    };
    let fonts = title_fonts(ctx);
    let mut guard = fonts.lock().unwrap_or_else(|e| e.into_inner());
    let Some(tf) = guard.as_mut() else { return egui::FontFamily::Proportional };
    let pass = ctx.cumulative_pass_nr();
    if let Some((name, from)) = tf.loaded.get(&path) {
        return if pass >= *from { egui::FontFamily::Name(name.as_str().into()) } else { egui::FontFamily::Proportional };
    }
    if tf.broken.contains(&path) {
        return egui::FontFamily::Proportional;
    }
    let Ok(bytes) = std::fs::read(&path) else {
        tf.broken.insert(path);
        return egui::FontFamily::Proportional;
    };
    let name = format!("title:{}", path.display());
    tf.defs.font_data.insert(name.clone(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
    // Glyphs the font lacks (icons, other scripts) come from the UI fonts.
    let mut family = vec![name.clone()];
    family.extend(tf.defs.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default());
    tf.defs.families.insert(egui::FontFamily::Name(name.as_str().into()), family);
    // New fonts take effect from the next pass.
    ctx.set_fonts(tf.defs.clone());
    tf.loaded.insert(path, (name, pass + 1));
    ctx.request_repaint();
    egui::FontFamily::Proportional
}

/// False while a title font asked for is still being installed: pictures drawn now
/// would show the wrong font.
pub fn fonts_settled(ctx: &egui::Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    let fonts = title_fonts(ctx);
    let guard = fonts.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_ref().is_none_or(|tf| tf.loaded.values().all(|(_, from)| pass >= *from))
}

/// Registers the Phosphor icon font as a fallback so icon codepoints render in any text.
/// Title fonts are added as they are used ([`title_family`]).
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    // The system's own interface font, where there is one: heavier and clearer at small
    // sizes than egui's.
    if let Some(bytes) = std::env::var_os("WINDIR").and_then(|w| std::fs::read(std::path::Path::new(&w).join("Fonts").join("segoeui.ttf")).ok()) {
        fonts.font_data.insert("ui".into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
        fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "ui".into());
        // Its lines are taller: icons go up a little to stay in the middle of them.
        if let Some(d) = fonts.font_data.get_mut("phosphor") {
            std::sync::Arc::make_mut(d).tweak.y_offset_factor = -0.05;
        }
    }
    ctx.set_fonts(fonts.clone());
    *title_fonts(ctx).lock().unwrap_or_else(|e| e.into_inner()) = Some(TitleFonts { defs: fonts, loaded: Default::default(), broken: Default::default() });
}

const LOGO_PNG: &[u8] = include_bytes!("../assets/logo.png");

fn decoded_logo() -> image::RgbaImage {
    image::load_from_memory(LOGO_PNG).expect("valid embedded logo PNG").to_rgba8()
}

/// Draws the app brand mark at `height` (`size`) in the menu bar, keeping the embedded logo's proportions.
pub fn logo(ui: &mut egui::Ui, size: f32) {
    let tex = logo_texture_cached(ui.ctx());
    let [w, h] = tex.resolution();
    let width = (size * w as f32 / h.max(1) as f32).round();
    let (rect, _) = ui.allocate_exact_size(vec2(width, size), egui::Sense::hover());
    ui.painter().image(tex.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
}

fn logo_texture_cached(ctx: &egui::Context) -> egui::TextureHandle {
    static TEX: std::sync::Mutex<Option<(egui::Context, egui::TextureHandle)>> = std::sync::Mutex::new(None);
    let mut slot = TEX.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((c, h)) = slot.as_ref()
        && c == ctx
    {
        return h.clone();
    }
    let img_rgba = decoded_logo();
    let img = egui::ColorImage::from_rgba_unmultiplied([img_rgba.width() as usize, img_rgba.height() as usize], img_rgba.as_raw());
    let handle = ctx.load_texture("halos_forge_logo", img, egui::TextureOptions::LINEAR);
    *slot = Some((ctx.clone(), handle.clone()));
    handle
}

/// Renders the embedded square brand mark (with rounded corners) for the window/taskbar icon.
pub fn app_icon(size: u32) -> egui::IconData {
    let src = decoded_logo();
    let resized = image::imageops::resize(&src, size, size, image::imageops::FilterType::Lanczos3);
    egui::IconData { rgba: resized.into_raw(), width: size, height: size }
}

/// The 64 px app icon, rendered once and shared by every window.
pub fn app_icon_cached() -> std::sync::Arc<egui::IconData> {
    static ICON: std::sync::OnceLock<std::sync::Arc<egui::IconData>> = std::sync::OnceLock::new();
    ICON.get_or_init(|| std::sync::Arc::new(app_icon(64))).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_icon_uses_embedded_logo_preserving_white_bg_and_red() {
        let icon = app_icon(64);
        let px = |x: u32, y: u32| -> [u8; 4] {
            let i = ((y * icon.width + x) * 4) as usize;
            [icon.rgba[i], icon.rgba[i + 1], icon.rgba[i + 2], icon.rgba[i + 3]]
        };
        assert_eq!(px(0, 0)[3], 0, "rounded corner is transparent");
        assert_eq!(px(32, 6), [255, 255, 255, 255], "rounded square background is white");
        let has_red = (0..64).any(|y| (0..64).any(|x| {
            let p = px(x, y);
            p[3] > 230 && p[0] > 200 && p[1] < 50 && p[2] < 60
        }));
        assert!(has_red, "icon contains opaque red pixels from the embedded logo");
    }
}
