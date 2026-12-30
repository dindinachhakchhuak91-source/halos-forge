//! Editing photos in the Image workspace: the Adjust column on the right with adjustment
//! layers and quick fixes, painting on masks, and the jobs that take a moment (healing,
//! finding the subject), which run beside the app.

use std::sync::mpsc::{Receiver, channel};

use egui::{Color32, CornerRadius, Rect, RichText};
use egui_phosphor::regular as icon;
use halos_core::drawing::{Tones, Touch};
use halos_core::paint::{PaintLimit, Raster};
use halos_core::{DrawTool, Edit, Id, Selection, adjust, cutout, heal, photo};

use super::anim_paint::{Paint, Preview, cel_sig};
use super::anim_tasks::{self, Task, adjust_icon, heading, menu_scroll, pill, row};
use super::animation::{current, divider, layers, round_button};
use super::image;
use crate::app::Editor;
use crate::theme;

/// Width of the column on the right.
pub(super) const COLUMN: f32 = 264.0;
/// Adjustments listed by name; the rest are under More.
const FIRST: [(&str, &str); 4] = [("light", "Light"), ("vibrance", "Vibrance"), ("temperature_tint", "White Balance"), ("curves", "Curves")];

/// The Image workspace is set up for photos (not for painting or pixel art).
pub(super) fn editing(ed: &Editor) -> bool {
    image::is_image(ed) && !image::is_pixels(ed) && !ed.project.view.draw.painting
}

// ---------------------------------------------------------------------------------
// Jobs that take a moment

#[derive(Clone, Copy, PartialEq)]
enum Work {
    Heal,
    Select,
    /// Hides what isn't the subject with a mask.
    CutOut,
}

enum Done {
    Art(Option<Raster>),
    Area(Option<Selection>),
}

pub(super) struct Job {
    what: Work,
    frame: Id,
    layer: Id,
    /// What was drawn when it began: if that changed meanwhile, the result isn't used.
    sig: u64,
    rx: Receiver<Done>,
}

fn start(ed: &mut Editor, paint: &mut Paint, what: Work, layer: Id, run: impl FnOnce() -> Done + Send + 'static) {
    let Some(f) = ed.seq().drawing.frames.get(current(ed)) else { return };
    let (frame, sig) = (f.id, cel_sig(f, layer));
    let (tx, rx) = channel();
    if std::thread::Builder::new().name("halos-photo".into()).spawn(move || drop(tx.send(run()))).is_ok() {
        paint.job = Some(Job { what, frame, layer, sig, rx });
        ed.status = match what {
            Work::Heal => "Filling in from around it…",
            _ => "Looking for the subject…",
        }
        .into();
    }
}

/// Takes the result of the job under way, once it's there.
pub(super) fn work(ctx: &egui::Context, ed: &mut Editor, paint: &mut Paint) {
    let Some(j) = &paint.job else { return };
    let done = match j.rx.try_recv() {
        Ok(d) => d,
        Err(std::sync::mpsc::TryRecvError::Empty) => {
            ctx.request_repaint_after(std::time::Duration::from_millis(40));
            return;
        }
        Err(_) => Done::Art(None),
    };
    let j = paint.job.take().expect("just looked");
    if j.what == Work::Heal {
        paint.preview = None;
    }
    let same = ed.seq().drawing.frames.iter().find(|f| f.id == j.frame).is_some_and(|f| cel_sig(f, j.layer) == j.sig);
    if !same {
        ed.status = "The picture changed meanwhile: nothing was done".into();
        return;
    }
    match done {
        Done::Art(Some(raster)) => {
            ed.edit(Edit::SetCel { frame: j.frame, layer: j.layer, raster, vectors: None });
            ed.status = "Filled in".into();
        }
        Done::Art(None) => ed.status = "There's nothing around it to fill it in with".into(),
        Done::Area(None) => ed.status = "No clear subject found. Select it with the Lasso instead".into(),
        Done::Area(Some(s)) if j.what == Work::Select => {
            paint.select(ed, Some(s));
            ed.status = "Subject selected. Shift+drag with the Lasso adds, Alt+drag takes away".into();
        }
        Done::Area(Some(s)) => {
            let mut d = ed.seq().drawing.clone();
            d.add_mask(j.layer, photo::hidden_outside(Some(&s)));
            if ed.edit(Edit::SetDrawing(d)) {
                let v = &mut ed.project.view.draw;
                (v.on_mask, v.mask_show, v.tool, v.layer) = (true, false, DrawTool::Brush, Some(j.layer));
                ed.status = "Background hidden. Nothing is lost: paint to hide more, or choose Show to bring parts back".into();
            }
        }
    }
}

/// The active layer's id and picture, or says why there's none to work on.
fn picture(ed: &mut Editor) -> Option<(Id, Raster)> {
    let (w, h) = (ed.seq().width, ed.seq().height);
    let d = &ed.seq().drawing;
    let l = ed.project.view.draw.active_layer(d).and_then(|id| d.layers.iter().find(|l| l.id == id))?;
    let art = d.frames.get(current(ed)).and_then(|f| f.looks(l.id, w, h)).map(|r| r.into_owned()).filter(|r| !r.is_empty());
    let no = if l.locked {
        format!("{} is locked", l.name)
    } else if l.adjust.is_some() {
        format!("{} is an adjustment: pick the picture's layer first", l.name)
    } else if art.is_none() {
        format!("Nothing is on {}", l.name)
    } else {
        return art.map(|a| (l.id, a));
    };
    ed.status = no;
    None
}

fn find_subject(ed: &mut Editor, paint: &mut Paint, what: Work) {
    let Some((layer, art)) = picture(ed).filter(|_| paint.job.is_none()) else { return };
    let (w, h) = (ed.seq().width, ed.seq().height);
    start(ed, paint, what, layer, move || Done::Area(cutout::subject(&art, w, h)));
}

/// Fills in what's selected from around it.
pub(super) fn remove_selected(ed: &mut Editor, paint: &mut Paint) {
    let (w, h) = (ed.seq().width, ed.seq().height);
    let Some(s) = ed.project.view.draw.selected(w, h).cloned() else {
        ed.status = "Select what should go first, with the Lasso".into();
        return;
    };
    let Some((layer, _)) = picture(ed).filter(|_| paint.job.is_none()) else { return };
    let d = &ed.seq().drawing;
    let art = d.frames[current(ed)].cel(layer).cloned().unwrap_or_default();
    // A little past the edge, where its color still shows.
    let s = s.feathered(3.0);
    let limit = d.paint_limit(current(ed), layer, w, h);
    start(ed, paint, Work::Heal, layer, move || Done::Art(heal::heal(&art, w, h, &s, limit.as_ref())));
    paint.select(ed, None);
}

/// The Heal brush lifted: `after` has the marks it left on `before`.
pub(super) fn heal_stroke(ed: &mut Editor, paint: &mut Paint, frame: Id, layer: Id, before: Raster, after: Raster, limit: Option<PaintLimit>) {
    let (w, h) = (ed.seq().width, ed.seq().height);
    paint.preview = Some(Preview { frame, layer, raster: after.clone() });
    start(ed, paint, Work::Heal, layer, move || Done::Art(photo::healed(&before, &after, w, h, limit.as_ref())));
}

// ---------------------------------------------------------------------------------
// Adjustment layers and masks

/// A new adjustment layer over the active layer, only where something is selected.
fn add_adjust(ed: &mut Editor, paint: &mut Paint, tones: Tones) {
    let (w, h) = (ed.seq().width, ed.seq().height);
    let hidden = photo::hidden_outside(ed.project.view.draw.selected(w, h).map(|s| &**s));
    let mut d = ed.seq().drawing.clone();
    let id = d.add_adjust_layer(ed.project.view.draw.active_layer(&d), tones, hidden);
    if ed.edit(Edit::SetDrawing(d)) {
        ed.project.view.draw.layer = Some(id);
        paint.select(ed, None);
    }
}

fn auto(ed: &mut Editor, paint: &mut Paint) {
    let s = ed.seq();
    match adjust::auto(&s.drawing.flattened(current(ed), s.width, s.height)) {
        Some((a, values)) => add_adjust(ed, paint, Tones { what: a.id.into(), values }),
        None => ed.status = "The light is fine as it is".into(),
    }
}

/// Gives the layer a mask: what's selected stays, or all of it.
pub(super) fn add_mask(ed: &mut Editor, paint: &mut Paint, layer: Id) {
    let (w, h) = (ed.seq().width, ed.seq().height);
    let hidden = photo::hidden_outside(ed.project.view.draw.selected(w, h).map(|s| &**s));
    let mut d = ed.seq().drawing.clone();
    d.add_mask(layer, hidden);
    if ed.edit(Edit::SetDrawing(d)) {
        let v = &mut ed.project.view.draw;
        (v.layer, v.on_mask, v.mask_show, v.tool) = (Some(layer), true, false, DrawTool::Brush);
        paint.select(ed, None);
        ed.status = "Paint to hide parts of the layer. Nothing is erased".into();
    }
}

pub(super) fn invert_mask(ed: &mut Editor, layer: Id) {
    let s = ed.seq();
    let (Some(f), Some(m)) = (s.drawing.frames.get(current(ed)), s.drawing.layers.iter().find(|l| l.id == layer).and_then(|l| l.mask)) else { return };
    let raster = photo::inverted_mask(f.cel(m).unwrap_or(&Raster::default()), s.width, s.height);
    ed.edit(Edit::SetCel { frame: f.id, layer: m, raster, vectors: None });
}

/// Whether the tool in use paints on a mask, and that layer.
pub(super) fn masked(ed: &Editor) -> Option<Id> {
    let v = &ed.project.view.draw;
    v.mask_target(&ed.seq().drawing, v.tool)?;
    v.active_layer(&ed.seq().drawing)
}

/// Over the Tray while painting on a mask.
pub(super) fn mask_pills(ui: &mut egui::Ui, ed: &mut Editor, layer: Id) {
    ui.add_space(6.0);
    ui.label(RichText::new("Mask").color(theme::TEXT_DIM).size(12.5));
    if ed.project.view.draw.tool != DrawTool::Eraser {
        for (show, glyph, label, tip) in [(false, icon::EYE_SLASH, "Hide", "Paint hides the layer here"), (true, icon::EYE, "Show", "Paint brings it back")] {
            if pill(ui, glyph, label, ed.project.view.draw.mask_show == show).on_hover_text(tip).clicked() {
                ed.project.view.draw.mask_show = show;
            }
        }
    }
    if pill(ui, icon::SELECTION_INVERSE, "Invert", false).on_hover_text("Swaps what's hidden and what shows").clicked() {
        invert_mask(ed, layer);
    }
    if ed.project.view.draw.on_mask && pill(ui, icon::CHECK, "Done", false).on_hover_text("Back to the picture").clicked() {
        ed.project.view.draw.on_mask = false;
    }
}

pub(super) fn touch_pills(ui: &mut egui::Ui, ed: &mut Editor) {
    let v = &mut ed.project.view.draw;
    for t in Touch::ALL {
        let (glyph, tip) = match t {
            Touch::Lighten => (icon::SUN, "Dodge: brings light where you paint"),
            Touch::Darken => (icon::MOON, "Burn: darkens where you paint"),
            Touch::Vivid => (icon::DROP, "Stronger colors"),
            Touch::Fade => (icon::DROP_HALF, "Weaker colors"),
            Touch::Sharpen => (icon::TARGET, "Crisper details"),
        };
        if pill(ui, glyph, t.label(), v.touch == t).on_hover_text(tip).clicked() {
            v.touch = t;
        }
    }
}

// ---------------------------------------------------------------------------------
// The column

/// The column on the right: what to do with the picture, and its layers.
pub(super) fn column(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, col: Rect) {
    ui.painter().rect_filled(col, CornerRadius::same(6), theme::PANEL);
    ui.scope_builder(egui::UiBuilder::new().max_rect(col.shrink(10.0)), |ui| {
        ui.set_clip_rect(col);
        // Layers keep some room, however small the window is.
        egui::ScrollArea::vertical().id_salt("photo_adjust").max_height((col.height() - 210.0).max(90.0)).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let d = &ed.seq().drawing;
            let on = ed.project.view.draw.active_layer(d).and_then(|id| d.layers.iter().find(|l| l.id == id)).filter(|l| l.adjust.is_some()).cloned();
            paint.without = None;
            match on {
                Some(l) => sliders_of(ui, ed, paint, &l),
                None => choices(ui, ed, paint, col),
            }
        });
        ui.add_space(6.0);
        ui.separator();
        let left = col.bottom() - 10.0 - ui.cursor().top();
        layers(ui, ed, paint, (left - 96.0).max(40.0), true);
    });
}

fn choices(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, col: Rect) {
    heading(ui, "Adjust");
    if row(ui, icon::LIGHTBULB, "Auto", "").on_hover_text("Balances the light by itself").clicked() {
        auto(ed, paint);
    }
    let mut pick = None;
    for (id, name) in FIRST {
        let glyph = match id {
            "light" => icon::SUN,
            "temperature_tint" => icon::THERMOMETER,
            _ => adjust_icon(id),
        };
        if row(ui, glyph, name, "").clicked() {
            pick = Some(id);
        }
    }
    let more = row(ui, icon::DOTS_THREE, "More", icon::CARET_RIGHT);
    egui::Popup::menu(&more).show(|ui| {
        ui.set_width(206.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        menu_scroll(col).show(ui, |ui| {
            for a in adjust::all().iter().filter(|a| a.is_layer() && !FIRST.iter().any(|f| f.0 == a.id)) {
                if row(ui, adjust_icon(a.id), a.name, "").clicked() {
                    pick = Some(a.id);
                }
            }
        });
    });
    if let Some(a) = pick.and_then(adjust::find) {
        add_adjust(ed, paint, Tones::new(a));
    }
    fix_rows(ui, ed, paint);
}

/// Finding the subject, hiding what's behind it, and taking things out.
pub(super) fn fix_rows(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    heading(ui, "Quick Fixes");
    ui.add_enabled_ui(paint.job.is_none(), |ui| {
        if row(ui, icon::USER_FOCUS, "Remove Background", "").on_hover_text("Hides what's behind the subject with a mask. Works best when the subject stands out").clicked() {
            find_subject(ed, paint, Work::CutOut);
        }
        if row(ui, icon::SELECTION_PLUS, "Select Subject", "").clicked() {
            find_subject(ed, paint, Work::Select);
        }
        let any = ed.project.view.draw.selection.is_some();
        if row(ui, icon::MAGIC_WAND, "Remove What's Selected", "").on_hover_text(if any { "Fills it in from around it" } else { "Select what should go first, with the Lasso" }).clicked() {
            remove_selected(ed, paint);
        }
    });
}

/// The active adjustment layer's settings, changing the picture as they move.
fn sliders_of(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, l: &halos_core::DrawLayer) {
    let Some((t, a)) = l.adjust.as_ref().and_then(|t| Some((t, t.adjustment()?))) else { return };
    let mut values = t.values.clone();
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{}  {}", if a.id == "light" { icon::SUN } else { adjust_icon(a.id) }, a.name)).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add(egui::Button::new(icon::CHECK).frame(false)).on_hover_text("Done").clicked() {
                // On to the first picture under it.
                let d = &ed.seq().drawing;
                let i = d.layer_index(l.id).unwrap_or(0);
                if let Some(next) = d.layers[i..].iter().chain(&d.layers).find(|x| x.adjust.is_none()) {
                    ed.project.view.draw.layer = Some(next.id);
                }
            }
            let r = ui.add(egui::Button::new(icon::EYE).frame(false).sense(egui::Sense::click_and_drag())).on_hover_text("Hold to see it without");
            if r.is_pointer_button_down_on() {
                paint.without = Some(l.id);
            }
            if ui.add(egui::Button::new(icon::ARROW_COUNTER_CLOCKWISE).frame(false)).on_hover_text("Reset").clicked() {
                values = a.layer_defaults();
            }
        });
    });
    ui.add_space(4.0);
    paint.rough = anim_tasks::sliders(ui, a, &mut values, 84.0);
    if values != t.values && !l.locked {
        let mut d = ed.seq().drawing.clone();
        if let Some(i) = d.layer_index(l.id) {
            d.layers[i].adjust = Some(Tones { what: t.what.clone(), values });
            ed.edit_merging(Edit::SetDrawing(d), Some(l.id.0.as_u64_pair().1));
        }
    }
    ui.add_space(4.0);
    ui.label(RichText::new("Paint on the picture to keep parts out of it").size(11.5).color(theme::TEXT_DIM));
}

// ---------------------------------------------------------------------------------
// The Tray

/// The tools for photos, in the Tray.
pub(super) fn tools(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    let mut button = |ui: &mut egui::Ui, tool: DrawTool, glyph: &str, tip: &str| {
        let v = &mut ed.project.view.draw;
        if round_button(ui, glyph, v.tool == tool).on_hover_text(tip).clicked() {
            v.tool = tool;
        }
    };
    button(ui, DrawTool::Hand, icon::HAND, "Hand: drag to move the picture, double-click to fit  (H)");
    divider(ui);
    button(ui, DrawTool::Heal, icon::BANDAIDS, "Heal: paint over a spot or a thing, and it's gone");
    button(ui, DrawTool::Clone, icon::STAMP, "Clone: paint with another part of the picture");
    button(ui, DrawTool::Touch, icon::HAND_POINTING, "Touch Up: brush in light, color or sharpness");
    divider(ui);
    super::brush_list::brush_button(ui, ed);
    let mut button = |ui: &mut egui::Ui, tool: DrawTool, glyph: &str, tip: &str| {
        let v = &mut ed.project.view.draw;
        if round_button(ui, glyph, v.tool == tool).on_hover_text(tip).clicked() {
            v.tool = tool;
        }
    };
    button(ui, DrawTool::Eraser, icon::ERASER, "Eraser  (E)");
    button(ui, DrawTool::Gradient, icon::GRADIENT, "Gradient: drag from one color to the other");
    divider(ui);
    if round_button(ui, icon::PEN_NIB, ed.project.view.draw.tool == DrawTool::Pen).on_hover_text(super::animation::PEN_TIP).clicked() {
        ed.project.view.draw.tool = DrawTool::Pen;
    }
    if round_button(ui, icon::TEXT_T, matches!(paint.task, Some(Task::Text(_)))).on_hover_text("Text").clicked() {
        anim_tasks::start_text(ed, paint);
    }
    if round_button(ui, icon::CROP, matches!(paint.task, Some(Task::Crop(_)))).on_hover_text("Crop and resize").clicked() {
        anim_tasks::start_crop(ed, paint);
    }
    let v = &mut ed.project.view.draw;
    if round_button(ui, icon::EYEDROPPER, v.tool == DrawTool::Eyedropper).on_hover_text("Pick a color  (I, or Alt+click)").clicked() {
        v.tool = DrawTool::Eyedropper;
    }
}

/// A mask's outline in the Layers list, lit while it's painted on.
pub(super) fn mask_frame(p: &egui::Painter, r: Rect, on: bool) {
    let c = if on { theme::ON } else { theme::BORDER };
    p.rect_stroke(r, CornerRadius::same(2), egui::Stroke::new(if on { 1.6 } else { 1.0 }, c), egui::StrokeKind::Outside);
}

/// Something is being worked out: a note at the top of the canvas.
pub(super) fn busy_note(p: &egui::Painter, area: Rect, paint: &Paint) {
    if let Some(j) = &paint.job {
        let text = if j.what == Work::Heal { "Filling in…" } else { "Finding the subject…" };
        let at = area.center_top() + egui::vec2(0.0, 78.0);
        let g = p.layout_no_wrap(text.into(), egui::FontId::proportional(13.0), Color32::WHITE);
        let r = Rect::from_center_size(at, g.size() + egui::vec2(24.0, 12.0));
        p.rect_filled(r, CornerRadius::same(14), Color32::from_black_alpha(190));
        p.galley(r.center() - g.size() / 2.0, g, Color32::WHITE);
    }
}
