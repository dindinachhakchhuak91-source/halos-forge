//! The shaders against the CPU reference in `halos-effects`. Skipped without a GPU.

use super::*;
use halos_effects::{Image, catalog, image::Blend};

const W: usize = 128;
const H: usize = 72;

struct Rig {
    device: wgpu::Device,
    queue: wgpu::Queue,
    fx: Fx,
}

fn rig() -> Option<Rig> {
    // The backend the app uses; other drivers can crash just by being looked for.
    let backends = if cfg!(windows) { wgpu::Backends::DX12 } else { wgpu::Backends::all() };
    let inst = wgpu::Instance::new(wgpu::InstanceDescriptor { backends, ..wgpu::InstanceDescriptor::new_without_display_handle() });
    let ad = pollster::block_on(inst.request_adapter(&Default::default())).ok()?;
    let (device, queue) = pollster::block_on(ad.request_device(&Default::default())).ok()?;
    let fx = Fx::new(&device, &queue);
    Some(Rig { device, queue, fx })
}

fn half(b: [u8; 2]) -> f32 {
    let h = u16::from_le_bytes(b) as u32;
    let (e, m) = ((h >> 10) & 31, h & 1023);
    let v = if e == 0 { m as f32 / 16_777_216.0 } else { f32::from_bits(((e + 112) << 23) | (m << 13)) };
    if h & 0x8000 != 0 { -v } else { v }
}

impl Rig {
    fn upload(&mut self, i: &Image) -> Pic {
        let t = Rc::new(make_texture(&self.device, i.w as u32, i.h as u32, FORMAT));
        let bytes: Vec<u8> = i.px.iter().flatten().flat_map(|x| f16_bits(*x).to_le_bytes()).collect();
        self.queue.write_texture(t.tex.as_image_copy(), &bytes, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(t.w * 8), rows_per_image: None }, t.tex.size());
        t
    }

    fn run(&mut self, f: impl FnOnce(&mut Fx, &mut wgpu::CommandEncoder) -> Pic) -> Image {
        self.fx.begin();
        let mut enc = self.device.create_command_encoder(&Default::default());
        let out = f(&mut self.fx, &mut enc);
        let stride = (out.w * 8).div_ceil(256) * 256;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (stride * out.h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        enc.copy_texture_to_buffer(out.tex.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None } }, out.tex.size());
        self.queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
        self.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let data = buf.slice(..).get_mapped_range().unwrap();
        let mut img = Image::new(out.w as usize, out.h as usize);
        for (i, px) in img.px.iter_mut().enumerate() {
            let o = (i / out.w as usize) * stride as usize + (i % out.w as usize) * 8;
            for c in 0..4 {
                px[c] = half([data[o + c * 2], data[o + c * 2 + 1]]);
            }
        }
        img
    }
}

/// A smooth colorful picture with a transparent border on the right.
fn picture() -> Image {
    Image::generate(W, H, |x, y| {
        let (u, v) = (x as f32 / W as f32, y as f32 / H as f32);
        let a = if u > 0.85 { 0.5 } else { 1.0 };
        // Bars with hard edges in the lower part: detail to sharpen and trace.
        let bar = if y > H / 2 && (x / 8) % 2 == 0 { 0.6 } else { 1.0 };
        [(0.5 + 0.45 * (u * 9.0).sin()) * a * bar, (0.2 + 0.7 * v) * a * bar, (0.5 + 0.4 * ((u + v) * 7.0).cos()) * a, a]
    })
}

fn cx() -> Ctx {
    let (w, h) = (W as f32 / 2.0, H as f32 / 2.0);
    Ctx { scale: 1.0, frame: 7, seconds: 0.4, layer: LayerBox { center: [w, h], half_w: [w, 0.0], half_h: [0.0, h] } }
}

/// Average and worst difference between two pictures.
fn diff(a: &Image, b: &Image) -> (f32, f32) {
    let d: Vec<f32> = a.px.iter().zip(&b.px).flat_map(|(p, q)| (0..4).map(move |i| (p[i] - q[i]).abs())).collect();
    (d.iter().sum::<f32>() / d.len() as f32, d.iter().fold(0.0, |m, x| m.max(*x)))
}

/// Settings that make each effect do something visible.
fn values(id: &str, mut v: Vec<f32>) -> Vec<f32> {
    match id {
        "crop" => v[..5].copy_from_slice(&[10.0, 20.0, 15.0, 5.0, 0.0]),
        "brightness_contrast" => v = vec![20.0, 30.0],
        "exposure" => v = vec![0.7, 0.02, 1.2],
        "saturation_vibrance" => v = vec![160.0, 30.0],
        "levels" => v = vec![20.0, 220.0, 1.3, 10.0, 240.0],
        "curves" => v = vec![0.0, 5.0, 15.0, 55.0, 85.0, 100.0],
        "lift_gamma_gain" => v = vec![0.1, 0.0, -0.05, 0.1, 0.0, -0.1, 0.0, 0.1, 0.2],
        "flip" => v = vec![1.0, 1.0],
        _ => {}
    }
    v
}

#[test]
fn shaders_match_the_reference_effects() {
    let Some(mut r) = rig() else { return };
    let src = picture();
    let tex = r.upload(&src);
    let mut bad = Vec::new();
    for spec in catalog::EFFECTS {
        // Not one-picture operations, or with their own test below.
        let skip = ["drop_shadow", "lut", "blur_fill", halos_effects::light::ID].contains(&spec.id);
        if skip || spec.is_audio() || spec.stage == catalog::Stage::Transform || ["frame_blend", "optical_flow_blur", "blend_mode", "smooth_slowmo"].contains(&spec.id) {
            continue;
        }
        let v = values(spec.id, spec.defaults());
        let mut want = src.clone();
        halos_effects::apply(spec.id, &mut want, &v, &halos_effects::Ctx { scale: 1.0, frame: 7, seconds: 0.4, text: "" });
        let step = Step { id: spec.id.into(), v, text: String::new() };
        let got = r.run(|fx, e| fx.step(e, tex.clone(), &step, &cx()));
        let (avg, worst) = diff(&got, &want);
        let changed = diff(&got, &src).0;
        println!("{:24} avg {avg:.4} worst {worst:.3} changed {changed:.4}", spec.id);
        // Blurs approximate each other, so the average is what counts.
        if avg > 0.012 || changed < 0.001 {
            bad.push(format!("{}: avg {avg:.4}, worst {worst:.3}, changed {changed:.4}", spec.id));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn transitions_match_and_run_from_a_to_b() {
    let Some(mut r) = rig() else { return };
    let (a, b) = (picture(), Image::generate(W, H, |x, _| [0.1, 0.8 * x as f32 / W as f32, 0.9, 1.0]));
    let (ta, tb) = (r.upload(&a), r.upload(&b));
    let mut bad = Vec::new();
    for spec in catalog::TRANSITIONS {
        for t in [0.0, 0.3, 0.5, 0.8, 1.0] {
            let want = halos_effects::transition(spec.id, &a, &b, t, &spec.defaults(), &halos_effects::Ctx { scale: 1.0, frame: 7, seconds: 0.0, text: "" });
            let got = r.run(|fx, e| fx.transition(e, spec.id, &ta, &tb, t, &spec.defaults(), &cx()));
            let (avg, worst) = diff(&got, &want);
            if avg > 0.012 {
                bad.push(format!("{} at {t}: avg {avg:.4}, worst {worst:.3}", spec.id));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn blend_modes_and_color_match_the_reference() {
    let Some(mut r) = rig() else { return };
    let (a, b) = (picture(), Image::generate(W, H, |x, y| {
        let k = y as f32 / H as f32;
        [k * x as f32 / W as f32, k * 0.6, k * 0.2, k]
    }));
    let (ta, tb) = (r.upload(&a), r.upload(&b));
    let modes = [Blend::Normal, Blend::Add, Blend::Multiply, Blend::Screen, Blend::Overlay, Blend::SoftLight, Blend::Darken, Blend::Lighten, Blend::Difference];
    for (i, m) in modes.into_iter().enumerate() {
        let mut want = a.clone();
        halos_effects::composite(&mut want, &b, m);
        let got = r.run(|fx, e| fx.over(e, &ta, &tb, i as u32, 1.0, &cx()));
        let (avg, worst) = diff(&got, &want);
        assert!(worst < 0.01, "{m:?}: avg {avg}, worst {worst}");
    }
    let c = halos_effects::ColorValues { exposure: 0.4, contrast: 20.0, highlights: -30.0, shadows: 40.0, saturation: 130.0, vibrance: 20.0, temperature: 35.0, tint: -10.0, lift: [0.05, 0.0, 0.1], gamma: [0.1, 0.0, 0.0], gain: [0.0, 0.1, -0.1] };
    let mut want = a.clone();
    halos_effects::color_correct(&mut want, &c);
    let got = r.run(|fx, e| fx.step(e, ta.clone(), &Step::color(&c), &cx()));
    assert!(diff(&got, &want).1 < 0.01, "{:?}", diff(&got, &want));
}

#[test]
fn luts_shadows_and_blurred_backgrounds() {
    let Some(mut r) = rig() else { return };
    // A LUT that swaps red and blue.
    let path = halos_scratch::dir().join(format!("halos-swap-{}.cube", std::process::id()));
    let mut text = String::from("LUT_3D_SIZE 2\n");
    for i in 0..8 {
        text += &format!("{} {} {}\n", (i >> 2) & 1, (i >> 1) & 1, i & 1);
    }
    std::fs::write(&path, text).unwrap();
    let src = Image::filled(W, H, [0.8, 0.4, 0.1, 1.0]);
    let t = r.upload(&src);
    let s = Step { id: "lut".into(), v: vec![100.0], text: path.to_string_lossy().into() };
    let got = r.run(|fx, e| fx.step(e, t.clone(), &s, &cx())).px[W * 30 + 40];
    std::fs::remove_file(&path).ok();
    assert!((got[0] - 0.1).abs() < 0.01 && (got[2] - 0.8).abs() < 0.01, "{got:?}");

    // A small layer in the middle: its shadow falls down-right, not up-left.
    let small = Image::generate(W, H, |x, y| if (54..74).contains(&x) && (26..46).contains(&y) { [1.0, 1.0, 1.0, 1.0] } else { [0.0; 4] });
    let t = r.upload(&small);
    let s = Step { id: "drop_shadow".into(), v: vec![12.0, 135.0, 4.0, 100.0, 255.0, 0.0, 0.0], text: String::new() };
    let got = r.run(|fx, e| fx.step(e, t.clone(), &s, &cx()));
    let at = |x: usize, y: usize| got.px[y * W + x];
    assert!(at(77, 49)[3] > 0.8 && at(77, 49)[0] > 0.8 && at(77, 49)[1] < 0.1, "red shadow: {:?}", at(77, 49));
    assert!(at(48, 20)[3] < 0.05);
    assert!(at(64, 36)[1] > 0.99, "the layer stays on top");

    // Blurred background: fills the frame around the layer, dimmed.
    let layer = LayerBox { center: [64.0, 36.0], half_w: [10.0, 0.0], half_h: [0.0, 10.0] };
    let s = Step { id: "blur_fill".into(), v: vec![10.0, 50.0], text: String::new() };
    let got = r.run(|fx, e| fx.step(e, t.clone(), &s, &Ctx { layer, ..cx() }));
    let p = got.px[5 * W + 5];
    assert!((p[0] - 0.5).abs() < 0.02 && p[3] > 0.98, "{p:?}");
}

#[test]
fn advance_lighting_matches_the_reference_and_follows_the_light() {
    use halos_effects::light::{self, p};
    let Some(mut r) = rig() else { return };
    // A gray disc on nothing, and a layer box that isn't the whole frame.
    let disc = Image::generate(W, H, |x, y| {
        let d = ((x as f32 - 63.5).powi(2) + (y as f32 - 35.5).powi(2)).sqrt();
        let a = (24.5 - d).clamp(0.0, 1.0);
        [0.6 * a, 0.5 * a, 0.4 * a, a]
    });
    let layer = LayerBox { center: [64.0, 36.0], half_w: [30.0, 0.0], half_h: [0.0, 30.0] };
    let cpu_layer = light::Layer { center: layer.center, half_w: layer.half_w, half_h: layer.half_h };
    let cx = Ctx { layer, ..cx() };
    let t = r.upload(&disc);
    let mut v = catalog::effect(light::ID).unwrap().defaults();
    (v[p::X], v[p::Y], v[p::SHINE], v[p::COLOR + 2]) = (5.0, 40.0, 50.0, 180.0);
    for contrast in [0.0, 80.0] {
        v[p::CONTRAST] = contrast;
        let mut want = disc.clone();
        light::relight(&mut want, None, &v, 1.0, cpu_layer);
        let step = Step { id: light::ID.into(), v: v.clone(), text: String::new() };
        let got = r.run(|fx, e| fx.step(e, t.clone(), &step, &cx));
        let (avg, worst) = diff(&got, &want);
        println!("from the picture, contrast {contrast}: avg {avg:.4} worst {worst:.3}");
        assert!(avg < 0.012, "contrast {contrast}: avg {avg}, worst {worst}");
        let at = |x: usize, y: usize| got.px[y * W + x];
        assert!(at(46, 36)[0] > at(82, 36)[0] + 0.1, "lit from the left: {:?} {:?}", at(46, 36), at(82, 36));
        assert!(at(4, 4)[3] < 1e-3 && (at(64, 36)[3] - 1.0).abs() < 0.01);
    }
    // With a normal map: its left half faces left, its right half right.
    let map = Image::generate(W, H, |x, _| if x < W / 2 { [0.15, 0.5, 0.8, 1.0] } else { [0.85, 0.5, 0.8, 1.0] });
    let tm = r.upload(&map);
    v[p::CONTRAST] = 0.0;
    let mut want = disc.clone();
    light::relight(&mut want, Some(&map), &v, 1.0, cpu_layer);
    let got = r.run(|fx, e| fx.light(e, &t, Some(&tm), &v, &cx));
    let (avg, worst) = diff(&got, &want);
    assert!(worst < 0.02, "with a map: avg {avg}, worst {worst}");
    assert!(got.px[36 * W + 56][0] > got.px[36 * W + 72][0] + 0.1);
}

#[test]
fn optical_flares_match_the_reference_in_every_look_and_place() {
    use halos_effects::{flare, light::Layer};
    let Some(mut r) = rig() else { return };
    let src = picture();
    let t = r.upload(&src);
    let full = cx();
    let small = LayerBox { center: [70.0, 30.0], half_w: [20.0, 8.0], half_h: [-4.0, 10.0] };
    for (n, look) in flare::LOOKS.iter().enumerate() {
        let mut v = catalog::effect(flare::ID).unwrap().defaults();
        flare::STYLE.iter().zip(look.v).for_each(|(i, x)| v[*i] = x);
        // At a corner, off the frame, in the very middle; turned, and flickering.
        for (x, y, turn) in [(20.0, 30.0, 0.0), (-15.0, 110.0, 33.0), (50.0, 50.0, -400.0)] {
            (v[flare::p::X], v[flare::p::Y], v[flare::p::ROTATION], v[flare::p::FLICKER]) = (x, y, turn, 40.0);
            for layer in [full.layer, small] {
                let cx = Ctx { layer, ..full };
                let mut want = src.clone();
                flare::add(&mut want, &v, cx.seconds, Layer { center: layer.center, half_w: layer.half_w, half_h: layer.half_h });
                let step = Step { id: flare::ID.into(), v: v.clone(), text: String::new() };
                let got = r.run(|fx, e| fx.step(e, t.clone(), &step, &cx));
                let (avg, worst) = diff(&got, &want);
                assert!(avg < 0.001 && worst < 0.03, "look {n} at {x}, {y}: avg {avg}, worst {worst}");
                assert!(diff(&got, &src).0 > 0.0003, "look {n} at {x}, {y} shows");
                assert!(got.px.iter().zip(&src.px).all(|(g, s)| g[3] == s[3] && (0..3).all(|c| g[c] >= s[c] - 0.01)), "light only adds");
            }
        }
    }
    // No light: no pass, the picture itself comes back.
    let off = Step { id: flare::ID.into(), v: vec![50.0, 50.0, 0.0], text: String::new() };
    r.run(|fx, e| {
        let out = fx.step(e, t.clone(), &off, &full);
        assert!(Rc::ptr_eq(&out, &t));
        out
    });
}

#[test]
fn unused_textures_are_freed() {
    let Some(mut r) = rig() else { return };
    let t = r.upload(&picture());
    let s = Step { id: "glow".into(), v: vec![40.0, 60.0, 100.0], text: String::new() };
    for _ in 0..20 {
        r.run(|fx, e| fx.step(e, t.clone(), &s, &cx()));
    }
    let busy = r.fx.pooled();
    assert!(busy < 14, "textures are reused: {busy}");
    for _ in 0..KEEP_FRAMES + 2 {
        r.fx.begin();
    }
    assert_eq!(r.fx.pooled(), 0);
}
