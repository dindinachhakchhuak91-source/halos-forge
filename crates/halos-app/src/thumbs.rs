//! Media thumbnails and hover previews, decoded off the UI thread.
//!
//! - Thumbnails are made only for cards that are drawn, at a small fixed size, by two
//!   worker threads. Only the most recently used [`MAX_TEXTURES`] stay in GPU memory;
//!   others are made again if they come back into view.
//! - The same job reads the file's real information (duration, size, frame rate).
//! - Hovering a video or animated GIF for a moment plays a silent, looping preview from
//!   one `ffmpeg` process; it stops as soon as the pointer leaves.
//!
//! All methods take `&self` (state is in `RefCell`s) so drawing code holding only
//! `&Editor` can use them. The UI is single-threaded, so this never contends.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use halos_core::{Id, MediaItem, MediaKind, Project};
use halos_media::RgbaFrame;

/// Thumbnails are made to fit inside this box (pixels).
const THUMB_W: u32 = 256;
const THUMB_H: u32 = 144;
const MAX_TEXTURES: usize = 300;
const WORKERS: usize = 2;
/// How long the pointer must rest on a card before its preview starts.
const HOVER_DELAY: Duration = Duration::from_millis(300);
const PREVIEW_MAX_FPS: f64 = 30.0;

struct Job {
    id: Id,
    path: String,
    kind: MediaKind,
    /// Read the file's information too (false if the project already has it).
    probe: bool,
}

/// What a worker learned about a file.
pub struct Info {
    pub duration_secs: Option<f64>,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_audio: bool,
}

struct Done {
    id: Id,
    frame: Option<RgbaFrame>,
    info: Option<Info>,
    /// Video, or an animated GIF: worth a hover preview.
    moving: bool,
}

enum Thumb {
    Pending,
    Ready { tex: egui::TextureHandle, used: u64 },
    /// Nothing to show (audio, unreadable file, FFmpeg missing): keep the placeholder.
    None,
}

struct Hover {
    id: Id,
    since: Instant,
    /// Touched this frame; a hover nobody touched is stopped in `end_frame`.
    seen: bool,
    stream: Option<Stream>,
}

struct Stream {
    stop: Arc<AtomicBool>,
    latest: Arc<Mutex<Option<RgbaFrame>>>,
    tex: Option<egui::TextureHandle>,
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub struct Thumbs {
    ctx: RefCell<Option<egui::Context>>,
    jobs: RefCell<Option<Sender<Job>>>,
    done: RefCell<Option<Receiver<Done>>>,
    thumbs: RefCell<HashMap<Id, Thumb>>,
    /// Media that can play on hover (videos, animated GIFs).
    moving: RefCell<HashMap<Id, bool>>,
    hover: RefCell<Option<Hover>>,
    pass: Cell<u64>,
}

impl Thumbs {
    /// Call once per frame before drawing: takes finished jobs, uploads their textures and
    /// copies newly read file information into the project.
    pub fn begin_frame(&self, ctx: &egui::Context, project: &mut Project) -> bool {
        self.pass.set(ctx.cumulative_pass_nr());
        if self.ctx.borrow().is_none() {
            *self.ctx.borrow_mut() = Some(ctx.clone());
        }
        let mut changed = false;
        let done = self.done.borrow();
        let Some(rx) = done.as_ref() else { return false };
        for d in rx.try_iter() {
            self.moving.borrow_mut().insert(d.id, d.moving);
            let thumb = match d.frame {
                Some(f) => {
                    let img = egui::ColorImage::from_rgba_unmultiplied([f.width as usize, f.height as usize], &f.data);
                    let tex = ctx.load_texture(format!("thumb-{}", d.id.0), img, egui::TextureOptions::LINEAR);
                    Thumb::Ready { tex, used: self.pass.get() }
                }
                None => Thumb::None,
            };
            self.thumbs.borrow_mut().insert(d.id, thumb);
            if let (Some(info), Some(m)) = (d.info, project.media_mut(d.id)) {
                m.duration_secs = info.duration_secs.or(m.duration_secs);
                m.width = info.width;
                m.height = info.height;
                m.fps = info.fps;
                m.has_audio = info.has_audio;
                m.probed = true;
                changed = true;
            }
        }
        changed
    }

    /// Call once per frame after drawing: frees old textures and stops a preview whose
    /// card was not hovered (or not drawn) this frame.
    pub fn end_frame(&self) {
        let stop = self.hover.borrow().as_ref().is_some_and(|h| !h.seen);
        if stop {
            *self.hover.borrow_mut() = None;
        } else if let Some(h) = self.hover.borrow_mut().as_mut() {
            h.seen = false;
        }
        let mut thumbs = self.thumbs.borrow_mut();
        let ready = thumbs.values().filter(|t| matches!(t, Thumb::Ready { .. })).count();
        if ready > MAX_TEXTURES {
            let mut by_age: Vec<(u64, Id)> =
                thumbs.iter().filter_map(|(id, t)| if let Thumb::Ready { used, .. } = t { Some((*used, *id)) } else { None }).collect();
            by_age.sort_unstable_by_key(|(u, _)| *u);
            // Drop down to 3/4 of the limit in one go, never what is on screen now.
            for (used, id) in by_age.into_iter().take(ready - MAX_TEXTURES * 3 / 4) {
                if used < self.pass.get() {
                    thumbs.remove(&id);
                }
            }
        }
    }

    /// Drops what was made from a media item's file (its file was replaced).
    pub fn forget(&self, id: Id) {
        self.thumbs.borrow_mut().remove(&id);
        self.moving.borrow_mut().remove(&id);
        if self.hover.borrow().as_ref().is_some_and(|h| h.id == id) {
            *self.hover.borrow_mut() = None;
        }
    }

    /// The thumbnail of `m`, starting its decode if needed. `None` while it is being
    /// made or when there is nothing to show.
    pub fn get(&self, m: &MediaItem) -> Option<egui::TextureHandle> {
        if m.path.is_empty() || m.kind == MediaKind::Audio && m.probed {
            return None;
        }
        let mut thumbs = self.thumbs.borrow_mut();
        match thumbs.get_mut(&m.id) {
            Some(Thumb::Ready { tex, used }) => {
                *used = self.pass.get();
                Some(tex.clone())
            }
            Some(_) => None,
            None => {
                thumbs.insert(m.id, Thumb::Pending);
                self.send(Job { id: m.id, path: m.path.clone(), kind: m.kind, probe: !m.probed });
                None
            }
        }
    }

    /// While `hovered`, returns the live preview frame of a video / animated GIF (after a
    /// short delay), otherwise `None`. Call every frame the card is drawn.
    pub fn preview(&self, m: &MediaItem, hovered: bool) -> Option<egui::TextureHandle> {
        let moving = self.moving.borrow().get(&m.id).copied().unwrap_or(false);
        if !hovered || !moving {
            return None;
        }
        let ctx = self.ctx.borrow().clone()?;
        let mut hover = self.hover.borrow_mut();
        if hover.as_ref().is_none_or(|h| h.id != m.id) {
            *hover = Some(Hover { id: m.id, since: Instant::now(), seen: true, stream: None });
        }
        let h = hover.as_mut()?;
        h.seen = true;
        if h.stream.is_none() {
            let waited = h.since.elapsed();
            if waited < HOVER_DELAY {
                ctx.request_repaint_after(HOVER_DELAY - waited);
                return None;
            }
            h.stream = Some(start_stream(&ctx, m));
        }
        let s = h.stream.as_mut()?;
        if let Some(f) = s.latest.lock().ok()?.take() {
            let img = egui::ColorImage::from_rgba_unmultiplied([f.width as usize, f.height as usize], &f.data);
            match &mut s.tex {
                Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                None => s.tex = Some(ctx.load_texture(format!("preview-{}", m.id.0), img, egui::TextureOptions::LINEAR)),
            }
        }
        s.tex.clone()
    }

    fn send(&self, job: Job) {
        let mut jobs = self.jobs.borrow_mut();
        if jobs.is_none() {
            let (tx, rx) = channel::<Job>();
            let (done_tx, done_rx) = channel::<Done>();
            let rx = Arc::new(Mutex::new(rx));
            let ctx = self.ctx.borrow().clone();
            for i in 0..WORKERS {
                let (rx, done_tx, ctx) = (rx.clone(), done_tx.clone(), ctx.clone());
                let _ = std::thread::Builder::new().name(format!("thumbs-{i}")).spawn(move || worker(rx, done_tx, ctx));
            }
            *jobs = Some(tx);
            *self.done.borrow_mut() = Some(done_rx);
        }
        if let Some(tx) = jobs.as_ref() {
            let _ = tx.send(job);
        }
    }
}

/// Runs jobs until the app (the sending side) goes away.
fn worker(rx: Arc<Mutex<Receiver<Job>>>, done: Sender<Done>, ctx: Option<egui::Context>) {
    loop {
        let job = match rx.lock() {
            Ok(r) => match r.recv() {
                Ok(j) => j,
                Err(_) => return,
            },
            Err(_) => return,
        };
        let d = run(job);
        if done.send(d).is_err() {
            return;
        }
        if let Some(c) = &ctx {
            c.request_repaint();
        }
    }
}

fn run(job: Job) -> Done {
    let is_gif = job.path.to_ascii_lowercase().ends_with(".gif");
    // Images need no ffprobe (the decoder gives their size), except GIFs, which may move.
    let probe = (job.kind != MediaKind::Image || is_gif).then(|| halos_media::probe(&job.path).ok()).flatten();
    match job.kind {
        MediaKind::Image => {
            let thumb = halos_media::decode::image_thumbnail(&job.path, THUMB_W, THUMB_H);
            let moving = is_gif && probe.as_ref().is_some_and(|p| !p.is_still && p.duration.is_some_and(|d| d > 0.05));
            let info = thumb.as_ref().map(|(_, w, h)| Info {
                duration_secs: None,
                width: *w,
                height: *h,
                fps: probe.as_ref().map(|p| p.fps).unwrap_or(0.0),
                has_audio: false,
            });
            Done { id: job.id, frame: thumb.map(|t| t.0), info: info.filter(|_| job.probe), moving }
        }
        MediaKind::Video => {
            let p = probe.unwrap_or_default();
            let (w, h) = halos_media::decode::fit_size(p.width, p.height, THUMB_W, THUMB_H);
            // A frame a little way in: first frames are often black.
            let at = p.duration.map(|d| (d * 0.1).min(2.0)).unwrap_or(0.0);
            let frame = halos_media::decode::thumbnail(&job.path, true, at, w, h);
            let info = Info { duration_secs: p.duration, width: p.width, height: p.height, fps: p.fps, has_audio: p.has_audio };
            Done { id: job.id, frame, info: (job.probe && p.has_video).then_some(info), moving: p.has_video && !p.is_still }
        }
        MediaKind::Audio => {
            let info = probe.map(|p| Info { duration_secs: p.duration, width: 0, height: 0, fps: 0.0, has_audio: true });
            Done { id: job.id, frame: None, info: info.filter(|_| job.probe), moving: false }
        }
    }
}

fn start_stream(ctx: &egui::Context, m: &MediaItem) -> Stream {
    let stop = Arc::new(AtomicBool::new(false));
    let latest = Arc::new(Mutex::new(None));
    let (w, h) = halos_media::decode::fit_size(m.width, m.height, THUMB_W, THUMB_H);
    let (path, fps) = (m.path.clone(), m.fps);
    let (stop2, latest2, ctx) = (stop.clone(), latest.clone(), ctx.clone());
    let _ = std::thread::Builder::new().name("hover-preview".into()).spawn(move || {
        let Some(mut s) = halos_media::PreviewStream::spawn(&path, w, h, fps, PREVIEW_MAX_FPS) else { return };
        // Frames arrive at playback speed; each one wakes the UI once. Dropping `s`
        // (on stop or end) kills the ffmpeg process.
        while !stop2.load(Ordering::Relaxed) {
            let Some(f) = s.next_frame() else { return };
            if let Ok(mut l) = latest2.lock() {
                *l = Some(f);
            }
            ctx.request_repaint();
        }
    });
    Stream { stop, latest, tex: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(name: &str) -> String {
        format!("{}/../../samples/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    fn job(name: &str, kind: MediaKind) -> Done {
        run(Job { id: Id::new(), path: sample(name), kind, probe: true })
    }

    #[test]
    fn video_gets_frame_info_and_moves() {
        if !halos_media::ffmpeg::available() {
            return;
        }
        let d = job("Color_Bars.mp4", MediaKind::Video);
        let f = d.frame.expect("thumbnail");
        assert!(f.width <= THUMB_W && f.height <= THUMB_H && f.width > 0);
        assert_eq!(f.data.len(), (f.width * f.height * 4) as usize);
        let info = d.info.expect("probe info");
        assert!((info.duration_secs.unwrap() - 5.0).abs() < 0.1);
        assert_eq!((info.width, info.height), (1920, 1080));
        assert!(d.moving);
    }

    #[test]
    fn image_gets_picture_and_size_but_does_not_move() {
        let d = job("Still_Frame.png", MediaKind::Image);
        let f = d.frame.expect("thumbnail");
        assert_eq!((f.width, f.height), (256, 144), "1280x720 fits the 256x144 box exactly");
        let info = d.info.expect("size");
        assert_eq!((info.width, info.height), (1280, 720));
        assert!(!d.moving);
    }

    #[test]
    fn audio_gets_duration_only() {
        if !halos_media::ffmpeg::available() {
            return;
        }
        let d = job("Music_Loop.wav", MediaKind::Audio);
        assert!(d.frame.is_none() && !d.moving);
        assert!(d.info.and_then(|i| i.duration_secs).is_some_and(|s| s > 0.0));
    }

    #[test]
    fn hover_stream_is_paced_and_small() {
        if !halos_media::ffmpeg::available() {
            return;
        }
        let mut s = halos_media::PreviewStream::spawn(&sample("Pattern_Motion.mp4"), 256, 144, 30.0, PREVIEW_MAX_FPS).expect("ffmpeg");
        let t = Instant::now();
        for _ in 0..30 {
            let f = s.next_frame().expect("frame");
            assert_eq!(f.data.len(), 256 * 144 * 4);
        }
        // 30 frames at 30 fps take about a second when paced (unpaced would be ~0.1 s).
        let secs = t.elapsed().as_secs_f64();
        assert!(secs > 0.6, "stream is paced to real time, took {secs}s");
    }

    #[test]
    fn animated_gif_moves_single_frame_gif_does_not() {
        if !halos_media::ffmpeg::available() {
            return;
        }
        let dir = halos_scratch::dir().join(format!("halos-gif-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let make = |name: &str, extra: &[&str]| {
            let out = dir.join(name);
            let ok = halos_media::ffmpeg::command("ffmpeg")
                .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=160x120:rate=10"])
                .args(extra)
                .arg(&out)
                .status()
                .is_ok_and(|s| s.success());
            assert!(ok, "ffmpeg made {name}");
            out.to_string_lossy().into_owned()
        };
        let anim = make("anim.gif", &["-t", "2"]);
        let still = make("still.gif", &["-frames:v", "1"]);
        let d = run(Job { id: Id::new(), path: anim, kind: MediaKind::Image, probe: true });
        assert!(d.frame.is_some() && d.moving, "animated GIF plays on hover");
        let d = run(Job { id: Id::new(), path: still, kind: MediaKind::Image, probe: true });
        assert!(d.frame.is_some() && !d.moving, "one-frame GIF is just a picture");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
