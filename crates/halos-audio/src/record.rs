//! Records from a microphone, or what the computer plays, straight into a WAV file, and
//! says where in the edit it belongs.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::filters::{RATE, S, amp};
use crate::player::{Player, Rate, output_named};
use crate::wav::{Bits, Wav};

/// What the computer plays, as an input.
pub const COMPUTER: &str = "Computer Sound";

/// The inputs there are, the usual one first.
pub fn inputs() -> Vec<String> {
    let host = cpal::default_host();
    let first = host.default_input_device().and_then(|d| d.name().ok());
    let mut all: Vec<String> = host.input_devices().map(|d| d.filter_map(|d| d.name().ok()).collect()).unwrap_or_default();
    all.sort_by_key(|n| Some(n) != first.as_ref());
    all.push(COMPUTER.into());
    all
}

/// How to record.
#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    /// Its name; empty = the usual one.
    pub input: String,
    /// Decibels.
    pub gain: f32,
    /// One side only, into both: 0 = as it comes, 1 = one channel, 2 = left, 3 = right.
    pub channels: usize,
    /// Heard while recording.
    pub hear: bool,
    pub bits: u32,
}

impl Default for Setup {
    fn default() -> Self {
        Setup { input: String::new(), gain: 0.0, channels: 0, hear: false, bits: 24 }
    }
}

#[derive(Default)]
struct Meter {
    /// Since it was last looked at.
    peak: [f32; 2],
    over: bool,
    /// Peaks of every 1/50 second, to draw while it records.
    wave: Vec<f32>,
    /// When the first sample was in the air.
    first: Option<Instant>,
    frames: u64,
    gain: f32,
}

/// A microphone that is open: it shows its level, and records when told.
pub struct Recorder {
    /// Dropped first, so nothing more comes.
    _stream: cpal::Stream,
    meter: Arc<Mutex<Meter>>,
    on: Arc<AtomicBool>,
    writer: Option<std::thread::JoinHandle<Result<u64, String>>>,
    file: Arc<Mutex<Option<Sender<Vec<f32>>>>>,
    channels: u16,
    rate: u32,
    bits: Bits,
    pub setup: Setup,
    path: Option<PathBuf>,
}

/// What was recorded.
#[derive(Debug, Clone)]
pub struct Recorded {
    pub path: PathBuf,
    pub secs: f64,
    /// When its first sample was in the air.
    pub first: Instant,
}

impl Recorder {
    pub fn open(setup: Setup, player: Option<&Player>) -> Result<Recorder, String> {
        let host = cpal::default_host();
        let computer = setup.input == COMPUTER;
        let dev = if computer {
            output_named(player.map_or("", |p| &p.device))
        } else if setup.input.is_empty() {
            host.default_input_device()
        } else {
            host.input_devices().ok().and_then(|mut d| d.find(|d| d.name().is_ok_and(|n| n == setup.input)))
        }
        .ok_or("There is no microphone")?;
        // An input on a sound card that plays hears what it plays.
        let cfg = if computer { dev.default_output_config() } else { dev.default_input_config() }.map_err(|e| e.to_string())?;
        let sc = cfg.config();
        let channels = if setup.channels == 1 || sc.channels == 1 { 1 } else { 2 };
        let meter = Arc::new(Mutex::new(Meter { gain: amp(setup.gain), ..Default::default() }));
        let on = Arc::new(AtomicBool::new(false));
        let file = Arc::new(Mutex::new(None));
        let hear = if setup.hear && !computer { player.map(|p| p.monitor()) } else { None };
        let ear = Ear { meter: meter.clone(), on: on.clone(), file: file.clone(), inn: sc.channels as usize, out: channels as usize, pick: setup.channels, hear, rate: Rate::new(sc.sample_rate.0, RATE), room: Vec::new(), side: Vec::new(), since: (0.0, 0), per: sc.sample_rate.0 / 50 };
        let stream = match cfg.sample_format() {
            cpal::SampleFormat::F32 => build::<f32, _>(&dev, &sc, ear),
            cpal::SampleFormat::I16 => build::<i16, _>(&dev, &sc, ear),
            cpal::SampleFormat::U16 => build::<u16, _>(&dev, &sc, ear),
            cpal::SampleFormat::I32 => build::<i32, _>(&dev, &sc, ear),
            f => return Err(format!("The microphone gives {f}, which Halos can't read")),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Recorder { _stream: stream, meter, on, writer: None, file, channels, rate: sc.sample_rate.0, bits: Bits::of(setup.bits), setup, path: None })
    }

    /// Starts writing into `path`.
    pub fn start(&mut self, path: &Path) -> Result<(), String> {
        let mut wav = Wav::create(path, self.rate, self.channels, self.bits).map_err(|e| format!("can't write {}: {e}", path.display()))?;
        let (tx, rx): (Sender<Vec<f32>>, Receiver<Vec<f32>>) = channel();
        // The disk may take its time: the microphone never waits for it.
        self.writer = std::thread::Builder::new()
            .name("halos-record".into())
            .spawn(move || {
                for x in rx {
                    wav.write(&x).map_err(|e| format!("the disk is full? {e}"))?;
                }
                wav.finish().map_err(|e| e.to_string())
            })
            .ok();
        {
            let mut m = self.meter.lock().unwrap();
            m.first = None;
            m.frames = 0;
            m.wave.clear();
        }
        *self.file.lock().unwrap() = Some(tx);
        self.path = Some(path.into());
        self.on.store(true, Ordering::Release);
        Ok(())
    }

    pub fn recording(&self) -> bool {
        self.on.load(Ordering::Acquire)
    }

    /// Ends the recording. None if nothing came.
    pub fn stop(&mut self) -> Result<Option<Recorded>, String> {
        self.on.store(false, Ordering::Release);
        *self.file.lock().unwrap() = None;
        let frames = match self.writer.take() {
            Some(w) => w.join().map_err(|_| "recording stopped by itself".to_string())??,
            None => return Ok(None),
        };
        let path = self.path.take().ok_or("nothing was recorded")?;
        let first = self.meter.lock().unwrap().first;
        match first.filter(|_| frames > 0) {
            Some(first) => Ok(Some(Recorded { path, secs: frames as f64 / self.rate as f64, first })),
            None => {
                let _ = std::fs::remove_file(path);
                Ok(None)
            }
        }
    }

    /// Louder or softer, at once.
    pub fn gain(&mut self, db: f32) {
        self.setup.gain = db;
        self.meter.lock().unwrap().gain = amp(db);
    }

    /// The loudest since it was last asked, and whether it was ever too loud since.
    pub fn level(&self) -> ([f32; 2], bool) {
        let mut m = self.meter.lock().unwrap();
        (std::mem::take(&mut m.peak), std::mem::take(&mut m.over))
    }

    /// Seconds recorded, when it started and its peaks (50 a second) from `from` on.
    pub fn so_far(&self, from: usize) -> (f64, Option<Instant>, Vec<f32>) {
        let m = self.meter.lock().unwrap();
        (m.frames as f64 / self.rate as f64, m.first, m.wave.get(from..).unwrap_or(&[]).to_vec())
    }
}

struct Ear<H> {
    meter: Arc<Mutex<Meter>>,
    on: Arc<AtomicBool>,
    file: Arc<Mutex<Option<Sender<Vec<f32>>>>>,
    inn: usize,
    out: usize,
    pick: usize,
    hear: Option<H>,
    rate: Rate,
    room: Vec<f32>,
    side: Vec<S>,
    since: (f32, u32),
    per: u32,
}

impl<H: Fn(&[S])> Ear<H> {
    fn hears(&mut self, x: impl Iterator<Item = f32>, late: Duration) {
        let on = self.on.load(Ordering::Acquire);
        let Ok(mut m) = self.meter.lock() else { return };
        let mut x = x;
        self.room.clear();
        self.side.clear();
        let mut frames = 0;
        while let Some(a) = x.next() {
            let mut b = a;
            for c in 1..self.inn {
                let v = x.next().unwrap_or(0.0);
                if c == 1 {
                    b = v;
                }
            }
            let (a, b) = match self.pick {
                1 if self.inn > 1 => ((a + b) / 2.0, (a + b) / 2.0),
                2 => (a, a),
                3 => (b, b),
                _ => (a, b),
            };
            let s = [a * m.gain, b * m.gain];
            m.peak = [m.peak[0].max(s[0].abs()), m.peak[1].max(s[1].abs())];
            m.over |= s[0].abs().max(s[1].abs()) >= 0.999;
            self.room.push(s[0]);
            if self.out == 2 {
                self.room.push(s[1]);
            }
            if self.hear.is_some() {
                self.rate.push(s);
                while let Some(s) = self.rate.next() {
                    self.side.push(s);
                }
            }
            if on {
                self.since.0 = self.since.0.max(s[0].abs()).max(s[1].abs());
                self.since.1 += 1;
                if self.since.1 >= self.per {
                    m.wave.push(self.since.0);
                    self.since = (0.0, 0);
                }
            }
            frames += 1;
        }
        if on {
            if m.first.is_none() {
                m.first = Instant::now().checked_sub(late);
            }
            m.frames += frames;
            if let Ok(f) = self.file.lock()
                && let Some(f) = &*f
            {
                let _ = f.send(self.room.clone());
            }
        }
        drop(m);
        if let Some(h) = &self.hear {
            h(&self.side);
        }
    }
}

fn build<T, H>(dev: &cpal::Device, cfg: &cpal::StreamConfig, mut ear: Ear<H>) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: cpal::SizedSample,
    f32: cpal::FromSample<T>,
    H: Fn(&[S]) + Send + 'static,
{
    dev.build_input_stream(
        cfg,
        move |data: &[T], info: &cpal::InputCallbackInfo| {
            let ts = info.timestamp();
            let late = ts.callback.duration_since(&ts.capture).unwrap_or_default();
            use cpal::Sample;
            ear.hears(data.iter().map(|v| f32::from_sample(*v)), late);
        },
        |e| eprintln!("microphone: {e}"),
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records half a second of what the computer plays (nothing is sent anywhere, and the
    /// file is removed): `cargo test -p halos-audio --features output -- --ignored loopback`.
    #[test]
    #[ignore]
    fn records_the_loopback() {
        let x = crate::pcm::keep(&crate::filters::tests::tone(500.0, 0.002, 96000));
        let mut p = Player::new();
        p.listen(x, 0.0, 1.0).unwrap();
        let mut r = Recorder::open(Setup { input: COMPUTER.into(), ..Default::default() }, Some(&p)).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let f = halos_scratch::dir().join(format!("halos-loop-{}.wav", std::process::id()));
        r.start(&f).unwrap();
        std::thread::sleep(Duration::from_millis(700));
        let got = r.stop().unwrap().expect("something came");
        println!("{:.2} s, first heard at {:.3} s of the edit; inputs {:?}", got.secs, p.time_at(got.first), inputs());
        assert!((got.secs - 0.7).abs() < 0.2);
        let b = std::fs::read(&f).unwrap();
        std::fs::remove_file(f).unwrap();
        assert!(b[44..].iter().any(|v| *v != 0), "the tone is in it");
    }
}
