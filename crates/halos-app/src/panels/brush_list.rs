//! The Brush button in the Tray and its list: the built-in brushes, the user's own, a
//! star on each to make it a favorite, the Favorites filter on top, and New brush at the end.

use egui::{Align, Align2, Color32, CornerRadius, FontId, Layout, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};
use egui_phosphor::regular as icon;
use halos_core::brushes::extras;
use halos_core::paint::{BrushSpec, PaintOp, Point, Pressure, Raster};
use halos_core::{BrushKind, CustomBrush, DrawTool};

use super::animation::{brush_icon, corner_mark, hold_menu, hold_menu_end, round_button};
use super::brush_editor::Draft;
use crate::app::Editor;
use crate::theme;

/// Size of a brush in the list.
const ITEM: Vec2 = vec2(196.0, 56.0);
/// A favorite's star.
pub(super) const GOLD: Color32 = Color32::from_rgb(245, 197, 66);
/// Color sample strokes are painted in.
const INK: [u8; 4] = [236, 234, 244, 255];

/// A brush to show: built in, or one of the user's own.
#[derive(Clone, Copy)]
pub(super) enum Look<'a> {
    Built(BrushKind),
    Own(&'a CustomBrush),
}

/// What happened in the list this frame.
enum Action {
    Pick(Pick),
    Favorite(String, bool),
    OnlyFavorites(bool),
    New,
    Edit(usize),
}

/// A brush in the list.
#[derive(Clone, Copy, PartialEq)]
enum Pick {
    Built(BrushKind),
    /// One of the user's own, by its place in the library.
    Own(usize),
    /// A ready-made one with its own tip (see `halos_core::brushes::extras`).
    Extra(usize),
}

/// The icon for one of the user's brushes.
fn own_icon(c: &CustomBrush) -> &'static str {
    if c.tip.is_some() { icon::STAMP } else { brush_icon(c.base) }
}

/// The Brush button shows the brush in use. A click picks the Brush tool; pressing and
/// holding (or a right-click) opens the list of brushes, above the bar. While held open,
/// releasing over a brush picks it. A small corner mark shows the list is there.
pub(super) fn brush_button(ui: &mut egui::Ui, ed: &mut Editor) {
    let st = &ed.project.view.draw;
    let (on, st_brush) = (st.tool == DrawTool::Brush, st.brush);
    let own = st.custom.as_deref().and_then(|n| ed.brushes.custom.iter().position(|c| c.name.eq_ignore_ascii_case(n.trim())));
    let extra = st.custom.as_deref().and_then(|n| extras().iter().position(|c| c.name.eq_ignore_ascii_case(n.trim())));
    let current = match (own, extra) {
        (Some(i), _) => Pick::Own(i),
        (None, Some(i)) => Pick::Extra(i),
        _ => Pick::Built(st_brush),
    };
    let (glyph, label) = match current {
        Pick::Own(i) => (own_icon(&ed.brushes.custom[i]), ed.brushes.custom[i].name.clone()),
        Pick::Extra(i) => (own_icon(&extras()[i]), extras()[i].name.clone()),
        Pick::Built(b) => (brush_icon(b), b.label().to_string()),
    };
    let resp = round_button(ui, glyph, on);
    let r = resp.rect;
    corner_mark(ui, r, on);
    let id = resp.id.with("brushes");
    let (mut open, by_hold, click) = hold_menu(ui, &resp, id);
    if !open {
        resp.clone().on_hover_text(format!("Brush: {label}. Hold for more brushes"));
    }
    if click {
        ed.project.view.draw.tool = DrawTool::Brush;
    }

    let mut actions = Vec::new();
    let mut menu_rect = None;
    if open {
        let lib = &ed.brushes;
        let shown = egui::Popup::from_response(&resp)
            .open(true)
            .kind(egui::PopupKind::Menu)
            .align(egui::RectAlign::TOP_START)
            .layout(Layout::top_down(Align::Min))
            .gap(10.0)
            .show(|ui| list(ui, lib, current, by_hold, &mut actions));
        menu_rect = shown.map(|s| s.response.rect);
    }
    let mut changed_library = false;
    for a in actions {
        let draw = &mut ed.project.view.draw;
        match a {
            Action::Pick(p) => {
                match p {
                    Pick::Built(b) => draw.use_brush(b),
                    Pick::Own(i) => draw.use_custom(&ed.brushes.custom[i]),
                    Pick::Extra(i) => draw.use_custom(&extras()[i]),
                }
                open = false;
            }
            Action::Favorite(name, on) => {
                ed.brushes.set_favorite(&name, on);
                changed_library = true;
            }
            Action::OnlyFavorites(on) => {
                ed.brushes.only_favorites = on;
                changed_library = true;
            }
            Action::New => {
                ed.brush_draft = Some(Draft::new_brush(&ed.brushes, if own.is_none() { draw.brush } else { BrushKind::Ink }));
                open = false;
            }
            Action::Edit(i) => {
                ed.brush_draft = Some(Draft::edit(&ed.brushes.custom[i]));
                open = false;
            }
        }
    }
    if changed_library && let Err(e) = ed.brushes.save() {
        ed.status = e;
    }
    hold_menu_end(ui, id, r, menu_rect, open, by_hold);
}

/// The list: All / Favorites on top, then the brushes in two columns.
fn list(ui: &mut egui::Ui, lib: &halos_core::BrushLibrary, current: Pick, by_hold: bool, actions: &mut Vec<Action>) {
    let only = lib.only_favorites;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if chip(ui, "All", !only, false).clicked() && only {
            actions.push(Action::OnlyFavorites(false));
        }
        if chip(ui, "Favorites", only, true).on_hover_text("Show only your favorite brushes").clicked() && !only {
            actions.push(Action::OnlyFavorites(true));
        }
    });
    ui.add_space(4.0);
    let release = ui.input(|i| i.pointer.any_released().then(|| i.pointer.interact_pos()).flatten());
    let built = BrushKind::ALL.into_iter().filter(|b| !only || lib.is_favorite(b.name()));
    let own = lib.custom.iter().enumerate().filter(|(_, c)| !only || lib.is_favorite(&c.name));
    // One of the user's own with the same name takes a ready-made one's place.
    let ready = extras().iter().enumerate().filter(|(_, c)| (!only || lib.is_favorite(&c.name)) && !lib.custom.iter().any(|o| o.name.eq_ignore_ascii_case(&c.name)));
    let shown: Vec<(Look, Pick)> = built.map(|b| (Look::Built(b), Pick::Built(b))).chain(ready.map(|(i, c)| (Look::Own(c), Pick::Extra(i)))).chain(own.map(|(i, c)| (Look::Own(c), Pick::Own(i)))).collect();
    if only && shown.is_empty() {
        let (r, _) = ui.allocate_exact_size(vec2(ITEM.x * 2.0 + 2.0, ITEM.y * 1.4), Sense::hover());
        let p = ui.painter();
        p.text(r.center() - vec2(0.0, 9.0), Align2::CENTER_CENTER, "No favorites yet", FontId::proportional(13.0), theme::TEXT);
        p.text(r.center() + vec2(0.0, 10.0), Align2::CENTER_CENTER, "Tap the star on a brush to keep it here", FontId::proportional(11.5), theme::TEXT_DIM);
        return;
    }
    // All brushes always fill the list's height: shrunk to the favorites, the scroll
    // area would otherwise stay short when switched back to All.
    let min_height = if only { 0.0 } else { 440.0 };
    egui::ScrollArea::vertical().max_height(440.0).min_scrolled_height(min_height).auto_shrink([true, true]).show(ui, |ui| {
        egui::Grid::new("anim_brush_grid").num_columns(2).spacing([2.0, 2.0]).show(ui, |ui| {
            let mut n = 0;
            for (look, pick) in &shown {
                let (name, label) = match look {
                    Look::Built(b) => (b.name().to_string(), b.label().to_string()),
                    Look::Own(c) => (c.name.clone(), c.name.clone()),
                };
                let (on, own) = (current == *pick, matches!(pick, Pick::Own(_)));
                let fav = lib.is_favorite(&name);
                let item = brush_item(ui, *look, (lib.pressure(&name), lib.edge(&name)), &label, on, fav, own);
                let released_here = by_hold && release.is_some_and(|p| item.pick_area.contains(p));
                if item.star {
                    actions.push(Action::Favorite(name, !fav));
                } else if let (true, Pick::Own(i)) = (item.edit, pick) {
                    actions.push(Action::Edit(*i));
                } else if item.picked || released_here {
                    actions.push(Action::Pick(*pick));
                }
                n += 1;
                if n % 2 == 0 {
                    ui.end_row();
                }
            }
            if !only && new_tile(ui).on_hover_text("Make a brush of your own").clicked() {
                actions.push(Action::New);
            }
        });
    });
}

/// A pill to switch the list between all brushes and favorites.
fn chip(ui: &mut egui::Ui, text: &str, on: bool, with_star: bool) -> egui::Response {
    let font = FontId::proportional(12.0);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, Color32::WHITE);
    let star_w = if with_star { 16.0 } else { 0.0 };
    let (r, resp) = ui.allocate_exact_size(vec2(galley.size().x + star_w + 20.0, 24.0), Sense::click());
    let p = ui.painter();
    let fill = if on {
        theme::ACCENT_SOFT
    } else if resp.hovered() {
        theme::WIDGET_HOVER
    } else {
        Color32::TRANSPARENT
    };
    p.rect_filled(r, CornerRadius::same(12), fill);
    let color = if on || resp.hovered() { Color32::WHITE } else { theme::TEXT_DIM };
    let mut x = r.left() + 10.0;
    if with_star {
        star(p, pos2(x + 6.0, r.center().y), 6.5, if on { Some(GOLD) } else { None }, if on { GOLD } else { color });
        x += star_w;
    }
    p.galley(pos2(x, r.center().y - galley.size().y / 2.0), galley, color);
    resp
}

/// What a click on a brush in the list did.
struct ItemResponse {
    picked: bool,
    star: bool,
    edit: bool,
    /// Where releasing a hold picks the brush (not on its star or edit button).
    pick_area: Rect,
}

/// One brush in the list: its name small, a sample stroke under it, and its star in the
/// bottom right corner (gold for a favorite). The user's own brushes also get an edit
/// button on hover.
fn brush_item(ui: &mut egui::Ui, look: Look, set: Set, label: &str, on: bool, fav: bool, own: bool) -> ItemResponse {
    let (r, resp) = ui.allocate_exact_size(ITEM, Sense::click());
    // On top of the item, so their clicks are theirs.
    let star_rect = Rect::from_center_size(r.right_bottom() - vec2(15.0, 15.0), Vec2::splat(22.0));
    let star_resp = ui.interact(star_rect, resp.id.with("star"), Sense::click()).on_hover_text(if fav { "Remove from favorites" } else { "Add to favorites" });
    let edit_rect = Rect::from_center_size(r.right_top() + vec2(-15.0, 13.0), Vec2::splat(20.0));
    let edit_resp = own.then(|| ui.interact(edit_rect, resp.id.with("edit"), Sense::click()).on_hover_text("Edit this brush"));
    let hovered = ui.rect_contains_pointer(r);

    let p = ui.painter_at(r);
    let fill = if on {
        theme::ACCENT_SOFT
    } else if hovered {
        theme::WIDGET_HOVER
    } else {
        Color32::TRANSPARENT
    };
    p.rect_filled(r, CornerRadius::same(6), fill);
    let name_color = if on || hovered { Color32::WHITE } else { theme::TEXT_DIM };
    p.text(r.left_top() + vec2(10.0, 6.0), Align2::LEFT_TOP, label, FontId::proportional(11.5), name_color);
    let sample_rect = Rect::from_min_max(r.left_top() + vec2(10.0, 22.0), r.right_bottom() - vec2(30.0, 5.0));
    sample(ui, &p, sample_rect, look, set, None);

    let star_hot = star_resp.hovered();
    if fav {
        star(&p, star_rect.center(), 7.0, Some(GOLD), GOLD);
    } else if hovered || on {
        let c = if star_hot { Color32::WHITE } else { theme::TEXT_DIM };
        star(&p, star_rect.center(), 7.0, None, c);
    }
    if let Some(e) = &edit_resp
        && hovered
    {
        let c = if e.hovered() { Color32::WHITE } else { theme::TEXT_DIM };
        p.text(edit_rect.center(), Align2::CENTER_CENTER, icon::PENCIL_SIMPLE, FontId::proportional(13.0), c);
    }
    let edit = edit_resp.as_ref().is_some_and(|e| e.clicked());
    // Only what shows: the list scrolls, and the rest of it lies under the Tray.
    let mut pick_area = r.intersect(ui.clip_rect());
    if star_rect.intersects(r) {
        pick_area.max.x = star_rect.left().min(pick_area.max.x).max(pick_area.min.x).max(r.right() - 30.0);
    }
    ItemResponse { picked: resp.clicked(), star: star_resp.clicked(), edit, pick_area: if star_resp.hovered() || edit_resp.as_ref().is_some_and(|e| e.hovered()) { Rect::NOTHING } else { pick_area } }
}

/// The last tile: makes a brush of the user's own.
fn new_tile(ui: &mut egui::Ui) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(ITEM, Sense::click());
    let p = ui.painter();
    let hot = resp.hovered();
    if hot {
        p.rect_filled(r, CornerRadius::same(6), theme::WIDGET_HOVER);
    }
    p.rect_stroke(r.shrink(1.0), CornerRadius::same(6), Stroke::new(1.0, if hot { theme::ON } else { theme::BORDER }), StrokeKind::Inside);
    let color = if hot { Color32::WHITE } else { theme::TEXT_DIM };
    p.text(r.center() - vec2(0.0, 8.0), Align2::CENTER_CENTER, icon::PLUS, FontId::proportional(15.0), color);
    p.text(r.center() + vec2(0.0, 11.0), Align2::CENTER_CENTER, "New brush", FontId::proportional(11.5), color);
    resp
}

/// A five-point star with rounded points and corners, `r` from the center to a point.
/// Filled with `fill` if given, outlined with `line`.
pub(super) fn star(p: &egui::Painter, c: Pos2, r: f32, fill: Option<Color32>, line: Color32) {
    let outline = star_outline(c, r);
    if let Some(fill) = fill {
        // Every edge can be seen from the center, so a fan from it fills the star.
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(c, fill);
        for &q in &outline {
            mesh.colored_vertex(q, fill);
        }
        let n = outline.len() as u32;
        for i in 0..n {
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
        }
        p.add(mesh);
    }
    // The outline also smooths the fill's edge.
    p.add(egui::Shape::closed_line(outline, Stroke::new(if fill.is_some() { 1.0 } else { 1.3 }, line)));
}

/// Points around a star with rounded points and corners.
fn star_outline(c: Pos2, r: f32) -> Vec<Pos2> {
    use std::f32::consts::{FRAC_PI_2, PI};
    let inner = r * 0.47;
    let corners: Vec<Pos2> = (0..10)
        .map(|i| {
            let a = -FRAC_PI_2 + i as f32 * PI / 5.0;
            let d = if i % 2 == 0 { r } else { inner };
            c + vec2(a.cos(), a.sin()) * d
        })
        .collect();
    let mut out = Vec::with_capacity(10 * 5);
    for i in 0..10 {
        let (prev, at, next) = (corners[(i + 9) % 10], corners[i], corners[(i + 1) % 10]);
        // Points get a bigger rounding than the inner corners.
        let k = if i % 2 == 0 { 0.32 } else { 0.18 };
        let (a, b) = (at + (prev - at) * k, at + (next - at) * k);
        for s in 0..=4 {
            let t = s as f32 / 4.0;
            let q = a.to_vec2() * (1.0 - t) * (1.0 - t) + at.to_vec2() * 2.0 * t * (1.0 - t) + b.to_vec2() * t * t;
            out.push(q.to_pos2());
        }
    }
    out
}

/// Brush diameter of a built-in brush's sample stroke, in points.
fn sample_size(look: Look) -> f32 {
    let b = match look {
        Look::Own(c) if c.tip.is_some() => return 18.0,
        Look::Own(c) => c.base,
        Look::Built(b) => b,
    };
    match b {
        BrushKind::Pencil | BrushKind::SoftPencil | BrushKind::ColoredPencil => 5.0,
        BrushKind::VectorPen => 4.0,
        BrushKind::Ink | BrushKind::HardPen | BrushKind::SoftPen => 9.0,
        BrushKind::Charcoal => 12.0,
        BrushKind::Airbrush | BrushKind::Watercolor => 20.0,
        _ => 16.0,
    }
}

/// How a brush is set: its pen pressure, and how sharp its edge is if that was changed.
pub(super) type Set = (Pressure, Option<u8>);

/// A sample stroke of a brush filling `r`: a gentle S-curve, light at the ends like a pen
/// stroke, painted by the brush engine at twice the size for sharpness. It's made once
/// and kept, one picture per brush (`slot` overrides which, e.g. for the brush editor),
/// and made again when the brush or how it's set changes. The Vector Pen's also shows the anchors and
/// handles of its path.
pub(super) fn sample(ui: &egui::Ui, p: &egui::Painter, r: Rect, look: Look, set: Set, slot: Option<&str>) {
    const SCALE: f32 = 2.0;
    let (w, h) = ((r.width() * SCALE).round().max(1.0) as u32, (r.height() * SCALE).round().max(1.0) as u32);
    let amp = h as f32 * 0.28;
    // The curve at t (0..1), in sample pixels: point and slope.
    let at = |t: f32| {
        let a = t * std::f32::consts::TAU;
        let run = w as f32 - 24.0;
        (pos2(12.0 + t * run, h as f32 * 0.5 - a.sin() * amp), vec2(run, -a.cos() * amp * std::f32::consts::TAU).normalized())
    };
    let (key, sig) = match look {
        Look::Built(b) => (format!("built:{}", b.name()), 0),
        Look::Own(c) => (format!("own:{}", c.name.to_lowercase()), c.signature()),
    };
    let sig = (sig, set);
    let id = egui::Id::unique(("anim_brush_sample", slot.unwrap_or(&key), w, h));
    let kept = ui.ctx().data(|d| d.get_temp::<((u64, Set), egui::TextureHandle)>(id)).filter(|(s, _)| *s == sig);
    let tex = match kept {
        Some((_, t)) => t,
        None => {
            let (pressure, edge) = set;
            let size = sample_size(look) * SCALE;
            let (kind, own) = match look {
                Look::Built(b) => (b, None),
                Look::Own(c) => (c.base, Some(c)),
            };
            let spec = BrushSpec { kind, op: PaintOp::Paint, color: INK, size, opacity: 1.0 };
            let pts: Vec<Point> = (0..=96)
                .map(|i| {
                    let t = i as f32 / 96.0;
                    let (q, _) = at(t);
                    Point { x: q.x, y: q.y, pressure: pressure.force(&spec, (t * std::f32::consts::PI).sin().max(0.0).powf(0.6)) }
                })
                .collect();
            let mut raster = Raster::default();
            match look {
                Look::Built(b) if b.is_vector() => {
                    if let Some(v) = halos_core::VectorStroke::new(&pts, INK, size, 1.0, true) {
                        v.paint(&mut raster, w, h);
                    }
                }
                _ => {
                    let s = halos_core::paint::Stroke::new(spec, &raster, w, h);
                    halos_core::paint::run_stroke(&mut raster, s.with_brush(own).with_pressure(pressure).with_edge(edge), &pts);
                }
            }
            let mut px = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h as i32 {
                for x in 0..w as i32 {
                    px.extend_from_slice(&raster.pixel(x, y));
                }
            }
            let img = egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], &px);
            let t = ui.ctx().load_texture(format!("brush_sample_{key}"), img, egui::TextureOptions::LINEAR);
            ui.ctx().data_mut(|d| d.insert_temp(id, (sig, t.clone())));
            t
        }
    };
    p.image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    if matches!(look, Look::Built(b) if b.is_vector()) {
        let ink = Color32::from_rgb(INK[0], INK[1], INK[2]);
        for t in [0.25, 0.75] {
            let (q, dir) = at(t);
            let q = r.min + q.to_vec2() / SCALE;
            let along = dir * 9.0;
            p.line_segment([q - along, q + along], Stroke::new(1.0, ink.gamma_multiply(0.55)));
            for end in [q - along, q + along] {
                p.circle_filled(end, 1.8, ink.gamma_multiply(0.8));
            }
            p.rect_filled(Rect::from_center_size(q, Vec2::splat(4.5)), CornerRadius::ZERO, theme::ACCENT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_star_has_rounded_points_and_stays_round_the_center() {
        let c = pos2(50.0, 50.0);
        let pts = star_outline(c, 10.0);
        assert_eq!(pts.len(), 50);
        let far = pts.iter().map(|q| q.distance(c)).fold(0.0, f32::max);
        assert!(far < 10.0 && far > 8.0, "rounded points don't reach the sharp tip: {far}");
        assert!(pts.iter().all(|q| q.distance(c) > 3.5), "the inner corners stay out from the center");
    }
}
