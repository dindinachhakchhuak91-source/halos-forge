//! Measures the mix and listens for what is wrong, silent or in time.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use halos_core::Id;
use halos_core::sound::{Kind, MarkKind, Said, SoundEdit, SoundEffect, SoundMark};
use halos_core::sound_fx::effect_named;

use crate::derive::Media;
use crate::filters::{RATE, S, SR, db};
use crate::fx::Fx;
use crate::pcm::{PEAK, Pcm, Progress, store};
use crate::repair::{Breaths, Declick, Pops};
use crate::spectrum::{hann, plan};
use crate::studio::Studio;

/// Lets a long piece of work be stopped, and says how far it is.
#[derive(Clone, Default)]
pub struct Work {
    pub progress: Progress,
    stop: Arc<AtomicBool>,
}

impl Work {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    /// Says how far it is; an error if it was told to stop.
    pub fn at(&self, v: f64) -> Result<(), String> {
        self.progress.set(v);
        if self.stop.load(Ordering::Acquire) { Err("Stopped".into()) } else { Ok(()) }
    }
}

/// What a finished sound measures.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Numbers {
    pub secs: f64,
    /// All of it, and the loudest three seconds, in LUFS (-70 = silence).
    pub lufs: f32,
    pub loudest: f32,
    /// Between quiet and loud parts, in LU.
    pub range: f32,
    /// Its highest peak, also between the samples, in dB.
    pub peak: f32,
    pub rms: f32,
    /// The quietest it gets, in dB.
    pub noise: f32,
    /// Samples at the limit.
    pub cut: u64,
    /// How far from the middle it swings, in percent.
    pub off_center: f32,
    /// How much the sides go together: -1 (cancel) to 1.
    pub together: f32,
    /// Loudness over three seconds, at every second.
    pub line: Vec<f32>,
}

/// Measures a sound that comes in pieces.
pub struct Meter {
    r: ebur128::EbuR128,
    n: u64,
    side: [f64; 5],
    cut: u64,
    quiet: Vec<f32>,
    piece: (f64, usize),
    line: Vec<f32>,
    loudest: f32,
}

impl Default for Meter {
    fn default() -> Self {
        use ebur128::Mode;
        Meter { r: ebur128::EbuR128::new(2, RATE, Mode::I | Mode::S | Mode::LRA | Mode::TRUE_PEAK).expect("a plain rate"), n: 0, side: [0.0; 5], cut: 0, quiet: Vec::new(), piece: (0.0, 0), line: Vec::new(), loudest: -70.0 }
    }
}

impl Meter {
    pub fn hear(&mut self, x: &[S]) {
        // A tenth of a second at a time, for the loudness as it goes.
        for x in x.chunks(RATE as usize / 10) {
            let _ = self.r.add_frames_f32(x.as_flattened());
            for s in x {
                let (a, b) = (s[0] as f64, s[1] as f64);
                self.side[0] += a * a;
                self.side[1] += b * b;
                self.side[2] += a * b;
                self.side[3] += a;
                self.side[4] += b;
                self.piece.0 += (a * a + b * b) / 2.0;
                self.piece.1 += 1;
                self.cut += (s[0].abs() >= 0.9999 || s[1].abs() >= 0.9999) as u64;
                if self.piece.1 == RATE as usize * 2 / 5 {
                    self.quiet.push(db((self.piece.0 / self.piece.1 as f64).sqrt() as f32));
                    self.piece = (0.0, 0);
                }
            }
            self.n += x.len() as u64;
            let l = self.r.loudness_shortterm().map_or(-70.0, |v| (v as f32).max(-70.0));
            self.loudest = self.loudest.max(l);
            while (self.line.len() as u64) < self.n / RATE as u64 {
                self.line.push(l);
            }
        }
    }

    pub fn done(self) -> Numbers {
        let n = self.n.max(1) as f64;
        let ok = |v: Result<f64, ebur128::Error>, d: f64| v.unwrap_or(d) as f32;
        let peak = (0..2).map(|c| self.r.true_peak(c).unwrap_or(0.0)).fold(0.0, f64::max);
        let [a, b, ab, da, dt] = self.side;
        Numbers {
            secs: self.n as f64 / RATE as f64,
            lufs: ok(self.r.loudness_global(), -70.0).max(-70.0),
            loudest: self.loudest,
            range: ok(self.r.loudness_range(), 0.0),
            peak: db(peak as f32).max(-120.0),
            rms: db((((a + b) / 2.0 / n) as f32).sqrt()).max(-120.0),
            noise: self.quiet.iter().copied().filter(|q| *q > -96.0).fold(f32::NAN, f32::min).max(-120.0),
            cut: self.cut,
            off_center: ((da.abs().max(dt.abs()) / n) * 100.0) as f32,
            together: if a > 0.0 && b > 0.0 { (ab / (a * b).sqrt()) as f32 } else { 1.0 },
            line: self.line,
        }
    }
}

/// Finds how much louder something must get to come out at `goal` LUFS, when a limiter
/// takes some of it away again. `hear` says how loud it is with a gain; `most` is as far as
/// it may go. Returns the gain, and how loud it is with it.
pub fn reach(goal: f32, start: f32, most: f32, mut hear: impl FnMut(f32) -> Result<f32, String>) -> Result<(f32, f32), String> {
    let mut gain = start.min(most);
    let mut now = hear(gain)?;
    let mut slope = 1.0;
    for _ in 0..6 {
        if (now - goal).abs() < 0.08 || now < -69.0 {
            break;
        }
        // The more it is held back, the less a decibel more brings.
        let next = (gain + ((goal - now) / slope).clamp(-12.0, 6.0)).min(most);
        if (next - gain).abs() < 0.02 {
            break;
        }
        let l = hear(next)?;
        slope = ((l - now) / (next - gain)).clamp(0.2, 1.0);
        (gain, now) = (next, l);
    }
    Ok((gain, now))
}

/// Works out the mix (or from second `range.0` to `range.1` of it) and measures it.
pub fn mix(doc: &SoundEdit, files: &Media, range: Option<(f64, f64)>, work: &Work) -> Result<Numbers, String> {
    let mut m = Meter::default();
    render(doc, files, range, work, |x| {
        m.hear(x);
        Ok(())
    })?;
    Ok(m.done())
}

/// Works out the mix as fast as it goes, a piece at a time.
pub fn render(doc: &SoundEdit, files: &Media, range: Option<(f64, f64)>, work: &Work, mut out: impl FnMut(&[S]) -> Result<(), String>) -> Result<(), String> {
    let (a, b) = range.unwrap_or((0.0, 0.0));
    let mut s = Studio::ready(doc, files, a)?;
    let from = s.pos();
    // All of it, with what still rings at the end.
    let end = if range.is_some() { (b * RATE as f64).round() as i64 } else { s.end().max((doc.length() * RATE as f64) as i64) };
    let mut buf = vec![[0.0; 2]; 4096];
    let last = if range.is_some() { end } else { (doc.length() * RATE as f64).round() as i64 };
    // Silence after the last sound is only part of it when something is still heard after.
    let mut still: Vec<S> = Vec::new();
    while s.pos() < end {
        let after = s.pos() >= last;
        let to = if after { end } else { last.min(end) };
        let n = ((to - s.pos()) as usize).min(4096);
        s.render(&mut buf[..n]);
        work.at((s.pos() - from) as f64 / (end - from).max(1) as f64)?;
        if after && buf[..n].iter().all(|s| s[0].abs().max(s[1].abs()) < 1e-5) {
            still.extend(&buf[..n]);
            if still.len() > RATE as usize / 2 {
                break;
            }
            continue;
        }
        if !still.is_empty() {
            out(&std::mem::take(&mut still))?;
        }
        out(&buf[..n])?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------
// What is wrong

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trouble {
    Distorted,
    Hum,
    Noise,
    Clicks,
    Pops,
    Breaths,
    SidesCancel,
    OneSide,
    OffCenter,
    /// The finished mix goes over the top.
    TooLoud,
}

impl Trouble {
    /// What it is, and in a few words more.
    pub fn name(self) -> (&'static str, &'static str) {
        match self {
            Trouble::Distorted => ("Distorted", "Recorded too loud: the peaks are cut off"),
            Trouble::Hum => ("Hum", "A low buzz from the power"),
            Trouble::Noise => ("Noisy", "The noise is close to the voice"),
            Trouble::Clicks => ("Clicks", "Clicks and mouth noises"),
            Trouble::Pops => ("Pops", "Bursts of air on P and B"),
            Trouble::Breaths => ("Loud breaths", "Between the words"),
            Trouble::SidesCancel => ("Sides cancel", "It disappears on a phone's one speaker"),
            Trouble::OneSide => ("One side is empty", "Only heard in one ear"),
            Trouble::OffCenter => ("Off center", "The wave isn't around the middle"),
            Trouble::TooLoud => ("Too loud", "The mix goes over the top"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub what: Trouble,
    pub track: Option<Id>,
    pub sound: Option<Id>,
    /// Every place it is heard, in seconds of the edit.
    pub places: Vec<f64>,
}

/// What is wrong with a file, in seconds of the file.
#[derive(Default, Debug)]
pub struct Flaws {
    pub cut: Vec<f64>,
    pub clicks: Vec<f64>,
    pub pops: Vec<f64>,
    pub breaths: Vec<f64>,
    /// 1: only the left has sound, 2: only the right.
    pub one_side: usize,
    pub cancel: bool,
    pub off_center: bool,
}

/// Where `fx` takes something away: the places of `x` it changed by more than `far` tells.
struct Finder<F: Fx> {
    fx: F,
    late: Vec<S>,
    buf: Vec<S>,
    far: fn(&F, &[S], &[S]) -> bool,
    found: Vec<f64>,
}

const HOP: usize = 480;

impl<F: Fx> Finder<F> {
    fn new(fx: F, far: fn(&F, &[S], &[S]) -> bool) -> Self {
        let n = fx.delay();
        Finder { fx, late: vec![[0.0; 2]; n], buf: Vec::new(), far, found: Vec::new() }
    }

    /// `x` is one hop, from sample `pos`.
    fn hear(&mut self, pos: i64, x: &[S], apart: f64) {
        self.buf.clear();
        self.buf.extend(x);
        self.fx.run(pos, &mut self.buf);
        self.late.extend(x);
        if (self.far)(&self.fx, &self.late[..HOP], &self.buf) {
            let t = (pos - self.fx.delay() as i64) as f64 / RATE as f64;
            if t >= 0.0 && self.found.last().is_none_or(|l| t - l > apart) {
                self.found.push(t);
            }
        }
        self.late.drain(..HOP);
    }
}

/// Whether peaks were cut off: the wave runs up fast and then stands still at the top. A
/// real peak, however low, bends on its way there.
fn flat_tops(x: &[f32]) -> bool {
    let top = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if top < 0.2 {
        return false;
    }
    let mut found = 0;
    let mut i = 2;
    while i + 3 < x.len() {
        let still = |k: usize| (x[k + 1] - x[k]).abs() < top * 0.0015;
        if x[i].abs() > top * 0.97 && (x[i] - x[i - 1]).abs().max((x[i - 1] - x[i - 2]).abs()) > top * 0.01 && still(i) && still(i + 1) {
            found += 1;
            i += 3;
        }
        i += 1;
    }
    found >= 2
}

fn level(x: &[S]) -> f32 {
    (x.iter().map(|s| (s[0] * s[0] + s[1] * s[1]) / 2.0).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// Listens to a whole file once; `talks`: it is a voice.
pub fn flaws(p: &Pcm, talks: bool, work: &Work) -> Result<Arc<Flaws>, String> {
    static KNOWN: OnceLock<Mutex<HashMap<(std::path::PathBuf, bool), Arc<Flaws>>>> = OnceLock::new();
    let known = KNOWN.get_or_init(Default::default);
    let key = (p.path.clone(), talks);
    if let Some(f) = known.lock().unwrap().get(&key) {
        return Ok(f.clone());
    }
    let mut f = Flaws::default();
    let mut clicks = Finder::new(Declick::clicks(40.0, 3.0), |_, a, b| {
        // One that is heard: sharp, or far over what is around it.
        let off = a.iter().zip(b).map(|(a, b)| (a[0] - b[0]).abs().max((a[1] - b[1]).abs()));
        let (n, top) = off.fold((0, 0.0f32), |(n, m), v| (n + (v > 0.0) as usize, m.max(v)));
        top > 0.02 && top > level(a) * if n <= 14 { 1.2 } else { 2.9 }
    });
    let mut pops = Finder::new(Pops::new(50.0, 180.0), |p, _, _| p.caught());
    let mut breaths = Finder::new(Breaths::new(50.0, 18.0), |_, a, b| level(a) > 0.012 && level(b) < level(a) * 0.5);
    let (mut l, mut r, mut lr, mut dl, mut dr) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let mut buf = vec![[0.0; 2]; 4800];
    let mut mids = [Vec::new(), Vec::new()];
    let mut one = Vec::new();
    let mut at = 0i64;
    while at < p.frames as i64 + 9600 {
        p.read(at, &mut buf);
        for s in &buf {
            let (a, b) = (s[0] as f64, s[1] as f64);
            (l, r, lr, dl, dr) = (l + a * a, r + b * b, lr + a * b, dl + a, dr + b);
        }
        if at + 4800 <= p.frames as i64 {
            (0..2).for_each(|c| mids[c].push(buf.iter().map(|s| s[c]).sum::<f32>() / 4800.0));
        }
        for c in 0..p.channels.min(2) {
            one.clear();
            one.extend(buf.iter().map(|s| s[c]));
            let t = at as f64 / RATE as f64;
            if flat_tops(&one) && f.cut.last().is_none_or(|x| t - x > 1.0) {
                f.cut.push(t);
            }
        }
        if talks {
            for (i, x) in buf.chunks(HOP).enumerate() {
                let pos = at + (i * HOP) as i64;
                clicks.hear(pos, x, 0.5);
                pops.hear(pos, x, 0.5);
                breaths.hear(pos, x, 0.5);
            }
        }
        at += buf.len() as i64;
        work.at(at as f64 / p.frames.max(1) as f64)?;
    }
    f.clicks = clicks.found;
    f.pops = pops.found;
    f.breaths = breaths.found;
    let n = p.frames.max(1) as f64;
    if p.channels > 1 && l + r > 0.0 {
        let (a, b) = (db((l / n).sqrt() as f32), db((r / n).sqrt() as f32));
        // Forty decibels apart is not a stereo recording.
        f.one_side = if a > b + 40.0 && a > -60.0 { 1 } else if b > a + 40.0 && b > -60.0 { 2 } else { 0 };
        f.cancel = f.one_side == 0 && lr / (l * r).sqrt().max(1e-12) < -0.4;
    }
    // Off center all the time, also in the pauses: many voices lean to one side only while
    // they talk, which is how they sound.
    f.off_center = mids.iter_mut().zip([dl, dr]).any(|(m, d)| {
        m.iter_mut().for_each(|v| *v *= d.signum() as f32);
        m.sort_by(f32::total_cmp);
        d.abs() / n > 0.005 && m.get(m.len() / 10).is_some_and(|v| *v > 0.005)
    });
    let f = Arc::new(f);
    let mut k = known.lock().unwrap();
    if k.len() > 200 {
        k.clear();
    }
    k.insert(key, f.clone());
    Ok(f)
}

fn has(t: &halos_core::sound::SoundTrack, name: &str) -> bool {
    let k = effect_named(name);
    t.effects.iter().any(|e| e.on && Some(e.kind) == k)
}

/// What the track already does about it.
fn treated(t: &halos_core::sound::SoundTrack, what: Trouble) -> bool {
    let v = crate::voice::asked(&t.voice, &t.fixes);
    let voice = |k: usize| v.noise > 0.0 && v.remove[k];
    match what {
        Trouble::Distorted => has(t, "Fix Distortion"),
        Trouble::Hum => voice(1) || has(t, "Remove Hum"),
        Trouble::Noise => voice(0) && v.noise >= 30.0 || has(t, "Reduce Noise"),
        Trouble::Clicks => voice(8) || has(t, "Remove Clicks"),
        Trouble::Pops => voice(9) || has(t, "Remove Pops"),
        Trouble::Breaths => voice(11) || has(t, "Remove Breaths"),
        Trouble::SidesCancel | Trouble::OneSide => false,
        Trouble::OffCenter => has(t, "Filter") || has(t, "Remove Wind"),
        Trouble::TooLoud => false,
    }
}

/// Listens to every sound for what is wrong with it. `numbers`: the mix, if it is measured.
pub fn problems(doc: &SoundEdit, files: &Media, numbers: Option<&Numbers>, work: &Work) -> Result<Vec<Problem>, String> {
    let mut out = Vec::new();
    // Every file once, side by side.
    let mut need: Vec<(Id, bool)> = doc.tracks.iter().flat_map(|t| t.sounds.iter().map(|s| (s.media, t.kind == Kind::Voice))).collect();
    need.sort();
    need.dedup();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let known: Mutex<HashMap<(Id, bool), (Arc<Pcm>, Arc<Flaws>)>> = Mutex::default();
    let failed: Mutex<Option<String>> = Mutex::default();
    std::thread::scope(|sc| {
        for _ in 0..need.len().min(4) {
            sc.spawn(|| {
                while let Some(k) = need.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let Some(path) = files.get(&k.0) else { continue };
                    let own = Work { progress: Progress::default(), stop: work.stop.clone() };
                    match store().media_now(path).and_then(|p| flaws(&p, k.1, &own).map(|f| (p, f))) {
                        Ok(x) => {
                            let mut m = known.lock().unwrap();
                            m.insert(*k, x);
                            work.progress.set(m.len() as f64 / need.len() as f64);
                        }
                        Err(e) => *failed.lock().unwrap() = Some(e),
                    }
                }
            });
        }
    });
    if let Some(e) = failed.into_inner().unwrap() {
        return Err(e);
    }
    let known = known.into_inner().unwrap();
    for t in &doc.tracks {
        for s in t.sounds.iter().filter(|s| !s.muted) {
            let Some((p, f)) = known.get(&(s.media, t.kind == Kind::Voice)) else { continue };
            let (a, b) = (s.offset, s.offset + s.len * s.rate());
            let places = |v: &[f64]| {
                let mut v: Vec<f64> = v.iter().filter(|x| (a..b).contains(*x)).map(|x| s.heard_at(*x)).collect();
                v.sort_by(f64::total_cmp);
                v
            };
            let mut say = |what: Trouble, places: Vec<f64>| {
                if !places.is_empty() && !treated(t, what) {
                    out.push(Problem { what, track: Some(t.id), sound: Some(s.id), places });
                }
            };
            say(Trouble::Distorted, places(&f.cut));
            let whole = |on: bool| if on { vec![s.start] } else { Vec::new() };
            say(Trouble::Hum, whole(p.heard.hum.1 > 6.0));
            let loud = db((p.heard.tone.iter().skip(2).sum::<f32>() / 1.5).sqrt());
            // Pauses that are truly silent have no noise in them, whatever fades into them.
            let floor = p.floor_db().min(pause_peak(p) - 6.0);
            say(Trouble::Noise, whole(t.kind == Kind::Voice && floor > -62.0 && loud - floor < 32.0));
            say(Trouble::Clicks, places(&f.clicks));
            say(Trouble::Pops, places(&f.pops));
            say(Trouble::Breaths, places(&f.breaths));
            say(Trouble::OneSide, whole(f.one_side > 0 && s.sides == 0 && !t.mono));
            say(Trouble::SidesCancel, whole(f.cancel && s.sides != 1 && s.sides != 2));
            say(Trouble::OffCenter, whole(f.off_center));
        }
    }
    if let Some(n) = numbers.filter(|n| n.peak > -0.1) {
        out.push(Problem { what: Trouble::TooLoud, track: None, sound: None, places: vec![n.line.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(0.0, |m| m.0 as f64)] });
    }
    // The same on several sounds of a track is one thing to fix.
    let mut all: Vec<Problem> = Vec::new();
    for p in out {
        match all.iter_mut().find(|q| q.what == p.what && q.track == p.track && !matches!(p.what, Trouble::OneSide | Trouble::SidesCancel)) {
            Some(q) => q.places.extend(p.places),
            None => all.push(p),
        }
    }
    all.iter_mut().for_each(|p| p.places.sort_by(f64::total_cmp));
    all.sort_by(|a, b| a.places[0].total_cmp(&b.places[0]));
    Ok(all)
}

/// Does what helps against it. False if there is nothing to do it to.
pub fn fix(doc: &mut SoundEdit, p: &Problem, files: &Media) -> bool {
    if p.what == Trouble::TooLoud {
        let k = effect_named("Limiter").expect("it is in the list");
        match doc.master.effects.iter_mut().find(|e| e.kind == k) {
            Some(e) => {
                e.on = true;
                e.values[0] = e.values[0].min(-1.0);
            }
            None => {
                let mut e = SoundEffect::new(k);
                e.values = vec![-1.0, 0.0, 80.0];
                doc.master.effects.push(e);
            }
        }
        return true;
    }
    let Some(i) = p.track.and_then(|t| doc.track_index(t)) else { return false };
    let hum = p.sound.and_then(|s| doc.sound(s)).and_then(|s| files.get(&s.media)).and_then(|f| store().media_now(f).ok()).map_or((50.0, 30.0), |p| p.heard.hum);
    let sides = p.sound.and_then(|s| doc.sound(s)).and_then(|s| files.get(&s.media)).and_then(|f| store().media_now(f).ok()).and_then(|x| flaws(&x, doc.tracks[i].kind == Kind::Voice, &Work::default()).ok()).map_or(1, |f| f.one_side.max(1));
    let t = &mut doc.tracks[i];
    let mut effect = |name: &str, first: bool, set: &[(usize, f32)]| {
        let mut e = SoundEffect::new(effect_named(name).expect("it is in the list"));
        set.iter().for_each(|(k, v)| e.values[*k] = *v);
        t.effects.retain(|o| o.kind != e.kind);
        // Repairs go before what changes the sound.
        t.effects.insert(if first { 0 } else { t.effects.iter().take_while(|e| e.info().group == "Repair").count() }, e);
    };
    match p.what {
        Trouble::Distorted => effect("Fix Distortion", true, &[(0, -12.0), (1, 100.0)]),
        Trouble::OffCenter => effect("Filter", true, &[(0, 20.0), (1, 20000.0), (2, 0.0)]),
        Trouble::SidesCancel | Trouble::OneSide => match p.sound.and_then(|s| doc.sound_mut(s)) {
            Some(s) => s.sides = sides,
            None => return false,
        },
        w if t.kind == Kind::Voice => {
            let k = match w {
                Trouble::Hum => 1,
                Trouble::Clicks => 8,
                Trouble::Pops => 9,
                Trouble::Breaths => 11,
                _ => 0,
            };
            if t.voice.noise == 0.0 || !t.voice.after {
                // Only what was asked for: the other noises stay as they were heard.
                let on = [k == 0, k == 1 || k == 0];
                t.voice.remove = [false; 12];
                t.voice.remove[..2].copy_from_slice(&on);
                t.voice.after = true;
            }
            t.voice.remove[k] = true;
            t.voice.noise = t.voice.noise.max(if k == 0 { 70.0 } else { 45.0 });
        }
        Trouble::Hum => effect("Remove Hum", false, &[(0, hum.0), (1, (hum.1 + 10.0).clamp(20.0, 60.0))]),
        Trouble::Noise => effect("Reduce Noise", false, &[(0, 18.0)]),
        Trouble::Clicks => effect("Remove Clicks", false, &[]),
        Trouble::Pops => effect("Remove Pops", false, &[]),
        Trouble::Breaths => effect("Remove Breaths", false, &[]),
        Trouble::TooLoud => {}
    }
    true
}

// ---------------------------------------------------------------------------------
// Silence

/// The parts of a file from `a` to `b` that are quieter than `below` dB for `longer`
/// seconds, less `keep` at each side. In seconds of the file.
pub fn silences(p: &Pcm, a: f64, b: f64, below: f32, longer: f64, keep: f64) -> Vec<(f64, f64)> {
    let step = PEAK as f64 / RATE as f64;
    let top = 10f32.powf(below / 20.0);
    let (i, j) = ((a / step).floor().max(0.0) as usize, ((b / step).ceil() as usize).min(p.heard.peaks.len()));
    let mut out = Vec::new();
    let mut from: Option<f64> = None;
    let mut loud = 0;
    for k in i..=j {
        let t = (k as f64 * step).clamp(a, b);
        let over = k == j || (p.heard.peaks[k] as f32 / 255.0).powi(2) > top;
        // A single click doesn't end a silence.
        loud = if over { loud + 1 } else { 0 };
        if !over {
            from.get_or_insert(t);
        } else if (k == j || loud >= 3)
            && let Some(x) = from.take()
        {
            let end = if k == j { t } else { t - 2.0 * step };
            // At the ends there is nothing to keep it from.
            let (y, z) = (if x <= a + step { x } else { x + keep }, if end >= b - step { end } else { end - keep });
            if end - x >= longer && z - y > 0.02 {
                out.push((y, z));
            }
        }
    }
    out
}

/// How high the wave goes in its quietest tenth, in dB.
fn pause_peak(p: &Pcm) -> f32 {
    let mut v = p.heard.peaks.clone();
    v.sort_unstable();
    2.0 * db(v.get(v.len() / 10).copied().unwrap_or(0) as f32 / 255.0)
}

/// How quiet the pauses of a recording are: a good place to start for `below`.
pub fn quiet_level(p: &Pcm) -> f32 {
    let mut v: Vec<u8> = p.heard.peaks.clone();
    v.sort_unstable();
    let at = |q: f64| 2.0 * db(v.get((v.len() as f64 * q) as usize).copied().unwrap_or(0).max(1) as f32 / 255.0);
    // Between the pauses and the words, nearer to the pauses.
    (at(0.1) + (at(0.8) - at(0.1)) * 0.35).clamp(-65.0, -15.0).round()
}

// ---------------------------------------------------------------------------------
// The beat

#[derive(Clone, Debug, PartialEq)]
pub struct Beats {
    pub tempo: f32,
    /// Every beat, in seconds.
    pub at: Vec<f64>,
    /// How sure, 0 to 1.
    pub sure: f32,
}

/// How much starts at every hundredth of a second, in a few bands (as ears hear loudness).
fn starts(p: &Pcm, a: f64, b: f64) -> Vec<f32> {
    const N: usize = 1024;
    let (fwd, _) = plan(N);
    let w = hann(N);
    let mut spec = fwd.make_output_vec();
    let mut was = [0.0f32; 24];
    let mut buf = vec![[0.0; 2]; N];
    let mut x = vec![0.0; N];
    let n = ((b - a) * 100.0) as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        p.read(((a + i as f64 / 100.0) * RATE as f64) as i64 - N as i64 / 2, &mut buf);
        x.iter_mut().zip(&buf).zip(&w).for_each(|((x, s), w)| *x = (s[0] + s[1]) / 2.0 * w);
        let _ = fwd.process(&mut x, &mut spec);
        let mut sum = 0.0;
        for (k, was) in was.iter_mut().enumerate() {
            // From 40 Hz to 12 kHz.
            let edge = |k: usize| (40.0 * 300f32.powf(k as f32 / 24.0) / SR * N as f32) as usize;
            let (lo, hi) = (edge(k), edge(k + 1).max(edge(k) + 1));
            let e = spec[lo..hi].iter().map(|c| c.norm()).sum::<f32>();
            let l = (1.0 + 10.0 * e).ln();
            sum += (l - *was).max(0.0);
            *was = l;
        }
        out.push(sum);
    }
    // Less what is always there around it.
    let mean: Vec<f32> = (0..n).map(|i| { let (a, b) = (i.saturating_sub(30), (i + 30).min(n)); out[a..b].iter().sum::<f32>() / (b - a) as f32 }).collect();
    out.iter_mut().zip(mean).for_each(|(o, m)| *o = (*o - m).max(0.0));
    if let Some(o) = out.first_mut() {
        *o = 0.0;
    }
    out
}

/// Finds the beat of a file from second `a` to `b` (after Ellis, "Beat Tracking by Dynamic
/// Programming").
pub fn beats(p: &Pcm, a: f64, b: f64) -> Option<Beats> {
    let b = b.min(p.secs()).min(a + 600.0);
    if b - a < 3.0 {
        return None;
    }
    let o = starts(p, a, b);
    let n = o.len();
    let mean = o.iter().sum::<f32>() / n as f32;
    let var = o.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / n as f32;
    if var < 1e-6 {
        return None;
    }
    let lag = |l: f32| {
        // Between two lags, in a straight line.
        let (i, f) = (l as usize, l.fract());
        let c = |l: usize| (l..n).map(|k| (o[k] - mean) * (o[k - l] - mean)).sum::<f32>() / ((n - l).max(1) as f32 * var);
        c(i) * (1.0 - f) + if f > 0.0 { c(i + 1) * f } else { 0.0 }
    };
    let all: Vec<f32> = (0..(n - 1).min(1000)).map(|l| lag(l as f32)).collect();
    let get = |l: f32| {
        let i = l as usize;
        if i + 1 < all.len() { all[i] + (all[i + 1] - all[i]) * l.fract() } else { 0.0 }
    };
    // Every tempo, with what comes two and four beats later, and near what people tap.
    let score = |bpm: f32| {
        let l = 6000.0 / bpm;
        let near = (-0.5 * ((bpm / 115.0).log2() / 0.9).powi(2)).exp();
        (get(l) + 0.5 * get(l * 2.0) + 0.25 * get(l * 4.0)) * near
    };
    let mut best = (f32::MIN, 120.0);
    let mut t = 50.0;
    while t < 210.0 {
        best = if score(t) > best.0 { (score(t), t) } else { best };
        t += 0.25;
    }
    let sure = get(6000.0 / best.1).clamp(0.0, 1.0);
    let gap = 6000.0 / best.1;
    // The beats: each on a start, and about one gap after the one before.
    let top = o.iter().copied().fold(0.0, f32::max).max(1e-6);
    let mut sum = vec![0.0f32; n];
    let mut back = vec![usize::MAX; n];
    for i in 0..n {
        let (from, to) = (i.saturating_sub((gap * 2.0) as usize), i.saturating_sub((gap * 0.5) as usize));
        let mut m = (0.0, usize::MAX);
        for j in from..to {
            let v = sum[j] - 8.0 * ((i - j) as f32 / gap).ln().powi(2);
            if v > m.0 {
                m = (v, j);
            }
        }
        sum[i] = o[i] / top + m.0;
        back[i] = m.1;
    }
    let mut i = (n - (gap as usize).min(n)..n).max_by(|a, b| sum[*a].total_cmp(&sum[*b]))?;
    let mut at = vec![a + i as f64 / 100.0];
    while back[i] != usize::MAX {
        i = back[i];
        at.push(a + i as f64 / 100.0);
    }
    at.reverse();
    // Every other one much softer: those are between the beats.
    if best.1 > 100.0 && at.len() > 8 {
        let strong = |t: f64| { let k = ((t - a) * 100.0) as usize; o[k.saturating_sub(2)..(k + 3).min(n)].iter().copied().fold(0.0, f32::max) };
        let mut half = [0.0f32; 2];
        at.iter().enumerate().for_each(|(k, t)| half[k % 2] += strong(*t));
        let (lo, hi) = (half[0].min(half[1]), half[0].max(half[1]));
        if lo < hi * 0.6 {
            let keep = (half[1] > half[0]) as usize;
            let mut k = 0;
            at.retain(|_| { k += 1; (k - 1) % 2 == keep });
        }
    }
    // The tempo from all of them: a straight line through the beats.
    let tempo = if at.len() >= 4 {
        let m = at.len() as f64;
        let (mx, my) = ((m - 1.0) / 2.0, at.iter().sum::<f64>() / m);
        let (mut u, mut v) = (0.0, 0.0);
        for (k, t) in at.iter().enumerate() {
            u += (k as f64 - mx) * (t - my);
            v += (k as f64 - mx).powi(2);
        }
        (60.0 / (u / v)) as f32
    } else {
        best.1
    };
    // Nearly a whole number of beats a minute was meant as one.
    let tempo = if (tempo - tempo.round()).abs() < 0.12 { tempo.round() } else { (tempo * 10.0).round() / 10.0 };
    Some(Beats { tempo, at, sure })
}

// ---------------------------------------------------------------------------------
// Lining up, chapters

/// How many seconds later `b` starts than `a`, when both recorded the same moment; and how
/// sure that is (0 to 1).
pub fn lined_up(a: &Pcm, b: &Pcm) -> Option<(f64, f32)> {
    let (x, y) = (starts(a, 0.0, a.secs().min(3600.0)), starts(b, 0.0, b.secs().min(3600.0)));
    let (at, peak, next) = correlate(&x, &y)?;
    // Twice as good as any other place is surely right.
    let sure = ((peak / next.max(1e-9) - 1.0) / 1.0).clamp(0.0, 1.0);
    let rough = at as f64 / 100.0;
    // Then to the sample, where both are loud, 25 ms around it.
    const N: usize = 1 << 17;
    let step = PEAK as f64 / RATE as f64;
    let both = (0..(a.secs() * 2.0) as usize)
        .map(|k| k as f64 / 2.0)
        .filter(|t| *t - rough >= 0.0 && t - rough + N as f64 / RATE as f64 <= b.secs().max(1.0) + 1.0)
        .max_by(|p, q| {
            let l = |t: f64| a.peak_between(t, t + 200.0 * step).min(b.peak_between(t - rough, t - rough + 200.0 * step));
            l(*p).total_cmp(&l(*q))
        })
        .unwrap_or(rough.max(0.0));
    let read = |p: &Pcm, t: f64| {
        let mut v = vec![[0.0; 2]; N];
        p.read((t * RATE as f64).round() as i64, &mut v);
        v.iter().map(|s| (s[0] + s[1]) / 2.0).collect::<Vec<f32>>()
    };
    let (x, y) = (read(a, both), read(b, both - rough));
    let fine = near(&x, &y, 1200);
    Some((((rough * RATE as f64).round() + fine as f64) / RATE as f64, sure))
}

/// Where `y` fits best in `x`: how many steps later, how well, and how well the next best.
fn correlate(x: &[f32], y: &[f32]) -> Option<(i64, f32, f32)> {
    if x.is_empty() || y.is_empty() {
        return None;
    }
    let n = (x.len() + y.len()).next_power_of_two().max(16);
    let (fwd, inv) = plan(n);
    let spec = |v: &[f32]| {
        let mut t = v.to_vec();
        t.resize(n, 0.0);
        let mut s = fwd.make_output_vec();
        let _ = fwd.process(&mut t, &mut s);
        s
    };
    let (p, q) = (spec(x), spec(y));
    let mut z: Vec<_> = p.iter().zip(&q).map(|(a, b)| a * b.conj()).collect();
    z[0].im = 0.0;
    z[n / 2].im = 0.0;
    let mut out = vec![0.0; n];
    inv.process(&mut z, &mut out).ok()?;
    let best = (0..n).max_by(|a, b| out[*a].total_cmp(&out[*b]))?;
    let apart = |i: usize| (i as i64 - best as i64).unsigned_abs().min(n as u64 - (i as i64 - best as i64).unsigned_abs());
    let next = (0..n).filter(|i| apart(*i) > 20).map(|i| out[i]).fold(0.0, f32::max);
    Some((if best > n / 2 { best as i64 - n as i64 } else { best as i64 }, out[best], next))
}

/// The same within `reach` samples, by how the waves run and not how loud they are.
fn near(x: &[f32], y: &[f32], reach: usize) -> i64 {
    let n = x.len().next_power_of_two();
    let (fwd, inv) = plan(n);
    let spec = |v: &[f32]| {
        let mut t = v.to_vec();
        t.resize(n, 0.0);
        let mut s = fwd.make_output_vec();
        let _ = fwd.process(&mut t, &mut s);
        s
    };
    let (p, q) = (spec(x), spec(y));
    let mut z: Vec<_> = p.iter().zip(&q).map(|(a, b)| { let c = a * b.conj(); c / (c.norm().powf(0.6) + 1e-9) }).collect();
    z[0].im = 0.0;
    z[n / 2].im = 0.0;
    let mut out = vec![0.0; n];
    let _ = inv.process(&mut z, &mut out);
    (-(reach as i64)..=reach as i64).max_by(|a, b| out[a.rem_euclid(n as i64) as usize].total_cmp(&out[b.rem_euclid(n as i64) as usize])).unwrap_or(0)
}

/// Finds where chapters start: after the longest pauses, at least `least` seconds apart,
/// named after their first words when they are known.
pub fn chapters(doc: &SoundEdit, files: &Media, least: f64) -> Result<Vec<SoundMark>, String> {
    let voices: Vec<_> = doc.tracks.iter().filter(|t| t.kind == Kind::Voice && !t.sounds.is_empty()).collect();
    let voices = if voices.is_empty() { doc.tracks.iter().filter(|t| !t.sounds.is_empty()).collect() } else { voices };
    // When anybody talks, a twentieth of a second at a time.
    let len = doc.length();
    let mut talk = vec![false; (len * 20.0) as usize + 1];
    for s in voices.iter().flat_map(|t| &t.sounds).filter(|s| !s.muted) {
        let Some(f) = files.get(&s.media) else { continue };
        let p = store().media_now(f)?;
        let quiet = 10f32.powf(quiet_level(&p) / 20.0);
        for k in (s.start * 20.0) as usize..((s.end() * 20.0) as usize).min(talk.len()) {
            let (x, y) = (s.source_at(k as f64 / 20.0), s.source_at((k + 1) as f64 / 20.0));
            talk[k] |= p.peak_between(x.min(y), x.max(y)) > quiet;
        }
    }
    let Some(first) = talk.iter().position(|t| *t) else { return Ok(Vec::new()) };
    let mut pauses: Vec<(f64, f64)> = Vec::new();
    let mut from = None;
    for (k, t) in talk.iter().enumerate().skip(first) {
        match (t, from) {
            (false, None) => from = Some(k),
            (true, Some(f)) => {
                pauses.push(((k - f) as f64 / 20.0, k as f64 / 20.0));
                from = None;
            }
            _ => {}
        }
    }
    let mut long: Vec<f64> = pauses.iter().map(|p| p.0).collect();
    long.sort_by(f64::total_cmp);
    // Clearly longer than between two sentences.
    let usual = if long.len() >= 12 { long[long.len() * 3 / 4] } else { 0.0 };
    pauses.retain(|p| p.0 >= (usual * 1.4).max(0.9));
    pauses.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut at = vec![0.0];
    for (_, t) in pauses {
        if at.iter().all(|a| (a - t).abs() >= least) && len - t > least / 2.0 {
            at.push(t);
        }
    }
    at.sort_by(f64::total_cmp);
    let words = doc.heard_words();
    Ok(at
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let mut name = String::new();
            for w in words.iter().filter(|w| !w.cut && w.start >= t - 0.2) {
                let x = &doc.words[w.list].words[w.word];
                if x.kind == Said::Word {
                    name += &x.text;
                    if name.split(' ').count() >= 5 || x.text.ends_with(['.', '?', '!']) {
                        break;
                    }
                    name.push(' ');
                }
            }
            let name = name.trim().trim_end_matches(['.', ',']).to_string();
            SoundMark { kind: MarkKind::Chapter, at: (t - 0.15).max(0.0), len: 0.0, name: if name.is_empty() { format!("Chapter {}", i + 1) } else { name } }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::noise;
    use crate::filters::tests::tone;
    use crate::pcm::keep;
    use crate::repair::tests::{add, talking};
    use halos_core::sound::Sound;

    #[test]
    fn numbers_match_the_standard() {
        // EBU 3341: a 1 kHz tone at -23 dBFS on both sides is -23 LUFS.
        let mut m = Meter::default();
        m.hear(&tone(1000.0, 10f32.powf(-23.0 / 20.0), RATE as usize * 20));
        let n = m.done();
        assert!((n.lufs + 23.0).abs() < 0.1 && (n.loudest + 23.0).abs() < 0.1, "{n:?}");
        assert!((n.peak + 23.0).abs() < 0.1 && (n.rms + 26.0).abs() < 0.1 && n.together > 0.99);
        assert!((n.secs - 20.0).abs() < 1e-6 && n.line.len() == 20 && n.cut == 0);
    }

    fn edit(kind: Kind, x: &[S]) -> (SoundEdit, Media) {
        let p = keep(x);
        let mut d = SoundEdit::default();
        let t = d.add_track("One", kind);
        let id = Id::new();
        d.tracks[t].sounds.push(Sound::new("One", id, 0.0, p.secs()));
        (d, Media::from([(id, crate::pcm::as_file(x))]))
    }

    fn what(d: &SoundEdit, f: &Media) -> Vec<Trouble> {
        problems(d, f, None, &Work::default()).unwrap().iter().map(|p| p.what).collect()
    }

    #[test]
    fn a_problem_is_found_and_gone_once_it_is_fixed() {
        let clean = talking();
        let cases: Vec<(Trouble, Vec<S>)> = vec![
            (Trouble::Distorted, clean.iter().map(|s| s.map(|v| (v * 4.0).clamp(-0.5, 0.5))).collect()),
            (Trouble::Hum, add(&clean, |i| (1..6).map(|h| (i as f32 * 50.0 * h as f32 / SR * std::f32::consts::TAU).sin() * 0.02 / h as f32).sum())),
            (Trouble::Noise, add(&clean, |i| noise(i as u64) * 0.03)),
            (Trouble::OneSide, clean.iter().map(|s| [0.0, s[1]]).collect()),
            (Trouble::SidesCancel, clean.iter().map(|s| [s[0], -s[1]]).collect()),
            (Trouble::OffCenter, add(&clean, |_| 0.05)),
        ];
        for (t, x) in cases {
            let (mut d, f) = edit(Kind::Voice, &x);
            let found = problems(&d, &f, None, &Work::default()).unwrap();
            let p = found.iter().find(|p| p.what == t).unwrap_or_else(|| panic!("{t:?} in {found:?}"));
            assert!(fix(&mut d, p, &f));
            assert!(!what(&d, &f).contains(&t), "{t:?} is fixed");
            if t == Trouble::OneSide {
                assert_eq!(d.tracks[0].sounds[0].sides, 2, "the side with the sound");
            }
        }
        let (d, f) = edit(Kind::Voice, &clean);
        let w = what(&d, &f);
        assert!(!w.iter().any(|w| matches!(w, Trouble::Distorted | Trouble::Hum | Trouble::Noise | Trouble::OneSide | Trouble::SidesCancel | Trouble::OffCenter)), "a clean one: {w:?}");
    }

    /// Clicks and pops are found where they are, and not in a clean voice.
    #[test]
    fn only_real_clicks_and_pops_are_found() {
        let clean = talking();
        let find = |x: &[S]| flaws(&keep(x), true, &Work::default()).unwrap();
        let f = find(&clean);
        println!("clean: clicks {:.2?} pops {:.2?} breaths {:.2?}", f.clicks, f.pops, f.breaths);
        assert!(f.clicks.len() <= 2 && f.pops.len() <= 2, "a clean one");
        // Bursts of air: 60 ms of rumble that starts at once, about as loud as the voice.
        let places: Vec<usize> = (0..8).map(|k| 40000 + k * 53111).collect();
        let loud = level(&clean) * 2.0;
        let mut x = clean.clone();
        for (k, at) in places.iter().enumerate() {
            let mut lp = crate::filters::Biquad::low_pass(110.0, 0.7);
            for j in 0..9600 {
                let on = (j as f32 / 200.0).min(1.0) * (-(j as f32) / 1100.0).exp();
                let v = lp.one(0, noise((k * 20000 + j / 160) as u64)) * loud * 5.0 * on;
                x[at + j] = [x[at + j][0] + v, x[at + j][1] + v];
            }
        }
        let f = find(&x);
        let got = |v: &[f64]| places.iter().filter(|p| v.iter().any(|t| (t - **p as f64 / RATE as f64).abs() < 0.12)).count();
        println!("pops: {} of 8, {} found", got(&f.pops), f.pops.len());
        assert!(got(&f.pops) >= 6 && f.pops.len() <= 10);
        // Mouth noises in the pauses and digital clicks anywhere.
        let still: Vec<usize> = (0..clean.len() / 480 - 4).filter(|i| level(&clean[i * 480..(i + 3) * 480]) < 0.004).map(|i| i * 480 + 700).collect();
        let places: Vec<usize> = (0..8).map(|k| if k % 2 == 0 { still[k * still.len() / 8] } else { 30000 + k * 51111 }).collect();
        let mut x = clean.clone();
        for (k, at) in places.iter().enumerate() {
            let (n, v) = if k % 2 == 0 { (40, 0.08) } else { (2, 0.5) };
            (0..n).for_each(|j| { let c = noise((k * 100 + j) as u64).signum() * v; x[at + j] = [x[at + j][0] + c, x[at + j][1] + c]; });
        }
        let f = find(&x);
        let got = places.iter().filter(|p| f.clicks.iter().any(|t| (t - **p as f64 / RATE as f64).abs() < 0.05)).count();
        println!("clicks: {got} of 8, {} found", f.clicks.len());
        assert!(got >= 7 && f.clicks.len() <= 10);
    }

    #[test]
    fn silence_is_found_between_words() {
        let mut x = tone(300.0, 0.3, RATE as usize * 6);
        x[96000..168000].fill([0.001; 2]);
        x[250000..262000].fill([0.0; 2]);
        let p = keep(&x);
        let s = silences(&p, 0.0, 6.0, -40.0, 0.7, 0.2);
        assert_eq!(s.len(), 1, "{s:?}");
        assert!((s[0].0 - 2.2).abs() < 0.02 && (s[0].1 - 3.3).abs() < 0.02, "{s:?}");
        assert_eq!(silences(&p, 0.0, 6.0, -40.0, 0.2, 0.0).len(), 2);
        assert!(silences(&p, 2.5, 3.0, -40.0, 0.2, 0.2) == [(2.5, 3.0)], "all of it");
    }

    #[test]
    fn the_beat_is_found() {
        for bpm in [92.0, 104.0, 128.0, 70.0] {
            // A drum on every beat, a softer one between, and noise under it.
            let gap = 60.0 / bpm * SR;
            let x: Vec<S> = (0..RATE as usize * 24)
                .map(|i| {
                    let i = i as f32 - 14400.0;
                    let hit = |g: f32, hz: f32, a: f32| if i < 0.0 { 0.0 } else { let k = i % g; (k * hz / SR * std::f32::consts::TAU).sin() * (-k / 2400.0).exp() * a };
                    [hit(gap, 90.0, 0.6) + hit(gap / 2.0, 900.0, 0.12) + noise(i as u64) * 0.01; 2]
                })
                .collect();
            let b = beats(&keep(&x), 0.0, 24.0).unwrap();
            assert!((b.tempo - bpm).abs() < 0.3, "{bpm}: {}", b.tempo);
            let off = b.at.iter().skip(1).map(|t| { let k = (t - 0.3) / (60.0 / bpm as f64); (k - k.round()).abs() * 60.0 / bpm as f64 }).fold(0.0, f64::max);
            assert!(off < 0.03, "{bpm}: beats {off} s off, {:?}", &b.at[..4]);
        }
    }

    #[test]
    fn two_recordings_line_up_to_the_sample() {
        // Said in no rhythm: a rhythm fits in many places.
        let mut x = crate::pitch::tests::voice(RATE as usize * 14, |t| 110.0 + 30.0 * (t * 1.7).sin());
        let mut on = 0.0;
        for (i, s) in x.iter_mut().enumerate() {
            let k = i / 9000;
            on += ((if noise(k as u64 * 7 + 1) > -0.1 { 1.0 } else { 0.0 }) - on) * 0.004;
            *s = [s[0] * on, s[1] * on];
        }
        let a = keep(&x);
        // The other microphone started 1.7321 s later, is quieter, duller and noisier.
        let cut = 83141;
        let mut lp = crate::filters::Biquad::low_pass(3000.0, 0.7);
        let mut y = add(&x[cut..], |i| noise(i as u64 + 9) * 0.01);
        lp.run(&mut y);
        y.iter_mut().for_each(|s| *s = [s[0] * 0.3, s[1] * 0.3]);
        let (by, sure) = lined_up(&a, &keep(&y)).unwrap();
        println!("{by} {sure}");
        assert!((by - cut as f64 / RATE as f64).abs() < 0.0005, "{by}");
        let (by, _) = lined_up(&keep(&y), &a).unwrap();
        assert!((by + cut as f64 / RATE as f64).abs() < 0.0005, "{by}");
    }

    #[test]
    fn chapters_start_after_long_pauses() {
        let mut x = Vec::new();
        for (talk, still) in [(14.0, 2.0), (12.0, 0.3), (9.0, 2.5), (13.0, 0.0)] {
            x.extend(tone(200.0, 0.2, (talk * SR) as usize));
            x.extend(vec![[0.0; 2]; (still * SR) as usize]);
        }
        let (d, f) = edit(Kind::Voice, &x);
        let c = chapters(&d, &f, 8.0).unwrap();
        assert_eq!(c.len(), 3, "{c:?}");
        assert!((c[1].at - 15.85).abs() < 0.1 && c[2].name == "Chapter 3", "{c:?}");
    }
}
