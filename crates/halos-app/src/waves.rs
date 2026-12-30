//! Sound waveforms (peak levels) for audio clips, read off the UI thread.
//!
//! - A media file's peaks are read once, by one worker thread, when a clip of it is
//!   first drawn, and kept for every clip of that file.
//! - Only the most recently drawn [`MAX_WAVES`] files are kept (an hour of sound is
//!   about 1.4 MB of peaks).
//!
//! Like `Thumbs`, all methods take `&self` so drawing code holding `&Editor` can use it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use halos_core::{Clip, FrameRate, Id, MediaItem};

/// Peaks per second of sound.
pub const PER_SEC: u32 = 100;
const MAX_WAVES: usize = 64;

/// A file's peak levels (0..1), [`PER_SEC`] a second from its start.
pub type Peaks = Arc<Vec<f32>>;

enum Wave {
    Pending,
    Ready { peaks: Peaks, used: u64 },
    /// No sound in it, or it couldn't be read.
    None,
}

#[derive(Default)]
pub struct Waves {
    ctx: RefCell<Option<egui::Context>>,
    jobs: RefCell<Option<Sender<(Id, String)>>>,
    done: RefCell<Option<Receiver<(Id, Option<Vec<f32>>)>>>,
    waves: RefCell<HashMap<Id, Wave>>,
    pass: Cell<u64>,
}

impl Waves {
    /// Call once per frame before drawing: takes finished waveforms.
    pub fn begin_frame(&self, ctx: &egui::Context) {
        self.pass.set(ctx.cumulative_pass_nr());
        if self.ctx.borrow().is_none() {
            *self.ctx.borrow_mut() = Some(ctx.clone());
        }
        let done = self.done.borrow();
        let Some(rx) = done.as_ref() else { return };
        let mut waves = self.waves.borrow_mut();
        for (id, peaks) in rx.try_iter() {
            let w = match peaks {
                Some(p) => Wave::Ready { peaks: Arc::new(p), used: self.pass.get() },
                None => Wave::None,
            };
            waves.insert(id, w);
        }
        let ready = waves.values().filter(|w| matches!(w, Wave::Ready { .. })).count();
        if ready > MAX_WAVES {
            let mut by_age: Vec<(u64, Id)> =
                waves.iter().filter_map(|(id, w)| if let Wave::Ready { used, .. } = w { Some((*used, *id)) } else { None }).collect();
            by_age.sort_unstable_by_key(|(u, _)| *u);
            for (_, id) in by_age.into_iter().take(ready - MAX_WAVES) {
                waves.remove(&id);
            }
        }
    }

    /// Drops a media item's waveform (its file was replaced).
    pub fn forget(&self, id: Id) {
        self.waves.borrow_mut().remove(&id);
    }

    /// The peaks of `m`, starting to read them if needed. `None` while they are read or
    /// when the file has no sound.
    pub fn get(&self, m: &MediaItem) -> Option<Peaks> {
        if m.path.is_empty() {
            return None;
        }
        let mut waves = self.waves.borrow_mut();
        match waves.get_mut(&m.id) {
            Some(Wave::Ready { peaks, used }) => {
                *used = self.pass.get();
                Some(peaks.clone())
            }
            Some(_) => None,
            None => {
                waves.insert(m.id, Wave::Pending);
                self.send(m.id, m.path.clone());
                None
            }
        }
    }

    fn send(&self, id: Id, path: String) {
        let mut jobs = self.jobs.borrow_mut();
        if jobs.is_none() {
            let (tx, rx) = channel::<(Id, String)>();
            let (done_tx, done_rx) = channel();
            let ctx = self.ctx.borrow().clone();
            std::thread::Builder::new()
                .name("halos-waves".into())
                .spawn(move || {
                    for (id, path) in rx {
                        let peaks = halos_media::decode::waveform(&path, PER_SEC);
                        if done_tx.send((id, peaks)).is_err() {
                            return;
                        }
                        if let Some(c) = &ctx {
                            c.request_repaint();
                        }
                    }
                })
                .ok();
            *jobs = Some(tx);
            *self.done.borrow_mut() = Some(done_rx);
        }
        if let Some(tx) = jobs.as_ref() {
            let _ = tx.send((id, path));
        }
    }
}

/// The loudest peak heard in timeline frames `[t0, t1)` of `c` (its speed and reverse
/// taken into account), 0..1.
pub fn peak_between(peaks: &[f32], c: &Clip, rate: FrameRate, t0: f64, t1: f64) -> f32 {
    let (a, b) = (c.source_time(t0), c.source_time(t1));
    let (a, b) = (a.min(b), a.max(b));
    let per_frame = PER_SEC as f64 / rate.as_f64();
    let i0 = (a * per_frame).floor().max(0.0) as usize;
    let i1 = ((b * per_frame).ceil() as usize).max(i0 + 1).min(peaks.len());
    peaks.get(i0..i1).map_or(0.0, |s| s.iter().fold(0.0f32, |m, p| m.max(*p)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use halos_core::ClipSource;

    #[test]
    fn a_clip_hears_the_peaks_of_its_part_of_the_sound() {
        let rate = FrameRate::animation(10);
        // One second of quiet, then one loud second.
        let peaks: Vec<f32> = (0..200).map(|i| if i < 100 { 0.1 } else { 0.9 }).collect();
        let mut c = Clip::new("s", ClipSource::Media(Id::new()), 0, 20);
        assert_eq!(peak_between(&peaks, &c, rate, 0.0, 5.0), 0.1);
        assert_eq!(peak_between(&peaks, &c, rate, 12.0, 13.0), 0.9);
        // Trimmed to start one second in: loud from its first frame.
        c.source_in = 10;
        assert_eq!(peak_between(&peaks, &c, rate, 0.0, 1.0), 0.9);
        // Past the end of the sound: silence.
        assert_eq!(peak_between(&peaks, &c, rate, 15.0, 16.0), 0.0);
    }
}
