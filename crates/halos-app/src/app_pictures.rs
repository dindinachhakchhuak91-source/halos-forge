//! Pictures of the whole app, drawn off screen: how to look at every workspace without
//! opening a window. Run with its own TEMP and APPDATA (the app listens for AI tools and
//! autosaves), e.g.
//! `HALOS_TEST_PNG=out HALOS_TEST_HLS=ad/HalosAd.hls cargo test app_pictures -- --ignored`.

use std::sync::Arc;

use eframe::{App, egui_wgpu, wgpu};
use egui::{Event, Modifiers, PointerButton, Pos2, Rect, pos2, vec2};

use super::{HalosApp, Workspace};

const SCREEN: egui::Vec2 = vec2(1600.0, 960.0);
pub(super) const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub(super) struct Camera {
    pub(super) app: HalosApp,
    pub(super) ctx: egui::Context,
    pub(super) rs: egui_wgpu::RenderState,
    dir: std::path::PathBuf,
    pub(super) time: f64,
    pub(super) size: egui::Vec2,
}

impl Camera {
    pub(super) fn new() -> Camera {
        let backends = if cfg!(windows) { wgpu::Backends::DX12 } else { wgpu::Backends::all() };
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends, ..wgpu::InstanceDescriptor::new_without_display_handle() });
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).expect("a GPU");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { memory_hints: wgpu::MemoryHints::MemoryUsage, ..Default::default() })).expect("a device");
        let renderer = egui_wgpu::Renderer::new(&device, FORMAT, Default::default());
        let rs = egui_wgpu::RenderState { adapter, available_adapters: Vec::new(), instance, device, queue, target_format: FORMAT, renderer: Arc::new(egui::mutex::RwLock::new(renderer)) };
        let ctx = egui::Context::default();
        let mut cc = eframe::CreationContext::_new_kittest(ctx.clone());
        cc.wgpu_render_state = Some(rs.clone());
        Camera { app: HalosApp::new(&cc), ctx, rs, dir: std::env::var_os("HALOS_TEST_PNG").unwrap_or_default().into(), time: 0.0, size: SCREEN }
    }

    fn frame(&mut self, events: Vec<Event>, save: Option<&str>) {
        self.time += 0.05;
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)), time: Some(self.time), events, ..Default::default() };
        let mut frame = eframe::Frame::_new_kittest();
        // Exporting needs it.
        frame.wgpu_render_state = Some(self.rs.clone());
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |ui| app.ui(ui, &mut frame));
        let (rs, mut gpu) = (&self.rs, self.rs.renderer.write());
        for (id, d) in out.textures_delta.set.iter().flat_map(|(id, all)| all.iter().map(move |d| (id, d))) {
            gpu.update_texture(&rs.device, &rs.queue, *id, d);
        }
        out.textures_delta.clear();
        let Some(name) = save else { return };
        let (w, h) = (self.size.x as u32, self.size.y as u32);
        let prims = self.ctx.tessellate(out.shapes, 1.0);
        let sd = egui_wgpu::ScreenDescriptor { size_in_pixels: [w, h], pixels_per_point: 1.0 };
        let t = halos_render::make_texture(&rs.device, w, h, FORMAT);
        let mut enc = rs.device.create_command_encoder(&Default::default());
        let more = gpu.update_buffers(&rs.device, &rs.queue, &mut enc, &prims, &sd);
        let mut pass = halos_render::clear_pass(&mut enc, &t.view).forget_lifetime();
        gpu.render(&mut pass, &prims, &sd);
        drop(pass);
        let stride = (w * 4).div_ceil(256) * 256;
        let buf = rs.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (stride * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        enc.copy_texture_to_buffer(t.tex.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None } }, t.tex.size());
        rs.queue.submit(more.into_iter().chain([enc.finish()]));
        buf.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
        rs.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let data = buf.slice(..).get_mapped_range().unwrap().to_vec();
        let img = image::RgbaImage::from_fn(w, h, |x, y| {
            let o = (y * stride + x * 4) as usize;
            image::Rgba([data[o], data[o + 1], data[o + 2], 255])
        });
        img.save(self.dir.join(format!("{name}.png"))).unwrap();
    }

    /// Drags a transition out of its open list, with a picture at each place; let go at the last.
    fn hold_transition(&mut self, places: &[(&str, Pos2)]) {
        let from = pos2(60.0, 175.0);
        let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.frame(vec![Event::PointerMoved(from)], None);
        self.frame(vec![button(from, true)], None);
        for &(name, to) in places {
            for k in [0.3, 0.7, 1.0] {
                self.frame(vec![Event::PointerMoved(from.lerp(to, k))], None);
            }
            self.frame(vec![], Some(name));
        }
        if let Some(&(_, last)) = places.last() {
            self.frame(vec![button(last, false)], None);
        }
    }

    /// Where a text of exactly these words is drawn in the next frame: its middle.
    fn find_text(&mut self, words: &str) -> Option<Pos2> {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)), time: Some(self.time), ..Default::default() };
        let mut frame = eframe::Frame::_new_kittest();
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |ui| app.ui(ui, &mut frame));
        let mut gpu = self.rs.renderer.write();
        for (id, d) in out.textures_delta.set.iter().flat_map(|(id, all)| all.iter().map(move |d| (id, d))) {
            gpu.update_texture(&self.rs.device, &self.rs.queue, *id, d);
        }
        out.textures_delta.clear();
        out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == words => Some(t.visual_bounding_rect().center()),
            _ => None,
        })
    }

    /// Lets thumbnails and animations finish, then takes the picture, `click`ing first.
    fn shot(&mut self, name: &str, click: Option<Pos2>) {
        self.shot_after(name, click.map(|c| (c, PointerButton::Primary)).as_slice());
    }

    /// The same after several clicks, one after the other.
    fn shot_after(&mut self, name: &str, clicks: &[(Pos2, PointerButton)]) {
        for _ in 0..3 {
            self.frame(vec![], None);
        }
        for &(pos, button) in clicks {
            let press = |pressed| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
            self.frame(vec![Event::PointerMoved(pos)], None);
            self.frame(vec![press(true)], None);
            self.frame(vec![press(false)], None);
            for _ in 0..3 {
                self.frame(vec![], None);
            }
        }
        for _ in 0..14 {
            std::thread::sleep(std::time::Duration::from_millis(40));
            self.frame(vec![], None);
        }
        self.frame(vec![], Some(name));
        self.frame(vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }], None);
        self.frame(vec![Event::PointerGone], None);
    }
}

#[test]
#[ignore = "writes pictures; needs HALOS_TEST_PNG, HALOS_TEST_HLS and a GPU"]
fn app_pictures() {
    let mut c = Camera::new();
    c.size = vec2(crate::new_project::STARTUP_SIZE[0], crate::new_project::STARTUP_SIZE[1]);
    c.shot("a0_startup", None);
    // Next: the New Project dialog, in a higher window.
    let next = (pos2(c.size.x - 70.0, c.size.y - 38.0), PointerButton::Primary);
    c.size.y = 400.0;
    c.shot_after("a0_startup_next", &[next]);
    c.size = SCREEN;
    c.app.new_dialog.close();
    c.shot("a0_connect_ai", Some(pos2(358.0, 20.0)));
    // Two clips side by side, and a transition held over the cut between them.
    c.app.workspace = Workspace::VideoEdit;
    let track = c.app.ed.seq().tracks.last().unwrap().id;
    for (k, rgba) in [[60, 110, 190, 255], [200, 120, 60, 255]].into_iter().enumerate() {
        let clip = halos_core::Clip::new(format!("Clip {}", k + 1), halos_core::ClipSource::Color { rgba }, k as i64 * 150, 150);
        c.app.ed.edit(halos_core::Edit::AddClip { track, clip });
    }
    c.app.ed.timeline.fit_request = true;
    c.shot("a1_two_clips", Some(pos2(160.0, 58.0)));
    c.hold_transition(&[("a1_two_cut", pos2(800.0, 673.0)), ("a1_two_away", pos2(300.0, 450.0))]);
    let p = crate::project_file::open(std::path::Path::new(&std::env::var_os("HALOS_TEST_HLS").expect("HALOS_TEST_HLS"))).expect("a project");
    let mut ed = crate::app::Editor::new(p);
    ed.gpu = c.app.ed.gpu.take();
    c.app.ed = ed;
    c.app.workspace = Workspace::VideoEdit;
    c.app.ed.playhead = 60.0;
    // The first video frames and waveforms take a moment to be read.
    for _ in 0..60 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        c.frame(vec![], None);
    }
    c.shot("a1_media", Some(pos2(30.0, 58.0)));
    c.shot("a1_video", None);
    c.shot("a1_tab_effects", Some(pos2(92.0, 58.0)));
    c.shot("a1_tab_transitions", Some(pos2(160.0, 58.0)));
    c.hold_transition(&[("a1_drag_cut", pos2(850.0, 673.0)), ("a1_drag_start", pos2(420.0, 706.0)), ("a1_drag_away", pos2(300.0, 450.0))]);
    let clip = c.app.ed.seq().tracks.iter().flat_map(|t| &t.clips).next().map(|c| c.id);
    c.app.ed.selection.extend(clip);
    c.shot("a2_selected", None);
    c.shot("a3_menu", Some(pos2(140.0, 20.0)));
    c.app.workspace = Workspace::Export;
    c.shot("a4_export", None);
    c.app.workspace = Workspace::Compressor;
    c.shot("a5_compressor", None);
    c.app.workspace = Workspace::Animate;
    c.shot("a6_animation", None);
    c.app.workspace = Workspace::VideoEdit;
    c.app.new_dialog.open(true);
    c.shot("a7_new_project", None);
    c.app.new_dialog.close();
    c.app.shortcuts_window.open = true;
    c.shot("a8_shortcuts", None);
    c.app.shortcuts_window.open = false;
}

/// The Image workspace: its start page, painting and pixel art.
#[test]
#[ignore = "writes pictures; needs HALOS_TEST_PNG and a GPU"]
fn image_pictures() {
    use serde_json::json;
    let mut c = Camera::new();
    c.app.new_dialog.close();
    c.app.workspace = Workspace::Image;
    c.shot("i0_start", None);
    let tool = |c: &mut Camera, name: &str, args: serde_json::Value| {
        crate::agent::run_tool(&mut c.app.ed, &c.ctx.clone(), name, &args).unwrap_or_else(|e| panic!("{name}: {e}"));
    };
    // Painting.
    tool(&mut c, "new_image", json!({ "width": 1600, "height": 1000 }));
    tool(&mut c, "draw_gradient", json!({ "from": [0, 0], "to": [0, 800], "color": [52, 92, 150], "to_color": [250, 206, 160] }));
    tool(&mut c, "add_layer", json!({ "name": "Hills" }));
    tool(&mut c, "draw_shape", json!({ "shape": "ellipse", "from": [-300, 640], "to": [1100, 1500], "filled": true, "color": [46, 74, 66], "size": 10 }));
    tool(&mut c, "add_layer", json!({ "name": "Sun" }));
    tool(&mut c, "draw_shape", json!({ "shape": "ellipse", "from": [1080, 380], "to": [1280, 580], "filled": true, "color": [255, 240, 200] }));
    tool(&mut c, "set_draw_tool", json!({ "tool": "gradient" }));
    c.shot("i1_paint", None);
    c.shot("i2_menu", Some(pos2(25.0, 72.0)));
    // Pixel art.
    tool(&mut c, "make_pixel_art", json!({ "width": 160, "colors": 16, "dither": true }));
    c.shot("i3_made_pixels", None);
    tool(&mut c, "new_image", json!({ "width": 16, "height": 16, "pixel_art": true }));
    let rows = ["................", "................", "....OO....OO....", "...ORRO..ORRO...", "..ORWRROORRRRO..", "..ORWRRRRRRRRO..", "..ORRRRRRRRRDO..", "..ORRRRRRRRRDO..", "...ORRRRRRRDO...", "....ORRRRRDO....", ".....ORRRDO.....", "......ORDO......", ".......OO.......", "................", "................", "................"];
    tool(&mut c, "draw_pixels", json!({ "rows": rows, "colors": { "O": [60, 20, 30], "R": [222, 48, 62], "D": [160, 28, 60], "W": [255, 214, 214] } }));
    tool(&mut c, "set_draw_tool", json!({ "tool": "brush", "ink": "paint", "pixel_size": 1 }));
    c.shot("i4_pixels", None);
    c.shot("i4_size_menu", Some(pos2(870.0, 77.0)));
    tool(&mut c, "set_draw_tool", json!({ "tool": "brush", "ink": "darken", "pixel_size": 3 }));
    c.shot("i5_shade", None);
    tool(&mut c, "set_draw_tool", json!({ "tool": "shape", "tile": true }));
    c.app.ed.anim_view.zoom = 0.4;
    c.shot("i6_tile", None);
    c.app.new_dialog.open(true);
    c.shot("i7_new_project", None);
    c.app.new_dialog.open(true);
    let click = |x, y| (pos2(x, y), PointerButton::Primary);
    c.shot_after("i8_new_image", &[click(800.0, 470.0), click(800.0, 572.0)]);
    c.app.new_dialog.close();
    // Saving, and making a big picture pixel art.
    tool(&mut c, "set_draw_tool", json!({ "tile": false }));
    c.shot_after("i9_save", &[click(38.0, 77.0), click(100.0, 195.0)]);
}

/// Photo editing on a real photo (`HALOS_PHOTO`), with how long the slow parts take.
#[test]
#[ignore = "writes pictures; needs HALOS_TEST_PNG, HALOS_PHOTO and a GPU"]
fn photo_pictures() {
    use serde_json::json;
    let mut c = Camera::new();
    c.app.new_dialog.close();
    c.app.workspace = Workspace::Image;
    let tool = |c: &mut Camera, name: &str, args: serde_json::Value| {
        let t = std::time::Instant::now();
        let r = crate::agent::run_tool(&mut c.app.ed, &c.ctx.clone(), name, &args).unwrap_or_else(|e| panic!("{name}: {e}"));
        println!("{name} {:?}", t.elapsed());
        r
    };
    let r = tool(&mut c, "open_image", json!({ "path": std::env::var("HALOS_PHOTO").expect("HALOS_PHOTO") }));
    println!("{}", r["size"]);
    let (w, h) = (r["size"][0].as_f64().unwrap(), r["size"][1].as_f64().unwrap());
    c.shot("p0_edit", None);
    c.shot("p1_wand", Some(pos2(38.0, 77.0)));
    tool(&mut c, "adjust_layer", json!({ "adjustment": "light", "settings": { "Shadows": 45, "Highlights": -30, "Contrast": 15 } }));
    c.shot("p2_light", None);
    // Dragging a slider: what each frame costs.
    for rough in [true, false] {
        let mut worst = std::time::Duration::ZERO;
        for k in 0..12 {
            let mut d = c.app.ed.seq().drawing.clone();
            d.layers[0].adjust.as_mut().unwrap().values[0] = k as f32 * 3.0 + f32::from(u8::from(rough));
            c.app.ed.edit(halos_core::Edit::SetDrawing(d));
            c.app.ed.anim_paint.rough = rough;
            let t = std::time::Instant::now();
            c.frame(vec![], None);
            worst = worst.max(t.elapsed());
        }
        println!("a frame with a new setting, rough {rough}: at most {worst:?}");
    }
    // The Pen, with a curve and its handles.
    tool(&mut c, "set_draw_tool", json!({ "tool": "pen" }));
    c.shot("p2_pen_start", None);
    let at = |x, y| (pos2(x, y), PointerButton::Primary);
    c.shot_after("p2_pen_points", &[at(400.0, 500.0), at(520.0, 300.0), at(720.0, 340.0), at(800.0, 560.0)]);
    tool(&mut c, "set_draw_tool", json!({ "tool": "brush" }));
    // Painting on the mask, seen at once (and only there).
    tool(&mut c, "draw", json!({ "points": [[w * 0.1, h * 0.2], [w * 0.4, h * 0.3]], "size": 300, "brush": "soft_pen" }));
    c.app.ed.anim_view.zoom *= 2.5;
    c.shot("p2_mask_near", None);
    c.app.ed.anim_view.zoom /= 2.5;
    tool(&mut c, "undo", json!({}));
    tool(&mut c, "adjust_layer", json!({ "adjustment": "vibrance", "settings": { "Vibrance": 40 } }));
    tool(&mut c, "set_draw_tool", json!({ "tool": "brush", "size": 200 }));
    c.shot("p3_vibrance_mask", None);
    let photo = c.app.ed.seq().drawing.layers.last().unwrap().name.clone();
    tool(&mut c, "remove_object", json!({ "layer": photo, "rect": [w * 0.45, h * 0.45, w * 0.08, h * 0.12] }));
    tool(&mut c, "set_draw_tool", json!({ "tool": "touch" }));
    c.shot("p4_removed", None);
    let r = crate::agent::run_tool(&mut c.app.ed, &c.ctx.clone(), "remove_background", &json!({ "layer": photo }));
    println!("{r:?}");
    c.app.ed.project.view.draw.layer = c.app.ed.seq().drawing.layers.last().map(|l| l.id);
    tool(&mut c, "set_draw_tool", json!({ "tool": "brush", "on_mask": r.is_ok() }));
    c.shot("p5_cut_out", None);
    c.size = vec2(1100.0, 700.0);
    c.shot("p6_small_window", None);
}

/// A small interview for the Audio Edit page: two people, music, an effect and a street.
/// The talking is in `HALOS_SPEECH_DIR` (David.wav, Zira.wav); its words are really heard.
fn interview(c: &mut Camera) {
    use crate::panels::audio_desk::{self as desk, wait};
    use halos_audio::{deeds::Deed, synth};
    use halos_core::sound::*;
    let dir = std::path::PathBuf::from(std::env::var_os("HALOS_SPEECH_DIR").expect("HALOS_SPEECH_DIR"));
    let made = |n: &str| synth::file(synth::named(n).unwrap(), &synth::Wish::default()).unwrap();
    let ctx = c.ctx.clone();
    let ed = &mut c.app.ed;
    let ids = desk::with(ed, |p| {
        let mut ids = Vec::new();
        for (track, kind, name, path, at, len) in [
            ("Host", Kind::Voice, "Intro", dir.join("David.wav"), 3.0, 24.0),
            ("Guest", Kind::Voice, "Answer", dir.join("Zira.wav"), 29.0, 18.0),
            ("Music", Kind::Music, "Morning Light", made("Morning Light"), 0.0, 60.0),
            ("Effects", Kind::Effects, "Whoosh", made("Whoosh"), 27.6, 1.2),
            ("Room", Kind::Ambience, "Coffee Shop", made("Coffee Shop"), 0.0, 40.0),
        ] {
            let m = p.add_media(&path, name);
            let i = p.doc.add_track(track, kind);
            let mut s = Sound::new(name, m, at, len);
            (s.fade_in, s.fade_out) = if len > 30.0 { (2.0, 5.0) } else { (0.0, 0.0) };
            ids.push(s.id);
            p.doc.tracks[i].sounds.push(s);
        }
        p.doc.tracks[2].volume = -14.0;
        p.doc.tracks[4].volume = -20.0;
        p.doc.tracks[2].fixes[3].0 = true;
        p.doc.tracks[0].voice.fix();
        for (t, v) in [(0.0, 0.0), (3.0, -4.0), (27.0, -4.0), (29.0, 2.0), (31.0, -3.0)] {
            p.doc.tracks[2].set_point(LineOf::Volume, t, v, 0.0);
        }
        for (e, k) in [("Equalizer", 0), ("Compressor", 0), ("Limiter", 2)] {
            p.doc.tracks[k].effects.push(SoundEffect::new(halos_core::sound_fx::effect_named(e).unwrap()));
        }
        p.doc.tracks[0].effects[0].values[5] = 4.0;
        for (kind, at, len, name) in [(MarkKind::Chapter, 0.0, 0.0, "Hello"), (MarkKind::Chapter, 28.5, 0.0, "The Guest"), (MarkKind::Marker, 12.0, 0.0, "Check this"), (MarkKind::Region, 32.0, 6.0, "Best part")] {
            p.doc.add_mark(kind, at, len, Some(name));
        }
        p.doc.people = vec!["David".into(), "Zira".into()];
        ids
    });
    let sounds = ids[..2].to_vec();
    desk::with(ed, |p| p.deed(Deed::Hear { sounds, model: None, language: String::new() }));
    wait(ed, &ctx);
    println!("{}", ed.status);
    desk::with(ed, |p| {
        for w in 0..p.doc.words.len() {
            let n = p.doc.words[w].words.len();
            p.doc.words[w].set_speaker(0, n, w);
        }
        let guest = p.doc.sound(ids[1]).unwrap().media;
        p.doc.add_take(ids[0], None, guest, 0.0);
        p.doc.sound_mut(ids[0]).unwrap().parts = vec![(0.4, 0), (0.65, 1), (1.0, 0)];
        p.go(9.0);
        p.pick(0, Some(ids[0]));
        p.open_voice();
    });
}

/// The Advance Voice Changer in the Voice card, and the Halos Encore window.
#[test]
#[ignore = "writes pictures; needs HALOS_TEST_PNG, HALOS_SPEECH_DIR and a GPU"]
fn encore_pictures() {
    let mut c = Camera::new();
    c.app.new_dialog.close();
    c.app.workspace = Workspace::AudioEdit;
    interview(&mut c);
    c.app.ed.audio_page.voice_part = None;
    c.shot("v0_recorded", None);
    c.shot("v1_voices", Some(pos2(1480.0, 424.0)));
    c.app.ed.audio_page.changer.voice = Some(7);
    c.app.ed.audio_page.voice_part = Some(3);
    c.shot("v2_picked", None);
    c.app.encore_window = crate::encore::EncoreWindow::for_picture(Some(halos_encore::Part::Voice));
    c.shot("v3_encore", None);
}

/// Every tool that uses an AI model, before its download, during it and after it failed.
/// `HALOS_LIGHTING`, `HALOS_ROTOSCOPE`, `HALOS_VOICE` and `HALOS_MODELS` name empty folders.
#[test]
#[ignore = "writes pictures; needs HALOS_TEST_PNG, HALOS_SPEECH_DIR, folders without models and a GPU"]
fn download_pictures() {
    use crate::panels::audio_panels::PANELS;
    use halos_agent::encore_tools::Getting;
    use halos_encore::Part;
    use serde_json::json;
    let mut c = Camera::new();
    c.app.new_dialog.close();
    c.app.workspace = Workspace::VideoEdit;
    let tool = |c: &mut Camera, name: &str, args: serde_json::Value| crate::agent::run_tool(&mut c.app.ed, &c.ctx.clone(), name, &args).unwrap_or_else(|e| panic!("{name}: {e}"));
    let still = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/Still_Frame.png").canonicalize().unwrap();
    tool(&mut c, "import_media", json!({ "paths": [still] }));
    tool(&mut c, "add_media_clip", json!({ "media": "Still_Frame.png", "at": 0 }));
    let clip = c.app.ed.seq().tracks.iter().flat_map(|t| &t.clips).next().unwrap().id;
    tool(&mut c, "add_effect", json!({ "clip": clip, "effect": "advance_lighting", "params": [1] }));
    c.app.ed.select_only(clip);
    crate::app::show_tab(&mut c.app.dock, crate::app::Tab::ClipEffects);
    let going = |p: Part, at: f32| {
        let w = halos_audio::measure::Work::default();
        w.progress.set(at as _);
        Getting::begin(p, &w).unwrap()
    };
    c.shot("g0_light", None);
    // Taking a picture presses Esc, which lets go of the clip.
    c.app.ed.select_only(clip);
    let g = going(Part::Light, 0.42);
    c.shot("g1_light_going", None);
    drop(g);
    c.app.ed.select_only(clip);
    c.shot("g2_light_failed", None);
    c.app.ed.select_only(clip);
    c.app.ed.set_canvas_tool(crate::app::CanvasTool::Roto);
    c.shot("g3_roto", None);
    // An outline drawn without the model: the Inspector offers it too.
    c.app.ed.select_only(clip);
    c.app.ed.set_canvas_tool(crate::app::CanvasTool::Roto);
    crate::app::show_tab(&mut c.app.dock, crate::app::Tab::Inspector);
    c.frame(vec![], None);
    let mid = c.app.ed.picture_rect.unwrap().center();
    let round: Vec<Pos2> = (0..40).map(|i| i as f32 / 40.0 * std::f32::consts::TAU).map(|a| mid + vec2(a.cos(), a.sin()) * 90.0).collect();
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    c.frame(vec![Event::PointerMoved(round[0])], None);
    c.frame(vec![button(round[0], true)], None);
    for p in &round {
        c.frame(vec![Event::PointerMoved(*p)], None);
    }
    c.frame(vec![button(round[39], false)], None);
    c.size.y = 1500.0;
    c.shot("g3_roto_drawn", None);
    c.size = SCREEN;
    let g = going(Part::Rotoscope, 0.7);
    c.shot("g4_roto_going", None);
    c.app.workspace = Workspace::AudioEdit;
    interview(&mut c);
    c.app.ed.audio_page.voice_part = None;
    c.shot("g5_voice", None);
    let v = going(Part::Voice, 0.25);
    c.shot("g6_voice_going", None);
    c.app.encore_window = crate::encore::EncoreWindow::for_picture(None);
    c.shot("g7_encore", None);
    c.app.encore_window = Default::default();
    drop((g, v));
    c.app.ed.project.sound.words.clear();
    c.app.ed.audio_page.panel = Some(PANELS[1].0);
    let g = going(Part::WordsBest, 0.1);
    c.shot("g8_text", None);
    drop(g);
    // Clicked for real. Nothing is downloaded: `HALOS_GET_HERE` says that the voice model lies
    // in its folder as `.part` files, as when all but the last step was done.
    if std::env::var_os("HALOS_GET_HERE").is_some() {
        c.app.ed.audio_page.panel = None;
        c.shot("g9_clicked", Some(pos2(1552.0, 430.0)));
        for _ in 0..200 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            c.frame(vec![], None);
        }
        c.shot("g9_done", None);
        assert_eq!(crate::encore::left(Part::Voice), 0);
    }
}

/// The Audio Edit page: every card, panel and window.
#[test]
#[ignore = "writes pictures; needs HALOS_TEST_PNG, HALOS_SPEECH_DIR and a GPU"]
fn audio_pictures() {
    use crate::panels::audio::{Clock, Side, Tool};
    use crate::panels::audio_desk::{self as desk, wait};
    use crate::panels::audio_panels::PANELS;
    use crate::panels::audio_windows::Window;
    use halos_core::sound::Rack;
    let mut c = Camera::new();
    c.app.new_dialog.close();
    c.app.workspace = Workspace::AudioEdit;
    c.shot("b7_empty", None);
    interview(&mut c);
    c.shot("b0_audio", None);
    const LEFT: PointerButton = PointerButton::Primary;
    c.shot("e0_noises", Some(pos2(1480.0, 335.0)));
    c.shot("e1_sounds_like", Some(pos2(1480.0, 435.0)));
    c.shot("e2_my_voices", Some(pos2(1430.0, 470.0)));
    c.shot_after("e3_edit_menu", &[(pos2(36.0, 76.0), LEFT), (pos2(120.0, 152.0), LEFT)]);
    c.shot_after("e4_repair_menu", &[(pos2(70.0, 76.0), LEFT), (pos2(120.0, 262.0), LEFT)]);
    c.shot_after("e5_sound_menu", &[(pos2(450.0, 200.0), PointerButton::Secondary)]);
    c.shot("e6_new_track", Some(pos2(184.0, 122.0)));
    c.app.ed.audio_page.voice_part = Some(1);
    c.shot("e7_quality", None);
    c.app.ed.audio_page.voice_part = Some(0);
    for (name, w, more) in [("e8_save_more", Window::Save, pos2(618.0, 550.0)), ("e9_record_more", Window::Record, pos2(652.0, 585.0))] {
        c.app.ed.audio_page.window = Some(w);
        c.shot(name, Some(more));
    }
    c.app.ed.audio_page.window = None;
    c.shot("b1_actions", Some(pos2(36.0, 76.0)));
    c.shot("b2_fixes", Some(pos2(70.0, 76.0)));
    for (i, (panel, name, _)) in PANELS.into_iter().enumerate() {
        c.app.ed.audio_page.panel = Some(panel);
        if name == "Pitch" {
            // The guest's: notes belong to one take.
            let id = c.app.ed.project.sound.tracks[1].sounds[0].id;
            c.app.ed.audio_page.pick(1, Some(id));
        }
        c.shot("settling", None);
        std::thread::sleep(std::time::Duration::from_millis(600));
        c.frame(vec![], None);
        wait(&mut c.app.ed, &c.ctx.clone());
        c.shot(&format!("c{i}_{}", name.to_lowercase()), None);
    }
    c.app.ed.audio_page.panel = None;
    for w in Window::ALL {
        c.app.ed.audio_page.window = Some(w);
        c.shot(&format!("d{}_{w:?}", w as u8).to_lowercase(), None);
    }
    let p = &mut c.app.ed.audio_page;
    (p.window, p.effect, p.side) = (None, Some((Rack::Track(0), 0)), Side::Track);
    c.shot("b3_equalizer", None);
    let p = &mut c.app.ed.audio_page;
    (p.effect, p.spectrum, p.more, p.picture) = (None, true, true, true);
    c.shot("b4_spectrum", None);
    let p = &mut c.app.ed.audio_page;
    (p.spectrum, p.picture, p.range) = (false, false, Some((20.0, 26.0)));
    c.shot("b4_range", None);
    let song = c.app.ed.project.sound.tracks[2].sounds[0].id;
    let p = &mut c.app.ed.audio_page;
    (p.range, p.tool, p.looped, p.clock) = (None, Tool::Volume, true, Clock::Bars);
    p.pick(2, Some(song));
    c.shot("b5_volume_lines", None);
    let p = &mut c.app.ed.audio_page;
    (p.tool, p.clock) = (Tool::Fade, Clock::Time);
    c.shot("b5_fades", None);
    let p = &mut c.app.ed.audio_page;
    (p.tool, p.effect, p.zoom, p.from, p.track) = (Tool::Select, Some((Rack::Track(0), 1)), 6.0, 18.0, 0);
    c.shot("b6_compressor_zoomed", None);
    let p = &mut c.app.ed.audio_page;
    (p.effect, p.zoom) = (None, 1.0);
    desk::with(&mut c.app.ed, |p| p.open_voice());
    c.size = vec2(1100.0, 700.0);
    c.shot("b8_small_window", None);
    c.app.ed.audio_page.panel = Some(PANELS[1].0);
    c.shot("b9_small_text", None);
}

/// The Rotoscope on a real clip, with the real engine: `HALOS_ROTO_CLIP` (a video),
/// `HALOS_ROTO_BOX` ("[left,top,right,bottom]" around somebody in its first frame, as in the
/// AI tool) and `HALOS_ROTO_PROGRAM` (halos.exe).
#[test]
#[ignore = "writes pictures; needs HALOS_TEST_PNG, HALOS_ROTO_*, the model and a GPU"]
fn roto_pictures() {
    use serde_json::json;
    let var = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k}"));
    let _ = halos_encore::PROGRAM.set(var("HALOS_ROTO_PROGRAM").into());
    let b: [f32; 4] = serde_json::from_str(&var("HALOS_ROTO_BOX")).unwrap();
    let mut c = Camera::new();
    c.app.new_dialog.close();
    c.app.workspace = Workspace::VideoEdit;
    let tool = |c: &mut Camera, name: &str, args: serde_json::Value| crate::agent::run_tool(&mut c.app.ed, &c.ctx.clone(), name, &args).unwrap_or_else(|e| panic!("{name}: {e}"));
    tool(&mut c, "set_sequence", json!({ "width": 1920, "height": 1080, "fps": 30 }));
    let m = tool(&mut c, "import_media", json!({ "paths": [var("HALOS_ROTO_CLIP")] }));
    println!("{m}");
    let name = std::path::Path::new(&var("HALOS_ROTO_CLIP")).file_name().unwrap().to_string_lossy().to_string();
    tool(&mut c, "add_media_clip", json!({ "media": name, "at": 0 }));
    let clip = c.app.ed.seq().tracks.iter().flat_map(|t| &t.clips).next().unwrap().id;
    tool(&mut c, "trim_clip", json!({ "clip": clip, "end": 12 }));
    c.app.ed.timeline.fit_request = true;
    c.app.ed.set_canvas_tool(crate::app::CanvasTool::Roto);
    for _ in 0..60 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        c.frame(vec![], None);
    }
    c.shot("r0_tool", None);
    let pic = c.app.ed.picture_rect.unwrap();
    let k = pic.height() / 1080.0;
    let mid = pic.center() + vec2(b[0] + b[2], b[1] + b[3]) * 0.5 * k;
    let round: Vec<Pos2> = (0..48).map(|i| i as f32 / 48.0 * std::f32::consts::TAU).map(|a| mid + vec2((b[2] - b[0]) * a.cos(), (b[3] - b[1]) * a.sin()) * 0.5 * k).map(|p| pic.shrink(2.0).clamp(p)).collect();
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    c.frame(vec![Event::PointerMoved(round[0])], None);
    c.frame(vec![button(round[0], true)], None);
    for (i, p) in round.iter().enumerate() {
        c.frame(vec![Event::PointerMoved(*p)], (i == 30).then_some("r1_drawing"));
    }
    c.frame(vec![button(round[47], false)], None);
    c.shot("r2_drawn", None);
    assert_eq!(c.app.ed.seq().find_clip(clip).unwrap().1.masks.len(), 1);
    // The Track button: where the bar under the picture ends.
    let bar = c.ctx.memory(|m| m.area_rect(egui::Id::unique("roto_bar"))).unwrap();
    let track = pos2(bar.right() - 30.0, bar.center().y);
    c.frame(vec![Event::PointerMoved(track)], None);
    c.frame(vec![button(track, true)], None);
    c.frame(vec![button(track, false)], None);
    assert!(c.app.ed.roto.busy(), "{}", c.app.ed.status);
    let t = std::time::Instant::now();
    let mut shots = 0;
    while c.app.ed.roto.busy() && t.elapsed().as_secs() < 90 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        let name = [(1, "r3_starting"), (6, "r4_tracking")].get(shots).filter(|s| t.elapsed().as_secs() >= s.0).map(|s| s.1);
        shots += name.is_some() as usize;
        c.frame(vec![], name);
    }
    println!("{} after {:?}", c.app.ed.status, t.elapsed());
    c.app.ed.playhead = 8.0;
    c.shot("r5_tracked", None);
    // Another tool: cut out.
    c.app.ed.set_canvas_tool(crate::app::CanvasTool::Select);
    c.shot("r6_cut_out", None);
}

/// Every look of the Optical Flare over two videos of yours (HALOS_FLARE_CLIPS: a dark and a
/// bright one, with a `;` between), then a light that moves, made with the AI tools and
/// exported as `flare.mp4`; and its controls in the app.
#[test]
#[ignore = "writes pictures and a video; needs HALOS_TEST_PNG, HALOS_FLARE_CLIPS, FFmpeg and a GPU"]
fn flare_pictures() {
    use serde_json::json;
    let mut c = Camera::new();
    c.app.new_dialog.close();
    c.app.workspace = Workspace::VideoEdit;
    let tool = |c: &mut Camera, name: &str, args: serde_json::Value| crate::agent::run_tool(&mut c.app.ed, &c.ctx.clone(), name, &args).unwrap_or_else(|e| panic!("{name}: {e}"));
    let files: Vec<String> = std::env::var("HALOS_FLARE_CLIPS").expect("HALOS_FLARE_CLIPS").split(';').map(str::to_string).collect();
    tool(&mut c, "import_media", json!({ "paths": files }));
    let names: Vec<String> = c.app.ed.project.media.iter().map(|m| m.name.clone()).collect();
    let (each, moving) = (6, 75);
    let mut at = 0;
    for name in &names {
        for l in halos_effects::flare::LOOKS {
            let id = tool(&mut c, "add_media_clip", json!({ "media": name, "start": at, "duration": each, "with_audio": false }))["id"].clone();
            tool(&mut c, "set_flare", json!({ "clip": id, "look": l.name, "x": 27, "y": 24 }));
            at += each;
        }
    }
    let from = at;
    for name in &names {
        tool(&mut c, "add_media_clip", json!({ "media": name, "start": at, "duration": moving, "with_audio": false }));
        at += moving;
    }
    let light = tool(&mut c, "add_adjustment_layer", json!({ "start": from, "duration": 2 * moving }))["id"].clone();
    for (x, y, t) in [(-12, 30, from), (112, 12, at - 1)] {
        tool(&mut c, "set_flare", json!({ "clip": light, "x": x, "y": y, "at": t, "keyframe": true }));
    }
    let path = c.dir.join("flare.mp4");
    let settings = halos_export::Settings { audio: false, ..Default::default() };
    c.app.ed.export_request = Some(super::ExportRequest { path, settings, range: Some((0, at)), reply: None });
    c.frame(vec![], None);
    let started = std::time::Instant::now();
    while c.app.ed.export.is_some() {
        c.frame(vec![], None);
        assert!(started.elapsed().as_secs() < 240, "{}", c.app.ed.status);
    }
    println!("{} ({:.1} s for {at} frames)", c.app.ed.status, started.elapsed().as_secs_f32());
    // The app: the light's ring on the picture, the controls folded and open.
    let id = c.app.ed.seq().tracks.iter().flat_map(|t| &t.clips).find(|k| k.contains(3)).unwrap().id;
    c.app.ed.playhead = 3.0;
    crate::app::show_tab(&mut c.app.dock, crate::app::Tab::ClipEffects);
    for (name, q) in [("h0_flare", 1.0), ("h1_flare_quarter", 0.25)] {
        // Taking a picture presses Esc, which lets go of the clip.
        c.app.ed.select_only(id);
        c.app.ed.quality = q;
        c.shot(name, None);
    }
    c.app.ed.quality = 1.0;
    for (name, click) in [("h2_flare_looks", "Warm Sun"), ("h3_flare_parts", "Parts"), ("h4_flare_more", "More")] {
        c.app.ed.select_only(id);
        let pos = c.find_text(click).unwrap_or_else(|| panic!("no {click}"));
        c.shot(name, Some(pos));
    }
}
