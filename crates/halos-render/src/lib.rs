//! The GPU side of the picture: effects, color, blend modes and transitions as shader
//! passes over whole-frame textures (see `fx.wgsl`). The app draws each clip into a
//! texture with egui's renderer, and [`Fx`] turns those into the finished frame, the same
//! way for the Sequence monitor and for export.
//!
//! Textures are pooled and freed when they go unused, so a project without effects costs
//! nothing here.

use std::collections::HashMap;
use std::rc::Rc;

use halos_effects::color;

/// Pictures between passes: enough precision for stacked effects not to band.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Floats an operation can take.
const PARAMS: usize = 24;
/// Pooled textures unused for this many frames are freed.
const KEEP_FRAMES: u64 = 30;

/// A picture on the GPU, premultiplied.
pub struct Tex {
    pub tex: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub w: u32,
    pub h: u32,
}

pub type Pic = Rc<Tex>;

/// Where a layer sits in the frame, in pixels: its center, and half its width and height
/// as vectors (they turn with it).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerBox {
    pub center: [f32; 2],
    pub half_w: [f32; 2],
    pub half_h: [f32; 2],
}

/// What operations need besides their parameters.
#[derive(Debug, Clone, Copy)]
pub struct Ctx {
    /// Pixels per pixel of a 1080-line frame: effect sizes are in those.
    pub scale: f32,
    /// Sequence frame (animated noise).
    pub frame: i64,
    /// Seconds into the clip (waves).
    pub seconds: f32,
    pub layer: LayerBox,
}

/// One operation on a layer: an effect of the catalog by id, or `color_correct`.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub id: String,
    pub v: Vec<f32>,
    /// The effect's text setting (a LUT file).
    pub text: String,
}

impl Step {
    pub fn color(c: &color::ColorValues) -> Step {
        let mut v = vec![c.exposure, c.contrast, c.highlights, c.shadows, c.saturation, c.vibrance, c.temperature, c.tint];
        v.extend(c.lift.iter().chain(&c.gamma).chain(&c.gain));
        Step { id: "color_correct".into(), v, text: String::new() }
    }
}

struct Lut {
    view: wgpu::TextureView,
    used: u64,
}

/// The effect engine: pipelines (made the first time each is needed) and textures.
pub struct Fx {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    pipe_layout: wgpu::PipelineLayout,
    module: wgpu::ShaderModule,
    pipes: HashMap<i32, wgpu::RenderPipeline>,
    sampler: wgpu::Sampler,
    pool: Vec<(Pic, u64)>,
    luts: HashMap<u64, Lut>,
    blank_lut: wgpu::TextureView,
    tick: u64,
}

/// Straight one-pass operations by effect id.
fn simple_op(id: &str) -> Option<i32> {
    Some(match id {
        "directional_blur" => 10,
        "radial_blur" => 11,
        "spin_blur" => 12,
        "crop" => 14,
        "flip" => 15,
        "brightness_contrast" => 20,
        "exposure" => 21,
        "saturation_vibrance" => 22,
        "hue_shift" => 23,
        "temperature_tint" => 24,
        "levels" => 25,
        "lift_gamma_gain" => 27,
        "black_white" => 29,
        "invert" => 30,
        "posterize" => 31,
        "color_correct" => 32,
        "vignette" => 40,
        "film_grain" => 43,
        "chromatic_aberration" => 44,
        "pixelate" => 45,
        "edge_detect" => 46,
        "chroma_key" => 50,
        "luma_key" => 51,
        "rect_mask" => 52,
        "ellipse_mask" => 53,
        "bezier_mask" => 54,
        "wave" => 55,
        "lens_distortion" => 56,
        "mirror" => 57,
        _ => return None,
    })
}

fn f16_bits(x: f32) -> u16 {
    let b = x.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let e = ((b >> 23) & 0xff) as i32 - 112;
    if e <= 0 {
        return sign;
    }
    if e >= 31 {
        return sign | 0x7bff;
    }
    // Rounding may carry into the exponent, which is what it should do.
    (sign | ((e as u16) << 10) | ((b >> 13) & 0x3ff) as u16) + ((b >> 12) & 1) as u16
}

fn hash_floats(tag: u64, v: &[f32]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    tag.hash(&mut h);
    v.iter().for_each(|f| f.to_bits().hash(&mut h));
    h.finish()
}

impl Fx {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Fx {
        let tex2d = |binding, dim| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: dim, multisampled: false },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("halos-fx"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                tex2d(1, wgpu::TextureViewDimension::D2),
                tex2d(2, wgpu::TextureViewDimension::D2),
                tex2d(3, wgpu::TextureViewDimension::D2),
                tex2d(4, wgpu::TextureViewDimension::D3),
                wgpu::BindGroupLayoutEntry { binding: 5, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let pipe_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("halos-fx"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("halos-fx"), source: wgpu::ShaderSource::Wgsl(include_str!("fx.wgsl").into()) });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let blank_lut = lut_texture(device, queue, [1, 1, 1], &[[0.0; 3]]);
        Fx {
            device: device.clone(),
            queue: queue.clone(),
            layout,
            pipe_layout,
            module,
            pipes: HashMap::new(),
            sampler,
            pool: Vec::new(),
            luts: HashMap::new(),
            blank_lut,
            tick: 0,
        }
    }

    /// Call once per composited frame: frees textures that went unused.
    pub fn begin(&mut self) {
        self.tick += 1;
        let t = self.tick;
        self.pool.retain(|(p, used)| Rc::strong_count(p) > 1 || t - used <= KEEP_FRAMES);
        self.luts.retain(|_, l| t - l.used <= KEEP_FRAMES);
    }

    /// Frees every pooled texture (nothing needs effects anymore).
    pub fn trim(&mut self) {
        self.pool.retain(|(p, _)| Rc::strong_count(p) > 1);
        self.luts.clear();
    }

    /// Textures held, for tests and diagnostics.
    pub fn pooled(&self) -> usize {
        self.pool.len()
    }

    /// A texture to draw into. Given back to the pool when its last `Pic` is dropped.
    pub fn target(&mut self, w: u32, h: u32) -> Pic {
        let t = self.tick;
        if let Some((p, used)) = self.pool.iter_mut().find(|(p, _)| p.w == w && p.h == h && Rc::strong_count(p) == 1) {
            *used = t;
            return p.clone();
        }
        let p = Rc::new(make_texture(&self.device, w, h, FORMAT));
        self.pool.push((p.clone(), t));
        p
    }

    fn pipe(&mut self, op: i32) -> &wgpu::RenderPipeline {
        self.pipes.entry(op).or_insert_with(|| {
            let constants = [("OP", op as f64)];
            self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("halos-fx"),
                layout: Some(&self.pipe_layout),
                vertex: wgpu::VertexState { module: &self.module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState {
                    module: &self.module,
                    entry_point: Some("fs"),
                    compilation_options: wgpu::PipelineCompilationOptions { constants: &constants, ..Default::default() },
                    targets: &[Some(FORMAT.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        })
    }

    /// Runs one shader operation into a new picture of `w`×`h`.
    #[allow(clippy::too_many_arguments)]
    fn run(&mut self, enc: &mut wgpu::CommandEncoder, op: i32, tex: [&Tex; 3], lut: Option<u64>, size: (u32, u32), v: &[f32], cx: &Ctx) -> Pic {
        let out = self.target(size.0, size.1);
        let mut f = vec![size.0 as f32, size.1 as f32, cx.scale, cx.frame as f32, cx.seconds, 0.0, 0.0, 0.0];
        let b = &cx.layer;
        f.extend([b.center[0], b.center[1], b.half_w[0], b.half_w[1], b.half_h[0], b.half_h[1], 0.0, 0.0]);
        f.extend((0..PARAMS).map(|i| v.get(i).copied().unwrap_or(0.0)));
        let bytes: Vec<u8> = f.iter().flat_map(|x| x.to_le_bytes()).collect();
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("halos-fx"), size: bytes.len() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        self.queue.write_buffer(&buf, 0, &bytes);
        self.pipe(op);
        let lut = lut.and_then(|k| self.luts.get(&k)).map_or(&self.blank_lut, |l| &l.view);
        let view = |i: usize| wgpu::BindGroupEntry { binding: 1 + i as u32, resource: wgpu::BindingResource::TextureView(&tex[i].view) };
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("halos-fx"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() },
                view(0),
                view(1),
                view(2),
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(lut) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        let mut pass = clear_pass(enc, &out.view);
        pass.set_pipeline(&self.pipes[&op]);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        out
    }

    /// Blurs along one axis. Wide blurs run on a picture halved along that axis until
    /// the kernel is small, so any radius costs about the same.
    #[allow(clippy::too_many_arguments)]
    fn blur_axis(&mut self, enc: &mut wgpu::CommandEncoder, src: Pic, axis: u32, mut r: f32, boxy: bool, clamp: bool, cx: &Ctx) -> Pic {
        let limit = if boxy { 12.0 } else { 4.0 };
        let mut p = src;
        while r > limit {
            let size = if axis == 0 { (p.w.div_ceil(2), p.h) } else { (p.w, p.h.div_ceil(2)) };
            if size.0 < 4 || size.1 < 4 {
                break;
            }
            p = self.run(enc, 0, [&p, &p, &p], None, size, &[], cx);
            r /= 2.0;
        }
        self.run(enc, if boxy { 5 } else { 3 }, [&p, &p, &p], None, (p.w, p.h), &[axis as f32, r.min(limit), clamp as u8 as f32], cx)
    }

    /// Gaussian blur with radii in pixels (about two sigmas), or a box blur.
    #[allow(clippy::too_many_arguments)]
    pub fn blur(&mut self, enc: &mut wgpu::CommandEncoder, src: &Pic, rx: f32, ry: f32, boxy: bool, clamp: bool, cx: &Ctx) -> Pic {
        let (w, h) = (src.w, src.h);
        let mut p = src.clone();
        for (axis, r) in [(0, rx), (1, ry)] {
            if r >= 0.5 {
                p = self.blur_axis(enc, p, axis, if boxy { r } else { r / 2.0 }, boxy, clamp, cx);
            }
        }
        if (p.w, p.h) != (w, h) { self.run(enc, 0, [&p, &p, &p], None, (w, h), &[], cx) } else { p }
    }

    fn lut_for(&mut self, key: u64, make: impl FnOnce() -> ([u32; 3], Vec<[f32; 3]>)) -> u64 {
        let tick = self.tick;
        if let Some(l) = self.luts.get_mut(&key) {
            l.used = tick;
        } else {
            let (size, data) = make();
            let view = lut_texture(&self.device, &self.queue, size, &data);
            self.luts.insert(key, Lut { view, used: tick });
        }
        key
    }

    /// Applies one step to a picture. Effects that aren't picture operations (transforms,
    /// motion samples, sound) return it unchanged.
    pub fn step(&mut self, enc: &mut wgpu::CommandEncoder, src: Pic, s: &Step, cx: &Ctx) -> Pic {
        let size = (src.w, src.h);
        let v = &s.v;
        let p = |i: usize| v.get(i).copied().unwrap_or(0.0);
        let k = cx.scale;
        match s.id.as_str() {
            "directional_blur" if p(1) * k < 0.5 => src,
            "radial_blur" | "spin_blur" if p(2) <= 0.0 => src,
            "crop" if v.iter().take(4).all(|x| *x <= 0.0) => src,
            "gaussian_blur" => {
                let r = p(0) * k;
                let (rx, ry) = match p(1) as i32 {
                    1 => (r, 0.0),
                    2 => (0.0, r),
                    _ => (r, r),
                };
                self.blur(enc, &src, rx, ry, false, p(2) > 0.5, cx)
            }
            "box_blur" => self.blur(enc, &src, p(0) * k, p(0) * k, true, p(1) > 0.5, cx),
            "sharpen" | "unsharp_mask" => {
                let (r, thr) = if s.id == "sharpen" { (1.6 * k, 0.0) } else { (p(1) * k, p(2) / 255.0) };
                let b = self.blur(enc, &src, r.max(0.5), r.max(0.5), false, true, cx);
                self.run(enc, 13, [&src, &b, &b], None, size, &[p(0) / 100.0, thr], cx)
            }
            "glow" => {
                let b = self.run(enc, 41, [&src, &src, &src], None, size, v, cx);
                let b = self.blur(enc, &b, p(1) * k, p(1) * k, false, false, cx);
                self.run(enc, 42, [&src, &b, &b], None, size, v, cx)
            }
            "drop_shadow" => {
                let b = self.run(enc, 47, [&src, &src, &src], None, size, v, cx);
                let b = self.blur(enc, &b, p(2) * k, p(2) * k, false, false, cx);
                self.over(enc, &b, &src, 0, 1.0, cx)
            }
            "blur_fill" => {
                let b = self.run(enc, 58, [&src, &src, &src], None, size, v, cx);
                let b = self.blur(enc, &b, p(0) * k, p(0) * k, false, true, cx);
                self.run(enc, 59, [&src, &b, &b], None, size, v, cx)
            }
            halos_effects::light::ID => self.light(enc, &src, None, v, cx),
            halos_effects::flare::ID => {
                let layer = halos_effects::light::Layer { center: cx.layer.center, half_w: cx.layer.half_w, half_h: cx.layer.half_h };
                match halos_effects::flare::setup(v, cx.seconds, layer, [size.0 as f32, size.1 as f32]) {
                    Some(u) => self.run(enc, 61, [&src, &src, &src], None, size, &u, cx),
                    None => src,
                }
            }
            "curves" => {
                let pts = [p(1), p(2), p(3), p(4), p(5)].map(|x| x / 100.0);
                let key = self.lut_for(hash_floats(1, &pts), || ([256, 1, 1], color::curve_lut(pts).into_iter().map(|y| [y; 3]).collect()));
                self.run(enc, 26, [&src, &src, &src], Some(key), size, v, cx)
            }
            "lut" => {
                let Ok(l) = color::load_lut(&s.text) else { return src };
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                s.text.hash(&mut h);
                let key = self.lut_for(h.finish(), || ([l.size as u32; 3], l.data.clone()));
                self.run(enc, 28, [&src, &src, &src], Some(key), size, v, cx)
            }
            id => match simple_op(id) {
                Some(op) => self.run(enc, op, [&src, &src, &src], None, size, v, cx),
                None => src,
            },
        }
    }

    /// Advance Lighting: `src` lit by the light in `v` (the effect's values). The surface
    /// comes from `map`, a normal map laid over the same frame, or from the picture itself.
    pub fn light(&mut self, enc: &mut wgpu::CommandEncoder, src: &Pic, map: Option<&Pic>, v: &[f32], cx: &Ctx) -> Pic {
        use halos_effects::light::p;
        let mut v: Vec<f32> = (0..p::COUNT).map(|i| v.get(i).copied().unwrap_or(0.0)).collect();
        v.push(map.is_some() as u8 as f32);
        let size = (src.w, src.h);
        if let Some(m) = map.filter(|m| (m.w, m.h) == size) {
            return self.run(enc, 60, [src, src, m], None, size, &v, cx);
        }
        v[p::COUNT] = 0.0;
        let round = v[p::ROUNDNESS] * cx.scale;
        let shape = self.blur(enc, src, round, round, false, true, cx);
        let detail = self.blur(enc, src, 2.0 * cx.scale, 2.0 * cx.scale, false, true, cx);
        self.run(enc, 60, [src, &shape, &detail], None, size, &v, cx)
    }

    /// `top` over `bottom` with a blend mode (index as in `halos_core::BlendMode`).
    pub fn over(&mut self, enc: &mut wgpu::CommandEncoder, bottom: &Pic, top: &Pic, mode: u32, opacity: f32, cx: &Ctx) -> Pic {
        self.run(enc, 2, [bottom, top, top], None, (bottom.w, bottom.h), &[mode as f32, opacity], cx)
    }

    /// `sum` plus `add` times `weight`: averaging motion samples.
    pub fn add(&mut self, enc: &mut wgpu::CommandEncoder, sum: &Pic, add: &Pic, weight: f32, cx: &Ctx) -> Pic {
        self.run(enc, 1, [sum, add, add], None, (sum.w, sum.h), &[weight], cx)
    }

    /// An adjustment layer: `changed` instead of `below` where `matte` is opaque.
    pub fn adjust(&mut self, enc: &mut wgpu::CommandEncoder, below: &Pic, changed: &Pic, matte: &Pic, opacity: f32, cx: &Ctx) -> Pic {
        self.run(enc, 6, [below, changed, matte], None, (below.w, below.h), &[opacity], cx)
    }

    /// The transition `id` from `a` to `b` at `t` (0..1).
    #[allow(clippy::too_many_arguments)]
    pub fn transition(&mut self, enc: &mut wgpu::CommandEncoder, id: &str, a: &Pic, b: &Pic, t: f32, params: &[f32], cx: &Ctx) -> Pic {
        let defaults = halos_effects::catalog::transition(id).map(|s| s.defaults()).unwrap_or_default();
        let mut v = [0.0f32; 8];
        for (i, x) in v.iter_mut().take(7).enumerate() {
            *x = params.get(i).or(defaults.get(i)).copied().unwrap_or(0.0);
        }
        v[7] = t.clamp(0.0, 1.0);
        let op = match id {
            "dip_black" | "dip_white" => {
                v[0] = (id == "dip_white") as u8 as f32;
                71
            }
            "wipe" => 72,
            "clock_wipe" => 73,
            "slide" => 74,
            "push" => 75,
            "zoom" => 76,
            "blur_dissolve" => {
                let r = v[0] * cx.scale * (1.0 - (2.0 * v[7] - 1.0).abs());
                let (a, b) = (self.blur(enc, a, r, r, false, true, cx), self.blur(enc, b, r, r, false, true, cx));
                return self.run(enc, 77, [&a, &b, &b], None, (a.w, a.h), &v, cx);
            }
            "glitch" => 78,
            _ => 70,
        };
        self.run(enc, op, [a, b, b], None, (a.w, a.h), &v, cx)
    }

    /// Copies a picture made in another format (a layer egui drew) into the pipeline's.
    pub fn import(&mut self, enc: &mut wgpu::CommandEncoder, src: &Tex, cx: &Ctx) -> Pic {
        self.run(enc, 0, [src, src, src], None, (src.w, src.h), &[], cx)
    }

    /// A fully transparent picture.
    pub fn clear(&mut self, enc: &mut wgpu::CommandEncoder, w: u32, h: u32) -> Pic {
        let t = self.target(w, h);
        clear_pass(enc, &t.view);
        t
    }
}

pub fn make_texture(device: &wgpu::Device, w: u32, h: u32, format: wgpu::TextureFormat) -> Tex {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("halos-picture"),
        size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    Tex { tex, view, w, h }
}

/// A pass that starts from a transparent picture.
pub fn clear_pass<'a>(enc: &'a mut wgpu::CommandEncoder, view: &'a wgpu::TextureView) -> wgpu::RenderPass<'a> {
    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("halos-picture"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
        })],
        ..Default::default()
    })
}

fn lut_texture(device: &wgpu::Device, queue: &wgpu::Queue, size: [u32; 3], data: &[[f32; 3]]) -> wgpu::TextureView {
    let extent = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: size[2] };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("halos-lut"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let bytes: Vec<u8> = data.iter().flat_map(|c| [c[0], c[1], c[2], 1.0]).flat_map(|x| f16_bits(x).to_le_bytes()).collect();
    queue.write_texture(tex.as_image_copy(), &bytes, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size[0] * 8), rows_per_image: Some(size[1]) }, extent);
    tex.create_view(&Default::default())
}

#[cfg(test)]
mod tests;
