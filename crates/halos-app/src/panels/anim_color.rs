//! The color button's panel in the Animation workspace: Disc, Classic, Harmony, Value and
//! Palettes, with the colors used lately under all of them.

use egui::{Color32, CornerRadius, Pos2, RichText, Sense, Stroke, StrokeKind, vec2};
use egui_phosphor::regular as icon;
use halos_core::Palette;
use halos_core::brushes::PALETTE_COLORS;

use super::anim_tasks::ring;
use crate::app::Editor;
use crate::theme;

const WIDTH: f32 = 232.0;
/// Radius of the Disc and Harmony wheels.
const WHEEL: f32 = 104.0;

#[derive(Clone, Copy, PartialEq, Default)]
pub(super) enum Tab {
    #[default]
    Disc,
    Classic,
    Harmony,
    Value,
    Palettes,
}

/// The tabs in order.
#[cfg(test)]
pub(super) const TABS: [Tab; 5] = [Tab::Disc, Tab::Classic, Tab::Harmony, Tab::Value, Tab::Palettes];

/// Which colors go with the one picked: how far round the wheel they are.
const HARMONIES: [(&str, &[f32]); 5] =
    [("Complementary", &[0.0, 0.5]), ("Split", &[0.0, 5.0 / 12.0, 7.0 / 12.0]), ("Analogous", &[0.0, 1.0 / 12.0, 11.0 / 12.0]), ("Triadic", &[0.0, 1.0 / 3.0, 2.0 / 3.0]), ("Tetradic", &[0.0, 0.25, 0.5, 0.75])];

/// Quick colors.
const SWATCHES: [[u8; 3]; 10] = [
    [24, 24, 28],
    [255, 255, 255],
    [128, 128, 136],
    [226, 85, 59],
    [245, 158, 11],
    [250, 214, 10],
    [34, 197, 94],
    [14, 165, 233],
    [99, 102, 241],
    [236, 72, 153],
];

/// Hue, saturation and brightness (0..1) as a color, the way other drawing apps count them.
fn rgb([h, s, v]: [f32; 3]) -> [u8; 3] {
    let f = |n: f32| {
        let k = (n + h.rem_euclid(1.0) * 6.0) % 6.0;
        ((v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0).round() as u8
    };
    [f(5.0), f(3.0), f(1.0)]
}

fn hsv(c: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = c.map(|v| v as f32 / 255.0);
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    let d = hi - lo;
    let h = if d == 0.0 {
        0.0
    } else if hi == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if hi == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h / 6.0, if hi > 0.0 { d / hi } else { 0.0 }, hi]
}

fn shade(hsv: [f32; 3]) -> Color32 {
    let c = rgb(hsv);
    Color32::from_rgb(c[0], c[1], c[2])
}

/// The color as hue, saturation, value (0..1). Remembered next to the color, so gray and
/// black keep the hue picked before.
fn hsv_of(ui: &egui::Ui, c: [u8; 3]) -> [f32; 3] {
    match ui.data(|d| d.get_temp::<([f32; 3], [u8; 3])>(hsv_id())) {
        Some((hsv, was)) if was == c => hsv,
        old => {
            let h = hsv(c);
            // Gray has no hue, black no saturation either.
            let keep = old.map_or([h[0], h[1]], |o| [o.0[0], o.0[1]]);
            [if h[1] > 0.0 { h[0] } else { keep[0] }, if h[2] > 0.0 { h[1] } else { keep[1] }, h[2]]
        }
    }
}

fn hsv_id() -> egui::Id {
    egui::Id::unique("anim_color_hsv")
}

fn set_hsv(ui: &egui::Ui, ed: &mut Editor, hsv: [f32; 3]) {
    let c = rgb([hsv[0], hsv[1], hsv[2]]);
    ui.data_mut(|d| d.insert_temp(hsv_id(), (hsv, c)));
    set(ed, c);
}

fn set(ed: &mut Editor, c: [u8; 3]) {
    let d = &mut ed.project.view.draw;
    d.color = [c[0], c[1], c[2], d.color[3]];
}

/// A round color to pick.
fn dot(ui: &mut egui::Ui, c: [u8; 3], r: f32, on: bool) -> egui::Response {
    let (at, resp) = ui.allocate_exact_size(vec2(r * 2.0 + 2.0, r * 2.0 + 2.0), Sense::click());
    ui.painter().circle_filled(at.center(), r, Color32::from_rgb(c[0], c[1], c[2]));
    ring(ui.painter(), at.center(), r + 0.5, on || resp.hovered());
    resp
}

pub fn show(ui: &mut egui::Ui, ed: &mut Editor) {
    ui.set_width(WIDTH);
    let id = egui::Id::unique("anim_color_tab");
    let mut tab = ui.data(|d| d.get_temp::<Tab>(id)).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let w = WIDTH / 5.0;
        for (t, glyph, tip) in [(Tab::Disc, icon::DISC, "Disc"), (Tab::Classic, icon::RECTANGLE, "Classic"), (Tab::Harmony, icon::CIRCLES_THREE, "Harmony"), (Tab::Value, icon::SLIDERS_HORIZONTAL, "Value"), (Tab::Palettes, icon::PALETTE, "Palettes")] {
            let (r, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
            let on = tab == t;
            let c = if on || resp.hovered() { Color32::WHITE } else { theme::TEXT_DIM };
            if on {
                ui.painter().rect_filled(r.shrink(1.0), CornerRadius::same(6), theme::ACCENT_SOFT);
            }
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(16.0), c);
            if resp.on_hover_text(tip).clicked() {
                tab = t;
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(id, tab));
    ui.add_space(6.0);
    match tab {
        Tab::Disc => disc(ui, ed),
        Tab::Classic => {
            let mut c = ed.project.view.draw.color;
            if super::background::color_picker(ui, &mut c, true, WIDTH) {
                ed.project.view.draw.color = c;
            }
        }
        Tab::Harmony => harmony(ui, ed),
        Tab::Value => value(ui, ed),
        Tab::Palettes => palettes(ui, ed, 250.0),
    }

    ui.add_space(6.0);
    recent_row(ui, ed);
    let now = ed.project.view.draw.color;
    let now = [now[0], now[1], now[2]];
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.5;
        for c in SWATCHES {
            if dot(ui, c, 8.0, c == now).clicked() {
                set(ed, c);
            }
        }
    });
}

/// The Colors card under the Layers card: recent colors and the user's palettes, the list
/// of them at most `tall`.
pub(super) fn card(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut super::anim_paint::Paint, tall: f32) {
    let open = ed.project.view.draw.colors_open;
    ui.horizontal(|ui| {
        let head = ui.add(egui::Button::new(RichText::new(format!("{}  Colors", icon::PALETTE)).color(theme::TEXT).strong()).frame(false));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let caret = if open { icon::CARET_UP } else { icon::CARET_DOWN };
            if ui.add(egui::Button::new(caret).frame(false)).on_hover_text(if open { "Fold" } else { "Show colors" }).clicked() || head.clicked() {
                ed.project.view.draw.colors_open = !open;
            }
        });
    });
    if open {
        ui.add_space(4.0);
        if super::cast::is(ed) {
            super::cast::part_colors(ui, ed, paint);
            super::cast::rule(ui);
        }
        recent_row(ui, ed);
        ui.add_space(4.0);
        palettes(ui, ed, tall);
    }
}

/// The color in use, the one before, and as many used lately as fit in one row.
fn recent_row(ui: &mut egui::Ui, ed: &mut Editor) {
    let now = ed.project.view.draw.color;
    let now = [now[0], now[1], now[2]];
    // The color and the one before: a click swaps them.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let before = ed.project.view.draw.recent.iter().find(|c| **c != now).copied();
        let (r, resp) = ui.allocate_exact_size(vec2(44.0, 22.0), Sense::click());
        let (l, rt) = r.split_left_right_at_x(r.center().x);
        ui.painter().rect_filled(l, CornerRadius { nw: 5, sw: 5, ne: 0, se: 0 }, Color32::from_rgb(now[0], now[1], now[2]));
        let b = before.unwrap_or(now);
        ui.painter().rect_filled(rt, CornerRadius { nw: 0, sw: 0, ne: 5, se: 5 }, Color32::from_rgb(b[0], b[1], b[2]));
        ui.painter().rect_stroke(r, CornerRadius::same(5), Stroke::new(1.0, theme::BORDER), StrokeKind::Outside);
        if resp.on_hover_text("Now and before: click to swap  (X)").clicked() {
            super::anim_tasks::swap_color(ed);
        }
        let recent = ed.project.view.draw.recent.clone();
        let fit = ((ui.available_width() + 4.0) / 22.0) as usize;
        for c in recent.into_iter().take(fit) {
            if dot(ui, c, 8.0, c == now).on_hover_text("Used lately").clicked() {
                set(ed, c);
            }
        }
    });
}

/// Where the pointer is in a wheel around `c`, from -1 to 1 (kept on the wheel).
fn grab(resp: &egui::Response, c: Pos2, r: f32) -> Option<egui::Vec2> {
    let v = (resp.interact_pointer_pos()? - c) / r;
    Some(if v.length() > 1.0 { v.normalized() } else { v })
}

fn knob(p: &egui::Painter, at: Pos2, c: [u8; 3], r: f32) {
    p.circle_filled(at, r, Color32::from_rgb(c[0], c[1], c[2]));
    p.circle_stroke(at, r, Stroke::new(3.0, Color32::from_black_alpha(120)));
    p.circle_stroke(at, r, Stroke::new(2.0, Color32::WHITE));
}

/// Square (-1..1) to disc and back, so every shade has its place on the disc.
fn to_disc(x: f32, y: f32) -> (f32, f32) {
    (x * (1.0 - y * y / 2.0).sqrt(), y * (1.0 - x * x / 2.0).sqrt())
}

fn to_square(u: f32, v: f32) -> (f32, f32) {
    let k = 2.0 * std::f32::consts::SQRT_2;
    let f = |a: f32, b: f32| 0.5 * ((2.0 + a * a - b * b + k * a).max(0.0).sqrt() - (2.0 + a * a - b * b - k * a).max(0.0).sqrt());
    (f(u, v).clamp(-1.0, 1.0), f(v, u).clamp(-1.0, 1.0))
}

/// A ring of hues around a disc of that hue's shades.
fn disc(ui: &mut egui::Ui, ed: &mut Editor) {
    let c = ed.project.view.draw.color;
    let mut hsv = hsv_of(ui, [c[0], c[1], c[2]]);
    let (area, _) = ui.allocate_exact_size(vec2(WIDTH, WHEEL * 2.0 + 4.0), Sense::hover());
    let m = area.center();
    let (outer, inner) = (WHEEL, WHEEL - 20.0);
    let shades = inner - 12.0;
    let resp = ui.interact(area, egui::Id::unique("anim_disc"), Sense::click_and_drag());
    // A drag stays on the part it began on.
    let part_id = resp.id.with("part");
    if ui.input(|i| i.pointer.any_pressed())
        && let Some(q) = resp.interact_pointer_pos()
    {
        ui.data_mut(|d| d.insert_temp(part_id, q.distance(m) > (inner + shades) / 2.0));
    }
    if resp.is_pointer_button_down_on() || resp.clicked() {
        let on_ring = ui.data(|d| d.get_temp::<bool>(part_id).unwrap_or(false));
        if on_ring {
            if let Some(q) = resp.interact_pointer_pos() {
                hsv[0] = ((q - m).angle() / std::f32::consts::TAU).rem_euclid(1.0);
                set_hsv(ui, ed, hsv);
            }
        } else if let Some(v) = grab(&resp, m, shades) {
            let (x, y) = to_square(v.x, v.y);
            (hsv[1], hsv[2]) = ((x + 1.0) / 2.0, (1.0 - y) / 2.0);
            set_hsv(ui, ed, hsv);
        }
    }
    let p = ui.painter();
    let mut ringed = egui::Mesh::default();
    const N: u32 = 72;
    for i in 0..=N {
        let t = i as f32 / N as f32;
        let d = egui::Vec2::angled(t * std::f32::consts::TAU);
        let col = shade([t, 1.0, 1.0]);
        ringed.colored_vertex(m + d * inner, col);
        ringed.colored_vertex(m + d * outer, col);
        if i > 0 {
            let k = i * 2;
            ringed.add_triangle(k - 2, k - 1, k + 1);
            ringed.add_triangle(k - 2, k + 1, k);
        }
    }
    p.add(egui::Shape::mesh(ringed));
    p.circle_stroke(m, outer, Stroke::new(1.5, theme::PANEL));
    p.circle_stroke(m, inner, Stroke::new(1.5, theme::PANEL));
    let mut mesh = egui::Mesh::default();
    const G: u32 = 24;
    for j in 0..=G {
        for i in 0..=G {
            let (x, y) = (i as f32 / G as f32 * 2.0 - 1.0, j as f32 / G as f32 * 2.0 - 1.0);
            let (u, v) = to_disc(x, y);
            mesh.colored_vertex(m + vec2(u, v) * shades, shade([hsv[0], (x + 1.0) / 2.0, (1.0 - y) / 2.0]));
        }
    }
    for j in 0..G {
        for i in 0..G {
            let k = j * (G + 1) + i;
            mesh.add_triangle(k, k + 1, k + G + 2);
            mesh.add_triangle(k, k + G + 2, k + G + 1);
        }
    }
    p.add(egui::Shape::mesh(mesh));
    p.circle_stroke(m, shades, Stroke::new(1.5, theme::PANEL));
    let hue = m + egui::Vec2::angled(hsv[0] * std::f32::consts::TAU) * (outer + inner) / 2.0;
    knob(p, hue, rgb([hsv[0], 1.0, 1.0]), 9.0);
    let (u, v) = to_disc(hsv[1] * 2.0 - 1.0, 1.0 - hsv[2] * 2.0);
    knob(p, m + vec2(u, v) * shades, rgb([hsv[0], hsv[1], hsv[2]]), 8.0);
}

/// Hue and saturation on a wheel, with the colors that go with the one picked.
fn harmony(ui: &mut egui::Ui, ed: &mut Editor) {
    let id = egui::Id::unique("anim_harmony");
    let mut mode = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(0).min(HARMONIES.len() - 1);
    egui::ComboBox::from_id_salt("anim_harmony_kind").width(140.0).show_index(ui, &mut mode, HARMONIES.len(), |i| HARMONIES[i].0);
    ui.data_mut(|d| d.insert_temp(id, mode));
    let c = ed.project.view.draw.color;
    let mut hsv = hsv_of(ui, [c[0], c[1], c[2]]);
    let r = WHEEL - 14.0;
    let (area, resp) = ui.allocate_exact_size(vec2(WIDTH, r * 2.0 + 10.0), Sense::click_and_drag());
    let m = area.center();
    if (resp.is_pointer_button_down_on() || resp.clicked())
        && let Some(v) = grab(&resp, m, r)
    {
        (hsv[0], hsv[1]) = ((v.angle() / std::f32::consts::TAU).rem_euclid(1.0), v.length());
        if hsv[2] < 0.05 {
            // From black every hue would stay black.
            hsv[2] = 1.0;
        }
        set_hsv(ui, ed, hsv);
    }
    let p = ui.painter();
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(m, shade([0.0, 0.0, hsv[2]]));
    const N: u32 = 72;
    for i in 0..=N {
        let t = i as f32 / N as f32;
        mesh.colored_vertex(m + egui::Vec2::angled(t * std::f32::consts::TAU) * r, shade([t, 1.0, hsv[2]]));
        if i > 0 {
            mesh.add_triangle(0, i, i + 1);
        }
    }
    p.add(egui::Shape::mesh(mesh));
    p.circle_stroke(m, r, Stroke::new(1.5, theme::PANEL));
    let colors: Vec<(f32, [u8; 3])> = HARMONIES[mode].1.iter().map(|d| (hsv[0] + d).rem_euclid(1.0)).map(|h| (h, rgb([h, hsv[1], hsv[2]]))).collect();
    for (k, (h, c)) in colors.iter().enumerate().rev() {
        knob(p, m + egui::Vec2::angled(h * std::f32::consts::TAU) * r * hsv[1], *c, if k == 0 { 9.0 } else { 7.0 });
    }
    ui.spacing_mut().slider_width = WIDTH - 60.0;
    let mut v = (hsv[2] * 100.0).round();
    if ui.add(egui::Slider::new(&mut v, 0.0..=100.0).suffix("%").fixed_decimals(0)).on_hover_text("Brightness").changed() {
        set_hsv(ui, ed, [hsv[0], hsv[1], v / 100.0]);
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (k, (_, c)) in colors.into_iter().enumerate() {
            if dot(ui, c, 12.0, k == 0).clicked() {
                set(ed, c);
            }
        }
    });
}

/// Every number of the color, and its hex code.
fn value(ui: &mut egui::Ui, ed: &mut Editor) {
    let c = ed.project.view.draw.color;
    let hsv = hsv_of(ui, [c[0], c[1], c[2]]);
    ui.spacing_mut().slider_width = WIDTH - 92.0;
    egui::Grid::new("anim_color_values").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
        let line = |ui: &mut egui::Ui, name: &str, v: f32, max: f32, unit: &str| {
            // Whole numbers, so showing one never changes the color.
            let mut v = v.round();
            ui.label(RichText::new(name).color(theme::TEXT_DIM));
            let changed = ui.add(egui::Slider::new(&mut v, 0.0..=max).suffix(unit).fixed_decimals(0)).changed();
            ui.end_row();
            changed.then_some(v)
        };
        for (k, (name, max, unit)) in [("H", 360.0, "°"), ("S", 100.0, "%"), ("B", 100.0, "%")].into_iter().enumerate() {
            if let Some(v) = line(ui, name, hsv[k] * max, max, unit) {
                let mut h = hsv;
                h[k] = v / max;
                set_hsv(ui, ed, h);
            }
        }
        for (k, name) in ["R", "G", "B "].into_iter().enumerate() {
            if let Some(v) = line(ui, name, c[k] as f32, 255.0, "") {
                ed.project.view.draw.color[k] = v.round() as u8;
            }
        }
        if let Some(v) = line(ui, "A", c[3] as f32 / 2.55, 100.0, "%") {
            ed.project.view.draw.color[3] = (v * 2.55).round() as u8;
        }
    });
    ui.horizontal(|ui| {
        ui.label(RichText::new("Hex").color(theme::TEXT_DIM));
        let id = egui::Id::unique("anim_color_hex");
        let c = ed.project.view.draw.color;
        let now = format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2]);
        let typing = ui.memory(|m| m.has_focus(id));
        let mut text = if typing { ui.data(|d| d.get_temp::<String>(id.with("text"))).unwrap_or(now) } else { now };
        let te = ui.add(egui::TextEdit::singleline(&mut text).id(id).desired_width(80.0));
        if te.changed()
            && let Some(c) = hex(&text)
        {
            set(ed, c);
        }
        ui.data_mut(|d| d.insert_temp(id.with("text"), text));
    });
}

/// `RRGGBB` or `RGB`, with or without `#`.
fn hex(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().trim_start_matches('#');
    let wide: String = if s.len() == 3 { s.chars().flat_map(|c| [c, c]).collect() } else { s.to_string() };
    if wide.len() != 6 || !wide.is_ascii() {
        return None;
    }
    let v = u32::from_str_radix(&wide, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// The user's palettes, kept with their brushes.
fn palettes(ui: &mut egui::Ui, ed: &mut Editor, tall: f32) {
    let c = ed.project.view.draw.color;
    let now = [c[0], c[1], c[2]];
    let mut change: Option<Palette> = None;
    let mut remove: Option<String> = None;
    // The palette colors are saved to: the one used last.
    let id = egui::Id::unique("anim_palette");
    let active = ui.data(|d| d.get_temp::<String>(id)).filter(|n| ed.brushes.palette(n).is_some()).or_else(|| ed.brushes.palettes.last().map(|p| p.name.clone()));
    let mut add: Option<Option<String>> = None;
    let mut used: Option<String> = None;
    ui.horizontal(|ui| {
        if ui.button(format!("{}  Save Color", icon::PLUS)).on_hover_text("Add this color to the palette in use").clicked() {
            add = Some(active.clone());
        }
        if ui.button("New").on_hover_text("New palette, starting with this color").clicked() {
            change = Some(Palette { name: ed.brushes.free_palette_name("Palette"), colors: vec![now] });
        }
        if ui.button(icon::IMAGE).on_hover_text("New palette from a picture's main colors…").clicked()
            && let Some((name, img)) = super::anim_tasks::open_picture()
        {
            change = Some(Palette::from_picture(&ed.brushes.free_palette_name(&name), img.as_raw(), PALETTE_COLORS));
        }
    });
    egui::ScrollArea::vertical().id_salt("anim_palette_list").max_height(tall).min_scrolled_height(tall).auto_shrink([false, true]).show(ui, |ui| {
        for pal in ed.brushes.palettes.clone() {
            ui.horizontal(|ui| {
                let on = active.as_deref() == Some(&pal.name);
                let name = RichText::new(&pal.name).size(12.0).color(if on { Color32::WHITE } else { theme::TEXT_DIM });
                if ui.add(egui::Label::new(name).sense(Sense::click())).on_hover_text("Save colors here").clicked() {
                    used = Some(pal.name.clone());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(8.0);
                    if ui.add(egui::Button::new(icon::TRASH).frame(false)).on_hover_text("Delete this palette").clicked() {
                        remove = Some(pal.name.clone());
                    }
                });
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                for (i, c) in pal.colors.iter().enumerate() {
                    let (r, resp) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
                    ui.painter().rect_filled(r, CornerRadius::same(4), Color32::from_rgb(c[0], c[1], c[2]));
                    if resp.hovered() || *c == now {
                        ui.painter().rect_stroke(r, CornerRadius::same(4), Stroke::new(1.5, Color32::WHITE), StrokeKind::Inside);
                    }
                    if resp.clicked() {
                        set(ed, *c);
                    }
                    if resp.on_hover_text("Click to use, right-click to remove").secondary_clicked() && pal.colors.len() > 1 {
                        let mut p = pal.clone();
                        p.colors.remove(i);
                        change = Some(p);
                    }
                }
                if pal.colors.len() < PALETTE_COLORS {
                    let (r, resp) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
                    let c = if resp.hovered() { Color32::WHITE } else { theme::TEXT_DIM };
                    ui.painter().rect_stroke(r, CornerRadius::same(4), Stroke::new(1.0, theme::BORDER), StrokeKind::Inside);
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, icon::PLUS, egui::FontId::proportional(11.0), c);
                    if resp.on_hover_text("Add this color").clicked() {
                        add = Some(Some(pal.name.clone()));
                    }
                }
            });
            ui.add_space(4.0);
        }
    });
    let mut save = Ok(());
    if let Some(name) = add {
        save = ed.brushes.add_color(name.as_deref(), now).and_then(|n| {
            used = Some(n);
            ed.brushes.save()
        });
    }
    if let Some(p) = change {
        used = Some(p.name.clone());
        save = ed.brushes.put_palette(p).and_then(|()| ed.brushes.save());
    }
    if let Some(n) = remove
        && ed.brushes.remove_palette(&n)
    {
        save = ed.brushes.save();
    }
    if let Some(n) = used {
        ui.data_mut(|d| d.insert_temp(id, n));
    }
    if let Err(e) = save {
        ed.status = e;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_codes_and_the_disc_go_there_and_back() {
        assert_eq!(hex("#E2553B"), Some([226, 85, 59]));
        assert_eq!(hex("fff"), Some([255; 3]));
        assert_eq!(hex("12345"), None);
        for c in [[24, 24, 28], [255, 0, 0], [226, 85, 59], [14, 165, 233], [0, 0, 0], [77, 77, 77], [236, 72, 153]] {
            assert_eq!(rgb(hsv(c)), c);
        }
        assert_eq!(hsv([128, 0, 0]).map(|v| (v * 100.0).round()), [0.0, 100.0, 50.0]);
        for (x, y) in [(0.0, 0.0), (1.0, 1.0), (-1.0, 0.3), (0.4, -0.8)] {
            let (u, v) = to_disc(x, y);
            assert!(u * u + v * v <= 1.0001);
            let (a, b) = to_square(u, v);
            assert!((a - x).abs() < 0.01 && (b - y).abs() < 0.01, "{x} {y} -> {a} {b}");
        }
    }
}
