//! Pen, mouse and finger input on the Animation canvas: strokes, fills, selections,
//! transforms, liquify, and dragging guides, crop frames and text.
//!
//! - Pen pressure comes from touch events (Windows Ink pens arrive as touches with force);
//!   a mouse draws at full pressure. Pen samples are steadied (Stabilizer, Weighted), kept
//!   to the drawing guide (assist), then rounded into a curve ([`PenCurve`]) so fast
//!   strokes don't show corners. Holding still at the end turns a stroke into a clean
//!   shape (QuickShape).
//! - The Transform tool remembers the drawing as it was, so moving, turning and resizing
//!   again and again doesn't blur it: every step is made from the first one.

use std::sync::Arc;

use egui::{Color32, CursorIcon, Pos2, Rect, Vec2, vec2};
use halos_core::drawing::{FillOptions, LassoKind};
use halos_core::guides::{Assist, Copy6, place};
use halos_core::paint::{self, BrushSpec, PaintLimit, PenCurve, Point, Raster, Steady, Stroke};
use halos_core::pixel;
use halos_core::quickshape::Shape;
use halos_core::selection::Join;
use halos_core::transform::{Lifted, Reshape, lift};
use halos_core::warp::{Bend, Liquify, LiquifyMode};
use halos_core::{DrawTool, Edit, GuideKind, Guides, Id, Selection, VectorStroke};

use super::anim_paint::{Page, Paint, Preview, ROTATE_STEM, badge, cel_sig, rot_vec};
use super::anim_tasks::Task;
use crate::app::Editor;
use crate::theme;

const ROTATE_HIT: f32 = 10.0;
const NODE_HIT: f32 = 8.0;
/// The smallest a side can be made, canvas px.
const MIN_SIDE: f32 = 4.0;
/// How long the pen rests before a stroke becomes a clean shape, and how far it may
/// tremble meanwhile (screen px).
const HOLD: f64 = 0.55;
const TREMBLE: f32 = 4.0;
/// How near things jump to the canvas's middle and edges (screen px).
const SNAP: f32 = 7.0;

/// How the Transform tool changes a drawing.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum XfMode {
    /// Corners and sides pull freely.
    #[default]
    Free,
    /// Keeps its proportions.
    Uniform,
    /// Each corner goes where it's dragged, in perspective.
    Distort,
    /// A net of points that bends.
    Warp,
}

/// Settings of the canvas tools that last until Halos closes.
pub struct Options {
    pub xf: XfMode,
    pub snap: bool,
    /// How hard Liquify pushes, percent.
    pub strength: f32,
    pub join: Join,
    /// Softness of a selection's edge, px.
    pub feather: f32,
    /// The tool to go back to after picking a color.
    pub last_tool: DrawTool,
    /// No lines between the pixels of pixel art seen from near.
    pub no_grid: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { xf: XfMode::Free, snap: false, strength: 60.0, join: Join::Replace, feather: 0.0, last_tool: DrawTool::Brush, no_grid: false }
    }
}

/// A stroke in progress.
pub(super) struct Live {
    /// Stabilizer and weighted paint.
    steady: Steady,
    /// Drawing assist, and whether it has let anything through yet.
    assist: Option<Assist>,
    /// Rounds the steadied samples into a curve.
    curve: PenCurve,
    /// Painting pixels (brush, eraser, blur, smudge); `None` for the Vector Pen.
    stroke: Option<Stroke>,
    /// Starts the stroke over (QuickShape).
    make: Box<dyn Fn(&Raster) -> Stroke>,
    pub raster: Raster,
    /// The layer's vector strokes (the eraser cuts them as it goes).
    pub vectors: Vec<VectorStroke>,
    vectors_changed: bool,
    /// The layer before the stroke.
    base: (Raster, Vec<VectorStroke>),
    /// The eraser: where the tip of each copy of the pen was (x, y, radius).
    eraser: Option<Vec<Option<[f32; 3]>>>,
    /// A Vector Pen line being drawn: its brush and points so far.
    pen: Option<(BrushSpec, Vec<Point>)>,
    /// The pen and its mirror images.
    copies: Vec<Copy6>,
    guides: Guides,
    /// Where paint may go on the layer (alpha lock, clipped to the layer below, selected).
    limit: Option<PaintLimit>,
    /// Whether and how the brush answers to the pen's pressure.
    pressure: paint::Pressure,
    even: paint::EvenPressure,
    spec: BrushSpec,
    /// The pen's own points.
    raw: Vec<Point>,
    /// The clean shape it became, and where it was taken hold of.
    shape: Option<(Shape, [f32; 2])>,
    can_shape: bool,
    /// Pixel art: the pen's points as they are, neither rounded nor steadied.
    exact: bool,
    /// Where the pen last moved away from, and when; and whether that was looked at.
    rest: (Pos2, f64, bool),
    /// The Heal brush: the marks are filled in once the pen lifts.
    heal: bool,
    pub frame: Id,
    pub layer: Id,
}

impl Live {
    fn add(&mut self, p: Point) {
        if self.exact {
            self.raw.push(p);
            self.steer(p);
            return;
        }
        let p = Point { pressure: self.pressure.force(&self.spec, self.even.next(p.pressure)), ..p };
        self.raw.push(p);
        if let Some(q) = self.steady.next(p) {
            self.steer(q);
        }
    }

    /// A steadied pen point: kept to the guide, rounded into the curve, then drawn.
    fn steer(&mut self, p: Point) {
        let p = match &mut self.assist {
            Some(a) => match a.follow(p) {
                Some(p) => p,
                None => return,
            },
            None => p,
        };
        if self.exact {
            self.draw_points(&[p]);
            return;
        }
        let mut pts = Vec::new();
        self.curve.push(p, &mut pts);
        self.draw_points(&pts);
    }

    /// The pen lifted.
    fn finish(&mut self) {
        if self.shape.is_some() {
            return;
        }
        if let Some(q) = self.steady.finish() {
            self.steer(q);
        }
        let mut tail = Vec::new();
        self.curve.finish(&mut tail);
        if tail.is_empty() && self.assist.is_some() && self.raw.len() < 8 {
            // Too short to have a direction: a dot.
            tail.extend(self.raw.first().copied());
        }
        self.draw_points(&tail);
        if let Some(s) = &mut self.stroke {
            s.finish(&mut self.raster);
        }
    }

    fn draw_points(&mut self, pts: &[Point]) {
        for &q in pts {
            if let Some((_, line)) = &mut self.pen {
                line.push(q);
                continue;
            }
            if let Some(s) = &mut self.stroke {
                s.add(&mut self.raster, q);
            }
            self.cut(q);
        }
    }

    /// The eraser cuts Vector Pen lines under its tip (and the tip's mirror images).
    fn cut(&mut self, q: Point) {
        let (Some(last), Some(stroke)) = (&mut self.eraser, &self.stroke) else { return };
        let r = stroke.radius(q.pressure);
        for (m, last) in self.copies.iter().zip(last.iter_mut()) {
            let (x, y) = place(m, q.x, q.y);
            let tip = [x, y, r];
            self.vectors_changed |= halos_core::vector::erase(&mut self.vectors, last.unwrap_or(tip), tip);
            *last = Some(tip);
        }
    }

    /// Draws `shape` in place of what was drawn by hand.
    fn put_shape(&mut self, shape: &Shape) {
        let force = self.raw.iter().map(|p| p.pressure).sum::<f32>() / self.raw.len().max(1) as f32;
        let pts = shape.stroke(force);
        (self.raster, self.vectors, self.vectors_changed) = (self.base.0.clone(), self.base.1.clone(), false);
        if let Some((_, line)) = &mut self.pen {
            *line = pts;
            return;
        }
        let s = (self.make)(&self.base.0);
        paint::run_stroke(&mut self.raster, s, &pts);
        if let Some(last) = &mut self.eraser {
            last.fill(None);
        }
        for p in pts {
            self.cut(p);
        }
    }

    /// The Vector Pen line so far, with its mirror images.
    pub fn pen_lines(&self, w: u32, h: u32) -> Option<Vec<VectorStroke>> {
        let (spec, pts) = self.pen.as_ref().filter(|(_, p)| !p.is_empty())?;
        let line = VectorStroke { color: [spec.color[0], spec.color[1], spec.color[2], (spec.color[3] as f32 * spec.opacity).round() as u8], size: spec.size, smooth: false, points: pts.iter().map(|p| [p.x, p.y, p.pressure]).collect() };
        Some(self.guides.copy_line(line, w, h))
    }
}

/// The Transform tool's hold on a layer's drawing (or its selected part).
pub(super) struct Xform {
    pub frame: Id,
    pub layer: Id,
    pub lifted: Lifted,
    /// The layer's mask as it was, which moves along (unless only a selection moves).
    pub mask: Option<(Id, Raster)>,
    /// The box around it, before any change.
    pub from: [f32; 4],
    /// What has been done to it since, and while something is being dragged.
    pub shape: Reshape,
    pub now: Option<Reshape>,
    /// Lines shown while it sits on the canvas's middle or an edge (canvas x, canvas y).
    snapped: [Option<f32>; 2],
}

fn mid(b: [f32; 4]) -> [f32; 2] {
    [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]
}

fn corners_of(b: [f32; 4]) -> [[f32; 2]; 4] {
    [[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]]
}

fn unchanged(b: [f32; 4]) -> Reshape {
    Reshape::Affine { center: mid(b), scale: [1.0; 2], turn: 0.0, by: [0.0; 2] }
}

/// `s` with every point then sent through `f` (points and corners only; for plain boxes
/// use the arithmetic below, which stays exact).
fn moved(s: &Reshape, d: [f32; 2]) -> Reshape {
    let mut s = s.clone();
    match &mut s {
        Reshape::Affine { by, .. } => *by = [by[0] + d[0], by[1] + d[1]],
        Reshape::Bend { to, .. } => to.points_mut().iter_mut().for_each(|p| *p = [p[0] + d[0], p[1] + d[1]]),
    }
    s
}

fn turned(s: &Reshape, around: [f32; 2], a: f32) -> Reshape {
    let mut s = s.clone();
    match &mut s {
        Reshape::Affine { turn, .. } => *turn += a,
        Reshape::Bend { to, .. } => {
            for p in to.points_mut() {
                let v = rot_vec(vec2(p[0] - around[0], p[1] - around[1]), a);
                *p = [around[0] + v.x, around[1] + v.y];
            }
        }
    }
    s
}

impl Xform {
    /// The four corners where they are now.
    pub fn box_now(&self) -> [[f32; 2]; 4] {
        let s = self.now.as_ref().unwrap_or(&self.shape);
        corners_of(self.from).map(|p| s.map(p))
    }

    fn center(&self) -> [f32; 2] {
        let c = self.box_now();
        [c.iter().map(|p| p[0]).sum::<f32>() / 4.0, c.iter().map(|p| p[1]).sum::<f32>() / 4.0]
    }

    /// The upright box around it now.
    fn bounds(&self) -> [f32; 4] {
        let s = self.now.as_ref().unwrap_or(&self.shape);
        let pts: Vec<[f32; 2]> = match s {
            Reshape::Bend { to, .. } => to.points().to_vec(),
            _ => self.box_now().to_vec(),
        };
        pts.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])])
    }

    /// The points that can be dragged: corners (from the top left, clockwise), then with
    /// Free and Uniform the sides (top, right, bottom, left); or the net.
    pub fn nodes(&self, mode: XfMode) -> Vec<[f32; 2]> {
        let s = self.now.as_ref().unwrap_or(&self.shape);
        match mode {
            XfMode::Warp => self.net(s).points().to_vec(),
            XfMode::Distort => self.box_now().to_vec(),
            _ => {
                let c = self.box_now();
                let side = |i: usize| [(c[i][0] + c[(i + 1) % 4][0]) / 2.0, (c[i][1] + c[(i + 1) % 4][1]) / 2.0];
                c.into_iter().chain((0..4).map(side)).collect()
            }
        }
    }

    /// The rotate handle: where its stem starts and the handle, on screen.
    pub fn stem(&self, _mode: XfMode, page: Page) -> Option<(Pos2, Pos2)> {
        let c = self.box_now().map(|p| page.at(p));
        let top = c[0].lerp(c[1], 0.5);
        let out = top - page.at(self.center());
        let out = if out.length() > 0.5 { out.normalized() } else { vec2(0.0, -1.0) };
        Some((top, top + out * ROTATE_STEM))
    }

    /// `s` as a bend with a point on each corner, or a net of them.
    fn corners(&self, s: &Reshape) -> Bend {
        match s {
            Reshape::Bend { to: b @ Bend::Corners(_), .. } => b.clone(),
            _ => Bend::Corners(corners_of(self.from).map(|p| s.map(p))),
        }
    }

    fn net(&self, s: &Reshape) -> Bend {
        if let Reshape::Bend { to: b @ Bend::Net(_), .. } = s {
            return b.clone();
        }
        let mut b = Bend::net(self.from);
        b.points_mut().iter_mut().for_each(|p| *p = s.map(*p));
        b
    }

    /// Node `i` of a box dragged to `p` with the opposite side staying where it is.
    fn pulled(&self, start: &Reshape, i: usize, p: [f32; 2], uniform: bool) -> Reshape {
        let Reshape::Affine { center, scale, turn, .. } = *start else { return start.clone() };
        let c = corners_of(self.from);
        let side = |i: usize| [(c[i][0] + c[(i + 1) % 4][0]) / 2.0, (c[i][1] + c[(i + 1) % 4][1]) / 2.0];
        let at = |i: usize| if i < 4 { c[i] } else { side(i - 4) };
        let (node, anchor) = (at(i), at(if i < 4 { (i + 2) % 4 } else { 4 + (i - 2) % 4 }));
        let fixed = start.map(anchor);
        let v = rot_vec(vec2(p[0] - fixed[0], p[1] - fixed[1]), -turn);
        let size = [node[0] - anchor[0], node[1] - anchor[1]];
        // Thin drawings (a straight line) still have something to pull.
        let raw = size.map(|s| if s.abs() < 1.0 { s.signum() } else { s });
        let least = |k: usize| (MIN_SIDE / raw[k].abs()).min(1.0);
        let sign = scale.map(|s| if s < 0.0 { -1.0 } else { 1.0 });
        let mut to = scale;
        if uniform {
            let was = [raw[0] * scale[0], raw[1] * scale[1]];
            // A side pulls along its own direction only.
            let was = if i < 4 { was } else { [was[0] * f32::from(i % 2 == 1), was[1] * f32::from(i % 2 == 0)] };
            let len = (was[0] * was[0] + was[1] * was[1]).max(1.0);
            let k = ((v.x * was[0] + v.y * was[1]) / len).max(0.01);
            to = [scale[0] * k, scale[1] * k];
        } else {
            if i < 4 || i % 2 == 1 {
                to[0] = (v.x / raw[0] * sign[0]).max(least(0)) * sign[0];
            }
            if i < 4 || i % 2 == 0 {
                to[1] = (v.y / raw[1] * sign[1]).max(least(1)) * sign[1];
            }
        }
        let a = rot_vec(vec2((anchor[0] - center[0]) * to[0], (anchor[1] - center[1]) * to[1]), turn);
        Reshape::Affine { center, scale: to, turn, by: [fixed[0] - center[0] - a.x, fixed[1] - center[1] - a.y] }
    }
}

/// What the Transform tool has hold of.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Grip {
    Move,
    Turn { around: Pos2, start: f32 },
    Node(usize),
}

/// The layer a tool works on, as it was.
pub(super) struct Target {
    pub frame: Id,
    pub layer: Id,
    pub base: Raster,
    pub vectors: Vec<VectorStroke>,
    pub limit: Option<PaintLimit>,
    /// The layer whose mask this is, when it isn't a layer's own picture.
    pub mask_of: Option<Id>,
}

/// What a press on the canvas is doing until release (strokes are [`Live`]).
pub(super) enum Drag {
    Transform { grip: Grip, start: Reshape, from: Pos2 },
    Lasso { pts: Vec<[f32; 2]>, screen: Pos2, join: Join, before: Option<Arc<Selection>>, tolerance: f32 },
    Fill { at: (i32, i32), screen: Pos2, base: f32, options: FillOptions, t: Box<Target> },
    /// A line, rectangle or ellipse from one corner to the other.
    Shape { from: [f32; 2], to: [f32; 2], t: Box<Target> },
    /// A gradient from one point to another.
    Gradient { from: [f32; 2], to: [f32; 2], t: Box<Target> },
    /// Picking a color: the one under the pointer, and the pointer.
    Pick { color: Option<[u8; 3]>, at: Pos2 },
    Liquify { at: Pos2 },
    /// The guide's middle or a vanishing point.
    Guide(usize),
    /// A crop handle (corners then sides as in [`Xform::nodes`]; `None`: all of it).
    Crop { node: Option<usize>, start: [f32; 4], from: Pos2 },
    Text { start: [f32; 2], from: Pos2 },
}

/// Liquify at work on a layer; kept between strokes, so pushing on doesn't blur.
pub(super) struct LiquifyAt {
    frame: Id,
    layer: Id,
    sig: u64,
    work: Liquify,
    out: Raster,
    limit: Option<PaintLimit>,
}

/// The guide's points that can be dragged, as fractions of the canvas.
pub(super) fn guide_points(g: &Guides) -> Vec<[f32; 2]> {
    match g.kind {
        GuideKind::Off => Vec::new(),
        GuideKind::Perspective => g.vanishing.clone(),
        _ => vec![g.center],
    }
}

impl Paint {
    /// An open job (cropping, adjusting, text) has the canvas to itself.
    pub fn busy(&self) -> bool {
        matches!(self.task, Some(Task::Crop(_) | Task::Adjust(_) | Task::Text(_) | Task::Pixelate(_) | Task::Save(_)))
    }

    pub fn is_rotating(&self) -> bool {
        matches!(self.drag, Some(Drag::Transform { grip: Grip::Turn { .. }, .. }))
    }

    /// The Transform handle being dragged.
    pub fn active_corner(&self) -> Option<usize> {
        match self.drag {
            Some(Drag::Transform { grip: Grip::Node(i), .. }) => Some(i),
            _ => None,
        }
    }

    /// Pointer and pen input on the canvas. `over` is true when the pointer is on the
    /// canvas with nothing in front of it.
    pub fn input(&mut self, ui: &egui::Ui, ed: &mut Editor, page: Page, over: bool, frame: usize) {
        let events = ui.input(|i| i.events.clone());
        let touch = events.iter().any(|e| matches!(e, egui::Event::Touch { .. }));
        let shift = ui.input(|i| i.modifiers.shift);
        let mut force = 1.0f32;
        for e in &events {
            match e {
                egui::Event::Touch { pos, force: f, phase, .. } => {
                    force = f.unwrap_or(1.0);
                    if matches!(phase, egui::TouchPhase::Start | egui::TouchPhase::Move) {
                        self.go(ui, ed, page, *pos, force, shift, frame);
                    }
                }
                egui::Event::PointerMoved(pos) if !touch => self.go(ui, ed, page, *pos, 1.0, shift, frame),
                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers } => {
                    let near = page.rect.expand(64.0).contains(*pos) || !page.is_flat() || !matches!(ed.project.view.draw.tool, DrawTool::Brush | DrawTool::Eraser);
                    if over && near && !egui::Popup::is_any_open(ui.ctx()) {
                        self.press(ui, ed, page, *pos, force, *modifiers, frame);
                    }
                }
                egui::Event::PointerButton { button: egui::PointerButton::Primary, pressed: false, .. } => self.release(ed, page),
                egui::Event::PointerGone if !ui.input(|i| i.pointer.primary_down()) => self.release(ed, page),
                _ => {}
            }
        }
        // Shapes and gradients: once per screen update, however many points came in.
        if std::mem::take(&mut self.sketch_due) {
            self.sketch(ed);
        }
        // A press that ended outside the window.
        if self.is_drawing() && !ui.input(|i| i.pointer.primary_down()) && !touch {
            self.release(ed, page);
        }
        self.hold(ui, ed, page);
    }

    /// Drops what is being drawn or dragged, leaving the drawing as it was.
    pub fn cancel(&mut self) {
        self.live = None;
        self.pen.let_go();
        if matches!(self.drag.take(), Some(Drag::Liquify { .. })) {
            self.liquify = None;
        }
        self.preview = None;
        if let Some(x) = &mut self.xf {
            x.now = None;
        }
    }

    /// Esc: ends the latest thing begun. `false` when there was nothing to end.
    pub fn escape(&mut self, ed: &mut Editor) -> bool {
        if self.is_drawing() {
            self.cancel();
        } else if self.task.is_none() && self.pen_escape(ed) {
            // The path is closed, or let go.
        } else if !self.poly.is_empty() {
            self.poly.clear();
        } else if self.task.take().is_some() {
            self.preview = None;
        } else if self.start {
            self.start = false;
        } else if ed.project.view.draw.selection.is_some() {
            self.select(ed, None);
        } else {
            return false;
        }
        true
    }

    /// The layer to change in frame `frame`, or says why it can't be changed.
    pub(super) fn target(&self, ed: &mut Editor, frame: usize, tool: DrawTool) -> Option<Target> {
        let s = ed.seq();
        let (w, h, d) = (s.width, s.height, &s.drawing);
        let draw = &ed.project.view.draw;
        let layer = draw.active_layer(d).and_then(|id| d.layers.iter().find(|l| l.id == id))?;
        let f = d.frames.get(frame)?;
        let no = if layer.locked {
            Some(format!("{} is locked", layer.name))
        } else if !d.shows(layer.id) {
            Some(format!("{} is hidden", layer.name))
        } else if self.job.is_some() {
            Some("One moment…".into())
        } else if layer.adjust.is_some() && draw.mask_target(d, tool).is_none() {
            Some(format!("{} is an adjustment: pick the picture's layer first", layer.name))
        } else {
            None
        };
        let mask = draw.mask_target(d, tool);
        let id = mask.unwrap_or(layer.id);
        let t = Target { frame: f.id, layer: id, base: f.cel(id).cloned().unwrap_or_default(), vectors: f.vectors(id).to_vec(), limit: draw.limit(d, frame, id, w, h), mask_of: mask.map(|_| layer.id) };
        if let Some(no) = no {
            ed.status = no;
            return None;
        }
        Some(t)
    }

    // -----------------------------------------------------------------------------
    // Press

    #[allow(clippy::too_many_arguments)]
    fn press(&mut self, ui: &egui::Ui, ed: &mut Editor, page: Page, pos: Pos2, force: f32, mods: egui::Modifiers, frame: usize) {
        let mut tool = ed.project.view.draw.tool;
        let at = page.to_canvas(pos);
        let (w, h) = (ed.seq().width, ed.seq().height);
        match &self.task {
            Some(Task::Crop(c)) => {
                let node = box_nodes(c.rect).iter().position(|n| page.at(*n).distance(pos) <= NODE_HIT * 1.5);
                let inside = at.x >= c.rect[0] && at.x <= c.rect[2] && at.y >= c.rect[1] && at.y <= c.rect[3];
                if node.is_some() || inside {
                    self.drag = Some(Drag::Crop { node, start: c.rect, from: at });
                }
                return;
            }
            Some(Task::Text(t)) => {
                self.drag = Some(Drag::Text { start: t.at, from: at });
                return;
            }
            Some(Task::Pixelate(_) | Task::Save(_)) => return,
            Some(Task::Adjust(_)) => {
                ed.status = "Apply or cancel the adjustment first".into();
                return;
            }
            Some(Task::Guide) => {
                let g = &ed.seq().drawing.guides;
                if let Some(i) = guide_points(g).iter().position(|q| page.at([q[0] * w as f32, q[1] * h as f32]).distance(pos) <= 12.0) {
                    self.drag = Some(Drag::Guide(i));
                    return;
                }
            }
            None => {}
        }
        if tool == DrawTool::Hand {
            return;
        }
        ed.playing = false;
        if mods.alt && !matches!(tool, DrawTool::Lasso | DrawTool::Select | DrawTool::Clone | DrawTool::Pen) {
            tool = DrawTool::Eyedropper;
        }
        match tool {
            DrawTool::Eyedropper => self.drag = Some(Drag::Pick { color: color_under(ed, frame, at), at: pos }),
            DrawTool::Lasso => self.press_lasso(ed, at, pos, mods, frame),
            DrawTool::Select => self.press_transform(ed, page, at, pos, frame),
            DrawTool::Fill => {
                let Some(t) = self.target(ed, frame, tool) else { return };
                let options = ed.project.view.draw.fill_options(&ed.seq().drawing).clone();
                let drag = Drag::Fill { at: (at.x.floor() as i32, at.y.floor() as i32), screen: pos, base: options.tolerance, options, t: Box::new(t) };
                self.drag = Some(drag);
                self.pour(ed, frame);
            }
            DrawTool::Shape | DrawTool::Gradient => {
                let Some(t) = self.target(ed, frame, tool) else { return };
                let (from, to, t) = ([at.x, at.y], [at.x, at.y], Box::new(t));
                self.drag = Some(if tool == DrawTool::Shape { Drag::Shape { from, to, t } } else { Drag::Gradient { from, to, t } });
                self.sketch_due = true;
            }
            DrawTool::Liquify => self.press_liquify(ed, at, pos, frame),
            DrawTool::Pen => self.press_pen(page, [at.x, at.y], pos, mods),
            _ => self.press_stroke(ui, ed, tool, at, pos, force, mods, frame),
        }
        ui.ctx().request_repaint();
    }

    #[allow(clippy::too_many_arguments)]
    fn press_stroke(&mut self, ui: &egui::Ui, ed: &mut Editor, tool: DrawTool, at: Pos2, pos: Pos2, force: f32, mods: egui::Modifiers, frame: usize) {
        if tool == DrawTool::Clone && (mods.alt || ed.project.view.draw.clone_from.is_none()) {
            ed.project.view.draw.clone_from = Some([at.x, at.y]);
            ed.status = "Copying from here. Paint where it should go; Alt+click picks another spot".into();
            return;
        }
        let Some(t) = self.target(ed, frame, tool) else { return };
        let (w, h) = (ed.seq().width, ed.seq().height);
        let guides = ed.seq().drawing.guides.clone();
        let mut draw = ed.project.view.draw.clone();
        let mut tool = tool;
        if t.mask_of.is_some() {
            (draw, tool) = draw.for_mask(tool);
        }
        let Some(mut spec) = draw.brush_spec(tool) else { return };
        let pixels = draw.pixel_pen(&ed.seq().drawing, tool);
        if let Some(p) = &pixels {
            spec.size = p.size as f32;
        }
        let exact = pixels.is_some();
        let is_pen = tool == DrawTool::Brush && spec.kind.is_vector() && !exact;
        // Shift+click: straight on from where the last stroke ended.
        let line = self.last_end.filter(|e| mods.shift && tool != DrawTool::Clone && (e.0, e.1) == (t.frame, t.layer)).map(|e| e.2);
        let custom = draw.custom_brush(tool, &ed.brushes).cloned();
        let (pressure, edge) = (draw.pressure(tool, &ed.brushes), draw.edge(tool, &ed.brushes));
        let textured = (tool == DrawTool::Eraser && draw.textured_eraser).then(|| if draw.custom.is_some() { draw.custom_brush(DrawTool::Brush, &ed.brushes).cloned() } else { None });
        let copies = if tool == DrawTool::Clone { Guides::default().copies(w, h) } else { guides.copies(w, h) };
        let clone = (tool == DrawTool::Clone).then(|| {
            let from = draw.clone_from.unwrap_or_default();
            (Arc::new(halos_core::vector::flatten(&t.base, &t.vectors, w, h).into_owned()), [(from[0] - at.x).round() as i32, (from[1] - at.y).round() as i32])
        });
        let make = {
            let (limit, copies) = (t.limit.clone(), copies.clone());
            Box::new(move |r: &Raster| {
                let mut s = Stroke::new(spec, r, w, h).with_brush(custom.as_ref()).with_limit(limit.clone()).with_pixels(pixels.clone());
                if let Some(own) = &textured {
                    s = s.textured(own.as_ref());
                }
                s = s.with_pressure(pressure).with_edge(edge);
                match &clone {
                    Some((picture, by)) => s.cloning(picture.clone(), *by),
                    None => s.with_copies(copies.clone()),
                }
            }) as Box<dyn Fn(&Raster) -> Stroke>
        };
        // On a limited layer the eraser leaves Vector Pen lines alone (it can't cut them
        // only partly inside the limit).
        let cuts = tool == DrawTool::Eraser && !t.vectors.is_empty();
        if cuts && t.limit.is_some() {
            ed.status = "Vector lines can't be erased inside a selection or locked area".into();
        }
        let mut live = Live {
            pressure,
            even: Default::default(),
            spec,
            steady: draw.steady(),
            assist: Assist::new(&guides, w, h),
            curve: PenCurve::default(),
            stroke: (!is_pen).then(|| make(&t.base)),
            make,
            raster: t.base.clone(),
            vectors: t.vectors.clone(),
            vectors_changed: false,
            base: (t.base, t.vectors),
            eraser: (cuts && t.limit.is_none()).then(|| vec![None; copies.len()]),
            pen: is_pen.then(|| (spec, Vec::new())),
            copies,
            guides,
            limit: t.limit,
            raw: Vec::new(),
            shape: None,
            exact,
            can_shape: !exact && line.is_none() && draw.quick_shape && matches!(tool, DrawTool::Brush | DrawTool::Eraser),
            rest: (pos, ui.input(|i| i.time), false),
            heal: tool == DrawTool::Heal,
            frame: t.frame,
            layer: t.layer,
        };
        if let Some([x, y]) = line {
            let pressure = if exact { force } else { pressure.force(&spec, force) };
            live.draw_points(&[Point { x, y, pressure }, Point { x: at.x, y: at.y, pressure }]);
        }
        live.add(Point { x: at.x, y: at.y, pressure: force });
        self.live = Some(live);
        if tool == DrawTool::Brush && t.mask_of.is_none() {
            ed.used_color();
        }
    }

    fn press_transform(&mut self, ed: &mut Editor, page: Page, at: Pos2, pos: Pos2, frame: usize) {
        if self.target(ed, frame, DrawTool::Select).is_none() {
            return;
        }
        self.hold_drawing(ed, frame);
        let Some(x) = &self.xf else {
            ed.status = "Nothing is drawn here to transform".into();
            return;
        };
        let grip = self.grip_at(x, page, pos).unwrap_or(Grip::Move);
        self.drag = Some(Drag::Transform { grip, start: x.shape.clone(), from: at });
    }

    /// The handle under `pos`.
    fn grip_at(&self, x: &Xform, page: Page, pos: Pos2) -> Option<Grip> {
        if let Some((_, handle)) = x.stem(self.opt.xf, page)
            && pos.distance(handle) <= ROTATE_HIT
        {
            let around = page.at(x.center());
            return Some(Grip::Turn { around, start: (pos - around).angle() });
        }
        let near = |(i, q): (usize, &[f32; 2])| Some((i, page.at(*q).distance(pos))).filter(|n| n.1 <= NODE_HIT);
        x.nodes(self.opt.xf).iter().enumerate().filter_map(near).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| Grip::Node(i))
    }

    fn press_lasso(&mut self, ed: &mut Editor, at: Pos2, pos: Pos2, mods: egui::Modifiers, frame: usize) {
        let join = if mods.shift {
            Join::Add
        } else if mods.alt {
            Join::Remove
        } else {
            self.opt.join
        };
        let before = self.sharp_selection(ed);
        self.drag = Some(Drag::Lasso { pts: vec![[at.x, at.y]], screen: pos, join, before, tolerance: if ed.seq().drawing.pixel_art { 0.0 } else { 12.0 } });
        if ed.project.view.draw.lasso == LassoKind::Automatic {
            self.pick_similar(ed, frame);
        }
    }

    fn press_liquify(&mut self, ed: &mut Editor, at: Pos2, pos: Pos2, frame: usize) {
        let Some(t) = self.target(ed, frame, DrawTool::Liquify) else { return };
        let (w, h) = (ed.seq().width, ed.seq().height);
        let f = &ed.seq().drawing.frames[frame];
        let sig = cel_sig(f, t.layer);
        let same = self.liquify.as_ref().is_some_and(|l| (l.frame, l.layer, l.sig) == (t.frame, t.layer, sig));
        if !same {
            let art = halos_core::vector::flatten(&t.base, &t.vectors, w, h).into_owned();
            if art.is_empty() {
                ed.status = "Nothing is drawn here to push around".into();
                return;
            }
            self.liquify = Some(LiquifyAt { frame: t.frame, layer: t.layer, sig, work: Liquify::new(&art, w, h), out: art, limit: None });
        }
        if let Some(l) = &mut self.liquify {
            l.limit = t.limit;
        }
        self.drag = Some(Drag::Liquify { at: pos });
        self.push(ed, at);
    }

    /// The Liquify brush is at `at`.
    fn push(&mut self, ed: &Editor, at: Pos2) {
        let d = &ed.project.view.draw;
        let Some(l) = &mut self.liquify else { return };
        l.work.drag(&mut l.out, d.liquify, at.x, at.y, d.size, self.opt.strength / 100.0, l.limit.as_ref());
        self.preview = Some(Preview { frame: l.frame, layer: l.layer, raster: l.out.clone() });
    }

    // -----------------------------------------------------------------------------
    // Drag

    #[allow(clippy::too_many_arguments)]
    fn go(&mut self, ui: &egui::Ui, ed: &mut Editor, page: Page, pos: Pos2, force: f32, shift: bool, frame: usize) {
        let at = page.to_canvas(pos);
        if self.pen.held() {
            self.drag_pen(page, [at.x, at.y], pos, shift);
            return;
        }
        if let Some(l) = &mut self.live {
            if let Some((s, from)) = &l.shape {
                // Pulls the clean shape bigger, smaller and round.
                let s = s.dragged(*from, [at.x, at.y]);
                l.put_shape(&if shift { s.perfect() } else { s });
                return;
            }
            if pos.distance(l.rest.0) > TREMBLE {
                l.rest = (pos, ui.input(|i| i.time), false);
            }
            l.add(Point { x: at.x, y: at.y, pressure: force });
            return;
        }
        let (w, h) = (ed.seq().width as f32, ed.seq().height as f32);
        let least = halos_core::canvas_ops::canvas_min(ed.seq()) as f32;
        match &mut self.drag {
            None => {}
            Some(Drag::Shape { from, to, .. }) => {
                let q = [at.x, at.y];
                *to = if shift { ed.project.view.draw.figure.even(*from, q) } else { q };
                self.sketch_due = true;
            }
            Some(Drag::Gradient { from, to, .. }) => {
                let q = [at.x, at.y];
                *to = if shift { pixel::Figure::Line.even(*from, q) } else { q };
                self.sketch_due = true;
            }
            Some(Drag::Transform { grip, start, from }) => {
                let (grip, start, from) = (*grip, start.clone(), *from);
                self.transform_to(page, grip, start, from, at, pos, shift, [w, h]);
            }
            Some(Drag::Lasso { pts, screen, tolerance, .. }) => match ed.project.view.draw.lasso {
                LassoKind::Automatic => {
                    let base = if ed.seq().drawing.pixel_art { 0.0 } else { 12.0 };
                    *tolerance = (base + (pos.x - screen.x) * 0.25).clamp(0.0, 100.0);
                    self.pick_similar(ed, frame);
                }
                LassoKind::Freehand => pts.push([at.x, at.y]),
                _ => {
                    pts.truncate(1);
                    let a = pts[0];
                    let mut b = [at.x, at.y];
                    if shift {
                        // A square or a circle.
                        let s = (b[0] - a[0]).abs().max((b[1] - a[1]).abs());
                        b = [a[0] + s * (b[0] - a[0]).signum(), a[1] + s * (b[1] - a[1]).signum()];
                    }
                    pts.push(b);
                }
            },
            Some(Drag::Fill { screen, base, options, .. }) => {
                let t = (*base + ((pos.x - screen.x).abs() - 6.0).max(0.0) * (pos.x - screen.x).signum() * 0.25).clamp(0.0, 100.0).round();
                if t != options.tolerance {
                    options.tolerance = t;
                    ed.status = format!("Fill tolerance {t:.0}%");
                    self.pour(ed, frame);
                }
            }
            Some(Drag::Pick { color, at: p }) => (*color, *p) = (color_under(ed, frame, at), pos),
            Some(Drag::Liquify { at: p }) => {
                *p = pos;
                self.push(ed, at);
            }
            Some(Drag::Guide(i)) => {
                let i = *i;
                let mut d = ed.seq().drawing.clone();
                let q = [(at.x / w).clamp(-20.0, 20.0), (at.y / h).clamp(-20.0, 20.0)];
                if d.guides.kind == GuideKind::Perspective {
                    if let Some(v) = d.guides.vanishing.get_mut(i) {
                        *v = q;
                    }
                } else {
                    d.guides.center = q;
                }
                ed.edit_merging(Edit::SetDrawing(d), Some(0x0047_5549 + i as u64));
            }
            Some(Drag::Crop { node, start, from }) => {
                if let Some(Task::Crop(c)) = &mut self.task {
                    let (dx, dy) = ((at.x - from.x).round(), (at.y - from.y).round());
                    let mut r = *start;
                    let (l, t, rt, b) = match node {
                        None => (true, true, true, true),
                        Some(i) => (matches!(i, 0 | 3 | 7), matches!(i, 0 | 1 | 4), matches!(i, 1 | 2 | 5), matches!(i, 2 | 3 | 6)),
                    };
                    if l {
                        r[0] = if rt { r[0] + dx } else { (r[0] + dx).min(r[2] - least) };
                    }
                    if t {
                        r[1] = if b { r[1] + dy } else { (r[1] + dy).min(r[3] - least) };
                    }
                    if rt {
                        r[2] = (r[2] + dx).max(r[0] + least);
                    }
                    if b {
                        r[3] = (r[3] + dy).max(r[1] + least);
                    }
                    c.rect = r;
                }
            }
            Some(Drag::Text { start, from }) => {
                if let Some(Task::Text(t)) = &mut self.task {
                    t.at = [(start[0] + at.x - from.x).round(), (start[1] + at.y - from.y).round()];
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn transform_to(&mut self, page: Page, grip: Grip, start: Reshape, from: Pos2, at: Pos2, pos: Pos2, shift: bool, size: [f32; 2]) {
        let (mode, snap) = (self.opt.xf, self.opt.snap);
        let Some(x) = &mut self.xf else { return };
        x.snapped = [None; 2];
        let now = match grip {
            Grip::Move => {
                let mut by = at - from;
                if shift {
                    // Straight across or down.
                    if by.x.abs() > by.y.abs() { by.y = 0.0 } else { by.x = 0.0 }
                }
                let by = by.round();
                x.now = Some(moved(&start, [by.x, by.y]));
                if snap {
                    let b = x.bounds();
                    let near = SNAP / page.scale;
                    let mut off = [0.0; 2];
                    for k in 0..2 {
                        let spots = [((b[k] + b[k + 2]) / 2.0, size[k] / 2.0), (b[k], 0.0), (b[k + 2], size[k])];
                        if let Some((a, t)) = spots.into_iter().filter(|(a, t)| (a - t).abs() <= near).min_by(|p, q| (p.0 - p.1).abs().total_cmp(&(q.0 - q.1).abs())) {
                            off[k] = t - a;
                            x.snapped[k] = Some(t);
                        }
                    }
                    moved(&start, [by.x + off[0], by.y + off[1]])
                } else {
                    moved(&start, [by.x, by.y])
                }
            }
            Grip::Turn { around, start: s } => {
                use std::f32::consts::{PI, TAU};
                let mut a = ((pos - around).angle() - s + PI).rem_euclid(TAU) - PI;
                if page.flip {
                    a = -a;
                }
                if shift {
                    // Whole turns land on 15° steps, however it was turned before.
                    let was = if let Reshape::Affine { turn, .. } = start { turn } else { 0.0 };
                    let step = 15f32.to_radians();
                    a = ((was + a) / step).round() * step - was;
                }
                let c = page.to_canvas(around);
                turned(&start, [c.x, c.y], a)
            }
            Grip::Node(i) => match mode {
                XfMode::Free | XfMode::Uniform => x.pulled(&start, i, [at.x, at.y], mode == XfMode::Uniform || shift),
                XfMode::Distort | XfMode::Warp => {
                    let mut to = if mode == XfMode::Distort { x.corners(&start) } else { x.net(&start) };
                    let d = at - from;
                    let p = &mut to.points_mut()[i];
                    *p = [p[0] + d.x, p[1] + d.y];
                    Reshape::Bend { from: x.from, to }
                }
            },
        };
        x.now = Some(now);
    }

    /// The shape or gradient being dragged, drawn on its layer.
    fn drawn(&self, ed: &Editor) -> Option<Raster> {
        let (w, h) = (ed.seq().width, ed.seq().height);
        let (d, draw) = (&ed.seq().drawing, &ed.project.view.draw);
        let masked = match self.drag.as_ref()? {
            Drag::Shape { t, .. } | Drag::Gradient { t, .. } => t.mask_of.is_some(),
            _ => return None,
        };
        let own;
        let draw = if masked {
            own = draw.for_mask(draw.tool).0;
            &own
        } else {
            draw
        };
        let done = |r: Raster| if masked && draw.mask_show { halos_core::photo::shown_by_white(&r) } else { r };
        match self.drag.as_ref()? {
            Drag::Shape { from, to, t } => {
                let spec = draw.brush_spec(DrawTool::Shape)?;
                let mut s = Stroke::new(spec, &t.base, w, h)
                    .with_brush(draw.custom_brush(DrawTool::Shape, &ed.brushes))
                    .with_limit(t.limit.clone())
                    .with_pixels(draw.pixel_pen(d, DrawTool::Shape))
                    .with_pressure(draw.pressure(DrawTool::Shape, &ed.brushes))
                    .with_edge(draw.edge(DrawTool::Shape, &ed.brushes))
                    .with_copies(d.guides.copies(w, h));
                let mut out = t.base.clone();
                pixel::figure(&mut s, &mut out, draw.figure, *from, *to, draw.figure_filled);
                Some(done(out))
            }
            Drag::Gradient { from, to, t } => Some(done(pixel::gradient(&t.base, w, h, &draw.gradient(d, *from, *to), t.limit.as_ref()))),
            _ => None,
        }
    }

    fn sketch(&mut self, ed: &Editor) {
        let Some(mut raster) = self.drawn(ed) else { return };
        let (Some(Drag::Shape { t, .. }) | Some(Drag::Gradient { t, .. })) = &self.drag else { return };
        if !t.vectors.is_empty() {
            raster = halos_core::vector::flatten(&raster, &t.vectors, ed.seq().width, ed.seq().height).into_owned();
        }
        self.preview = Some(Preview { frame: t.frame, layer: t.layer, raster });
    }

    /// What a fill makes of its layer, or of its mask.
    fn filled(ed: &Editor, frame: usize, t: &Target, at: (i32, i32), options: &FillOptions) -> Option<Raster> {
        let (s, draw) = (ed.seq(), &ed.project.view.draw);
        match t.mask_of {
            Some(layer) => halos_core::photo::fill_mask(&s.drawing, frame, layer, at, options.tolerance, draw.mask_show, s.width, s.height, t.limit.as_ref()),
            None => options.fill(&s.drawing, frame, t.layer, s.width, s.height, at.0, at.1, draw.color, t.limit.as_ref()),
        }
    }

    /// Runs the fill being dragged.
    fn pour(&mut self, ed: &Editor, frame: usize) {
        let Some(Drag::Fill { at, options, t, .. }) = &self.drag else { return };
        let (w, h) = (ed.seq().width, ed.seq().height);
        let out = Self::filled(ed, frame, t, *at, options);
        self.preview = out.map(|mut raster| {
            // The preview shows pixels only: the layer's lines go on top of them.
            if !t.vectors.is_empty() {
                raster = halos_core::vector::flatten(&raster, &t.vectors, w, h).into_owned();
            }
            Preview { frame: t.frame, layer: t.layer, raster }
        });
    }

    /// Color dropped on the canvas (dragged from the color button).
    pub fn drop_color(&mut self, ed: &mut Editor, page: Page, pos: Pos2, frame: usize) {
        let at = page.to_canvas(pos);
        let Some(t) = self.target(ed, frame, DrawTool::Fill) else { return };
        let options = ed.project.view.draw.fill_options(&ed.seq().drawing).clone();
        self.drag = Some(Drag::Fill { at: (at.x.floor() as i32, at.y.floor() as i32), screen: pos, base: options.tolerance, options, t: Box::new(t) });
        self.release(ed, page);
    }

    /// Selects what looks like the spot under the pen (Automatic).
    fn pick_similar(&mut self, ed: &mut Editor, frame: usize) {
        let Some(Drag::Lasso { pts, join, before, tolerance, .. }) = &self.drag else { return };
        let (w, h) = (ed.seq().width, ed.seq().height);
        let d = &ed.seq().drawing;
        let layer = ed.project.view.draw.active_layer(d);
        let looks = layer.and_then(|l| d.frames.get(frame)?.looks(l, w, h));
        let Some(looks) = looks else {
            ed.status = "Nothing is drawn on this layer".into();
            return;
        };
        let s = Selection::by_color(&looks, w, h, pts[0][0].floor() as i32, pts[0][1].floor() as i32, tolerance / 100.0);
        let s = before.as_ref().filter(|_| *join != Join::Replace).map_or(s.clone(), |b| b.joined(&s, *join));
        ed.status = format!("Selecting similar colors: {tolerance:.0}%. Drag sideways for more or less");
        self.select(ed, Some(s));
    }

    /// What's selected, before its edge was softened.
    pub fn sharp_selection(&self, ed: &Editor) -> Option<Arc<Selection>> {
        let now = ed.project.view.draw.selected(ed.seq().width, ed.seq().height)?;
        Some(match &self.sharp {
            Some((serial, s)) if *serial == now.serial() => s.clone(),
            _ => now.clone(),
        })
    }

    /// Selects `s` (nothing if it's empty), with its edge as soft as the option says.
    pub fn select(&mut self, ed: &mut Editor, s: Option<Selection>) {
        let Some(s) = s.filter(|s| !s.is_empty()) else {
            (ed.project.view.draw.selection, self.sharp) = (None, None);
            return;
        };
        // On pixel art a pixel is selected or it isn't.
        let hard = ed.seq().drawing.pixel_art && self.opt.feather <= 0.0;
        let sharp = Arc::new(if hard { s.hardened() } else { s });
        let soft = if self.opt.feather > 0.0 { Arc::new(sharp.feathered(self.opt.feather)) } else { sharp.clone() };
        self.sharp = Some((soft.serial(), sharp));
        ed.project.view.draw.selection = Some(soft);
    }

    // -----------------------------------------------------------------------------
    // Hold and release

    /// What goes on while the pen rests: QuickShape, and Liquify's twirls and pinches.
    fn hold(&mut self, ui: &egui::Ui, ed: &mut Editor, page: Page) {
        if let Some(l) = &mut self.live
            && l.can_shape
            && l.shape.is_none()
            && !l.rest.2
        {
            let left = HOLD - (ui.input(|i| i.time) - l.rest.1);
            if left > 0.0 {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left));
            } else {
                l.rest.2 = true;
                if let Some(s) = halos_core::quickshape::recognize(&l.raw) {
                    let s = if ui.input(|i| i.modifiers.shift) { s.perfect() } else { s };
                    l.put_shape(&s);
                    ed.status = format!("{}: drag to size it, Shift makes it even", s.label());
                    let p = l.raw.last().map_or([0.0; 2], |p| [p.x, p.y]);
                    l.shape = Some((s, p));
                    ui.ctx().request_repaint();
                }
            }
        }
        if let Some(Drag::Liquify { at }) = self.drag
            && !matches!(ed.project.view.draw.liquify, LiquifyMode::Push | LiquifyMode::Edge)
        {
            self.push(ed, page.to_canvas(at));
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
        }
    }

    /// Ends the stroke or drag: one undo step.
    fn release(&mut self, ed: &mut Editor, page: Page) {
        self.pen.let_go();
        if let Some(l) = self.live.take() {
            self.end_stroke(ed, l);
        }
        self.sketch_due = false;
        let sketched = self.drawn(ed);
        let Some(drag) = self.drag.take() else { return };
        match drag {
            Drag::Transform { .. } => {
                if let Some(now) = self.xf.as_mut().and_then(|x| x.now.take()) {
                    self.reshape(ed, now);
                }
            }
            Drag::Lasso { pts, screen: _, join, before, .. } => self.end_lasso(ed, page, pts, join, before),
            Drag::Fill { at, options, t, base, .. } => {
                self.preview = None;
                let fi = ed.seq().drawing.frame_index(t.frame).unwrap_or(0);
                let out = Self::filled(ed, fi, &t, at, &options);
                if options.tolerance != base {
                    let pixels = ed.seq().drawing.pixel_art;
                    ed.project.view.draw.fill_options_mut(pixels).tolerance = options.tolerance;
                }
                if let Some(raster) = out {
                    let own = Edit::SetCel { frame: t.frame, layer: t.layer, raster, vectors: None };
                    // A character's other pages get the same color in the same place.
                    let (c, s) = (ed.project.view.draw.color, ed.seq());
                    let plain = t.mask_of.is_none() && c[3] == 255;
                    let mut more = if plain { halos_core::character::recolor::spread_fill(&s.drawing, fi, t.layer, [at.0, at.1], [c[0], c[1], c[2]], s.width, s.height) } else { Vec::new() };
                    more.insert(0, own);
                    ed.edit(if more.len() == 1 { more.remove(0) } else { Edit::Batch(more) });
                    ed.used_color();
                }
            }
            Drag::Shape { from, to, t } | Drag::Gradient { from, to, t } => {
                self.preview = None;
                // A click without a drag: nothing, but on pixel art a shape of one pixel.
                let moved = page.at(from).distance(page.at(to)) >= 3.0 || (ed.seq().drawing.pixel_art && ed.project.view.draw.tool == DrawTool::Shape);
                if let Some(mut raster) = sketched.filter(|_| moved) {
                    raster.prune();
                    ed.edit(Edit::SetCel { frame: t.frame, layer: t.layer, raster, vectors: None });
                    ed.used_color();
                }
            }
            Drag::Pick { color, .. } => {
                let draw = &mut ed.project.view.draw;
                if let Some(c) = color {
                    draw.color = [c[0], c[1], c[2], draw.color[3]];
                }
                if draw.tool == DrawTool::Eyedropper {
                    draw.tool = self.opt.last_tool;
                }
            }
            Drag::Liquify { .. } => {
                self.preview = None;
                if let Some(l) = &mut self.liquify {
                    l.work.lift();
                    let mut raster = l.out.clone();
                    raster.prune();
                    let (frame, layer) = (l.frame, l.layer);
                    ed.edit(Edit::SetCel { frame, layer, raster, vectors: Some(Vec::new()) });
                    if let Some(f) = ed.seq().drawing.frames.iter().find(|f| f.id == frame) {
                        l.sig = cel_sig(f, layer);
                    }
                }
            }
            Drag::Guide(_) | Drag::Crop { .. } | Drag::Text { .. } => {}
        }
    }

    fn end_stroke(&mut self, ed: &mut Editor, mut l: Live) {
        l.finish();
        let (w, h) = (ed.seq().width, ed.seq().height);
        let clean = l.shape.is_some();
        if let Some((spec, pts)) = l.pen.take()
            && let Some(v) = VectorStroke::new(&pts, spec.color, spec.size, spec.opacity, !clean)
        {
            let lines = l.guides.copy_line(v, w, h);
            if let Some(limit) = &l.limit {
                // A limited layer can't hold a path that goes outside the limit: the
                // line becomes pixels, kept to where paint may go.
                let mut r = l.raster.clone();
                lines.iter().for_each(|v| v.paint(&mut r, w, h));
                paint::limit_change(&l.raster, &mut r, limit);
                l.raster = r;
            } else {
                l.vectors.extend(lines);
                l.vectors_changed = true;
            }
        }
        if l.heal {
            super::photo::heal_stroke(ed, self, l.frame, l.layer, l.base.0, l.raster, l.limit);
            return;
        }
        self.last_end = l.raw.last().filter(|_| !clean).map(|p| (l.frame, l.layer, [p.x, p.y]));
        l.raster.prune();
        let vectors = l.vectors_changed.then_some(l.vectors);
        // `SetCel` does nothing (no undo step) when nothing changed.
        ed.edit(Edit::SetCel { frame: l.frame, layer: l.layer, raster: l.raster, vectors });
    }

    fn end_lasso(&mut self, ed: &mut Editor, page: Page, pts: Vec<[f32; 2]>, join: Join, before: Option<Arc<Selection>>) {
        let (w, h) = (ed.seq().width, ed.seq().height);
        let kind = ed.project.view.draw.lasso;
        if kind == LassoKind::Automatic {
            return;
        }
        let far = pts.iter().map(|p| page.at(*p).distance(page.at(pts[0]))).fold(0.0, f32::max);
        let new = if kind == LassoKind::Freehand {
            let first = self.poly.first().copied();
            let last = pts[pts.len() - 1];
            if far < 5.0 {
                // A click: a corner of a straight-edged selection. With something
                // selected, the first click lets go of it.
                if first.is_none() && before.is_some() && join == Join::Replace {
                    self.select(ed, None);
                    return;
                }
                let on = |p: Option<[f32; 2]>| p.is_some_and(|p| page.at(p).distance(page.at(last)) < 10.0);
                if self.poly.len() >= 3 && (on(first) || on(self.poly.last().copied())) {
                    std::mem::take(&mut self.poly)
                } else {
                    self.poly.push(last);
                    ed.status = "Click corners; click the first one (or press Enter) to close".into();
                    return;
                }
            } else if let Some(f) = first {
                // Drawn on from the last corner.
                self.poly.extend(pts);
                if page.at(f).distance(page.at(last)) >= 14.0 {
                    return;
                }
                std::mem::take(&mut self.poly)
            } else {
                pts
            }
        } else {
            if far < 3.0 {
                if join == Join::Replace {
                    self.select(ed, None);
                }
                return;
            }
            pts
        };
        self.join_selection(ed, kind, &new, join, before, w, h);
    }

    #[allow(clippy::too_many_arguments)]
    fn join_selection(&mut self, ed: &mut Editor, kind: LassoKind, pts: &[[f32; 2]], join: Join, before: Option<Arc<Selection>>, w: u32, h: u32) {
        let (a, b) = (pts[0], pts[pts.len() - 1]);
        let r = [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])];
        let s = match kind {
            LassoKind::Rectangle => Selection::polygon(w, h, &corners_of(r.map(f32::round))),
            LassoKind::Ellipse => Selection::ellipse(w, h, [(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0, (r[2] - r[0]) / 2.0, (r[3] - r[1]) / 2.0]),
            _ => Selection::polygon(w, h, pts),
        };
        let s = match before.filter(|_| join != Join::Replace) {
            Some(b) => b.joined(&s, join),
            // Nothing to take away from.
            None if matches!(join, Join::Remove | Join::Intersect) => return,
            None => s,
        };
        self.select(ed, Some(s));
    }

    /// Enter: closes the selection being clicked out. `false` when there is none.
    pub fn close_poly(&mut self, ed: &mut Editor) -> bool {
        if self.poly.len() < 3 {
            return false;
        }
        let pts = std::mem::take(&mut self.poly);
        let before = self.sharp_selection(ed);
        let (w, h) = (ed.seq().width, ed.seq().height);
        self.join_selection(ed, LassoKind::Freehand, &pts, self.opt.join, before, w, h);
        true
    }

    // -----------------------------------------------------------------------------
    // Transform

    /// Keeps the Transform tool's hold on the active layer up to date. After its own
    /// steps it goes on from the drawing as it first was; after any other change (undo
    /// included) it takes hold again.
    pub fn hold_drawing(&mut self, ed: &Editor, frame: usize) {
        if matches!(self.drag, Some(Drag::Transform { .. })) {
            return;
        }
        let (w, h) = (ed.seq().width, ed.seq().height);
        let d = &ed.seq().drawing;
        let draw = &ed.project.view.draw;
        let layer = draw.active_layer(d).filter(|l| d.shows(*l) && d.layers.iter().any(|x| x.id == *l && !x.locked));
        let (Some(layer), Some(f)) = (layer, d.frames.get(frame)) else {
            (self.xf, self.xf_of) = (None, None);
            return;
        };
        let sel = draw.selected(w, h);
        let of = (f.id, layer, cel_sig(f, layer), sel.map_or(0, |s| s.serial()));
        if self.xf_of == Some(of) {
            return;
        }
        let none = Raster::default();
        let mut lifted = lift(f.cel(layer).unwrap_or(&none), f.vectors(layer), sel.map(|s| &**s), w, h);
        lifted.hard = d.pixel_art;
        let mask = d.layers.iter().find(|l| l.id == layer).and_then(|l| l.mask).filter(|_| sel.is_none()).and_then(|m| Some((m, f.cel(m)?.clone())));
        self.xf = lifted.bounds().map(|from| Xform { frame: f.id, layer, from, mask, shape: unchanged(from), now: None, snapped: [None; 2], lifted });
        self.xf_of = Some(of);
    }

    /// Puts the held drawing back changed by `to`: one undo step.
    fn reshape(&mut self, ed: &mut Editor, to: Reshape) {
        let Some(x) = &mut self.xf else { return };
        if x.shape == to {
            return;
        }
        let (mut raster, vectors, selection) = x.lifted.put(&to);
        raster.prune();
        let (frame, layer) = (x.frame, x.layer);
        let mut edit = Edit::SetCel { frame, layer, raster, vectors: Some(vectors) };
        if let Some((m, was)) = &x.mask {
            let mut raster = halos_core::photo::moved_mask(was, &to, x.lifted.hard);
            raster.prune();
            edit = Edit::Batch(vec![edit, Edit::SetCel { frame, layer: *m, raster, vectors: None }]);
        }
        if !ed.edit(edit) {
            return;
        }
        x.shape = to;
        if let Some(s) = selection {
            ed.project.view.draw.selection = (!s.is_empty()).then(|| Arc::new(s));
            self.sharp = None;
        }
        let (w, h) = (ed.seq().width, ed.seq().height);
        let sel = ed.project.view.draw.selected(w, h).map_or(0, |s| s.serial());
        self.xf_of = ed.seq().drawing.frames.iter().find(|f| f.id == frame).map(|f| (frame, layer, cel_sig(f, layer), sel));
    }

    pub fn set_xf_mode(&mut self, mode: XfMode) {
        let bent = self.xf.as_ref().and_then(|x| match &x.shape {
            Reshape::Bend { to, .. } => Some(matches!(to, Bend::Net(_))),
            _ => None,
        });
        // Corners can go on as a net; anything else starts from what's there now.
        if bent.is_some_and(|net| mode != XfMode::Warp && (net || mode != XfMode::Distort)) {
            (self.xf, self.xf_of) = (None, None);
        }
        self.opt.xf = mode;
    }

    /// The Transform bar's buttons. Mirrors, turns or sizes around the drawing's middle.
    pub fn transform_by(&mut self, ed: &mut Editor, frame: usize, what: TransformBy) {
        if self.target(ed, frame, DrawTool::Select).is_none() {
            return;
        }
        self.hold_drawing(ed, frame);
        let Some(x) = &self.xf else { return };
        let c = x.center();
        let mut to = x.shape.clone();
        match what {
            TransformBy::Flip { across } => match &mut to {
                Reshape::Affine { scale, turn, .. } => {
                    *turn = -*turn;
                    scale[usize::from(!across)] *= -1.0;
                }
                Reshape::Bend { to, .. } => {
                    let k = usize::from(!across);
                    to.points_mut().iter_mut().for_each(|p| p[k] = 2.0 * c[k] - p[k]);
                }
            },
            TransformBy::Turn(a) => to = turned(&to, c, a),
            TransformBy::Fit => {
                let b = x.bounds();
                let (w, h) = (ed.seq().width as f32, ed.seq().height as f32);
                let k = (w / (b[2] - b[0]).max(1.0)).min(h / (b[3] - b[1]).max(1.0));
                let m = mid(b);
                match &mut to {
                    Reshape::Affine { center, scale, by, .. } => {
                        // A box's middle is its center moved by `by`.
                        *scale = scale.map(|s| s * k);
                        *by = [w / 2.0 - center[0], h / 2.0 - center[1]];
                    }
                    Reshape::Bend { to, .. } => to.points_mut().iter_mut().for_each(|p| *p = [w / 2.0 + (p[0] - m[0]) * k, h / 2.0 + (p[1] - m[1]) * k]),
                }
            }
            TransformBy::Undo => to = unchanged(x.from),
        }
        self.reshape(ed, to);
    }

    pub(super) fn transform_badge(&self, page: Page) -> Option<(Pos2, String)> {
        let (Some(x), Some(Drag::Transform { grip, .. })) = (&self.xf, &self.drag) else { return None };
        let now = x.now.as_ref()?;
        match (grip, now) {
            (Grip::Turn { .. }, Reshape::Affine { turn, .. }) => {
                let deg = (turn.to_degrees() + 180.0).rem_euclid(360.0) - 180.0;
                let (_, handle) = x.stem(self.opt.xf, page)?;
                Some((handle + vec2(12.0, 0.0), format!("{deg:.0}°")))
            }
            (Grip::Node(i), Reshape::Affine { scale: [sx, sy], .. }) => {
                let (sx, sy) = (sx.abs() * 100.0, sy.abs() * 100.0);
                let text = if (sx - sy).abs() < 0.5 { format!("{sx:.0}%") } else { format!("{sx:.0}% × {sy:.0}%") };
                Some((page.at(*x.nodes(self.opt.xf).get(*i)?) + vec2(12.0, 0.0), text))
            }
            _ => None,
        }
    }

    // -----------------------------------------------------------------------------
    // Marks and pointer

    /// The pointer over the canvas (`None`: the brush's circle is drawn instead).
    pub fn cursor(&self, ed: &Editor, page: Page, pos: Option<Pos2>) -> Option<CursorIcon> {
        let tool = ed.project.view.draw.tool;
        if let Some(Task::Crop(c)) = &self.task {
            let node = match &self.drag {
                Some(Drag::Crop { node, .. }) => *node,
                _ => pos.and_then(|p| box_nodes(c.rect).iter().position(|n| page.at(*n).distance(p) <= NODE_HIT * 1.5)),
            };
            return Some(node.map_or(CursorIcon::Move, node_cursor));
        }
        if matches!(self.task, Some(Task::Text(_))) {
            return Some(CursorIcon::Move);
        }
        Some(match tool {
            DrawTool::Hand => CursorIcon::Grab,
            DrawTool::Select => {
                let grip = match &self.drag {
                    Some(Drag::Transform { grip, .. }) => Some(*grip),
                    _ => pos.zip(self.xf.as_ref()).and_then(|(p, x)| self.grip_at(x, page, p)),
                };
                match grip {
                    Some(Grip::Turn { .. }) if self.is_rotating() => CursorIcon::Grabbing,
                    Some(Grip::Turn { .. }) => CursorIcon::Grab,
                    Some(Grip::Node(i)) if matches!(self.opt.xf, XfMode::Free | XfMode::Uniform) => node_cursor(i),
                    Some(Grip::Node(_)) => CursorIcon::PointingHand,
                    _ => CursorIcon::Move,
                }
            }
            DrawTool::Lasso | DrawTool::Fill | DrawTool::Eyedropper | DrawTool::Shape | DrawTool::Gradient | DrawTool::Pen => CursorIcon::Crosshair,
            _ if matches!(self.drag, Some(Drag::Pick { .. })) => CursorIcon::Crosshair,
            _ => return None,
        })
    }

    pub(super) fn draw_tool_marks(&mut self, ctx: &egui::Context, p: &egui::Painter, ed: &Editor, page: Page) {
        let (w, h) = (ed.seq().width as f32, ed.seq().height as f32);
        let draw = &ed.project.view.draw;
        let path = |pts: Vec<Pos2>| {
            p.add(egui::Shape::line(pts.clone(), egui::Stroke::new(2.5, Color32::from_black_alpha(140))));
            p.add(egui::Shape::line(pts, egui::Stroke::new(1.2, Color32::WHITE)));
        };
        if draw.tool == DrawTool::Pen && !ed.playing {
            let over = ctx.input(|i| i.pointer.hover_pos()).filter(|q| p.clip_rect().contains(*q));
            self.draw_pen(p, page, over);
        }
        // The selection being drawn.
        if let Some(Drag::Lasso { pts, .. }) = &self.drag
            && pts.len() > 1
        {
            let (a, b) = (pts[0], pts[pts.len() - 1]);
            let mut line: Vec<Pos2> = match draw.lasso {
                LassoKind::Rectangle => page.quad([a[0], a[1], b[0], b[1]]).to_vec(),
                LassoKind::Ellipse => {
                    let (c, r) = ([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], [(b[0] - a[0]) / 2.0, (b[1] - a[1]) / 2.0]);
                    (0..64).map(|i| i as f32 / 64.0 * std::f32::consts::TAU).map(|t| page.at([c[0] + r[0] * t.cos(), c[1] + r[1] * t.sin()])).collect()
                }
                _ => pts.iter().map(|q| page.at(*q)).collect(),
            };
            if draw.lasso != LassoKind::Automatic {
                line.push(line[0]);
                path(line);
            }
        }
        if draw.tool != DrawTool::Lasso {
            self.poly.clear();
        }
        if !self.poly.is_empty() {
            let mut line: Vec<Pos2> = self.poly.iter().map(|q| page.at(*q)).collect();
            line.extend(ctx.pointer_hover_pos().filter(|q| p.clip_rect().contains(*q)));
            let first = line[0];
            path(line);
            p.circle_filled(first, 5.0, theme::ACCENT);
            p.circle_stroke(first, 5.0, egui::Stroke::new(1.5, Color32::WHITE));
        }
        match &self.drag {
            Some(Drag::Gradient { from, to, .. }) => {
                let (a, b) = (page.at(*from), page.at(*to));
                path(vec![a, b]);
                let end = draw.gradient_to.map_or(Color32::TRANSPARENT, |c| Color32::from_rgb(c[0], c[1], c[2]));
                for (q, c) in [(a, Color32::from_rgb(draw.color[0], draw.color[1], draw.color[2])), (b, end)] {
                    p.circle_filled(q, 6.0, c);
                    p.circle_stroke(q, 7.0, egui::Stroke::new(1.0, Color32::from_black_alpha(140)));
                    p.circle_stroke(q, 6.0, egui::Stroke::new(1.5, Color32::WHITE));
                }
            }
            Some(Drag::Shape { from, to, .. }) => {
                let n = |k: usize| if ed.seq().drawing.pixel_art { (to[k].floor() - from[k].floor()).abs() + 1.0 } else { (to[k] - from[k]).abs() };
                badge(p, page.at(*to) + vec2(16.0, 18.0), &format!("{:.0} × {:.0}", n(0), n(1)));
            }
            _ => {}
        }
        // Where Clone copies from.
        if let Some(from) = draw.clone_from.filter(|_| draw.tool == DrawTool::Clone) {
            let mut at = page.at(from);
            if let Some(l) = &self.live
                && let (Some(a), Some(b)) = (l.raw.first(), l.raw.last())
            {
                at = page.at([from[0] + b.x - a.x, from[1] + b.y - a.y]);
            }
            let r = (draw.size * 0.5 * page.scale).max(6.0);
            for (wide, c) in [(3.0, Color32::from_black_alpha(140)), (1.5, theme::ACCENT)] {
                p.circle_stroke(at, r, egui::Stroke::new(wide, c));
                p.line_segment([at - vec2(4.0, 0.0), at + vec2(4.0, 0.0)], egui::Stroke::new(wide, c));
                p.line_segment([at - vec2(0.0, 4.0), at + vec2(0.0, 4.0)], egui::Stroke::new(wide, c));
            }
        }
        // Lines the transform has jumped to.
        if let Some(x) = self.xf.as_ref().filter(|x| x.now.is_some()) {
            let s = egui::Stroke::new(1.0, Color32::from_rgb(250, 204, 21));
            if let Some(v) = x.snapped[0] {
                p.line_segment([page.at([v, 0.0]), page.at([v, h])], s);
            }
            if let Some(v) = x.snapped[1] {
                p.line_segment([page.at([0.0, v]), page.at([w, v])], s);
            }
        }
        match &self.task {
            Some(Task::Crop(c)) => {
                let r = c.rect;
                let far = 1.0e5;
                for b in [[-far, -far, far, r[1]], [-far, r[3], far, far], [-far, r[1], r[0], r[3]], [r[2], r[1], far, r[3]]] {
                    p.add(egui::Shape::convex_polygon(page.quad(b).to_vec(), Color32::from_black_alpha(130), egui::Stroke::NONE));
                }
                p.add(egui::Shape::closed_line(page.quad(r).to_vec(), egui::Stroke::new(1.5, Color32::WHITE)));
                for k in 1..3 {
                    // Thirds.
                    let t = k as f32 / 3.0;
                    let (x, y) = (r[0] + (r[2] - r[0]) * t, r[1] + (r[3] - r[1]) * t);
                    let s = egui::Stroke::new(1.0, Color32::from_white_alpha(70));
                    p.line_segment([page.at([x, r[1]]), page.at([x, r[3]])], s);
                    p.line_segment([page.at([r[0], y]), page.at([r[2], y])], s);
                }
                for n in box_nodes(r) {
                    let q = Rect::from_center_size(page.at(n), Vec2::splat(9.0));
                    p.rect_filled(q, 2.0, Color32::WHITE);
                    p.rect_stroke(q, 2.0, egui::Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Outside);
                }
            }
            Some(Task::Text(t)) => {
                if let Some((r, b, at)) = t.art.clone().and_then(|r| r.bounds().map(|b| (r, b, t.at))) {
                    let how = Reshape::Affine { center: [0.0; 2], scale: [1.0; 2], turn: 0.0, by: at };
                    self.draw_reshaped(ctx, p, &r, b, &how, page, Self::level(ctx, page), Color32::WHITE);
                    let m = (8.0 / page.scale).min(8.0);
                    let b = [b[0] + at[0] - m, b[1] + at[1] - m, b[2] + at[0] + m, b[3] + at[1] + m];
                    p.add(egui::Shape::closed_line(page.quad(b).to_vec(), egui::Stroke::new(1.2, theme::ACCENT)));
                }
            }
            _ => {}
        }
        // The color being picked, over the color in use.
        if let Some(Drag::Pick { color, at }) = &self.drag {
            let old = draw.color;
            let new = color.unwrap_or([old[0], old[1], old[2]]);
            let c = *at - vec2(0.0, 46.0);
            for (top, k) in [(true, new), (false, [old[0], old[1], old[2]])] {
                let half: Vec<Pos2> = (0..=24).map(|i| i as f32 / 24.0 * std::f32::consts::PI).map(|t| if top { std::f32::consts::PI + t } else { t }).map(|t| c + vec2(t.cos(), t.sin()) * 26.0).collect();
                p.add(egui::Shape::convex_polygon(half, Color32::from_rgb(k[0], k[1], k[2]), egui::Stroke::NONE));
            }
            p.circle_stroke(c, 26.0, egui::Stroke::new(3.0, Color32::WHITE));
            p.circle_stroke(c, 28.0, egui::Stroke::new(1.0, Color32::from_black_alpha(140)));
        }
    }
}

/// The Transform bar's buttons.
#[derive(Clone, Copy)]
pub enum TransformBy {
    Flip { across: bool },
    /// Radians, clockwise.
    Turn(f32),
    Fit,
    /// Back to how it was.
    Undo,
}

/// Corners then sides of a box, as in [`Xform::nodes`].
fn box_nodes(b: [f32; 4]) -> [[f32; 2]; 8] {
    let m = mid(b);
    [[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]], [m[0], b[1]], [b[2], m[1]], [m[0], b[3]], [b[0], m[1]]]
}

fn node_cursor(i: usize) -> CursorIcon {
    match i {
        0 | 2 => CursorIcon::ResizeNwSe,
        1 | 3 => CursorIcon::ResizeNeSw,
        4 | 6 => CursorIcon::ResizeVertical,
        _ => CursorIcon::ResizeHorizontal,
    }
}

/// The color on the canvas at `at`, background included.
pub(super) fn color_under(ed: &Editor, frame: usize, at: Pos2) -> Option<[u8; 3]> {
    let s = ed.seq();
    let (paper, _) = ed.backdrops.backdrop(&ed.project, &s.drawing.background);
    s.drawing.color_at(frame, at.x.floor() as i32, at.y.floor() as i32, s.width, s.height, &paper)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    fn held(from: [f32; 4]) -> Xform {
        Xform { frame: Id::new(), layer: Id::new(), lifted: lift(&Raster::default(), &[], None, 10, 10), from, mask: None, shape: unchanged(from), now: None, snapped: [None; 2] }
    }

    /// Pulling a corner keeps the opposite one where it is, even on a turned box, and
    /// Uniform keeps the proportions.
    #[test]
    fn pulling_a_handle_keeps_the_other_side_still() {
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01;
        let x = held([100.0, 100.0, 300.0, 200.0]);
        let start = turned(&moved(&x.shape, [40.0, 10.0]), [0.0; 2], 0.6);
        let c = corners_of(x.from);
        for i in 0..4 {
            let to = x.pulled(&start, i, [500.0, 420.0], false);
            assert!(near(to.map(c[(i + 2) % 4]), start.map(c[(i + 2) % 4])), "corner {i}");
        }
        // The dragged corner lands under the pointer.
        let p = [450.0, 400.0];
        assert!(near(x.pulled(&start, 2, p, false).map(c[2]), p));
        let Reshape::Affine { scale, .. } = x.pulled(&start, 2, p, true) else { panic!() };
        assert!((scale[0] - scale[1]).abs() < 1e-4 && scale[0] > 1.0);
        // The right side only changes the width.
        let Reshape::Affine { scale, .. } = x.pulled(&x.shape, 5, [500.0, 900.0], false) else { panic!() };
        assert!((scale[0] - 2.0).abs() < 1e-4 && scale[1] == 1.0, "{scale:?}");
    }

    /// The view's turn and flip change where the pointer is on the canvas and back.
    #[test]
    fn a_turned_page_maps_there_and_back() {
        let rect = Rect::from_min_size(pos2(100.0, 50.0), vec2(400.0, 200.0));
        for (turn, flip) in [(0.0, false), (0.7, false), (0.0, true), (-2.0, true)] {
            let pg = Page { rect, scale: 0.5, turn, flip };
            for q in [pos2(0.0, 0.0), pos2(800.0, 400.0), pos2(123.0, 321.0)] {
                assert!(pg.to_canvas(pg.to_screen(q)).distance(q) < 0.01, "{turn} {flip}");
            }
        }
        let flipped = Page { rect, scale: 0.5, turn: 0.0, flip: true };
        assert_eq!(flipped.to_screen(pos2(0.0, 0.0)), rect.right_top());
    }
}
