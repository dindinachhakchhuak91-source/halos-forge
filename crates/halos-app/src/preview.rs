//! Real pictures for the Sequence monitor: video frames and stills, decoded on one
//! background thread and shown as textures.
//!
//! - Only the newest frame wanted for each clip is decoded; older requests are dropped.
//! - Until it arrives the clip keeps showing its previous frame (no flashing).
//! - Frames are decoded near the size they're shown at (a few fixed widths, never above
//!   the file's own size), and textures of clips no longer drawn are freed.
//! - Across a cut nothing blinks: a clip that carries on from the one before keeps its
//!   picture ([`Start`]), and another's first picture is made ahead ([`Frames::prepare`]).
//! - When nothing new is asked for, its FFmpeg processes close after [`CLOSE_AFTER`] and the
//!   decoded frames go after [`CLEAR_AFTER`]. The thread ends with the project.
//!
//! Methods take `&self` so drawing code holding `&Editor` can use them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use halos_core::Id;
use halos_media::smooth::{self, Smoother};
use halos_media::{Decoder, RgbaFrame, SharedCache};

/// Decoded-frame cache for the preview (scrubbing back and forth reuses it).
const CACHE_BYTES: usize = 64 << 20;
/// How long a video stays open, and a picture at its full size, after its last use.
const CLOSE_AFTER: Duration = Duration::from_secs(8);
/// Videos kept open longer than a second, for playing on or scrubbing back into them.
const KEEP_OPEN: usize = 3;
/// How much longer the decoded frames are kept for scrubbing back.
const CLEAR_AFTER: Duration = Duration::from_secs(60);
/// Widths frames are decoded at; the smallest one at least as wide as shown is used.
const WIDTHS: [u32; 8] = [320, 480, 640, 960, 1280, 1920, 2560, 3840];

/// One picture to decode.
#[derive(Clone, PartialEq, Eq)]
pub struct Want {
    pub path: String,
    /// Sequence frame rate (num, den) that `index` counts in; `None` for a still image.
    pub rate: Option<(i64, i64)>,
    pub index: i64,
    /// Smooth slow motion: how to make the picture between this frame and the next, and
    /// how far it is to it (of [`smooth::PARTS`]).
    pub between: Option<(smooth::Method, u16)>,
    pub w: u32,
    pub h: u32,
}

impl Want {
    /// Decode size for a picture of `native` pixels shown `shown_w` physical pixels wide.
    pub fn size(native: [u32; 2], shown_w: f32) -> (u32, u32) {
        let [nw, nh] = native;
        if nw == 0 || nh == 0 {
            return (0, 0);
        }
        let w = WIDTHS.iter().copied().find(|&w| w as f32 >= shown_w).unwrap_or(WIDTHS[WIDTHS.len() - 1]).min(nw);
        let h = ((w as f64 * nh as f64 / nw as f64).round() as u32).max(2);
        (w, h)
    }
}

/// What a clip seen for the first time begins with.
#[derive(Default)]
pub struct Start {
    /// Clips of one split video share this, and with it the FFmpeg that reads on.
    pub stream: u128,
    /// Pictures to show until its own is there, the best first.
    pub from: Vec<Id>,
}

struct Slot {
    stream: u128,
    /// What the texture shows.
    have: Option<Want>,
    /// Last request sent to the worker.
    asked: Option<Want>,
    tex: Option<egui::TextureHandle>,
    /// `tex` is another clip's: not to be written to.
    lent: bool,
    /// Its own first picture, shown instead of the lent one from the next pass: a new
    /// texture reaches the GPU only at the end of this one.
    fresh: Option<egui::TextureHandle>,
    used: u64,
}

#[derive(Default)]
struct Queue {
    /// With the stream each is read from.
    todo: HashMap<Id, (u128, Want)>,
    /// Clips whose first picture is being made ahead, and nothing newer was asked for.
    ahead: std::collections::HashSet<Id>,
    done: Vec<(Id, Want, Option<Arc<RgbaFrame>>)>,
    /// The project was closed: the thread ends.
    closed: bool,
}

struct Shared {
    decoder: Decoder,
    queue: Mutex<Queue>,
    wake: Condvar,
}

#[derive(Default)]
pub struct Frames {
    shared: RefCell<Option<Arc<Shared>>>,
    slots: RefCell<HashMap<Id, Slot>>,
    pass: std::cell::Cell<u64>,
    /// Pictures arrived this pass (they reach the GPU at its end).
    uploaded: std::cell::Cell<bool>,
    /// White fading out from the center: radial gradient fills.
    radial: RefCell<Option<egui::TextureHandle>>,
    /// 2×2 gray checker, repeated behind the picture to show transparency.
    checker: RefCell<Option<egui::TextureHandle>>,
}

impl Drop for Frames {
    fn drop(&mut self) {
        if let Some(s) = self.shared.get_mut() {
            if let Ok(mut q) = s.queue.lock() {
                q.closed = true;
                q.todo.clear();
            }
            s.wake.notify_one();
        }
    }
}

impl Frames {
    /// Call once per frame before drawing: uploads finished frames and frees textures of
    /// clips that weren't drawn last frame.
    pub fn begin_frame(&self, ctx: &egui::Context) {
        let pass = ctx.cumulative_pass_nr();
        self.pass.set(pass);
        self.uploaded.set(false);
        let mut slots = self.slots.borrow_mut();
        slots.retain(|_, s| s.used + 1 >= pass);
        let mut shown = false;
        for s in slots.values_mut() {
            if let Some(t) = s.fresh.take() {
                (s.tex, s.lent, shown) = (Some(t), false, true);
            }
        }
        self.uploaded.set(shown);
        let Some(shared) = self.shared.borrow().clone() else { return };
        let done = std::mem::take(&mut shared.queue.lock().unwrap().done);
        self.uploaded.set(shown || !done.is_empty());
        for (id, want, frame) in done {
            let Some(slot) = slots.get_mut(&id) else { continue };
            match frame {
                Some(f) => {
                    let img = egui::ColorImage::from_rgba_unmultiplied([f.width as usize, f.height as usize], &f.data);
                    match (&mut slot.fresh, &mut slot.tex) {
                        (Some(t), _) => t.set(img, egui::TextureOptions::LINEAR),
                        (None, Some(t)) if !slot.lent => t.set(img, egui::TextureOptions::LINEAR),
                        (fresh, tex) => {
                            let t = ctx.load_texture(format!("frame-{}", id.0), img, egui::TextureOptions::LINEAR);
                            if tex.is_some() {
                                *fresh = Some(t);
                                ctx.request_repaint();
                            } else {
                                *tex = Some(t);
                            }
                        }
                    }
                }
                // Unreadable (or FFmpeg missing): fall back to the placeholder.
                None => (slot.tex, slot.fresh, slot.lent) = (None, None, false),
            }
            slot.have = Some(want);
        }
    }

    /// True when every clip drawn this frame shows the frame it asked for (nothing is
    /// still decoding).
    pub fn settled(&self) -> bool {
        let pass = self.pass.get();
        self.slots.borrow().values().filter(|s| s.used == pass).all(|s| s.fresh.is_none() && (s.asked.is_none() || s.have == s.asked))
    }

    /// Did new pictures arrive this pass?
    pub fn uploaded(&self) -> bool {
        self.uploaded.get()
    }

    /// The pictures drawn this pass, for [`Frames::keep`].
    pub fn used(&self) -> Vec<Id> {
        let pass = self.pass.get();
        self.slots.borrow().iter().filter(|(_, s)| s.used == pass).map(|(id, _)| *id).collect()
    }

    /// Counts pictures as drawn this pass (a finished frame made of them was reused).
    pub fn keep(&self, ids: &[Id]) {
        let mut slots = self.slots.borrow_mut();
        for id in ids {
            if let Some(s) = slots.get_mut(id) {
                s.used = self.pass.get();
            }
        }
    }

    /// The texture to draw for `clip`, asking for `want` if it isn't what's shown. `start`
    /// is asked for while the clip has no picture yet.
    pub fn get(&self, ctx: &egui::Context, clip: Id, want: Want, start: impl FnOnce() -> Start) -> Option<egui::TextureId> {
        let mut slots = self.slots.borrow_mut();
        if slots.get(&clip).is_none_or(|s| s.tex.is_none()) {
            let s = start();
            let lender = s.from.iter().filter_map(|id| slots.get(id)).find(|o| o.tex.is_some());
            let (have, tex) = lender.map_or((None, None), |o| (o.have.clone().filter(|_| o.fresh.is_none() && !o.lent), o.tex.clone()));
            let slot = slots.entry(clip).or_insert(Slot { stream: s.stream, asked: have.clone(), have, tex: None, lent: false, fresh: None, used: 0 });
            // (One made ahead but not there in time holds the last picture too.)
            (slot.lent, slot.tex) = (tex.is_some(), tex);
        }
        let slot = slots.get_mut(&clip).expect("just added");
        slot.used = self.pass.get();
        if slot.have.as_ref() != Some(&want) && slot.asked.as_ref() != Some(&want) {
            slot.asked = Some(want.clone());
            let shared = self.shared(ctx);
            let mut q = shared.queue.lock().unwrap();
            q.ahead.remove(&clip);
            q.todo.insert(clip, (slot.stream, want));
            drop(q);
            shared.wake.notify_one();
        }
        slot.tex.as_ref().map(|t| t.id())
    }

    /// Makes a clip's first picture before it is reached, on a thread of its own: opening a
    /// file and finding the place can take longer than a frame. Call it every pass until then.
    pub fn prepare(&self, ctx: &egui::Context, clip: Id, want: Want, stream: u128) {
        let mut slots = self.slots.borrow_mut();
        if let Some(s) = slots.get_mut(&clip) {
            s.used = self.pass.get();
            return;
        }
        slots.insert(clip, Slot { stream, have: None, asked: Some(want.clone()), tex: None, lent: false, fresh: None, used: self.pass.get() });
        let shared = self.shared(ctx);
        shared.queue.lock().unwrap().ahead.insert(clip);
        let run = move || {
            let d = &shared.decoder;
            match want.rate {
                Some(rate) => {
                    // Smooth slow motion looks at the frames on both sides too.
                    let around = if want.between.is_some() { -1..=1 } else { 0..=0 };
                    for i in around.map(|i| want.index + i).filter(|i| *i >= 0) {
                        d.stream_frame(stream, &want.path, rate, i, want.w, want.h);
                    }
                }
                None => drop(d.still(&want.path, want.w, want.h)),
            }
            // The worker finds it in the cache.
            let mut q = shared.queue.lock().unwrap();
            if q.ahead.remove(&clip) {
                q.todo.insert(clip, (stream, want));
                shared.wake.notify_one();
            }
        };
        std::thread::Builder::new().name("halos-ahead".into()).spawn(run).ok();
    }

    /// A small texture, opaque white at the center fading to clear at the edge circle.
    /// Drawn tinted over a solid color it makes a radial gradient.
    pub fn radial(&self, ctx: &egui::Context) -> egui::TextureId {
        self.radial
            .borrow_mut()
            .get_or_insert_with(|| {
                const N: usize = 128;
                let mut px = Vec::with_capacity(N * N * 4);
                for y in 0..N {
                    for x in 0..N {
                        let (dx, dy) = ((x as f32 + 0.5) / N as f32 - 0.5, (y as f32 + 0.5) / N as f32 - 0.5);
                        let t = ((dx * dx + dy * dy).sqrt() * 2.0).min(1.0);
                        let a = ((1.0 - t) * 255.0).round() as u8;
                        px.extend_from_slice(&[a, a, a, a]);
                    }
                }
                let img = egui::ColorImage::from_rgba_premultiplied([N, N], &px);
                ctx.load_texture("radial-fill", img, egui::TextureOptions::LINEAR)
            })
            .id()
    }

    /// The transparency checker (tiles: draw it with texture coordinates beyond 1).
    pub fn checker(&self, ctx: &egui::Context) -> egui::TextureId {
        self.checker
            .borrow_mut()
            .get_or_insert_with(|| {
                let (a, b) = ([44u8, 44, 48, 255], [30u8, 30, 34, 255]);
                let px: Vec<u8> = [a, b, b, a].concat();
                ctx.load_texture("checker", egui::ColorImage::from_rgba_unmultiplied([2, 2], &px), egui::TextureOptions::NEAREST_REPEAT)
            })
            .id()
    }

    fn shared(&self, ctx: &egui::Context) -> Arc<Shared> {
        self.shared
            .borrow_mut()
            .get_or_insert_with(|| {
                let shared = Arc::new(Shared { decoder: Decoder::new(&SharedCache::new(CACHE_BYTES)), queue: Mutex::new(Queue::default()), wake: Condvar::new() });
                let s = shared.clone();
                let ctx = ctx.clone();
                std::thread::Builder::new()
                    .name("halos-preview".into())
                    .spawn(move || worker(&s, &ctx))
                    .expect("spawn preview thread");
                shared
            })
            .clone()
    }
}

fn worker(shared: &Shared, ctx: &egui::Context) {
    let decoder = &shared.decoder;
    let mut smoother = Smoother::default();
    loop {
        let jobs: Vec<(Id, (u128, Want))> = {
            // Nothing to do: let go of more the longer it lasts, then sleep until asked.
            let mut waits = [CLOSE_AFTER, CLEAR_AFTER].into_iter();
            let mut wait = waits.next();
            let mut q = shared.queue.lock().unwrap();
            loop {
                if q.closed {
                    return;
                }
                if !q.todo.is_empty() {
                    break;
                }
                let Some(t) = wait else {
                    q = shared.wake.wait(q).unwrap();
                    continue;
                };
                let (guard, timeout) = shared.wake.wait_timeout(q, t).unwrap();
                q = guard;
                if timeout.timed_out() && q.todo.is_empty() {
                    drop(q);
                    smoother.clear();
                    wait = waits.next();
                    if wait.is_some() { decoder.close_unused(Duration::ZERO) } else { decoder.clear() }
                    q = shared.queue.lock().unwrap();
                }
            }
            q.todo.drain().collect()
        };
        for (id, (stream, want)) in jobs {
            if shared.queue.lock().unwrap().closed {
                return;
            }
            let frame = match want.rate {
                Some(rate) if let Some((how, part)) = want.between => smoother.frame(decoder, stream, &want.path, rate, want.index, part, want.w, want.h, how),
                Some(rate) => decoder.stream_frame(stream, &want.path, rate, want.index, want.w, want.h),
                None => decoder.still(&want.path, want.w, want.h),
            };
            shared.queue.lock().unwrap().done.push((id, want, frame));
            ctx.request_repaint();
        }
        // Clips passed a while ago, during playback.
        decoder.close_unused(CLOSE_AFTER);
        decoder.close_beyond(KEEP_OPEN, Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_size_follows_display_but_not_past_the_file() {
        assert_eq!(Want::size([1920, 1080], 700.0), (960, 540));
        assert_eq!(Want::size([1920, 1080], 5000.0), (1920, 1080));
        assert_eq!(Want::size([400, 300], 1000.0), (400, 300));
        assert_eq!(Want::size([0, 0], 100.0), (0, 0));
    }

    /// Plays over a split, a jump within the file and a transition, as fast as on screen, and
    /// looks at what each clip shows.
    #[test]
    fn nothing_blinks_at_cuts_and_in_transitions() {
        use halos_core::{Clip, ClipSource, MediaItem, MediaKind, Project, Transition, ops};
        if !halos_media::ffmpeg::available() {
            return;
        }
        let mut item = MediaItem::new("bars", format!("{}/../../samples/Color_Bars.mp4", env!("CARGO_MANIFEST_DIR")), MediaKind::Video, "");
        (item.width, item.height, item.duration_secs, item.fps) = (1920, 1080, Some(5.0), 30.0);
        let mut ed = crate::app::Editor::new(Project::new("T"));
        // Split at 20 (the same footage goes on), a jump at 50, one with a transition at 90.
        let clips: Vec<Clip> = [(0, 20, 0), (20, 30, 20), (50, 40, 100), (90, 40, 10)].map(|(s, d, from)| Clip { source_in: from, ..Clip::new("c", ClipSource::Media(item.id), s, d) }).to_vec();
        let ids: Vec<Id> = clips.iter().map(|c| c.id).collect();
        ed.project.media.push(item);
        let seq = &mut ed.project.sequences[0];
        seq.tracks.iter_mut().rfind(|t| t.kind == halos_core::TrackKind::Video).unwrap().clips = clips;
        let tr = Transition { kind: "push".into(), duration: 16, params: vec![], pace: Default::default() };
        let e = ops::set_transition(seq, ids[3], true, Some(tr)).unwrap();
        assert!(ed.edit(e));
        let ctx = egui::Context::default();
        let draw = |ed: &crate::app::Editor| {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 360.0));
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                ed.frames.begin_frame(ui.ctx());
                crate::panels::canvas::paint_frame(ui.painter(), screen, ed);
            });
            out.textures_delta.clear();
        };
        // The first picture of all has to be waited for.
        for _ in 0..400 {
            draw(&ed);
            if ed.frames.settled() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(ed.frames.settled());
        ed.playing = true;
        let (mut blank, mut late) = (Vec::new(), Vec::new());
        for at in 0..125 {
            ed.playhead = at as f64;
            draw(&ed);
            let slots = ed.frames.slots.borrow();
            for c in crate::compositor::shown(ed.seq(), at).iter().flat_map(|s| match s {
                halos_core::Shown::Clip(c) => vec![*c],
                halos_core::Shown::Transition { from, to, .. } => from.iter().chain(to).copied().collect(),
            }) {
                let s = &slots[&c.id];
                if s.tex.is_none() {
                    blank.push(at);
                }
                // What it shows keeps up, however busy the computer is.
                let behind = match (&s.have, &s.asked) {
                    (Some(h), Some(a)) => a.index - h.index,
                    _ => 0,
                };
                if behind > 45 {
                    late.push((at, behind));
                }
            }
            drop(slots);
            std::thread::sleep(Duration::from_millis(33));
        }
        assert!(blank.is_empty(), "nothing to show at {blank:?}");
        assert!(late.is_empty(), "(frame, frames behind): {late:?}");
    }
}
