//! The Animation canvas's menus and panels: the bar at the top left (actions,
//! adjustments, selection, transform, frames, undo and redo), the options over the Tray for the tool in
//! use, and the jobs that take over the canvas until they're applied (adjusting, cropping,
//! adding text, placing the drawing guide). Also copy and paste, and the Reference window.

use std::sync::mpsc::{Receiver, channel};

use egui::{Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, RichText, Sense, Stroke, pos2, vec2};
use egui_phosphor::regular as icon;
use halos_agent::adjust::{self, Adjustment};
use halos_agent::text::TextLook;
use halos_core::canvas_ops::{CANVAS_MAX, CanvasOp};
use halos_core::drawing::{GAP_MAX, LassoKind};
use halos_core::paint::{Flat, PaintLimit, Raster};
use halos_core::selection::Join;
use halos_core::transform::lift;
use halos_core::warp::LiquifyMode;
use halos_core::{DrawTool, Edit, GuideKind, Guides, Id, LayerBlend, Selection, Symmetry};

use super::anim_input::{TransformBy, XfMode, color_under};
use super::anim_paint::{Page, Paint, Preview};
use super::{image, photo};
use super::animation::{TRAY_H, bar_frame, current, divider, round_button};
use crate::app::Editor;
use crate::keymap::Action;
use crate::theme;

/// A job that takes over the canvas until it's applied or cancelled.
pub(super) enum Task {
    Adjust(Adjust),
    Crop(Crop),
    Text(TextTask),
    /// Placing the drawing guide (painting goes on meanwhile).
    Guide,
    /// Turning the picture into pixel art, and saving it (the Image workspace).
    Pixelate(image::Pixelate),
    Save(image::Save),
}

/// Values and what they make of the drawing.
type Made = (Vec<f32>, Raster);

/// An adjustment being tried out on a layer. The preview is made on another thread.
pub(super) struct Adjust {
    what: &'static Adjustment,
    values: Vec<f32>,
    frame: Id,
    layer: Id,
    /// The layer before.
    art: Raster,
    limit: Option<PaintLimit>,
    all_frames: bool,
    done: Option<Made>,
    job: Option<Receiver<Made>>,
}

pub(super) struct Crop {
    /// The new canvas: left, top, right, bottom.
    pub rect: [f32; 4],
    /// Resizes the drawing instead of cutting it.
    resize: bool,
    size: [u32; 2],
}

pub(super) struct TextTask {
    text: String,
    look: TextLook,
    /// Top middle of the text.
    pub at: [f32; 2],
    pub art: Option<Raster>,
    made: Option<(String, TextLook)>,
    problem: String,
    focus: bool,
}

/// The Reference window: the whole canvas small, or a picture.
#[derive(Default)]
pub(super) struct Reference {
    picture: Option<(egui::TextureHandle, [usize; 2], Vec<u8>)>,
}

fn size_of(ed: &Editor) -> (u32, u32) {
    (ed.seq().width, ed.seq().height)
}

fn active(ed: &Editor) -> Option<Id> {
    ed.project.view.draw.active_layer(&ed.seq().drawing)
}

// ---------------------------------------------------------------------------------
// Doing things to the drawing

/// Puts `art` on a new layer above the active one, and picks that layer.
pub fn add_art(ed: &mut Editor, name: &str, art: Raster) -> bool {
    let mut d = ed.seq().drawing.clone();
    let id = d.add_art_layer(active(ed), (!name.is_empty()).then(|| name.to_string()), current(ed), art, Vec::new());
    let ok = ed.edit(Edit::SetDrawing(d));
    if ok {
        ed.project.view.draw.layer = Some(id);
    }
    ok
}

/// Copies the active layer's drawing (its selected part), here and to the system
/// clipboard as a picture. `cut` also takes it off the layer.
pub fn copy(ed: &mut Editor, paint: &mut Paint, ctx: &egui::Context, cut: bool) {
    let (w, h) = size_of(ed);
    let (Some(layer), fi) = (active(ed), current(ed)) else { return };
    let d = &ed.seq().drawing;
    let Some(f) = d.frames.get(fi) else { return };
    let locked = d.layers.iter().any(|l| l.id == layer && l.locked);
    let looks = f.looks(layer, w, h).map(|r| r.into_owned()).unwrap_or_default();
    let l = lift(&looks, &[], ed.project.view.draw.selected(w, h).map(|s| &**s), w, h);
    let Some(b) = l.raster.bounds() else {
        ed.status = "Nothing is drawn there to copy".into();
        return;
    };
    let rect = [b[0].floor() as i32, b[1].floor() as i32, b[2].ceil() as i32, b[3].ceil() as i32];
    let flat = Flat::of(&l.raster, rect);
    let size = [(rect[2] - rect[0]).max(1) as usize, (rect[3] - rect[1]).max(1) as usize];
    let px: Vec<u8> = (rect[1]..rect[3]).flat_map(|y| (rect[0]..rect[2]).map(move |x| (x, y))).flat_map(|(x, y)| flat.get(x, y)).collect();
    ctx.copy_image(egui::ColorImage::from_rgba_premultiplied(size, &px));
    paint.clip = Some((l.raster, size));
    ed.status = "Copied".into();
    if cut {
        if locked {
            ed.status = "Copied, not cut: the layer is locked".into();
        } else if ed.edit(Edit::SetCel { frame: ed.seq().drawing.frames[fi].id, layer, raster: l.rest, vectors: Some(Vec::new()) }) {
            ed.status = "Cut".into();
        }
    }
}

/// Pastes on a new layer: what was copied here in the same place, or a picture from
/// another program in the middle.
pub fn paste(ed: &mut Editor, paint: &mut Paint, ctx: &egui::Context) {
    let img = ctx.input(|i| {
        i.events.iter().find_map(|e| match e {
            egui::Event::PasteImage(img) => Some(img.clone()),
            _ => None,
        })
    });
    match (img, &paint.clip) {
        (Some(img), clip) if clip.as_ref().is_none_or(|c| c.1 != img.resolution()) => {
            let px: Vec<u8> = img.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
            place_picture(ed, "Picture", img.resolution(), &px);
        }
        (_, Some((r, _))) => {
            let r = r.clone();
            if add_art(ed, "", r) {
                ed.status = "Pasted on a new layer".into();
            }
        }
        _ => ed.status = "Nothing to paste: copy a drawing or a picture first".into(),
    }
}

/// A picture (straight RGBA) on a new layer in the middle, no bigger than the canvas,
/// ready to transform.
pub(super) fn place_picture(ed: &mut Editor, name: &str, size: [usize; 2], rgba: &[u8]) {
    let (w, h) = size_of(ed);
    let (iw, ih) = (size[0] as f32, size[1] as f32);
    if iw < 1.0 || ih < 1.0 {
        return;
    }
    let k = (w as f32 / iw).min(h as f32 / ih).min(1.0);
    let r = Raster::from_rgba(size[0] as u32, size[1] as u32, rgba, 0, 0);
    let r = if k < 1.0 { r.scaled(0.0, 0.0, k, k) } else { r };
    let r = if image::is_pixels(ed) { halos_core::pixel::hardened(&r) } else { r };
    if add_art(ed, name, r.translated(((w as f32 - iw * k) / 2.0).round() as i32, ((h as f32 - ih * k) / 2.0).round() as i32)) {
        ed.project.view.draw.tool = DrawTool::Select;
        ed.status = format!("Added {name} on a new layer");
    }
}

const PICTURES: [&str; 7] = ["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif"];

pub(super) fn open_picture() -> Option<(String, ::image::RgbaImage)> {
    let path = rfd::FileDialog::new().add_filter("Picture", &PICTURES).pick_file()?;
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    Some((name, halos_media::decode::load_image(&path.to_string_lossy())?))
}

fn add_picture(ed: &mut Editor) {
    if let Some((name, img)) = open_picture() {
        let (iw, ih) = img.dimensions();
        place_picture(ed, &name, [iw as usize, ih as usize], img.as_raw());
    }
}

/// Clears the active layer in this frame (or its selected part).
pub fn clear(ed: &mut Editor) {
    let (w, h) = size_of(ed);
    let (Some(layer), fi) = (active(ed), current(ed)) else { return };
    let d = &ed.seq().drawing;
    if let Some(l) = d.layers.iter().find(|l| l.id == layer && l.locked) {
        ed.status = format!("{} is locked", l.name);
        return;
    }
    let Some(f) = d.frames.get(fi) else { return };
    let looks = f.looks(layer, w, h).map(|r| r.into_owned()).unwrap_or_default();
    let rest = lift(&looks, &[], ed.project.view.draw.selected(w, h).map(|s| &**s), w, h).rest;
    ed.edit(Edit::SetCel { frame: f.id, layer, raster: rest, vectors: Some(Vec::new()) });
}

/// Fills the whole active layer (or what's selected) with the color.
pub fn fill_layer(ed: &mut Editor) {
    let (w, h) = size_of(ed);
    let (Some(layer), fi) = (active(ed), current(ed)) else { return };
    let d = &ed.seq().drawing;
    if let Some(l) = d.layers.iter().find(|l| l.id == layer && l.locked) {
        ed.status = format!("{} is locked", l.name);
        return;
    }
    if let Some(l) = d.layers.iter().find(|l| l.id == layer && l.adjust.is_some()) {
        ed.status = format!("{} is an adjustment: pick the picture's layer first", l.name);
        return;
    }
    let Some(f) = d.frames.get(fi) else { return };
    let base = f.looks(layer, w, h).map(|r| r.into_owned()).unwrap_or_default();
    let c = ed.project.view.draw.color;
    let px: Vec<u8> = c.iter().copied().cycle().take((w * h * 4) as usize).collect();
    let mut r = base.under(&Raster::from_rgba(w, h, &px, 0, 0));
    if let Some(l) = ed.project.view.draw.limit(d, fi, layer, w, h) {
        halos_core::paint::limit_change(&base, &mut r, &l);
    }
    let frame = f.id;
    ed.edit(Edit::SetCel { frame, layer, raster: r, vectors: Some(Vec::new()) });
}

/// Runs an adjustment on the active layer at once, with its own settings.
pub fn adjust_now(ed: &mut Editor, paint: &mut Paint, id: &str) {
    start_adjust(ed, paint, id);
    if let Some(Task::Adjust(a)) = paint.task.take() {
        apply_adjust(ed, a);
    }
}

/// Selects everything drawn on the active layer.
pub fn select_contents(ed: &mut Editor, paint: &mut Paint) {
    let (w, h) = size_of(ed);
    let d = &ed.seq().drawing;
    let looks = active(ed).and_then(|l| d.frames.get(current(ed))?.looks(l, w, h));
    let s = looks.map(|r| Selection::of_drawing(&r, w, h));
    if s.is_none() {
        ed.status = "Nothing is drawn on this layer".into();
    }
    paint.select(ed, s);
}

pub fn select_all(ed: &mut Editor, paint: &mut Paint) {
    let (w, h) = size_of(ed);
    paint.select(ed, Some(Selection::all(w, h)));
}

pub fn invert_selection(ed: &mut Editor, paint: &mut Paint) {
    let (w, h) = size_of(ed);
    let s = paint.sharp_selection(ed).map_or_else(|| Selection::all(w, h), |s| s.inverted());
    paint.select(ed, Some(s));
}

pub fn duplicate_layer(ed: &mut Editor) {
    let mut d = ed.seq().drawing.clone();
    if let Some(new) = active(ed).and_then(|l| d.duplicate_layer(l))
        && ed.edit(Edit::SetDrawing(d))
    {
        ed.project.view.draw.layer = Some(new);
    }
}

pub fn merge_down(ed: &mut Editor) {
    let Some(id) = active(ed) else { return };
    let (w, h) = size_of(ed);
    let mut d = ed.seq().drawing.clone();
    if let Some(p) = d.merge_problem(id) {
        ed.status = format!("Can't merge: {p}");
    } else if let Some(left) = d.merge_down(id, w, h)
        && ed.edit(Edit::SetDrawing(d))
    {
        ed.project.view.draw.layer = Some(left);
    }
}

pub fn flatten(ed: &mut Editor) {
    let (w, h) = size_of(ed);
    let mut d = ed.seq().drawing.clone();
    let left = d.flatten(w, h);
    if ed.edit(Edit::SetDrawing(d)) {
        ed.project.view.draw.layer = Some(left);
    }
}

fn change_canvas(ed: &mut Editor, op: CanvasOp) {
    match op.edit(ed.seq()) {
        Ok(e) => {
            if ed.edit(e) {
                ed.project.view.draw.selection = None;
                ed.anim_view.pan = egui::Vec2::ZERO;
            }
        }
        Err(e) => ed.status = e,
    }
}

/// The color to swap to with X: the last other one drawn with.
pub fn swap_color(ed: &mut Editor) {
    let d = &mut ed.project.view.draw;
    let now = [d.color[0], d.color[1], d.color[2]];
    if let Some(o) = d.recent.iter().find(|c| **c != now).copied() {
        // The one left becomes the one to come back to.
        d.recent.retain(|c| *c != now && *c != o);
        d.recent.insert(0, now);
        d.recent.insert(0, o);
        d.color = [o[0], o[1], o[2], d.color[3]];
    }
}

/// How a saved picture of the frame is written.
#[derive(Clone, Copy, PartialEq)]
enum SaveAs {
    Png,
    /// Without the background.
    ClearPng,
    Psd,
}

fn save_frame(ed: &mut Editor, how: SaveAs) {
    let ext = if how == SaveAs::Psd { "psd" } else { "png" };
    let fi = current(ed);
    let name = format!("{} {}.{ext}", ed.project.name, fi + 1);
    let Some(path) = rfd::FileDialog::new().add_filter(if ext == "psd" { "Photoshop" } else { "PNG picture" }, &[ext]).set_file_name(name).save_file() else { return };
    let (w, h) = size_of(ed);
    let d = &ed.seq().drawing;
    let (paper, _) = ed.backdrops.backdrop(&ed.project, &d.background);
    let bytes = match how {
        SaveAs::Png | SaveAs::ClearPng => halos_core::paint::png(&halos_core::canvas_ops::picture(ed.seq(), fi, &paper, how == SaveAs::ClearPng), w, h),
        SaveAs::Psd => halos_core::canvas_ops::psd(ed.seq(), fi, &paper),
    };
    ed.status = match std::fs::write(&path, bytes) {
        Ok(()) => format!("Saved {}", path.display()),
        Err(e) => format!("Can't save {}: {e}", path.display()),
    };
}

// ---------------------------------------------------------------------------------
// Adjusting

pub(super) fn start_adjust(ed: &mut Editor, paint: &mut Paint, id: &str) {
    let Some(what) = adjust::find(id) else { return };
    let (w, h) = size_of(ed);
    let (Some(layer), fi) = (active(ed), current(ed)) else { return };
    let d = &ed.seq().drawing;
    if let Some(l) = d.layers.iter().find(|l| l.id == layer && (l.locked || !d.shows(layer))) {
        ed.status = format!("{} is {}", l.name, if l.locked { "locked" } else { "hidden" });
        return;
    }
    let Some(f) = d.frames.get(fi) else { return };
    let Some(art) = f.looks(layer, w, h).map(|r| r.into_owned()).filter(|r| !r.is_empty()) else {
        ed.status = "Nothing is drawn on this layer to adjust".into();
        return;
    };
    let limit = ed.project.view.draw.limit(d, fi, layer, w, h);
    let frame = f.id;
    ed.playing = false;
    paint.task = Some(Task::Adjust(Adjust { what, values: what.defaults(), frame, layer, art, limit, all_frames: false, done: None, job: None }));
}

impl Adjust {
    /// Takes a finished preview, and starts the next one if the values have moved on.
    fn work(&mut self, ctx: &egui::Context, w: u32, h: u32) {
        if let Some(rx) = &self.job {
            match rx.try_recv() {
                Ok(m) => {
                    self.done = Some(m);
                    self.job = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.job = None,
                Err(_) => return,
            }
        }
        if self.done.as_ref().is_some_and(|d| d.0 == self.values) {
            return;
        }
        let (tx, rx) = channel();
        let (what, v, art, limit, ctx) = (self.what, self.values.clone(), self.art.clone(), self.limit.clone(), ctx.clone());
        let started = std::thread::Builder::new().name("halos-adjust".into()).spawn(move || {
            let r = what.run(&art, w, h, &v, limit.as_ref());
            let _ = tx.send((v, r));
            ctx.request_repaint();
        });
        self.job = started.is_ok().then_some(rx);
    }
}

fn apply_adjust(ed: &mut Editor, a: Adjust) {
    let (w, h) = size_of(ed);
    let s = ed.seq();
    let still = s.drawing.layers.iter().any(|l| l.id == a.layer && l.still);
    let mut edits = Vec::new();
    for (i, f) in s.drawing.frames.iter().enumerate() {
        if f.id != a.frame && (still || !a.all_frames) {
            continue;
        }
        let out = match &a.done {
            Some((v, r)) if *v == a.values && f.id == a.frame => r.clone(),
            _ => {
                let Some(art) = f.looks(a.layer, w, h) else { continue };
                let limit = ed.project.view.draw.limit(&s.drawing, i, a.layer, w, h);
                a.what.run(&art, w, h, &a.values, limit.as_ref())
            }
        };
        edits.push(Edit::SetCel { frame: f.id, layer: a.layer, raster: out, vectors: Some(Vec::new()) });
    }
    if ed.edit(if edits.len() == 1 { edits.remove(0) } else { Edit::Batch(edits) }) {
        ed.status = format!("{} applied", a.what.name);
    }
}

pub(super) fn start_crop(ed: &mut Editor, paint: &mut Paint) {
    let (w, h) = size_of(ed);
    paint.task = Some(Task::Crop(Crop { rect: [0.0, 0.0, w as f32, h as f32], resize: false, size: [w, h] }));
}

pub(super) fn start_text(ed: &mut Editor, paint: &mut Paint) {
    let (w, h) = size_of(ed);
    let size = if image::is_pixels(ed) { (h as f32 / 3.0).clamp(8.0, 64.0).round() } else { (h as f32 / 9.0).clamp(24.0, 400.0).round() };
    let look = TextLook { size, align: 0.5, ..TextLook::default() };
    paint.task = Some(Task::Text(TextTask { text: "Text".into(), look, at: [w as f32 / 2.0, (h as f32 / 2.0 - size * 0.7).round()], art: None, made: None, problem: String::new(), focus: true }));
}

/// Enter: applies what's open. `false` when there's nothing to apply.
pub fn enter(ed: &mut Editor, paint: &mut Paint) -> bool {
    if paint.task.is_some() {
        apply(ed, paint);
        return true;
    }
    paint.pen_close(ed) || paint.close_poly(ed)
}

pub(super) fn apply(ed: &mut Editor, paint: &mut Paint) {
    paint.preview = None;
    match paint.task.take() {
        Some(Task::Adjust(a)) => apply_adjust(ed, a),
        Some(Task::Crop(c)) => {
            let r = c.rect.map(|v| v.round() as i32);
            let op = if c.resize { CanvasOp::Resize(c.size[0], c.size[1]) } else { CanvasOp::Crop(r[0], r[1], (r[2] - r[0]).max(1) as u32, (r[3] - r[1]).max(1) as u32) };
            change_canvas(ed, op);
        }
        Some(Task::Pixelate(p)) => image::pixelate(ed, paint, &p),
        Some(Task::Save(s)) => image::save(ed, &s),
        Some(Task::Text(t)) => {
            if let Some(r) = t.art {
                let name: String = t.text.lines().next().unwrap_or("Text").chars().take(24).collect();
                if add_art(ed, &name, r.translated(t.at[0] as i32, t.at[1] as i32)) {
                    ed.project.view.draw.tool = DrawTool::Select;
                }
            }
        }
        _ => {}
    }
}

/// Before the canvas is drawn: what the open job makes of the drawing.
pub fn prepare(ctx: &egui::Context, ed: &Editor, paint: &mut Paint) {
    let (w, h) = size_of(ed);
    let fi = current(ed);
    match &mut paint.task {
        Some(Task::Adjust(a)) => {
            // Another frame or layer was picked: this one is over.
            if ed.seq().drawing.frames.get(fi).is_none_or(|f| f.id != a.frame) || active(ed) != Some(a.layer) {
                (paint.task, paint.preview) = (None, None);
                return;
            }
            a.work(ctx, w, h);
            let compare = ctx.data(|d| d.get_temp::<bool>(egui::Id::unique("anim_adjust_compare")).unwrap_or(false));
            paint.preview = a.done.as_ref().filter(|_| !compare).map(|(_, r)| Preview { frame: a.frame, layer: a.layer, raster: r.clone() });
        }
        Some(Task::Text(t)) => {
            t.look.color = ed.project.view.draw.color;
            let want = (t.text.clone(), t.look.clone());
            if t.made.as_ref() != Some(&want) {
                match halos_agent::text::draw(&t.text, &t.look, 0.0, 0.0) {
                    Ok(r) => (t.art, t.problem) = (Some(if image::is_pixels(ed) { halos_core::pixel::hardened(&r) } else { r }), String::new()),
                    Err(e) => (t.art, t.problem) = (None, if t.text.trim().is_empty() { String::new() } else { e }),
                }
                t.made = Some(want);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------------
// The bar at the top left

/// A menu row: icon, name, and its shortcut at the right.
pub(super) fn row(ui: &mut egui::Ui, glyph: &str, label: &str, key: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(196.0), 26.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r, CornerRadius::same(5), theme::WIDGET_HOVER);
    }
    let c = if resp.hovered() { Color32::WHITE } else { theme::TEXT };
    p.text(pos2(r.left() + 15.0, r.center().y), Align2::CENTER_CENTER, glyph, FontId::proportional(15.0), c);
    p.text(pos2(r.left() + 32.0, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(13.0), c);
    p.text(pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, key, FontId::proportional(11.0), theme::TEXT_DIM);
    resp
}

/// A menu row with a check mark while `on`.
pub(super) fn check(ui: &mut egui::Ui, glyph: &str, label: &str, on: bool) -> bool {
    row(ui, glyph, label, if on { icon::CHECK } else { "" }).clicked()
}

pub(super) fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text.to_uppercase()).size(10.0).strong().color(theme::TEXT_DIM));
}

/// How far over the canvas's bottom edge the bars float.
pub(super) const TRAY_FROM_BOTTOM: f32 = 12.0;

pub fn top_bar(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, canvas: Rect) {
    let pos = pos2(canvas.left() + 12.0, canvas.top() + 12.0);
    egui::Area::new(egui::Id::unique("anim_top_bar")).order(egui::Order::Middle).fixed_pos(pos).show(ui.ctx(), |ui| {
        bar_frame().show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                let r = round_button(ui, icon::WRENCH, false).on_hover_text("Actions: add, canvas, share");
                egui::Popup::menu(&r).gap(10.0).show(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    menu_scroll(canvas).show(ui, |ui| actions_menu(ui, ed, paint));
                });
                let tool = ed.project.view.draw.tool;
                let on = matches!(tool, DrawTool::Liquify | DrawTool::Clone) || matches!(paint.task, Some(Task::Adjust(_)));
                let r = round_button(ui, icon::MAGIC_WAND, on).on_hover_text("Adjustments: color, blur, liquify, clone");
                egui::Popup::menu(&r).gap(10.0).show(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    menu_scroll(canvas).show(ui, |ui| adjust_menu(ui, ed, paint));
                });
                if round_button(ui, icon::LASSO, tool == DrawTool::Lasso).on_hover_text("Select part of the drawing  (L)").clicked() {
                    toggle_tool(ed, paint, DrawTool::Lasso);
                }
                if round_button(ui, icon::BOUNDING_BOX, tool == DrawTool::Select).on_hover_text("Transform: move, turn, resize, distort, warp  (V)").clicked() {
                    toggle_tool(ed, paint, DrawTool::Select);
                }
                divider(ui);
                let open = ed.project.view.draw.frames_open;
                let tip = if open { "Hide the frames: draw a single picture" } else { "Animate: show the frames" };
                if !image::is_image(ed) && !super::cast::is(ed) && round_button(ui, icon::FILM_STRIP, open).on_hover_text(tip).clicked() {
                    ed.project.view.draw.frames_open = !open;
                }
                let tray = ed.project.view.draw.tray_open;
                let tip = if tray { "Hide the Tray" } else { "Show the Tray" };
                if round_button(ui, icon::SQUARE_HALF_BOTTOM, tray).on_hover_text(tip).clicked() {
                    ed.project.view.draw.tray_open = !tray;
                }
                divider(ui);
                // Always in the same place, whatever the tool.
                undo_buttons(ui, ed, paint);
                if !image::is_image(ed) {
                    divider(ui);
                    super::cast::button(ui, ed, paint, canvas);
                }
            });
        });
    });
}

/// Undo and redo.
pub(super) fn undo_buttons(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    for (glyph, tip, can, action) in [
        (icon::ARROW_U_UP_LEFT, "Undo  (Ctrl+Z, or tap with two fingers)", ed.history.can_undo(), Action::Undo),
        (icon::ARROW_U_UP_RIGHT, "Redo  (Ctrl+Y, or tap with three fingers)", ed.history.can_redo(), Action::Redo),
    ] {
        let r = ui.add_enabled_ui(can, |ui| round_button(ui, glyph, false)).inner;
        if r.on_hover_text(tip).on_disabled_hover_text(tip).clicked() {
            if action == Action::Redo {
                ed.redo();
            } else if !paint.pen_back(ed, true) {
                ed.undo();
            }
        }
    }
}

/// A menu as tall as it needs, up to the canvas's height.
pub(super) fn menu_scroll(canvas: Rect) -> egui::ScrollArea {
    let h = (canvas.height() - 90.0).max(160.0);
    egui::ScrollArea::vertical().max_height(h).min_scrolled_height(h)
}

/// Picks a tool, or puts it down again for the one used before.
pub fn toggle_tool(ed: &mut Editor, paint: &mut Paint, tool: DrawTool) {
    let d = &mut ed.project.view.draw;
    d.tool = if d.tool == tool { paint.opt.last_tool } else { tool };
}

fn actions_menu(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    ui.set_width(214.0);
    let (picture, pixels) = (image::is_image(ed), image::is_pixels(ed));
    if picture {
        image::file_rows(ui, ed, paint);
    }
    heading(ui, "Add");
    if row(ui, icon::IMAGE, "Picture…", "").clicked() {
        add_picture(ed);
    }
    if row(ui, icon::TEXT_T, "Text", "").clicked() {
        start_text(ed, paint);
    }
    let ctx = ui.ctx().clone();
    if row(ui, icon::SCISSORS, "Cut", "Ctrl+X").clicked() {
        copy(ed, paint, &ctx, true);
    }
    if row(ui, icon::COPY, "Copy", "Ctrl+C").clicked() {
        copy(ed, paint, &ctx, false);
    }
    if row(ui, icon::CLIPBOARD_TEXT, "Paste", "Ctrl+V").clicked() {
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
    }
    heading(ui, "Canvas");
    if row(ui, icon::CROP, "Crop & Resize", "").clicked() {
        start_crop(ed, paint);
    }
    for (glyph, label, op) in [(icon::FLIP_HORIZONTAL, "Flip Horizontal", CanvasOp::FlipAcross), (icon::FLIP_VERTICAL, "Flip Vertical", CanvasOp::FlipDown), (icon::ARROW_CLOCKWISE, "Turn Right", CanvasOp::TurnRight), (icon::ARROW_COUNTER_CLOCKWISE, "Turn Left", CanvasOp::TurnLeft)] {
        if row(ui, glyph, label, "").clicked() {
            change_canvas(ed, op);
        }
    }
    if check(ui, icon::GRID_FOUR, "Drawing Guide", ed.seq().drawing.guides.kind != GuideKind::Off) {
        if ed.seq().drawing.guides.kind == GuideKind::Off {
            let mut d = ed.seq().drawing.clone();
            d.guides.kind = GuideKind::Grid;
            ed.edit(Edit::SetDrawing(d));
        }
        paint.task = Some(Task::Guide);
    }
    if check(ui, icon::PICTURE_IN_PICTURE, "Reference", paint.reference.is_some()) {
        paint.reference = if paint.reference.is_some() { None } else { Some(Reference::default()) };
    }
    if check(ui, icon::SWAP, "Mirror the View", ed.anim_view.flip) {
        ed.anim_view.flip = !ed.anim_view.flip;
    }
    if pixels && check(ui, icon::GRID_NINE, "Lines Between Pixels", !paint.opt.no_grid) {
        paint.opt.no_grid = !paint.opt.no_grid;
    }
    if !picture {
        heading(ui, "Save this frame");
        if row(ui, icon::FILE_PNG, "PNG…", "").clicked() {
            save_frame(ed, SaveAs::Png);
        }
        if row(ui, icon::CHECKERBOARD, "PNG, No Background…", "").clicked() {
            save_frame(ed, SaveAs::ClearPng);
        }
        if row(ui, icon::STACK, "Photoshop, with Layers…", "").clicked() {
            save_frame(ed, SaveAs::Psd);
        }
    }
    if pixels {
        return;
    }
    heading(ui, "Drawing");
    let d = &mut ed.project.view.draw;
    if check(ui, icon::SHAPES, "QuickShape: hold to tidy", d.quick_shape) {
        d.quick_shape = !d.quick_shape;
    }
    if check(ui, icon::ERASER, "Eraser uses the brush", d.textured_eraser) {
        d.textured_eraser = !d.textured_eraser;
    }
}

fn adjust_menu(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    ui.set_width(214.0);
    heading(ui, "Brushes");
    let (photo, pixels) = (photo::editing(ed), image::is_pixels(ed));
    // What the Tray has isn't listed again.
    let brushes: &[_] = if photo {
        &[(DrawTool::Liquify, icon::WAVES, "Liquify"), (DrawTool::Smudge, icon::HAND_POINTING, "Smudge"), (DrawTool::Blur, icon::DROP_HALF, "Blur"), (DrawTool::Fill, icon::PAINT_BUCKET, "Fill"), (DrawTool::Shape, icon::SHAPES, "Shapes")]
    } else {
        &[(DrawTool::Liquify, icon::WAVES, "Liquify"), (DrawTool::Clone, icon::STAMP, "Clone"), (DrawTool::Heal, icon::BANDAIDS, "Heal"), (DrawTool::Touch, icon::SUN, "Touch Up")]
    };
    for &(tool, glyph, label) in brushes {
        if tool != DrawTool::Clone && pixels {
            continue;
        }
        if check(ui, glyph, label, ed.project.view.draw.tool == tool) {
            ed.project.view.draw.tool = tool;
        }
    }
    if image::is_image(ed) && !photo && !pixels {
        photo::fix_rows(ui, ed, paint);
    }
    let mut group = "";
    // For photos the color ones are layers, in the column on the right.
    for a in adjust::all().iter().filter(|a| !photo || !a.is_layer()) {
        if a.group != group {
            group = a.group;
            heading(ui, group);
        }
        if row(ui, adjust_icon(a.id), a.name, "").clicked() {
            start_adjust(ed, paint, a.id);
        }
    }
}

pub(super) fn adjust_icon(id: &str) -> &'static str {
    match id {
        "hsb" => icon::PALETTE,
        "light" => icon::SUN,
        "temperature_tint" => icon::THERMOMETER,
        "vibrance" => icon::DROP,
        "color_balance" => icon::SLIDERS_HORIZONTAL,
        "curves" => icon::BEZIER_CURVE,
        "levels" => icon::FADERS,
        "brightness_contrast" | "invert" => icon::CIRCLE_HALF,
        "gradient_map" => icon::GRADIENT,
        "black_white" => icon::CHECKERBOARD,
        "line_art" => icon::PENCIL_LINE,
        "gaussian_blur" | "directional_blur" | "radial_blur" | "spin_blur" => icon::DROP_HALF,
        "sharpen" => icon::TARGET,
        "pixelate" | "posterize" | "film_grain" => icon::GRID_NINE,
        "glow" => icon::SPARKLE,
        "wave" => icon::WAVE_SINE,
        "drop_shadow" => icon::SELECTION_BACKGROUND,
        "outline" => icon::BOUNDING_BOX,
        "reduce_colors" => icon::SWATCHES,
        _ => icon::DROP,
    }
}

// ---------------------------------------------------------------------------------
// Options over the Tray

/// A rounded button with a name, lit while `on`. With no name it's just the icon.
pub(super) fn pill(ui: &mut egui::Ui, glyph: &str, label: &str, on: bool) -> egui::Response {
    let font = FontId::proportional(12.5);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, Color32::WHITE);
    let icon_w = if glyph.is_empty() { 0.0 } else { 18.0 };
    let gap = if label.is_empty() || glyph.is_empty() { 0.0 } else { 3.0 };
    let (r, resp) = ui.allocate_exact_size(vec2(icon_w + gap + galley.size().x + if label.is_empty() { 12.0 } else { 18.0 }, 28.0), Sense::click());
    let p = ui.painter();
    let fill = if on {
        theme::ACCENT_SOFT
    } else if resp.hovered() {
        theme::WIDGET_HOVER
    } else {
        Color32::TRANSPARENT
    };
    p.rect_filled(r, CornerRadius::same(14), fill);
    let c = if on || resp.hovered() { Color32::WHITE } else { theme::TEXT };
    let x = r.left() + if label.is_empty() { 6.0 } else { 9.0 };
    p.text(pos2(x + icon_w / 2.0, r.center().y), Align2::CENTER_CENTER, glyph, FontId::proportional(15.0), c);
    p.galley_with_override_text_color(pos2(x + icon_w + gap, r.center().y - galley.size().y / 2.0), galley, c);
    resp
}

pub(super) fn accent_button(ui: &mut egui::Ui, label: &str) -> bool {
    ui.add(egui::Button::new(RichText::new(label).color(Color32::WHITE)).fill(theme::ACCENT).min_size(vec2(64.0, 26.0))).clicked()
}

/// A named number: drag it, or click to type.
pub(super) fn number(ui: &mut egui::Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, unit: &str, tip: &str) -> bool {
    ui.label(RichText::new(label).color(theme::TEXT_DIM).size(12.5));
    ui.add(egui::DragValue::new(v).range(range).speed(0.5).fixed_decimals(0).suffix(unit)).on_hover_text(tip).changed()
}

/// The options of the tool in use, or the job that's open, above the Tray. Returns where
/// they are, if there are any.
pub fn options(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, canvas: Rect, tray: f32) -> Option<Rect> {
    let tool = ed.project.view.draw.tool;
    let show = paint.task.is_some() || matches!(tool, DrawTool::Lasso | DrawTool::Select | DrawTool::Fill | DrawTool::Liquify | DrawTool::Clone | DrawTool::Heal | DrawTool::Touch | DrawTool::Pen) || image::has_options(ed) || photo::masked(ed).is_some();
    if !show || ed.playing {
        return None;
    }
    let pos = pos2(canvas.center().x, canvas.bottom() - 12.0 - (TRAY_H + 8.0) * tray);
    // One area per kind, so a wide panel doesn't pass its size on to a narrow one.
    let kind = match &paint.task {
        Some(Task::Adjust(_)) => "adjust",
        Some(Task::Crop(_)) => "crop",
        Some(Task::Text(_)) => "text",
        Some(Task::Guide) => "guide",
        Some(Task::Pixelate(_)) => "pixelate",
        Some(Task::Save(_)) => "save",
        None => image::options_name(ed),
    };
    let mask = photo::masked(ed).filter(|_| paint.task.is_none());
    let shown = egui::Area::new(egui::Id::unique(("anim_options", kind, mask.is_some()))).order(egui::Order::Middle).pivot(Align2::CENTER_BOTTOM).fixed_pos(pos).constrain_to(canvas).show(ui.ctx(), |ui| {
        bar_frame().show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(3.0, 5.0);
            match &paint.task {
                Some(Task::Adjust(_)) => adjust_panel(ui, ed, paint),
                Some(Task::Crop(_)) => crop_panel(ui, ed, paint),
                Some(Task::Text(_)) => text_panel(ui, ed, paint),
                Some(Task::Guide) => guide_panel(ui, ed, paint),
                Some(Task::Pixelate(_)) => image::pixelate_panel(ui, ed, paint),
                Some(Task::Save(_)) => image::save_panel(ui, ed, paint),
                None => {
                    ui.horizontal(|ui| {
                        if let Some(l) = mask {
                            photo::mask_pills(ui, ed, l);
                            if matches!(tool, DrawTool::Brush | DrawTool::Eraser | DrawTool::Blur | DrawTool::Smudge) && !image::is_pixels(ed) {
                                return;
                            }
                            divider(ui);
                        }
                        match tool {
                        DrawTool::Lasso => lasso_options(ui, ed, paint),
                        DrawTool::Select => transform_options(ui, ed, paint),
                        DrawTool::Fill => fill_options(ui, ed),
                        DrawTool::Liquify => liquify_options(ui, ed, paint),
                        DrawTool::Shape => image::shape_options(ui, ed),
                        DrawTool::Gradient => image::gradient_options(ui, ed),
                        DrawTool::Brush | DrawTool::Eraser => image::pen_options(ui, ed),
                        DrawTool::Touch => photo::touch_pills(ui, ed),
                        DrawTool::Pen => super::pen::options(ui, ed, paint),
                        DrawTool::Heal => {
                            ui.add_space(6.0);
                            ui.label(RichText::new("Paint over what should go").color(theme::TEXT_DIM));
                            ui.add_space(6.0);
                        }
                        _ => {
                            let set = ed.project.view.draw.clone_from.is_some();
                            ui.add_space(6.0);
                            ui.label(RichText::new(if set { "Alt+click to copy from another spot" } else { "Click the spot to copy from" }).color(theme::TEXT_DIM));
                            if set && pill(ui, icon::TARGET, "New Spot", false).clicked() {
                                ed.project.view.draw.clone_from = None;
                            }
                        }
                        }
                    });
                }
            }
        });
    });
    Some(shown.response.rect)
}

fn lasso_options(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    for k in LassoKind::ALL {
        let (glyph, tip) = match k {
            LassoKind::Automatic => (icon::MAGIC_WAND, "Automatic: click a color, drag sideways for more or less"),
            LassoKind::Freehand => (icon::LASSO, "Freehand: draw around it, or click corners"),
            LassoKind::Rectangle => (icon::RECTANGLE, "Rectangle (Shift: square)"),
            LassoKind::Ellipse => (icon::CIRCLE, "Ellipse (Shift: circle)"),
        };
        if pill(ui, glyph, "", ed.project.view.draw.lasso == k).on_hover_text(tip).clicked() {
            ed.project.view.draw.lasso = k;
        }
    }
    divider(ui);
    for (j, glyph, tip) in [(Join::Replace, icon::SELECTION, "New selection"), (Join::Add, icon::SELECTION_PLUS, "Add  (hold Shift)"), (Join::Remove, icon::SUBTRACT, "Take away  (hold Alt)"), (Join::Intersect, icon::INTERSECT, "Keep the overlap")] {
        if pill(ui, glyph, "", paint.opt.join == j).on_hover_text(tip).clicked() {
            paint.opt.join = j;
        }
    }
    divider(ui);
    if pill(ui, icon::SELECTION_INVERSE, "", false).on_hover_text("Invert the selection").clicked() {
        invert_selection(ed, paint);
    }
    let any = ed.project.view.draw.selection.is_some();
    let mut f = paint.opt.feather;
    if number(ui, "Feather", &mut f, 0.0..=200.0, " px", "Softens the selection's edge") {
        paint.opt.feather = f;
        let s = paint.sharp_selection(ed).map(|s| (*s).clone());
        paint.select(ed, s);
    }
    ui.add_enabled_ui(any, |ui| {
        let ctx = ui.ctx().clone();
        if pill(ui, icon::COPY, "", false).on_hover_text("Copy to a new layer").clicked() {
            copy(ed, paint, &ctx, false);
            if let Some((r, _)) = paint.clip.clone() {
                add_art(ed, "", r);
            }
        }
        if pill(ui, icon::PAINT_BUCKET, "", false).on_hover_text("Fill with the color").clicked() {
            fill_layer(ed);
        }
        if pill(ui, icon::ERASER, "", false).on_hover_text("Erase what's selected  (Del)").clicked() {
            clear(ed);
        }
        if pill(ui, icon::SELECTION_SLASH, "", false).on_hover_text("Deselect  (Ctrl+D)").clicked() {
            paint.select(ed, None);
        }
    });
}

fn transform_options(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    for (m, label, tip) in [(XfMode::Free, "Freeform", "Corners and sides pull freely (Shift keeps proportions)"), (XfMode::Uniform, "Uniform", "Keeps proportions"), (XfMode::Distort, "Distort", "Drag each corner on its own"), (XfMode::Warp, "Warp", "Bend it with a net of points")] {
        if pill(ui, "", label, paint.opt.xf == m).on_hover_text(tip).clicked() {
            paint.set_xf_mode(m);
        }
    }
    divider(ui);
    let fi = current(ed);
    let quarter = std::f32::consts::FRAC_PI_4;
    for (glyph, tip, what) in [
        (icon::FLIP_HORIZONTAL, "Flip horizontal", TransformBy::Flip { across: true }),
        (icon::FLIP_VERTICAL, "Flip vertical", TransformBy::Flip { across: false }),
        (icon::ARROW_COUNTER_CLOCKWISE, "Turn left 45°", TransformBy::Turn(-quarter)),
        (icon::ARROW_CLOCKWISE, "Turn right 45°", TransformBy::Turn(quarter)),
        (icon::FRAME_CORNERS, "Fit the canvas", TransformBy::Fit),
        (icon::ARROW_U_UP_LEFT, "Back to how it was", TransformBy::Undo),
    ] {
        if pill(ui, glyph, "", false).on_hover_text(tip).clicked() {
            paint.transform_by(ed, fi, what);
        }
    }
    divider(ui);
    if pill(ui, icon::MAGNET, "", paint.opt.snap).on_hover_text("Snap to the canvas's middle and edges").clicked() {
        paint.opt.snap = !paint.opt.snap;
    }
}

fn fill_options(ui: &mut egui::Ui, ed: &mut Editor) {
    ui.add_space(6.0);
    let pixels = image::is_pixels(ed);
    let o = ed.project.view.draw.fill_options_mut(pixels);
    number(ui, "Tolerance", &mut o.tolerance, 0.0..=100.0, "%", "How different a color may be and still be filled. Or drag sideways after clicking the canvas");
    if pill(ui, icon::SWATCHES, "Everywhere", o.similar).on_hover_text("Every spot of that color on the layer changes, not only the area you click").clicked() {
        o.similar = !o.similar;
    }
    let mut gap = o.gap as f32;
    if !pixels && !o.similar && number(ui, "Close gaps", &mut gap, 0.0..=GAP_MAX as f32, " px", "Breaks in the lines up to this wide don't let color out") {
        o.gap = gap as u32;
    }
    ui.add_space(2.0);
    if pill(ui, icon::STACK, "All Layers", o.all_layers).on_hover_text("Lines on any layer stop the color, not only the reference layers").clicked() {
        o.all_layers = !o.all_layers;
    }
    if pill(ui, icon::PAINT_BUCKET, "Fill Layer", false).on_hover_text("Fill the whole layer, or what's selected").clicked() {
        fill_layer(ed);
    }
}

fn liquify_options(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    let now = &mut ed.project.view.draw.liquify;
    egui::ComboBox::from_id_salt("anim_liquify").width(120.0).selected_text(now.label()).show_ui(ui, |ui| {
        for m in LiquifyMode::ALL {
            ui.selectable_value(now, m, m.label());
        }
    });
    ui.add_space(6.0);
    number(ui, "Strength", &mut paint.opt.strength, 1.0..=100.0, "%", "How hard it pushes");
    ui.add_space(6.0);
    if pill(ui, icon::CHECK, "Done", false).clicked() {
        ed.project.view.draw.tool = paint.opt.last_tool;
    }
}

/// Cancel and Apply, at the right end of a panel.
fn apply_row(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, more: impl FnOnce(&mut egui::Ui, &mut Paint)) {
    ui.horizontal(|ui| {
        more(ui, paint);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if accent_button(ui, "Apply") {
                apply(ed, paint);
            }
            if ui.add(egui::Button::new("Cancel").min_size(vec2(60.0, 26.0))).clicked() {
                (paint.task, paint.preview) = (None, None);
            }
        });
    });
}

/// An adjustment's settings, one under the other. True while one is being dragged.
pub(super) fn sliders(ui: &mut egui::Ui, what: &Adjustment, values: &mut [f32], width: f32) -> bool {
    use halos_effects::Kind;
    let mut dragging = false;
    egui::Grid::new(("anim_adjust", what.id)).num_columns(2).spacing([10.0, 5.0]).show(ui, |ui| {
        ui.spacing_mut().slider_width = width;
        for (i, s) in what.params.iter().enumerate() {
            if matches!(s.kind, Kind::Color(1 | 2)) {
                continue;
            }
            let name = if matches!(s.kind, Kind::Color(_)) { s.name.trim_end_matches("Red").trim_end_matches(['(', ' ']).trim() } else { s.name };
            ui.label(RichText::new(if name.is_empty() { "Color" } else { name }).color(theme::TEXT_DIM));
            match s.kind {
                Kind::Number => {
                    let step = if s.max - s.min <= 10.0 { 2 } else { 0 };
                    let r = ui.add(egui::Slider::new(&mut values[i], s.min..=s.max).suffix(s.unit).fixed_decimals(step));
                    dragging |= r.dragged();
                    if r.double_clicked() {
                        values[i] = s.default;
                    }
                }
                Kind::Toggle => {
                    let mut on = values[i] > 0.5;
                    if ui.checkbox(&mut on, "").changed() {
                        values[i] = f32::from(on);
                    }
                }
                Kind::Choice(o) => {
                    let mut k = (values[i].max(0.0) as usize).min(o.len().saturating_sub(1));
                    egui::ComboBox::from_id_salt(("anim_adjust_choice", i)).selected_text(o[k]).show_index(ui, &mut k, o.len(), |k| o[k]);
                    values[i] = k as f32;
                }
                Kind::Color(_) => {
                    let mut c = [0, 1, 2].map(|k| values[i + k].clamp(0.0, 255.0) as u8);
                    if ui.color_edit_button_srgb(&mut c).changed() {
                        (0..3).for_each(|k| values[i + k] = c[k] as f32);
                    }
                }
            }
            ui.end_row();
        }
    });
    dragging
}

fn adjust_panel(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    ui.set_width(330.0);
    let many = ed.seq().drawing.frames.len() > 1;
    if let Some(Task::Adjust(a)) = &mut paint.task {
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(RichText::new(format!("{}  {}", adjust_icon(a.what.id), a.what.name)).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let r = ui.add(egui::Button::new(icon::EYE).frame(false).sense(Sense::click_and_drag())).on_hover_text("Hold to see it without");
                ui.data_mut(|d| d.insert_temp(egui::Id::unique("anim_adjust_compare"), r.is_pointer_button_down_on()));
                if ui.add(egui::Button::new(icon::ARROW_COUNTER_CLOCKWISE).frame(false)).on_hover_text("Reset").clicked() {
                    a.values = a.what.defaults();
                }
            });
        });
        egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
            sliders(ui, a.what, &mut a.values, 140.0);
        });
    }
    apply_row(ui, ed, paint, |ui, paint| {
        if let Some(Task::Adjust(a)) = &mut paint.task
            && many
        {
            ui.add_space(6.0);
            ui.checkbox(&mut a.all_frames, "All frames").on_hover_text("Adjust this layer on every frame");
        }
    });
}

fn crop_panel(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    ui.set_width(430.0);
    let (w, h) = size_of(ed);
    let least = halos_core::canvas_ops::canvas_min(ed.seq());
    apply_row(ui, ed, paint, |ui, paint| {
        let Some(Task::Crop(c)) = &mut paint.task else { return };
        ui.add_space(6.0);
        let mut v = if c.resize { c.size } else { [(c.rect[2] - c.rect[0]).round() as u32, (c.rect[3] - c.rect[1]).round() as u32] };
        let was = v;
        for (k, name) in ["W", "H"].into_iter().enumerate() {
            ui.label(RichText::new(name).color(theme::TEXT_DIM));
            ui.add(egui::DragValue::new(&mut v[k]).range(least..=CANVAS_MAX).speed(2.0).suffix(" px"));
        }
        if v != was {
            if c.resize {
                // The canvas keeps its proportions.
                let k = if v[0] != was[0] { v[0] as f32 / w as f32 } else { v[1] as f32 / h as f32 };
                c.size = [w, h].map(|s| ((s as f32 * k).round() as u32).clamp(least, CANVAS_MAX));
            } else {
                // Grows and shrinks around its middle.
                for k in 0..2 {
                    let m = (c.rect[k] + c.rect[k + 2]) / 2.0;
                    if v[k] != was[k] {
                        c.rect[k] = (m - v[k] as f32 / 2.0).round();
                        c.rect[k + 2] = c.rect[k] + v[k] as f32;
                    }
                }
            }
        }
        if pill(ui, icon::RESIZE, "Resize Drawing", c.resize).on_hover_text("Make everything bigger or smaller, instead of cutting it").clicked() {
            c.resize = !c.resize;
            (c.rect, c.size) = ([0.0, 0.0, w as f32, h as f32], [w, h]);
        }
    });
}

fn text_panel(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    ui.set_width(380.0);
    if let Some(Task::Text(t)) = &mut paint.task {
        let te = ui.add(egui::TextEdit::multiline(&mut t.text).desired_rows(2).desired_width(f32::INFINITY).hint_text("Type here"));
        if std::mem::take(&mut t.focus) {
            te.request_focus();
        }
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("anim_text_font").width(140.0).selected_text(&t.look.font).show_ui(ui, |ui| {
                for f in halos_core::fonts::installed() {
                    if ui.selectable_label(t.look.font == f, f).clicked() {
                        t.look.font = f.to_string();
                    }
                }
            });
            ui.add(egui::DragValue::new(&mut t.look.size).range(4.0..=2000.0).speed(1.0).fixed_decimals(0).suffix(" px")).on_hover_text("Size");
            if pill(ui, icon::TEXT_B, "", t.look.bold).on_hover_text("Bold").clicked() {
                t.look.bold = !t.look.bold;
            }
            if pill(ui, icon::TEXT_ITALIC, "", t.look.italic).on_hover_text("Italic").clicked() {
                t.look.italic = !t.look.italic;
            }
            for (a, glyph) in [(0.0, icon::TEXT_ALIGN_LEFT), (0.5, icon::TEXT_ALIGN_CENTER), (1.0, icon::TEXT_ALIGN_RIGHT)] {
                if pill(ui, glyph, "", t.look.align == a).clicked() {
                    t.look.align = a;
                }
            }
        });
        if !t.problem.is_empty() {
            ui.label(RichText::new(&t.problem).size(11.0).color(theme::TEXT_DIM));
        }
    }
    apply_row(ui, ed, paint, |ui, _| {
        ui.add_space(6.0);
        ui.label(RichText::new("Drag it on the canvas").size(11.5).color(theme::TEXT_DIM));
    });
}

fn guide_panel(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    let was = ed.seq().drawing.guides.clone();
    let mut g: Guides = was.clone();
    ui.horizontal(|ui| {
        for k in GuideKind::ALL {
            let glyph = match k {
                GuideKind::Off => icon::X,
                GuideKind::Grid => icon::GRID_FOUR,
                GuideKind::Isometric => icon::CUBE,
                GuideKind::Perspective => icon::PERSPECTIVE,
                GuideKind::Symmetry => icon::BUTTERFLY,
            };
            if pill(ui, glyph, k.label(), g.kind == k).clicked() {
                g.kind = k;
            }
        }
        divider(ui);
        if pill(ui, icon::CHECK, "Done", false).clicked() {
            paint.task = None;
        }
    });
    if g.kind != GuideKind::Off {
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            match g.kind {
                GuideKind::Symmetry => {
                    for s in Symmetry::ALL {
                        if pill(ui, "", s.label(), g.symmetry == s).clicked() {
                            g.symmetry = s;
                        }
                    }
                    if pill(ui, icon::ARROW_CLOCKWISE, "", g.rotational).on_hover_text("Turn the copies instead of mirroring them").clicked() {
                        g.rotational = !g.rotational;
                    }
                }
                GuideKind::Perspective => {
                    let n = g.vanishing.len();
                    ui.label(RichText::new(format!("{n} vanishing point{}", if n == 1 { "" } else { "s" })).color(theme::TEXT_DIM));
                    if n < 3 && pill(ui, icon::PLUS, "", false).on_hover_text("Add a point, then drag it").clicked() {
                        g.vanishing.push([[0.5, 0.5], [0.85, 0.5], [0.5, 0.9]][n]);
                    }
                    if n > 1 && pill(ui, icon::MINUS, "", false).on_hover_text("Remove the last point").clicked() {
                        g.vanishing.pop();
                    }
                }
                _ => {
                    number(ui, "Size", &mut g.size, 4.0..=2000.0, " px", "Space between the lines");
                }
            }
            ui.add_space(6.0);
            number(ui, "Lines", &mut g.opacity, 0.0..=100.0, "%", "How strong the lines show");
            ui.color_edit_button_srgb(&mut g.color);
            let tip = if g.kind == GuideKind::Symmetry { "Strokes are mirrored" } else { "Strokes follow the lines" };
            if pill(ui, icon::MAGNET, "Assist", g.assist).on_hover_text(tip).clicked() {
                g.assist = !g.assist;
            }
        });
    }
    if g != was {
        let mut d = ed.seq().drawing.clone();
        d.guides = g;
        ed.edit_merging(Edit::SetDrawing(d), Some(0x0047_5550));
    }
}

// ---------------------------------------------------------------------------------
// Reference window

pub fn reference_window(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, canvas: Rect) {
    let Some(mut r) = paint.reference.take() else { return };
    let mut open = true;
    let at = pos2(canvas.left() + 70.0, canvas.bottom() - 260.0);
    egui::Window::new("Reference").id(egui::Id::unique("anim_reference")).open(&mut open).collapsible(false).default_pos(at).default_size([250.0, 180.0]).min_size([140.0, 110.0]).constrain_to(canvas).show(ui.ctx(), |ui| {
        ui.horizontal(|ui| {
            if ui.selectable_label(r.picture.is_none(), "Canvas").clicked() {
                r.picture = None;
            }
            if ui.selectable_label(r.picture.is_some(), "Picture…").clicked()
                && let Some((_, img)) = open_picture()
            {
                // No bigger than a texture can be.
                let img = if img.width().max(img.height()) > 4096 { ::image::imageops::thumbnail(&img, (img.width() * 4096 / img.width().max(img.height())).max(1), (img.height() * 4096 / img.width().max(img.height())).max(1)) } else { img };
                let size = [img.width() as usize, img.height() as usize];
                let tex = ui.ctx().load_texture("anim_reference", egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR);
                r.picture = Some((tex, size, img.into_raw()));
            }
        });
        let (w, h) = size_of(ed);
        let (iw, ih) = r.picture.as_ref().map_or((w as f32, h as f32), |p| (p.1[0] as f32, p.1[1] as f32));
        let (space, resp) = ui.allocate_exact_size(ui.available_size().max(vec2(80.0, 60.0)), Sense::click_and_drag());
        let k = (space.width() / iw).min(space.height() / ih);
        let page = Rect::from_center_size(space.center(), vec2(iw * k, ih * k));
        let p = ui.painter_at(space);
        let fi = current(ed);
        match &r.picture {
            Some((tex, ..)) => {
                p.image(tex.id(), page, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            None => {
                let pg = Page::flat(page, w);
                ed.backdrops.paint(ui.ctx(), &p, &ed.project, pg.corners(), &ed.seq().drawing.background, [w, h]);
                paint.draw(ui.ctx(), &ui.painter_at(page), ed, fi, pg, true, false);
            }
        }
        // Pressing on it picks the color there.
        if let Some(q) = resp.interact_pointer_pos().filter(|q| page.contains(*q)) {
            let c = (q - page.min) / k;
            let color = match &r.picture {
                Some((_, size, px)) => {
                    let i = ((c.y as usize).min(size[1] - 1) * size[0] + (c.x as usize).min(size[0] - 1)) * 4;
                    Some([px[i], px[i + 1], px[i + 2]])
                }
                None => color_under(ed, fi, c.to_pos2()),
            };
            if let Some(c) = color {
                let old = ed.project.view.draw.color[3];
                ed.project.view.draw.color = [c[0], c[1], c[2], old];
            }
        }
        resp.on_hover_text("Click to pick a color");
    });
    if open {
        paint.reference = Some(r);
    }
}

// ---------------------------------------------------------------------------------
// Blend modes

/// The blend mode list, in Procreate's groups.
pub fn blend_menu(ui: &mut egui::Ui, now: LayerBlend) -> Option<LayerBlend> {
    let mut new = None;
    egui::ComboBox::from_id_salt("anim_blend").width(118.0).height(420.0).selected_text(now.label()).show_ui(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        for (i, (_, range)) in LayerBlend::GROUPS.into_iter().enumerate() {
            if i > 0 {
                ui.separator();
            }
            for b in &LayerBlend::ALL[range] {
                if ui.selectable_label(*b == now, b.label()).clicked() {
                    new = Some(*b);
                }
            }
        }
    });
    new
}

/// A thin line under a picked tab or color.
pub(super) fn ring(p: &egui::Painter, c: egui::Pos2, r: f32, on: bool) {
    p.circle_stroke(c, r, Stroke::new(if on { 2.0 } else { 1.0 }, if on { Color32::WHITE } else { theme::BORDER }));
}

