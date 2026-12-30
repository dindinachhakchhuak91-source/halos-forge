//! Does Halos stay as light and quick as it starts? The whole app, drawn off screen on the
//! real GPU, used hard while its memory, graphics memory, threads and FFmpeg processes are
//! counted:
//! - `soak_reopen`: open, edit, close and reopen projects.
//! - `soak_session`: thousands of edits in one project.
//! - `soak_sound`: a long session in the audio editor.
//! - `soak_resources`: what is still held after pictures, videos, effects and an export.
//!
//! Run each in a process of its own, with its own TEMP and APPDATA (as the pictures):
//! `cargo test soak_reopen -- --ignored --nocapture`. `HALOS_SOAK_ONLY_MEASURE=1` prints the
//! numbers without failing.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use eframe::{App, egui_wgpu, wgpu};
use egui::{Event, Modifiers, PointerButton, Pos2, Rect, pos2};

use super::*;
use crate::app::pictures::Camera;

const MB: f64 = 1024.0 * 1024.0;

/// What Windows says this process, and the programs it started, hold.
#[derive(Clone, Copy, Debug, Default)]
struct Held {
    /// Memory only this process uses.
    ram: f64,
    gpu: f64,
    textures: usize,
    threads: u32,
    handles: u32,
    /// FFmpeg processes still running, and their memory.
    ffmpegs: u32,
    ffmpeg_ram: f64,
}

#[cfg(windows)]
mod sys {
    #[repr(C)]
    #[derive(Default)]
    pub struct Memory {
        pub cb: u32,
        pub faults: u32,
        pub sizes: [usize; 8],
        pub private: usize,
    }
    #[repr(C)]
    pub struct Entry {
        pub size: u32,
        pub usage: u32,
        pub pid: u32,
        pub heap: usize,
        pub module: u32,
        pub threads: u32,
        pub parent: u32,
        pub priority: i32,
        pub flags: u32,
        pub exe: [u16; 260],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn GetCurrentProcess() -> isize;
        pub fn K32GetProcessMemoryInfo(h: isize, m: *mut Memory, cb: u32) -> i32;
        pub fn GetProcessHandleCount(h: isize, n: *mut u32) -> i32;
        pub fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        pub fn CloseHandle(h: isize) -> i32;
        pub fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> isize;
        pub fn Process32FirstW(h: isize, e: *mut Entry) -> i32;
        pub fn Process32NextW(h: isize, e: *mut Entry) -> i32;
    }

    pub fn private(h: isize) -> usize {
        let mut m = Memory { cb: size_of::<Memory>() as u32, ..Default::default() };
        // SAFETY: `m` is the struct the call fills, with its size.
        unsafe { K32GetProcessMemoryInfo(h, &mut m, m.cb) };
        m.private
    }

    /// (threads of this process, FFmpegs it started, their bytes)
    pub fn family() -> (u32, u32, usize) {
        let me = std::process::id();
        let (mut threads, mut n, mut bytes) = (0, 0, 0);
        // SAFETY: plain Win32 calls on a snapshot closed below and a zeroed, sized entry.
        unsafe {
            let snap = CreateToolhelp32Snapshot(2, 0);
            let mut e: Entry = std::mem::zeroed();
            e.size = size_of::<Entry>() as u32;
            let mut more = Process32FirstW(snap, &mut e);
            while more != 0 {
                if e.pid == me {
                    threads = e.threads;
                } else if e.parent == me && String::from_utf16_lossy(&e.exe).to_lowercase().starts_with("ffmpeg") {
                    let h = OpenProcess(0x1000, 0, e.pid);
                    if h != 0 {
                        n += 1;
                        bytes += private(h);
                        CloseHandle(h);
                    }
                }
                more = Process32NextW(snap, &mut e);
            }
            CloseHandle(snap);
        }
        (threads, n, bytes)
    }
}

struct Bench {
    cam: Camera,
    target: Option<halos_render::Tex>,
    /// CPU time of each frame, in ms.
    times: Vec<f32>,
    /// How soon the last frame asked for another one.
    again: Duration,
    dir: PathBuf,
}

impl Bench {
    fn new(name: &str) -> Bench {
        let mut cam = Camera::new();
        cam.app.new_dialog.close();
        cam.app.workspace = Workspace::VideoEdit;
        // No sound card: these play silently.
        cam.app.audio_failed = true;
        let dir = std::env::temp_dir().join(format!("halos-soak-{name}"));
        std::fs::create_dir_all(&dir).unwrap();
        Bench { cam, target: None, times: Vec::new(), again: Duration::MAX, dir }
    }

    fn ed(&mut self) -> &mut Editor {
        &mut self.cam.app.ed
    }

    /// One whole frame as the window does it: the app, then the GPU, then freeing what
    /// the frame let go of.
    fn frame(&mut self, events: Vec<Event>) {
        let c = &mut self.cam;
        c.time += 1.0 / 60.0;
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, c.size)), time: Some(c.time), events, ..Default::default() };
        let mut frame = eframe::Frame::_new_kittest();
        frame.wgpu_render_state = Some(c.rs.clone());
        let t = Instant::now();
        let app = &mut c.app;
        app.logic(&c.ctx, &mut frame);
        let mut out = c.ctx.run_ui(input, |ui| app.ui(ui, &mut frame));
        self.again = out.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
        let prims = c.ctx.tessellate(std::mem::take(&mut out.shapes), 1.0);
        self.times.push(t.elapsed().as_secs_f32() * 1000.0);
        let (rs, mut gpu) = (&c.rs, c.rs.renderer.write());
        for (id, d) in out.textures_delta.set.iter().flat_map(|(id, all)| all.iter().map(move |d| (id, d))) {
            gpu.update_texture(&rs.device, &rs.queue, *id, d);
        }
        let (w, h) = (c.size.x as u32, c.size.y as u32);
        let sd = egui_wgpu::ScreenDescriptor { size_in_pixels: [w, h], pixels_per_point: 1.0 };
        let target = self.target.get_or_insert_with(|| halos_render::make_texture(&rs.device, w, h, pictures::FORMAT));
        let mut enc = rs.device.create_command_encoder(&Default::default());
        let more = gpu.update_buffers(&rs.device, &rs.queue, &mut enc, &prims, &sd);
        let mut pass = halos_render::clear_pass(&mut enc, &target.view).forget_lifetime();
        gpu.render(&mut pass, &prims, &sd);
        drop(pass);
        for id in &out.textures_delta.free {
            gpu.free_texture(id);
        }
        out.textures_delta.clear();
        rs.queue.submit(more.into_iter().chain([enc.finish()]));
        rs.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame(vec![]);
        }
    }

    /// Draws until the picture shows what it should.
    fn settle(&mut self) {
        let t = Instant::now();
        self.frames(2);
        while !self.ed().picture_settled() && t.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(3));
            self.frame(vec![]);
        }
        assert!(self.ed().picture_settled(), "the picture never finished");
    }

    /// Nobody touches Halos for a while (it draws only when something asks it to).
    fn idle(&mut self, secs: f64) {
        let t = Instant::now();
        while t.elapsed().as_secs_f64() < secs {
            std::thread::sleep(Duration::from_millis(50));
            self.frame(vec![]);
        }
    }

    fn tool(&mut self, name: &str, args: Value) -> Value {
        let ctx = self.cam.ctx.clone();
        crate::agent::run_tool(self.ed(), &ctx, name, &args).unwrap_or_else(|e| panic!("{name} {args}: {e}"))
    }

    fn see(&mut self, at: Frame) {
        self.ed().playhead = at as f64;
        self.settle();
    }

    fn click(&mut self, pos: Pos2) {
        let press = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![press(true)]);
        self.frame(vec![press(false)]);
    }

    fn save(&mut self, name: &str) -> PathBuf {
        let path = self.dir.join(name);
        let ctx = self.cam.ctx.clone();
        self.ed().save_project_to(&ctx, path.clone());
        while self.ed().saving.is_some() {
            self.idle(0.05);
        }
        assert!(!self.ed().dirty, "{}", self.ed().status);
        path
    }

    fn open(&mut self, path: &std::path::Path) {
        self.ed().open_path(path.to_path_buf());
        assert!(self.ed().status.starts_with("Opened"), "{}", self.ed().status);
        self.settle();
    }

    /// Closes the project: an empty one takes its place.
    fn close(&mut self) {
        self.ed().new_project(Project::new("Empty"));
        self.cam.app.workspace = Workspace::VideoEdit;
        self.idle(1.0);
    }

    fn held(&self) -> Held {
        let rs = &self.cam.rs;
        let gpu = rs.device.generate_allocator_report().map_or(0.0, |r| r.total_allocated_bytes as f64 / MB);
        let textures = rs.instance.generate_report().map_or(0, |r| r.hub.textures.num_allocated);
        #[cfg(windows)]
        {
            let mut handles = 0;
            // SAFETY: the pseudo handle of this process and a place for the count.
            let ram = unsafe {
                sys::GetProcessHandleCount(sys::GetCurrentProcess(), &mut handles);
                sys::private(sys::GetCurrentProcess()) as f64 / MB
            };
            let (threads, ffmpegs, bytes) = sys::family();
            Held { ram, gpu, textures, threads, handles, ffmpegs, ffmpeg_ram: bytes as f64 / MB }
        }
        #[cfg(not(windows))]
        Held { gpu, textures, ..Default::default() }
    }

    fn report(&self, what: &str) -> Held {
        let h = self.held();
        println!(
            "SOAK {what:<34} RAM {:>6.0} MB | GPU {:>5.0} MB, {:>4} textures | {:>3} threads, {:>4} handles | {} ffmpeg, {:>5.0} MB",
            h.ram, h.gpu, h.textures, h.threads, h.handles, h.ffmpegs, h.ffmpeg_ram
        );
        // A bad leak must not take the computer down with it.
        assert!(h.ram + h.ffmpeg_ram < 2200.0, "stopped: {:.0} MB in use", h.ram + h.ffmpeg_ram);
        h
    }

    fn median_ms(&mut self) -> f32 {
        let mut t = std::mem::take(&mut self.times);
        t.sort_by(f32::total_cmp);
        t.get(t.len() / 2).copied().unwrap_or(0.0)
    }
}

/// How long a fixed amount of work takes now, in ms: laptops slow down when they get hot.
fn yardstick() -> f32 {
    let work = || {
        let t = Instant::now();
        let mut m = std::collections::BTreeMap::new();
        for k in 0..20_000u64 {
            m.insert(k.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40, vec![k; 4]);
        }
        std::hint::black_box(&m);
        t.elapsed().as_secs_f32() * 1000.0
    };
    (0..7).map(|_| work()).fold(f32::MAX, f32::min)
}

/// Fails with `what`, unless only measuring.
fn check(ok: bool, what: String) {
    if !ok {
        println!("SOAK PROBLEM {what}");
        assert!(std::env::var_os("HALOS_SOAK_ONLY_MEASURE").is_some(), "{what}");
    }
}

fn sample(name: &str) -> String {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples").join(name).to_string_lossy().into_owned()
}

/// Photos as a camera takes them: 20 megapixels, 76 MB each once decoded.
fn photos(dir: &std::path::Path, n: usize) -> Vec<String> {
    (0..n)
        .map(|k| {
            let path = dir.join(format!("photo{k}.png"));
            if !path.exists() {
                let img = image::RgbImage::from_fn(5472, 3648, |x, y| image::Rgb([(x / 22) as u8, (y / 15) as u8, (k * 40) as u8]));
                img.save(&path).unwrap();
            }
            path.to_string_lossy().into_owned()
        })
        .collect()
}

const VIDEOS: [&str; 5] = ["Gradient_Sky.mp4", "Life_Cells.mp4", "Mandelbrot_Zoom.mp4", "Pattern_Motion.mp4", "GreenScreen_Subject.mp4"];

/// A video edit: five videos in a row, then the photos, with sound, titles, a transition,
/// effects and an adjustment layer.
fn video_project(b: &mut Bench, photo_count: usize) {
    b.ed().new_project(Project::new("Video"));
    b.cam.app.workspace = Workspace::VideoEdit;
    b.frames(2);
    let mut paths: Vec<String> = VIDEOS.iter().map(|v| sample(v)).collect();
    let photos = photos(&b.dir, photo_count);
    paths.extend(photos.iter().cloned());
    paths.push(sample("Music_Loop.wav"));
    b.tool("import_media", json!({ "paths": paths }));
    b.idle(1.0);
    for (k, v) in VIDEOS.iter().enumerate() {
        b.tool("add_media_clip", json!({ "media": v, "start": k * 150, "duration": 150 }));
    }
    for k in 0..photo_count {
        b.tool("add_media_clip", json!({ "media": format!("photo{k}.png"), "start": 750 + k * 60, "duration": 60 }));
    }
    b.tool("add_media_clip", json!({ "media": "Music_Loop.wav", "start": 0 }));
    let clips: Vec<Id> = b.ed().seq().tracks.iter().flat_map(|t| &t.clips).filter(|c| c.name.contains("Life") || c.name.contains("Mandel")).map(|c| c.id).collect();
    b.tool("add_effect", json!({ "clip": clips[0], "effect": "gaussian_blur" }));
    b.tool("set_transition", json!({ "clip": clips[1], "edge": "in", "transition": "cross_dissolve" }));
    b.tool("add_title", json!({ "text": "Soak", "start": 30, "duration": 90 }));
    b.tool("add_adjustment_layer", json!({ "start": 300, "duration": 100 }));
}

fn drawing_project(b: &mut Bench) {
    b.tool("new_project", json!({ "kind": "animation", "width": 1920, "height": 1080, "discard_changes": true }));
    b.cam.app.workspace = Workspace::Animate;
    b.frames(3);
    for f in 0..8 {
        if f > 0 {
            b.tool("add_frame", json!({}));
        }
        draw(b, f);
        b.frames(2);
    }
}

fn draw(b: &mut Bench, k: usize) {
    let x = 100.0 + (k * 97 % 1500) as f64;
    b.tool("draw", json!({ "strokes": [
        { "ellipse": [x, 500, 200, 160], "brush": "pencil", "size": 40 },
        { "points": [[x, 80], [x + 200.0, 900], [x + 300.0, 200]], "size": 24 },
    ] }));
}

/// Test 1: open, edit, close and reopen projects.
#[test]
#[ignore = "takes a minute; needs a GPU and FFmpeg"]
fn soak_reopen() {
    let mut b = Bench::new("reopen");
    b.idle(0.5);
    b.report("Halos just started");
    video_project(&mut b, 3);
    let video = b.save("video.hls");
    drawing_project(&mut b);
    let drawing = b.save("drawing.hls");
    b.close();
    b.report("both projects made, closed");
    let mut after = Vec::new();
    for round in 1..=4 {
        b.open(&video);
        for at in [60, 200, 310, 480, 640, 760, 820, 880] {
            b.see(at);
        }
        // Play a little, then change things and take some of it back.
        b.ed().playhead = 100.0;
        b.ed().playing = true;
        b.idle(0.6);
        b.ed().playing = false;
        b.tool("split", json!({ "at": 60 }));
        let font = ["Arial", "Georgia", "Impact"][round % 3];
        b.tool("add_title", json!({ "text": format!("Round {round}"), "start": 600, "duration": 60, "font": font }));
        b.see(620);
        b.ed().undo();
        b.ed().undo();
        b.ed().redo();
        for w in [Workspace::Export, Workspace::AudioEdit, Workspace::Compressor, Workspace::VideoEdit] {
            b.cam.app.workspace = w;
            b.frames(3);
        }
        for x in [92.0, 160.0, 34.0] {
            b.click(pos2(x, 58.0));
        }
        b.open(&drawing);
        for k in 0..4 {
            draw(&mut b, k + round);
            b.frames(2);
        }
        b.ed().undo();
        b.close();
        after.push(b.report(&format!("round {round}, all closed")));
    }
    // Many more, quickly: a small leak shows only here.
    let mut quick = Vec::new();
    for round in 1..=40 {
        b.open(&video);
        b.see(if round % 2 == 0 { 130 } else { 760 });
        b.open(&drawing);
        draw(&mut b, round);
        b.frames(2);
        b.ed().new_project(Project::new("Empty"));
        b.cam.app.workspace = Workspace::VideoEdit;
        b.frames(3);
        if round % 10 == 0 {
            b.idle(0.5);
            quick.push(b.report(&format!("{round} quick reopens")).ram);
        }
    }
    println!("SOAK RESULT quick reopens: {:+.2} MB each", (quick[3] - quick[0]) / 30.0);
    check(quick[3] - quick[0] < 15.0, format!("memory grew {:.0} MB over 30 quick reopens", quick[3] - quick[0]));
    // The first rounds fill the caches that are meant to stay.
    let (a, z) = (after[0], after[3]);
    println!("SOAK RESULT per reopen: RAM {:+.1} MB, GPU {:+.1} MB, textures {:+.1}, threads {:+.1}, handles {:+.1}, ffmpeg {:+.1}", (z.ram - a.ram) / 3.0, (z.gpu - a.gpu) / 3.0, (z.textures as f64 - a.textures as f64) / 3.0, (z.threads as f64 - a.threads as f64) / 3.0, (z.handles as f64 - a.handles as f64) / 3.0, (z.ffmpegs as f64 - a.ffmpegs as f64) / 3.0);
    check(z.ram - a.ram < 25.0, format!("memory grew {:.0} MB over 3 reopens", z.ram - a.ram));
    check(z.gpu - a.gpu < 8.0, format!("graphics memory grew {:.0} MB over 3 reopens", z.gpu - a.gpu));
    check(z.textures <= a.textures + 2, format!("textures went from {} to {}", a.textures, z.textures));
    check(z.threads <= a.threads + 2, format!("threads went from {} to {}", a.threads, z.threads));
    check(z.ffmpegs == 0, format!("{} FFmpegs still run with everything closed", z.ffmpegs));
}

/// Test 2: a long session in one project. Every block does the same work on a project of the
/// same size, so the last one should take as long as the first.
#[test]
#[ignore = "takes a minute or two; needs a GPU and FFmpeg"]
fn soak_session() {
    let mut b = Bench::new("session");
    video_project(&mut b, 2);
    for k in 0..120 {
        b.tool("add_title", json!({ "text": format!("Title {k}"), "start": (k % 40) * 30, "duration": 28 }));
    }
    let title: Vec<Id> = b.ed().seq().tracks.iter().flat_map(|t| &t.clips).filter(|c| c.name.starts_with("Title")).map(|c| c.id).collect();
    b.settle();
    b.report("a project of 130 clips");
    let mut blocks = Vec::new();
    let mut actions = 0;
    for block in 1..=12 {
        b.times.clear();
        for k in 0..60 {
            let id = title[(k * 7) % title.len()];
            // A keyframed property set and taken back, a look, a move, a split and an effect.
            b.tool("set_property", json!({ "clip": id, "property": "transform.pos_x", "value": k, "at": 3, "keyframe": true }));
            b.frame(vec![]);
            b.tool("set_property", json!({ "clip": id, "property": "transform.opacity", "value": 50 + k % 50 }));
            b.frame(vec![]);
            b.tool("add_effect", json!({ "clip": id, "effect": "gaussian_blur" }));
            b.frame(vec![]);
            b.ed().undo();
            b.ed().select_only(id);
            b.frame(vec![]);
            b.tool("add_title", json!({ "text": "Short", "start": 2000, "duration": 30 }));
            b.frame(vec![]);
            b.ed().undo();
            // Scrub: the timeline, the monitor and its videos follow.
            b.ed().playhead = ((k * 13 + block * 5) % 870) as f64;
            b.frames(3);
            // The mouse wanders over the panels.
            b.frame(vec![Event::PointerMoved(pos2((k * 131 % 1600) as f32, (k * 77 % 960) as f32))]);
            actions += 9;
        }
        let (project, ctx) = (b.ed().project.clone(), b.cam.ctx.clone());
        let _ = ctx;
        b.cam.app.autosave.write_now(&project, None);
        b.see(870);
        let (ms, cpu) = (b.median_ms(), yardstick());
        let h = b.report(&format!("after {actions} actions, {ms:.2} ms ({:.2})", ms / cpu));
        blocks.push((ms / cpu, h));
    }
    let avg = |r: std::ops::Range<usize>| blocks[r.clone()].iter().map(|b| b.0).sum::<f32>() / r.len() as f32;
    let (first, last) = (avg(1..4), avg(9..12));
    let (a, z) = (blocks[3].1, blocks[11].1);
    println!("SOAK RESULT frame {first:.2} -> {last:.2} yardsticks ({:+.0}%), RAM {:+.0} MB, GPU {:+.0} MB over the last 8 blocks", (last / first - 1.0) * 100.0, z.ram - a.ram, z.gpu - a.gpu);
    check(last < first * 1.25, format!("frames went from {first:.2} to {last:.2} yardsticks"));
    check(z.ram - a.ram < 30.0, format!("memory grew {:.0} MB", z.ram - a.ram));
    check(z.gpu - a.gpu < 10.0, format!("graphics memory grew {:.0} MB", z.gpu - a.gpu));
    check(z.threads <= a.threads + 2, format!("threads went from {} to {}", a.threads, z.threads));
}

/// Test 3: what is still held once it isn't needed.
#[test]
#[ignore = "takes a minute; needs a GPU and FFmpeg"]
fn soak_resources() {
    let mut b = Bench::new("resources");
    b.idle(0.5);
    let start = b.report("Halos just started");
    video_project(&mut b, 6);
    b.see(2000);
    b.report("project open, nothing shown");
    for k in 0..6 {
        b.see(760 + k * 60);
    }
    b.see(2000);
    b.idle(1.0);
    let photos = b.report("6 photos shown, then left");
    for at in (0..750).step_by(25) {
        b.see(at);
    }
    b.report("5 videos scrubbed");
    b.see(2000);
    b.idle(12.0);
    let rest = b.report("12 s later, nothing shown");
    let path = b.dir.join("out.mp4");
    let settings = b.ed().export_settings.clone();
    b.ed().export_request = Some(ExportRequest { path, settings, range: Some((280, 330)), reply: None });
    b.frame(vec![]);
    let t = Instant::now();
    while b.ed().export.is_some() {
        b.frame(vec![]);
        std::thread::sleep(Duration::from_millis(1));
        assert!(t.elapsed().as_secs() < 120, "export: {}", b.ed().status);
    }
    assert!(b.ed().status.starts_with("Exported"), "{}", b.ed().status);
    b.report("a video exported");
    b.see(2000);
    b.idle(12.0);
    let exported = b.report("12 s after the export");
    b.close();
    b.idle(12.0);
    let closed = b.report("project closed, 12 s later");
    println!("SOAK RESULT kept: photos {:+.0} MB, at rest {:+.0} MB, closed {:+.0} MB, GPU {:+.0} MB", photos.ram - start.ram, rest.ram - start.ram, closed.ram - start.ram, closed.gpu - start.gpu);
    check(photos.ram - start.ram < 260.0, format!("{:.0} MB held after looking at 6 photos", photos.ram - start.ram));
    check(rest.ffmpegs == 0, format!("{} FFmpegs ({:.0} MB) wait while nothing plays", rest.ffmpegs, rest.ffmpeg_ram));
    check(exported.gpu - rest.gpu < 8.0, format!("the export left {:.0} MB of graphics memory", exported.gpu - rest.gpu));
    check(closed.ffmpegs == 0, format!("{} FFmpegs run with nothing open", closed.ffmpegs));
    check(closed.ram - start.ram < 120.0, format!("{:.0} MB still held after closing", closed.ram - start.ram));
    check(closed.gpu - start.gpu < 10.0, format!("{:.0} MB of graphics memory still held after closing", closed.gpu - start.gpu));
}

/// Undo steps, and trying out fonts, in a big project.
#[test]
#[ignore = "takes a while; needs a GPU"]
fn soak_undo() {
    let mut b = Bench::new("undo");
    let add = |b: &mut Bench| {
        let track = b.ed().seq().tracks.iter().rev().find(|t| t.kind == halos_core::TrackKind::Video).unwrap().id;
        let clips = (0..1000).map(|k| Edit::AddClip { track, clip: halos_core::Clip::new(format!("Clip {k}"), halos_core::ClipSource::Color { rgba: [90, 90, 90, 255] }, k * 30, 30) });
        let all = Edit::Batch(clips.collect());
        assert!(b.ed().edit(all));
    };
    add(&mut b);
    b.frames(5);
    let a = b.report("a video edit of 1000 clips");
    let ids: Vec<Id> = b.ed().seq().tracks.iter().flat_map(|t| &t.clips).map(|c| c.id).collect();
    let before = b.ed().project.clone();
    b.times.clear();
    let t = Instant::now();
    for k in 0..200 {
        let mut c = b.ed().seq().find_clip(ids[k * 5]).unwrap().1.clone();
        c.transform.scale.value = 50.0 + k as f32;
        assert!(b.ed().edit(Edit::ReplaceClip { clip: c }));
    }
    let ms = t.elapsed().as_secs_f64() * 5.0;
    let z = b.report(&format!("200 edits later ({ms:.1} ms each)"));
    let after = b.ed().project.clone();
    for _ in 0..200 {
        b.ed().undo();
    }
    assert!(b.ed().project.sequences == before.sequences, "undo brings back every clip");
    for _ in 0..200 {
        b.ed().redo();
    }
    assert!(b.ed().project.sequences == after.sequences, "redo brings back every change");
    drop((before, after));
    b.close();
    b.tool("new_project", json!({ "kind": "animation", "width": 1920, "height": 1080, "discard_changes": true }));
    b.cam.app.workspace = Workspace::Animate;
    b.frames(3);
    draw(&mut b, 0);
    for k in 1..240 {
        b.tool("add_frame", json!({ "copy": true }));
        if k % 8 == 0 {
            draw(&mut b, k);
        }
    }
    b.frames(3);
    let c = b.report("an animation of 240 frames");
    for k in 0..80 {
        b.tool("draw", json!({ "points": [[100 + k, 100], [160 + k, 160]], "size": 8 }));
    }
    let d = b.report("80 small strokes later");
    b.close();
    b.report("closed");
    b.tool("add_title", json!({ "text": "Fonts", "start": 0, "duration": 100 }));
    b.settle();
    let e = b.report("a title");
    let id = b.ed().seq().tracks.iter().flat_map(|t| &t.clips).next().unwrap().id;
    let fonts: Vec<String> = halos_core::fonts::installed().iter().map(|f| f.to_string()).collect();
    for f in &fonts {
        b.tool("update_clip", json!({ "clip": id, "patch": { "source": { "Title": { "style": { "font": f } } } } }));
        b.frames(3);
    }
    let ms = b.median_ms();
    let f = b.report(&format!("{} fonts tried ({ms:.1} ms a frame)", fonts.len()));
    println!("SOAK RESULT undo: {:+.0} MB for 200 edits, {:+.0} MB for 80 strokes; fonts {:+.0} MB", z.ram - a.ram, d.ram - c.ram, f.ram - e.ram);
    check(z.ram - a.ram < 60.0, format!("200 undo steps hold {:.0} MB", z.ram - a.ram));
    check(d.ram - c.ram < 60.0, format!("80 strokes hold {:.0} MB", d.ram - c.ram));
    check(f.ram - e.ram < 120.0, format!("fonts tried hold {:.0} MB", f.ram - e.ram));
}

/// `HALOS_SOAK_ROUNDS` for a quick look or a very long one.
fn rounds_of() -> usize {
    std::env::var("HALOS_SOAK_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(8usize).max(2)
}

/// A long session in the audio editor: cutting, effects, voices, undo and redo, every panel,
/// zooming, playing, measuring and saving, then a new project; again and again.
#[test]
#[ignore = "takes a minute or two; needs a GPU and FFmpeg"]
fn soak_sound() {
    use crate::panels::audio_desk::{self as desk, wait};
    use crate::panels::audio_panels::PANELS;
    let mut b = Bench::new("sound");
    // Played by the clock, without the sound card.
    b.ed().audio_page.engine.silent = true;
    let voice = b.dir.join("voice.wav");
    let rate = 48000.0;
    // A minute of a made voice with pauses, and hiss under it.
    let x: Vec<[f32; 2]> = (0..rate as usize * 60)
        .map(|i| {
            let t = i as f64 / rate;
            let talk = if t % 1.7 < 1.1 { (1..16).map(|h| (t * (130.0 + 20.0 * (t * 2.0).sin()) * h as f64 * std::f64::consts::TAU).sin() / h as f64).sum::<f64>() * 0.15 } else { 0.0 };
            [talk as f32 + halos_audio::filters::noise(i as u64) * 0.004; 2]
        })
        .collect();
    halos_audio::wav::save(&voice, &x, halos_audio::wav::Bits::I16).unwrap();
    drop(x);
    let start = |b: &mut Bench| {
        b.ed().new_project(Project::new("Sound"));
        b.cam.app.workspace = Workspace::AudioEdit;
        b.ed().audio_page.engine.silent = true;
        b.frames(3);
        b.tool("sound_add", json!({ "files": [voice, sample("Music_Loop.wav")] }));
        b.tool("sound_track", json!({ "track": 1, "name": "Voice", "kind": "Voice" }));
        b.tool("sound_track", json!({ "track": 2, "name": "Music", "kind": "Music", "volume_db": -12, "quick": { "Duck": 50 } }));
        rest(b);
    };
    fn rest(b: &mut Bench) {
        let ctx = b.cam.ctx.clone();
        b.frames(2);
        wait(b.ed(), &ctx);
        b.frames(2);
    }
    b.idle(0.5);
    b.report("Halos just started");
    let mut rounds = Vec::new();
    for round in 1..=rounds_of() {
        start(&mut b);
        b.times.clear();
        b.tool("sound_voice", json!({ "track": "Voice", "fix": true }));
        for k in 0..30 {
            let at = 1.0 + (k * 7 % 50) as f64;
            b.tool("sound_edit", json!({ "action": "cut", "at": at + 0.3 }));
            b.frame(vec![]);
            b.tool("sound_effect", json!({ "on": "Music", "effect": (["Equalizer", "Reverb", "Compressor"][k % 3]) }));
            b.frame(vec![]);
            b.tool("sound_line", json!({ "track": "Music", "what": "volume", "points": [[at, -(k as f64)], [at + 1.0, 0]] }));
            b.frame(vec![Event::PointerMoved(pos2((k * 131 % 1600) as f32, (k * 77 % 960) as f32))]);
            b.tool("sound_undo", json!({}));
            b.tool("sound_undo", json!({}));
            b.frames(2);
            let page = &mut b.ed().audio_page;
            page.panel = Some(PANELS[k % PANELS.len()].0);
            page.go(at);
            b.frames(3);
        }
        let ms = b.median_ms() / yardstick();
        // Heard, measured and written out.
        let ctx = b.cam.ctx.clone();
        desk::with(b.ed(), |p| p.play());
        b.idle(0.8);
        desk::with(b.ed(), |p| p.stop());
        b.tool("sound_measure", json!({ "from": 0, "to": 20 }));
        let out = b.dir.join("out.mp3");
        b.tool("sound_save", json!({ "path": out, "from": 0, "to": 15, "overwrite": true }));
        wait(b.ed(), &ctx);
        b.report(&format!("round {round}, a frame {ms:.2}"));
        b.close();
        let h = b.report(&format!("round {round}, closed"));
        rounds.push((ms, h));
    }
    // Nothing to do: nobody asks for another frame, and nothing is worked on.
    start(&mut b);
    b.idle(1.0);
    assert!(b.ed().audio_page.engine.jobs.is_empty());
    // A frame every few seconds at most (looking after the autosave).
    let soonest = (0..20).map(|_| { b.idle(0.05); b.again }).min().unwrap();
    println!("SOAK idle: the next frame after {soonest:?}, {:?}", b.cam.ctx.repaint_causes());
    b.close();
    let avg = |r: &[(f32, Held)]| r.iter().map(|r| r.0).sum::<f32>() / r.len() as f32;
    let half = rounds.len() / 2;
    let (first, last) = (avg(&rounds[..half]), avg(&rounds[half..]));
    let (a, z) = (rounds[rounds.len() / 3].1, rounds[rounds.len() - 1].1);
    println!("SOAK RESULT sound: frame {first:.2} -> {last:.2} yardsticks, RAM {:+.0} MB, GPU {:+.0} MB, textures {:+}, threads {:+}, handles {:+} ", z.ram - a.ram, z.gpu - a.gpu, z.textures as i64 - a.textures as i64, z.threads as i64 - a.threads as i64, z.handles as i64 - a.handles as i64);
    check(soonest > Duration::from_millis(900), format!("the audio page draws while nothing happens, after {soonest:?}"));
    check(last < first * 1.3, format!("frames went from {first:.2} to {last:.2} yardsticks"));
    check(z.ram - a.ram < 25.0, format!("memory grew {:.0} MB", z.ram - a.ram));
    check(z.gpu - a.gpu < 8.0, format!("graphics memory grew {:.0} MB", z.gpu - a.gpu));
    check(z.textures <= a.textures + 2, format!("textures went from {} to {}", a.textures, z.textures));
    check(z.threads <= a.threads + 2, format!("threads went from {} to {}", a.threads, z.threads));
    check(z.handles <= a.handles + 20, format!("handles went from {} to {}", a.handles, z.handles));
    check(z.ffmpegs == 0, format!("{} FFmpegs still run", z.ffmpegs));
}
