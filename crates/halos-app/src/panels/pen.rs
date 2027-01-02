//! The Pen on a picture, like the video edit's: click for corners, drag for curves, click
//! the first point to close. The path isn't part of the picture until it's filled,
//! outlined, or made a selection or a mask.

use egui::{Color32, Pos2, RichText, Stroke, vec2};
use egui_phosphor::regular as icon;
use halos_core::paint::limit_change;
use halos_core::{BezierPath, DrawTool, Edit, Id, PathPoint, pen, photo};

use super::anim_paint::{Page, Paint};
use super::anim_tasks::pill;
use super::animation::{current, divider};
use super::image;
use crate::app::Editor;
use crate::theme;

/// How near the pointer has to be to a point, in screen points.
const NEAR: f32 = 10.0;

#[derive(Clone, Copy, PartialEq)]
enum Grip {
    /// The point just placed: dragging pulls out both of its handles.
    New(usize),
    Point(usize),
    In(usize),
    Out(usize),
}

#[derive(Default)]
pub(super) struct Pen {
    path: BezierPath,
    grip: Option<Grip>,
    /// The point whose handles show.
    picked: Option<usize>,
    /// It was painted since it last changed, so Undo is about the picture again.
    used: bool,
    /// The canvas it belongs to.
    home: Option<(Id, u32, u32)>,
}

impl Pen {
    pub fn held(&self) -> bool {
        self.grip.is_some()
    }

    pub fn let_go(&mut self) {
        self.grip = None;
    }

    /// Drops the path when another canvas is open, or this one got another size.
    pub fn settle(&mut self, ed: &Editor) {
        let home = Some((ed.seq().id, ed.seq().width, ed.seq().height));
        if self.home != home {
            *self = Pen { home, ..Pen::default() };
        }
    }

    fn clear(&mut self) {
        *self = Pen { home: self.home, ..Pen::default() };
    }

    /// Enter, Esc or a click on the first point. False when it can't be closed.
    fn close(&mut self) -> bool {
        let can = !self.path.closed && self.path.points.len() >= 3;
        if can {
            (self.path.closed, self.used, self.picked) = (true, false, None);
        }
        can
    }

    fn step_back(&mut self) {
        if self.path.closed {
            self.path.closed = false;
        } else {
            self.path.points.pop();
        }
        (self.picked, self.grip) = (None, None);
    }

    fn hit(&self, page: Page, pos: Pos2) -> Option<Grip> {
        let near = |p: [f32; 2]| page.at(p).distance(pos) <= NEAR;
        if let Some((i, p)) = self.picked.and_then(|i| Some((i, self.path.points.get(i)?))) {
            for (h, g) in [(p.handle_out, Grip::Out(i)), (p.handle_in, Grip::In(i))] {
                if h != [0.0; 2] && near(add(p.pos, h)) {
                    return Some(g);
                }
            }
        }
        self.path.points.iter().position(|p| near(p.pos)).map(Grip::Point)
    }

    /// The place on the path under the pointer: which piece, and how far along.
    fn on_line(&self, page: Page, pos: Pos2) -> Option<(usize, f32)> {
        let all = (0..self.path.segments()).flat_map(|i| (1..32).map(move |k| (i, k as f32 / 32.0)));
        all.map(|(i, t)| (page.at(self.path.point_on(i, t)).distance(pos), i, t)).filter(|d| d.0 <= NEAR * 0.7).min_by(|a, b| a.0.total_cmp(&b.0)).map(|d| (d.1, d.2))
    }
}

fn add(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

/// `q` straight or at 45° from `from`.
fn even(from: [f32; 2], q: [f32; 2]) -> [f32; 2] {
    halos_core::pixel::Figure::Line.even(from, q)
}

impl Paint {
    pub(super) fn press_pen(&mut self, page: Page, at: [f32; 2], pos: Pos2, mods: egui::Modifiers) {
        let p = &mut self.pen;
        match p.hit(page, pos) {
            Some(Grip::Point(0)) if p.close() => return,
            Some(Grip::Point(i)) if mods.alt => {
                // A curve becomes a corner, a corner a curve.
                let q = &mut p.path.points[i];
                if q.handle_in == [0.0; 2] && q.handle_out == [0.0; 2] {
                    let mut all = p.path.clone();
                    pen::smooth(&mut all);
                    p.path.points[i] = all.points[i];
                } else {
                    (q.handle_in, q.handle_out) = ([0.0; 2], [0.0; 2]);
                }
                p.picked = Some(i);
            }
            Some(g) => {
                p.grip = Some(g);
                if let Grip::Point(i) = g {
                    p.picked = Some(i);
                }
                return;
            }
            None => {
                if let Some((i, t)) = p.on_line(page, pos) {
                    let i = p.path.split(i, t);
                    (p.grip, p.picked) = (Some(Grip::Point(i)), Some(i));
                } else if !p.path.closed {
                    let q = match p.path.points.last() {
                        Some(l) if mods.shift => even(l.pos, at),
                        _ => at,
                    };
                    p.path.points.push(PathPoint::corner(q[0], q[1]));
                    let i = p.path.points.len() - 1;
                    (p.grip, p.picked) = (Some(Grip::New(i)), Some(i));
                } else {
                    p.picked = None;
                    return;
                }
            }
        }
        p.used = false;
    }

    /// The pointer moved with something of the path held.
    pub(super) fn drag_pen(&mut self, page: Page, at: [f32; 2], pos: Pos2, shift: bool) {
        let p = &mut self.pen;
        let Some(g) = p.grip else { return };
        let (Grip::New(i) | Grip::Point(i) | Grip::In(i) | Grip::Out(i)) = g;
        let Some(q) = p.path.points.get_mut(i) else { return };
        let to = if shift && !matches!(g, Grip::Point(_)) { even(q.pos, at) } else { at };
        let (h, back) = ([to[0] - q.pos[0], to[1] - q.pos[1]], [q.pos[0] - to[0], q.pos[1] - to[1]]);
        match g {
            // A trembling hand still makes a corner.
            Grip::New(_) if page.at(q.pos).distance(pos) < 4.0 => (q.handle_in, q.handle_out) = ([0.0; 2], [0.0; 2]),
            Grip::New(_) => (q.handle_out, q.handle_in) = (h, back),
            Grip::Point(_) => q.pos = at,
            Grip::In(_) => q.handle_in = h,
            Grip::Out(_) => q.handle_out = h,
        }
        p.used = false;
    }

    /// Ctrl+Z, Backspace or Delete while a path is being drawn takes its last step back.
    /// `undo`: once it has been painted, Undo is about the picture.
    pub(super) fn pen_back(&mut self, ed: &Editor, undo: bool) -> bool {
        let can = ed.project.view.draw.tool == DrawTool::Pen && !self.pen.path.points.is_empty() && !(undo && self.pen.used);
        if can {
            self.pen.step_back();
        }
        can
    }

    /// Enter closes the path.
    pub(super) fn pen_close(&mut self, ed: &Editor) -> bool {
        ed.project.view.draw.tool == DrawTool::Pen && self.pen.close()
    }

    /// Esc closes it too, as in the video edit, and then lets it go.
    pub(super) fn pen_escape(&mut self, ed: &Editor) -> bool {
        if ed.project.view.draw.tool != DrawTool::Pen || self.pen.path.points.is_empty() {
            return false;
        }
        if !self.pen.close() {
            self.pen.clear();
        }
        true
    }

    pub(super) fn draw_pen(&self, p: &egui::Painter, page: Page, pointer: Option<Pos2>) {
        let path = &self.pen.path;
        let Some(first) = path.points.first() else { return };
        let line = |pts: Vec<Pos2>| {
            p.add(egui::Shape::line(pts.clone(), Stroke::new(3.0, Color32::from_black_alpha(140))));
            p.add(egui::Shape::line(pts, Stroke::new(1.5, Color32::WHITE)));
        };
        let mut pts: Vec<Pos2> = path.flatten(32).iter().map(|q| page.at(*q)).collect();
        if path.closed {
            pts.extend(pts.first().copied());
        }
        line(pts);
        let near_first = pointer.is_some_and(|q| page.at(first.pos).distance(q) <= NEAR) && path.points.len() >= 3 && !path.closed;
        // Where the next piece would go.
        if let (Some(q), Some(l), false, None) = (pointer, path.points.last(), path.closed, self.pen.grip) {
            let to = page.to_canvas(q);
            let next = BezierPath { points: vec![*l, if near_first { *first } else { PathPoint::corner(to.x, to.y) }], closed: false };
            p.add(egui::Shape::line(next.flatten(24).iter().map(|q| page.at(*q)).collect(), Stroke::new(1.2, Color32::from_white_alpha(120))));
        }
        if let Some(q) = self.pen.picked.and_then(|i| path.points.get(i)) {
            for h in [q.handle_in, q.handle_out].into_iter().filter(|h| *h != [0.0; 2]) {
                line(vec![page.at(q.pos), page.at(add(q.pos, h))]);
                p.circle(page.at(add(q.pos, h)), 4.0, Color32::WHITE, Stroke::new(1.0, Color32::BLACK));
            }
        }
        for (i, q) in path.points.iter().enumerate() {
            let (at, on) = (page.at(q.pos), self.pen.picked == Some(i));
            if i == 0 && near_first {
                p.circle_stroke(at, 9.0, Stroke::new(1.5, Color32::WHITE));
            }
            let r = egui::Rect::from_center_size(at, vec2(8.0, 8.0));
            p.rect_filled(r.expand(1.0), 1.0, Color32::BLACK);
            p.rect_filled(r, 1.0, if on { theme::ACCENT } else { Color32::WHITE });
        }
    }

    /// Paints the path on the layer (or its mask): filled, or as a line in the brush in use.
    fn paint_pen(&mut self, ed: &mut Editor, fill: bool) {
        let frame = current(ed);
        let Some(t) = self.target(ed, frame, DrawTool::Pen) else { return };
        let (w, h) = (ed.seq().width, ed.seq().height);
        let copies = ed.seq().drawing.guides.copies(w, h);
        let mut draw = ed.project.view.draw.clone();
        let show = t.mask_of.is_some() && draw.mask_show;
        let mut raster = t.base.clone();
        if fill {
            let area = pen::area(&self.pen.path, &copies, w, h);
            if t.mask_of.is_some() {
                raster = photo::cover_mask(&t.base, &area, show);
                if let Some(l) = &t.limit {
                    limit_change(&t.base, &mut raster, l);
                }
            } else {
                raster = pen::filled(&t.base, &area, draw.color, draw.opacity / 100.0, t.limit.as_ref());
            }
        } else {
            if t.mask_of.is_some() {
                draw = draw.for_mask(DrawTool::Pen).0;
            }
            let Some(spec) = draw.brush_spec(DrawTool::Pen) else { return };
            let custom = draw.custom_brush(DrawTool::Pen, &ed.brushes).cloned();
            let stroke = halos_core::paint::Stroke::new(spec, &raster, w, h).with_brush(custom.as_ref()).with_limit(t.limit.clone()).with_pressure(draw.pressure(DrawTool::Pen, &ed.brushes)).with_edge(draw.edge(DrawTool::Pen, &ed.brushes)).with_copies(copies);
            pen::outlined(&mut raster, stroke, &self.pen.path);
            if show {
                raster = photo::shown_by_white(&raster);
            }
        }
        raster.prune();
        if ed.edit(Edit::SetCel { frame: t.frame, layer: t.layer, raster, vectors: None }) {
            self.pen.used = true;
            if t.mask_of.is_none() {
                ed.used_color();
            }
        }
    }

    /// What the path surrounds is selected, or is all that shows of the layer.
    fn cut_pen(&mut self, ed: &mut Editor, mask: bool) {
        let (w, h) = (ed.seq().width, ed.seq().height);
        let area = pen::area(&self.pen.path, &ed.seq().drawing.guides.copies(w, h), w, h);
        if !mask {
            self.select(ed, Some(area));
            ed.status = "Selected: brushes, fills and adjustments stay inside".into();
        } else {
            let mut d = ed.seq().drawing.clone();
            let Some(l) = ed.project.view.draw.active_layer(&d) else { return };
            if d.layers.iter().any(|x| x.id == l && x.locked) {
                ed.status = "The layer is locked".into();
                return;
            }
            d.add_mask(l, photo::hidden_outside(Some(&area)));
            if !ed.edit(Edit::SetDrawing(d)) {
                return;
            }
            ed.status = "Everything around the path is hidden, not erased".into();
        }
        self.pen.clear();
    }
}

/// Over the Tray while the Pen is in use.
pub(super) fn options(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    if paint.pen.path.points.len() < 2 {
        ui.add_space(6.0);
        ui.label(RichText::new("Click for corners, drag for curves").color(theme::TEXT_DIM));
        ui.add_space(6.0);
        return;
    }
    let area = paint.pen.path.points.len() >= 3 || paint.pen.path.closed;
    if area && pill(ui, icon::PAINT_BUCKET, "Fill", false).on_hover_text("Fills it with the color in use").clicked() {
        paint.paint_pen(ed, true);
    }
    if pill(ui, icon::PAINT_BRUSH, "Outline", false).on_hover_text("Draws along it with the brush, size and color in use").clicked() {
        paint.paint_pen(ed, false);
    }
    if area && pill(ui, icon::SELECTION, "Select", false).on_hover_text("Selects what's inside").clicked() {
        paint.cut_pen(ed, false);
    }
    if area && !paint.pen.path.points.is_empty() && pill(ui, icon::MASK_HAPPY, "Mask", false).on_hover_text("Shows only what's inside. Nothing is erased").clicked() {
        paint.cut_pen(ed, true);
    }
    divider(ui);
    if pill(ui, icon::X, "Clear", false).on_hover_text("Drops the path. What's painted stays").clicked() {
        paint.pen.clear();
    }
}

/// Whether the Pen can be used here (pixel art has its own shapes).
pub(super) fn can(ed: &Editor) -> bool {
    image::is_image(ed) && !image::is_pixels(ed)
}

#[cfg(test)]
pub(super) fn shape(paint: &Paint) -> (usize, bool) {
    (paint.pen.path.points.len(), paint.pen.path.closed)
}
