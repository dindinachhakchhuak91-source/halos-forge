//! The picture in the Sequence monitor: drawing the clips under the playhead (with
//! their shapes and masks), and the canvas tools that work on it: select/move, pen
//! (masks), shapes and text.
//!
//! Frames with color, effects, blend modes or transitions go through the GPU compositor
//! (`compositor.rs`), which draws each clip with [`paint_clip`] too.

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Stroke, Vec2, vec2};
use egui_phosphor::regular as icon;
use halos_core::shape::triangulate;
use halos_core::{BezierPath, Clip, ClipSource, Edit, FillKind, Frame, Id, Mask, MediaKind, PathPoint, ShapeKind, ShapeStyle, TextAlign, TitleStyle, Track, TrackKind};

use crate::app::{CanvasTool, Editor};
use crate::theme;

/// Pieces per bezier curve when drawing paths.
const CURVE_STEPS: usize = 12;
/// How close (screen pixels) the pointer must be to grab a path point.
const GRAB: f32 = 7.0;

/// Maps a layer's own pixels (relative to its center, y down) to the screen.
#[derive(Clone, Copy)]
pub struct Xf {
    center: Pos2,
    /// Screen pixels per layer pixel.
    pub k: f32,
    rot: f32,
}

impl Xf {
    pub fn to_screen(self, p: [f32; 2]) -> Pos2 {
        let (s, c) = self.rot.sin_cos();
        self.center + vec2(p[0] * c - p[1] * s, p[0] * s + p[1] * c) * self.k
    }

    pub fn to_layer(self, p: Pos2) -> [f32; 2] {
        let d = (p - self.center) / self.k.max(1e-6);
        let (s, c) = (-self.rot).sin_cos();
        [d.x * c - d.y * s, d.x * s + d.y * c]
    }
}

/// Screen pixels per sequence pixel.
pub fn px(ed: &Editor, frame: Rect) -> f32 {
    frame.height() / ed.seq().height.max(1) as f32
}

/// A point in sequence pixels relative to the frame center.
fn to_seq(ed: &Editor, frame: Rect, p: Pos2) -> [f32; 2] {
    let d = (p - frame.center()) / px(ed, frame);
    [d.x, d.y]
}

/// The clip's layer transform at `rel` frames into it.
pub fn layer_xf(ed: &Editor, frame: Rect, clip: &Clip, rel: f32) -> Xf {
    let k = px(ed, frame);
    let t = &clip.transform;
    let mut xf = Xf { center: frame.center() + vec2(t.pos_x.at(rel), t.pos_y.at(rel)) * k, k: k * t.scale.at(rel) / 100.0, rot: t.rotation.at(rel).to_radians() };
    // The Transform and Camera Shake effects move it further.
    for e in clip.effects.iter().filter(|e| e.enabled) {
        if !matches!(e.kind.as_str(), "transform" | "camera_shake") {
            continue;
        }
        let secs = rel / ed.seq().rate.as_f64().max(1.0) as f32;
        if let Some(m) = halos_effects::motion(&e.kind, &crate::compositor::values(e, rel), secs) {
            let unit = if m.shake { frame.height() / 1080.0 } else { k };
            xf.center += vec2(m.offset[0], m.offset[1]) * unit;
            xf.k *= m.scale;
            xf.rot += m.rotation.to_radians();
        }
    }
    xf
}

fn rgba(c: [u8; 4], alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], (c[3] as f32 * alpha) as u8)
}

/// Fills any outline (convex or not) with one color.
fn fill_polygon(p: &egui::Painter, pts: &[Pos2], color: Color32) {
    if let Some(mesh) = polygon_mesh(pts, color) {
        p.add(mesh);
    }
}

/// A filled outline (convex or not) as a one-color mesh.
fn polygon_mesh(pts: &[Pos2], color: Color32) -> Option<egui::Mesh> {
    polygon_mesh_with(pts, egui::TextureId::default(), |_| (color, egui::epaint::WHITE_UV))
}

/// A clip's closed mask on screen, with how it cuts. Paths still being drawn (open)
/// don't mask anything yet.
struct ScreenMask<'a> {
    rings: Vec<ScreenRing>,
    invert: bool,
    /// Soft edge width in screen pixels.
    feather: f32,
    /// The clip's mask (its fill and stroke); `None` for a shape's own soft edge.
    mask: Option<&'a Mask>,
}

/// One closed line of a mask.
#[derive(Default)]
struct ScreenRing {
    path: Vec<Pos2>,
    /// How much wider the soft edge is at every point, in screen pixels (empty: nowhere).
    soft: Vec<f32>,
    /// It cuts a hole into another one.
    hole: bool,
}

impl ScreenRing {
    fn of(path: Vec<Pos2>) -> Self {
        ScreenRing { path, ..Default::default() }
    }
}

/// An outline of a rotoscope on screen.
fn screen_rings(o: &halos_core::roto::Outline, xf: Xf) -> Vec<ScreenRing> {
    // Pieces of a few pixels: shorter ones don't show.
    let unit = 5.0 / xf.k.max(1e-3);
    (0..o.rings.len())
        .filter(|i| o.rings[*i].len() >= 3)
        .map(|i| {
            let (path, soft) = halos_core::roto::line(&o.rings[i], unit).into_iter().map(|(q, s)| (xf.to_screen(q), s * xf.k)).unzip();
            ScreenRing { path, soft, hole: o.is_hole(i) }
        })
        .collect()
}

/// Darkens what a rotoscope leaves out, while it is worked on.
pub fn dim(p: &egui::Painter, o: &halos_core::roto::Outline, xf: Xf, invert: bool, frame: Rect) {
    let rings = screen_rings(o, xf);
    let paths: Vec<&[Pos2]> = rings.iter().map(|r| &r.path[..]).collect();
    let mut mesh = egui::Mesh::default();
    for t in region_tris(&paths, (!invert).then_some(frame)) {
        let i = mesh.vertices.len() as u32;
        t.iter().for_each(|q| mesh.colored_vertex(*q, Color32::from_black_alpha(150)));
        mesh.add_triangle(i, i + 1, i + 2);
    }
    p.with_clip_rect(frame.intersect(p.clip_rect())).add(mesh);
}

/// The masks that cut a clip. `whole` is a clip whose rotoscope is being worked on: that
/// needs the whole picture.
fn screen_masks(clip: &Clip, xf: Xf, rel: f32, whole: bool) -> Vec<ScreenMask<'_>> {
    clip.masks
        .iter()
        .filter(|m| !whole || m.roto.is_none())
        .filter_map(|m| {
            if let Some(r) = &m.roto {
                let o = r.at(clip.source_time(clip.start as f64 + rel as f64))?;
                return Some(ScreenMask { rings: screen_rings(&o, xf), invert: m.invert, mask: Some(m), feather: (m.feather * xf.k).max(0.0) });
            }
            let p = m.path.at(rel);
            (p.closed && p.points.len() >= 3).then(|| ScreenMask {
                rings: vec![ScreenRing::of(p.flatten(CURVE_STEPS).into_iter().map(|q| xf.to_screen(q)).collect())],
                invert: m.invert,
                mask: Some(m),
                feather: (m.feather * xf.k).max(0.0),
            })
        })
        .collect()
}

/// A piece of what masks let through: a triangle and how much shows at each corner.
#[derive(Clone, Copy)]
struct MaskTri {
    p: [Pos2; 3],
    a: [f32; 3],
}

fn signed_area(poly: &[Pos2]) -> f32 {
    let n = poly.len();
    (0..n).map(|i| poly[i].x * poly[(i + 1) % n].y - poly[(i + 1) % n].x * poly[i].y).sum::<f32>() / 2.0
}

/// `poly` moved outwards by `d(i)` at point `i` (inwards if negative), corners mitered
/// (limited).
fn offset_polygon(poly: &[Pos2], d: impl Fn(usize) -> f32) -> Vec<Pos2> {
    let n = poly.len();
    let sign = signed_area(poly).signum();
    let normal = |a: Pos2, b: Pos2| {
        let e = (b - a).normalized();
        vec2(e.y, -e.x) * sign
    };
    (0..n)
        .map(|i| {
            let (prev, cur, next) = (poly[(i + n - 1) % n], poly[i], poly[(i + 1) % n]);
            let (n1, n2) = (normal(prev, cur), normal(cur, next));
            let m = (n1 + n2).normalized();
            let k = m.dot(n1).max(0.35);
            let d = d(i);
            if !m.x.is_finite() || !m.y.is_finite() { cur + n1 * d } else { cur + m * (d / k) }
        })
        .collect()
}

/// Triangles covering the inside of `polys` (even-odd, so any outline works), or with
/// `outside_in`, the part of that rect outside them. Built from horizontal strips, so
/// self-crossing paths and holes are fine.
fn region_tris(polys: &[&[Pos2]], outside_in: Option<Rect>) -> Vec<[Pos2; 3]> {
    let mut ys: Vec<f32> = polys.iter().flat_map(|p| p.iter()).map(|p| p.y).collect();
    let edges: Vec<(Pos2, Pos2)> = polys.iter().flat_map(|p| (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()]))).collect();
    if let Some(r) = outside_in {
        ys.retain(|y| *y > r.top() && *y < r.bottom());
        ys.extend([r.top(), r.bottom()]);
    }
    ys.sort_by(f32::total_cmp);
    ys.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
    let mut out = Vec::new();
    let mut xs: Vec<(f32, f32, f32)> = Vec::new();
    for w in ys.windows(2) {
        let (y0, y1) = (w[0], w[1]);
        let ym = (y0 + y1) / 2.0;
        xs.clear();
        for &(a, b) in &edges {
            if (a.y <= ym) != (b.y <= ym) {
                let at = |y: f32| a.x + (y - a.y) * (b.x - a.x) / (b.y - a.y);
                xs.push((at(ym), at(y0), at(y1)));
            }
        }
        xs.sort_by(|p, q| p.0.total_cmp(&q.0));
        let mut spans: Vec<((f32, f32), (f32, f32))> = Vec::new();
        match outside_in {
            None => spans.extend(xs.chunks_exact(2).map(|c| ((c[0].1, c[0].2), (c[1].1, c[1].2)))),
            Some(r) => {
                let mut left = (r.left(), r.left());
                for c in xs.chunks_exact(2) {
                    spans.push((left, (c[0].1, c[0].2)));
                    left = (c[1].1, c[1].2);
                }
                spans.push((left, (r.right(), r.right())));
            }
        }
        for ((l0, l1), (r0, r1)) in spans {
            let (a, b, c, d) = (egui::pos2(l0, y0), egui::pos2(r0, y0), egui::pos2(r1, y1), egui::pos2(l1, y1));
            if r0 - l0 > 1e-3 || r1 - l1 > 1e-3 {
                out.push([a, b, c]);
                out.push([a, c, d]);
            }
        }
    }
    out
}

/// What the masks let through, as triangles with opacity. `bounds` is the visible
/// area (inverted masks cover all of it except their inside).
/// Width (points) of the blend band that smooths hard shape and mask edges.
const EDGE_AA: f32 = 1.0;

fn mask_cover(masks: &[ScreenMask], bounds: Rect) -> Vec<MaskTri> {
    let full = |t: [Pos2; 3]| MaskTri { p: t, a: [1.0; 3] };
    let mut out = Vec::new();
    for m in masks {
        let inv = m.invert;
        // Soft edge: solid on one side of a band around the path, fading across it.
        // Hard edges get a 1-point band too, which smooths them (anti-aliasing).
        let feather = m.feather.max(EDGE_AA);
        // Towards the kept side and away from it. Around a hole they are the other way around.
        let side = |r: &ScreenRing, s: f32| offset_polygon(&r.path, |i| if r.hole { -s } else { s } * (feather + r.soft.get(i).copied().unwrap_or(0.0)) / 2.0);
        let inner: Vec<Vec<Pos2>> = m.rings.iter().map(|r| side(r, -1.0)).collect();
        let outer: Vec<Vec<Pos2>> = m.rings.iter().map(|r| side(r, 1.0)).collect();
        let solid: Vec<&[Pos2]> = if inv { &outer } else { &inner }.iter().map(|r| &r[..]).collect();
        out.extend(region_tris(&solid, inv.then_some(bounds)).into_iter().map(full));
        let (ai, ao) = if inv { (0.0, 1.0) } else { (1.0, 0.0) };
        for (inner, outer) in inner.iter().zip(&outer) {
            let n = inner.len();
            for i in 0..n {
                let j = (i + 1) % n;
                out.push(MaskTri { p: [inner[i], inner[j], outer[j]], a: [ai, ai, ao] });
                out.push(MaskTri { p: [inner[i], outer[j], outer[i]], a: [ai, ao, ao] });
            }
        }
    }
    out
}

/// Fill and outline drawn along masks that ask for them (over the clip).
fn paint_mask_looks(p: &egui::Painter, masks: &[ScreenMask], xf: Xf, alpha: f32) {
    for (m, mask) in masks.iter().filter_map(|m| Some((m, m.mask?))) {
        if mask.fill {
            let color = rgba(mask.fill_color, alpha);
            match &m.rings[..] {
                [r] => fill_polygon(p, &r.path, color),
                all => {
                    let mut mesh = egui::Mesh::default();
                    for t in region_tris(&all.iter().map(|r| &r.path[..]).collect::<Vec<_>>(), None) {
                        let i = mesh.vertices.len() as u32;
                        t.iter().for_each(|q| mesh.colored_vertex(*q, color));
                        mesh.add_triangle(i, i + 1, i + 2);
                    }
                    p.add(mesh);
                }
            }
        }
        if mask.stroke && mask.stroke_width > 0.0 {
            for r in &m.rings {
                p.add(egui::Shape::closed_line(r.path.clone(), Stroke::new((mask.stroke_width * xf.k).max(1.0), rgba(mask.stroke_color, alpha))));
            }
        }
    }
}

/// Something drawn in the frame that can be clicked: its clip and its exact outline
/// on screen (a shape's own outline, a picture's possibly rotated frame).
#[derive(Clone)]
pub struct Hit {
    pub clip: Id,
    pub rect: Rect,
    pub outline: Vec<Pos2>,
    /// The outline is a closed area (false for a line shape).
    pub closed: bool,
}

impl Hit {
    fn new(clip: Id, outline: Vec<Pos2>, closed: bool) -> Self {
        Hit { clip, rect: Rect::from_points(&outline), outline, closed }
    }

    fn rect(clip: Id, r: Rect) -> Self {
        Hit::new(clip, vec![r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()], true)
    }

    pub fn moved(&self, by: Vec2) -> Self {
        Hit { clip: self.clip, rect: self.rect.translate(by), outline: self.outline.iter().map(|p| *p + by).collect(), closed: self.closed }
    }

    /// Is `pos` on what was drawn (inside it, or within grabbing distance of its edge)?
    pub fn contains(&self, pos: Pos2) -> bool {
        if !self.rect.expand(GRAB).contains(pos) {
            return false;
        }
        if !self.closed || self.outline.len() < 3 {
            return self.on_edge(pos);
        }
        // Even-odd rule: works for concave outlines (stars, arrows) too.
        let mut inside = false;
        let n = self.outline.len();
        for i in 0..n {
            let (a, b) = (self.outline[i], self.outline[(i + n - 1) % n]);
            if (a.y > pos.y) != (b.y > pos.y) && pos.x < a.x + (pos.y - a.y) * (b.x - a.x) / (b.y - a.y) {
                inside = !inside;
            }
        }
        inside || self.on_edge(pos)
    }

    /// Is `pos` within grabbing distance of the outline?
    fn on_edge(&self, pos: Pos2) -> bool {
        let pts = &self.outline;
        let n = pts.len();
        let segs = if self.closed && n >= 3 { n } else { n.saturating_sub(1) };
        (0..segs).any(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            let ab = b - a;
            let t = ((pos - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
            (a + ab * t).distance(pos) <= GRAB
        })
    }
}

/// Draws the frame at the playhead. Returns what was drawn, bottom to top.
pub fn paint_frame(p: &egui::Painter, frame: Rect, ed: &Editor) -> Vec<Hit> {
    let seq = ed.seq();
    let at = ed.playhead_frame();
    // Nothing is black until something covers it: a checker shows what's transparent.
    const CELL: f32 = 8.0;
    let uv = Rect::from_min_size(egui::Pos2::ZERO, frame.size() / (2.0 * CELL));
    if ed.export.is_some() {
        p.rect_filled(frame, 0.0, Color32::BLACK);
    } else {
        p.image(ed.frames.checker(p.ctx()), frame, uv, Color32::WHITE);
    }
    let shown = crate::compositor::shown(seq, at);
    if ed.playing && ed.export.is_none() {
        prepare_next(p.ctx(), ed, frame, at);
    }
    let hits = match &ed.gpu {
        Some(gpu) if crate::compositor::needed(&shown) => gpu.borrow_mut().paint(p, frame, ed, &shown, at),
        gpu => {
            if let Some(g) = gpu {
                g.borrow_mut().rest();
            }
            let mut hits = Vec::new();
            for s in &shown {
                match s {
                    halos_core::Shown::Clip(c) => hits.extend(paint_clip(p, frame, ed, c, at, View::at(c, at)).map(|d| d.hit)),
                    // Only without a GPU: a plain dissolve.
                    halos_core::Shown::Transition { from, to, t, .. } => {
                        for (c, k) in [(from, if to.is_some() { 1.0 } else { 1.0 - t }), (to, *t)] {
                            let Some(c) = c else { continue };
                            let v = View::at(c, at);
                            let alpha = (c.transform.opacity.at(v.rel) / 100.0).clamp(0.0, 1.0) * k;
                            let d = paint_clip(p, frame, ed, c, at, View { alpha: Some(alpha), ..v });
                            hits.extend(d.map(|d| d.hit).filter(|_| c.contains(at)));
                        }
                    }
                }
            }
            hits
        }
    };
    if shown.is_empty() {
        p.text(frame.center(), Align2::CENTER_CENTER, "No clip at playhead", FontId::proportional(13.0), theme::TEXT_DIM);
    }
    p.rect_stroke(frame, CornerRadius::ZERO, Stroke::new(1.0, theme::BORDER), egui::StrokeKind::Outside);
    hits
}

/// How to draw a clip.
#[derive(Clone, Copy)]
pub struct View {
    /// Frames into the clip (between frames for motion blur).
    pub rel: f32,
    /// Instead of the clip's own opacity.
    pub alpha: Option<f32>,
    /// Draw its Drop Shadow effect (the compositor does that itself).
    pub shadow: bool,
    /// Show the source this many frames later (frame blending).
    pub source_offset: i64,
}

impl View {
    pub fn at(clip: &Clip, at: Frame) -> View {
        View { rel: (at - clip.start) as f32, alpha: None, shadow: true, source_offset: 0 }
    }
}

/// A clip that was drawn: where clicks hit it, and its box's corners (from the top-left,
/// clockwise, before cropping).
pub struct Drawn {
    pub hit: Hit,
    pub corners: [Pos2; 4],
}

/// Draws one clip, cut by its masks, at `at` (which may be past its ends, in a
/// transition). `None` when there's nothing of it to click.
pub fn paint_clip(p: &egui::Painter, frame: Rect, ed: &Editor, clip: &Clip, at: Frame, view: View) -> Option<Drawn> {
    let seq = ed.seq();
    let rel = view.rel;
    let alpha = view.alpha.unwrap_or_else(|| (clip.transform.opacity.at(rel) / 100.0).clamp(0.0, 1.0));
    // Screen pixels per pixel of a 1080-line frame (effect and style sizes use those).
    let unit = px(ed, frame) * seq.height as f32 / 1080.0;
    let xf = layer_xf(ed, frame, clip, rel);
    let masks = screen_masks(clip, xf, rel, ed.works_on_roto(clip.id));
    // No masks: everything shows; otherwise only what they let through.
    let cover = (!masks.is_empty()).then(|| mask_cover(&masks, p.clip_rect()));
    let cover = cover.as_deref();
    let corners_of = |r: Rect| [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()];
    let drawn = match &clip.source {
        ClipSource::Media(id) => {
            let m = ed.project.media(*id)?;
            let mut layer = Vec::new();
            let corners = media_layer(p, &mut layer, ed, clip, m, xf, at, alpha, view.source_offset);
            if view.shadow {
                paint_drop_shadow(p, clip, rel, &corners, unit, alpha);
            }
            paint_layer(p, layer, cover);
            Drawn { hit: Hit::new(clip.id, corners.to_vec(), true), corners }
        }
        ClipSource::Color { rgba: c } => {
            let mut mesh = egui::Mesh::default();
            mesh.add_colored_rect(frame, rgba(*c, alpha));
            paint_layer(p, vec![egui::Shape::mesh(mesh)], cover);
            Drawn { hit: Hit::rect(clip.id, frame), corners: corners_of(frame) }
        }
        ClipSource::Adjustment => {
            // Its matte: where it changes the picture below. Without the compositor it
            // has nothing to show.
            if !view.shadow {
                let mut mesh = egui::Mesh::default();
                mesh.add_colored_rect(frame, Color32::WHITE.gamma_multiply(alpha));
                paint_layer(p, vec![egui::Shape::mesh(mesh)], cover);
            }
            return None;
        }
        ClipSource::Shape { kind, style } => {
            let fill = fill_texture(p.ctx(), ed, clip, style, xf, at);
            let mut layer = Vec::new();
            let outline = shape_layer(&mut layer, *kind, style, xf, alpha, fill, p.clip_rect(), (!clip.effects.is_empty()).then(|| halos_core::shape_outline(*kind, style, &clip.effects, rel)));
            if view.shadow && *kind != ShapeKind::Line {
                paint_drop_shadow(p, clip, rel, &outline, unit, alpha);
            }
            paint_layer(p, layer, cover);
            let (w, h) = (style.width / 2.0, style.height / 2.0);
            Drawn { hit: Hit::new(clip.id, outline, *kind != ShapeKind::Line), corners: [[-w, -h], [w, -h], [w, h], [-w, h]].map(|q| xf.to_screen(q)) }
        }
        ClipSource::Title { text, style } => {
            let mut layer = Vec::new();
            // In/out animation (fade, slide, pop, typewriter, roll).
            let st = style.anim_state(rel.clamp(0.0, (clip.duration - 1).max(0) as f32), clip.duration as f32);
            let axf = Xf { center: xf.center + vec2(st.offset[0], st.offset[1]) * unit, k: xf.k * st.scale, rot: xf.rot };
            let shadow = drop_shadow(clip, rel).filter(|_| view.shadow);
            let r = title_layer(p, &mut layer, ed, clip, at, text, style, axf, alpha * st.alpha, st.reveal, shadow);
            paint_layer(p, layer, cover);
            Drawn { hit: Hit::rect(clip.id, r), corners: corners_of(r) }
        }
    };
    paint_mask_looks(p, &masks, xf, alpha);
    Some(drawn)
}

/// Paints a layer's shapes, cut by its masks: `cover` is what they let through, or
/// `None` when the clip has no masks.
///
/// The layer is tessellated to triangles, and each is clipped against the mask's
/// triangles; soft edges fade the vertex colors. Masks are flat polygons, so this costs
/// little.
fn paint_layer(p: &egui::Painter, layer: Vec<egui::Shape>, cover: Option<&[MaskTri]>) {
    let Some(cover) = cover else {
        p.extend(layer);
        return;
    };
    if cover.is_empty() {
        return;
    }
    let ctx = p.ctx();
    let opts = ctx.tessellation_options(|o| *o);
    let font_size = ctx.fonts(|f| f.font_image_resolution());
    let mut tess = egui::epaint::Tessellator::new(ctx.pixels_per_point(), opts, font_size, Vec::new());
    for shape in layer {
        let mut mesh = egui::Mesh::default();
        tess.tessellate_shape(shape, &mut mesh);
        let clipped = clip_mesh(&mesh, cover);
        if !clipped.is_empty() {
            p.add(clipped);
        }
    }
}

/// The parts of `mesh` inside the mask triangles, faded by their opacity.
fn clip_mesh(mesh: &egui::Mesh, mask: &[MaskTri]) -> egui::Mesh {
    use egui::epaint::Vertex;
    let mut out = egui::Mesh::with_texture(mesh.texture_id);
    let mut a: Vec<Vertex> = Vec::with_capacity(9);
    let mut b: Vec<Vertex> = Vec::with_capacity(9);
    let bounds: Vec<Rect> = mask.iter().map(|m| Rect::from_points(&m.p)).collect();
    for tri in mesh.indices.chunks_exact(3) {
        let v = [mesh.vertices[tri[0] as usize], mesh.vertices[tri[1] as usize], mesh.vertices[tri[2] as usize]];
        let tb = Rect::from_points(&[v[0].pos, v[1].pos, v[2].pos]);
        for (mt, mb) in mask.iter().zip(&bounds) {
            if !tb.intersects(*mb) {
                continue;
            }
            let m = mt.p;
            // Sutherland–Hodgman against the three edges of the (convex) mask triangle.
            let ccw = (m[1] - m[0]).x * (m[2] - m[0]).y - (m[1] - m[0]).y * (m[2] - m[0]).x;
            if ccw.abs() < 1e-6 {
                continue;
            }
            let sign = ccw.signum();
            a.clear();
            a.extend_from_slice(&v);
            for e in 0..3 {
                let (e0, e1) = (m[e], m[(e + 1) % 3]);
                let side = |q: Pos2| sign * ((e1 - e0).x * (q - e0).y - (e1 - e0).y * (q - e0).x);
                b.clear();
                for i in 0..a.len() {
                    let (cur, next) = (a[i], a[(i + 1) % a.len()]);
                    let (sc, sn) = (side(cur.pos), side(next.pos));
                    if sc >= 0.0 {
                        b.push(cur);
                    }
                    if (sc >= 0.0) != (sn >= 0.0) {
                        let t = sc / (sc - sn);
                        b.push(lerp_vertex(cur, next, t));
                    }
                }
                std::mem::swap(&mut a, &mut b);
                if a.len() < 3 {
                    break;
                }
            }
            if a.len() >= 3 {
                if mt.a != [1.0; 3] {
                    // Soft edge: fade by the mask's opacity at each point.
                    for v in &mut a {
                        let (p0, p1, p2) = (m[0], m[1], m[2]);
                        let w1 = ((v.pos - p0).x * (p2 - p0).y - (v.pos - p0).y * (p2 - p0).x) / ccw;
                        let w2 = ((p1 - p0).x * (v.pos - p0).y - (p1 - p0).y * (v.pos - p0).x) / ccw;
                        let k = (mt.a[0] * (1.0 - w1 - w2) + mt.a[1] * w1 + mt.a[2] * w2).clamp(0.0, 1.0);
                        v.color = v.color.gamma_multiply(k);
                    }
                }
                let base = out.vertices.len() as u32;
                out.vertices.extend_from_slice(&a);
                for i in 1..a.len() as u32 - 1 {
                    out.add_triangle(base, base + i, base + i + 1);
                }
            }
        }
    }
    out
}

fn lerp_vertex(a: egui::epaint::Vertex, b: egui::epaint::Vertex, t: f32) -> egui::epaint::Vertex {
    let c = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    let (ca, cb) = (a.color.to_array(), b.color.to_array());
    egui::epaint::Vertex {
        pos: a.pos + (b.pos - a.pos) * t,
        uv: a.uv + (b.uv - a.uv) * t,
        color: Color32::from_rgba_premultiplied(c(ca[0], cb[0]), c(ca[1], cb[1]), c(ca[2], cb[2]), c(ca[3], cb[3])),
    }
}

/// A video or picture layer: the real frame once it's decoded, a placeholder gradient
/// until then (or for audio and unreadable files). Returns its corners on screen.
#[allow(clippy::too_many_arguments)]
fn media_layer(p: &egui::Painter, out: &mut Vec<egui::Shape>, ed: &Editor, clip: &Clip, m: &halos_core::MediaItem, xf: Xf, at: Frame, alpha: f32, offset: i64) -> [Pos2; 4] {
    let seq = ed.seq();
    let native = [m.width, m.height];
    let [w, h] = clip.fit.size(native, [seq.width, seq.height]);
    let corners = [[-w / 2.0, -h / 2.0], [w / 2.0, -h / 2.0], [w / 2.0, h / 2.0], [-w / 2.0, h / 2.0]].map(|q| xf.to_screen(q));
    let bounds = Rect::from_points(&corners);

    let ctx = p.ctx();
    let picture = matches!(m.kind, MediaKind::Video | MediaKind::Image) && m.width > 0 && m.height > 0;
    let tex = picture
        .then(|| {
            // Other frames of the same clip get textures of their own.
            let slot = clip.id.variant(offset);
            ed.frames.get(ctx, slot, media_want(ed, clip, m, xf, at, ctx.pixels_per_point(), offset), || {
                let track = seq.find_clip(clip.id).map(|(t, _)| t);
                // Another clip's picture only stands in where it has the same size.
                let alike = |p: &&Clip| matches!(p.source, ClipSource::Media(id) if ed.project.media(id).is_some_and(|o| [o.width, o.height] == native)) && p.fit == clip.fit;
                let before = track.and_then(|t| t.before(clip.id)).filter(alike).map(|p| p.id.variant(offset));
                crate::preview::Start { stream: track.map_or(clip.id, |t| stream_of(t, clip)).0.as_u128(), from: before.into_iter().chain((offset != 0).then_some(clip.id)).collect() }
            })
        })
        .flatten();

    let mut mesh = egui::Mesh::default();
    match tex {
        Some(tex) => {
            mesh.texture_id = tex;
            let tint = Color32::from_white_alpha((alpha * 255.0) as u8);
            for (pt, uv) in corners.iter().zip([egui::pos2(0.0, 0.0), egui::pos2(1.0, 0.0), egui::pos2(1.0, 1.0), egui::pos2(0.0, 1.0)]) {
                mesh.vertices.push(egui::epaint::Vertex { pos: *pt, uv, color: tint });
            }
        }
        None => {
            let hue = theme::hue_of(&m.name);
            let top = theme::hsv(hue, 0.55, 0.5).gamma_multiply(alpha);
            let bottom = theme::hsv((hue + 0.1) % 1.0, 0.65, 0.18).gamma_multiply(alpha);
            for (pt, c) in corners.iter().zip([top, top, bottom, bottom]) {
                mesh.colored_vertex(*pt, c);
            }
        }
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    out.push(egui::Shape::mesh(mesh));
    if tex.is_none() {
        let c = bounds.center();
        let label = match m.kind {
            MediaKind::Image => icon::IMAGE,
            MediaKind::Audio => icon::WAVEFORM,
            _ => icon::FILM_STRIP,
        };
        for (pos, text, size, a) in [(c - vec2(0.0, 14.0), label, 28.0, 110), (c + vec2(0.0, 16.0), m.name.as_str(), 14.0, 170)] {
            let color = Color32::from_white_alpha(a).gamma_multiply(alpha);
            let galley = p.layout_no_wrap(text.to_owned(), FontId::proportional(size), color);
            out.push(egui::Shape::galley(Align2::CENTER_CENTER.anchor_size(pos, galley.size()).min, galley, color));
        }
    }
    corners
}

/// The picture a video or image clip needs at `at`, as large as it is shown.
fn media_want(ed: &Editor, clip: &Clip, m: &halos_core::MediaItem, xf: Xf, at: Frame, ppp: f32, offset: i64) -> crate::preview::Want {
    let seq = ed.seq();
    let native = [m.width, m.height];
    let quality = if ed.export.is_some() { 1.0 } else { ed.quality };
    let (w, h) = decode_size(native, clip.fit.size(native, [seq.width, seq.height])[0] * xf.k * ppp * quality);
    let video = m.kind == MediaKind::Video;
    // Past either end of the file (in a transition) its edge frame holds.
    let last = m.duration_frames(seq.rate).map_or(i64::MAX, |n| (n - 1).max(0));
    let time = clip.source_time(at as f64);
    let mut want = crate::preview::Want {
        path: m.path.clone(),
        rate: video.then_some((seq.rate.num, seq.rate.den)),
        index: if video { (time.floor() as i64 + offset).clamp(0, last) } else { 0 },
        between: None,
        w,
        h,
    };
    // Smooth slow motion: a picture between two of the video's own frames.
    if video && let Some((how, rate, index, part)) = clip.between_frames((time + offset as f64).min(last as f64), seq.rate, m.fps) {
        use halos_media::smooth::{Method, PARTS};
        let how = match how {
            halos_core::Smooth::Motion => Method::Motion,
            halos_core::Smooth::Blend => Method::Blend,
        };
        let part = (part * PARTS as f32).round() as u16;
        (want.rate, want.index) = (Some((rate.num, rate.den)), index + (part / PARTS) as i64);
        want.between = Some((how, part % PARTS));
    }
    want
}

/// The first of the clips that were one before they were split: they are read in one go.
fn stream_of(track: &Track, clip: &Clip) -> Id {
    let Some(mut i) = track.clips.iter().position(|c| c.id == clip.id) else { return clip.id };
    while i > 0 && track.clips[i].continues(&track.clips[i - 1]) {
        i -= 1;
    }
    track.clips[i].id
}

/// During playback, gets the first pictures of the clips that come within two seconds
/// (finding a place in a long video can take more than one).
fn prepare_next(ctx: &egui::Context, ed: &Editor, frame: Rect, at: Frame) {
    let seq = ed.seq();
    let soon = at + seq.rate.seconds_to_frames(2.0).max(1);
    for t in seq.tracks.iter().filter(|t| t.kind == TrackKind::Video && t.enabled) {
        let next = t.clips.partition_point(|c| c.start <= at);
        for (i, c) in t.clips.iter().enumerate().skip(next).take(3) {
            let ClipSource::Media(id) = c.source else { continue };
            let before = i.checked_sub(1).map(|i| &t.clips[i]).filter(|p| p.end() == c.start);
            // A transition shows it earlier.
            let lead = before.and_then(|p| Some((p, c.trans_in.as_ref().or(p.trans_out.as_ref())?))).map_or(0, |(p, tr)| tr.duration.min(2 * p.duration.min(c.duration)).max(1) / 2);
            let first = c.start - lead;
            if first > soon {
                break;
            }
            if c.disabled || first <= at || before.is_some_and(|p| c.continues(p)) {
                continue;
            }
            let Some(m) = ed.project.media(id).filter(|m| matches!(m.kind, MediaKind::Video | MediaKind::Image) && m.width > 0 && m.height > 0) else { continue };
            let xf = layer_xf(ed, frame, c, (first - c.start) as f32);
            ed.frames.prepare(ctx, c.id, media_want(ed, c, m, xf, first, ctx.pixels_per_point(), 0), stream_of(t, c).0.as_u128());
        }
    }
}

fn decode_size(native: [u32; 2], shown_w: f32) -> (u32, u32) {
    crate::preview::Want::size(native, shown_w)
}

/// Draws a shape layer; returns its screen bounds.
pub fn paint_shape(p: &egui::Painter, kind: ShapeKind, style: &ShapeStyle, xf: Xf, alpha: f32) -> Rect {
    let mut layer = Vec::new();
    let outline = shape_layer(&mut layer, kind, style, xf, alpha, None, p.clip_rect(), None);
    p.extend(layer);
    Rect::from_points(&outline)
}

/// A shape layer's drawing; returns its outline on screen. `outline` replaces the
/// style's own (a morphing shape).
#[allow(clippy::too_many_arguments)]
fn shape_layer(out: &mut Vec<egui::Shape>, kind: ShapeKind, style: &ShapeStyle, xf: Xf, alpha: f32, fill: Option<FillTex>, view: Rect, outline: Option<Vec<[f32; 2]>>) -> Vec<Pos2> {
    let local = outline.unwrap_or_else(|| style.outline(kind));
    let pts: Vec<Pos2> = local.iter().map(|&q| xf.to_screen(q)).collect();
    if style.fill && kind != ShapeKind::Line {
        // Layer-space bounds of the outline, for gradients and picture fills.
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for q in &local {
            for a in 0..2 {
                lo[a] = lo[a].min(q[a]);
                hi[a] = hi[a].max(q[a]);
            }
        }
        let size = [(hi[0] - lo[0]).max(1e-3), (hi[1] - lo[1]).max(1e-3)];
        let c1 = rgba(style.fill_color, alpha);
        let c2 = rgba(style.fill_color2, alpha);
        let (gs, gc) = style.gradient_angle.to_radians().sin_cos();
        let proj = |q: [f32; 2]| q[0] * gc + q[1] * gs;
        let (ga, gb) = local.iter().fold((f32::MAX, f32::MIN), |(a, b), &q| (a.min(proj(q)), b.max(proj(q))));
        let gspan = (gb - ga).max(1e-3);
        let uv_box = |q: [f32; 2]| egui::pos2((q[0] - lo[0]) / size[0], (q[1] - lo[1]) / size[1]);

        // The fill is painted over a wider area, then cut by the outline like a mask,
        // which gives it a smooth (anti-aliased, or feathered) edge.
        let feather = (style.feather * xf.k).max(EDGE_AA);
        let r = if style.invert { view } else { Rect::from_points(&pts).expand(feather / 2.0 + 1.0) };
        let area = vec![r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()];
        let area_local: Vec<[f32; 2]> = area.iter().map(|&q| xf.to_layer(q)).collect();
        let solid = |c| polygon_mesh_with(&area, egui::TextureId::default(), |_| (c, egui::epaint::WHITE_UV));
        let meshes: Vec<egui::Mesh> = match (style.fill_kind, fill) {
            (FillKind::Linear, _) => polygon_mesh_with(&area, egui::TextureId::default(), |i| (lerp_color(c1, c2, (proj(area_local[i]) - ga) / gspan), egui::epaint::WHITE_UV)).into_iter().collect(),
            // The end color under a start color that fades out from the center.
            (FillKind::Radial, Some(f)) => solid(c2).into_iter().chain(polygon_mesh_with(&area, f.id, |i| (c1, uv_box(area_local[i])))).collect(),
            (FillKind::Media, Some(f)) => {
                // Cover the outline's box, centered, cropping what overflows.
                let s = (size[0] / f.native[0]).max(size[1] / f.native[1]);
                let (w, h) = (f.native[0] * s, f.native[1] * s);
                let mid = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
                let tint = Color32::from_white_alpha((alpha * 255.0) as u8);
                polygon_mesh_with(&area, f.id, |i| (tint, egui::pos2(0.5 + (area_local[i][0] - mid[0]) / w, 0.5 + (area_local[i][1] - mid[1]) / h))).into_iter().collect()
            }
            // Solid, or the picture isn't ready yet.
            _ => solid(c1).into_iter().collect(),
        };
        let cut = mask_cover(&[ScreenMask { rings: vec![ScreenRing::of(pts.clone())], invert: style.invert, feather, mask: None }], view);
        out.extend(meshes.iter().map(|m| clip_mesh(m, &cut)).filter(|m| !m.is_empty()).map(egui::Shape::mesh));
    }
    if style.stroke && style.stroke_width > 0.0 {
        let stroke = Stroke::new((style.stroke_width * xf.k).max(1.0), rgba(style.stroke_color, alpha));
        if kind == ShapeKind::Line {
            out.push(egui::Shape::line(pts.clone(), stroke));
        } else {
            out.push(egui::Shape::closed_line(pts.clone(), stroke));
        }
    }
    pts
}

/// A texture a shape is filled with, and its size in pixels.
#[derive(Clone, Copy)]
struct FillTex {
    id: egui::TextureId,
    native: [f32; 2],
}

/// The texture a shape's fill needs: the radial fade, or the frame of its picture or
/// video at `at` (videos loop). `None` for plain fills or while it's loading.
fn fill_texture(ctx: &egui::Context, ed: &Editor, clip: &Clip, style: &ShapeStyle, xf: Xf, at: Frame) -> Option<FillTex> {
    if !style.fill {
        return None;
    }
    match style.fill_kind {
        FillKind::Radial => Some(FillTex { id: ed.frames.radial(ctx), native: [1.0, 1.0] }),
        FillKind::Media => {
            let m = ed.project.media(style.fill_media?)?;
            if !matches!(m.kind, MediaKind::Video | MediaKind::Image) {
                return None;
            }
            if !m.probed {
                // Reads the file's size (and makes its thumbnail) in the background.
                ed.thumbs.get(m);
            }
            if m.width == 0 || m.height == 0 {
                return None;
            }
            let native = [m.width as f32, m.height as f32];
            // Shown width of the picture when it covers the shape.
            let s = (style.width.abs() / native[0]).max(style.height.abs() / native[1]);
            let (w, h) = crate::preview::Want::size([m.width, m.height], native[0] * s * xf.k * ctx.pixels_per_point());
            let seq = ed.seq();
            let video = m.kind == MediaKind::Video;
            let mut index = (at - clip.start).max(0);
            if let Some(d) = m.duration_secs.filter(|_| video) {
                let len = (d * seq.rate.as_f64()).floor() as i64;
                if len > 0 {
                    index %= len;
                }
            }
            let want = crate::preview::Want { path: m.path.clone(), rate: video.then_some((seq.rate.num, seq.rate.den)), index, between: None, w, h };
            ed.frames.get(ctx, clip.id, want, || crate::preview::Start { stream: clip.id.0.as_u128(), from: vec![] }).map(|id| FillTex { id, native })
        }
        _ => None,
    }
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let (a, b) = (a.to_array(), b.to_array());
    let c = |i: usize| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(c(0), c(1), c(2), c(3))
}

/// A filled outline (convex or not) as a mesh, each point's color and texture
/// coordinate from `vertex`.
fn polygon_mesh_with(pts: &[Pos2], tex: egui::TextureId, vertex: impl Fn(usize) -> (Color32, Pos2)) -> Option<egui::Mesh> {
    let raw: Vec<[f32; 2]> = pts.iter().map(|p| [p.x, p.y]).collect();
    let tris = triangulate(&raw);
    if tris.is_empty() {
        return None;
    }
    let mut mesh = egui::Mesh::with_texture(tex);
    for (i, &pos) in pts.iter().enumerate() {
        let (color, uv) = vertex(i);
        mesh.vertices.push(egui::epaint::Vertex { pos, uv, color });
    }
    for t in tris {
        mesh.add_triangle(t[0], t[1], t[2]);
    }
    Some(mesh)
}


/// A Drop Shadow effect's settings at `rel`: distance, angle (°, 135 = down right),
/// softness (all px of a 1080-line frame) and opacity (0..1).
struct ShadowFx {
    dist: f32,
    angle: f32,
    soft: f32,
    opacity: f32,
    rgb: [u8; 3],
}

fn drop_shadow(clip: &Clip, rel: f32) -> Option<ShadowFx> {
    let e = clip.effects.iter().find(|e| e.enabled && e.kind == halos_core::DROP_SHADOW)?;
    let v = |i: usize, d: f32| e.params.get(i).map_or(d, |p| p.at(rel));
    let ch = |i: usize| v(i, 0.0).round().clamp(0.0, 255.0) as u8;
    Some(ShadowFx { dist: v(0, 12.0), angle: v(1, 135.0), soft: v(2, 12.0).max(0.0), opacity: (v(3, 60.0) / 100.0).clamp(0.0, 1.0), rgb: [ch(4), ch(5), ch(6)] })
}

impl ShadowFx {
    /// The shadow's color at `alpha` (0..1) of full strength.
    fn color(&self, alpha: f32) -> Color32 {
        let [r, g, b] = self.rgb;
        Color32::from_rgba_unmultiplied(r, g, b, (alpha * 255.0).round().clamp(0.0, 255.0) as u8)
    }

    /// Offset on screen, given screen px per 1080-line px.
    fn offset(&self, unit: f32) -> Vec2 {
        let a = self.angle.to_radians();
        vec2(a.sin(), -a.cos()) * self.dist * unit
    }
}

/// A soft shadow under a clip's outline (Drop Shadow effect). Convex outlines get a
/// feathered fill (one cheap mesh); others are stacked copies around a small circle.
fn paint_drop_shadow(p: &egui::Painter, clip: &Clip, rel: f32, outline: &[Pos2], unit: f32, alpha: f32) {
    let Some(fx) = drop_shadow(clip, rel) else { return };
    if outline.len() < 3 || fx.opacity * alpha <= 0.0 {
        return;
    }
    let off = fx.offset(unit);
    // Repeated points (where a rounded corner meets an edge) would make the soft edge
    // spike out: drop them.
    let mut pts: Vec<Pos2> = Vec::with_capacity(outline.len());
    for q in outline.iter().map(|q| *q + off) {
        if pts.last().is_none_or(|l: &Pos2| l.distance(q) > 0.5) {
            pts.push(q);
        }
    }
    while pts.len() > 3 && pts[0].distance(pts[pts.len() - 1]) <= 0.5 {
        pts.pop();
    }
    if pts.len() < 3 {
        return;
    }
    let color = fx.color(fx.opacity * alpha);
    // The soft edge spreads a bit beyond the softness, like a blur.
    let soft = (fx.soft * unit * 1.6).max(1.0 / p.ctx().pixels_per_point());
    if is_convex(&pts) {
        p.add(soft_convex(&pts, color, soft));
        return;
    }
    let flat: Vec<[f32; 2]> = pts.iter().map(|q| [q.x, q.y]).collect();
    let tris = triangulate(&flat);
    const N: usize = 10;
    let each = fx.color((fx.opacity * alpha * 1.8 / N as f32).max(1.0 / 255.0));
    for i in 0..N {
        let a = i as f32 / N as f32 * std::f32::consts::TAU;
        let d = vec2(a.cos(), a.sin()) * soft * 0.4;
        let mut mesh = egui::Mesh::default();
        for q in &pts {
            mesh.colored_vertex(*q + d, each);
        }
        for t in &tris {
            mesh.add_triangle(t[0], t[1], t[2]);
        }
        p.add(mesh);
    }
}

/// A convex polygon filled with `color`, its edge fading out over `soft` px outside it
/// (rings pushed outward along the corner normals, so tight corners never fold over).
fn soft_convex(pts: &[Pos2], color: Color32, soft: f32) -> egui::Mesh {
    const RINGS: usize = 6;
    let n = pts.len();
    let mut mesh = egui::Mesh::default();
    let c = pts.iter().fold(Vec2::ZERO, |a, q| a + q.to_vec2()) / n as f32;
    let c = Pos2::new(c.x, c.y);
    // Outward normal of each edge (i -> i+1).
    let edge_n: Vec<Vec2> = (0..n)
        .map(|i| {
            let d = (pts[(i + 1) % n] - pts[i]).normalized();
            let mut nrm = vec2(d.y, -d.x);
            if nrm.dot(pts[i] - c) < 0.0 {
                nrm = -nrm;
            }
            nrm
        })
        .collect();
    let vert_n: Vec<Vec2> = (0..n)
        .map(|i| {
            let (a, b) = (edge_n[(i + n - 1) % n], edge_n[i]);
            let m = (a + b).normalized();
            m / m.dot(b).max(0.35)
        })
        .collect();
    mesh.colored_vertex(c, color);
    for k in 0..=RINGS {
        let t = k as f32 / RINGS as f32;
        // Falls off like a blur: full at the edge, gone at `soft`.
        let a = (1.0 - t) * (1.0 - t) * (3.0 - 2.0 * (1.0 - t)) * if k == 0 { 1.0 } else { 0.9 };
        let col = color.gamma_multiply(a);
        for i in 0..n {
            mesh.colored_vertex(pts[i] + vert_n[i] * soft * t, col);
        }
    }
    let ring = |k: usize, i: usize| (1 + k * n + i % n) as u32;
    for i in 0..n {
        mesh.add_triangle(0, ring(0, i), ring(0, i + 1));
    }
    for k in 0..RINGS {
        for i in 0..n {
            mesh.add_triangle(ring(k, i), ring(k + 1, i), ring(k + 1, i + 1));
            mesh.add_triangle(ring(k, i), ring(k + 1, i + 1), ring(k, i + 1));
        }
    }
    mesh
}

fn is_convex(pts: &[Pos2]) -> bool {
    let n = pts.len();
    let mut sign = 0.0f32;
    for i in 0..n {
        let (a, b, c) = (pts[i], pts[(i + 1) % n], pts[(i + 2) % n]);
        let cross = (b - a).x * (c - b).y - (b - a).y * (c - b).x;
        if cross.abs() < 1e-4 {
            continue;
        }
        if sign == 0.0 {
            sign = cross.signum();
        } else if cross.signum() != sign {
            return false;
        }
    }
    true
}

/// A text layer's drawing; returns its screen bounds. `reveal` (0..1) shows only the first
/// characters (typewriter); `fx` replaces the style's own shadow.
#[allow(clippy::too_many_arguments)]
/// Draws a title (its box, shadow, outline and text) and returns the area it covers.
#[allow(clippy::too_many_arguments)]
fn title_layer(p: &egui::Painter, out: &mut Vec<egui::Shape>, ed: &Editor, clip: &Clip, at: Frame, text: &str, style: &TitleStyle, xf: Xf, alpha: f32, reveal: f32, fx: Option<ShadowFx>) -> Rect {
    // Style sizes are in pixels of a 1080-line frame.
    let size = (style.size * xf.k * ed.seq().height as f32 / 1080.0).clamp(4.0, 2048.0);
    let align = match style.align {
        TextAlign::Left => Align2::LEFT_CENTER,
        TextAlign::Center => Align2::CENTER_CENTER,
        TextAlign::Right => Align2::RIGHT_CENTER,
    };
    let px = xf.k * ed.seq().height as f32 / 1080.0;
    let font = FontId::new(size, theme::title_family(p.ctx(), &style.font, style.bold, style.italic));
    // One layout, drawn in several colors (shadow, outline, fill).
    let full = p.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE);
    let rect = align.anchor_size(xf.center, full.size());
    // Typewriter: the first characters, drawn where they sit in the whole text.
    let galley = if reveal < 1.0 {
        let n = text.chars().count();
        let shown: String = text.chars().take((n as f32 * reveal).ceil() as usize).collect();
        p.layout_no_wrap(shown, font, Color32::WHITE)
    } else {
        full
    };
    // The box: a rounded rectangle drawn like a shape, so it takes the same fills
    // (color, gradients, picture).
    let mut area = rect;
    if style.background {
        let pad = style.background_padding * px;
        area = rect.expand2(vec2(pad, pad * 0.5));
        let bs = style.background_shape(area.width() / px, area.height() / px);
        let bxf = Xf { center: area.center(), k: px, rot: 0.0 };
        let fill = fill_texture(p.ctx(), ed, clip, &bs, bxf, at);
        shape_layer(out, ShapeKind::Rectangle, &bs, bxf, alpha, fill, p.clip_rect(), None);
    }
    let mut put = |offset: Vec2, color: Color32| out.push(egui::Shape::galley_with_override_text_color(rect.min + offset, galley.clone(), color));
    // Shadow: the Drop Shadow effect. Soft shadows are copies around a small circle,
    // faded so they add up to the shadow's strength.
    let shadow = fx.map(|f| (f.offset(px), f.soft * px, f.color(f.opacity)));
    if let Some((off, soft, color)) = shadow {
        let color = color.gamma_multiply(alpha);
        if soft < 1.0 {
            put(off, color);
        } else {
            const N: usize = 8;
            let each = color.gamma_multiply(1.6 / N as f32);
            for i in 0..N {
                let a = i as f32 / N as f32 * std::f32::consts::TAU;
                put(off + vec2(a.cos(), a.sin()) * soft * 0.5, each);
            }
        }
    }
    let o = style.outline * px;
    if o > 0.2 {
        // A ring of copies makes the outline; more copies for thicker ones.
        let n = ((o * 2.0).ceil() as usize).clamp(8, 24);
        for i in 0..n {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            put(vec2(a.cos(), a.sin()) * o, rgba(style.outline_color, alpha));
        }
    }
    put(Vec2::ZERO, rgba(style.color, alpha));
    area
}

// ---------------------------------------------------------------------------------
// Tools

pub fn shape_icon(kind: ShapeKind) -> &'static str {
    match kind {
        ShapeKind::Rectangle => icon::SQUARE,
        ShapeKind::Ellipse => icon::CIRCLE,
        ShapeKind::Triangle => icon::TRIANGLE,
        ShapeKind::Line => icon::LINE_SEGMENT,
        ShapeKind::Polygon => icon::HEXAGON,
        ShapeKind::Star => icon::STAR,
        ShapeKind::Arrow => icon::ARROW_RIGHT,
    }
}

/// The Tray: the picture tools (select, pen, rotoscope, shapes, text), centered in `bar`.
pub fn tray(ui: &mut egui::Ui, ed: &mut Editor, bar: Rect) {
    const W: f32 = 5.0 * 28.0 + 4.0 * 2.0;
    ui.add_space(((bar.width() - W) / 2.0).max(0.0));
    ui.spacing_mut().item_spacing.x = 2.0;
    let tool = |ui: &mut egui::Ui, ed: &mut Editor, t: CanvasTool, glyph: &str, tip: &str| {
        let on = ed.canvas_tool == t;
        let b = egui::Button::new(egui::RichText::new(glyph).size(15.0).color(if on { theme::ON_INK } else { theme::TEXT }))
            .fill(if on { theme::ON } else { Color32::TRANSPARENT })
            .min_size(vec2(28.0, (bar.height() - 4.0).max(16.0)));
        let resp = ui.add(b).on_hover_text(tip);
        if resp.clicked() {
            ed.set_canvas_tool(t);
        }
        resp
    };
    tool(ui, ed, CanvasTool::Select, icon::CURSOR, "Select (V): click the picture to pick a clip, drag to move it");
    tool(ui, ed, CanvasTool::Pen, icon::PEN_NIB, "Pen (G): draw a mask on the selected clip. Keyframe its path in the Inspector");
    tool(ui, ed, CanvasTool::Roto, icon::USER_FOCUS, "Rotoscope (R): draw around somebody or something, and it is followed through the clip");
    shape_tool_button(ui, ed, bar);
    tool(ui, ed, CanvasTool::Text, icon::TEXT_T, "Text (T): click the picture to type text");
}

/// How long the shape button must be held to open its list of shapes.
const HOLD_SECS: f64 = 0.35;

/// The shape tool button: a click picks the tool; pressing and holding (or a right-click)
/// opens the list of shapes. A small corner mark shows the list is there. While held
/// open, releasing over a shape picks it.
fn shape_tool_button(ui: &mut egui::Ui, ed: &mut Editor, bar: Rect) {
    let on = ed.canvas_tool == CanvasTool::Shape;
    let kind = ed.shape_kind;
    let text_color = if on { theme::ON_INK } else { theme::TEXT };
    let b = egui::Button::new(egui::RichText::new(shape_icon(kind)).size(15.0).color(text_color))
        .fill(if on { theme::ON } else { Color32::TRANSPARENT })
        .min_size(vec2(28.0, (bar.height() - 4.0).max(16.0)));
    let resp = ui.add(b);
    let r = resp.rect;
    // Corner mark (bottom left): the button holds more shapes.
    let (x, y, s) = (r.left() + 3.0, r.bottom() - 3.0, 4.5);
    ui.painter().add(egui::Shape::convex_polygon(
        vec![egui::pos2(x, y), egui::pos2(x + s, y), egui::pos2(x, y - s)],
        if on { theme::ON_INK } else { theme::TEXT_DIM },
        Stroke::NONE,
    ));

    let id = resp.id.with("shapes");
    let (mut open, mut by_hold) = ui.data(|d| d.get_temp::<(bool, bool)>(id).unwrap_or_default());
    if !open {
        resp.clone().on_hover_text(format!("Shape (Q): drag on the picture to draw a {}. Hold for more shapes", kind.label().to_lowercase()));
    }
    let (now, pressed_at) = ui.input(|i| (i.time, i.pointer.press_start_time()));
    if resp.is_pointer_button_down_on() && !open {
        let held = now - pressed_at.unwrap_or(now);
        if held >= HOLD_SECS {
            open = true;
            by_hold = true;
        } else {
            // Wake up when the hold time is reached (no repaints otherwise).
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(HOLD_SECS - held));
        }
    }
    if resp.clicked() {
        if by_hold {
            // The release that ends the hold isn't a click.
        } else if open {
            open = false;
        } else {
            ed.set_canvas_tool(CanvasTool::Shape);
        }
    }
    // Not `secondary_clicked`: that is also a long touch, which already opened it.
    if resp.clicked_by(egui::PointerButton::Secondary) {
        open = !open;
        by_hold = false;
    }

    let mut picked = None;
    let mut menu_rect = None;
    if open {
        let shown = egui::Popup::from_response(&resp)
            .open(true)
            .kind(egui::PopupKind::Menu)
            .layout(egui::Layout::top_down_justified(egui::Align::Min))
            .gap(2.0)
            .show(|ui| {
                let release = ui.input(|i| i.pointer.any_released().then(|| i.pointer.interact_pos()).flatten());
                for k in ShapeKind::ALL {
                    let item = ui.selectable_label(ed.shape_kind == k, format!("{}  {}", shape_icon(k), k.label()));
                    let released_here = by_hold && release.is_some_and(|p| item.rect.contains(p));
                    if item.clicked() || released_here {
                        picked = Some(k);
                    }
                }
            });
        menu_rect = shown.map(|s| s.response.rect);
    }

    if let Some(k) = picked {
        ed.shape_kind = k;
        ed.set_canvas_tool(CanvasTool::Shape);
        open = false;
    }
    // Releasing the hold ends it; the list stays open for a click.
    if by_hold && ui.input(|i| i.pointer.any_released()) {
        by_hold = false;
    }
    // A press anywhere else, or Esc, closes the list.
    let outside = ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.contains(p) && !menu_rect.is_some_and(|m| m.contains(p))));
    if open && (outside || ui.input(|i| i.key_pressed(egui::Key::Escape))) {
        open = false;
    }
    ui.data_mut(|d| d.insert_temp(id, (open, by_hold)));
}

/// What a press on the picture is doing until the button is released.
#[derive(Clone)]
pub enum CanvasDrag {
    /// Moving a clip: where the press started (sequence px) and the clip's position then.
    MoveClip { clip: Id, start: [f32; 2], from: [f32; 2], key: u64 },
    /// Pulling a clip's outline: its handle stays under the pointer, the other side in place.
    Resize { clip: Box<Clip>, handle: Handle, grab: [f32; 2], xf: Xf, key: u64 },
    /// Moving one point of a mask.
    MovePoint { clip: Id, mask: Id, point: usize, key: u64 },
    /// Pulling out the curve handles of the point just placed with the pen.
    PenHandle { clip: Id, mask: Id, point: usize, key: u64 },
    /// Moving the light of an Optical Flare: how far from its middle it was taken.
    MoveFlare { clip: Id, effect: Id, grab: Vec2, key: u64 },
    /// Drawing a new shape: where it started, in sequence px.
    DrawShape { start: [f32; 2] },
}

/// A side or corner of a clip's box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Handle {
    /// -1, 0 or 1 across and down: [1, 0] is the right side, [1, 1] the bottom right corner.
    side: [f32; 2],
    /// The box, in the clip's own pixels.
    size: [f32; 2],
}

impl Handle {
    fn at(self) -> [f32; 2] {
        [self.side[0] * self.size[0] / 2.0, self.side[1] * self.size[1] / 2.0]
    }
}

/// The handles of a clip's outline: a shape's sides and corners (a line's two ends), the
/// corners of a picture or text, which scale it.
fn handles(clip: &Clip, xf: Xf, hits: &[Hit]) -> Vec<Handle> {
    const CORNERS: [[f32; 2]; 4] = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
    const SIDES: [[f32; 2]; 4] = [[0.0, -1.0], [1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]];
    let (size, sides): ([f32; 2], Vec<[f32; 2]>) = match &clip.source {
        // A morphing shape isn't the size its settings say.
        ClipSource::Shape { .. } if clip.effects.iter().any(|e| e.enabled && e.kind == halos_core::SHAPE_MORPH) => return vec![],
        ClipSource::Shape { kind: ShapeKind::Line, style } => ([style.width, style.height], vec![CORNERS[0], CORNERS[2]]),
        ClipSource::Shape { style, .. } => ([style.width, style.height], CORNERS.into_iter().chain(SIDES).collect()),
        ClipSource::Media(_) | ClipSource::Title { .. } => {
            let Some(o) = hits.iter().find(|h| h.clip == clip.id).map(|h| &h.outline).filter(|o| o.len() == 4) else { return vec![] };
            let k = xf.k.max(1e-6);
            ([o[0].distance(o[1]) / k, o[1].distance(o[2]) / k], CORNERS.to_vec())
        }
        _ => return vec![],
    };
    sides.into_iter().map(|side| Handle { side, size }).collect()
}

/// The handle of the selected clip under `pos`. A shape can be pulled anywhere on its
/// outline.
fn handle_at(ed: &Editor, frame: Rect, clip: &Clip, rel: Frame, hits: &[Hit], pos: Pos2) -> Option<(Handle, Xf)> {
    if ed.picked_mask().is_some() {
        return None;
    }
    let xf = layer_xf(ed, frame, clip, rel as f32);
    let all = handles(clip, xf, hits);
    let near = |h: &&Handle| xf.to_screen(h.at()).distance(pos);
    if let Some(h) = all.iter().filter(|h| near(h) <= GRAB).min_by(|a, b| near(a).total_cmp(&near(b))) {
        return Some((*h, xf));
    }
    let ClipSource::Shape { kind, .. } = &clip.source else { return None };
    let (size, hit) = (all.first()?.size, hits.iter().find(|h| h.clip == clip.id)?);
    if *kind == ShapeKind::Line || !hit.on_edge(pos) {
        return None;
    }
    // The way from the middle says which side, or corner, is pulled.
    let q = xf.to_layer(pos);
    let n = [q[0] / (size[0] / 2.0).max(1e-3), q[1] / (size[1] / 2.0).max(1e-3)];
    let side = if *kind == ShapeKind::Rectangle {
        if n[0].abs() > n[1].abs() { [n[0].signum(), 0.0] } else { [0.0, n[1].signum()] }
    } else {
        let most = n[0].abs().max(n[1].abs());
        n.map(|v| if v.abs() > most * 0.42 { v.signum() } else { 0.0 })
    };
    Some((Handle { side, size }, xf))
}

/// The clip with `handle` pulled to `to` (its own pixels), the opposite side in place.
/// `unit`: screen pixels per sequence pixel. `even`: a shape keeps its proportions.
fn resized(clip: &Clip, handle: Handle, to: [f32; 2], xf: Xf, unit: f32, rel: Frame, even: bool) -> Clip {
    let mut c = clip.clone();
    let (side, size, at) = (handle.side, handle.size, handle.at());
    let anchor = [-at[0], -at[1]];
    let middle: [f32; 2];
    match &mut c.source {
        ClipSource::Shape { kind, style } => {
            let mut new: [f32; 2] = std::array::from_fn(|i| if side[i] == 0.0 { size[i] } else { (to[i] - anchor[i]) * side[i] });
            if *kind != ShapeKind::Line {
                if even {
                    let k = [0, 1].into_iter().filter(|i| side[*i] != 0.0).map(|i| new[i] / size[i].max(1e-3)).fold(0.0f32, f32::max);
                    new = size.map(|s| s * k);
                }
                new = new.map(|v| v.max(1.0));
            }
            new = new.map(f32::round);
            (style.width, style.height) = (new[0], new[1]);
            middle = std::array::from_fn(|i| if side[i] == 0.0 { 0.0 } else { anchor[i] + side[i] * new[i] / 2.0 });
        }
        _ => {
            let way = [at[0] - anchor[0], at[1] - anchor[1]];
            let k = ((to[0] - anchor[0]) * way[0] + (to[1] - anchor[1]) * way[1]) / (way[0] * way[0] + way[1] * way[1]).max(1e-3);
            let old = clip.transform.scale.at(rel as f32);
            let new = ((old * k).clamp(1.0, 1000.0) * 10.0).round() / 10.0;
            c.transform.scale.set_at(rel, new);
            let k = new / old.max(1e-3);
            middle = anchor.map(|a| a * (1.0 - k));
        }
    }
    let (s, cos) = xf.rot.sin_cos();
    let k = xf.k / unit.max(1e-6);
    let by = [(middle[0] * cos - middle[1] * s) * k, (middle[0] * s + middle[1] * cos) * k];
    for (p, by) in [&mut c.transform.pos_x, &mut c.transform.pos_y].into_iter().zip(by) {
        if by != 0.0 {
            p.set_at(rel, ((p.at(rel as f32) + by) * 10.0).round() / 10.0);
        }
    }
    c
}

/// The box an effect's "percent across the clip" goes by, on screen: top left, top right,
/// bottom left. The same box the compositor gives the shader.
fn effect_box(ed: &Editor, frame: Rect, clip: &Clip, rel: f32, hits: &[Hit]) -> Option<[Pos2; 3]> {
    Some(match &clip.source {
        ClipSource::Shape { style, .. } => {
            let (w, h, xf) = (style.width / 2.0, style.height / 2.0, layer_xf(ed, frame, clip, rel));
            [[-w, -h], [w, -h], [-w, h]].map(|q| xf.to_screen(q))
        }
        ClipSource::Color { .. } | ClipSource::Adjustment => [frame.left_top(), frame.right_top(), frame.left_bottom()],
        _ => {
            let o = hits.iter().find(|h| h.clip == clip.id).map(|h| &h.outline).filter(|o| o.len() == 4)?;
            [o[0], o[1], o[3]]
        }
    })
}

/// The lights of a clip's Optical Flares that can be moved on the picture: (effect, place).
fn flare_lights(ed: &Editor, frame: Rect, clip: &Clip, rel: f32, hits: &[Hit]) -> Vec<(Id, Pos2)> {
    use halos_effects::flare::{self, p};
    if !clip.effects.iter().any(|e| e.enabled && e.kind == flare::ID) || ed.picked_mask().is_some() {
        return vec![];
    }
    let Some([o, r, d]) = effect_box(ed, frame, clip, rel, hits) else { return vec![] };
    clip.effects
        .iter()
        .filter(|e| e.enabled && e.kind == flare::ID)
        .map(|e| {
            let v = crate::compositor::values(e, rel);
            (e.id, o + (r - o) * (v[p::X] / 100.0) + (d - o) * (v[p::Y] / 100.0))
        })
        .collect()
}

fn flare_at(ed: &Editor, frame: Rect, clip: &Clip, rel: f32, hits: &[Hit], pos: Pos2) -> Option<(Id, Pos2)> {
    flare_lights(ed, frame, clip, rel, hits).into_iter().rev().find(|(_, at)| at.distance(pos) <= GRAB + 4.0)
}

/// Puts a flare's light at `pos` (one undo step with the rest of the drag).
fn move_flare(ed: &mut Editor, frame: Rect, hits: &[Hit], clip: Id, effect: Id, pos: Pos2, key: u64) {
    use halos_effects::flare::p;
    let Some((t, c)) = ed.seq().find_clip(clip) else { return };
    if t.locked {
        return;
    }
    let mut c = c.clone();
    let rel = (ed.playhead_frame() - c.start).clamp(0, (c.duration - 1).max(0));
    let Some([o, r, d]) = effect_box(ed, frame, &c, rel as f32, hits) else { return };
    let (r, d, q) = (r - o, d - o, pos - o);
    let Some(e) = c.effects.iter_mut().find(|e| e.id == effect && e.params.len() > p::Y) else { return };
    for (i, v) in [(p::X, q.dot(r) / r.length_sq().max(1e-3)), (p::Y, q.dot(d) / d.length_sq().max(1e-3))] {
        e.params[i].set_at(rel, ((v * 1000.0).round() / 10.0).clamp(-100.0, 200.0));
    }
    ed.status = format!("Light {:.0} %, {:.0} %", e.params[p::X].at(rel as f32), e.params[p::Y].at(rel as f32));
    ed.edit_merging(Edit::ReplaceClip { clip: c }, Some(key));
}

/// The pointer over a handle: an arrow along the way it pulls.
fn resize_cursor(h: Handle, xf: Xf) -> egui::CursorIcon {
    use egui::CursorIcon as C;
    let d = xf.to_screen(h.at()) - xf.center;
    let d = if h.side[0] == 0.0 || h.side[1] == 0.0 { Vec2::angled(h.side[1].atan2(h.side[0]) + xf.rot) } else { d.normalized() };
    let eighth = (d.y.atan2(d.x) / std::f32::consts::FRAC_PI_4).round() as i32;
    // A wide box's corners still get the slanted arrow.
    let slanted = h.side[0] != 0.0 && h.side[1] != 0.0 && xf.rot.abs() < 0.2;
    match eighth.rem_euclid(4) {
        _ if slanted => if h.side[0] * h.side[1] > 0.0 { C::ResizeNwSe } else { C::ResizeNeSw },
        0 => C::ResizeHorizontal,
        1 => C::ResizeNwSe,
        2 => C::ResizeVertical,
        _ => C::ResizeNeSw,
    }
}

/// Text being typed with the text tool, before it becomes (or updates) a title.
#[derive(Clone)]
pub struct TextDraft {
    /// The title being edited, or `None` for a new one.
    pub clip: Option<Id>,
    /// Center of the text, in sequence pixels from the frame center.
    pub pos: [f32; 2],
    pub text: String,
    /// Frames left to ask for keyboard focus (asked for twice, so it sticks).
    pub focus: u8,
}

/// The selected clip if it can be edited on the canvas: (clip, rel frame).
pub fn editable_selected(ed: &Editor) -> Option<(Clip, Frame)> {
    let id = ed.single_selected()?;
    let (t, c) = ed.seq().find_clip(id)?;
    if t.kind != TrackKind::Video || t.locked {
        return None;
    }
    let at = ed.playhead_frame();
    if at < c.start || at >= c.end() {
        return None;
    }
    Some((c.clone(), at - c.start))
}

pub fn fresh_key(ui: &egui::Ui) -> u64 {
    egui::Id::unique(("canvas_edit", ui.input(|i| i.time).to_bits())).value()
}

/// The mask point under `pos` on the selected clip: (mask, point index).
fn point_at(ed: &Editor, frame: Rect, clip: &Clip, rel: Frame, pos: Pos2) -> Option<(Id, usize)> {
    let xf = layer_xf(ed, frame, clip, rel as f32);
    clip.masks.iter().rev().find_map(|m| {
        let path = m.path.at(rel as f32);
        path.points.iter().position(|pt| xf.to_screen(pt.pos).distance(pos) <= GRAB).map(|i| (m.id, i))
    })
}

/// The closed or open mask whose line passes under `pos`.
fn mask_line_at(ed: &Editor, frame: Rect, clip: &Clip, rel: Frame, pos: Pos2) -> Option<Id> {
    let xf = layer_xf(ed, frame, clip, rel as f32);
    clip.masks.iter().rev().find_map(|m| {
        if m.roto.is_some() {
            return crate::panels::roto::on_line(clip, m, rel as f32, xf, pos).then_some(m.id);
        }
        let path = m.path.at(rel as f32);
        let mut pts: Vec<Pos2> = path.flatten(CURVE_STEPS).into_iter().map(|q| xf.to_screen(q)).collect();
        if path.closed && let Some(&first) = pts.first() {
            pts.push(first);
        }
        pts.windows(2)
            .any(|s| {
                let (a, b) = (s[0], s[1]);
                let ab = b - a;
                let t = ((pos - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
                (a + ab * t).distance(pos) <= GRAB
            })
            .then_some(m.id)
    })
}

/// The mask line under `pos`: (mask, piece, t along the piece).
fn mask_segment_at(ed: &Editor, frame: Rect, clip: &Clip, rel: Frame, pos: Pos2) -> Option<(Id, usize, f32)> {
    let xf = layer_xf(ed, frame, clip, rel as f32);
    clip.masks.iter().rev().find_map(|m| {
        let path = m.path.at(rel as f32);
        let mut best: Option<(usize, f32, f32)> = None;
        for seg in 0..path.segments() {
            for k in 0..=64 {
                let t = k as f32 / 64.0;
                let d = xf.to_screen(path.point_on(seg, t)).distance(pos);
                if best.is_none_or(|b| d < b.2) {
                    best = Some((seg, t, d));
                }
            }
        }
        // Refine t around the best sample.
        let (seg, mut t, d) = best?;
        if d > GRAB {
            return None;
        }
        let mut step = 1.0 / 64.0;
        for _ in 0..12 {
            step /= 2.0;
            let dist = |t: f32| xf.to_screen(path.point_on(seg, t.clamp(0.0, 1.0))).distance(pos);
            for c in [t - step, t + step] {
                if dist(c) < dist(t) {
                    t = c.clamp(0.0, 1.0);
                }
            }
        }
        // Too close to an existing point: that's the point, not the line.
        (t > 0.01 && t < 0.99).then_some((m.id, seg, t))
    })
}

/// Deletes point `i` of the picked mask (in every keyframe).
fn delete_mask_point(ed: &mut Editor, i: usize) {
    let Some((clip, mask)) = ed.selected_mask else { return };
    let Some((_, c)) = ed.seq().find_clip(clip) else { return };
    let mut c = c.clone();
    let Some(m) = c.masks.iter_mut().find(|x| x.id == mask) else { return };
    if m.path.at(0.0).points.len() <= 2 {
        ed.status = "A mask needs at least two points".into();
        return;
    }
    m.path.edit_all(|p| {
        p.remove(i);
    });
    ed.edit(Edit::ReplaceClip { clip: c });
    ed.status = "Point deleted".into();
}

/// Changes one mask of `clip` at `rel` through `f` and records it as an edit.
fn edit_mask(ed: &mut Editor, mut clip: Clip, mask: Id, rel: Frame, key: u64, f: impl FnOnce(&mut BezierPath)) {
    let Some(m) = clip.masks.iter_mut().find(|m| m.id == mask) else { return };
    let mut path = m.path.at(rel as f32);
    f(&mut path);
    m.path.set_at(rel, path);
    ed.edit_merging(Edit::ReplaceClip { clip }, Some(key));
}

/// Handles presses, drags and releases on the picture for the current tool.
pub fn interact(ui: &mut egui::Ui, ed: &mut Editor, frame: Rect, resp: &egui::Response, hits: &[Hit]) {
    if ed.canvas_tool == CanvasTool::Roto {
        return crate::panels::roto::interact(ui, ed, frame, resp);
    }
    let (pressed, released, shift) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_released(), i.modifiers.shift));
    let pointer = ui.input(|i| i.pointer.interact_pos());

    // Enter closes the mask being drawn.
    if ed.pen.is_some() && !ui.ctx().egui_wants_keyboard_input() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        finish_pen(ed);
    }
    if pressed && resp.hovered() && let Some(pos) = pointer {
        press(ui, ed, frame, hits, pos);
    }
    // An effect dragged from the Effects list: outline the layer under the pointer, and
    // add the effect to it when dropped.
    if egui::DragAndDrop::has_payload_of_type::<crate::panels::browser::EffectDrag>(ui.ctx())
        && resp.contains_pointer()
        && let Some(pos) = ui.input(|i| i.pointer.hover_pos())
        && let Some(h) = hits.iter().rev().find(|h| h.contains(pos))
    {
        ui.painter().add(egui::Shape::closed_line(h.outline.clone(), Stroke::new(2.0, theme::ACCENT)));
        if let Some(fx) = resp.dnd_release_payload::<crate::panels::browser::EffectDrag>() {
            crate::panels::browser::drop_effect(ed, h.clip, fx.0);
        }
    }
    // Right-click a mask's point: its menu (delete the point or the mask). Right-click
    // a mask's line: a new point there.
    let menu_point = egui::Id::unique("canvas_mask_menu_point");
    let mut open_menu = false;
    if resp.secondary_clicked()
        && let Some(pos) = pointer
        && let Some((clip, rel)) = editable_selected(ed)
    {
        if let Some((m, i)) = point_at(ed, frame, &clip, rel, pos) {
            ed.selected_mask = Some((clip.id, m));
            ui.data_mut(|d| d.insert_temp(menu_point, i));
            open_menu = true;
        } else if let Some((m, seg, t)) = mask_segment_at(ed, frame, &clip, rel, pos) {
            ed.selected_mask = Some((clip.id, m));
            let mut c = clip.clone();
            if let Some(mask) = c.masks.iter_mut().find(|x| x.id == m) {
                // Every keyframe gets the point, so the path still morphs point by point.
                mask.path.edit_all(|p| {
                    p.split(seg, t);
                });
                ed.edit(Edit::ReplaceClip { clip: c });
                ed.status = "Point added".into();
            }
        }
    }
    let open = if open_menu { Some(egui::SetOpenCommand::Bool(true)) } else if resp.secondary_clicked() { Some(egui::SetOpenCommand::Bool(false)) } else { None };
    egui::Popup::context_menu(resp).open_memory(open).show(|ui| {
        let point = ui.data(|d| d.get_temp::<usize>(menu_point));
        if let Some(i) = point
            && ui.button(format!("{}  Delete Point", icon::MINUS_CIRCLE)).clicked()
        {
            ui.close();
            delete_mask_point(ed, i);
        }
        if crate::panels::inspector::mask_menu(ui) {
            ed.delete_picked_mask();
        }
    });
    if let (Some(drag), Some(pos)) = (ed.canvas_drag.clone(), pointer)
        && resp.dragged()
    {
        match drag {
            CanvasDrag::MoveFlare { clip, effect, grab, key } => move_flare(ed, frame, hits, clip, effect, pos + grab, key),
            drag => dragging(ed, frame, drag, pos, shift),
        }
    }
    if ed.canvas_tool == CanvasTool::Text
        && resp.clicked()
        && ed.text_draft.is_none()
        && let Some(pos) = pointer
    {
        text_click(ed, frame, hits, pos);
    }
    if released {
        if let (Some(CanvasDrag::DrawShape { start }), Some(pos)) = (ed.canvas_drag.clone(), pointer) {
            finish_shape(ed, frame, start, pos, shift);
        }
        ed.canvas_drag = None;
    }
    // Double-click the picture (select tool) to enter fullscreen.
    if ed.canvas_tool == CanvasTool::Select && resp.double_clicked() && ed.canvas_drag.is_none() {
        ed.fullscreen = true;
    }
    match ed.canvas_tool {
        CanvasTool::Pen if resp.hovered() => pen_cursor(ui, pointer),
        CanvasTool::Shape if resp.hovered() => ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair),
        CanvasTool::Text if resp.hovered() => ui.ctx().set_cursor_icon(egui::CursorIcon::Text),
        CanvasTool::Select => {
            let over = match &ed.canvas_drag {
                Some(CanvasDrag::Resize { handle, xf, .. }) => Some((*handle, *xf)),
                None if resp.hovered() && !ed.playing => pointer.and_then(|pos| {
                    let (clip, rel) = editable_selected(ed)?;
                    handle_at(ed, frame, &clip, rel, hits, pos)
                }),
                _ => None,
            };
            let light = match &ed.canvas_drag {
                Some(CanvasDrag::MoveFlare { .. }) => true,
                None if resp.hovered() && !ed.playing => pointer.is_some_and(|pos| editable_selected(ed).is_some_and(|(c, rel)| flare_at(ed, frame, &c, rel as f32, hits, pos).is_some())),
                _ => false,
            };
            if light {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
            } else if let Some((h, xf)) = over {
                ui.ctx().set_cursor_icon(resize_cursor(h, xf));
            }
        }
        _ => {}
    }
}

/// The pen tool's pointer: the same pen nib as its Tray button, tip at the pointer.
fn pen_cursor(ui: &egui::Ui, pointer: Option<Pos2>) {
    let Some(pos) = ui.ctx().pointer_hover_pos().or(pointer) else { return };
    ui.ctx().set_cursor_icon(egui::CursorIcon::None);
    const SIZE: f32 = 20.0;
    let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("pen_cursor")));
    let font = egui::FontId::proportional(SIZE);
    // The nib's tip is the glyph's bottom-left corner.
    let galley = p.layout_no_wrap(icon::PEN_NIB.to_string(), font, Color32::WHITE);
    let at = pos + vec2(-0.12 * SIZE, -0.88 * SIZE) - vec2(0.0, (galley.size().y - SIZE) / 2.0);
    for d in [vec2(-1.0, 0.0), vec2(1.0, 0.0), vec2(0.0, -1.0), vec2(0.0, 1.0)] {
        p.galley_with_override_text_color(at + d, galley.clone(), Color32::BLACK);
    }
    p.galley(at, galley, Color32::WHITE);
}

fn press(ui: &egui::Ui, ed: &mut Editor, frame: Rect, hits: &[Hit], pos: Pos2) {
    let key = fresh_key(ui);
    // Grabbing a mask point works with the select and pen tools.
    if matches!(ed.canvas_tool, CanvasTool::Select | CanvasTool::Pen)
        && let Some((clip, rel)) = editable_selected(ed)
    {
        // Pen: clicking the first point of the path being drawn closes it.
        if ed.canvas_tool == CanvasTool::Pen
            && let Some((pc, pm)) = ed.pen
            && pc == clip.id
        {
            let path = clip.masks.iter().find(|m| m.id == pm).map(|m| m.path.at(rel as f32));
            let xf = layer_xf(ed, frame, &clip, rel as f32);
            if let Some(path) = path
                && path.points.len() >= 3
                && xf.to_screen(path.points[0].pos).distance(pos) <= GRAB
            {
                edit_mask(ed, clip, pm, rel, key, |p| p.closed = true);
                ed.pen = None;
                ed.status = "Mask closed — only what's inside it shows".into();
                return;
            }
        }
        if ed.canvas_tool == CanvasTool::Select
            && !ed.playing
            && let Some((effect, at)) = flare_at(ed, frame, &clip, rel as f32, hits, pos)
        {
            ed.canvas_drag = Some(CanvasDrag::MoveFlare { clip: clip.id, effect, grab: at - pos, key });
            return;
        }
        if let Some((mask, point)) = point_at(ed, frame, &clip, rel, pos) {
            ed.selected_mask = Some((clip.id, mask));
            ed.canvas_drag = Some(CanvasDrag::MovePoint { clip: clip.id, mask, point, key });
            return;
        }
        // Clicking a mask's line picks the mask.
        if ed.canvas_tool == CanvasTool::Select
            && let Some(mask) = mask_line_at(ed, frame, &clip, rel, pos)
        {
            ed.selected_mask = Some((clip.id, mask));
            return;
        }
        // The outline of the selected clip: resize it.
        if ed.canvas_tool == CanvasTool::Select
            && let Some((handle, xf)) = handle_at(ed, frame, &clip, rel, hits, pos)
        {
            let (q, at) = (xf.to_layer(pos), handle.at());
            // Along a side only the distance from it counts.
            let grab = std::array::from_fn(|i| if handle.side[i] == 0.0 { 0.0 } else { at[i] - q[i] });
            ed.canvas_drag = Some(CanvasDrag::Resize { clip: Box::new(clip), handle, grab, xf, key });
            return;
        }
    }
    match ed.canvas_tool {
        CanvasTool::Select => {
            // Topmost clip under the pointer.
            match hits.iter().rev().find(|h| h.contains(pos)) {
                Some(h) => {
                    if !ed.is_selected(h.clip) {
                        ed.select_only(h.clip);
                    }
                    ed.selected_mask = None;
                    let Some((_, c)) = ed.seq().find_clip(h.clip) else { return };
                    let rel = (ed.playhead_frame() - c.start) as f32;
                    let from = [c.transform.pos_x.at(rel), c.transform.pos_y.at(rel)];
                    ed.canvas_drag = Some(CanvasDrag::MoveClip { clip: h.clip, start: to_seq(ed, frame, pos), from, key });
                }
                None => {
                    ed.selection.clear();
                    ed.selected_mask = None;
                }
            }
        }
        CanvasTool::Pen => pen_press(ed, frame, pos, key),
        CanvasTool::Shape => ed.canvas_drag = Some(CanvasDrag::DrawShape { start: to_seq(ed, frame, pos) }),
        // Text opens on release (see `interact`): opening it on press would lose the
        // keyboard focus as the click finishes.
        CanvasTool::Text | CanvasTool::Roto => {}
    }
}

/// Text tool click: clicking a title edits it; anywhere else starts a new one.
fn text_click(ed: &mut Editor, frame: Rect, hits: &[Hit], pos: Pos2) {
    let title = hits.iter().rev().find(|h| h.contains(pos)).and_then(|h| {
        let (_, c) = ed.seq().find_clip(h.clip)?;
        match &c.source {
            ClipSource::Title { text, .. } => {
                let rel = (ed.playhead_frame() - c.start) as f32;
                Some((c.id, [c.transform.pos_x.at(rel), c.transform.pos_y.at(rel)], text.clone()))
            }
            _ => None,
        }
    });
    ed.text_draft = Some(match title {
        Some((id, p, text)) => TextDraft { clip: Some(id), pos: p, text, focus: 2 },
        None => TextDraft { clip: None, pos: to_seq(ed, frame, pos), text: String::new(), focus: 2 },
    });
}

fn pen_press(ed: &mut Editor, frame: Rect, pos: Pos2, key: u64) {
    let Some((mut clip, rel)) = editable_selected(ed) else {
        ed.status = "Select a clip on the timeline (at the playhead) to draw a mask on it".into();
        return;
    };
    let xf = layer_xf(ed, frame, &clip, rel as f32);
    let pt = PathPoint { pos: xf.to_layer(pos), handle_in: [0.0; 2], handle_out: [0.0; 2] };
    match ed.pen.filter(|(c, m)| *c == clip.id && clip.masks.iter().any(|x| x.id == *m)) {
        // Next point of the path being drawn. Added to every keyframe of the path, so
        // they keep the same number of points.
        Some((_, mask)) => {
            let m = clip.masks.iter_mut().find(|m| m.id == mask).expect("checked above");
            let n = m.path.at(rel as f32).points.len();
            m.path.edit_all(|p| p.points.push(pt));
            ed.edit_merging(Edit::ReplaceClip { clip: clip.clone() }, Some(key));
            ed.selected_mask = Some((clip.id, mask));
            ed.canvas_drag = Some(CanvasDrag::PenHandle { clip: clip.id, mask, point: n, key });
        }
        // First point of a new mask.
        None => {
            let mut m = Mask::new(format!("Mask {}", clip.masks.len() + 1));
            m.path.path = BezierPath { points: vec![pt], closed: false };
            let mask = m.id;
            clip.masks.push(m);
            let id = clip.id;
            ed.edit_merging(Edit::ReplaceClip { clip }, Some(key));
            ed.pen = Some((id, mask));
            ed.selected_mask = Some((id, mask));
            ed.canvas_drag = Some(CanvasDrag::PenHandle { clip: id, mask, point: 0, key });
            ed.status = "Click to add points, drag to curve, click the first point (or Enter) to close the mask".into();
        }
    }
}

fn dragging(ed: &mut Editor, frame: Rect, drag: CanvasDrag, pos: Pos2, shift: bool) {
    match drag {
        CanvasDrag::MoveClip { clip, start, from, key } => {
            let Some((_, c)) = ed.seq().find_clip(clip) else { return };
            let mut c = c.clone();
            let rel = (ed.playhead_frame() - c.start).clamp(0, (c.duration - 1).max(0));
            let now = to_seq(ed, frame, pos);
            let (mut dx, mut dy) = (now[0] - start[0], now[1] - start[1]);
            // Shift: move straight across or straight up/down.
            if shift {
                if dx.abs() > dy.abs() {
                    dy = 0.0;
                } else {
                    dx = 0.0;
                }
            }
            c.transform.pos_x.set_at(rel, (from[0] + dx).round());
            c.transform.pos_y.set_at(rel, (from[1] + dy).round());
            ed.edit_merging(Edit::ReplaceClip { clip: c }, Some(key));
        }
        CanvasDrag::MovePoint { clip, mask, point, key } | CanvasDrag::PenHandle { clip, mask, point, key } => {
            let Some((t, c)) = ed.seq().find_clip(clip) else { return };
            if t.locked {
                return;
            }
            let c = c.clone();
            let rel = (ed.playhead_frame() - c.start).clamp(0, (c.duration - 1).max(0));
            let xf = layer_xf(ed, frame, &c, rel as f32);
            let q = xf.to_layer(pos);
            let handle = matches!(drag, CanvasDrag::PenHandle { .. });
            edit_mask(ed, c, mask, rel, key, |p| {
                let Some(pt) = p.points.get_mut(point) else { return };
                if handle {
                    // Smooth point: both handles in line, the outgoing one under the pointer.
                    pt.handle_out = [q[0] - pt.pos[0], q[1] - pt.pos[1]];
                    pt.handle_in = [-pt.handle_out[0], -pt.handle_out[1]];
                } else {
                    pt.pos = q;
                }
            });
        }
        CanvasDrag::Resize { clip, handle, grab, xf, key } => {
            if ed.seq().find_clip(clip.id).is_none_or(|(t, _)| t.locked) {
                return;
            }
            let rel = (ed.playhead_frame() - clip.start).clamp(0, (clip.duration - 1).max(0));
            let q = xf.to_layer(pos);
            let new = resized(&clip, handle, [q[0] + grab[0], q[1] + grab[1]], xf, px(ed, frame), rel, shift);
            ed.status = match &new.source {
                ClipSource::Shape { style, .. } => format!("{:.0} × {:.0}", style.width.abs(), style.height.abs()),
                _ => format!("{:.1} %", new.transform.scale.at(rel as f32)),
            };
            ed.edit_merging(Edit::ReplaceClip { clip: new }, Some(key));
        }
        CanvasDrag::MoveFlare { .. } | CanvasDrag::DrawShape { .. } => {}
    }
}

/// The box of a shape being drawn from `start` to the pointer: (center, width, height).
fn shape_box(start: [f32; 2], end: [f32; 2], kind: ShapeKind, shift: bool) -> ([f32; 2], f32, f32) {
    let (mut w, mut h) = (end[0] - start[0], end[1] - start[1]);
    // Shift: squares, circles, regular shapes (lines snap to 45°).
    if shift {
        if kind == ShapeKind::Line {
            let a = h.atan2(w);
            let snapped = (a / std::f32::consts::FRAC_PI_4).round() * std::f32::consts::FRAC_PI_4;
            let len = w.hypot(h);
            (w, h) = (len * snapped.cos(), len * snapped.sin());
        } else {
            let s = w.abs().max(h.abs());
            (w, h) = (s * w.signum(), s * h.signum());
        }
    }
    let center = [start[0] + w / 2.0, start[1] + h / 2.0];
    if kind == ShapeKind::Line { (center, w, h) } else { (center, w.abs(), h.abs()) }
}

fn finish_shape(ed: &mut Editor, frame: Rect, start: [f32; 2], pos: Pos2, shift: bool) {
    let kind = ed.shape_kind;
    let end = to_seq(ed, frame, pos);
    let (mut center, mut w, mut h) = shape_box(start, end, kind, shift);
    // A click without dragging: a default-sized shape centered there.
    if w.abs().max(h.abs()) < 4.0 {
        let s = ed.seq().height as f32 * 0.3;
        (center, w, h) = (start, s, if kind == ShapeKind::Line { 0.0 } else { s });
    }
    let mut clip = Clip::new(kind.label(), ClipSource::Shape { kind, style: ShapeStyle::new(kind, w, h) }, 0, 0);
    clip.transform.pos_x = center[0].round().into();
    clip.transform.pos_y = center[1].round().into();
    add_layer_clip(ed, clip);
}

/// Puts a new graphic (shape, title, solid) at the playhead on the topmost video track
/// that has room for it, adding a track on top if none does. One undo step.
pub fn add_layer_clip(ed: &mut Editor, mut clip: Clip) -> bool {
    let rate = ed.seq().rate;
    clip.start = ed.playhead_frame();
    clip.duration = rate.seconds_to_frames(5.0);
    let free = ed
        .seq()
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Video)
        .rev()
        .find(|t| !t.locked && t.is_free(clip.start, clip.duration, None))
        .map(|t| t.id);
    let id = clip.id;
    let edit = match free {
        Some(track) => Edit::AddClip { track, clip },
        None => {
            let index = ed.seq().tracks.iter().filter(|t| t.kind == TrackKind::Video).count();
            let track = Track::new(TrackKind::Video, "V0");
            let tid = track.id;
            Edit::Batch(vec![Edit::InsertTrack { track, index }, Edit::AddClip { track: tid, clip }])
        }
    };
    if ed.edit(edit) {
        ed.select_only(id);
        let name = ed.seq().find_clip(id).map(|(t, c)| format!("Added {} on {}", c.name, t.name)).unwrap_or_default();
        ed.status = name;
        true
    } else {
        false
    }
}

/// Ends pen drawing: a path with 3+ points is closed, a shorter one is dropped.
pub fn finish_pen(ed: &mut Editor) {
    let Some((clip_id, mask)) = ed.pen.take() else { return };
    let Some((_, c)) = ed.seq().find_clip(clip_id) else { return };
    let mut c = c.clone();
    let Some(i) = c.masks.iter().position(|m| m.id == mask) else { return };
    let rel = (ed.playhead_frame() - c.start).clamp(0, (c.duration - 1).max(0));
    if c.masks[i].path.at(rel as f32).points.len() >= 3 {
        c.masks[i].path.edit_all(|p| p.closed = true);
        ed.status = "Mask closed".into();
    } else {
        c.masks.remove(i);
        ed.status = "Mask needs at least 3 points — removed".into();
    }
    ed.edit(Edit::ReplaceClip { clip: c });
}

/// Selection outlines, mask paths and handles, and tool previews over the picture.
pub fn overlay(ui: &mut egui::Ui, ed: &mut Editor, frame: Rect, area: Rect, hits: &[Hit]) {
    let p = ui.painter_at(area);
    let pointer = ui.input(|i| i.pointer.hover_pos());
    // Selected clip: its bounds (graphics) and its masks.
    if let Some(id) = ed.single_selected()
        && let Some((t, c)) = ed.seq().find_clip(id)
        && t.kind == TrackKind::Video
    {
        let at = ed.playhead_frame();
        if at >= c.start && at < c.end() {
            let rel = (at - c.start) as f32;
            if let Some(h) = hits.iter().find(|h| h.clip == id)
                && !matches!(c.source, ClipSource::Color { .. })
                && ed.picked_mask().is_none()
            {
                // Exactly around what's drawn.
                let stroke = Stroke::new(1.5, theme::ACCENT);
                if h.closed {
                    p.add(egui::Shape::closed_line(h.outline.clone(), stroke));
                } else {
                    p.add(egui::Shape::line(h.outline.clone(), stroke));
                }
                if ed.canvas_tool == CanvasTool::Select && !t.locked {
                    let xf = layer_xf(ed, frame, c, rel);
                    for h in handles(c, xf, hits) {
                        let r = Rect::from_center_size(xf.to_screen(h.at()), vec2(7.0, 7.0));
                        p.rect(r, CornerRadius::same(1), Color32::WHITE, Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Outside);
                    }
                }
            }
            let xf = layer_xf(ed, frame, c, rel);
            for m in &c.masks {
                if m.roto.is_some() {
                    // With its own tool it is drawn in full, below.
                    if ed.canvas_tool != CanvasTool::Roto && ed.picked_mask().is_some_and(|(_, pm)| pm == m.id) {
                        crate::panels::roto::thin(&p, c, m, rel, xf, Stroke::new(1.5, Color32::from_rgb(255, 214, 10)));
                    }
                    continue;
                }
                let path = m.path.at(rel);
                let pts: Vec<Pos2> = path.flatten(CURVE_STEPS).into_iter().map(|q| xf.to_screen(q)).collect();
                // The picked mask is drawn bolder; the others fade while one is picked.
                let picked = ed.picked_mask().map(|(_, pm)| pm);
                let stroke = match picked {
                    Some(pm) if pm == m.id => Stroke::new(2.5, Color32::from_rgb(255, 214, 10)),
                    Some(_) => Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 214, 10, 120)),
                    None => Stroke::new(1.5, Color32::from_rgb(255, 214, 10)),
                };
                if path.closed {
                    p.add(egui::Shape::closed_line(pts, stroke));
                } else {
                    p.add(egui::Shape::line(pts, stroke));
                    // Rubber band from the last point to the pointer while drawing.
                    if ed.pen.is_some_and(|(_, pm)| pm == m.id)
                        && ed.canvas_tool == CanvasTool::Pen
                        && let (Some(last), Some(ptr)) = (path.points.last(), pointer)
                        && frame.expand(20.0).contains(ptr)
                    {
                        p.line_segment([xf.to_screen(last.pos), ptr], Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 214, 10, 140)));
                    }
                }
                for (i, pt) in path.points.iter().enumerate() {
                    let s = xf.to_screen(pt.pos);
                    for h in [pt.handle_in, pt.handle_out] {
                        if h != [0.0; 2] {
                            let hs = xf.to_screen([pt.pos[0] + h[0], pt.pos[1] + h[1]]);
                            p.line_segment([s, hs], Stroke::new(1.0, Color32::from_white_alpha(150)));
                            p.circle_filled(hs, 2.5, Color32::WHITE);
                        }
                    }
                    let hot = pointer.is_some_and(|q| q.distance(s) <= GRAB);
                    let r = if hot || i == 0 { 4.5 } else { 3.5 };
                    p.rect_filled(Rect::from_center_size(s, vec2(r * 2.0, r * 2.0)), CornerRadius::ZERO, if hot { Color32::WHITE } else { Color32::from_rgb(255, 214, 10) });
                }
            }
        }
    }
    // The light of an Optical Flare: a small ring to drag.
    if ed.canvas_tool == CanvasTool::Select
        && let Some((c, rel)) = editable_selected(ed)
    {
        for (id, at) in flare_lights(ed, frame, &c, rel as f32, hits) {
            let held = matches!(&ed.canvas_drag, Some(CanvasDrag::MoveFlare { effect, .. }) if *effect == id);
            let r = if held || pointer.is_some_and(|q| q.distance(at) <= GRAB + 4.0) { 8.0 } else { 6.5 };
            // Dark around light: it shows on the bright light and on a dark picture.
            p.circle_stroke(at, r, Stroke::new(3.5, Color32::from_black_alpha(170)));
            p.circle_stroke(at, r, Stroke::new(1.5, Color32::WHITE));
            p.circle_filled(at, 2.5, Color32::from_black_alpha(170));
            p.circle_filled(at, 1.5, Color32::WHITE);
        }
    }
    if ed.canvas_tool == CanvasTool::Roto {
        crate::panels::roto::overlay(ui, ed, &p, frame, area);
    }
    // Shape being drawn.
    if let (Some(CanvasDrag::DrawShape { start }), Some(ptr)) = (&ed.canvas_drag, pointer) {
        let shift = ui.input(|i| i.modifiers.shift);
        let kind = ed.shape_kind;
        let (center, w, h) = shape_box(*start, to_seq(ed, frame, ptr), kind, shift);
        let k = px(ed, frame);
        let xf = Xf { center: frame.center() + vec2(center[0], center[1]) * k, k, rot: 0.0 };
        let mut style = ShapeStyle::new(kind, w, h);
        style.fill_color = [255, 255, 255, 90];
        style.stroke_width = 1.5 / k;
        style.stroke_color = [255, 255, 255, 230];
        paint_shape(&p, kind, &style, xf, 1.0);
    }
    text_draft_ui(ui, ed, frame);
}

/// The text box typed into with the text tool, drawn where the text goes.
fn text_draft_ui(ui: &mut egui::Ui, ed: &mut Editor, frame: Rect) {
    let Some(mut d) = ed.text_draft.take() else { return };
    let k = px(ed, frame);
    let center = frame.center() + vec2(d.pos[0], d.pos[1]) * k;
    let size = (TitleStyle::default().size * k * ed.seq().height as f32 / 1080.0).clamp(12.0, 96.0);
    let width = (frame.width() * 0.8).max(120.0);
    let rect = Rect::from_center_size(center, vec2(width, size * 1.5));
    let out = egui::TextEdit::singleline(&mut d.text)
        .font(FontId::proportional(size))
        .hint_text("Type text")
        .align(Align2::CENTER_CENTER)
        .background_color(Color32::from_black_alpha(140))
        .desired_width(width)
        .show(&mut ui.new_child(egui::UiBuilder::new().max_rect(rect)));
    let r = out.response.response;
    if d.focus > 0 {
        d.focus -= 1;
        r.request_focus();
    }
    if r.lost_focus() {
        let cancel = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if !cancel {
            commit_text(ed, d);
        }
        return;
    }
    ed.text_draft = Some(d);
}

fn commit_text(ed: &mut Editor, d: TextDraft) {
    let text = d.text.trim().to_string();
    match d.clip {
        Some(id) => {
            let Some((_, c)) = ed.seq().find_clip(id) else { return };
            if text.is_empty() {
                ed.edit(Edit::RemoveClip { clip: id });
                ed.status = "Removed empty text".into();
                return;
            }
            let mut c = c.clone();
            if let ClipSource::Title { text: t, .. } = &mut c.source {
                if *t == text {
                    return;
                }
                *t = text.clone();
            }
            c.name = text;
            ed.edit(Edit::ReplaceClip { clip: c });
        }
        None if text.is_empty() => {}
        None => {
            let mut clip = Clip::new(text.clone(), ClipSource::Title { text, style: TitleStyle::default() }, 0, 0);
            clip.transform.pos_x = d.pos[0].round().into();
            clip.transform.pos_y = d.pos[1].round().into();
            add_layer_clip(ed, clip);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    fn mesh_area(m: &egui::Mesh) -> f32 {
        m.indices
            .chunks_exact(3)
            .map(|t| {
                let (a, b, c) = (m.vertices[t[0] as usize].pos, m.vertices[t[1] as usize].pos, m.vertices[t[2] as usize].pos);
                ((b - a).x * (c - a).y - (b - a).y * (c - a).x).abs() / 2.0
            })
            .sum()
    }

    #[test]
    fn linear_gradient_runs_from_start_to_end_color() {
        let mut style = ShapeStyle::new(ShapeKind::Rectangle, 100.0, 50.0);
        style.fill_kind = FillKind::Linear;
        style.fill_color = [255, 0, 0, 255];
        style.fill_color2 = [0, 0, 255, 255];
        let xf = Xf { center: pos2(0.0, 0.0), k: 1.0, rot: 0.0 };
        let mut out = Vec::new();
        shape_layer(&mut out, ShapeKind::Rectangle, &style, xf, 1.0, None, Rect::from_min_max(pos2(-500.0, -500.0), pos2(500.0, 500.0)), None);
        let egui::Shape::Mesh(m) = &out[0] else { panic!("fill is a mesh") };
        // The edges (x = ±50) carry the start and end colors.
        let near = |a: Color32, b: Color32| a.to_array().iter().zip(b.to_array()).all(|(x, y)| x.abs_diff(y) <= 6);
        for v in m.vertices.iter().filter(|v| v.pos.x.abs() >= 49.0 && v.color.a() == 255) {
            assert!(near(v.color, if v.pos.x < 0.0 { Color32::RED } else { Color32::BLUE }), "{:?} at {:?}", v.color, v.pos);
        }
        // Without its texture yet, a picture fill shows the plain color.
        style.fill_kind = FillKind::Media;
        out.clear();
        shape_layer(&mut out, ShapeKind::Rectangle, &style, xf, 1.0, None, Rect::from_min_max(pos2(-500.0, -500.0), pos2(500.0, 500.0)), None);
        let egui::Shape::Mesh(m) = &out[0] else { panic!("fill is a mesh") };
        assert!(m.vertices.iter().filter(|v| v.color.a() == 255).all(|v| v.color == Color32::RED));
    }

    #[test]
    fn title_box_takes_shape_fills() {
        // A title on a red-to-blue gradient box, no in/out animation.
        let ctx = egui::Context::default();
        let mut ed = editor();
        let style = TitleStyle {
            background: true,
            background_fill: FillKind::Linear,
            background_color: [255, 0, 0, 255],
            background_color2: [0, 0, 255, 255],
            background_padding: 40.0,
            anim_in: halos_core::TitleAnim::None,
            anim_out: halos_core::TitleAnim::None,
            ..Default::default()
        };
        let clip = Clip::new("t", ClipSource::Title { text: "Hi".into(), style }, 0, 100);
        let track = ed.seq().tracks[0].id;
        ed.edit(Edit::AddClip { track, clip });
        let mut hits = Vec::new();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 600.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 540.0));
            hits = paint_frame(&ui.painter_at(area), area, &ed);
        });
        out.textures_delta.clear();
        fn meshes(s: &egui::Shape, out: &mut Vec<egui::Mesh>) {
            match s {
                egui::Shape::Mesh(m) => out.push((**m).clone()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| meshes(s, out)),
                _ => {}
            }
        }
        let mut ms = Vec::new();
        out.shapes.iter().for_each(|c| meshes(&c.shape, &mut ms));
        let colors: Vec<Color32> = ms.iter().flat_map(|m| m.vertices.iter().map(|v| v.color)).filter(|c| c.a() == 255).collect();
        assert!(colors.iter().any(|c| c.r() > 200 && c.b() < 60), "red end of the box");
        assert!(colors.iter().any(|c| c.b() > 200 && c.r() < 60), "blue end of the box");
        // Clicking anywhere on the box picks the title.
        let h = hits.iter().find(|h| ed.seq().find_clip(h.clip).is_some_and(|(_, c)| c.name == "t")).expect("title hit");
        assert!(h.rect.height() > 40.0 * 540.0 / 1080.0, "the hit covers the box, not just the text: {:?}", h.rect);
    }

    fn cover_of(path: &[Pos2], invert: bool, feather: f32, bounds: Rect) -> Vec<MaskTri> {
        let mut m = Mask::new("m");
        m.invert = invert;
        let sm = ScreenMask { rings: vec![ScreenRing::of(path.to_vec())], invert: m.invert, mask: Some(&m), feather };
        mask_cover(&[sm], bounds)
    }

    #[test]
    fn rotoscopes_have_holes_and_edges_of_different_softness() {
        let bounds = Rect::from_min_max(pos2(0.0, 0.0), pos2(200.0, 200.0));
        let sq = |a: f32, b: f32| vec![pos2(a, a), pos2(b, a), pos2(b, b), pos2(a, b)];
        let all = sq(0.0, 200.0);
        let mesh = polygon_mesh(&all, Color32::WHITE).unwrap();
        let area = |soft: f32, invert: bool| {
            let rings = vec![ScreenRing { path: sq(50.0, 150.0), soft: vec![soft; 4], hole: false }, ScreenRing { path: sq(90.0, 110.0), soft: vec![soft; 4], hole: true }];
            let cut = clip_mesh(&mesh, &mask_cover(&[ScreenMask { rings, invert, mask: None, feather: 0.0 }], bounds));
            // How much of the picture is there, with what is half there counted half.
            cut.indices
                .chunks_exact(3)
                .map(|t| {
                    let v = [0, 1, 2].map(|k| cut.vertices[t[k] as usize]);
                    ((v[1].pos - v[0].pos).x * (v[2].pos - v[0].pos).y - (v[1].pos - v[0].pos).y * (v[2].pos - v[0].pos).x).abs() / 2.0 * v.iter().map(|v| v.color.a() as f32).sum::<f32>() / 765.0
                })
                .sum::<f32>()
        };
        assert!((area(0.0, false) - 9600.0).abs() < 30.0, "{}", area(0.0, false));
        assert!((area(0.0, true) - 30400.0).abs() < 30.0, "{}", area(0.0, true));
        // Soft edges fade to both sides alike, around the hole too.
        assert!((area(8.0, false) - 9600.0).abs() < 120.0, "{}", area(8.0, false));
    }

    #[test]
    fn masks_cut_layers_to_their_inside() {
        // A 100×100 square layer.
        let sq = [pos2(0.0, 0.0), pos2(100.0, 0.0), pos2(100.0, 100.0), pos2(0.0, 100.0)];
        let mesh = polygon_mesh(&sq, Color32::WHITE).unwrap();
        let bounds = Rect::from_min_max(pos2(-50.0, -50.0), pos2(150.0, 150.0));
        // Mask: the left half.
        let half = [pos2(-20.0, -20.0), pos2(50.0, -20.0), pos2(50.0, 120.0), pos2(-20.0, 120.0)];
        // (Hard edges get a thin smoothing band, EDGE_AA wide, centered on the edge.)
        let aa = EDGE_AA / 2.0 + 0.001;
        let cut = clip_mesh(&mesh, &cover_of(&half, false, 0.0, bounds));
        assert!((mesh_area(&cut) - 5000.0).abs() < 100.0 * aa, "area {}", mesh_area(&cut));
        assert!(cut.vertices.iter().all(|v| v.pos.x <= 50.0 + aa));
        // The band fades the edge out: smooth, not stair-stepped.
        assert!(cut.vertices.iter().any(|v| (v.pos.x - 50.0 - EDGE_AA / 2.0).abs() < 0.01 && v.color.a() == 0));
        // Inverted: the right half shows instead.
        let cut = clip_mesh(&mesh, &cover_of(&half, true, 0.0, bounds));
        assert!((mesh_area(&cut) - 5000.0).abs() < 100.0 * aa, "area {}", mesh_area(&cut));
        assert!(cut.vertices.iter().all(|v| v.pos.x >= 50.0 - aa));
        // A concave (L-shaped) mask works too.
        let l = [pos2(0.0, 0.0), pos2(50.0, 0.0), pos2(50.0, 50.0), pos2(100.0, 50.0), pos2(100.0, 100.0), pos2(0.0, 100.0)];
        let cut = clip_mesh(&mesh, &cover_of(&l, false, 0.0, bounds));
        assert!((mesh_area(&cut) - 7500.0).abs() < 100.0 * aa, "area {}", mesh_area(&cut));
        // A mask that misses the layer leaves nothing.
        let far = [pos2(500.0, 500.0), pos2(600.0, 500.0), pos2(500.0, 600.0)];
        assert!(clip_mesh(&mesh, &cover_of(&far, false, 0.0, bounds)).is_empty());
    }

    #[test]
    fn shapes_can_be_soft_and_inverted() {
        let xf = Xf { center: pos2(0.0, 0.0), k: 1.0, rot: 0.0 };
        let view = Rect::from_min_max(pos2(-200.0, -200.0), pos2(200.0, 200.0));
        let area = |style: &ShapeStyle| {
            let mut out = Vec::new();
            shape_layer(&mut out, ShapeKind::Rectangle, style, xf, 1.0, None, view, None);
            out.iter().map(|s| if let egui::Shape::Mesh(m) = s { mesh_area(m) } else { 0.0 }).sum::<f32>()
        };
        let mut style = ShapeStyle::new(ShapeKind::Rectangle, 100.0, 100.0);
        // (Plus a thin smoothing band around the edge.)
        let band = 400.0 * EDGE_AA;
        assert!((area(&style) - 10_000.0).abs() < band, "{}", area(&style));
        // Inverted: the whole view except the 100×100 square.
        style.invert = true;
        assert!((area(&style) - (160_000.0 - 10_000.0)).abs() < band, "{}", area(&style));
        // Feathered: the fade band reaches 10 px past the edge.
        style.invert = false;
        style.feather = 20.0;
        let a = area(&style);
        assert!(a > 10_000.0 && a <= 120.0 * 120.0 + 1.0, "{a}");
    }

    #[test]
    fn feather_fades_across_the_edge() {
        let sq = [pos2(0.0, 0.0), pos2(100.0, 0.0), pos2(100.0, 100.0), pos2(0.0, 100.0)];
        let mesh = polygon_mesh(&sq, Color32::WHITE).unwrap();
        let bounds = Rect::from_min_max(pos2(-50.0, -50.0), pos2(150.0, 150.0));
        let half = [pos2(-20.0, -20.0), pos2(50.0, -20.0), pos2(50.0, 120.0), pos2(-20.0, 120.0)];
        // 20 px soft edge centered on x = 50: solid up to 40, clear from 60.
        let cut = clip_mesh(&mesh, &cover_of(&half, false, 20.0, bounds));
        let alpha_at = |x: f32| cut.vertices.iter().filter(|v| (v.pos.x - x).abs() < 0.01).map(|v| v.color.a()).max();
        assert_eq!(alpha_at(40.0), Some(255));
        assert!(cut.vertices.iter().all(|v| v.pos.x <= 60.01));
        assert!(cut.vertices.iter().filter(|v| v.pos.x > 59.0).all(|v| v.color.a() < 20));
        // Inverted feather: clear inside, solid well outside.
        let cut = clip_mesh(&mesh, &cover_of(&half, true, 20.0, bounds));
        assert!(cut.vertices.iter().all(|v| v.pos.x >= 39.99));
        assert!(cut.vertices.iter().filter(|v| v.pos.x > 60.5).all(|v| v.color.a() == 255));
    }

    #[test]
    fn layer_mapping_round_trips() {
        let xf = Xf { center: pos2(100.0, 50.0), k: 0.5, rot: 0.7 };
        let p = [30.0, -12.0];
        let back = xf.to_layer(xf.to_screen(p));
        assert!((back[0] - p[0]).abs() < 1e-3 && (back[1] - p[1]).abs() < 1e-3);
    }

    fn editor() -> Editor {
        Editor::new(halos_core::Project::new("T"))
    }

    #[test]
    fn pulling_an_outline_resizes_and_keeps_the_other_side() {
        let mut ed = editor();
        let frame = Rect::from_min_size(pos2(100.0, 50.0), vec2(960.0, 540.0));
        let mut c = Clip::new("r", ClipSource::Shape { kind: ShapeKind::Rectangle, style: ShapeStyle::new(ShapeKind::Rectangle, 400.0, 200.0) }, 0, 60);
        c.transform.scale = 50.0.into();
        c.transform.rotation = 30.0.into();
        c.transform.pos_x = 120.0.into();
        let t = Track::new(TrackKind::Video, "V9");
        let (id, tid) = (c.id, t.id);
        assert!(ed.edit(Edit::Batch(vec![Edit::AddTrack { track: t }, Edit::AddClip { track: tid, clip: c }])));
        ed.select_only(id);
        let get = |ed: &Editor| ed.seq().find_clip(id).unwrap().1.clone();
        let size = |c: &Clip| if let ClipSource::Shape { style, .. } = &c.source { [style.width, style.height] } else { panic!() };
        let corner = |ed: &Editor, sx: f32, sy: f32| {
            let c = get(ed);
            let s = size(&c);
            layer_xf(ed, frame, &c, 0.0).to_screen([sx * s[0] / 2.0, sy * s[1] / 2.0])
        };
        for (side, grow) in [([1.0, 0.0], [100.0, 0.0]), ([0.0, -1.0], [0.0, 60.0]), ([-1.0, 1.0], [80.0, -40.0])] {
            let old = get(&ed);
            let xf = layer_xf(&ed, frame, &old, 0.0);
            let s = size(&old);
            // Along a side it can be taken anywhere, not only at its middle.
            let along = |i: usize| if side[i] == 0.0 { s[i] * 0.3 } else { side[i] * s[i] / 2.0 };
            let from = xf.to_screen([along(0), along(1)]);
            let hit = Hit::new(id, [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|q| corner(&ed, q[0], q[1])).to_vec(), true);
            let (handle, _) = handle_at(&ed, frame, &old, 0, &[hit], from).expect("on the outline");
            assert_eq!(handle.side, side);
            let (q, at) = (xf.to_layer(from), handle.at());
            let grab = std::array::from_fn(|i| if side[i] == 0.0 { 0.0 } else { at[i] - q[i] });
            let fixed = corner(&ed, -side[0], -side[1]);
            let to = xf.to_screen([along(0) + side[0] * grow[0], along(1) + side[1] * grow[1]]);
            dragging(&mut ed, frame, CanvasDrag::Resize { clip: Box::new(old), handle, grab, xf, key: 7 }, to, false);
            assert_eq!(size(&get(&ed)), [s[0] + grow[0], s[1] + grow[1]], "{side:?}");
            assert!(corner(&ed, -side[0], -side[1]).distance(fixed) < 0.2, "{side:?}: the other side moved");
        }
    }

    #[test]
    fn the_light_of_a_flare_is_dragged_on_the_picture() {
        use halos_effects::flare::{self, p};
        let ctx = egui::Context::default();
        let mut ed = editor();
        // On a turned shape, and on an adjustment layer above it.
        let mut shape = Clip::new("s", ClipSource::Shape { kind: ShapeKind::Ellipse, style: ShapeStyle::new(ShapeKind::Ellipse, 800.0, 400.0) }, 0, 60);
        shape.transform.rotation = 30.0.into();
        shape.transform.pos_x = 100.0.into();
        let layer = Clip::new("a", ClipSource::Adjustment, 0, 60);
        let mut v = halos_effects::catalog::effect(flare::ID).unwrap().defaults();
        (v[p::X], v[p::Y]) = (25.0, 50.0);
        for (k, mut c) in [shape, layer].into_iter().enumerate() {
            c.effects.push(halos_agent::tools::new_effect(flare::ID, Some(&v)).unwrap());
            let (id, track) = (c.id, ed.seq().tracks[k].id);
            assert!(ed.edit(Edit::AddClip { track, clip: c }));
            ed.select_only(id);
            frame(&ctx, &mut ed, vec![]);
            let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 540.0));
            let light = |ed: &Editor| {
                let c = ed.seq().find_clip(id).unwrap().1;
                (c.clone(), flare_lights(ed, area, c, ed.playhead_frame() as f32, &[])[0].1)
            };
            let (before, from) = light(&ed);
            if k == 1 {
                assert_eq!(from, pos2(240.0, 270.0), "percent across the frame");
            }
            // Taken a little beside its middle, it doesn't jump there.
            let (at, by) = (from + vec2(3.0, 2.0), vec2(90.0, -60.0));
            let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            frame(&ctx, &mut ed, vec![egui::Event::PointerMoved(at)]);
            frame(&ctx, &mut ed, vec![button(at, true)]);
            frame(&ctx, &mut ed, vec![egui::Event::PointerMoved(at + by / 2.0)]);
            frame(&ctx, &mut ed, vec![egui::Event::PointerMoved(at + by)]);
            frame(&ctx, &mut ed, vec![button(at + by, false)]);
            let (after, to) = light(&ed);
            assert!(to.distance(from + by) < 1.5, "{from:?} -> {to:?}");
            assert_eq!(after.transform, before.transform, "the clip stays");
            ed.undo();
            assert_eq!(light(&ed).0, before, "one undo step");
            // With a stopwatch on, moving it at another time makes it travel.
            let mut c = before.clone();
            c.effects[0].params[p::X].toggle_animation(0);
            assert!(ed.edit(Edit::ReplaceClip { clip: c }));
            ed.playhead = 30.0;
            let from = light(&ed).1;
            frame(&ctx, &mut ed, vec![egui::Event::PointerMoved(from)]);
            frame(&ctx, &mut ed, vec![button(from, true)]);
            frame(&ctx, &mut ed, vec![egui::Event::PointerMoved(from + by)]);
            frame(&ctx, &mut ed, vec![button(from + by, false)]);
            let x = light(&ed).0.effects[0].params[p::X].clone();
            assert!(x.keys.len() == 2 && x.at(0.0) == 25.0 && x.at(30.0) != 25.0, "{x:?}");
            ed.playhead = 0.0;
        }
    }

    #[test]
    fn graphics_go_on_the_top_free_track_or_a_new_one() {
        let mut ed = editor();
        let top = ed.seq().tracks[2].id; // V3
        let shape = |n: &str| Clip::new(n, ClipSource::Shape { kind: ShapeKind::Star, style: ShapeStyle::default() }, 0, 0);
        assert!(add_layer_clip(&mut ed, shape("a")));
        assert_eq!(ed.seq().track(top).unwrap().clips.len(), 1, "topmost video track first");
        assert!(add_layer_clip(&mut ed, shape("b")));
        assert!(add_layer_clip(&mut ed, shape("c")));
        let videos = ed.seq().tracks.iter().filter(|t| t.kind == TrackKind::Video).count();
        assert_eq!(videos, 3, "the lower tracks still had room");
        assert!(add_layer_clip(&mut ed, shape("d")));
        let v: Vec<&str> = ed.seq().tracks.iter().filter(|t| t.kind == TrackKind::Video).map(|t| t.name.as_str()).collect();
        // Stored bottom-up; the new top track is V1.
        assert_eq!(v, ["V4", "V3", "V2", "V1"], "a new track on top when all are full");
        assert_eq!(ed.seq().tracks[3].clips[0].name, "d");
        ed.undo();
        assert_eq!(ed.seq().tracks.iter().filter(|t| t.kind == TrackKind::Video).count(), 3, "one undo removes clip and track");
    }

    #[test]
    fn finishing_the_pen_closes_or_drops_the_mask() {
        let mut ed = editor();
        let mut c = Clip::new("s", ClipSource::Color { rgba: [0, 0, 0, 255] }, 0, 100);
        let mut m = Mask::new("Mask 1");
        m.path.path.points = vec![PathPoint::corner(0.0, 0.0), PathPoint::corner(10.0, 0.0), PathPoint::corner(10.0, 10.0)];
        let (cid, mid) = (c.id, m.id);
        c.masks.push(m);
        let track = ed.seq().tracks[0].id;
        assert!(ed.edit(Edit::AddClip { track, clip: c }));
        ed.pen = Some((cid, mid));
        finish_pen(&mut ed);
        assert!(ed.seq().find_clip(cid).unwrap().1.masks[0].path.path.closed);
        // Two points can't enclose anything: the mask goes away.
        let mut c2 = ed.seq().find_clip(cid).unwrap().1.clone();
        c2.masks[0].path.path.points.truncate(2);
        c2.masks[0].path.path.closed = false;
        ed.edit(Edit::ReplaceClip { clip: c2 });
        ed.pen = Some((cid, mid));
        finish_pen(&mut ed);
        assert!(ed.seq().find_clip(cid).unwrap().1.masks.is_empty());
        assert!(ed.pen.is_none());
    }

    /// Runs one UI frame with these input events over a 960×540 picture at (0, 0).
    fn frame(ctx: &egui::Context, ed: &mut Editor, events: Vec<egui::Event>) {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 600.0))), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 540.0));
            let resp = ui.interact(area, egui::Id::unique("pic"), egui::Sense::click_and_drag());
            let p = ui.painter_at(area);
            let hits = paint_frame(&p, area, ed);
            interact(ui, ed, area, &resp, &hits);
            overlay(ui, ed, area, area, &hits);
        });
        // No renderer in tests: drop the font texture updates.
        out.textures_delta.clear();
    }

    fn click(ctx: &egui::Context, ed: &mut Editor, x: f32, y: f32) {
        let at = pos2(x, y);
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(ctx, ed, vec![egui::Event::PointerMoved(at)]);
        frame(ctx, ed, vec![button(true)]);
        frame(ctx, ed, vec![button(false)]);
    }

    #[test]
    fn pen_clicks_land_where_clicked_without_curves() {
        let ctx = egui::Context::default();
        let mut ed = editor();
        let clip = Clip::new("solid", ClipSource::Color { rgba: [9, 9, 9, 255] }, 0, 100);
        let (cid, track) = (clip.id, ed.seq().tracks[0].id);
        ed.edit(Edit::AddClip { track, clip });
        ed.select_only(cid);
        ed.canvas_tool = CanvasTool::Pen;
        frame(&ctx, &mut ed, vec![]);
        let pts = [(100.0, 100.0), (400.0, 120.0), (380.0, 400.0), (120.0, 380.0)];
        for (x, y) in pts {
            click(&ctx, &mut ed, x, y);
        }
        click(&ctx, &mut ed, 101.0, 101.0); // the first point again: close
        let c = ed.seq().find_clip(cid).unwrap().1.clone();
        assert_eq!(c.masks.len(), 1);
        let path = &c.masks[0].path.path;
        assert!(path.closed, "clicking the first point closes the mask");
        assert_eq!(path.points.len(), 4);
        // The picture is 960 px wide for a 1920 px sequence: 2 sequence px per screen px,
        // centered on (480, 270).
        for (pt, (x, y)) in path.points.iter().zip(pts) {
            assert!((pt.pos[0] - (x - 480.0) * 2.0).abs() < 0.01 && (pt.pos[1] - (y - 270.0) * 2.0).abs() < 0.01, "{:?} vs {:?}", pt.pos, (x, y));
            assert_eq!(pt.handle_out, [0.0, 0.0], "a click (no drag) makes a sharp corner");
        }
        assert!(ed.pen.is_none());
    }

    #[test]
    fn text_tool_keeps_focus_after_the_click() {
        let ctx = egui::Context::default();
        let mut ed = editor();
        ed.canvas_tool = CanvasTool::Text;
        frame(&ctx, &mut ed, vec![]);
        click(&ctx, &mut ed, 480.0, 270.0);
        frame(&ctx, &mut ed, vec![]);
        frame(&ctx, &mut ed, vec![egui::Event::Text("Hello".into())]);
        frame(&ctx, &mut ed, vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
        frame(&ctx, &mut ed, vec![]);
        let titles: Vec<String> = ed.seq().tracks.iter().flat_map(|t| &t.clips).filter_map(|c| match &c.source { ClipSource::Title { text, .. } => Some(text.clone()), _ => None }).collect();
        assert_eq!(titles, ["Hello"]);
    }

    #[test]
    fn soft_shadow_stays_near_its_shape() {
        // A small rounded rectangle with a wide soft edge: nothing may spike out.
        let style = ShapeStyle { width: 200.0, height: 100.0, corner_radius: 8.0, ..Default::default() };
        let pts: Vec<Pos2> = style.outline(ShapeKind::Rectangle).iter().map(|q| pos2(q[0], q[1])).collect();
        assert!(is_convex(&pts));
        let soft = 60.0;
        let mesh = soft_convex(&pts, Color32::BLACK, soft);
        let limit = Rect::from_min_max(pos2(-100.0, -50.0), pos2(100.0, 50.0)).expand(soft * 1.5);
        assert!(mesh.vertices.iter().all(|v| limit.contains(v.pos)), "a shadow vertex escaped");
        // Opaque inside, clear at the outer ring.
        assert_eq!(mesh.vertices[0].color.a(), 255);
        assert_eq!(mesh.vertices.last().unwrap().color.a(), 0);
    }

    #[test]
    fn shift_makes_squares_and_45_degree_lines() {
        let (c, w, h) = shape_box([0.0, 0.0], [100.0, -40.0], ShapeKind::Rectangle, true);
        assert_eq!((w, h), (100.0, 100.0));
        assert_eq!(c, [50.0, -50.0]);
        let (_, w, h) = shape_box([0.0, 0.0], [100.0, 10.0], ShapeKind::Line, true);
        assert!(h.abs() < 1e-3 && w > 99.0, "nearly flat line snaps flat");
    }
}
