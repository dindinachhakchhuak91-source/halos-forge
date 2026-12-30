//! Plays the sound editor. A thread of its own works the mix out a tenth of a second ahead
//! ([`crate::studio`]) and the sound card takes it from there, so a slider is heard almost
//! at once and a busy moment isn't heard at all. When nothing plays, the thread sleeps and
//! the sound card is let go.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use halos_core::sound::SoundEdit;

use crate::derive::{Media, Missing, Wait};
use crate::filters::{RATE, S, SR};
use crate::pcm::Pcm;
use crate::studio::{BLOCK, Studio};

/// Samples worked out ahead.
const AHEAD: usize = 5760;

/// What the player should do next.
#[derive(Default)]
struct Ask {
    edit: Option<(Arc<SoundEdit>, Media)>,
    seek: Option<i64>,
    /// Another sound instead of the edit: from which second.
    listen: Option<Option<(Arc<Pcm>, f64, f32)>>,
    alone: Option<Option<halos_core::Id>>,
    again: Option<Option<(i64, i64)>>,
    beat: Option<Option<(f32, i64)>>,
    on: Option<bool>,
    /// Something it waited for is there.
    look: bool,
    quit: bool,
}

/// What is ready for the sound card.
#[derive(Default)]
struct Ready {
    /// Samples, and where in the edit each block of them is from.
    out: VecDeque<S>,
    from: VecDeque<(i64, usize)>,
}

#[derive(Clone, Default)]
pub struct Moment {
    pub pos: i64,
    /// Each track, each shared effect, the mix.
    pub peaks: Vec<[f32; 2]>,
    /// Loudness of the last 0.4 and 3 seconds of the mix, in LUFS.
    pub now: f32,
    pub short: f32,
}

struct Shared {
    ask: Mutex<Ask>,
    ready: Mutex<Ready>,
    wake: Condvar,
    playing: AtomicBool,
    /// The sample being heard.
    pos: AtomicI64,
    /// When that was said, and how late the sound card is, in samples.
    said: Mutex<(Instant, i64)>,
    late: AtomicU32,
    /// It came to the end by itself.
    ended: AtomicBool,
    dry: AtomicU32,
    moments: Mutex<VecDeque<Moment>>,
    /// The last of the mix, for the pictures of it.
    tap: Mutex<VecDeque<S>>,
    missing: Mutex<Missing>,
    /// What the microphone hears, to be heard at once.
    pub monitor: Mutex<VecDeque<S>>,
}

pub struct Player {
    sh: Arc<Shared>,
    stream: Option<cpal::Stream>,
    /// The name of the sound card in use (empty = the usual one).
    pub device: String,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// The sound cards there are.
pub fn outputs() -> Vec<String> {
    cpal::default_host().output_devices().map(|d| d.filter_map(|d| d.name().ok()).collect()).unwrap_or_default()
}

pub(crate) fn output_named(name: &str) -> Option<cpal::Device> {
    let host = cpal::default_host();
    if !name.is_empty()
        && let Some(d) = host.output_devices().ok()?.find(|d| d.name().is_ok_and(|n| n == name))
    {
        return Some(d);
    }
    host.default_output_device()
}

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

impl Player {
    pub fn new() -> Player {
        let sh = Arc::new(Shared {
            ask: Mutex::default(),
            ready: Mutex::default(),
            wake: Condvar::new(),
            playing: AtomicBool::new(false),
            pos: AtomicI64::new(0),
            said: Mutex::new((Instant::now(), 0)),
            late: AtomicU32::new(0),
            ended: AtomicBool::new(false),
            dry: AtomicU32::new(0),
            moments: Mutex::default(),
            tap: Mutex::default(),
            missing: Mutex::default(),
            monitor: Mutex::default(),
        });
        let s = sh.clone();
        let thread = std::thread::Builder::new().name("halos-sound".into()).spawn(move || work(&s)).ok();
        Player { sh, stream: None, device: String::new(), thread }
    }

    fn ask(&self, f: impl FnOnce(&mut Ask)) {
        f(&mut self.sh.ask.lock().unwrap());
        self.sh.wake.notify_all();
    }

    /// The edit to play. Only what changed is worked out again, also while it plays.
    pub fn set(&self, edit: Arc<SoundEdit>, files: Media) {
        self.ask(|a| a.edit = Some((edit, files)));
    }

    /// Something that wasn't ready may be now.
    pub fn look_again(&self) {
        if self.sh.missing.lock().unwrap().later {
            self.ask(|a| a.look = true);
        }
    }

    pub fn missing(&self) -> Missing {
        self.sh.missing.lock().unwrap().clone()
    }

    /// Plays from second `at` on.
    pub fn play(&mut self, at: f64) -> Result<(), String> {
        self.go_on(false);
        self.start(at.max(0.0), None)
    }

    /// Plays to record along: from `at`, which may be before the start (to count in), and
    /// on past the end until it is stopped.
    pub fn roll(&mut self, at: f64) -> Result<(), String> {
        self.go_on(true);
        self.start(at, None)
    }

    fn go_on(&self, on: bool) {
        self.ask(|a| a.on = Some(on));
    }

    /// Plays another sound for a moment, `gain` loud.
    pub fn listen(&mut self, sound: Arc<Pcm>, from: f64, gain: f32) -> Result<(), String> {
        self.start(from.max(0.0), Some((sound, from, gain)))
    }

    fn start(&mut self, at: f64, other: Option<(Arc<Pcm>, f64, f32)>) -> Result<(), String> {
        let pos = (at * RATE as f64).round() as i64;
        self.sh.ended.store(false, Ordering::Release);
        self.ask(|a| {
            a.seek = Some(pos);
            a.listen = Some(other);
        });
        {
            let mut r = self.sh.ready.lock().unwrap();
            r.out.clear();
            r.from.clear();
        }
        self.sh.pos.store(pos, Ordering::Release);
        *self.sh.said.lock().unwrap() = (Instant::now(), pos);
        self.open()?;
        self.sh.playing.store(true, Ordering::Release);
        self.sh.wake.notify_all();
        Ok(())
    }

    /// Opens the sound card, if it isn't.
    pub fn open(&mut self) -> Result<(), String> {
        if self.stream.is_none() {
            let s = card(&self.device, self.sh.clone())?;
            s.play().map_err(|e| e.to_string())?;
            self.stream = Some(s);
        }
        Ok(())
    }

    pub fn stop(&mut self) {
        let was = self.sh.playing.swap(false, Ordering::AcqRel);
        if was {
            // The clock stands where it was heard.
            let at = self.heard();
            self.sh.pos.store(at, Ordering::Release);
        }
        self.sh.monitor.lock().unwrap().clear();
        self.stream = None;
        let mut r = self.sh.ready.lock().unwrap();
        r.out.clear();
        r.from.clear();
        self.sh.moments.lock().unwrap().clear();
        self.sh.tap.lock().unwrap().clear();
    }

    pub fn use_device(&mut self, name: &str) {
        if self.device != name {
            self.device = name.into();
            if self.stream.take().is_some() {
                let _ = self.open();
            }
        }
    }

    pub fn is_playing(&self) -> bool {
        self.sh.playing.load(Ordering::Acquire)
    }

    /// Whether it came to the end since it was started (said once).
    pub fn ended(&self) -> bool {
        self.sh.ended.swap(false, Ordering::AcqRel)
    }

    fn heard(&self) -> i64 {
        let (when, pos) = *self.sh.said.lock().unwrap();
        if !self.is_playing() {
            return self.sh.pos.load(Ordering::Acquire);
        }
        let late = self.sh.late.load(Ordering::Acquire) as i64;
        pos - late + ((when.elapsed().as_secs_f64() * RATE as f64) as i64).min(late.max(4800))
    }

    /// The second that is heard right now (before 0 while it counts in).
    pub fn time(&self) -> f64 {
        self.heard() as f64 / RATE as f64
    }

    /// The same for another moment, a little ago.
    pub fn time_at(&self, when: Instant) -> f64 {
        let (said, pos) = *self.sh.said.lock().unwrap();
        let late = self.sh.late.load(Ordering::Acquire) as f64;
        let by = if when >= said { (when - said).as_secs_f64() } else { -(said - when).as_secs_f64() };
        (pos as f64 - late) / RATE as f64 + by
    }

    /// Starts again at the first second when it comes to the second one.
    pub fn repeat(&self, range: Option<(f64, f64)>) {
        let at = |t: f64| (t * RATE as f64).round() as i64;
        self.ask(|a| a.again = Some(range.filter(|r| r.1 - r.0 > 0.05).map(|r| (at(r.0), at(r.1)))));
    }

    /// Clicks along at this many beats a minute; until second `to`, if there is one.
    pub fn metronome(&self, tempo: Option<f32>, to: Option<f64>) {
        self.ask(|a| a.beat = Some(tempo.map(|t| (t, to.map_or(i64::MAX, |t| (t * RATE as f64) as i64)))));
    }

    /// Only this track is heard.
    pub fn alone(&self, track: Option<halos_core::Id>) {
        self.ask(|a| a.alone = Some(track));
    }

    /// The levels at the moment that is heard.
    pub fn moment(&self) -> Moment {
        let at = self.heard();
        let m = self.sh.moments.lock().unwrap();
        m.iter().rev().find(|m| m.pos <= at).or(m.front()).cloned().unwrap_or_default()
    }

    /// The last samples of the mix, newest last.
    pub fn tap(&self, n: usize) -> Vec<S> {
        let t = self.sh.tap.lock().unwrap();
        t.iter().skip(t.len().saturating_sub(n)).copied().collect()
    }

    /// Times the sound card had to wait since it started.
    pub fn gaps(&self) -> u32 {
        self.sh.dry.load(Ordering::Acquire)
    }

    /// Lets the microphone be heard: returns where to put its sound.
    pub(crate) fn monitor(&self) -> impl Fn(&[S]) + Send + 'static {
        let sh = self.sh.clone();
        move |x| {
            let mut m = sh.monitor.lock().unwrap();
            m.extend(x);
            // Never more than 40 ms behind.
            let n = m.len().saturating_sub(1920);
            m.drain(..n);
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop();
        self.ask(|a| a.quit = true);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The thread that works the sound out.
fn work(sh: &Shared) {
    let mut st = Studio::new(Wait::No);
    let mut other: Option<(Arc<Pcm>, i64, f32)> = None;
    let mut again: Option<(i64, i64)> = None;
    let mut beat: Option<(f32, i64)> = None;
    let mut on = false;
    // One that waits at the start of the part that is repeated, so there is no hole.
    let mut next: Option<std::thread::JoinHandle<Studio>> = None;
    let mut meter = ebur128::EbuR128::new(2, RATE, ebur128::Mode::S).expect("a plain rate");
    let mut buf = vec![[0.0; 2]; BLOCK];
    loop {
        let mut a = sh.ask.lock().unwrap();
        loop {
            let idle = a.edit.is_none() && a.seek.is_none() && a.listen.is_none() && a.alone.is_none() && a.again.is_none() && a.beat.is_none() && a.on.is_none() && !a.look && !a.quit;
            if !idle || sh.playing.load(Ordering::Acquire) && sh.ready.lock().unwrap().out.len() < AHEAD {
                break;
            }
            a = sh.wake.wait_timeout(a, std::time::Duration::from_millis(if sh.playing.load(Ordering::Acquire) { 10 } else { 60_000 })).unwrap().0;
        }
        let ask = std::mem::take(&mut *a);
        drop(a);
        if ask.quit {
            return;
        }
        if let Some(l) = ask.listen {
            other = l.map(|(p, _, g)| (p, 0, g));
        }
        if let Some(t) = ask.beat {
            beat = t;
        }
        if let Some(t) = ask.on {
            on = t;
        }
        if let Some(t) = ask.alone {
            st.alone = t;
            next = None;
        }
        if let Some(r) = ask.again {
            again = r;
            next = None;
        }
        let edited = ask.edit.is_some() || ask.look;
        if let Some((e, f)) = ask.edit {
            st.set(e, &f);
            next = None;
        } else if ask.look {
            let (d, f) = st.both();
            st.set(d, &f);
        }
        if let Some(p) = ask.seek {
            match &mut other {
                Some(o) => o.1 = p,
                None => st.seek(p),
            }
            meter.reset();
            let mut r = sh.ready.lock().unwrap();
            r.out.clear();
            r.from.clear();
            sh.moments.lock().unwrap().clear();
        }
        if edited {
            *sh.missing.lock().unwrap() = st.missing();
        }
        if !sh.playing.load(Ordering::Acquire) {
            continue;
        }
        if sh.ready.lock().unwrap().out.len() >= AHEAD {
            continue;
        }
        let pos;
        let mut peaks = Vec::new();
        let last;
        if let Some((p, at, g)) = &mut other {
            pos = *at;
            p.read(*at, &mut buf);
            buf.iter_mut().for_each(|s| *s = [s[0] * *g, s[1] * *g]);
            *at += BLOCK as i64;
            last = *at >= p.frames as i64;
        } else {
            pos = st.pos();
            let mut n = BLOCK;
            if let Some((from, to)) = again.filter(|r| pos < r.1) {
                n = ((to - pos) as usize).min(BLOCK);
                // Two seconds before it is needed.
                if next.is_none() && to - pos < RATE as i64 * 2 {
                    let (d, f) = st.both();
                    let alone = st.alone;
                    next = std::thread::Builder::new()
                        .name("halos-sound-again".into())
                        .spawn(move || {
                            let mut s = Studio::new(Wait::No);
                            s.alone = alone;
                            s.set(d, &f);
                            s.seek(from);
                            s.prepare();
                            s
                        })
                        .ok();
                }
            }
            buf.resize(n, [0.0; 2]);
            st.render(&mut buf);
            peaks = st.peaks(pos + n as i64 / 2);
            if let Some((from, to)) = again
                && pos + n as i64 == to
            {
                match next.take().and_then(|t| t.join().ok()) {
                    Some(s) => st = s,
                    None => st.seek(from),
                }
            }
            last = again.is_none() && pos > st.end() && !on;
        }
        if let Some((t, to)) = beat.filter(|b| other.is_none() && pos < b.1) {
            let n = ((to - pos) as usize).min(buf.len());
            tick(&mut buf[..n], pos, t);
        }
        let _ = meter.add_frames_f32(buf.as_flattened());
        let lufs = |v: Result<f64, ebur128::Error>| v.map_or(-70.0, |v| (v as f32).max(-70.0));
        let m = Moment { pos, peaks, now: lufs(meter.loudness_momentary()), short: lufs(meter.loudness_shortterm()) };
        {
            let mut t = sh.tap.lock().unwrap();
            t.extend(&buf);
            let n = t.len().saturating_sub(RATE as usize / 2);
            t.drain(..n);
        }
        {
            let mut q = sh.moments.lock().unwrap();
            // Started again further back: what was before is gone.
            if q.back().is_some_and(|b| b.pos > pos) {
                q.clear();
            }
            q.push_back(m);
            if q.len() > 64 {
                q.pop_front();
            }
        }
        let mut r = sh.ready.lock().unwrap();
        // Told to go elsewhere meanwhile: this isn't wanted any more.
        if sh.ask.lock().unwrap().seek.is_none() {
            r.out.extend(&buf);
            r.from.push_back((pos, buf.len()));
        }
        buf.resize(BLOCK, [0.0; 2]);
        drop(r);
        if last {
            // Let what is worked out be heard, then stop.
            while sh.playing.load(Ordering::Acquire) && !sh.ready.lock().unwrap().out.is_empty() && sh.ask.lock().unwrap().seek.is_none() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            if sh.ask.lock().unwrap().seek.is_none() && sh.playing.swap(false, Ordering::AcqRel) {
                sh.pos.store(pos, Ordering::Release);
                sh.ended.store(true, Ordering::Release);
            }
        }
    }
}

/// Adds the clicks of the metronome: the first of four a little higher.
pub fn tick(buf: &mut [S], pos: i64, tempo: f32) {
    let beat = 60.0 / tempo.clamp(20.0, 400.0) as f64 * RATE as f64;
    let first = (pos as f64 / beat).floor() as i64;
    for b in first..=((pos + buf.len() as i64) as f64 / beat).floor() as i64 {
        let at = (b as f64 * beat).round() as i64;
        let hz = if b.rem_euclid(4) == 0 { 1760.0 } else { 1175.0 };
        for k in (pos - at).max(0)..(pos + buf.len() as i64 - at).clamp(0, 1900) {
            let t = k as f32 / SR;
            let v = (t * hz * std::f32::consts::TAU).sin() * (-t * 130.0).exp() * 0.35;
            let s = &mut buf[(at + k - pos) as usize];
            *s = [s[0] + v, s[1] + v];
        }
    }
}

/// Another rate, a sample at a time.
pub(crate) struct Rate {
    /// Samples in for one out.
    step: f64,
    at: f64,
    past: [S; 16],
}

impl Rate {
    pub fn new(from: u32, to: u32) -> Rate {
        Rate { step: from as f64 / to as f64, at: 0.0, past: [[0.0; 2]; 16] }
    }

    pub fn push(&mut self, s: S) {
        self.past.copy_within(1.., 0);
        self.past[15] = s;
        self.at -= 1.0;
    }

    /// The next sample out, once enough went in.
    pub fn next(&mut self) -> Option<S> {
        if self.at >= 1.0 {
            return None;
        }
        let t = self.at.max(0.0);
        // Slower: only what fits in the new rate is let through.
        let cut = (1.0 / self.step).min(1.0) * 0.95;
        let (mut o, mut all) = ([0.0f64; 2], 0.0);
        for (i, s) in self.past.iter().enumerate() {
            let d = i as f64 - 7.0 - t;
            let x = std::f64::consts::PI * d * cut;
            let sinc = if x.abs() < 1e-9 { 1.0 } else { x.sin() / x };
            let w = sinc * (0.5 + 0.5 * (std::f64::consts::PI * d / 8.5).cos()).max(0.0);
            o[0] += s[0] as f64 * w;
            o[1] += s[1] as f64 * w;
            all += w;
        }
        self.at += self.step;
        Some([(o[0] / all) as f32, (o[1] / all) as f32])
    }
}

/// The rate and shape a sound card works best with: ours if it can.
fn config(dev: &cpal::Device) -> Result<cpal::SupportedStreamConfig, String> {
    let c = dev.default_output_config().map_err(|e| e.to_string())?;
    if c.sample_rate().0 != RATE
        && let Ok(all) = dev.supported_output_configs()
        && let Some(o) = all.filter(|o| o.channels() == c.channels() && o.sample_format() == c.sample_format()).find_map(|o| o.try_with_sample_rate(cpal::SampleRate(RATE)))
    {
        return Ok(o);
    }
    Ok(c)
}

fn card(name: &str, sh: Arc<Shared>) -> Result<cpal::Stream, String> {
    let dev = output_named(name).ok_or("There is no sound card")?;
    let cfg = config(&dev)?;
    let sc = cfg.config();
    match cfg.sample_format() {
        cpal::SampleFormat::F32 => build::<f32>(&dev, &sc, sh),
        cpal::SampleFormat::I16 => build::<i16>(&dev, &sc, sh),
        cpal::SampleFormat::U16 => build::<u16>(&dev, &sc, sh),
        cpal::SampleFormat::I32 => build::<i32>(&dev, &sc, sh),
        f => return Err(format!("The sound card wants {f}, which Halos can't make")),
    }
    .map_err(|e| e.to_string())
}

fn build<T: cpal::SizedSample + cpal::FromSample<f32>>(dev: &cpal::Device, cfg: &cpal::StreamConfig, sh: Arc<Shared>) -> Result<cpal::Stream, cpal::BuildStreamError> {
    let ch = cfg.channels.max(1) as usize;
    let mut rate = (cfg.sample_rate.0 != RATE).then(|| Rate::new(RATE, cfg.sample_rate.0));
    let step = RATE as f64 / cfg.sample_rate.0 as f64;
    let mut x: Vec<S> = Vec::new();
    // Comes up and goes down softly around a hole.
    let mut up = 0.0f32;
    let mut held = [0.0; 2];
    dev.build_output_stream(
        cfg,
        move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
            let frames = data.len() / ch;
            x.clear();
            let playing = sh.playing.load(Ordering::Acquire);
            let mut told = None;
            if playing && let Ok(mut r) = sh.ready.try_lock() {
                let need = match &rate {
                    Some(k) => ((frames as f64 * step + k.at).ceil() as usize).max(1),
                    None => frames,
                };
                let n = need.min(r.out.len());
                x.extend(r.out.drain(..n));
                told = r.from.front().map(|f| f.0);
                let mut left = n;
                while left > 0 {
                    let Some(f) = r.from.front_mut() else { break };
                    let k = left.min(f.1);
                    f.0 += k as i64;
                    f.1 -= k;
                    left -= k;
                    if f.1 == 0 {
                        r.from.pop_front();
                    }
                }
                if n < need && r.from.is_empty() && up > 0.5 {
                    sh.dry.fetch_add(1, Ordering::AcqRel);
                }
                sh.wake.notify_all();
            }
            if let Some(pos) = told {
                let ts = info.timestamp();
                let late = ts.playback.duration_since(&ts.callback).map_or(0.0, |d| d.as_secs_f64());
                sh.late.store((late * RATE as f64) as u32, Ordering::Release);
                sh.pos.store(pos, Ordering::Release);
                if let Ok(mut s) = sh.said.try_lock() {
                    // The sound card takes what will be heard `late` from now.
                    *s = (Instant::now(), pos);
                }
            }
            let mut inn = x.iter();
            let mut mon = sh.monitor.try_lock().ok();
            for o in data.chunks_mut(ch) {
                let s = match &mut rate {
                    None => inn.next().copied(),
                    Some(r) => loop {
                        if let Some(s) = r.next() {
                            break Some(s);
                        }
                        match inn.next() {
                            Some(s) => r.push(*s),
                            None => break None,
                        }
                    },
                };
                match s {
                    Some(s) => {
                        up = (up + 0.004).min(1.0);
                        held = s;
                    }
                    None => up *= 0.97,
                }
                let mut s = [held[0] * up, held[1] * up];
                if let Some(m) = mon.as_mut().and_then(|m| m.pop_front()) {
                    s = [s[0] + m[0], s[1] + m[1]];
                }
                let s = s.map(|v| v.clamp(-1.0, 1.0));
                for (c, v) in o.iter_mut().enumerate() {
                    *v = T::from_sample(match (ch, c) {
                        (1, _) => (s[0] + s[1]) * 0.5,
                        (_, 0) => s[0],
                        (_, 1) => s[1],
                        _ => 0.0,
                    });
                }
            }
        },
        |e| eprintln!("sound card: {e}"),
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::tests::{at_hz, tone};

    #[test]
    fn another_rate_keeps_the_tone() {
        for (a, b) in [(48000, 44100), (44100, 48000), (96000, 48000)] {
            let mut r = Rate::new(a, b);
            let mut out = Vec::new();
            for i in 0..a {
                r.push([(i as f32 * 1000.0 / a as f32 * std::f32::consts::TAU).sin() * 0.5; 2]);
                while let Some(s) = r.next() {
                    out.push(s);
                }
            }
            assert!((out.len() as i64 - b as i64).abs() < 20, "{} for {b}", out.len());
            // Read back as if it were ours.
            let hz = 1000.0 * RATE as f32 / b as f32;
            assert!((at_hz(&out[1000..40000], hz) - 0.5).abs() < 0.01, "{a} to {b}: {}", at_hz(&out[1000..40000], hz));
        }
    }

    #[test]
    fn the_metronome_keeps_time_across_blocks() {
        let mut whole = vec![[0.0; 2]; 96000];
        tick(&mut whole, 0, 120.0);
        let mut parts = vec![[0.0; 2]; 96000];
        parts.chunks_mut(512).enumerate().for_each(|(i, c)| tick(c, i as i64 * 512, 120.0));
        assert_eq!(whole, parts);
        assert!(whole[24010][0].abs() > 0.0 && whole[23990][0] == 0.0);
    }

    /// Plays a quiet tone on the real sound card, repeats a part and stops by itself:
    /// `cargo test -p halos-audio --features output -- --ignored real_card`.
    #[test]
    #[ignore]
    fn plays_on_the_real_card() {
        let pcm = crate::pcm::keep(&tone(440.0, 0.001, 96000));
        let mut p = Player::new();
        p.listen(pcm, 0.0, 1.0).unwrap();
        let t0 = Instant::now();
        std::thread::sleep(std::time::Duration::from_millis(900));
        let (is, real) = (p.time(), t0.elapsed().as_secs_f64());
        println!("clock {is:.3} s after {real:.3} s, card {} samples late, {} gaps", p.sh.late.load(Ordering::Acquire), p.gaps());
        assert!((is - real).abs() < 0.2 && p.gaps() == 0);
        std::thread::sleep(std::time::Duration::from_millis(1700));
        assert!(!p.is_playing() && p.ended() && !p.ended());
    }
}
