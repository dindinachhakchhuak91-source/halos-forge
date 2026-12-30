//! Sound files ready to edit. The first time a media file is used it is read once by
//! FFmpeg and kept as plain 48 kHz samples in a folder of its own, so any moment of it can
//! be read at once, exactly, forwards or backwards, by playing, saving and drawing alike.
//! On the way it is listened to: its peaks, its noise, its tone and its loudness.
//!
//! The same folder keeps what takes long to work out (stretched sounds, tuned notes,
//! frozen tracks), under a name that says all it was made from. [`store`] makes them in the
//! background and never keeps more than [`MAX_BYTES`] on the disk.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use crate::filters::{RATE, S, SR, db};
use crate::spectrum::{C, hann, plan};

/// Samples each peak stands for.
pub const PEAK: usize = 256;
/// Bins of the noise print and the tone: pieces of this many samples.
pub const PRINT: usize = 2048;
/// Most the folder holds: about 12 hours of stereo.
const MAX_BYTES: u64 = 16 << 30;

/// What was heard in a file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Heard {
    /// The loudest sample of every [`PEAK`] samples: its square root, 0 to 255.
    pub peaks: Vec<u8>,
    /// The power of every bin while nobody speaks: the noise under everything.
    pub noise: Vec<f32>,
    /// The same while it is loud: how the voice (or music) sounds.
    pub tone: Vec<f32>,
    /// The power hum: Hz and how far it stands out, in decibels (0 = none).
    pub hum: (f32, f32),
    /// Loudness of all of it in LUFS (-70 = silence), its range and its true peak in dB.
    pub lufs: f32,
    pub range: f32,
    pub peak: f32,
}

/// A sound file as samples on the disk.
pub struct Pcm {
    file: File,
    pub path: PathBuf,
    pub frames: u64,
    pub channels: usize,
    pub heard: Heard,
}

impl Pcm {
    pub fn secs(&self) -> f64 {
        self.frames as f64 / RATE as f64
    }

    /// Reads from sample `at` on; before the start and after the end is silence.
    pub fn read(&self, at: i64, out: &mut [S]) {
        thread_local!(static BYTES: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) });
        out.fill([0.0; 2]);
        let skip = (-at).clamp(0, out.len() as i64) as usize;
        let from = at.max(0) as u64;
        let n = ((out.len() - skip) as u64).min(self.frames.saturating_sub(from)) as usize;
        if n == 0 {
            return;
        }
        let size = 4 * self.channels;
        BYTES.with_borrow_mut(|b| {
            b.resize(n * size, 0);
            if read_at(&self.file, b, from * size as u64).is_err() {
                return;
            }
            let f = |c: &[u8]| f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
            for (o, c) in out[skip..].iter_mut().zip(b.chunks_exact(size)) {
                let l = f(c);
                *o = [l, if size == 8 { f(&c[4..]) } else { l }];
            }
        });
    }

    /// Reads backwards: `out[0]` is sample `at`, `out[1]` the one before it.
    pub fn read_back(&self, at: i64, out: &mut [S]) {
        self.read(at - out.len() as i64 + 1, out);
        out.reverse();
    }

    /// Reads at another rate, `step` samples of the file for each one out, like a tape
    /// played faster or slower. `at` may lie between samples.
    pub fn read_tape(&self, at: f64, step: f64, out: &mut [S], room: &mut Vec<S>) {
        // A windowed sinc; wider when going faster, so nothing folds back.
        let wide = step.abs().max(1.0);
        let half = (12.0 * wide).ceil().min(200.0);
        let (a, b) = (at, at + step * out.len() as f64);
        let from = (a.min(b) - half).floor() as i64;
        let n = ((a - b).abs() + 2.0 * half) as usize + 3;
        room.resize(n, [0.0; 2]);
        self.read(from, room);
        for (i, o) in out.iter_mut().enumerate() {
            let x = at + step * i as f64;
            let first = (x - half).ceil() as i64;
            let last = (x + half).floor() as i64;
            let (mut sum, mut all) = ([0.0f32; 2], 0.0f32);
            // sin(pi (x - k) / wide) for the next k follows from the last two.
            let turn = std::f64::consts::PI / wide;
            let (mut s, mut c) = (turn * (first as f64 - x)).sin_cos();
            let (ds, dc) = turn.sin_cos();
            for k in first..=last {
                let d = k as f64 - x;
                let sinc = if d.abs() < 1e-9 { 1.0 } else { s / (turn * d) };
                let u = d / half;
                let w = (sinc * (1.0 - u * u) * (1.0 - u * u)) as f32;
                let v = room[(k - from) as usize];
                sum[0] += v[0] * w;
                sum[1] += v[1] * w;
                all += w;
                (s, c) = (s * dc + c * ds, c * dc - s * ds);
            }
            *o = [sum[0] / all, sum[1] / all];
        }
    }

    /// The loudest peak between two seconds of the file, 0 to 1.
    pub fn peak_between(&self, a: f64, b: f64) -> f32 {
        let at = |t: f64| (t * RATE as f64 / PEAK as f64).max(0.0);
        let i = at(a.min(b)).floor() as usize;
        let j = (at(a.max(b)).ceil() as usize).max(i + 1).min(self.heard.peaks.len());
        self.heard.peaks.get(i..j).and_then(|p| p.iter().max()).map_or(0.0, |v| (*v as f32 / 255.0).powi(2))
    }

    /// How loud the noise under everything is, in dB (RMS).
    pub fn floor_db(&self) -> f32 {
        // Hann windows and overlapping bins count power 1.5 times.
        db((self.heard.noise.iter().skip(2).sum::<f32>() / 3.0).sqrt())
    }

    /// Seconds a sound takes to die away by 60 dB here: how big the room sounds.
    pub fn decay(&self) -> f32 {
        let lv: Vec<f32> = self.heard.peaks.chunks(4).map(|c| 2.0 * db(*c.iter().max().unwrap() as f32 / 255.0)).collect();
        let step = (4 * PEAK) as f32 / SR;
        let floor = self.floor_db() + 8.0;
        let mut slopes = Vec::new();
        let mut i = 1;
        while i < lv.len() {
            let mut j = i;
            while j < lv.len() && lv[j] < lv[j - 1] + 1.0 && lv[j] > floor {
                j += 1;
            }
            let (n, fall) = (j - i, lv[i - 1] - lv[j - 1]);
            if n >= 5 && fall > 10.0 {
                slopes.push(n as f32 * step * 60.0 / fall);
            }
            i = j.max(i) + 1;
        }
        // The fastest falls are the room itself; slower ones are the voice fading.
        slopes.sort_by(f32::total_cmp);
        slopes.get(slopes.len() / 5).copied().unwrap_or(0.3).clamp(0.05, 8.0)
    }
}

#[cfg(windows)]
fn read_at(f: &File, buf: &mut [u8], at: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    let mut done = 0;
    while done < buf.len() {
        match f.seek_read(&mut buf[done..], at + done as u64)? {
            0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            n => done += n,
        }
    }
    Ok(())
}

#[cfg(unix)]
fn read_at(f: &File, buf: &mut [u8], at: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(f, buf, at)
}

// ---------------------------------------------------------------------------------
// Listening

/// Listens to a sound from start to end, in any pieces.
pub struct Listen {
    peaks: Vec<u8>,
    peak: f32,
    count: usize,
    /// The next piece for the spectrum, and the pieces of the last second and a half.
    piece: Vec<f32>,
    group: Vec<(f32, Vec<f32>)>,
    /// The quietest pieces of every group: how loud, and their power.
    quiet: Vec<(f32, Vec<f32>)>,
    loud: Vec<(f32, Vec<f32>)>,
    /// Every sixteenth sample, for the hum.
    slow: Vec<f32>,
    slow_sum: f32,
    hums: Vec<Vec<f32>>,
    loudness: ebur128::EbuR128,
    win: Vec<f32>,
    spec: Vec<C>,
    time: Vec<f32>,
}

const GROUP: usize = 64;
const SLOW: usize = 4096;

impl Default for Listen {
    fn default() -> Self {
        use ebur128::Mode;
        Listen {
            peaks: Vec::new(),
            peak: 0.0,
            count: 0,
            piece: Vec::with_capacity(PRINT * 2),
            group: Vec::new(),
            quiet: Vec::new(),
            loud: Vec::new(),
            slow: Vec::new(),
            slow_sum: 0.0,
            hums: Vec::new(),
            loudness: ebur128::EbuR128::new(2, RATE, Mode::I | Mode::LRA | Mode::TRUE_PEAK).expect("a plain rate"),
            win: hann(PRINT),
            spec: vec![C::default(); PRINT / 2 + 1],
            time: vec![0.0; PRINT],
        }
    }
}

impl Listen {
    pub fn hear(&mut self, x: &[S]) {
        let _ = self.loudness.add_frames_f32(x.as_flattened());
        for s in x {
            self.peak = self.peak.max(s[0].abs()).max(s[1].abs());
            self.count += 1;
            if self.count.is_multiple_of(PEAK) {
                self.peaks.push((self.peak.min(1.0).sqrt() * 255.0).round() as u8);
                self.peak = 0.0;
            }
            let m = (s[0] + s[1]) / 2.0;
            self.slow_sum += m;
            if self.count.is_multiple_of(16) {
                self.slow.push(self.slow_sum / 16.0);
                self.slow_sum = 0.0;
                if self.slow.len() == SLOW {
                    self.hum_piece();
                }
            }
            self.piece.push(m);
            if self.piece.len() == PRINT {
                self.spectrum();
            }
        }
    }

    fn hum_piece(&mut self) {
        // Up to about five minutes of it says enough.
        if self.hums.len() < 200 {
            let (fwd, _) = plan(SLOW);
            let w = hann(SLOW);
            let mut t: Vec<f32> = self.slow.iter().zip(w).map(|(a, b)| a * b).collect();
            let mut out = fwd.make_output_vec();
            let _ = fwd.process(&mut t, &mut out);
            self.hums.push(out.iter().take(1000).map(|c| c.norm()).collect());
        }
        self.slow.clear();
    }

    fn spectrum(&mut self) {
        let e = self.piece.iter().map(|v| v * v).sum::<f32>() / PRINT as f32;
        // Silence put there by a computer is not the noise of the room.
        if e > 1e-10 {
            for (i, t) in self.time.iter_mut().enumerate() {
                *t = self.piece[i] * self.win[i];
            }
            let (fwd, _) = plan(PRINT);
            let _ = fwd.process(&mut self.time, &mut self.spec);
            let k = 16.0 / (PRINT * PRINT) as f32;
            self.group.push((e, self.spec.iter().map(|c| c.norm_sqr() * k).collect()));
            if self.group.len() == GROUP {
                self.end_group();
            }
        }
        self.piece.drain(..PRINT / 2);
    }

    fn end_group(&mut self) {
        if self.group.is_empty() {
            return;
        }
        self.group.sort_by(|a, b| a.0.total_cmp(&b.0));
        let n = self.group.len();
        let avg = |g: &[(f32, Vec<f32>)]| {
            let mut p = vec![0.0f32; PRINT / 2 + 1];
            let mut e = 0.0;
            for (x, s) in g {
                e += x;
                p.iter_mut().zip(s).for_each(|(a, b)| *a += b);
            }
            p.iter_mut().for_each(|a| *a /= g.len() as f32);
            (e / g.len() as f32, p)
        };
        self.quiet.push(avg(&self.group[..(n / 10).max(1)]));
        self.loud.push(avg(&self.group[n - (n / 3).max(1)..]));
        self.group.clear();
        // An hour is thinned out as it goes, keeping the quietest and the loudest.
        for (list, up) in [(&mut self.quiet, true), (&mut self.loud, false)] {
            if list.len() >= 400 {
                list.sort_by(|a, b| if up { a.0.total_cmp(&b.0) } else { b.0.total_cmp(&a.0) });
                list.truncate(200);
            }
        }
    }

    pub fn done(mut self) -> Heard {
        if !self.count.is_multiple_of(PEAK) {
            self.peaks.push((self.peak.min(1.0).sqrt() * 255.0).round() as u8);
        }
        if self.quiet.is_empty() && self.group.is_empty() && self.count > 0 {
            self.piece.resize(PRINT, 0.0);
            self.spectrum();
        }
        if self.quiet.is_empty() || self.group.len() > GROUP / 3 {
            self.end_group();
        }
        let part = |mut v: Vec<(f32, Vec<f32>)>, up: bool, k: f32| {
            v.sort_by(|a, b| if up { a.0.total_cmp(&b.0) } else { b.0.total_cmp(&a.0) });
            let n = ((v.len() as f32 * k).ceil() as usize).clamp(1, v.len().max(1));
            let mut p = vec![0.0f32; PRINT / 2 + 1];
            for (_, s) in v.iter().take(n) {
                p.iter_mut().zip(s).for_each(|(a, b)| *a += b / n as f32);
            }
            p
        };
        let l = &self.loudness;
        let peak = [0, 1].map(|c| l.true_peak(c).unwrap_or(0.0)).into_iter().fold(0.0, f64::max);
        let lufs = l.loudness_global().unwrap_or(-70.0);
        Heard {
            hum: find_hum(&self.hums),
            noise: part(self.quiet, true, 0.3),
            tone: part(self.loud, false, 0.6),
            lufs: if lufs.is_finite() { lufs as f32 } else { -70.0 },
            range: l.loudness_range().unwrap_or(0.0) as f32,
            peak: db(peak as f32),
            peaks: self.peaks,
        }
    }
}

/// The hum of the power lines: 50 or 60 Hz and its overtones, standing out in most pieces.
fn find_hum(pieces: &[Vec<f32>]) -> (f32, f32) {
    if pieces.is_empty() {
        return (50.0, 0.0);
    }
    // The middle one of every bin over time: what is always there.
    let n = pieces[0].len();
    let mut v = Vec::with_capacity(pieces.len());
    let mid: Vec<f32> = (0..n)
        .map(|b| {
            v.clear();
            v.extend(pieces.iter().map(|p| p[b]));
            v.sort_by(f32::total_cmp);
            v[v.len() / 3]
        })
        .collect();
    let per = SR / 16.0 / SLOW as f32;
    let mut best = (50.0, 0.0);
    for base in [50.0f32, 60.0] {
        for k in -6..=6 {
            let hz = base + k as f32 * 0.1;
            let (mut score, mut clear) = (0.0, 0);
            for h in 1..=6 {
                let b = (hz * h as f32 / per).round() as usize;
                if b + 14 >= n {
                    break;
                }
                let top = mid[b - 1..=b + 1].iter().copied().fold(0.0, f32::max);
                let mut around: Vec<f32> = (b - 14..b - 4).chain(b + 5..b + 14).map(|i| mid[i]).collect();
                around.sort_by(f32::total_cmp);
                // Under -100 dB it is only rounding.
                let out = if top > SLOW as f32 / 4.0 * 1e-5 { db(top / around[around.len() / 2].max(1e-9)) } else { 0.0 };
                score += out.clamp(0.0, 30.0) / 6.0;
                clear += (out > 7.0) as u32;
            }
            // One or two lines are a note; hum has a row of them.
            if clear >= 3 && score > best.1 {
                best = (hz, score);
            }
        }
    }
    if best.1 > 5.0 { best } else { (best.0, 0.0) }
}

// ---------------------------------------------------------------------------------
// The folder

/// How far a piece of work is, 0 to 1.
#[derive(Clone, Default)]
pub struct Progress(Arc<AtomicU32>);

impl Progress {
    pub fn set(&self, v: f64) {
        self.0.store((v.clamp(0.0, 1.0) * 1000.0) as u32, Ordering::Relaxed);
    }

    pub fn get(&self) -> f32 {
        self.0.load(Ordering::Relaxed) as f32 / 1000.0
    }
}

#[derive(Clone)]
pub enum State {
    Working(Progress),
    Ready(Arc<Pcm>),
    Failed(String),
}

/// Which work may run at the same time: each kind waits only for the ones before it, so
/// they never wait for each other in a circle.
#[derive(Clone, Copy)]
pub enum Turn {
    Read = 0,
    Change = 1,
    Track = 2,
}

#[derive(Default)]
pub struct Store {
    all: Mutex<HashMap<String, State>>,
    /// What a media path was last known as: its size and time, and its key.
    names: Mutex<HashMap<String, (u64, std::time::SystemTime, String)>>,
    running: Mutex<[usize; 3]>,
    wake: Condvar,
    /// Called when something is ready (the app draws again).
    ready: Mutex<Option<Box<dyn Fn() + Send>>>,
}

pub fn store() -> &'static Store {
    static S: OnceLock<Store> = OnceLock::new();
    S.get_or_init(|| {
        std::thread::spawn(tidy);
        Store::default()
    })
}

/// Where the samples are kept.
pub fn folder() -> PathBuf {
    if let Some(d) = std::env::var_os("HALOS_SOUND_CACHE") {
        return PathBuf::from(d);
    }
    if cfg!(test) {
        return std::env::temp_dir().join("halos-sound-test");
    }
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Halos").join("Sound")
}

/// Removes what was used longest ago when there is too much.
fn tidy() {
    let Ok(rd) = std::fs::read_dir(folder()) else { return };
    let mut all: Vec<_> = rd.flatten().filter_map(|e| e.metadata().ok().map(|m| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len(), e.path()))).collect();
    all.sort();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(if cfg!(test) { 600 } else { 86400 });
    let mut sum: u64 = all.iter().map(|a| a.1).sum();
    for (time, len, path) in all {
        // What a crash left half written goes too.
        let half = (cfg!(test) || path.extension().is_some_and(|e| e == "tmp")) && time < old;
        // Another Halos may have used or made it since it was looked at.
        let same = || std::fs::metadata(&path).and_then(|m| m.modified()).is_ok_and(|t| t == time);
        if (sum > MAX_BYTES || half) && same() && std::fs::remove_file(&path).is_ok() {
            sum -= len;
        }
    }
}

/// A short name for any text or bytes.
pub fn hash(parts: &[&[u8]]) -> String {
    let mut h = [0xcbf2_9ce4_8422_2325u64, 0x9ae1_6a3b_2f90_404f];
    for p in parts {
        for b in p.iter().chain(&[0xff]) {
            h[0] = (h[0] ^ *b as u64).wrapping_mul(0x0000_0100_0000_01b3);
            h[1] = (h[1] ^ *b as u64).wrapping_mul(0x9FB2_1C65_1E98_DF25).rotate_left(23);
        }
    }
    format!("{:016x}{:016x}", h[0], h[1])
}

/// Says which file this is by what is in it, so moving it or packing it into the project
/// doesn't mean reading it again.
fn content(path: &str) -> std::io::Result<String> {
    use std::io::{Seek, SeekFrom};
    let (file, from, len) = match halos_media::packed::parse(path) {
        Some(p) => (p.pack.to_string(), p.offset, p.len),
        None => (path.to_string(), 0, std::fs::metadata(path)?.len()),
    };
    let mut f = File::open(file)?;
    let mut parts = vec![len.to_le_bytes().to_vec()];
    const K: u64 = 65536;
    for at in [0, len / 3, len * 2 / 3, len.saturating_sub(K)] {
        f.seek(SeekFrom::Start(from + at))?;
        let mut b = Vec::new();
        Read::by_ref(&mut f).take(K.min(len - at)).read_to_end(&mut b)?;
        parts.push(b);
    }
    Ok(hash(&parts.iter().map(|p| &p[..]).collect::<Vec<_>>()))
}

impl Store {
    pub fn on_ready(&self, f: impl Fn() + Send + 'static) {
        *self.ready.lock().unwrap() = Some(Box::new(f));
    }

    fn key(&self, path: &str) -> Result<String, String> {
        let file = halos_media::packed::parse(path).map_or(path, |p| p.pack);
        let m = std::fs::metadata(file).map_err(|_| format!("{} is missing", short(path)))?;
        let now = (m.len(), m.modified().unwrap_or(std::time::UNIX_EPOCH));
        if let Some((len, time, k)) = self.names.lock().unwrap().get(path)
            && (*len, *time) == now
        {
            return Ok(k.clone());
        }
        let k = content(path).map_err(|e| format!("can't read {}: {e}", short(path)))?;
        self.names.lock().unwrap().insert(path.into(), (now.0, now.1, k.clone()));
        Ok(k)
    }

    /// A name for `path` that stays the same when the file is moved.
    pub fn name_of(&self, path: &str) -> String {
        self.key(path).unwrap_or_else(|_| hash(&[path.as_bytes()]))
    }

    /// The samples of a media file, started to be read if they aren't there yet.
    pub fn media(&'static self, path: &str) -> State {
        let key = match self.key(path) {
            Ok(k) => k,
            Err(e) => return State::Failed(e),
        };
        let p = path.to_string();
        self.make(&key, Turn::Read, move |out, progress| convert(&p, out, progress))
    }

    /// What is under `key`: from memory, the disk, or made by `make`, which writes the
    /// sound into a [`Maker`].
    pub fn make(&'static self, key: &str, turn: Turn, make: impl FnOnce(&mut Maker, &Progress) -> Result<(), String> + Send + 'static) -> State {
        let mut all = self.all.lock().unwrap();
        if let Some(s) = all.get(key) {
            return s.clone();
        }
        if let Some(p) = open(key) {
            let s = State::Ready(Arc::new(p));
            all.insert(key.into(), s.clone());
            return s;
        }
        let progress = Progress::default();
        let s = State::Working(progress.clone());
        all.insert(key.into(), s.clone());
        drop(all);
        let key = key.to_string();
        let work = move || {
            {
                let mut r = self.running.lock().unwrap();
                while r[turn as usize] >= 2 {
                    r = self.wake.wait(r).unwrap();
                }
                r[turn as usize] += 1;
            }
            let done = Maker::new(&key).and_then(|mut m| {
                make(&mut m, &progress)?;
                m.finish()
            });
            self.running.lock().unwrap()[turn as usize] -= 1;
            let s = match done {
                Ok(p) => State::Ready(Arc::new(p)),
                Err(e) => State::Failed(e),
            };
            self.all.lock().unwrap().insert(key, s);
            self.wake.notify_all();
            if let Some(f) = &*self.ready.lock().unwrap() {
                f();
            }
        };
        std::thread::Builder::new().name("halos-sound-file".into()).spawn(work).expect("a thread");
        s
    }

    /// Waits for a sound asked for with `ask`.
    pub fn wait(&self, ask: impl Fn() -> State) -> Result<Arc<Pcm>, String> {
        loop {
            match ask() {
                State::Ready(p) => return Ok(p),
                State::Failed(e) => return Err(e),
                State::Working(_) => {
                    let r = self.running.lock().unwrap();
                    let _ = self.wake.wait_timeout(r, std::time::Duration::from_millis(30));
                }
            }
        }
    }

    pub fn media_now(&'static self, path: &str) -> Result<Arc<Pcm>, String> {
        self.wait(|| self.media(path))
    }

    /// Lets a failed one be tried again.
    pub fn forget_failed(&self) {
        self.all.lock().unwrap().retain(|_, s| !matches!(s, State::Failed(_)));
        self.names.lock().unwrap().clear();
    }

    /// The work going on: how many, and how far they are together.
    pub fn busy(&self) -> Option<(usize, f32)> {
        let all = self.all.lock().unwrap();
        let v: Vec<f32> = all.values().filter_map(|s| if let State::Working(p) = s { Some(p.get()) } else { None }).collect();
        (!v.is_empty()).then(|| (v.len(), v.iter().sum::<f32>() / v.len() as f32))
    }
}

fn short(path: &str) -> String {
    halos_media::packed::parse(path).map_or_else(|| Path::new(path).file_name().map_or(path.to_string(), |f| f.to_string_lossy().into_owned()), |p| p.name.to_string())
}

/// Writes a sound into the folder, listening to it as it goes by.
pub struct Maker {
    key: String,
    tmp: PathBuf,
    out: Option<BufWriter<File>>,
    listen: Listen,
    pub channels: usize,
    frames: u64,
}

impl Maker {
    fn new(key: &str) -> Result<Maker, String> {
        let dir = folder();
        std::fs::create_dir_all(&dir).map_err(|e| format!("can't make {}: {e}", dir.display()))?;
        let tmp = dir.join(format!("{key}.{}.tmp", std::process::id()));
        let f = File::create(&tmp).map_err(|e| format!("can't write to {}: {e}", dir.display()))?;
        Ok(Maker { key: key.into(), tmp, out: Some(BufWriter::with_capacity(1 << 18, f)), listen: Listen::default(), channels: 2, frames: 0 })
    }

    pub fn write(&mut self, x: &[S]) -> Result<(), String> {
        self.listen.hear(x);
        self.frames += x.len() as u64;
        let out = self.out.as_mut().ok_or("already finished")?;
        for s in x {
            for v in &s[..self.channels] {
                out.write_all(&v.to_le_bytes()).map_err(|e| format!("the disk is full? {e}"))?;
            }
        }
        Ok(())
    }

    fn finish(mut self) -> Result<Pcm, String> {
        let err = |e: std::io::Error| format!("can't keep the sound: {e}");
        if let Some(out) = self.out.take() {
            drop(out.into_inner().map_err(|e| err(e.into_error()))?);
        }
        let h = std::mem::take(&mut self.listen).done();
        let (key, tmp, channels, frames) = (&self.key, &self.tmp, self.channels, self.frames);
        let dir = folder();
        let mut b: Vec<u8> = Vec::new();
        b.extend(b"HSND3");
        b.extend(frames.to_le_bytes());
        b.extend((channels as u32).to_le_bytes());
        for v in [h.hum.0, h.hum.1, h.lufs, h.range, h.peak] {
            b.extend(v.to_le_bytes());
        }
        b.extend((h.noise.len() as u32).to_le_bytes());
        h.noise.iter().chain(&h.tone).for_each(|v| b.extend(v.to_le_bytes()));
        b.extend(&h.peaks);
        // Both are put in place whole: another Halos may be making or reading the same one.
        let about = tmp.with_extension("about.tmp");
        std::fs::write(&about, b).map_err(err)?;
        for (from, to) in [(&about, "inf"), (tmp, "pcm")] {
            if std::fs::rename(from, dir.join(format!("{key}.{to}"))).is_err() {
                let _ = std::fs::remove_file(from);
            }
        }
        for _ in 0..40 {
            if let Some(p) = open(key) {
                return Ok(p);
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        Err("can't read the sound back".to_string())
    }
}

impl Drop for Maker {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.tmp);
    }
}

/// A sound of the folder, if it is there and whole.
fn open(key: &str) -> Option<Pcm> {
    let dir = folder();
    let b = std::fs::read(dir.join(format!("{key}.inf"))).ok()?;
    let mut r = b.strip_prefix(b"HSND3")?;
    let mut take = |n: usize| {
        let (a, rest) = r.split_at_checked(n)?;
        r = rest;
        Some(a)
    };
    let frames = u64::from_le_bytes(take(8)?.try_into().ok()?);
    let channels = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
    let floats = |b: &[u8]| b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect::<Vec<_>>();
    let f = floats(take(20)?);
    let n = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
    let noise = floats(take(n * 4)?);
    let tone = floats(take(n * 4)?);
    let peaks = r.to_vec();
    let path = dir.join(format!("{key}.pcm"));
    let file = File::open(&path).ok()?;
    if !(1..=2).contains(&channels) || file.metadata().ok()?.len() != frames * 4 * channels as u64 {
        return None;
    }
    // Used now: it goes last when there is too much.
    for used in [&path, &dir.join(format!("{key}.inf"))] {
        if let Ok(w) = File::options().append(true).open(used) {
            let _ = w.set_modified(std::time::SystemTime::now());
        }
    }
    Some(Pcm { file, path, frames, channels, heard: Heard { peaks, noise, tone, hum: (f[0], f[1]), lufs: f[2], range: f[3], peak: f[4] } })
}

/// Reads any media file with FFmpeg.
fn convert(path: &str, out: &mut Maker, progress: &Progress) -> Result<(), String> {
    let input = halos_media::packed::ffmpeg_input(path);
    let info = halos_media::ffmpeg::command("ffprobe").args(["-v", "error", "-select_streams", "a:0", "-show_entries", "stream=channels:format=duration", "-of", "default=nw=1", &input]).stdout(Stdio::piped()).output().map_err(|e| format!("FFmpeg can't start: {e}"))?;
    let info = String::from_utf8_lossy(&info.stdout).into_owned();
    let get = |k: &str| info.lines().find_map(|l| l.strip_prefix(k)).and_then(|v| v.trim().parse::<f64>().ok());
    let Some(channels) = get("channels=") else { return Err(format!("{} has no sound", short(path))) };
    out.channels = if channels == 1.0 { 1 } else { 2 };
    let all = get("duration=").unwrap_or(0.0) * RATE as f64;
    let ch = out.channels;
    let mut child = halos_media::ffmpeg::command("ffmpeg")
        .args(["-v", "error", "-i", &input, "-map", "0:a:0", "-vn", "-ac", &ch.to_string(), "-af", "aresample=48000:resampler=swr:filter_size=64:cutoff=0.97", "-ar", "48000", "-f", "f32le", "-"])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("FFmpeg can't start: {e}"))?;
    let mut pipe = child.stdout.take().ok_or("no pipe")?;
    let mut bytes = vec![0u8; 1 << 18];
    let mut held = 0;
    let mut x: Vec<S> = Vec::new();
    loop {
        let n = pipe.read(&mut bytes[held..]).map_err(|e| e.to_string())?;
        held += n;
        let whole = held - held % (4 * ch);
        x.clear();
        x.extend(bytes[..whole].chunks_exact(4 * ch).map(|c| {
            let f = |c: &[u8]| {
                let v = f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
                if v.is_finite() { v } else { 0.0 }
            };
            let l = f(c);
            [l, if ch == 2 { f(&c[4..]) } else { l }]
        }));
        if let Err(e) = out.write(&x) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        bytes.copy_within(whole..held, 0);
        held -= whole;
        if all > 0.0 {
            progress.set(out.frames as f64 / all);
        }
        if n == 0 {
            break;
        }
    }
    let _ = child.wait();
    if out.frames == 0 { Err(format!("{} has no sound", short(path))) } else { Ok(()) }
}

/// Samples made here, kept in the folder under their own hash.
pub fn held(x: &[S]) -> Result<Arc<Pcm>, String> {
    let bytes: Vec<u8> = x.as_flattened().iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut m = Maker::new(&hash(&[&bytes]))?;
    m.write(x)?;
    Ok(Arc::new(m.finish()?))
}

/// The same, listened to anew each time.
#[cfg(test)]
pub fn keep(x: &[S]) -> Arc<Pcm> {
    let bytes: Vec<u8> = x.as_flattened().iter().flat_map(|v| v.to_le_bytes()).collect();
    // Listened to anew each time: how it listens is being tested too.
    static N: AtomicU32 = AtomicU32::new(0);
    let key = format!("test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)) + &hash(&[&bytes]);
    let mut m = Maker::new(&key).unwrap();
    m.write(x).unwrap();
    Arc::new(m.finish().unwrap())
}

/// The same as a file of its own.
#[cfg(test)]
pub fn as_file(x: &[S]) -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    std::fs::create_dir_all(folder()).unwrap();
    let f = folder().join(format!("file-{}-{}.wav", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    crate::wav::save(&f, x, crate::wav::Bits::F32).unwrap();
    f.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::noise;
    use crate::filters::tests::{at_hz, tone};

    /// As the app and an AI's Halos do: each has its own list of what it is making.
    #[test]
    fn two_programs_can_make_the_same_sound_at_once() {
        let key = format!("both-{}", std::process::id());
        let x: Vec<S> = tone(440.0, 0.5, 48000);
        std::thread::scope(|sc| {
            for who in 0..6 {
                let (key, x) = (&key, &x);
                sc.spawn(move || {
                    for _ in 0..20 {
                        let mut m = Maker::new(key).unwrap();
                        // Its own process has its own unfinished file.
                        let tmp = folder().join(format!("{key}.p{who}.tmp"));
                        drop(m.out.take());
                        m.out = Some(BufWriter::new(File::create(&tmp).unwrap()));
                        m.tmp = tmp;
                        m.write(x).unwrap();
                        let p = m.finish().unwrap();
                        let mut y = vec![[0.0; 2]; x.len()];
                        p.read(0, &mut y);
                        assert!(y == *x);
                    }
                });
            }
        });
    }

    #[test]
    fn a_file_is_read_exactly_from_any_moment() {
        let dir = std::env::temp_dir().join(format!("halos-pcm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("tone.wav");
        crate::tone_wav(&wav, 3.0, 0.5);
        let p = store().media_now(&wav.to_string_lossy()).unwrap();
        assert_eq!((p.frames, p.channels), (144000, 2));
        let want = |i: i64| if (0..144000).contains(&i) { (((i as f32 / 48000.0 * 440.0 * std::f32::consts::TAU).sin() * 0.5 * 32767.0) as i16) as f32 / 32768.0 } else { 0.0 };
        for at in [-10, 0, 77777, 143990] {
            let mut b = vec![[9.0; 2]; 40];
            p.read(at, &mut b);
            for (i, s) in b.iter().enumerate() {
                assert!((s[0] - want(at + i as i64)).abs() < 2e-4, "{at}+{i}: {} for {}", s[0], want(at + i as i64));
            }
            p.read_back(at + 39, &mut b);
            assert!((b[0][1] - want(at + 39)).abs() < 2e-4);
        }
        assert!((p.heard.peaks.len() as i64 - 563).abs() <= 1 && (p.peak_between(1.0, 1.1) - 0.5).abs() < 0.01);
        assert!((p.heard.peak + 6.0).abs() < 0.1);
        // Moved: known by what is in it, not read again.
        let moved = dir.join("other name.wav");
        std::fs::rename(&wav, &moved).unwrap();
        assert!(matches!(store().media(&moved.to_string_lossy()), State::Ready(q) if Arc::ptr_eq(&p, &q)));
        assert!(matches!(store().media("C:/nowhere.wav"), State::Failed(e) if e == "nowhere.wav is missing"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tape_speed_moves_the_pitch_and_nothing_folds_back() {
        let p = keep(&tone(1000.0, 0.5, 96000));
        let (mut out, mut room) = (vec![[0.0; 2]; 24000], Vec::new());
        p.read_tape(1000.5, 1.5, &mut out, &mut room);
        assert!((at_hz(&out, 1500.0) - 0.5).abs() < 0.01, "{}", at_hz(&out, 1500.0));
        p.read_tape(90000.0, -0.5, &mut out, &mut room);
        assert!((at_hz(&out, 500.0) - 0.5).abs() < 0.01);
        // 20 kHz played twice as fast is past hearing: it must go, not come back as 8 kHz.
        let p = keep(&tone(20000.0, 0.5, 96000));
        p.read_tape(100.0, 2.0, &mut out, &mut room);
        assert!(at_hz(&out, 8000.0) < 0.005, "{}", at_hz(&out, 8000.0));
    }

    /// Talking with pauses over hiss and a 50 Hz hum.
    #[test]
    fn noise_and_hum_are_heard_under_the_talking() {
        let n = 48000 * 12;
        let hiss = 0.004;
        let x: Vec<S> = (0..n)
            .map(|i| {
                let t = i as f64 / 48000.0;
                let talk = if t % 2.0 < 1.3 { 0.3 * (t * 180.0 * std::f64::consts::TAU).sin() * (0.6 + 0.4 * (t * 5.0 * std::f64::consts::TAU).sin()) } else { 0.0 };
                let hum: f64 = (1..=5).map(|h| 0.006 / h as f64 * (t * 50.0 * h as f64 * std::f64::consts::TAU).sin()).sum();
                [(talk + hum) as f32 + hiss * noise(i as u64); 2]
            })
            .collect();
        let p = keep(&x);
        assert!((p.heard.hum.0 - 50.0).abs() < 0.25 && p.heard.hum.1 > 8.0, "{:?}", p.heard.hum);
        // Even noise of ±0.004 is 0.0023 RMS, spread over the bins.
        let hiss_bin = db(p.heard.noise[600..800].iter().sum::<f32>().sqrt() / 200f32.sqrt());
        let want = db(0.0023 * (1.0f32 / 1024.0 * 3.0).sqrt());
        assert!((hiss_bin - want).abs() < 2.5, "{hiss_bin} for {want}");
        assert!(p.heard.tone[8] > p.heard.noise[8] * 1000.0, "the voice isn't in the noise");
        assert!((p.heard.lufs + 14.0).abs() < 6.0, "{}", p.heard.lufs);
        let clean = keep(&tone(300.0, 0.4, 48000 * 6));
        assert_eq!(clean.heard.hum.1, 0.0, "a note isn't hum");
    }
}
