//! Draws the frame on the GPU when a clip in it has color, crop, a blend mode, effects or
//! a transition, or an adjustment layer covers it. (Other frames are drawn directly by
//! `canvas::paint_frame`, which costs less.)
//!
//! Each clip's shapes are rendered by egui's own renderer into a texture, run through its
//! effects (`halos_render::Fx`) and stacked; the finished frame is shown as one picture.
//! It is only redone when something in it changed.

use std::cell::RefCell;
use std::rc::Rc;

use eframe::{egui_wgpu, wgpu};
use egui::{Pos2, Rect};
use halos_core::{BlendMode, Clip, ClipSource, Frame, FrameRate, Id, MediaItem, Sequence, Shown, Track, TrackKind};
use halos_effects::ColorValues;
use halos_render::{Ctx, Fx, LayerBox, Pic, Step, Tex};

use crate::app::Editor;
use crate::panels::canvas::{self, Hit, View};

pub type Shared = Rc<RefCell<Compositor>>;

/// Frames drawn without the compositor before its textures are freed.
const IDLE_FRAMES: u32 = 60;

/// What a composited frame was made from: the same again needs no work.
struct Key {
    tracks: Vec<Track>,
    media: Vec<MediaItem>,
    rate: FrameRate,
    seq: (u32, u32),
    at: Frame,
    size: (u32, u32),
}

/// A finished frame: one for the monitor, one for exporting.
#[derive(Default)]
struct Out {
    key: Option<Key>,
    pic: Option<Pic>,
    id: Option<egui::TextureId>,
    hits: Vec<Hit>,
    slots: Vec<Id>,
    /// Drawn before its newest textures (video frames, text) reached the GPU, which
    /// happens at the end of each UI frame: draw it once more.
    stale: bool,
    /// A font was still being installed when it was drawn.
    font_wait: bool,
}

pub struct Compositor {
    rs: egui_wgpu::RenderState,
    fx: Fx,
    /// Where egui's renderer draws a clip.
    layer: Option<Tex>,
    enc: Option<wgpu::CommandEncoder>,
    outs: [Out; 2],
    idle: u32,
}

/// Effects that need no GPU pass: they change the clip's placement or outline.
fn is_vector(kind: &str) -> bool {
    matches!(kind, halos_core::SHAPE_MORPH | halos_core::DROP_SHADOW | halos_core::SMOOTH_SLOWMO | "transform" | "camera_shake") || kind.starts_with("audio_") || !halos_effects::catalog::is_ready(kind)
}

fn clip_needs_gpu(c: &Clip) -> bool {
    matches!(c.source, ClipSource::Adjustment)
        || c.blend != BlendMode::Normal
        || (c.color.enabled && !c.color.is_identity())
        || !c.crop.is_identity()
        || c.effects.iter().any(|e| e.enabled && !is_vector(&e.kind))
}

/// Does what's shown need the compositor?
pub fn needed(shown: &[Shown]) -> bool {
    shown.iter().any(|s| match s {
        Shown::Clip(c) => clip_needs_gpu(c),
        Shown::Transition { .. } => true,
    })
}

/// What each enabled video track shows at `at`, bottom layer first. Disabled clips
/// don't show, in transitions either.
pub fn shown(seq: &Sequence, at: Frame) -> Vec<Shown<'_>> {
    // Video tracks are stored V1 (the top) last.
    let on = |c: &Option<&Clip>| c.is_some_and(|c| !c.disabled);
    seq.tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Video && t.enabled)
        .filter_map(|t| match t.shown_at(at)? {
            Shown::Clip(c) => (!c.disabled).then_some(Shown::Clip(c)),
            Shown::Transition { from, to, transition, t } => {
                let (from, to) = (from.filter(|c| on(&Some(c))), to.filter(|c| on(&Some(c))));
                (from.is_some() || to.is_some()).then_some(Shown::Transition { from, to, transition, t })
            }
        })
        .collect()
}

/// An effect's values at `rel`, with defaults for any it doesn't have.
pub fn values(e: &halos_core::Effect, rel: f32) -> Vec<f32> {
    let mut v = halos_effects::catalog::effect(&e.kind).map(|s| s.defaults()).unwrap_or_default();
    for (i, p) in e.params.iter().enumerate() {
        match v.get_mut(i) {
            Some(x) => *x = p.at(rel),
            None => v.push(p.at(rel)),
        }
    }
    v
}

/// The clip's look as effect steps, in order: crop, color, then its effects.
fn steps(c: &Clip, rel: f32) -> Vec<Step> {
    let mut out = Vec::new();
    if !c.crop.is_identity() {
        let k = &c.crop;
        out.push(Step { id: "crop".into(), v: [&k.left, &k.right, &k.top, &k.bottom, &k.feather].iter().map(|p| p.at(rel)).collect(), text: String::new() });
    }
    if c.color.enabled && !c.color.is_identity() {
        let k = &c.color;
        out.push(Step::color(&ColorValues {
            exposure: k.exposure.at(rel),
            contrast: k.contrast.at(rel),
            highlights: k.highlights.at(rel),
            shadows: k.shadows.at(rel),
            saturation: k.saturation.at(rel),
            vibrance: k.vibrance.at(rel),
            temperature: k.temperature.at(rel),
            tint: k.tint.at(rel),
            lift: k.lift,
            gamma: k.gamma,
            gain: k.gain,
        }));
    }
    let special = ["transform_motion_blur", "frame_blend", "blend_mode", halos_core::SMOOTH_SLOWMO];
    out.extend(c.effects.iter().filter(|e| e.enabled && !special.contains(&e.kind.as_str())).map(|e| Step { id: e.kind.clone(), v: values(e, rel), text: e.text.clone() }));
    out
}

/// The clip's blend mode (a Blend Mode effect wins), as the shader's number.
fn blend_of(c: &Clip, rel: f32) -> u32 {
    match c.effects.iter().find(|e| e.enabled && e.kind == "blend_mode") {
        Some(e) => values(e, rel)[0].round().clamp(0.0, 8.0) as u32,
        None => BlendMode::ALL.iter().position(|b| *b == c.blend).unwrap_or(0) as u32,
    }
}

fn opacity(c: &Clip, rel: f32) -> f32 {
    (c.transform.opacity.at(rel) / 100.0).clamp(0.0, 1.0)
}

/// The moments and source frames a clip is drawn at to make one frame: (frames into the
/// clip, source frame offset, weight). More than one with motion blur or frame blending.
fn samples(c: &Clip, rel: f32) -> Vec<(f32, i64, f32)> {
    let find = |k: &str| c.effects.iter().find(|e| e.enabled && e.kind == k).map(|e| values(e, rel));
    let mut times = vec![(rel, 1.0f32)];
    if let Some(v) = find("transform_motion_blur") {
        let t = &c.transform;
        let moves = [&t.pos_x, &t.pos_y, &t.scale, &t.rotation].iter().any(|p| p.is_animated()) || c.effects.iter().any(|e| e.enabled && (e.kind == "camera_shake" || (e.kind == "transform" && e.params.iter().any(|p| p.is_animated()))));
        let (open, n) = (v[0] / 360.0, v[1].round().clamp(2.0, 32.0) as usize);
        if moves && open > 0.0 {
            times = (0..n).map(|i| ((rel + (i as f32 / (n - 1) as f32 - 0.5) * open).max(0.0), 1.0 / n as f32)).collect();
        }
    }
    let mut frames = vec![(0i64, 1.0f32)];
    if let Some(v) = find("frame_blend").filter(|_| matches!(c.source, ClipSource::Media(_)) && !c.freeze) {
        let (n, mix) = (v[0].round().clamp(1.0, 8.0) as i64, (v[1] / 100.0).clamp(0.0, 1.0));
        if n > 1 && mix > 0.0 {
            frames = (0..n).map(|i| (i - (n - 1) / 2, mix / n as f32)).map(|(o, w)| (o, if o == 0 { w + 1.0 - mix } else { w })).collect();
        }
    }
    times.iter().flat_map(|(t, a)| frames.iter().map(move |(o, b)| (*t, *o, a * b))).collect()
}

impl Compositor {
    pub fn new(rs: &egui_wgpu::RenderState) -> Shared {
        Rc::new(RefCell::new(Compositor { fx: Fx::new(&rs.device, &rs.queue), rs: rs.clone(), layer: None, enc: None, outs: Default::default(), idle: 0 }))
    }

    /// The last frame drawn still misses something that is on its way to the GPU.
    pub fn stale(&self) -> bool {
        self.outs.iter().any(|o| o.stale)
    }

    /// Call when a frame was drawn without the compositor: frees its memory after a while.
    pub fn rest(&mut self) {
        self.outs.iter_mut().for_each(|o| o.stale = false);
        if self.idle < IDLE_FRAMES {
            self.idle += 1;
            if self.idle == IDLE_FRAMES {
                let mut r = self.rs.renderer.write();
                for o in &mut self.outs {
                    if let Some(id) = o.id.take() {
                        r.free_texture(&id);
                    }
                    *o = Out::default();
                }
                drop(r);
                self.layer = None;
                self.fx.trim();
            }
        }
    }

    /// Paints the frame into `frame` and returns what was drawn, bottom to top.
    pub fn paint(&mut self, p: &egui::Painter, frame: Rect, ed: &Editor, shown: &[Shown], at: Frame) -> Vec<Hit> {
        self.idle = 0;
        let ctx = p.ctx();
        let export = ed.export.is_some();
        let ppp = ctx.pixels_per_point() * if export { 1.0 } else { ed.quality };
        let px = |v: f32| (v * ppp).round().clamp(2.0, 8192.0) as u32;
        let size = (px(frame.width()), px(frame.height()));
        let seq = ed.seq();
        let slot = export as usize;
        // The last export's frame isn't needed anymore.
        if !export && let Some(id) = self.outs[1].id.take() {
            self.rs.renderer.write().free_texture(&id);
            self.outs[1] = Out::default();
        }
        let o = &self.outs[slot];
        let same = o.key.as_ref().is_some_and(|k| k.at == at && k.size == size && k.rate == seq.rate && k.seq == (seq.width, seq.height) && k.tracks == seq.tracks && k.media == ed.project.media);
        if !same || o.stale || export || ed.frames.uploaded() {
            let (pic, hits) = self.compose(ctx, frame.size(), size, ed, shown, at);
            let mut r = self.rs.renderer.write();
            let o = &mut self.outs[slot];
            match o.id {
                Some(id) => r.update_egui_texture_from_wgpu_texture(&self.rs.device, &pic.view, wgpu::FilterMode::Linear, id),
                None => o.id = Some(r.register_native_texture(&self.rs.device, &pic.view, wgpu::FilterMode::Linear)),
            }
            drop(r);
            o.pic = Some(pic);
            o.hits = hits;
            o.slots = ed.frames.used();
            // A font's letters are first drawn, and sent, in the pass it becomes ready.
            let fonts = crate::theme::fonts_settled(ctx);
            o.stale = !same || ed.frames.uploaded() || !fonts || o.font_wait;
            o.font_wait = !fonts;
            if o.stale && !ed.playing {
                ctx.request_repaint();
            }
            match &mut o.key {
                Some(k) if k.tracks == seq.tracks && k.media == ed.project.media => {
                    (k.at, k.size, k.rate, k.seq) = (at, size, seq.rate, (seq.width, seq.height));
                }
                k => *k = Some(Key { tracks: seq.tracks.clone(), media: ed.project.media.clone(), rate: seq.rate, seq: (seq.width, seq.height), at, size }),
            }
        } else {
            ed.frames.keep(&o.slots);
        }
        let o = &self.outs[slot];
        if let Some(id) = o.id {
            p.image(id, frame, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), egui::Color32::WHITE);
        }
        o.hits.iter().map(|h| h.moved(frame.min.to_vec2())).collect()
    }

    fn compose(&mut self, ctx: &egui::Context, points: egui::Vec2, size: (u32, u32), ed: &Editor, shown: &[Shown], at: Frame) -> (Pic, Vec<Hit>) {
        self.fx.begin();
        let full = LayerBox { center: [size.0 as f32 / 2.0, size.1 as f32 / 2.0], half_w: [size.0 as f32 / 2.0, 0.0], half_h: [0.0, size.1 as f32 / 2.0] };
        let cx = Ctx { scale: size.1 as f32 / 1080.0, frame: at, seconds: 0.0, layer: full };
        let mut job = Job { gpu: self, ctx, ed, points, size, at, cx, hits: Vec::new() };
        let mut acc = job.clear();
        for s in shown {
            acc = match s {
                Shown::Clip(c) if matches!(c.source, ClipSource::Adjustment) => job.adjust(acc, c),
                Shown::Clip(c) => {
                    let rel = (at - c.start) as f32;
                    let pic = job.clip(c, true);
                    job.over(&acc, &pic, blend_of(c, rel), opacity(c, rel))
                }
                Shown::Transition { from, to, transition, t } => {
                    // An adjustment layer fades in and out instead.
                    if let Some(c) = from.or(*to).filter(|c| matches!(c.source, ClipSource::Adjustment)) {
                        let k = if from.is_some() { 1.0 - t } else { *t };
                        job.adjust_by(acc, c, k)
                    } else {
                        let a = job.side(*from, *to, at);
                        let b = job.side(*to, None, at);
                        let v = transition.params.clone();
                        let cx = job.cx;
                        let pic = job.run(|fx, e| fx.transition(e, &transition.kind, &a, &b, *t, &v, &cx));
                        let top = to.or(*from).expect("one side is there");
                        job.over(&acc, &pic, blend_of(top, (at - top.start) as f32), 1.0)
                    }
                }
            };
        }
        let hits = job.hits;
        self.flush();
        (acc, hits)
    }

    /// Sends the work recorded so far to the GPU.
    fn flush(&mut self) {
        if let Some(e) = self.enc.take() {
            self.rs.queue.submit([e.finish()]);
        }
    }
}

/// One frame being put together.
struct Job<'a> {
    gpu: &'a mut Compositor,
    ctx: &'a egui::Context,
    ed: &'a Editor,
    /// The frame's size in points (layers are drawn with its corner at 0,0) and pixels.
    points: egui::Vec2,
    size: (u32, u32),
    at: Frame,
    cx: Ctx,
    hits: Vec<Hit>,
}

impl Job<'_> {
    fn run<R>(&mut self, f: impl FnOnce(&mut Fx, &mut wgpu::CommandEncoder) -> R) -> R {
        let g = &mut *self.gpu;
        let enc = g.enc.get_or_insert_with(|| g.rs.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("halos-frame") }));
        f(&mut g.fx, enc)
    }

    fn clear(&mut self) -> Pic {
        let (w, h) = self.size;
        self.run(|fx, e| fx.clear(e, w, h))
    }

    fn over(&mut self, below: &Pic, top: &Pic, blend: u32, opacity: f32) -> Pic {
        let cx = self.cx;
        self.run(|fx, e| fx.over(e, below, top, blend, opacity, &cx))
    }

    /// One side of a transition: the clip at its own opacity, or nothing.
    fn side(&mut self, clip: Option<&Clip>, other: Option<&Clip>, at: Frame) -> Pic {
        let Some(c) = clip else { return self.clear() };
        // Clicks land on the clip that is really there.
        let here = c.contains(at) || other.is_none();
        let pic = self.clip(c, here && c.contains(at));
        let k = opacity(c, (at - c.start) as f32);
        if k >= 1.0 {
            return pic;
        }
        let none = self.clear();
        self.over(&none, &pic, 0, k)
    }

    /// Draws a clip and runs it through its effects.
    fn clip(&mut self, c: &Clip, hit: bool) -> Pic {
        let rel = (self.at - c.start) as f32;
        let list = samples(c, rel);
        let mut pic: Option<Pic> = None;
        let mut layer = self.cx.layer;
        let single = list.len() == 1;
        let mut sum = (!single).then(|| self.clear());
        // The sample nearest the frame's own moment says where the clip is.
        let mid = list.len() / 2;
        for (i, (t, offset, weight)) in list.into_iter().enumerate() {
            let (drawn, img) = self.draw(c, View { rel: t, alpha: Some(1.0), shadow: false, source_offset: offset });
            if let Some(d) = drawn.filter(|_| i == mid) {
                layer = self.layer_box(&d.corners);
                if hit {
                    self.hits.push(d.hit);
                }
            }
            match &mut sum {
                Some(s) => {
                    let cx = self.cx;
                    let next = self.run(|fx, e| fx.add(e, s, &img, weight, &cx));
                    *s = next;
                }
                None => pic = Some(img),
            }
        }
        let pic = pic.or(sum).expect("at least one sample");
        self.steps(pic, c, rel, layer)
    }

    fn steps(&mut self, mut pic: Pic, c: &Clip, rel: f32, layer: LayerBox) -> Pic {
        let cx = Ctx { seconds: rel / self.ed.seq().rate.as_f64().max(1.0) as f32, layer, ..self.cx };
        for s in steps(c, rel) {
            // Advance Lighting with a normal map of its own: the map is drawn as the clip is.
            if s.id == halos_effects::light::ID
                && let Some(map) = self.light_map(c, &s.text, s.v[halos_effects::light::p::QUALITY], rel)
            {
                pic = self.run(|fx, e| fx.light(e, &pic, Some(&map), &s.v, &cx));
                continue;
            }
            pic = self.run(|fx, e| fx.step(e, pic, &s, &cx));
        }
        pic
    }

    /// The normal map an Advance Lighting effect names (a picture or video of the
    /// project), placed, timed and masked like the clip itself.
    fn light_map(&mut self, c: &Clip, text: &str, quality: f32, rel: f32) -> Option<Pic> {
        let map = halos_core::light_map(&self.ed.project, text).filter(|m| m.suits(quality))?;
        // A map Halos made begins where the clip did. Outside it, its first or last frame stays.
        let source_in = c.source_in - self.ed.seq().rate.seconds_to_frames(map.start);
        // An id of its own, so its frames don't take the place of the clip's.
        let mut twin = Clip { id: c.id.variant(0x4c49_4748), source: ClipSource::Media(map.media), source_in, effects: Vec::new(), ..c.clone() };
        twin.set_smooth(c.smooth());
        Some(self.draw(&twin, View { rel, alpha: Some(1.0), shadow: false, source_offset: 0 }).1)
    }

    fn adjust(&mut self, below: Pic, c: &Clip) -> Pic {
        self.adjust_by(below, c, 1.0)
    }

    /// Everything below, changed by an adjustment layer where its masks let it.
    fn adjust_by(&mut self, below: Pic, c: &Clip, k: f32) -> Pic {
        let rel = (self.at - c.start) as f32;
        let mut look = c.clone();
        look.crop = Default::default();
        let changed = self.steps(below.clone(), &look, rel, self.cx.layer);
        let (_, mut matte) = self.draw(c, View { rel, alpha: Some(1.0), shadow: false, source_offset: 0 });
        if !c.crop.is_identity() {
            let only = Clip { crop: c.crop.clone(), ..Clip::new("", ClipSource::Adjustment, c.start, c.duration) };
            matte = self.steps(matte, &only, rel, self.cx.layer);
        }
        let (cx, k) = (self.cx, k * opacity(c, rel));
        self.run(|fx, e| fx.adjust(e, &below, &changed, &matte, k, &cx))
    }

    fn layer_box(&self, q: &[Pos2; 4]) -> LayerBox {
        let k = self.size.0 as f32 / self.points.x.max(1e-3);
        let c = (q[0].to_vec2() + q[2].to_vec2()) * 0.5 * k;
        let (w, h) = ((q[1] - q[0]) * 0.5 * k, (q[3] - q[0]) * 0.5 * k);
        LayerBox { center: [c.x, c.y], half_w: [w.x, w.y], half_h: [h.x, h.y] }
    }

    /// Renders one clip's shapes into a picture of its own.
    fn draw(&mut self, c: &Clip, view: View) -> (Option<canvas::Drawn>, Pic) {
        let rect = Rect::from_min_size(Pos2::ZERO, self.points);
        let id = egui::LayerId::new(egui::Order::Background, egui::Id::unique("halos-compositor"));
        let painter = egui::Painter::new(self.ctx.clone(), id, rect);
        let drawn = canvas::paint_clip(&painter, rect, self.ed, c, self.at, view);
        // Taken back, so they never reach the screen.
        let list = self.ctx.graphics_mut(|g| std::mem::take(g.entry(id)));
        let shapes: Vec<egui::epaint::ClippedShape> = list.all_entries().cloned().collect();
        let ppp = self.size.0 as f32 / self.points.x.max(1e-3);
        let prims = self.ctx.tessellate(shapes, ppp);
        let (w, h) = self.size;
        let sd = egui_wgpu::ScreenDescriptor { size_in_pixels: [w, h], pixels_per_point: ppp };
        // egui's vertex buffers are shared, so what was recorded before must run first.
        self.gpu.flush();
        let g = &mut *self.gpu;
        if g.layer.as_ref().is_none_or(|t| (t.w, t.h) != (w, h)) {
            g.layer = Some(halos_render::make_texture(&g.rs.device, w, h, g.rs.target_format));
        }
        let mut enc = g.rs.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("halos-layer") });
        let layer = g.layer.as_ref().expect("just made");
        let mut renderer = g.rs.renderer.write();
        let cmds = renderer.update_buffers(&g.rs.device, &g.rs.queue, &mut enc, &prims, &sd);
        let mut pass = halos_render::clear_pass(&mut enc, &layer.view).forget_lifetime();
        renderer.render(&mut pass, &prims, &sd);
        drop(pass);
        drop(renderer);
        let pic = g.fx.import(&mut enc, layer, &self.cx);
        g.rs.queue.submit(cmds.into_iter().chain([enc.finish()]));
        (drawn, pic)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use halos_core::{Edit, Project, ShapeKind, ShapeStyle, Transition, ops};
    use std::sync::Arc;

    const W: usize = 480;
    const H: usize = 270;

    /// An editor drawing on a real GPU, off screen. `None` without one.
    struct Rig {
        ctx: egui::Context,
        rs: egui_wgpu::RenderState,
        ed: Editor,
    }

    fn rig() -> Option<Rig> {
        // The backend the app uses (see main.rs); others may not even load here.
        let backends = if cfg!(windows) { wgpu::Backends::DX12 } else { wgpu::Backends::all() };
        let inst = wgpu::Instance::new(wgpu::InstanceDescriptor { backends, ..wgpu::InstanceDescriptor::new_without_display_handle() });
        let adapter = pollster::block_on(inst.request_adapter(&Default::default())).ok()?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).ok()?;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let renderer = egui_wgpu::Renderer::new(&device, format, Default::default());
        let rs = egui_wgpu::RenderState { instance: inst, adapter, available_adapters: vec![], device, queue, target_format: format, renderer: Arc::new(egui::mutex::RwLock::new(renderer)) };
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut ed = Editor::new(Project::new("T"));
        ed.gpu = Some(Compositor::new(&rs));
        Some(Rig { ctx, rs, ed })
    }

    impl Rig {
        fn add(&mut self, layer: usize, c: Clip) -> Id {
            let (track, id) = (self.ed.seq().tracks[layer].id, c.id);
            assert!(self.ed.edit(Edit::AddClip { track, clip: c }), "{}", self.ed.status);
            id
        }

        fn change(&mut self, id: Id, f: impl FnOnce(&mut Clip)) {
            let mut c = self.ed.seq().find_clip(id).unwrap().1.clone();
            f(&mut c);
            assert!(self.ed.edit(Edit::ReplaceClip { clip: c }), "{}", self.ed.status);
        }

        /// The frame at `at` as the monitor shows it, after a few UI frames.
        fn shot(&mut self, at: Frame, name: &str) -> impl Fn(usize, usize) -> [i32; 3] + use<> {
            self.ed.playhead = at as f64;
            let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(W as f32, H as f32));
            let mut last = None;
            for _ in 0..4 {
                let input = egui::RawInput { screen_rect: Some(rect), ..Default::default() };
                let ed = &self.ed;
                let mut out = self.ctx.run_ui(input, |ui| {
                    ed.frames.begin_frame(ui.ctx());
                    canvas::paint_frame(&ui.painter_at(rect), rect, ed);
                });
                let mut r = self.rs.renderer.write();
                for (id, d) in out.textures_delta.set.iter().flat_map(|(id, all)| all.iter().map(move |d| (id, d))) {
                    r.update_texture(&self.rs.device, &self.rs.queue, *id, d);
                }
                out.textures_delta.clear();
                last = Some(out);
            }
            let out = last.unwrap();
            let prims = self.ctx.tessellate(out.shapes, 1.0);
            let sd = egui_wgpu::ScreenDescriptor { size_in_pixels: [W as u32, H as u32], pixels_per_point: 1.0 };
            let t = halos_render::make_texture(&self.rs.device, W as u32, H as u32, self.rs.target_format);
            let mut enc = self.rs.device.create_command_encoder(&Default::default());
            let mut r = self.rs.renderer.write();
            r.update_buffers(&self.rs.device, &self.rs.queue, &mut enc, &prims, &sd);
            let mut pass = halos_render::clear_pass(&mut enc, &t.view).forget_lifetime();
            r.render(&mut pass, &prims, &sd);
            drop(pass);
            let stride = (W * 4).div_ceil(256) * 256;
            let buf = self.rs.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (stride * H) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
            enc.copy_texture_to_buffer(t.tex.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride as u32), rows_per_image: None } }, t.tex.size());
            self.rs.queue.submit([enc.finish()]);
            buf.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
            self.rs.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let data = buf.slice(..).get_mapped_range().unwrap().to_vec();
            // HALOS_TEST_PNG=folder keeps the pictures, to look at.
            if let Some(dir) = std::env::var_os("HALOS_TEST_PNG") {
                let img = image::RgbaImage::from_fn(W as u32, H as u32, |x, y| {
                    let o = y as usize * stride + x as usize * 4;
                    image::Rgba([data[o], data[o + 1], data[o + 2], 255])
                });
                img.save(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
            }
            move |x, y| {
                let o = y * stride + x * 4;
                [data[o] as i32, data[o + 1] as i32, data[o + 2] as i32]
            }
        }
    }

    fn solid(rgba: [u8; 4], start: Frame) -> Clip {
        Clip::new("solid", ClipSource::Color { rgba }, start, 60)
    }

    fn near(a: [i32; 3], b: [i32; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 3)
    }

    fn effect(id: &str, v: &[f32]) -> halos_core::Effect {
        halos_agent::tools::new_effect(id, Some(v)).unwrap()
    }

    #[test]
    fn looks_reach_the_picture() {
        let Some(mut r) = rig() else { return };
        let tracks = r.ed.seq().tracks.len();
        assert!(tracks >= 3, "V3 at the bottom, V1 on top");
        let back = r.add(0, solid([200, 100, 40, 255], 0));
        let px = r.shot(10, "plain");
        assert!(near(px(100, 100), [200, 100, 40]) && r.ed.gpu.as_ref().unwrap().borrow().outs[0].pic.is_none(), "no compositor needed");

        // Color, then an effect on top of it.
        r.change(back, |c| c.color.saturation = 0.0.into());
        let px = r.shot(10, "gray");
        let g = px(100, 100);
        assert!(g[0] == g[1] && g[1] == g[2] && g[0] > 100, "{g:?}");
        r.change(back, |c| {
            c.color = Default::default();
            c.effects.push(effect("invert", &[100.0]));
        });
        assert!(near(r.shot(10, "invert")(100, 100), [55, 155, 215]));

        // Crop shows what's below; blend modes mix with it.
        r.change(back, |c| c.effects.clear());
        let top = r.add(1, solid([128, 128, 128, 255], 0));
        r.change(top, |c| {
            c.crop.left = 50.0.into();
            c.blend = BlendMode::Multiply;
        });
        let px = r.shot(10, "crop_multiply");
        assert!(near(px(100, 100), [200, 100, 40]) && near(px(380, 100), [100, 50, 20]), "{:?} {:?}", px(100, 100), px(380, 100));

        // An adjustment layer inverts all of it, but not what's above it.
        let (e, adj) = ops::adjustment_layer(r.ed.seq(), 0, 60);
        r.ed.edit(e);
        r.change(adj, |c| c.effects.push(effect("invert", &[100.0])));
        let px = r.shot(10, "adjustment");
        assert!(near(px(100, 100), [55, 155, 215]) && near(px(380, 100), [155, 205, 235]), "{:?} {:?}", px(100, 100), px(380, 100));
        // Half as strong at half opacity.
        r.change(adj, |c| c.transform.opacity = 50.0.into());
        assert!(near(r.shot(10, "adjustment_half")(100, 100), [128, 128, 128]));
    }

    #[test]
    fn smooth_slow_motion_reaches_the_picture() {
        if !halos_media::ffmpeg::available() {
            return;
        }
        let Some(mut r) = rig() else { return };
        let mut m = MediaItem::new("zoom.mp4", format!("{}/../../samples/Mandelbrot_Zoom.mp4", env!("CARGO_MANIFEST_DIR")), halos_core::MediaKind::Video, "");
        (m.width, m.height, m.fps, m.duration_secs) = (1920, 1080, 30.0, Some(8.0));
        let mut c = Clip::new("zoom", ClipSource::Media(m.id), 0, 80);
        (c.source_in, c.speed) = (100, 25.0);
        r.ed.project.media.push(m);
        let id = r.add(0, c);
        // Five frames of the sequence: one frame of the video goes by in four.
        let run = |r: &mut Rig, name: &str| -> Vec<Vec<[i32; 3]>> {
            (8..13)
                .map(|at| {
                    for _ in 0..400 {
                        let px = r.shot(at, &format!("{name}_{at}"));
                        if r.ed.picture_settled() {
                            return (0..H).step_by(3).flat_map(|y| (0..W).step_by(3).map(move |x| (x, y))).map(|(x, y)| px(x, y)).collect();
                        }
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    panic!("{name}: frame {at} never came");
                })
                .collect()
        };
        let differs = |a: &[[i32; 3]], b: &[[i32; 3]]| a.iter().zip(b).map(|(a, b)| (0..3).map(|c| (a[c] - b[c]).abs()).sum::<i32>()).sum::<i32>() as f32 / a.len() as f32;
        let plain = run(&mut r, "slow_plain");
        let step = differs(&plain[0], &plain[4]);
        assert!(step > 3.0 && (1..4).all(|k| plain[k] == plain[0]), "three repeats, then a jump of {step}");
        r.change(id, |c| c.set_smooth(Some(halos_core::Smooth::Motion)));
        let smooth = run(&mut r, "slow_smooth");
        assert!(r.ed.gpu.as_ref().unwrap().borrow().outs[0].pic.is_none(), "no compositor needed");
        assert_eq!(smooth[0], plain[0], "the video's own frames stay");
        for k in 1..5 {
            let d = differs(&smooth[k - 1], &smooth[k]);
            assert!(d > step * 0.1 && d < step * 0.8, "frame {k} moves by {d} of {step}");
        }
        // The Inspector has the setting.
        r.ed.selection = vec![id];
        let ed = &mut r.ed;
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(320.0, 2400.0));
        let mut text = String::new();
        for _ in 0..2 {
            let mut out = r.ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| crate::panels::inspector::clip_effects(ui, ed));
            out.textures_delta.clear();
            text = out.shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(format!("{}\n", t.galley.text())) } else { None }).collect();
        }
        assert!(text.contains("Smooth Slow-Mo") && text.contains("Motion") && !text.contains("below 100 % to see"), "{text}");
    }

    #[test]
    fn transitions_reach_the_picture() {
        let Some(mut r) = rig() else { return };
        let a = r.add(0, solid([255, 0, 0, 255], 0));
        r.add(0, solid([0, 0, 255, 255], 60));
        let tr = |k: &str, d| Some(Transition { kind: k.into(), duration: d, params: vec![], pace: Default::default() });
        let e = ops::set_transition(r.ed.seq(), a, false, tr("cross_dissolve", 21)).unwrap();
        r.ed.edit(e);
        let p = r.shot(60, "dissolve")(240, 135);
        assert!((p[0] - 128).abs() < 12 && (p[2] - 128).abs() < 12, "{p:?}");
        let e = ops::set_transition(r.ed.seq(), a, false, tr("wipe", 21)).unwrap();
        r.ed.edit(e);
        let px = r.shot(60, "wipe");
        let (l, m) = (px(20, 135), px(460, 135));
        assert!(near(l, [255, 0, 0]) && near(m, [0, 0, 255]) || near(l, [0, 0, 255]) && near(m, [255, 0, 0]), "{l:?} {m:?}");
        // A fade from nothing at the free start.
        let e = ops::set_transition(r.ed.seq(), a, true, tr("dip_black", 20)).unwrap();
        r.ed.edit(e);
        assert!(r.shot(1, "fade_in")(240, 135)[0] < 60);
        assert!(near(r.shot(30, "after")(240, 135), [255, 0, 0]));
    }

    #[test]
    fn shapes_blur_move_and_text_draws() {
        let Some(mut r) = rig() else { return };
        r.add(0, solid([20, 24, 40, 255], 0));
        let style = ShapeStyle { stroke: false, fill_color: [255, 200, 0, 255], ..ShapeStyle::new(ShapeKind::Rectangle, 400.0, 300.0) };
        let mut c = Clip::new("box", ClipSource::Shape { kind: ShapeKind::Rectangle, style }, 0, 60);
        c.transform.pos_x = (-400.0).into();
        c.effects.push(effect("gaussian_blur", &[40.0, 0.0, 0.0]));
        let id = r.add(1, c);
        let px = r.shot(10, "blur");
        let edge = px(190, 135);
        assert!(px(140, 135)[0] > 230 && edge[0] > 60 && edge[0] < 215, "soft edge: {edge:?}");
        // Moving fast, motion blur smears it sideways only.
        r.change(id, |c| {
            c.effects = vec![effect("transform_motion_blur", &[360.0, 16.0])];
            c.transform.pos_x.set_at(0, -400.0);
            c.transform.pos_x.toggle_animation(0);
            c.transform.pos_x.set_at(5, 400.0);
        });
        let px = r.shot(2, "motion");
        let (mid, x) = (px(218, 135), 218 + 50);
        assert!(mid[0] > 200 && (40..230).contains(&px(x, 135)[0]), "{mid:?} {:?}", px(x, 135));
        // Text goes through effects too, and shows from the first frames on.
        let mut t = Clip::new("t", ClipSource::Title { text: "HALOS".into(), style: halos_core::TitleStyle { size: 200.0, anim_in: halos_core::TitleAnim::None, ..Default::default() } }, 0, 60);
        t.effects.push(effect("glow", &[40.0, 40.0, 100.0]));
        t.effects.push(effect("drop_shadow", &[20.0, 135.0, 10.0, 100.0, 255.0, 0.0, 0.0]));
        r.change(id, |c| c.disabled = true);
        r.add(2, t);
        let px = r.shot(30, "text");
        let white = (0..W).filter(|x| px(*x, 135)[1] > 220).count();
        assert!(white > 30, "letters show: {white}");
    }

    #[test]
    fn advance_lighting_lights_a_clip_from_the_picture_or_a_normal_map() {
        use halos_effects::light::{self, p};
        let Some(mut r) = rig() else { return };
        r.add(0, solid([16, 18, 26, 255], 0));
        let style = ShapeStyle { stroke: false, fill_color: [210, 170, 120, 255], ..ShapeStyle::new(ShapeKind::Ellipse, 520.0, 520.0) };
        let id = r.add(1, Clip::new("ball", ClipSource::Shape { kind: ShapeKind::Ellipse, style }, 0, 60));
        let plain = r.shot(10, "light_off");
        let (l0, r0) = (plain(200, 135), plain(280, 135));
        assert!(near(l0, r0), "flat before: {l0:?} {r0:?}");
        // From the picture: the light is at the left, so the ball shades to the right.
        let mut v = halos_effects::catalog::effect(light::ID).unwrap().defaults();
        (v[p::X], v[p::Y], v[p::HEIGHT], v[p::ROUNDNESS], v[p::AMBIENT]) = (0.0, 30.0, 30.0, 120.0, 15.0);
        r.change(id, |c| c.effects.push(effect(light::ID, &v)));
        let px = r.shot(10, "light_standard");
        let (l, rt) = (px(195, 135), px(285, 135));
        assert!(l[0] > rt[0] + 25, "lit from the left: {l:?} {rt:?}");
        assert!(near(px(20, 20), [16, 18, 26]), "the background isn't lit: {:?}", px(20, 20));
        // With a normal map (a picture of the project): left half faces right, right half
        // left, so the shading turns around although the light stays where it is.
        let file = halos_scratch::dir().join(format!("halos-normals-{}.png", std::process::id()));
        image::RgbaImage::from_fn(64, 64, |x, _| image::Rgba(if x < 32 { [235, 128, 150, 255] } else { [20, 128, 150, 255] })).save(&file).unwrap();
        let mut m = MediaItem::new("normals.png", file.to_string_lossy(), halos_core::MediaKind::Image, "");
        (m.width, m.height) = (64, 64);
        let mid = m.id;
        r.ed.project.media.push(m);
        r.change(id, |c| c.effects[0].text = mid.0.to_string());
        let mut turned = false;
        for _ in 0..60 {
            let px = r.shot(10, "light_map");
            let (l, rt) = (px(195, 135), px(285, 135));
            if rt[0] > l[0] + 25 {
                turned = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        std::fs::remove_file(&file).ok();
        assert!(turned, "the map decides the surface");
        // The Inspector draws its controls, with a note for what this computer can't run.
        r.ed.selection = vec![id];
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(320.0, 700.0));
        let ed = &mut r.ed;
        let mut out = r.ctx.run_ui(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ui| crate::panels::inspector::clip_effects(ui, ed));
        out.textures_delta.clear();
        let mut text = String::new();
        for s in &out.shapes {
            if let egui::Shape::Text(t) = &s.shape {
                text += t.galley.text();
                text.push('\n');
            }
        }
        assert!(text.contains("Advance Lighting") && text.contains("Quality") && text.contains("Normal map") && text.contains("normals.png"), "{text}");
        for q in [light::Quality::High, light::Quality::Detailed] {
            let a = light::availability(q);
            assert!(!matches!(a, light::Availability::NeedsGpu(_)) || text.contains(&q.short_note(&a)), "a note for {q:?}: {text}");
        }
    }

    #[test]
    fn optical_flares_add_light_over_everything_at_every_quality() {
        use halos_effects::flare::{self, p};
        let Some(mut r) = rig() else { return };
        r.add(0, solid([16, 18, 40, 255], 0));
        let v = {
            let mut v = halos_effects::catalog::effect(flare::ID).unwrap().defaults();
            (v[p::X], v[p::Y]) = (25.0, 50.0);
            v
        };
        // On an adjustment layer: the whole scene, the light where it was put.
        let id = r.add(1, Clip::new("light", ClipSource::Adjustment, 0, 60));
        r.change(id, |c| c.effects.push(effect(flare::ID, &v)));
        let px = r.shot(10, "flare_full");
        assert!(px(120, 135).iter().all(|c| *c > 245), "white in the middle: {:?}", px(120, 135));
        assert!(px(140, 135)[0] > px(140, 135)[2], "warm around it: {:?}", px(140, 135));
        assert!(px(470, 5)[2] < 60, "dark far away: {:?}", px(470, 5));
        // A quarter of the pixels: the same light.
        r.ed.quality = 0.25;
        let small = r.shot(10, "flare_quarter");
        r.ed.quality = 1.0;
        let (mut off, mut n) = (0, 0);
        for y in (4..H - 4).step_by(3) {
            for x in (4..W - 4).step_by(3) {
                off += (0..3).map(|c| (px(x, y)[c] - small(x, y)[c]).abs()).sum::<i32>();
                n += 3;
            }
        }
        assert!((off as f32 / n as f32) < 2.5, "differs by {} of 255", off as f32 / n as f32);
        // On a small shape the light goes with the shape, and shines past its outline onto
        // what is below, which it never darkens.
        r.change(id, |c| c.disabled = true);
        let style = ShapeStyle { stroke: false, fill_color: [90, 90, 90, 255], ..ShapeStyle::new(ShapeKind::Rectangle, 200.0, 200.0) };
        let mut c = Clip::new("logo", ClipSource::Shape { kind: ShapeKind::Rectangle, style }, 0, 60);
        c.transform.pos_x = 480.0.into();
        let logo = r.add(2, c);
        let plain = r.shot(10, "flare_logo_off");
        let mut w = v.clone();
        (w[p::X], w[p::Y]) = (0.0, 50.0);
        r.change(logo, |c| c.effects.push(effect(flare::ID, &w)));
        let px = r.shot(10, "flare_logo");
        // Its left edge: 480 - 100 sequence pixels right of the middle.
        let edge = 240 + 380 / 4;
        assert!(px(edge, 135).iter().all(|c| *c > 245), "{:?}", px(edge, 135));
        assert!(px(edge - 20, 135)[0] > plain(edge - 20, 135)[0] + 20, "past the outline");
        for y in (2..H).step_by(7) {
            for x in (2..W).step_by(7) {
                assert!((0..3).all(|c| px(x, y)[c] >= plain(x, y)[c] - 1), "darker at {x}, {y}");
            }
        }
    }

    #[test]
    fn a_made_map_begins_where_the_clip_did_and_only_serves_its_quality() {
        use halos_effects::light::{self, p};
        if !halos_media::ffmpeg::available() {
            return;
        }
        let Some(mut r) = rig() else { return };
        let style = ShapeStyle { stroke: false, fill_color: [200, 200, 200, 255], ..ShapeStyle::new(ShapeKind::Rectangle, 800.0, 800.0) };
        let mut c = Clip::new("wall", ClipSource::Shape { kind: ShapeKind::Rectangle, style }, 0, 60);
        let fps = r.ed.seq().rate.as_f64();
        // The clip uses its source from 1 s on, and so does the map: its first second faces
        // the light at the left, its second one looks away.
        c.source_in = r.ed.seq().rate.seconds_to_frames(1.0);
        let id = r.add(0, c);
        let file = halos_scratch::dir().join(format!("halos-made-map-{}.mp4", std::process::id()));
        let side = |c: &str| format!("color=c={c}:s=64x64:r={fps}:d=1");
        let made = halos_media::ffmpeg::command("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", &side("0x148096"), "-f", "lavfi", "-i", &side("0xEB8096"), "-filter_complex", "concat=n=2", "-c:v", "libx264", "-crf", "10"]).arg(&file).status();
        assert!(made.is_ok_and(|s| s.success()));
        let mut m = MediaItem::new("map", file.to_string_lossy(), halos_core::MediaKind::Video, "");
        (m.width, m.height, m.duration_secs, m.fps, m.probed) = (64, 64, Some(2.0), fps, true);
        let mut v = halos_effects::catalog::effect(light::ID).unwrap().defaults();
        (v[p::QUALITY], v[p::X], v[p::Y], v[p::HEIGHT], v[p::AMBIENT]) = (1.0, 0.0, 50.0, 30.0, 10.0);
        let text = halos_core::LightMap { media: m.id, made: Some(1), start: 1.0 }.text();
        r.ed.project.media.push(m);
        r.change(id, |c| {
            c.effects.push(effect(light::ID, &v));
            c.effects[0].text = text;
        });
        let look = |r: &mut Rig, at: Frame| {
            // Until the map is decoded, however busy the computer is.
            for _ in 0..1200 {
                let red = r.shot(at, "made_map")(300, 135)[0];
                if r.ed.picture_settled() {
                    return red;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            panic!("the map never came at {at}");
        };
        let (early, late) = (look(&mut r, 5), look(&mut r, 5 + fps as Frame));
        assert!(early > late + 40, "the map's own first second comes first: {early} {late}");
        // For another quality it isn't the map: the surface is the picture's again, the same
        // all along.
        r.change(id, |c| c.effects[0].params[p::QUALITY] = halos_core::Param::new(0.0));
        let (a, b) = (look(&mut r, 5), look(&mut r, 5 + fps as Frame));
        std::fs::remove_file(&file).ok();
        assert!((a - b).abs() < 6, "{a} {b}");
    }

    /// Lights a picture of yours with a map the engine made, to look at:
    /// HALOS_TEST_PIC, HALOS_TEST_MAP (see halos-normals' example) and HALOS_TEST_PNG (a folder).
    #[test]
    #[ignore]
    fn a_picture_with_its_ai_map_to_look_at() {
        use halos_effects::light::{self, p};
        let var = |n: &str| std::env::var(n).unwrap_or_else(|_| panic!("set {n}"));
        let mut r = rig().expect("a graphics chip");
        let (w, h) = image::image_dimensions(var("HALOS_TEST_PIC")).unwrap();
        let ids = ["HALOS_TEST_PIC", "HALOS_TEST_MAP"].map(|n| {
            let mut m = MediaItem::new(n, var(n), halos_core::MediaKind::Image, "");
            (m.width, m.height, m.probed) = (w, h, true);
            let id = m.id;
            r.ed.project.media.push(m);
            id
        });
        let id = r.add(0, Clip::new("pic", ClipSource::Media(ids[0]), 0, 60));
        let mut v = halos_effects::catalog::effect(light::ID).unwrap().defaults();
        (v[p::QUALITY], v[p::HEIGHT], v[p::INTENSITY], v[p::AMBIENT]) = (1.0, 35.0, 170.0, 12.0);
        for (name, map, x) in [("pic_plain", None, 0.0), ("pic_standard", Some(false), 0.0), ("pic_map_left", Some(true), 0.0), ("pic_map_right", Some(true), 100.0)] {
            r.change(id, |c| {
                c.effects.clear();
                if let Some(mapped) = map {
                    v[p::X] = x;
                    let mut e = effect(light::ID, &v);
                    if mapped {
                        e.text = halos_core::LightMap { media: ids[1], made: Some(1), start: 0.0 }.text();
                    }
                    c.effects.push(e);
                }
            });
            for _ in 0..30 {
                let _ = r.shot(5, name);
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
        }
    }

    #[test]
    fn unchanged_frames_are_not_redrawn_and_memory_is_freed() {
        let Some(mut r) = rig() else { return };
        let id = r.add(0, solid([200, 100, 40, 255], 0));
        r.change(id, |c| c.color.exposure = 0.5.into());
        let _ = r.shot(10, "cache");
        let gpu = r.ed.gpu.clone().unwrap();
        assert!(!gpu.borrow().stale());
        let first = Rc::as_ptr(gpu.borrow().outs[0].pic.as_ref().unwrap());
        let _ = r.shot(10, "cache");
        assert_eq!(first, Rc::as_ptr(gpu.borrow().outs[0].pic.as_ref().unwrap()));
        r.change(id, |c| c.color = Default::default());
        for _ in 0..IDLE_FRAMES / 4 + 1 {
            let _ = r.shot(10, "idle");
        }
        assert!(gpu.borrow().outs[0].pic.is_none() && gpu.borrow().fx.pooled() == 0);
    }
}
