//! Real pictures for the Sequence monitor: video frames and stills, decoded on one
//! background thread and shown as textures.
//!
//! - Only the newest frame wanted for each clip is decoded; older requests are dropped.
//! - Until it arrives the clip keeps showing its previous frame (no flashing).
//! - Frames are decoded near the size they're shown at (a few fixed widths, never above
//!   the file's own size), and textures of clips no longer drawn are freed.
//! - When nothing new is asked for, its FFmpeg processes close after [`CLOSE_AFTER`] and the
//!   decoded frames go after [`CLEAR_AFTER`]. The thread ends with the project.
//!
//! Methods take `&self` so drawing code holding `&Editor` can use them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use halos_core::Id;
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

struct Slot {
    /// What the texture shows.
    have: Option<Want>,
    /// Last request sent to the worker.
    asked: Option<Want>,
    tex: Option<egui::TextureHandle>,
    used: u64,
}

#[derive(Default)]
struct Queue {
    todo: HashMap<Id, Want>,
    done: Vec<(Id, Want, Option<Arc<RgbaFrame>>)>,
    /// The project was closed: the thread ends.
    closed: bool,
}

struct Shared {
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
        let Some(shared) = self.shared.borrow().clone() else { return };
        let done = std::mem::take(&mut shared.queue.lock().unwrap().done);
        self.uploaded.set(!done.is_empty());
        for (id, want, frame) in done {
            let Some(slot) = slots.get_mut(&id) else { continue };
            match frame {
                Some(f) => {
                    let img = egui::ColorImage::from_rgba_unmultiplied([f.width as usize, f.height as usize], &f.data);
                    match &mut slot.tex {
                        Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                        None => slot.tex = Some(ctx.load_texture(format!("frame-{}", id.0), img, egui::TextureOptions::LINEAR)),
                    }
                }
                // Unreadable (or FFmpeg missing): fall back to the placeholder.
                None => slot.tex = None,
            }
            slot.have = Some(want);
        }
    }

    /// True when every clip drawn this frame shows the frame it asked for (nothing is
    /// still decoding).
    pub fn settled(&self) -> bool {
        let pass = self.pass.get();
        self.slots.borrow().values().filter(|s| s.used == pass).all(|s| s.asked.is_none() || s.have == s.asked)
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

    /// The texture to draw for `clip`, asking for `want` if it isn't what's shown.
    pub fn get(&self, ctx: &egui::Context, clip: Id, want: Want) -> Option<egui::TextureId> {
        let mut slots = self.slots.borrow_mut();
        let slot = slots.entry(clip).or_insert(Slot { have: None, asked: None, tex: None, used: 0 });
        slot.used = self.pass.get();
        if slot.have.as_ref() != Some(&want) && slot.asked.as_ref() != Some(&want) {
            slot.asked = Some(want.clone());
            let shared = self.shared(ctx);
            shared.queue.lock().unwrap().todo.insert(clip, want);
            shared.wake.notify_one();
        }
        slot.tex.as_ref().map(|t| t.id())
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
                let shared = Arc::new(Shared { queue: Mutex::new(Queue::default()), wake: Condvar::new() });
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
    let decoder = Decoder::new(&SharedCache::new(CACHE_BYTES));
    loop {
        let jobs: Vec<(Id, Want)> = {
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
                    wait = waits.next();
                    if wait.is_some() { decoder.close_unused(Duration::ZERO) } else { decoder.clear() }
                    q = shared.queue.lock().unwrap();
                }
            }
            q.todo.drain().collect()
        };
        for (id, want) in jobs {
            if shared.queue.lock().unwrap().closed {
                return;
            }
            let frame = match want.rate {
                Some(rate) => decoder.video_frame(&want.path, rate, want.index, want.w, want.h),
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
}
