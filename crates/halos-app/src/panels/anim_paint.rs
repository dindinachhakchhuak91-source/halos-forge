//! Showing the drawings on the Animation canvas. Pen and mouse input is in
//! [`super::anim_input`], the panels for adjusting, cropping and text in
//! [`super::anim_tasks`].
//!
//! - Pixels live in `halos_core::paint` (the same brush engine the AI tools use). A stroke
//!   paints into a working copy of the layer; on release it becomes one undo step.
//! - Tiles are shown as textures, cached by the tile's serial (it changes when its pixels
//!   do), so only changed tiles are uploaded. Zoomed out, half- and quarter-size copies are
//!   used (egui-wgpu makes no mipmaps), so thin lines stay smooth. The cache is capped.
//! - Layers with a blend mode need what's under them: those frames are put together tile
//!   by tile on the CPU (`halos_core::compose`), and the finished tiles cached the same way.
//! - Vector Pen strokes are drawn as meshes in screen space every frame, so they stay
//!   crisp at any zoom, above the layer's pixels. The eraser cuts them as it goes.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash, Hasher};

use egui::{Color32, Pos2, Rect, TextureHandle, TextureOptions, pos2, vec2};
use egui_phosphor::regular as icon;
use halos_core::compose::Sheet;
use halos_core::paint::{Raster, TILE};
use halos_core::transform::Reshape;
use halos_core::{DrawFrame, Drawing, GuideKind, Id, LayerBlend, VectorStroke};

use super::anim_input::{Drag, LiquifyAt, Live, Options, Xform};
use super::anim_tasks::{Reference, Task};
use crate::app::Editor;
use crate::theme;

/// Whole pixels from near, smooth from far.
const SHARP: TextureOptions = TextureOptions { minification: egui::TextureFilter::Linear, ..TextureOptions::NEAREST };
/// Screen points a pixel must take before the lines between pixels show.
const GRID_FROM: f32 = 8.0;
/// GPU bytes of tile textures kept (besides the ones on screen).
const CACHE_BYTES: usize = 64 << 20;
/// The least a texture takes on the GPU, however small it is.
const TEXTURE_MIN: usize = 64 << 10;
/// Frame and layer thumbnails made per screen update (more wait for the next one).
const THUMBS_PER_FRAME: usize = 3;
pub const THUMB_W: u32 = 96;
/// Colors of earlier and later frames in the onion skin.
const ONION_BEFORE: [u8; 3] = [226, 74, 74];
const ONION_AFTER: [u8; 3] = [40, 160, 90];
/// Layers with vector lines kept as pixels, for blending.
const FLATS: usize = 12;

/// What a tile texture holds.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Show {
    Paint,
    /// Alpha only, for tinting (onion skin).
    Mask,
    /// The finished picture (paper and all layers).
    Picture,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct BlockKey {
    at: (i32, i32),
    level: u8,
    sharp: bool,
    /// Which of the pictures drawn in one pass.
    nth: u32,
}

struct Block {
    tex: TextureHandle,
    /// What each tile shows now (0: nothing).
    keys: [u64; (BLOCK * BLOCK) as usize],
    used: u64,
    bytes: usize,
}

/// Tiles along a block's side.
const BLOCK: i32 = 8;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct TexKey {
    serial: u64,
    /// 0 full size, 1 half, 2 quarter, 3 eighth.
    level: u8,
    show: Show,
    /// Whole pixels when seen from near (pixel art).
    sharp: bool,
}

struct Entry {
    tex: TextureHandle,
    used: u64,
    bytes: usize,
}

/// A layer's drawing shown instead of its real one while something is changing it.
pub(super) struct Preview {
    pub frame: Id,
    pub layer: Id,
    pub raster: Raster,
}

/// Length in screen px of the rotate stem above the selection box's top-middle edge.
pub(super) const ROTATE_STEM: f32 = 24.0;

#[derive(Default)]
pub struct Paint {
    /// The character screens.
    pub(super) cast: super::cast::Cast,
    pub(super) live: Option<Live>,
    pub(super) drag: Option<Drag>,
    pub(super) preview: Option<Preview>,
    /// The Transform tool's hold on the active layer.
    pub(super) xf: Option<Xform>,
    /// What `xf` was made from: frame, layer, and what was drawn and selected.
    pub(super) xf_of: Option<(Id, Id, u64, u64)>,
    pub(super) liquify: Option<LiquifyAt>,
    /// Corners of a selection being clicked out.
    pub(super) poly: Vec<[f32; 2]>,
    /// The path being drawn with the Pen.
    pub(super) pen: super::pen::Pen,
    /// The selection before its edge was softened, and the serial of the soft one.
    pub(super) sharp: Option<(u64, std::sync::Arc<halos_core::Selection>)>,
    pub(super) opt: Options,
    /// The shape or gradient being dragged has to be drawn again.
    pub(super) sketch_due: bool,
    /// Where the last stroke ended (frame, layer, canvas px), for Shift+click lines.
    pub(super) last_end: Option<(Id, Id, [f32; 2])>,
    /// The Image workspace asks what to start with.
    pub(super) start: bool,
    pub(super) fresh: super::image::Fresh,
    /// Tiles are shown as whole pixels.
    crisp: bool,
    /// What the panel over the Tray is busy with.
    pub(super) task: Option<Task>,
    /// Copied drawing (Ctrl+C) and the size of its picture.
    pub(super) clip: Option<(Raster, [usize; 2])>,
    pub(super) reference: Option<Reference>,
    /// Healing, or finding the subject: worked out beside the app.
    pub(super) job: Option<super::photo::Job>,
    /// A layer left out while the pointer holds its eye down.
    pub(super) without: Option<Id>,
    /// An adjustment is being dragged: half size is enough until it's let go.
    pub(crate) rough: bool,
    /// The layer being transformed as it looks so far (and its mask), for blending.
    reshaped: Option<(Reshape, Raster, Option<Raster>)>,
    /// Fingers on the canvas: since when, most at once, and whether they moved.
    pub(super) fingers: Option<(f64, usize, bool)>,
    ants: Option<(u64, Vec<[f32; 4]>)>,
    flats: Vec<((Id, Id), u64, Raster)>,
    tex: HashMap<TexKey, Entry>,
    bytes: usize,
    tick: u64,
    /// The finished picture, in blocks of [`BLOCK`]² tiles changed in place: making a new
    /// texture for every tile of a big photo is slow.
    blocks: HashMap<BlockKey, Block>,
    /// How many pictures this pass has drawn (each has blocks of its own).
    drawn: (u64, u32),
    /// Frame and layer thumbnails: id -> (what it showed, texture).
    thumbs: HashMap<Id, (u64, TextureHandle)>,
    thumbs_made: usize,
}

/// Where the page is on screen. `rect` is the page before it's turned (radians, around its
/// middle) or flipped (mirrored left to right); both only change the view.
#[derive(Clone, Copy)]
pub struct Page {
    pub rect: Rect,
    /// Screen points per canvas pixel.
    pub scale: f32,
    pub turn: f32,
    pub flip: bool,
}

impl Page {
    /// A page `w` canvas pixels wide filling `rect`.
    pub fn flat(rect: Rect, w: u32) -> Page {
        Page { rect, scale: rect.width() / w.max(1) as f32, turn: 0.0, flip: false }
    }

    pub fn is_flat(self) -> bool {
        self.turn == 0.0 && !self.flip
    }

    pub fn to_canvas(self, p: Pos2) -> Pos2 {
        if self.is_flat() {
            return ((p - self.rect.min) / self.scale).to_pos2();
        }
        let mut v = rot_vec(p - self.rect.center(), -self.turn);
        if self.flip {
            v.x = -v.x;
        }
        ((v + self.rect.size() / 2.0) / self.scale).to_pos2()
    }

    pub fn to_screen(self, p: Pos2) -> Pos2 {
        if self.is_flat() {
            return self.rect.min + p.to_vec2() * self.scale;
        }
        let mut v = p.to_vec2() * self.scale - self.rect.size() / 2.0;
        if self.flip {
            v.x = -v.x;
        }
        self.rect.center() + rot_vec(v, self.turn)
    }

    pub fn at(self, p: [f32; 2]) -> Pos2 {
        self.to_screen(pos2(p[0], p[1]))
    }

    /// The four corners of a canvas box on screen, clockwise from its top left.
    pub fn quad(self, b: [f32; 4]) -> [Pos2; 4] {
        [[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]].map(|p| self.at(p))
    }

    /// The page's own corners.
    pub fn corners(self) -> [Pos2; 4] {
        let s = self.rect.size() / self.scale;
        self.quad([0.0, 0.0, s.x, s.y])
    }
}

/// What a layer has drawn in a frame, as a number that changes when it does.
pub(super) fn cel_sig(f: &DrawFrame, layer: Id) -> u64 {
    let mut hs = std::collections::hash_map::DefaultHasher::new();
    if let Some(r) = f.cel(layer) {
        for (at, t) in r.tiles() {
            (at, t.serial()).hash(&mut hs);
        }
    }
    // Vector strokes: enough to notice a new, cut, moved or recolored one.
    for v in f.vectors(layer) {
        let n = v.points.len();
        (n, v.color, v.size.to_bits(), v.smooth).hash(&mut hs);
        if n > 0 {
            for q in [v.points[0], v.points[n / 2], v.points[n - 1]] {
                q.map(f32::to_bits).hash(&mut hs);
            }
        }
    }
    hs.finish()
}

/// A layer to blend, holding what [`Sheet`] borrows.
struct Part<'a> {
    raster: Raster,
    mask: Option<Raster>,
    within: Option<(Raster, Option<Raster>)>,
    tones: Option<(&'static halos_core::adjust::Adjustment, &'a [f32])>,
    opacity: f32,
    blend: LayerBlend,
    tint: Option<[u8; 3]>,
}

impl Part<'_> {
    fn sheet(&self) -> Sheet<'_> {
        Sheet { mask: self.mask.as_ref(), within: self.within.as_ref().map(|(r, m)| (r, m.as_ref())), tones: self.tones, tint: self.tint, ..Sheet::new(&self.raster, self.opacity, self.blend) }
    }
}

impl Paint {
    pub fn is_drawing(&self) -> bool {
        self.live.is_some() || self.drag.is_some() || self.pen.held()
    }

    /// The texture for `key`, made from `px` (premultiplied, `TILE`²; the finished picture
    /// comes in the key's own size) if it isn't kept.
    fn texture(&mut self, ctx: &egui::Context, key: TexKey, px: impl FnOnce() -> Vec<u8>) -> egui::TextureId {
        if let Some(e) = self.tex.get_mut(&key) {
            e.used = self.tick;
            return e.tex.id();
        }
        let mut px = px();
        let size = (TILE >> key.level) as usize;
        if key.level > 0 && key.show != Show::Picture {
            px = halos_core::compose::shrunk(&px, key.level);
        }
        if key.show == Show::Mask {
            for p in px.chunks_exact_mut(4) {
                p[0] = p[3];
                p[1] = p[3];
                p[2] = p[3];
            }
        }
        let img = egui::ColorImage::from_rgba_premultiplied([size, size], &px);
        let tex = ctx.load_texture("anim_tile", img, if key.sharp { SHARP } else { TextureOptions::LINEAR });
        let id = tex.id();
        let bytes = (size * size * 4).max(TEXTURE_MIN);
        self.bytes += bytes;
        self.tex.insert(key, Entry { tex, used: self.tick, bytes });
        id
    }

    /// Drops the least recently shown tile textures once over the cap.
    fn trim(&mut self) {
        if self.bytes <= CACHE_BYTES {
            return;
        }
        let (tick, bytes) = (self.tick, &mut self.bytes);
        self.blocks.retain(|_, b| {
            let keep = b.used + 3 > tick;
            *bytes -= if keep { 0 } else { b.bytes };
            keep
        });
        let mut old: Vec<(u64, TexKey)> = self.tex.iter().filter(|(_, e)| e.used < self.tick).map(|(k, e)| (e.used, *k)).collect();
        old.sort_unstable_by_key(|o| o.0);
        for (_, k) in old {
            if self.bytes <= CACHE_BYTES * 3 / 4 {
                break;
            }
            if let Some(e) = self.tex.remove(&k) {
                self.bytes -= e.bytes;
            }
        }
    }

    /// Draws one layer's tiles. `tint` multiplies the (premultiplied) colors.
    #[allow(clippy::too_many_arguments)]
    fn draw_raster(&mut self, ctx: &egui::Context, painter: &egui::Painter, r: &Raster, page: Page, level: u8, show: Show, tint: Color32) {
        for (at, t) in r.tiles() {
            let quad = tile_quad(page, at);
            if Rect::from_points(&quad).intersects(painter.clip_rect()) {
                let id = self.texture(ctx, TexKey { serial: t.serial(), level, show, sharp: self.crisp }, || t.px().to_vec());
                draw_quad(painter, id, page, quad, tint);
            }
        }
    }

    /// Draws `r`, whose paint is inside `from`, as `how` changes it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_reshaped(&mut self, ctx: &egui::Context, painter: &egui::Painter, r: &Raster, from: [f32; 4], how: &Reshape, page: Page, level: u8, tint: Color32) {
        let bends = matches!(how, Reshape::Bend { .. });
        let t = TILE as f32;
        for ((tx, ty), tile) in r.tiles() {
            let (ox, oy) = (tx as f32 * t, ty as f32 * t);
            let b = [ox.max(from[0] - 1.0), oy.max(from[1] - 1.0), (ox + t).min(from[2] + 1.0), (oy + t).min(from[3] + 1.0)];
            if b[0] >= b[2] || b[1] >= b[3] {
                continue;
            }
            let n = if bends { 8 } else { 1 };
            let id = self.texture(ctx, TexKey { serial: tile.serial(), level, show: Show::Paint, sharp: self.crisp }, || tile.px().to_vec());
            let mut mesh = egui::Mesh::with_texture(id);
            for j in 0..=n {
                for i in 0..=n {
                    let (x, y) = (b[0] + (b[2] - b[0]) * i as f32 / n as f32, b[1] + (b[3] - b[1]) * j as f32 / n as f32);
                    mesh.vertices.push(egui::epaint::Vertex { pos: page.at(how.map([x, y])), uv: pos2((x - ox) / t, (y - oy) / t), color: tint });
                }
            }
            for j in 0..n as u32 {
                for i in 0..n as u32 {
                    let k = j * (n as u32 + 1) + i;
                    mesh.add_triangle(k, k + 1, k + n as u32 + 2);
                    mesh.add_triangle(k, k + n as u32 + 2, k + n as u32 + 1);
                }
            }
            painter.add(egui::Shape::mesh(mesh));
        }
    }

    /// The layer's drawing as pixels, vector lines included.
    fn flat(&mut self, f: &DrawFrame, layer: Id, w: u32, h: u32) -> Option<Raster> {
        if f.vectors(layer).is_empty() {
            return f.cel(layer).filter(|r| !r.is_empty()).cloned();
        }
        let sig = cel_sig(f, layer);
        if let Some((_, _, r)) = self.flats.iter().find(|(k, s, _)| *k == (f.id, layer) && *s == sig) {
            return Some(r.clone());
        }
        let r = f.looks(layer, w, h)?.into_owned();
        self.flats.retain(|(k, _, _)| *k != (f.id, layer));
        if self.flats.len() >= FLATS {
            self.flats.remove(0);
        }
        self.flats.push(((f.id, layer), sig, r.clone()));
        Some(r)
    }

    /// The size of tile textures to show: the smallest copy still at least as sharp as the
    /// screen (no mipmaps in egui-wgpu, and linear filtering stays clean down to half size).
    pub(super) fn level(ctx: &egui::Context, page: Page) -> u8 {
        let eff = page.scale * ctx.pixels_per_point();
        if eff < 0.125 {
            3
        } else if eff < 0.25 {
            2
        } else if eff < 0.5 {
            1
        } else {
            0
        }
    }

    /// Draws the frame under the playhead (and the onion skin around it) on the page.
    /// `clear`: on nothing instead of the background (transparent export).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, ctx: &egui::Context, painter: &egui::Painter, ed: &Editor, frame: usize, page: Page, playing: bool, clear: bool) {
        self.tick += 1;
        self.thumbs_made = 0;
        let level = Self::level(ctx, page);
        let d = &ed.seq().drawing;
        self.crisp = d.pixel_art;
        let (w, h) = (ed.seq().width, ed.seq().height);
        let bottom_up: Vec<&halos_core::DrawLayer> = d.layers.iter().rev().filter(|l| d.shows(l.id) && self.without != Some(l.id)).collect();

        // Onion skin: nearer frames stronger; not while playing.
        let o = &d.onion;
        let mut ghosts: Vec<(usize, Option<[u8; 3]>, f32)> = Vec::new();
        if o.on && !playing {
            let strong = |k: usize| (o.opacity / 100.0) * 0.65f32.powf(k as f32 - 1.0);
            // Faded: in their own colors.
            let tint = |c: [u8; 3]| (!o.faded).then_some(c);
            // A character is drawn page after page: nothing shows from the next one.
            let after = if d.character.is_some() { 0 } else { o.after as usize };
            if o.front && d.character.is_some() && frame > o.before as usize {
                ghosts.push((0, tint(ONION_AFTER), strong(1) * 0.8));
            }
            ghosts.extend((1..=o.before as usize).rev().filter_map(|k| Some((frame.checked_sub(k)?, tint(ONION_BEFORE), strong(k)))));
            ghosts.extend((1..=after).rev().filter(|k| frame + k < d.frames.len()).map(|k| (frame + k, tint(ONION_AFTER), strong(k))));
        }
        let Some(f) = d.frames.get(frame) else { return };
        let (live, preview, drag, xf) = (self.live.take(), self.preview.take(), self.drag.take(), self.xf.take());
        let moving = match (&drag, &xf) {
            (Some(Drag::Transform { .. }), Some(x)) if x.frame == f.id => Some(x),
            _ => None,
        };
        // The layer's pixels and lines as they look now.
        let looks = |layer: Id| -> (Option<&Raster>, &[VectorStroke]) {
            match (&live, &preview) {
                (Some(lv), _) if lv.frame == f.id && lv.layer == layer => (Some(&lv.raster), lv.vectors.as_slice()),
                (_, Some(p)) if p.frame == f.id && p.layer == layer => (Some(&p.raster), &[]),
                _ => (f.cel(layer), f.vectors(layer)),
            }
        };
        // Masks and adjustments always need the layers put together; blend modes wait
        // while a layer is being moved.
        let photo = bottom_up.iter().any(|l| l.adjust.is_some() || l.mask.is_some_and(|m| looks(m).0.is_some()));
        let blends = photo || (moving.is_none() && bottom_up.iter().any(|l| l.blend != LayerBlend::Normal && f.cel(l.id).is_some()));
        if blends {
            let mut parts: Vec<Part> = Vec::new();
            let plain = |raster, opacity, blend, tint| Part { raster, mask: None, within: None, tones: None, opacity, blend, tint };
            for (i, c, a) in &ghosts {
                for l in bottom_up.iter().filter(|l| !l.still) {
                    if let Some(r) = self.flat(&d.frames[*i], l.id, w, h) {
                        let mask = l.mask.and_then(|m| d.frames[*i].cel(m)).cloned();
                        parts.push(Part { mask, ..plain(r, a * l.opacity / 100.0, LayerBlend::Normal, *c) });
                    }
                }
            }
            if let Some(x) = moving {
                let to = x.now.as_ref().unwrap_or(&x.shape);
                if self.reshaped.as_ref().is_none_or(|r| r.0 != *to) {
                    let (r, v, _) = x.lifted.put(to);
                    let mask = x.mask.as_ref().map(|(_, m)| halos_core::photo::moved_mask(m, to, x.lifted.hard));
                    self.reshaped = Some((to.clone(), halos_core::vector::flatten(&r, &v, w, h).into_owned(), mask));
                }
            } else {
                self.reshaped = None;
            }
            let reshaped = self.reshaped.take();
            // A layer's pixels as they are now.
            let mut art = |l: &halos_core::DrawLayer| -> Option<Raster> {
                if let (Some(_), Some((_, r, _))) = (moving.filter(|x| x.layer == l.id), &reshaped) {
                    return Some(r.clone());
                }
                let changing = live.as_ref().is_some_and(|x| x.frame == f.id && x.layer == l.id) || preview.as_ref().is_some_and(|x| x.frame == f.id && x.layer == l.id);
                if changing {
                    let (r, v) = looks(l.id);
                    r.map(|r| halos_core::vector::flatten(r, v, w, h).into_owned())
                } else {
                    self.flat(f, l.id, w, h)
                }
            };
            for l in &bottom_up {
                let tones = l.adjust.as_ref().and_then(|t| Some((t.adjustment()?, t.values.as_slice())));
                let within = tones.and_then(|_| d.clip_base(l.id)).and_then(|b| d.layers.iter().find(|x| x.id == b)).map(|b| (art(b).unwrap_or_default(), b.mask));
                let raster = if tones.is_some() { Raster::default() } else if let Some(r) = art(l) { r } else { continue };
                parts.push(Part { within: within.map(|(r, m)| (r, m.and_then(|m| looks(m).0).cloned())), tones, mask: l.mask.and_then(|m| looks(m).0).cloned(), ..plain(raster, l.opacity / 100.0, l.blend, None) });
                // A layer's mask moves along with it.
                if let (Some(x), Some(p), Some((_, _, Some(m)))) = (moving, parts.last_mut(), &reshaped)
                    && x.layer == l.id
                {
                    p.mask = Some(m.clone());
                }
            }
            self.reshaped = reshaped;
            let sheets: Vec<Sheet> = parts.iter().map(Part::sheet).collect();
            // Seen while it's being dragged, half the size is enough.
            let level = if self.rough { (level + 1).min(3) } else { level };
            if clear {
                let r = halos_core::compose::merge(&sheets);
                self.draw_raster(ctx, painter, &r, page, level, Show::Paint, Color32::WHITE);
            } else {
                self.draw_mixed(ctx, painter, &sheets, ed, page, level, w, h, playing);
            }
        } else {
            for (i, c, a) in ghosts {
                // A still layer is the same on every frame: no ghosts of it.
                for l in bottom_up.iter().filter(|l| !l.still) {
                    let a = a * l.opacity / 100.0;
                    if let Some(r) = d.frames[i].cel(l.id) {
                        match c {
                            Some(c) => self.draw_raster(ctx, painter, r, page, level, Show::Mask, Color32::from_rgba_unmultiplied(c[0], c[1], c[2], (a * 255.0) as u8)),
                            None => self.draw_raster(ctx, painter, r, page, level, Show::Paint, Color32::from_white_alpha((a * 255.0) as u8)),
                        }
                    }
                    let ink = c.map(|c| Color32::from_rgb(c[0], c[1], c[2]));
                    draw_vectors(ctx, painter, d.frames[i].vectors(l.id), page, a, ink);
                }
            }
            for l in &bottom_up {
                let a = (l.opacity / 100.0 * 255.0).round() as u8;
                let tint = Color32::from_rgba_premultiplied(a, a, a, a);
                if let Some(x) = moving.filter(|x| x.layer == l.id) {
                    // Being moved: what stays, then what moves on top.
                    let to = x.now.as_ref().unwrap_or(&x.shape);
                    self.draw_raster(ctx, painter, &x.lifted.rest, page, level, Show::Paint, tint);
                    self.draw_reshaped(ctx, painter, &x.lifted.raster, x.from, to, page, level, tint);
                    let v: Vec<VectorStroke> = x.lifted.vectors.iter().map(|v| to.stroke(v)).collect();
                    draw_vectors(ctx, painter, &v, page, l.opacity / 100.0, None);
                    continue;
                }
                let (r, vectors) = looks(l.id);
                if let Some(r) = r {
                    self.draw_raster(ctx, painter, r, page, level, Show::Paint, tint);
                }
                draw_vectors(ctx, painter, vectors, page, l.opacity / 100.0, None);
            }
        }
        // The Vector Pen line being drawn.
        if let Some(lv) = &live
            && lv.frame == f.id
            && let Some(lines) = lv.pen_lines(w, h)
        {
            let a = d.layers.iter().find(|l| l.id == lv.layer).map_or(1.0, |l| l.opacity / 100.0);
            draw_vectors(ctx, painter, &lines, page, a, None);
        }
        (self.live, self.preview, self.drag, self.xf) = (live, preview, drag, xf);
        self.trim();
    }

    /// Draws `sheets` (bottom first) blended with each other and the background.
    #[allow(clippy::too_many_arguments)]
    fn draw_mixed(&mut self, ctx: &egui::Context, painter: &egui::Painter, sheets: &[Sheet], ed: &Editor, page: Page, level: u8, w: u32, h: u32, playing: bool) {
        let (paper, paper_key) = ed.backdrops.backdrop(&ed.project, &ed.seq().drawing.background);
        let (cols, rows) = ((w as i32 + TILE - 1) / TILE, (h as i32 + TILE - 1) / TILE);
        let on_page = |(x, y): &(i32, i32)| (0..cols).contains(x) && (0..rows).contains(y);
        // An adjustment changes the background too, so then every tile is drawn.
        let all = !paper.is_clear() && sheets.iter().any(|s| s.tones.is_some());
        let tiles: BTreeSet<(i32, i32)> = if all { (0..rows).flat_map(|y| (0..cols).map(move |x| (x, y))).collect() } else { sheets.iter().flat_map(|s| s.raster.tiles().map(|(at, _)| at)).filter(on_page).collect() };
        let mut shown = Vec::new();
        for at in tiles {
            let quad = tile_quad(page, at);
            if !Rect::from_points(&quad).intersects(painter.clip_rect()) {
                continue;
            }
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            (at, paper_key, w, h).hash(&mut hs);
            for s in sheets {
                if s.tones.is_none() && s.raster.tile(at).is_none() {
                    continue;
                }
                (s.opacity.to_bits(), s.blend as u8, s.tint).hash(&mut hs);
                for r in [Some(s.raster), s.mask, s.within.map(|w| w.0), s.within.and_then(|w| w.1)] {
                    r.and_then(|r| r.tile(at)).map(|t| t.serial()).hash(&mut hs);
                }
                if let Some((a, v)) = s.tones {
                    (a.id, s.within.is_some()).hash(&mut hs);
                    v.iter().for_each(|v| v.to_bits().hash(&mut hs));
                }
            }
            shown.push((at, quad, TexKey { serial: hs.finish(), level, show: Show::Picture, sharp: self.crisp }));
        }
        // The ones that changed are put together side by side.
        use rayon::prelude::*;
        let compose = |at| halos_core::compose::compose_tile(&paper, sheets, at, w, h, level);
        if playing {
            // Frames come around again, so every one keeps its own tiles.
            let mut made: Vec<Option<Vec<u8>>> = shown.par_iter().map(|(at, _, key)| (!self.tex.contains_key(key)).then(|| compose(*at))).collect();
            for ((_, quad, key), px) in shown.into_iter().zip(&mut made) {
                let id = self.texture(ctx, key, || px.take().unwrap_or_default());
                draw_quad(painter, id, page, quad, Color32::WHITE);
            }
            return;
        }
        let pass = ctx.cumulative_pass_nr();
        self.drawn = if self.drawn.0 == pass { (pass, self.drawn.1 + 1) } else { (pass, 0) };
        let want: HashMap<(i32, i32), u64> = shown.iter().map(|(at, _, k)| (*at, k.serial.max(1))).collect();
        let size = (TILE >> level) as usize;
        for by in 0..=(rows - 1) / BLOCK {
            for bx in 0..=(cols - 1) / BLOCK {
                let (first, last) = ((bx * BLOCK, by * BLOCK), (bx * BLOCK + BLOCK - 1, by * BLOCK + BLOCK - 1));
                let quad: [Pos2; 4] = std::array::from_fn(|k| tile_quad(page, [first, (last.0, first.1), last, (first.0, last.1)][k])[k]);
                let ats = || (0..BLOCK * BLOCK).map(|i| (first.0 + i % BLOCK, first.1 + i / BLOCK));
                if !ats().any(|at| want.contains_key(&at)) {
                    continue;
                }
                let key = BlockKey { at: (bx, by), level, sharp: self.crisp, nth: self.drawn.1 };
                let options = if self.crisp { SHARP } else { TextureOptions::LINEAR };
                let b = self.blocks.entry(key).or_insert_with(|| {
                    let side = size * BLOCK as usize;
                    self.bytes += side * side * 4;
                    Block { tex: ctx.load_texture("anim_block", egui::ColorImage::filled([side; 2], Color32::TRANSPARENT), options), keys: [0; (BLOCK * BLOCK) as usize], used: 0, bytes: side * side * 4 }
                });
                b.used = self.tick;
                // What's out of sight stays as it is until it's seen.
                let clip = painter.clip_rect();
                let new: Vec<(usize, (i32, i32), u64)> = ats().enumerate().filter_map(|(i, at)| {
                    let k = want.get(&at).copied().unwrap_or(0);
                    (b.keys[i] != k && Rect::from_points(&tile_quad(page, at)).intersects(clip)).then_some((i, at, k))
                }).collect();
                let made: Vec<Vec<u8>> = new.par_iter().map(|(_, at, k)| if *k == 0 { vec![0; size * size * 4] } else { compose(*at) }).collect();
                new.iter().for_each(|(i, _, k)| b.keys[*i] = *k);
                let spot = |i: usize| (i % BLOCK as usize, i / BLOCK as usize);
                let (x0, x1) = (new.iter().map(|n| spot(n.0).0).min().unwrap_or(0), new.iter().map(|n| spot(n.0).0 + 1).max().unwrap_or(0));
                let (y0, y1) = (new.iter().map(|n| spot(n.0).1).min().unwrap_or(0), new.iter().map(|n| spot(n.0).1 + 1).max().unwrap_or(0));
                if new.len() > 1 && new.len() == (x1 - x0) * (y1 - y0) {
                    // A whole rectangle of them goes up at once.
                    let wide = (x1 - x0) * size;
                    let mut all = vec![0u8; wide * (y1 - y0) * size * 4];
                    for (n, px) in new.iter().zip(&made) {
                        let (x, y) = spot(n.0);
                        for (row, line) in px.chunks_exact(size * 4).enumerate() {
                            let o = (((y - y0) * size + row) * wide + (x - x0) * size) * 4;
                            all[o..o + size * 4].copy_from_slice(line);
                        }
                    }
                    b.tex.set_partial([x0 * size, y0 * size], egui::ColorImage::from_rgba_premultiplied([wide, (y1 - y0) * size], &all), options);
                } else {
                    for (n, px) in new.iter().zip(&made) {
                        let (x, y) = spot(n.0);
                        b.tex.set_partial([x * size, y * size], egui::ColorImage::from_rgba_premultiplied([size; 2], px), options);
                    }
                }
                draw_quad(painter, b.tex.id(), page, quad, Color32::WHITE);
            }
        }
    }

    /// Frame `i` as it's drawn, small. `None` while waiting its turn.
    fn made(&mut self, ctx: &egui::Context, id: Id, sig: u64, make: impl FnOnce() -> (Vec<u8>, u32, u32)) -> Option<egui::TextureId> {
        match self.thumbs.get(&id) {
            Some((s, t)) if *s == sig => return Some(t.id()),
            old if self.thumbs_made >= THUMBS_PER_FRAME => {
                ctx.request_repaint();
                return old.map(|(_, t)| t.id());
            }
            _ => {}
        }
        self.thumbs_made += 1;
        let (px, tw, th) = make();
        let img = egui::ColorImage::from_rgba_unmultiplied([tw as usize, th as usize], &px);
        let tex = ctx.load_texture("anim_thumb", img, if self.crisp { SHARP } else { TextureOptions::LINEAR });
        let shown = tex.id();
        self.thumbs.insert(id, (sig, tex));
        Some(shown)
    }

    /// A thumbnail of frame `i` for the frame bar (`None` while it's blank or waiting).
    /// `paper` is the background and its key (from `Backdrops::backdrop`).
    pub fn thumb(&mut self, ctx: &egui::Context, d: &Drawing, i: usize, w: u32, h: u32, paper: &(halos_core::backdrop::Backdrop, u64)) -> Option<egui::TextureId> {
        let f = d.frames.get(i)?;
        if f.cels.is_empty() {
            return None;
        }
        let mut hs = std::collections::hash_map::DefaultHasher::new();
        (paper.1, w, h).hash(&mut hs);
        for l in &d.layers {
            (l.id, d.shows(l.id), l.opacity.to_bits(), l.blend as u8, l.clip, cel_sig(f, l.id), l.mask.map(|m| cel_sig(f, m))).hash(&mut hs);
            if let Some(t) = &l.adjust {
                t.what.hash(&mut hs);
                t.values.iter().for_each(|v| v.to_bits().hash(&mut hs));
            }
        }
        self.made(ctx, f.id, hs.finish(), || d.render_frame(i, w, h, THUMB_W, &paper.0))
    }

    /// A thumbnail of one layer in frame `i` for the Layers card (`None` while it's empty).
    pub fn layer_thumb(&mut self, ctx: &egui::Context, d: &Drawing, i: usize, layer: Id, w: u32, h: u32) -> Option<egui::TextureId> {
        let f = d.frames.get(i)?;
        f.cel(layer)?;
        let paper = d.background.base_color();
        let mut hs = std::collections::hash_map::DefaultHasher::new();
        (cel_sig(f, layer), paper, w, h).hash(&mut hs);
        self.made(ctx, layer, hs.finish(), || {
            let looks = f.looks(layer, w, h).unwrap_or(Cow::Owned(Raster::default()));
            halos_core::paint::render(&[Sheet::new(&looks, 1.0, LayerBlend::Normal)], w, h, THUMB_W, &halos_core::backdrop::Backdrop::color(paper))
        })
    }

    /// A thumbnail of a mask: white shows, black hides (`None` while nothing is hidden).
    pub fn mask_thumb(&mut self, ctx: &egui::Context, d: &Drawing, i: usize, mask: Id, w: u32, h: u32) -> Option<egui::TextureId> {
        let f = d.frames.get(i)?;
        let r = f.cel(mask)?;
        let mut hs = std::collections::hash_map::DefaultHasher::new();
        (cel_sig(f, mask), w, h).hash(&mut hs);
        self.made(ctx, mask, hs.finish(), || halos_core::paint::render(&[Sheet::new(r, 1.0, LayerBlend::Normal)], w, h, THUMB_W, &halos_core::backdrop::Backdrop::color([255; 3])))
    }

    /// Forgets thumbnails of frames, layers and masks that are gone.
    pub fn keep_thumbs(&mut self, d: &Drawing) {
        if self.thumbs.len() > d.frames.len() + d.layers.len() * 2 {
            self.thumbs.retain(|id, _| d.frame_index(*id).is_some() || d.has_cels(*id));
        }
    }

    // -----------------------------------------------------------------------------
    // What's shown over the drawing

    /// The drawing guide, the selection's edge and what the tool in use shows.
    pub fn overlays(&mut self, ctx: &egui::Context, p: &egui::Painter, ed: &Editor, page: Page) {
        let (w, h) = (ed.seq().width, ed.seq().height);
        if ed.seq().drawing.pixel_art && page.scale >= GRID_FROM && !self.opt.no_grid && !ed.playing {
            pixel_grid(p, page, w, h);
        }
        let g = &ed.seq().drawing.guides;
        if g.kind != GuideKind::Off && !ed.playing {
            let c = Color32::from_rgba_unmultiplied(g.color[0], g.color[1], g.color[2], (g.opacity * 2.55) as u8);
            for l in g.lines(w, h) {
                p.line_segment([page.at([l[0], l[1]]), page.at([l[2], l[3]])], egui::Stroke::new(1.0, c));
            }
            if matches!(self.task, Some(Task::Guide)) {
                for q in super::anim_input::guide_points(g) {
                    let at = page.at([q[0] * w as f32, q[1] * h as f32]);
                    p.circle_filled(at, 6.0, Color32::WHITE);
                    p.circle_stroke(at, 6.0, egui::Stroke::new(2.0, Color32::from_rgb(g.color[0], g.color[1], g.color[2])));
                }
            }
        }
        if let Some(s) = ed.project.view.draw.selected(w, h)
            && !ed.playing
            && !matches!(self.drag, Some(Drag::Transform { .. }))
        {
            if self.ants.as_ref().is_none_or(|a| a.0 != s.serial()) {
                self.ants = Some((s.serial(), s.outline()));
            }
            if let Some((_, lines)) = &self.ants {
                draw_ants(p, lines, page);
            }
        }
        self.draw_tool_marks(ctx, p, ed, page);
    }

    /// Draws the Transform tool's box (or net) and its handles.
    pub fn draw_selection(&self, painter: &egui::Painter, page: Page) {
        let Some(x) = &self.xf else { return };
        let accent = theme::ACCENT;
        let shadow = Color32::from_black_alpha(120);
        let line = |a: Pos2, b: Pos2| {
            painter.line_segment([a, b], egui::Stroke::new(2.5, shadow));
            painter.line_segment([a, b], egui::Stroke::new(1.5, accent));
        };
        let now = x.now.as_ref().unwrap_or(&x.shape);
        let nodes = x.nodes(self.opt.xf).iter().map(|q| page.at(*q)).collect::<Vec<_>>();
        if let Reshape::Bend { to: halos_core::warp::Bend::Net(_), .. } = now {
            // The net, as the picture bends.
            let b = x.from;
            let at = |u: f32, v: f32| page.at(now.map([b[0] + (b[2] - b[0]) * u, b[1] + (b[3] - b[1]) * v]));
            for k in 0..4 {
                let t = k as f32 / 3.0;
                for (turned, wide) in [(false, k == 0 || k == 3), (true, k == 0 || k == 3)] {
                    let pts: Vec<Pos2> = (0..=24).map(|i| i as f32 / 24.0).map(|s| if turned { at(t, s) } else { at(s, t) }).collect();
                    painter.add(egui::Shape::line(pts, egui::Stroke::new(if wide { 1.5 } else { 1.0 }, if wide { accent } else { accent.gamma_multiply(0.6) })));
                }
            }
        } else {
            let c = x.box_now().map(|q| page.at(q));
            for i in 0..4 {
                line(c[i], c[(i + 1) % 4]);
            }
        }
        if let Some((mid, handle)) = x.stem(self.opt.xf, page) {
            line(mid, handle - (handle - mid).normalized() * 8.0);
            let rotating = self.is_rotating();
            let font = egui::FontId::proportional(if rotating { 16.5 } else { 15.0 });
            let color = if rotating { theme::mix(accent, Color32::WHITE, 0.35) } else { accent };
            painter.text(handle + vec2(0.0, 1.0), egui::Align2::CENTER_CENTER, icon::ARROW_CLOCKWISE, font.clone(), shadow);
            painter.text(handle, egui::Align2::CENTER_CENTER, icon::ARROW_CLOCKWISE, font, color);
        }
        let active = self.active_corner();
        for (i, c) in nodes.iter().enumerate() {
            let on = active == Some(i);
            let r = Rect::from_center_size(*c, vec2(1.0, 1.0) * if on { 8.0 } else { 6.0 });
            painter.rect_filled(r, egui::CornerRadius::same(1), if on { accent } else { Color32::WHITE });
            painter.rect_stroke(r, egui::CornerRadius::same(1), egui::Stroke::new(1.2, if on { Color32::WHITE } else { accent }), egui::StrokeKind::Outside);
        }
        if let Some((at, text)) = self.transform_badge(page) {
            badge(painter, at, &text);
        }
    }
}

/// Thin lines between the pixels that are on screen.
fn pixel_grid(p: &egui::Painter, page: Page, w: u32, h: u32) {
    let c = p.clip_rect();
    let seen = [c.left_top(), c.right_top(), c.right_bottom(), c.left_bottom()].map(|q| page.to_canvas(q));
    let span = |v: [f32; 4], n: u32| {
        let (a, b) = v.iter().fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
        (a.floor().clamp(0.0, n as f32) as u32, b.ceil().clamp(0.0, n as f32) as u32)
    };
    let (x0, x1) = span(seen.map(|q| q.x), w);
    let (y0, y1) = span(seen.map(|q| q.y), h);
    // Stronger as the pixels get bigger.
    let a = (18.0 + (page.scale - GRID_FROM) * 2.5).clamp(18.0, 52.0) as u8;
    let s = egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(120, 120, 120, a));
    for x in x0..=x1 {
        p.line_segment([page.at([x as f32, y0 as f32]), page.at([x as f32, y1 as f32])], s);
    }
    for y in y0..=y1 {
        p.line_segment([page.at([x0 as f32, y as f32]), page.at([x1 as f32, y as f32])], s);
    }
}

/// A small dark label, its left middle at `at`.
pub(super) fn badge(painter: &egui::Painter, at: Pos2, text: &str) {
    let galley = painter.layout_no_wrap(text.to_string(), egui::FontId::proportional(11.0), Color32::WHITE);
    let at = pos2(at.x, at.y - galley.size().y * 0.5);
    painter.rect_filled(Rect::from_min_size(at, galley.size()).expand2(vec2(5.0, 2.0)), egui::CornerRadius::same(4), Color32::from_black_alpha(190));
    painter.galley(at, galley, Color32::WHITE);
}

fn tile_quad(page: Page, at: (i32, i32)) -> [Pos2; 4] {
    let (x, y, t) = ((at.0 * TILE) as f32, (at.1 * TILE) as f32, TILE as f32);
    page.quad([x, y, x + t, y + t])
}

fn draw_quad(painter: &egui::Painter, id: egui::TextureId, page: Page, quad: [Pos2; 4], tint: Color32) {
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    if page.is_flat() {
        painter.image(id, Rect::from_min_max(quad[0], quad[2]), uv, tint);
    } else {
        textured_quad(painter, id, quad, uv, tint);
    }
}

/// A picture on any four corners (clockwise from its top left).
pub fn textured_quad(painter: &egui::Painter, id: egui::TextureId, quad: [Pos2; 4], uv: Rect, tint: Color32) {
    let mut mesh = egui::Mesh::with_texture(id);
    for (pos, uv) in quad.into_iter().zip([uv.left_top(), uv.right_top(), uv.right_bottom(), uv.left_bottom()]) {
        mesh.vertices.push(egui::epaint::Vertex { pos, uv, color: tint });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
}

/// Covers everything around a turned page, so nothing sticks out over its edges.
pub fn cover_around(painter: &egui::Painter, page: Page, color: Color32) {
    let c = page.corners();
    let mid = c[0].lerp(c[2], 0.5);
    let mut mesh = egui::Mesh::default();
    for p in c {
        mesh.colored_vertex(p, color);
        mesh.colored_vertex(mid + (p - mid) * 60.0, color);
    }
    for i in 0..4u32 {
        let (a, b) = (i * 2, (i * 2 + 2) % 8);
        mesh.add_triangle(a, a + 1, b + 1);
        mesh.add_triangle(a, b + 1, b);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// The selection's edge as black and white dashes.
fn draw_ants(p: &egui::Painter, lines: &[[f32; 4]], page: Page) {
    const DASH: f32 = 5.0;
    let clip = p.clip_rect().expand(2.0);
    let mut mesh = egui::Mesh::default();
    let mut bar = |a: Pos2, b: Pos2, wide: f32, c: Color32| {
        let d = b - a;
        let n = if d.length() > 1e-3 { vec2(-d.y, d.x).normalized() * wide * 0.5 } else { vec2(0.0, wide * 0.5) };
        let k = mesh.vertices.len() as u32;
        for q in [a + n, b + n, b - n, a - n] {
            mesh.colored_vertex(q, c);
        }
        mesh.add_triangle(k, k + 1, k + 2);
        mesh.add_triangle(k, k + 2, k + 3);
    };
    for l in lines {
        let (a, b) = (page.at([l[0], l[1]]), page.at([l[2], l[3]]));
        if !Rect::from_two_pos(a, b).expand(1.0).intersects(clip) {
            continue;
        }
        bar(a, b, 1.6, Color32::from_black_alpha(200));
        // White where the distance along the diagonal falls in every other dash, so
        // dashes run on from one short edge to the next.
        let d = b - a;
        let steps = (d.length() / DASH).ceil().clamp(1.0, 2000.0) as usize;
        for k in 0..steps {
            let (q, r) = (a + d * (k as f32 / steps as f32), a + d * ((k + 1) as f32 / steps as f32));
            let m = q.lerp(r, 0.5);
            if ((m.x + m.y) / DASH).floor() as i64 % 2 == 0 {
                bar(q, r, 1.6, Color32::WHITE);
            }
        }
    }
    if !mesh.is_empty() {
        p.add(egui::Shape::mesh(mesh));
    }
}

pub(super) fn rot_vec(v: egui::Vec2, angle: f32) -> egui::Vec2 {
    if angle.abs() < 1e-6 {
        return v;
    }
    let (s, c) = angle.sin_cos();
    vec2(v.x * c - v.y * s, v.x * s + v.y * c)
}

/// Draws Vector Pen strokes as anti-aliased meshes in screen space (crisp at any zoom).
/// `alpha` scales their opacity; `ink` recolors them (onion skin).
fn draw_vectors(ctx: &egui::Context, painter: &egui::Painter, strokes: &[VectorStroke], page: Page, alpha: f32, ink: Option<Color32>) {
    if strokes.is_empty() || alpha <= 0.0 {
        return;
    }
    let clip = painter.clip_rect();
    // One physical pixel of soft edge.
    let feather = 1.0 / ctx.pixels_per_point();
    // Sample the line about every 1.5 points on screen.
    let step = (1.5 / page.scale).max(0.2);
    let mut mesh = egui::Mesh::default();
    for s in strokes {
        if !Rect::from_points(&page.quad(s.bounds())).intersects(clip) {
            continue;
        }
        let c = s.color;
        let base = match ink {
            Some(k) => [k.r(), k.g(), k.b()],
            None => [c[0], c[1], c[2]],
        };
        let a = c[3] as f32 / 255.0 * alpha;
        let line: Vec<(Pos2, f32)> = s.centerline(step).into_iter().map(|p| (page.to_screen(pos2(p.x, p.y)), s.radius(p.pressure) * page.scale)).collect();
        stroke_mesh(&mut mesh, &line, base, a, feather);
    }
    if !mesh.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
}

/// Adds one stroke to `mesh`: a strip along `line` (screen points and half-widths) with
/// round caps, and a `feather`-wide soft edge all around.
fn stroke_mesh(mesh: &mut egui::Mesh, line: &[(Pos2, f32)], rgb: [u8; 3], alpha: f32, feather: f32) {
    // Drop points too close to give a direction.
    let mut pts: Vec<(Pos2, f32)> = Vec::with_capacity(line.len());
    for &(p, r) in line {
        if pts.last().is_none_or(|(q, _): &(Pos2, f32)| q.distance(p) > 0.05) {
            pts.push((p, r));
        }
    }
    let Some(&(first, _)) = pts.first() else { return };
    let color = |k: f32| Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], (alpha * k * 255.0).round().clamp(0.0, 255.0) as u8);
    let clear = Color32::TRANSPARENT;
    // Thinner than the soft edge: fade it instead of drawing it thinner.
    let widths = |r: f32| ((r - feather * 0.5).max(0.0), (r - feather * 0.5).max(0.0) + feather, (2.0 * r / feather).min(1.0));
    let n = pts.len();
    let dir = |i: usize| {
        let (a, b) = (pts[i.saturating_sub(1)].0, pts[(i + 1).min(n - 1)].0);
        let d = b - a;
        if d.length() > 1e-4 { d.normalized() } else { vec2(1.0, 0.0) }
    };

    // The strip: per point, inner and outer edge on both sides.
    let start = mesh.vertices.len() as u32;
    for (i, &(p, r)) in pts.iter().enumerate() {
        let t = dir(i);
        let nrm = vec2(-t.y, t.x);
        let (inner, outer, k) = widths(r);
        mesh.colored_vertex(p + nrm * inner, color(k));
        mesh.colored_vertex(p - nrm * inner, color(k));
        mesh.colored_vertex(p + nrm * outer, clear);
        mesh.colored_vertex(p - nrm * outer, clear);
    }
    for i in 0..n.saturating_sub(1) as u32 {
        let (a, b) = (start + i * 4, start + (i + 1) * 4);
        // Inside, then the soft edge each side.
        mesh.add_triangle(a, a + 1, b + 1);
        mesh.add_triangle(a, b + 1, b);
        mesh.add_triangle(a + 2, a, b);
        mesh.add_triangle(a + 2, b, b + 2);
        mesh.add_triangle(a + 1, a + 3, b + 3);
        mesh.add_triangle(a + 1, b + 3, b + 1);
    }

    // Round caps: half circles at each end (a dot gets both).
    let last = pts[n - 1];
    for (center, r, out) in [(first, pts[0].1, -dir(0)), (last.0, last.1, dir(n - 1))] {
        let nrm = vec2(-out.y, out.x);
        let (inner, outer, k) = widths(r);
        let steps = ((outer * std::f32::consts::PI / 2.0).ceil() as u32).clamp(4, 48);
        let c = mesh.vertices.len() as u32;
        mesh.colored_vertex(center, color(k));
        for j in 0..=steps {
            let phi = j as f32 / steps as f32 * std::f32::consts::PI;
            let v = nrm * phi.cos() + out * phi.sin();
            mesh.colored_vertex(center + v * inner, color(k));
            mesh.colored_vertex(center + v * outer, clear);
        }
        for j in 0..steps {
            let (a, b) = (c + 1 + j * 2, c + 1 + (j + 1) * 2);
            mesh.add_triangle(c, a, b);
            mesh.add_triangle(a, a + 1, b + 1);
            mesh.add_triangle(a, b + 1, b);
        }
    }
}
