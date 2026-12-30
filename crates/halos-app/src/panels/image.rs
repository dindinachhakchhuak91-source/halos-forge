//! What only the Image workspace has. It is the Animation workspace's canvas with one
//! picture on it, plus: a page to start from, the Edit | Paint | Pixel Art switch (pixel
//! art has a canvas of its own), the
//! Tray for pixel art, and saving as an ordinary picture file. What's for photos is in
//! [`super::photo`].

use egui::{Align2, Color32, CornerRadius, Rect, RichText, Stroke, pos2, vec2};
use egui_phosphor::regular as icon;
use halos_core::backdrop::Background;
use halos_core::canvas_ops::{self, CANVAS_MAX};
use halos_core::paint::Raster;
use halos_core::pixel::{Figure, Ink};
use halos_core::{DrawTool, SeqKind};

use super::anim_paint::{Page, Paint};
use super::anim_tasks::{self, Task, accent_button, heading, number, pill};
use super::animation::{View, bar_frame, divider, round_button};
use crate::app::Editor;
use crate::new_project::{IMAGES, PIXELS_FROM};
use crate::theme;

/// What the start page is set to.
pub(super) struct Fresh {
    /// Which preset (`None`: the size typed in).
    canvas: Option<usize>,
    size: [u32; 2],
    pixels: Option<usize>,
    pixel_size: [u32; 2],
    clear: bool,
    /// Another canvas size leaves what's drawn at its own.
    keep: bool,
}

impl Default for Fresh {
    fn default() -> Self {
        Fresh { canvas: Some(0), size: [1920, 1080], pixels: Some(PIXELS_FROM + 1), pixel_size: [48, 48], clear: false, keep: false }
    }
}

/// Turning the picture into pixel art.
pub(super) struct Pixelate {
    width: u32,
    colors: u32,
    dither: bool,
}

/// Saving the picture.
pub(super) struct Save {
    /// Index into [`FORMATS`].
    format: usize,
    /// Each pixel becomes this many across.
    scale: u32,
    clear: bool,
    quality: f32,
}

#[cfg(test)]
impl Save {
    pub(super) fn png(scale: u32) -> Save {
        Save { format: 0, scale, clear: true, quality: 90.0 }
    }
}

const FORMATS: [(&str, &str); 4] = [("PNG", "png"), ("JPEG", "jpg"), ("WebP", "webp"), ("Photoshop", "psd")];

pub(super) fn is_image(ed: &Editor) -> bool {
    ed.seq().kind == SeqKind::Image
}

pub(super) fn is_pixels(ed: &Editor) -> bool {
    ed.seq().drawing.pixel_art
}

/// The start page shows instead of the canvas.
pub(super) fn starting(ed: &Editor, paint: &Paint) -> bool {
    is_image(ed) && (paint.start || !ed.seq().drawing.is_started())
}

// ---------------------------------------------------------------------------------
// Starting

/// Opens the canvas for pictures, or the one for pixel art: each keeps its own size,
/// drawing and undo.
fn open_canvas(ed: &mut Editor, paint: &mut Paint, pixels: bool) {
    if is_pixels(ed) != pixels {
        let i = ed.project.ensure_canvas(pixels);
        ed.switch_to(i);
        fresh_view(ed, paint);
    }
}

/// A new canvas in place of the picture there is, with `art` on it if there's any.
fn begin(ed: &mut Editor, paint: &mut Paint, size: [u32; 2], background: Background, pixels: bool, art: Option<(String, Raster)>) {
    let blank = art.is_none();
    open_canvas(ed, paint, pixels);
    match canvas_ops::begin(ed.seq(), size[0], size[1], background, pixels, art) {
        Ok(e) => {
            if ed.edit(e) {
                fresh_view(ed, paint);
                paint.start = false;
                // A picture is there to be edited, a blank page to be painted on.
                let v = &mut ed.project.view.draw;
                v.painting = blank;
                v.tool = if blank || pixels { DrawTool::Brush } else { DrawTool::Hand };
            }
        }
        Err(e) => ed.status = e,
    }
}

/// After the canvas became another one: seen whole, with nothing selected or half done.
fn fresh_view(ed: &mut Editor, paint: &mut Paint) {
    paint.cancel();
    (paint.task, paint.xf, paint.xf_of, paint.last_end) = (None, None, None, None);
    paint.poly.clear();
    ed.anim_view = View::default();
    ed.playhead = 0.0;
    ed.project.view.draw.selection = None;
    ed.project.view.draw.layer = None;
}

/// A picture as the canvas, at its own size.
fn open(ed: &mut Editor, paint: &mut Paint, name: &str, img: image::RgbaImage) {
    let big = img.width().max(img.height());
    let img = if big > CANVAS_MAX {
        let k = CANVAS_MAX as f32 / big as f32;
        image::imageops::thumbnail(&img, ((img.width() as f32 * k) as u32).max(1), ((img.height() as f32 * k) as u32).max(1))
    } else {
        img
    };
    let (w, h) = img.dimensions();
    let art = Raster::from_rgba(w, h, img.as_raw(), 0, 0);
    begin(ed, paint, [w, h], Background::Clear, w.max(h) <= halos_core::pixel::TINY, Some((name.to_string(), art)));
    ed.status = format!("Opened {name}  ({w} × {h})");
}

pub(super) fn open_dialog(ed: &mut Editor, paint: &mut Paint) {
    if let Some((name, img)) = anim_tasks::open_picture() {
        open(ed, paint, &name, img);
    }
}

/// Pictures dropped on the window: the first one opens on the start page, else each goes
/// on a layer of its own.
pub(super) fn take_dropped(ui: &egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    let files: Vec<std::path::PathBuf> = ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
    for f in files {
        let name = f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        match halos_media::decode::load_image(&f.to_string_lossy()) {
            Some(img) if starting(ed, paint) => open(ed, paint, &name, img),
            Some(img) => anim_tasks::place_picture(ed, &name, [img.width() as usize, img.height() as usize], img.as_raw()),
            None => ed.status = format!("Can't open {name}: it isn't a picture"),
        }
    }
}

/// A list of canvas sizes, the last one typed in.
fn size_list(ui: &mut egui::Ui, id: &str, range: std::ops::Range<usize>, now: &mut Option<usize>, typed: &mut [u32; 2]) -> [u32; 2] {
    let text = |i: usize| format!("{}   {} × {}", IMAGES[i].0.trim_start_matches("Pixel "), IMAGES[i].2, IMAGES[i].3);
    egui::ComboBox::from_id_salt(id).width(ui.available_width() - 8.0).selected_text(now.map_or("Your own size".into(), text)).show_ui(ui, |ui| {
        for i in range {
            if ui.selectable_label(*now == Some(i), text(i)).clicked() {
                *now = Some(i);
            }
        }
        if ui.selectable_label(now.is_none(), "Your own size").clicked() {
            if let Some(i) = *now {
                *typed = [IMAGES[i].2, IMAGES[i].3];
            }
            *now = None;
        }
    });
    if now.is_none() {
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut typed[0]).range(1..=CANVAS_MAX).suffix(" px")).on_hover_text("Width");
            ui.label("×");
            ui.add(egui::DragValue::new(&mut typed[1]).range(1..=CANVAS_MAX).suffix(" px")).on_hover_text("Height");
        });
    }
    now.map_or(*typed, |i| [IMAGES[i].2, IMAGES[i].3])
}

/// The page to start from: open a picture, a new canvas, or pixel art.
pub(super) fn start_page(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, area: Rect) {
    ed.playing = false;
    let p = ui.painter_at(area);
    p.rect_filled(area, CornerRadius::same(6), theme::BG_DEEP);
    let pasted = ui.input(|i| {
        i.events.iter().find_map(|e| match e {
            egui::Event::PasteImage(img) => Some(img.clone()),
            _ => None,
        })
    });
    if let Some(img) = pasted {
        let px: Vec<u8> = img.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
        if let Some(img) = image::RgbaImage::from_raw(img.width() as u32, img.height() as u32, px) {
            open(ed, paint, "Picture", img);
            return;
        }
    }
    // Without a picture yet, Back goes to the pixel art, if there's any.
    let begun = ed.seq().drawing.is_started();
    let back = begun || ed.project.sequences.iter().any(|s| s.kind == SeqKind::Image && s.drawing.is_started());
    const CARD: egui::Vec2 = vec2(226.0, 236.0);
    const GAP: f32 = 14.0;
    let left = area.center().x - (CARD.x * 3.0 + GAP * 2.0) / 2.0;
    let top = (area.center().y - CARD.y / 2.0 + 14.0).max(area.top() + 64.0);
    p.text(pos2(area.center().x, top - 40.0), Align2::CENTER_CENTER, if begun { "Start another picture" } else { "Start a picture" }, egui::FontId::proportional(22.0), theme::TEXT);
    let mut fresh = std::mem::take(&mut paint.fresh);
    let card = |k: usize, ui: &mut egui::Ui, glyph: &str, name: &str, about: &str, body: &mut dyn FnMut(&mut egui::Ui) -> bool| -> bool {
        let r = Rect::from_min_size(pos2(left + k as f32 * (CARD.x + GAP), top), CARD);
        ui.painter().rect(r, CornerRadius::same(10), theme::PANEL, Stroke::new(1.0, theme::BORDER), egui::StrokeKind::Inside);
        ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink(16.0)), |ui| {
            ui.set_clip_rect(r);
            ui.label(RichText::new(glyph).size(28.0).color(theme::TEXT));
            ui.add_space(4.0);
            ui.label(RichText::new(name).size(15.0).strong().color(theme::TEXT));
            ui.label(RichText::new(about).size(12.0).color(theme::TEXT_DIM));
            ui.add_space(6.0);
            body(ui)
        })
        .inner
    };
    // The buttons stand in line at the bottom of the cards.
    let go = |ui: &mut egui::Ui, text: &str| {
        let r = ui.max_rect();
        let r = Rect::from_min_max(pos2(r.left(), r.bottom() - 32.0), r.max);
        ui.put(r, egui::Button::new(RichText::new(text).color(theme::TEXT)).fill(theme::WIDGET)).clicked()
    };
    let opened = card(0, ui, icon::IMAGE, "Open a Picture", "Fix its light and color, retouch it, cut it out. You can also drop one here, or paste it.", &mut |ui| go(ui, "Choose…"));
    let canvas = card(1, ui, icon::PAINT_BRUSH, "New Canvas", "A blank page to paint on.", &mut |ui| {
        let size = size_list(ui, "image_canvas", 0..PIXELS_FROM, &mut fresh.canvas, &mut fresh.size);
        ui.checkbox(&mut fresh.clear, "Transparent");
        fresh.size = size;
        go(ui, "Create")
    });
    let pixels = card(2, ui, icon::GRID_NINE, "Pixel Art", "A tiny canvas, painted pixel by pixel.", &mut |ui| {
        fresh.pixel_size = size_list(ui, "image_pixels", PIXELS_FROM..IMAGES.len(), &mut fresh.pixels, &mut fresh.pixel_size);
        go(ui, "Create")
    });
    if back {
        let r = Rect::from_center_size(pos2(area.center().x, top + CARD.y + 34.0), vec2(120.0, 28.0));
        if ui.put(r, egui::Button::new("Back").frame(false)).clicked() {
            paint.start = false;
            if !begun {
                open_canvas(ed, paint, true);
            }
        }
    }
    let (size, pixel_size, clear) = (fresh.size, fresh.pixel_size, fresh.clear);
    paint.fresh = fresh;
    if opened {
        open_dialog(ed, paint);
    } else if canvas {
        begin(ed, paint, size, if clear { Background::Clear } else { Background::Color([255; 3]) }, false, None);
    } else if pixels {
        begin(ed, paint, pixel_size, Background::Clear, true, None);
    }
}

// ---------------------------------------------------------------------------------
// Edit | Paint | Pixel Art

/// The switch at the top: photo editing, painting, or pixel by pixel.
pub(super) fn mode_switch(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, canvas: Rect) {
    let on = is_pixels(ed);
    egui::Area::new(egui::Id::unique("image_mode")).order(egui::Order::Middle).pivot(Align2::CENTER_TOP).fixed_pos(pos2(canvas.center().x, canvas.top() + 12.0)).show(ui.ctx(), |ui| {
        bar_frame().show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                let painting = ed.project.view.draw.painting;
                for (to, glyph, tip) in [(false, icon::SLIDERS_HORIZONTAL, "Edit: light, color, retouching, layers"), (true, icon::PAINT_BRUSH, "Paint: brushes and drawing")] {
                    if pill(ui, glyph, "", !on && painting == to).on_hover_text(tip).clicked() && (on || painting != to) {
                        ed.project.view.draw.painting = to;
                        if on {
                            open_canvas(ed, paint, false);
                        }
                    }
                }
                if pill(ui, icon::GRID_NINE, "", on).on_hover_text("Pixel Art, on a canvas of its own").clicked() && !on {
                    open_canvas(ed, paint, true);
                    settle_tool(ed);
                } else if on {
                    divider(ui);
                    let r = pill(ui, "", &format!("{} × {}", ed.seq().width, ed.seq().height), false).on_hover_text("Canvas size");
                    egui::Popup::menu(&r).gap(10.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| size_menu(ui, ed, paint));
                }
            });
        });
    });
}

/// The sizes for pixel art, or one typed in.
fn size_menu(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    ui.set_width(190.0);
    let now = [ed.seq().width, ed.seq().height];
    let mut to = None;
    for (name, _, w, h) in &IMAGES[PIXELS_FROM..] {
        let text = format!("{} × {}   {}", w, h, name.trim_start_matches("Pixel "));
        if ui.selectable_label(now == [*w, *h], text).clicked() {
            to = Some([*w, *h]);
        }
    }
    let f = &mut paint.fresh;
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(&mut f.pixel_size[0]).range(1..=1024)).on_hover_text("Width");
        ui.label("×");
        ui.add(egui::DragValue::new(&mut f.pixel_size[1]).range(1..=1024)).on_hover_text("Height");
        if ui.button("Set").clicked() {
            to = Some(f.pixel_size);
        }
    });
    let mut scale = !f.keep;
    ui.checkbox(&mut scale, "Resize the drawing too").on_hover_text("Off: it keeps its size, in the middle, and is cut off where it doesn't fit");
    f.keep = !scale;
    if let Some(size) = to {
        resize(ed, paint, size, scale);
        ui.close();
    }
}

pub(super) fn resize(ed: &mut Editor, paint: &mut Paint, size: [u32; 2], scale: bool) {
    if size == [ed.seq().width, ed.seq().height] {
        return;
    }
    match canvas_ops::resized(ed.seq(), size[0], size[1], scale) {
        Ok(e) => {
            let layer = ed.project.view.draw.layer;
            if ed.edit(e) {
                fresh_view(ed, paint);
                ed.project.view.draw.layer = layer;
                ed.status = format!("Canvas {} × {}", size[0], size[1]);
            }
        }
        Err(e) => ed.status = e,
    }
}

/// Tools the canvas in use doesn't have give way to the brush.
pub(super) fn settle_tool(ed: &mut Editor) {
    let pixels = is_pixels(ed);
    let d = &mut ed.project.view.draw;
    if pixels && matches!(d.tool, DrawTool::Blur | DrawTool::Smudge | DrawTool::Liquify | DrawTool::Heal | DrawTool::Touch | DrawTool::Pen) {
        d.tool = DrawTool::Brush;
    }
}

pub(super) fn start_pixelate(ed: &Editor, paint: &mut Paint) {
    paint.task = Some(Task::Pixelate(Pixelate { width: ed.seq().width.min(128), colors: 24, dither: false }));
}

pub(super) fn pixelate(ed: &mut Editor, paint: &mut Paint, p: &Pixelate) {
    match halos_core::pixel::from_picture(ed.seq(), p.width, p.colors as usize, p.dither) {
        Ok(e) => {
            // Your picture stays on its own canvas.
            open_canvas(ed, paint, true);
            if ed.edit(e) {
                fresh_view(ed, paint);
                ed.project.view.draw.tool = DrawTool::Brush;
                ed.status = format!("Pixel art, {} × {}. The picture is still there under Edit", ed.seq().width, ed.seq().height);
            }
        }
        Err(e) => ed.status = e,
    }
}

pub(super) fn pixelate_panel(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    ui.set_width(430.0);
    let (w, h) = (ed.seq().width, ed.seq().height);
    let Some(Task::Pixelate(p)) = &mut paint.task else { return };
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.label(RichText::new("Make it pixel art").strong());
        let nh = ((h as f32 * p.width as f32 / w as f32).round() as u32).max(1);
        ui.label(RichText::new(format!("{} × {nh}. The layers become one", p.width)).color(theme::TEXT_DIM));
    });
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        let mut width = p.width as f32;
        number(ui, "Width", &mut width, 1.0..=w.min(1024) as f32, " px", "How many pixels across");
        p.width = width as u32;
        for v in [32, 64, 128, 256] {
            if v <= w && pill(ui, "", &v.to_string(), p.width == v).clicked() {
                p.width = v;
            }
        }
        divider(ui);
        let mut colors = p.colors as f32;
        number(ui, "Colors", &mut colors, 2.0..=256.0, "", "How many colors are left");
        p.colors = colors as u32;
        if pill(ui, icon::DOTS_NINE, "Dither", p.dither).on_hover_text("Mixes the colors in a pattern, for smoother shades").clicked() {
            p.dither = !p.dither;
        }
    });
    end_row(ui, ed, paint, "Make Pixel Art");
}

/// Cancel and the main button, at the right end of a panel.
fn end_row(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, main: &str) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if accent_button(ui, main) {
            anim_tasks::apply(ed, paint);
        }
        if ui.add(egui::Button::new("Cancel").min_size(vec2(60.0, 26.0))).clicked() {
            paint.task = None;
        }
    });
}

// ---------------------------------------------------------------------------------
// Saving

pub(super) fn start_save(ed: &Editor, paint: &mut Paint) {
    paint.task = Some(Task::Save(Save { format: 0, scale: 1, clear: ed.seq().drawing.background == Background::Clear, quality: 90.0 }));
}

pub(super) fn save_panel(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    ui.set_width(400.0);
    let (w, h, pixels) = (ed.seq().width, ed.seq().height, is_pixels(ed));
    let Some(Task::Save(s)) = &mut paint.task else { return };
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.label(RichText::new("Save as").strong());
        for (i, (name, _)) in FORMATS.iter().enumerate() {
            if pill(ui, "", name, s.format == i).clicked() {
                s.format = i;
            }
        }
    });
    let ext = FORMATS[s.format].1;
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        if ext == "psd" {
            ui.label(RichText::new("With its layers, for Photoshop, Krita, Procreate…").color(theme::TEXT_DIM));
            return;
        }
        if pixels {
            for k in [1, 2, 4, 8, 16] {
                if w.max(h) * k <= CANVAS_MAX && pill(ui, "", &format!("{k}×"), s.scale == k).on_hover_text("Bigger, with the pixels still sharp").clicked() {
                    s.scale = k;
                }
            }
            divider(ui);
        }
        if ext == "jpg" {
            number(ui, "Quality", &mut s.quality, 1.0..=100.0, "%", "Lower makes a smaller file");
        } else {
            ui.checkbox(&mut s.clear, "Transparent").on_hover_text("Without the background");
        }
        ui.label(RichText::new(format!("{} × {} px", w * s.scale, h * s.scale)).color(theme::TEXT_DIM));
    });
    end_row(ui, ed, paint, "Save…");
}

/// Asks where, then writes the file.
pub(super) fn save(ed: &mut Editor, s: &Save) {
    let (name, ext) = FORMATS[s.format];
    let file = format!("{}.{ext}", ed.project.name);
    let Some(path) = rfd::FileDialog::new().add_filter(name, &[ext]).set_file_name(file).save_file() else { return };
    ed.status = match write(ed, s, &path) {
        Ok(()) => format!("Saved {}", path.display()),
        Err(e) => e,
    };
}

pub(super) fn write(ed: &Editor, s: &Save, path: &std::path::Path) -> Result<(), String> {
    let (w, h) = (ed.seq().width, ed.seq().height);
    let (paper, _) = ed.backdrops.backdrop(&ed.project, &ed.seq().drawing.background);
    if FORMATS[s.format].1 == "psd" {
        return std::fs::write(path, canvas_ops::psd(ed.seq(), 0, &paper)).map_err(|e| format!("Can't save {}: {e}", path.display()));
    }
    let px = canvas_ops::picture(ed.seq(), 0, &paper, s.clear && FORMATS[s.format].1 != "jpg");
    let (px, w, h) = halos_core::pixel::enlarged(&px, w, h, s.scale.max(1));
    halos_media::save::picture(path, &px, w, h, s.quality as u8)
}

// ---------------------------------------------------------------------------------
// The Tray for pixel art

/// The tools for pixel art, in the Tray.
pub(super) fn pixel_tools(ui: &mut egui::Ui, ed: &mut Editor) {
    let d = &mut ed.project.view.draw;
    let ink = (d.tool == DrawTool::Brush).then_some(d.pixel.ink);
    let mut pick = None;
    let mut button = |ui: &mut egui::Ui, glyph: &str, tip: &str, on: bool, tool: DrawTool, ink: Option<Ink>| {
        if round_button(ui, glyph, on).on_hover_text(tip).clicked() {
            pick = Some((tool, ink));
        }
    };
    let on = |t: DrawTool| d.tool == t;
    button(ui, icon::HAND, "Hand: drag to move the canvas, double-click to fit  (H)", on(DrawTool::Hand), DrawTool::Hand, None);
    divider(ui);
    button(ui, icon::PENCIL_SIMPLE, "Pixel Pen. Shift+click draws a straight line  (B)", ink == Some(Ink::Paint), DrawTool::Brush, Some(Ink::Paint));
    button(ui, icon::ERASER, "Eraser  (E)", on(DrawTool::Eraser), DrawTool::Eraser, None);
    button(ui, icon::PAINT_BUCKET, "Fill  (G)", on(DrawTool::Fill), DrawTool::Fill, None);
    button(ui, icon::SHAPES, "Shapes: line, rectangle, ellipse", on(DrawTool::Shape), DrawTool::Shape, None);
    button(ui, icon::GRADIENT, "Gradient: two colors mixed in a pattern", on(DrawTool::Gradient), DrawTool::Gradient, None);
    button(ui, icon::CIRCLE_HALF, "Shade: lighter or darker  (S)", matches!(ink, Some(Ink::Lighten | Ink::Darken)), DrawTool::Brush, Some(Ink::Darken));
    button(ui, icon::DOTS_NINE, "Dither: a pattern of dots, to blend two colors", ink == Some(Ink::Dither), DrawTool::Brush, Some(Ink::Dither));
    button(ui, icon::EYEDROPPER, "Pick a color  (I, or Alt+click)", on(DrawTool::Eyedropper), DrawTool::Eyedropper, None);
    if let Some((tool, ink)) = pick {
        d.tool = tool;
        if let Some(i) = ink {
            d.pixel.ink = i;
        }
    }
}

/// Whether the tool in use has options of its own to show over the Tray here.
pub(super) fn has_options(ed: &Editor) -> bool {
    let tool = ed.project.view.draw.tool;
    matches!(tool, DrawTool::Shape | DrawTool::Gradient) || (is_pixels(ed) && matches!(tool, DrawTool::Brush | DrawTool::Eraser))
}

/// A name for the options shown, so each keeps its own size.
pub(super) fn options_name(ed: &Editor) -> &'static str {
    let d = &ed.project.view.draw;
    if is_pixels(ed) && d.tool == DrawTool::Brush { d.pixel.ink.name() } else { d.tool.name() }
}

pub(super) fn pen_options(ui: &mut egui::Ui, ed: &mut Editor) {
    let tool = ed.project.view.draw.tool;
    let p = &mut ed.project.view.draw.pixel;
    match p.ink {
        Ink::Lighten | Ink::Darken if tool == DrawTool::Brush => {
            for (i, glyph) in [(Ink::Lighten, icon::SUN), (Ink::Darken, icon::MOON)] {
                if pill(ui, glyph, i.label(), p.ink == i).clicked() {
                    p.ink = i;
                }
            }
            number(ui, "Strength", &mut p.shade, 1.0..=100.0, "%", "How far one stroke goes");
            divider(ui);
        }
        Ink::Dither if tool == DrawTool::Brush => {
            ui.add_space(6.0);
            number(ui, "Density", &mut p.density, 1.0..=100.0, "%", "How much of the pattern is painted. A pen's pressure changes it too");
            divider(ui);
        }
        _ => {}
    }
    for (round, glyph, tip) in [(false, icon::SQUARE, "Square tip"), (true, icon::CIRCLE, "Round tip")] {
        if pill(ui, glyph, "", p.round == round).on_hover_text(tip).clicked() {
            p.round = round;
        }
    }
    if tool == DrawTool::Brush && p.ink == Ink::Paint && pill(ui, icon::STAIRS, "Clean Lines", p.perfect).on_hover_text("Pixel perfect: thin lines have no doubled corners").clicked() {
        p.perfect = !p.perfect;
    }
    let was = p.tile;
    if pill(ui, icon::GRID_FOUR, "Tile", p.tile).on_hover_text("For patterns that repeat: shows copies all around, and lines go on at the other side").clicked() {
        p.tile = !p.tile;
    }
    // Room for the copies around, or the whole canvas again.
    if ed.project.view.draw.pixel.tile != was {
        ed.anim_view = View { zoom: if was { 1.0 } else { 0.4 }, ..View::default() };
    }
}

pub(super) fn shape_options(ui: &mut egui::Ui, ed: &mut Editor) {
    let d = &mut ed.project.view.draw;
    for (f, glyph, tip) in [(Figure::Line, icon::LINE_SEGMENT, "Line (Shift: straight)"), (Figure::Rectangle, icon::RECTANGLE, "Rectangle (Shift: square)"), (Figure::Ellipse, icon::CIRCLE, "Ellipse (Shift: circle)")] {
        if pill(ui, glyph, f.label(), d.figure == f).on_hover_text(tip).clicked() {
            d.figure = f;
        }
    }
    if d.figure != Figure::Line {
        divider(ui);
        if pill(ui, icon::PAINT_BUCKET, "Filled", d.figure_filled).clicked() {
            d.figure_filled = !d.figure_filled;
        }
    }
}

pub(super) fn gradient_options(ui: &mut egui::Ui, ed: &mut Editor) {
    let d = &mut ed.project.view.draw;
    for (radial, glyph, label) in [(false, icon::GRADIENT, "Straight"), (true, icon::CIRCLE_DASHED, "Round")] {
        if pill(ui, glyph, label, d.radial == radial).clicked() {
            d.radial = radial;
        }
    }
    divider(ui);
    ui.label(RichText::new("To").color(theme::TEXT_DIM).size(12.5));
    if pill(ui, "", "Nothing", d.gradient_to.is_none()).on_hover_text("The color fades away").clicked() {
        d.gradient_to = None;
    }
    let mut c = d.gradient_to.unwrap_or([255; 3]);
    if pill(ui, "", "A Color", d.gradient_to.is_some()).clicked() {
        d.gradient_to = Some(c);
    }
    if d.gradient_to.is_some() && ui.color_edit_button_srgb(&mut c).changed() {
        d.gradient_to = Some(c);
    }
}

/// Tile mode: the canvas repeated around itself, a little darker.
pub(super) fn copies_around(ctx: &egui::Context, p: &egui::Painter, ed: &Editor, paint: &mut Paint, page: Page, area: Rect) {
    if !is_pixels(ed) || !ed.project.view.draw.pixel.tile || !page.is_flat() {
        return;
    }
    let s = ed.seq();
    for (x, y) in (-1..=1).flat_map(|y| (-1..=1).map(move |x| (x, y))).filter(|a| *a != (0, 0)) {
        let at = Page { rect: page.rect.translate(page.rect.size() * vec2(x as f32, y as f32)), ..page };
        let clip = area.intersect(at.rect);
        if !clip.is_positive() {
            continue;
        }
        let p = p.with_clip_rect(clip);
        ed.backdrops.paint(ctx, &p, &ed.project, at.corners(), &s.drawing.background, [s.width, s.height]);
        paint.draw(ctx, &p, ed, 0, at, false, false);
        p.rect_filled(at.rect, 0.0, Color32::from_black_alpha(70));
    }
}

/// The first part of the wrench menu in this workspace.
pub(super) fn file_rows(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    use anim_tasks::row;
    heading(ui, "Picture");
    if row(ui, icon::FILE_PLUS, "New…", "").clicked() {
        paint.start = true;
    }
    if row(ui, icon::FOLDER_OPEN, "Open…", "").clicked() {
        open_dialog(ed, paint);
    }
    if row(ui, icon::DOWNLOAD_SIMPLE, "Save Picture…", "").clicked() {
        start_save(ed, paint);
    }
    if !is_pixels(ed) && row(ui, icon::GRID_NINE, "Make Pixel Art…", "").clicked() {
        start_pixelate(ed, paint);
    }
}
