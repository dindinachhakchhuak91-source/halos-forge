//! Playing the mix on the sound card (`cpal`). The sound card is the clock: the app reads
//! [`Player::time`] to move the playhead, so picture and sound stay together.
//!
//! The stream is paused whenever playback stops, so an idle editor costs nothing.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::cache::{self, BLOCK_SECS};
use crate::mix;
use crate::plan::AudioPart;

struct Shared {
    parts: Mutex<Vec<AudioPart>>,
    /// Mix position in sample frames (at the device rate).
    pos: AtomicU64,
    playing: AtomicBool,
    /// Frames spent waiting for audio to be decoded since the last play or seek.
    waited: AtomicU64,
}

pub struct Player {
    stream: cpal::Stream,
    shared: Arc<Shared>,
    rate: u32,
    running: bool,
}

impl Player {
    /// Opens the default output device (the stream starts paused).
    pub fn new() -> Result<Player, String> {
        let dev = cpal::default_host().default_output_device().ok_or("no audio output device")?;
        let cfg = dev.default_output_config().map_err(|e| e.to_string())?;
        let rate = cfg.sample_rate().0;
        let shared = Arc::new(Shared { parts: Mutex::new(Vec::new()), pos: AtomicU64::new(0), playing: AtomicBool::new(false), waited: AtomicU64::new(0) });
        let sc: cpal::StreamConfig = cfg.config();
        let stream = match cfg.sample_format() {
            cpal::SampleFormat::F32 => build::<f32>(&dev, &sc, shared.clone(), rate),
            cpal::SampleFormat::I16 => build::<i16>(&dev, &sc, shared.clone(), rate),
            cpal::SampleFormat::U16 => build::<u16>(&dev, &sc, shared.clone(), rate),
            cpal::SampleFormat::I32 => build::<i32>(&dev, &sc, shared.clone(), rate),
            f => return Err(format!("unsupported sample format {f}")),
        }
        .map_err(|e| e.to_string())?;
        let _ = stream.pause();
        Ok(Player { stream, shared, rate, running: false })
    }

    /// Starts playing `parts` from mix time `at` seconds.
    pub fn play(&mut self, at: f64, parts: Vec<AudioPart>) {
        *self.shared.parts.lock().unwrap() = parts;
        self.seek(at);
        self.shared.playing.store(true, Ordering::Release);
        if !self.running {
            self.running = self.stream.play().is_ok();
        }
    }

    pub fn pause(&mut self) {
        self.shared.playing.store(false, Ordering::Release);
        if self.running {
            let _ = self.stream.pause();
            self.running = false;
        }
    }

    pub fn is_playing(&self) -> bool {
        self.running && self.shared.playing.load(Ordering::Acquire)
    }

    /// Jumps to mix time `at` seconds, asking for the audio there first.
    pub fn seek(&self, at: f64) {
        self.shared.pos.store((at.max(0.0) * self.rate as f64) as u64, Ordering::Release);
        self.shared.waited.store(0, Ordering::Release);
        let parts = self.shared.parts.lock().unwrap();
        for k in mix::needed(&parts, self.rate, at, BLOCK_SECS as f64) {
            cache::shared().request(k, true);
        }
    }

    /// Updates what is heard (after an edit), keeping the position.
    pub fn set_parts(&self, parts: &[AudioPart]) {
        let mut p = self.shared.parts.lock().unwrap();
        if p.as_slice() != parts {
            *p = parts.to_vec();
        }
    }

    /// The mix time being heard, in seconds.
    pub fn time(&self) -> f64 {
        self.shared.pos.load(Ordering::Acquire) as f64 / self.rate as f64
    }
}

fn build<T: cpal::SizedSample + cpal::FromSample<f32>>(dev: &cpal::Device, cfg: &cpal::StreamConfig, sh: Arc<Shared>, rate: u32) -> Result<cpal::Stream, cpal::BuildStreamError> {
    let ch = cfg.channels as usize;
    let mut buf: Vec<f32> = Vec::new();
    let mut want = Vec::new();
    let mut ahead = Vec::new();
    let mut calls = 0u32;
    dev.build_output_stream(
        cfg,
        move |data: &mut [T], _| {
            let frames = data.len() / ch.max(1);
            let silence = |data: &mut [T]| data.iter_mut().for_each(|s| *s = T::EQUILIBRIUM);
            if !sh.playing.load(Ordering::Acquire) {
                silence(data);
                return;
            }
            buf.clear();
            buf.resize(frames * 2, 0.0);
            want.clear();
            ahead.clear();
            let pos = sh.pos.load(Ordering::Acquire);
            let t0 = pos as f64 / rate as f64;
            // Never block the sound card: if the UI or decoder holds a lock, play silence.
            if let (Ok(parts), Ok(mut blocks)) = (sh.parts.try_lock(), cache::shared().blocks().try_lock()) {
                mix::render(&parts, &mut blocks, rate, t0, &mut buf, &mut want);
                // Every so often, ask for the next seconds ahead of time.
                calls = calls.wrapping_add(1);
                if calls.is_multiple_of(8) {
                    ahead.extend(mix::needed(&parts, rate, t0, BLOCK_SECS as f64 * 1.5).into_iter().filter(|k| !blocks.contains(k)));
                }
            }
            for k in want.drain(..) {
                // Up to half a second, wait (the clock stops, so the picture waits too)
                // for the audio at the playhead to be decoded.
                if sh.waited.load(Ordering::Acquire) < rate as u64 / 2 {
                    sh.waited.fetch_add(frames as u64, Ordering::AcqRel);
                    cache::shared().request(k, true);
                    silence(data);
                    return;
                }
                cache::shared().request(k, true);
            }
            for k in ahead.drain(..) {
                cache::shared().request(k, false);
            }
            // Only move on if nobody seeked meanwhile.
            let _ = sh.pos.compare_exchange(pos, pos + frames as u64, Ordering::AcqRel, Ordering::Acquire);
            for (f, out) in data.chunks_mut(ch.max(1)).enumerate() {
                let (l, r) = (buf[f * 2].clamp(-1.0, 1.0), buf[f * 2 + 1].clamp(-1.0, 1.0));
                for (c, s) in out.iter_mut().enumerate() {
                    *s = T::from_sample(match (ch, c) {
                        (1, _) => (l + r) * 0.5,
                        (_, 0) => l,
                        (_, 1) => r,
                        _ => 0.0,
                    });
                }
            }
        },
        |e| eprintln!("audio output: {e}"),
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opens the real sound card and plays silence for a moment: the clock must move
    /// with real time. Ignored by default (needs an audio device): `cargo test -p
    /// halos-audio --features output -- --ignored`.
    #[test]
    #[ignore]
    fn sound_card_clock_follows_real_time() {
        let mut p = Player::new().expect("an audio output device");
        p.play(10.0, Vec::new());
        let t0 = std::time::Instant::now();
        std::thread::sleep(std::time::Duration::from_millis(600));
        let heard = p.time() - 10.0;
        let real = t0.elapsed().as_secs_f64();
        p.pause();
        assert!(!p.is_playing());
        assert!((heard - real).abs() < 0.15, "sound clock {heard:.3} s vs real {real:.3} s");
        // Paused: the clock stands still.
        let t = p.time();
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(p.time(), t);
    }
}
