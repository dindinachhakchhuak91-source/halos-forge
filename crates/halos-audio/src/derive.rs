//! What a sound of the edit plays: its file, with painted repairs, moved notes, another
//! speed or pitch worked out in the background and kept ([`crate::pcm::store`]). Until
//! that is done something near it is heard, so playing never waits.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::Stdio;
use std::sync::Arc;

use halos_core::Id;
use halos_core::sound::{Mend, Note, Sound, SoundTrack};

use crate::filters::{RATE, S, SR, amp};
use crate::pcm::{Pcm, State, Turn, hash, store};
use crate::pitch::{HOP, Shifter, curve, move_at, ratio};

/// Where each media item of the project is.
pub type Media = HashMap<Id, String>;

/// A file with some stretches of it replaced.
#[derive(Clone)]
pub struct Source {
    pub pcm: Arc<Pcm>,
    /// Its name in the store, with everything done to it.
    key: String,
    /// First sample, and what is there instead.
    patches: Vec<(i64, Arc<Pcm>)>,
}

impl Source {
    pub fn plain(pcm: Arc<Pcm>, key: String) -> Source {
        Source { pcm, key, patches: Vec::new() }
    }

    pub fn frames(&self) -> i64 {
        self.pcm.frames as i64
    }

    pub fn read(&self, at: i64, out: &mut [S]) {
        self.pcm.read(at, out);
        let end = at + out.len() as i64;
        for (from, p) in &self.patches {
            let (a, b) = (at.max(*from), end.min(from + p.frames as i64));
            if a >= b {
                continue;
            }
            let mut room = vec![[0.0; 2]; (b - a) as usize];
            p.read(a - from, &mut room);
            // Slides over at its ends.
            const EDGE: i64 = 480;
            let n = p.frames as i64;
            for (i, r) in room.iter().enumerate() {
                let x = a - from + i as i64;
                let g = (x.min(n - 1 - x) as f32 / EDGE as f32).min(1.0);
                let o = &mut out[(a - at) as usize + i];
                *o = [o[0] + (r[0] - o[0]) * g, o[1] + (r[1] - o[1]) * g];
            }
        }
    }
}

/// Whether to wait for what isn't worked out yet (saving) or play something near (playing).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Wait {
    Yes,
    No,
}

/// Something wasn't ready.
#[derive(Default, Clone, Debug)]
pub struct Missing {
    /// Still being worked out: ask again later.
    pub later: bool,
    /// Can't be had: what to tell.
    pub failed: Vec<String>,
}

fn get(ask: impl Fn() -> State, wait: Wait, m: &mut Missing) -> Option<Arc<Pcm>> {
    let s = if wait == Wait::Yes { store().wait(&ask).map_or_else(State::Failed, State::Ready) } else { ask() };
    match s {
        State::Ready(p) => Some(p),
        State::Working(_) => {
            m.later = true;
            None
        }
        State::Failed(e) => {
            if !m.failed.contains(&e) {
                m.failed.push(e);
            }
            None
        }
    }
}

/// How a sound's file is heard over time: sample `a + b * n` of `src` at sample `n`.
#[derive(Clone)]
struct Play {
    src: Source,
    a: f64,
    b: f64,
    /// Shifted while playing, until the good one is worked out (semitones).
    live: f32,
}

impl Play {
    fn read(&self, n: i64, out: &mut [S], room: &mut Vec<S>) {
        if self.b == 1.0 {
            self.src.read(n + self.a.round() as i64, out);
        } else if self.b == -1.0 {
            self.src.read(self.a.round() as i64 - n - out.len() as i64 + 1, out);
            out.reverse();
        } else if self.src.patches.is_empty() {
            self.src.pcm.read_tape(self.a + self.b * n as f64, self.b, out, room);
        } else {
            // Between the samples of what was changed: a straight line does while waiting.
            let (x, y) = (self.a + self.b * n as f64, self.a + self.b * (n + out.len() as i64) as f64);
            let from = x.min(y).floor() as i64 - 1;
            room.resize((x - y).abs() as usize + 4, [0.0; 2]);
            self.src.read(from, room);
            for (i, o) in out.iter_mut().enumerate() {
                let p = x + self.b * i as f64 - from as f64;
                let (k, t) = (p as usize, p.fract() as f32);
                *o = [0, 1].map(|c| room[k][c] + (room[k + 1][c] - room[k][c]) * t);
            }
        }
    }
}

/// One sound on a track, ready to be read at any moment.
pub struct Clip {
    pub start: i64,
    pub end: i64,
    /// Each part's end (sample of the edit) and the take it plays.
    parts: Vec<(i64, Play)>,
    /// Samples it blends from one part into the next.
    join: i64,
    /// Samples after which it starts again (0 = never).
    again: i64,
    sound: Sound,
    gain: f32,
    /// Soft edges, so nothing clicks: samples.
    soft: (i64, i64),
    /// Where a sound over it takes its place: from, to, and how long it blends.
    under: Vec<(i64, i64, i64)>,
    /// Blends in over the one below it.
    over: i64,
}

fn at(secs: f64) -> i64 {
    (secs * RATE as f64).round() as i64
}

/// The file of a sound with its painted repairs and moved notes.
pub fn source(s: &Sound, media: Id, files: &Media, wait: Wait, m: &mut Missing) -> Option<Source> {
    let path = files.get(&media)?;
    let pcm = get(|| store().media(path), wait, m)?;
    let mut src = Source::plain(pcm, store().name_of(path));
    if media != s.media {
        return Some(src);
    }
    if !s.mends.is_empty() {
        mended(&mut src, &s.mends, wait, m);
    }
    if s.notes.iter().any(|n| n.to != n.pitch) || s.steady > 0.0 && !s.notes.is_empty() {
        tuned(&mut src, s, wait, m);
    }
    Some(src)
}

/// Works out the painted repairs, ten seconds of the file at a time.
fn mended(src: &mut Source, mends: &[Mend], wait: Wait, m: &mut Missing) {
    const PART: f64 = 10.0;
    let reach = |x: &Mend| {
        let (a, b) = x.shape.iter().fold((f64::MAX, f64::MIN), |r, p| (r.0.min(p.0), r.1.max(p.0)));
        (a - x.brush.0 - 0.1, b + x.brush.0 + 0.1)
    };
    let parts = (src.pcm.secs() / PART).ceil() as i64;
    let mut done = Vec::new();
    for k in 0..parts {
        let (a, b) = (k as f64 * PART, (k + 1) as f64 * PART);
        // A little over the edge, where it slides into the next part.
        let own: Vec<Mend> = mends.iter().filter(|x| reach(x).0 < b + 0.05 && reach(x).1 > a - 0.05).cloned().collect();
        if own.is_empty() {
            continue;
        }
        let from = at(a) - 480;
        let key = format!("mend-{}", hash(&[src.key.as_bytes(), format!("{k} {own:?}").as_bytes()]));
        let s = src.clone();
        let ask = || {
            let (s, own) = (s.clone(), own.clone());
            store().make(&key, Turn::Change, move |out, _| crate::repair::mend(&own, (at(PART) + 960) as u64, from, |at, b| s.read(at, b), |b| out.write(b)))
        };
        if let Some(p) = get(ask, wait, m) {
            done.push((from, p));
        }
    }
    src.key = hash(&[src.key.as_bytes(), format!("{mends:?}").as_bytes()]);
    src.patches.extend(done);
}

/// Moves the notes, over the part of the file the sound uses (in whole ten seconds, so
/// trimming it doesn't work it out again).
fn tuned(src: &mut Source, s: &Sound, wait: Wait, m: &mut Missing) {
    let (a, b) = used(s, src.pcm.secs());
    let (from, n) = (at(a), at(b - a));
    let key = format!("tune-{}", hash(&[src.key.as_bytes(), format!("{a} {b} {} {:?}", s.steady, s.notes).as_bytes()]));
    let (whole, notes, steady) = (src.clone(), s.notes.clone(), s.steady);
    let ask = || {
        let (whole, notes) = (whole.clone(), notes.clone());
        store().make(&key, Turn::Change, move |out, p| retune(&whole, &notes, steady, from, n, |b, k| {
            p.set(k);
            out.write(b)
        }))
    };
    if let Some(p) = get(ask, wait, m) {
        src.patches.push((from, p));
    }
    src.key = key;
}

/// The seconds of the file a sound uses, in whole tens.
fn used(s: &Sound, all: f64) -> (f64, f64) {
    let (a, b) = if s.repeat { (s.offset, all) } else { (s.offset, s.offset + s.len * s.rate()) };
    (((a - 0.5) / 10.0).floor().max(0.0) * 10.0, (((b + 0.5) / 10.0).ceil() * 10.0).min(all.max(0.1)))
}

fn retune(src: &Source, notes: &[Note], steady: f32, from: i64, n: i64, mut write: impl FnMut(&[S], f64) -> Result<(), String>) -> Result<(), String> {
    let sung = curve(|at, b| src.read(from + at, b), n as usize);
    let mut sh = Shifter::new();
    let late = Shifter::LATE as i64;
    let mut buf = vec![[0.0; 2]; 256];
    let mut x = -late;
    let mut skip = 2 * late;
    while x < n + late {
        src.read(from + x, &mut buf);
        // The middle of the piece in work.
        let mid = x + 256 - late / 2;
        let t = (from + mid) as f64 / RATE as f64;
        let p = sung.get((mid.max(0) as usize) / HOP).copied().unwrap_or(0.0);
        let by = ratio(move_at(notes, steady, t, p));
        sh.run(&mut buf, || (by, 1.0));
        let s = skip.min(256);
        skip -= s;
        let left = (n + late - x).min(256);
        if s < left {
            write(&buf[s as usize..left as usize], x as f64 / n as f64)?;
        }
        x += 256;
    }
    Ok(())
}

/// The names FFmpeg's Rubber Band filter has for what is stretched.
fn band(kind: usize) -> &'static str {
    match kind {
        0 => "transients=mixed:detector=compound:window=standard:formant=preserved",
        1 => "transients=mixed:detector=compound:window=long:phase=laminar",
        2 => "transients=crisp:detector=percussive:window=short",
        _ => "transients=mixed",
    }
}

/// Works out another speed or pitch over the part of the file the sound uses. Returns it
/// and the second of the file it starts at.
fn stretched(src: &Source, s: &Sound, wait: Wait, m: &mut Missing) -> Option<(Source, f64)> {
    let (a, b) = used(s, src.pcm.secs());
    let (rate, pitch) = (s.rate(), s.pitch);
    let key = format!("band-{}", hash(&[src.key.as_bytes(), format!("{a} {b} {rate} {pitch} {}", s.stretch).as_bytes()]));
    let (whole, kind) = (src.clone(), s.stretch);
    let ask = || {
        let whole = whole.clone();
        store().make(&key, Turn::Change, move |out, p| {
            let (from, n) = (at(a), at(b - a));
            let ch = whole.pcm.channels;
            out.channels = ch;
            let want = (n as f64 / rate).round() as u64;
            let filter = format!("rubberband=tempo={rate}:pitch={}:pitchq=quality:channels=together:{}", ratio(pitch), band(kind));
            // A little more at the end, so the last of it comes out too.
            pipe(&filter, ch, n + RATE as i64, |i, b| whole.read_until(from + i, from + n, b), want, out, p)
        })
    };
    get(ask, wait, m).map(|p| (Source::plain(p, key.clone()), a))
}

impl Source {
    fn read_until(&self, at: i64, end: i64, out: &mut [S]) {
        let n = (end - at).clamp(0, out.len() as i64) as usize;
        self.read(at, &mut out[..n]);
        out[n..].fill([0.0; 2]);
    }
}

/// Runs `n` samples through a filter of FFmpeg and writes `want` of what comes out.
fn pipe(filter: &str, ch: usize, n: i64, read: impl Fn(i64, &mut [S]) + Send, want: u64, out: &mut crate::pcm::Maker, p: &crate::pcm::Progress) -> Result<(), String> {
    let layout = if ch == 1 { "mono" } else { "stereo" };
    let ac = ch.to_string();
    let mut child = halos_media::ffmpeg::command("ffmpeg")
        .args(["-v", "error", "-f", "f32le", "-ar", "48000", "-ac", &ac, "-channel_layout", layout, "-i", "-", "-af", filter, "-f", "f32le", "-ar", "48000", "-ac", &ac, "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("FFmpeg can't start: {e}"))?;
    let (mut inn, mut o) = (child.stdin.take().ok_or("no pipe")?, child.stdout.take().ok_or("no pipe")?);
    let mut written = 0u64;
    let r = std::thread::scope(|sc| {
        sc.spawn(move || {
            let mut b = vec![[0.0; 2]; 8192];
            let mut bytes = Vec::new();
            let mut i = 0;
            while i < n {
                let k = (n - i).min(8192) as usize;
                read(i, &mut b[..k]);
                bytes.clear();
                b[..k].iter().for_each(|s| s[..ch].iter().for_each(|v| bytes.extend(v.to_le_bytes())));
                if inn.write_all(&bytes).is_err() {
                    break;
                }
                i += k as i64;
            }
        });
        let mut bytes = vec![0u8; 1 << 16];
        let mut held = 0;
        loop {
            let k = o.read(&mut bytes[held..]).map_err(|e| e.to_string())?;
            held += k;
            let whole = held - held % (4 * ch);
            let f = |c: &[u8]| f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
            let x: Vec<S> = bytes[..whole].chunks_exact(4 * ch).map(|c| [f(c), if ch == 2 { f(&c[4..]) } else { f(c) }]).collect();
            let keep = (want - written).min(x.len() as u64) as usize;
            out.write(&x[..keep])?;
            written += keep as u64;
            p.set(written as f64 / want.max(1) as f64);
            bytes.copy_within(whole..held, 0);
            held -= whole;
            if k == 0 {
                break;
            }
        }
        while written < want {
            let k = (want - written).min(4096);
            out.write(&vec![[0.0; 2]; k as usize])?;
            written += k;
        }
        Ok(())
    });
    let mut err = String::new();
    if let Some(mut e) = child.stderr.take() {
        let _ = e.read_to_string(&mut err);
    }
    let _ = child.wait();
    if written == want && err.contains("Error") { Err(err.lines().next().unwrap_or("FFmpeg failed").to_string()) } else { r }
}

impl Clip {
    /// None while its file isn't there.
    pub fn new(s: &Sound, files: &Media, wait: Wait, m: &mut Missing) -> Option<Clip> {
        let mut play = |media: Id, offset: f64| {
            let src = source(s, media, files, wait, m)?;
            let secs = src.pcm.secs();
            let own = Sound { media, offset, ..s.clone() };
            let tape = s.stretch == 3 && s.pitch == 0.0;
            let r = own.rate();
            let play = |src: Source, from: f64, live: f32, tape: bool| {
                // `x` seconds of what is played per second heard.
                let x = if tape { r } else { 1.0 };
                let o = (offset - from) / if tape { 1.0 } else { r };
                let (a, b) = if own.reverse { (o + (own.len + own.start) * x, -x) } else { (o - own.start * x, x) };
                Play { src, a: a * RATE as f64 - own.reverse as i32 as f64, b, live }
            };
            let p = if (s.speed == 100.0 && s.pitch == 0.0) || tape {
                play(src, 0.0, 0.0, r != 1.0)
            } else {
                match stretched(&src, &own, wait, m) {
                    Some((x, from)) => play(x, from, 0.0, false),
                    // Near it for now: the tape way, its pitch put back while playing.
                    None => play(src, 0.0, s.pitch - 12.0 * r.log2() as f32, r != 1.0),
                }
            };
            Some((p, secs))
        };
        let (start, end) = (at(s.start), at(s.end()));
        let mut parts = Vec::new();
        let mut secs = 0.0;
        if s.takes.is_empty() || s.parts.is_empty() {
            let (p, n) = play(s.media, s.offset)?;
            secs = n;
            parts.push((end, p));
        } else {
            for (u, k) in &s.parts {
                let t = s.takes.get(*k)?;
                let (p, n) = play(t.media, t.offset)?;
                secs = n;
                parts.push((start + ((end - start) as f64 * *u as f64).round() as i64, p));
            }
            parts.last_mut()?.0 = end;
        }
        let again = if s.repeat { at((secs - s.offset).max(0.05) / s.rate()) } else { 0 };
        let sound = Sound { notes: Vec::new(), mends: Vec::new(), takes: Vec::new(), parts: Vec::new(), ..s.clone() };
        Some(Clip { start, end, parts, join: if s.hard_joins { 48 } else { 720 }, again, sound, gain: amp(s.volume), soft: (96, 96), under: Vec::new(), over: 0 })
    }

    /// The recording it plays, for what is known about it.
    pub fn pcm(&self) -> &Arc<Pcm> {
        &self.parts[0].1.src.pcm
    }

    pub fn media(&self) -> Id {
        self.sound.media
    }

    pub fn volume(&self) -> f32 {
        self.gain
    }

    fn part(&self, i: usize, n: i64, out: &mut [S], room: &mut Vec<S>) {
        let p = &self.parts[i].1;
        if self.again <= 0 {
            return p.read(n, out, room);
        }
        // From the start again and again, over a very short blend.
        let mut k = 0;
        while k < out.len() {
            let into = n + k as i64 - self.start;
            let turn = into.div_euclid(self.again);
            let left = ((turn + 1) * self.again - into).min((out.len() - k) as i64) as usize;
            let o = &mut out[k..k + left];
            p.read(n + k as i64 - turn * self.again, o, room);
            const EDGE: i64 = 120;
            for (j, s) in o.iter_mut().enumerate() {
                let x = (into + j as i64).rem_euclid(self.again);
                let g = if turn > 0 { (x as f32 / EDGE as f32).min(1.0) } else { 1.0 } * ((self.again - x) as f32 / EDGE as f32).min(1.0);
                *s = [s[0] * g, s[1] * g];
            }
            k += left;
        }
    }

    /// Adds what is heard from sample `n` on.
    pub fn add(&self, n: i64, out: &mut [S], room: &mut Room) {
        let (a, b) = (n.max(self.start), (n + out.len() as i64).min(self.end));
        if a >= b {
            return;
        }
        let Room { x, y, tape } = room;
        x.clear();
        x.resize((b - a) as usize, [0.0; 2]);
        let mut from = self.start;
        for (i, (to, _)) in self.parts.iter().enumerate() {
            let (p, q) = (a.max(from - self.join), b.min(*to));
            if p < q {
                y.clear();
                y.resize((q - p) as usize, [0.0; 2]);
                self.part(i, p, y, tape);
                for (j, s) in y.iter().enumerate() {
                    let t = p + j as i64;
                    // Comes up while the one before goes: as loud all the way.
                    let up = if i > 0 { ((t - from + self.join) as f32 / self.join as f32).min(1.0) } else { 1.0 };
                    let down = if i + 1 < self.parts.len() { ((to - t) as f32 / self.join as f32).min(1.0) } else { 1.0 };
                    let g = (up.min(down) * std::f32::consts::FRAC_PI_2).sin();
                    let o = &mut x[(t - a) as usize];
                    *o = [o[0] + s[0] * g, o[1] + s[1] * g];
                }
            }
            from = *to;
        }
        match self.sound.sides {
            1 => x.iter_mut().for_each(|s| s[1] = s[0]),
            2 => x.iter_mut().for_each(|s| s[0] = s[1]),
            3 => x.iter_mut().for_each(|s| s.swap(0, 1)),
            _ => {}
        }
        let (fi, fo) = (at(self.sound.fade_in as f64), at(self.sound.fade_out as f64));
        for (j, s) in x.iter().enumerate() {
            let t = a + j as i64;
            let (i, o) = (t - self.start, self.end - t);
            let mut g = self.gain;
            if i < fi || o < fo {
                g *= self.sound.fade(i as f64 / RATE as f64);
            }
            if i < self.soft.0 {
                g *= i as f32 / self.soft.0 as f32;
            }
            if o < self.soft.1 {
                g *= o as f32 / self.soft.1 as f32;
            }
            if i < self.over {
                g *= (i as f32 / self.over as f32 * std::f32::consts::FRAC_PI_2).sin();
            }
            for (p, q, r) in &self.under {
                if (*p..*q).contains(&t) {
                    let k = ((t - p) as f32 / *r as f32).min(1.0);
                    let back = if *q < self.end { ((q - t) as f32 / *r as f32).min(1.0) } else { 1.0 };
                    g *= (k.min(back) * std::f32::consts::FRAC_PI_2).cos();
                }
            }
            let d = &mut out[(t - n) as usize];
            *d = [d[0] + s[0] * g, d[1] + s[1] * g];
        }
    }

    /// Whether its pitch still has to be moved while playing.
    fn live(&self) -> f32 {
        self.parts[0].1.live
    }
}

/// Room to work in, kept from one read to the next.
#[derive(Default)]
pub struct Room {
    x: Vec<S>,
    y: Vec<S>,
    tape: Vec<S>,
}

/// All the sounds of a track.
#[derive(Default)]
pub struct Clips {
    pub all: Vec<Clip>,
    pub missing: Missing,
    shift: Option<(f32, Shifter)>,
}

impl Clips {
    pub fn new(t: &SoundTrack, crossfade: bool, files: &Media, wait: Wait) -> Clips {
        let mut missing = Missing::default();
        let sounds: Vec<&Sound> = t.sounds.iter().filter(|s| !s.muted).collect();
        let mut all: Vec<Clip> = sounds.iter().filter_map(|s| Clip::new(s, files, wait, &mut missing)).collect();
        all.sort_by_key(|c| c.start);
        for i in 0..all.len() {
            for j in i + 1..all.len() {
                let (l, r) = all.split_at_mut(j);
                let (a, b) = (&mut l[i], &mut r[0]);
                if b.start >= a.end {
                    // A cut the ear can't find stays that way.
                    let (p, q) = (&a.parts[a.parts.len() - 1].1, &b.parts[0].1);
                    let same = a.sound.media == b.sound.media && p.src.key == q.src.key && p.a.round() == q.a.round() && p.b == q.b && a.gain == b.gain;
                    if b.start == a.end && same {
                        (a.soft.1, b.soft.0) = (0, 0);
                    }
                    break;
                }
                // The later one is on top.
                let both = a.end.min(b.end) - b.start;
                let blend = if crossfade && b.end > a.end { both } else { both.min(240) };
                a.under.push((b.start, a.end.min(b.end), blend.max(1)));
                b.over = b.over.max(blend);
                b.soft.0 = 0;
                if b.end >= a.end {
                    a.soft.1 = 0;
                }
            }
        }
        // One shifter does while the good ones are worked out.
        let live = all.iter().map(Clip::live).find(|l| *l != 0.0);
        Clips { all, missing, shift: live.map(|l| (ratio(l), Shifter::new())) }
    }

    pub fn end(&self) -> i64 {
        self.all.iter().map(|c| c.end).max().unwrap_or(0)
    }

    /// Whether anything is heard from sample `a` to `b`.
    pub fn any(&self, a: i64, b: i64) -> bool {
        self.all.iter().any(|c| c.start < b && c.end > a)
    }

    /// Fills `out` with what is heard from sample `n` on.
    pub fn read(&mut self, n: i64, out: &mut [S], room: &mut Room) {
        out.fill([0.0; 2]);
        self.all.iter().for_each(|c| c.add(n, out, room));
        if let Some((by, sh)) = &mut self.shift {
            sh.run(out, || (*by, 1.0));
        }
    }

    /// The same without anything done to it: what another track hears of this one.
    pub fn peek(&self, n: i64, out: &mut [S], room: &mut Room) {
        self.all.iter().for_each(|c| c.add(n, out, room));
    }
}

/// Seconds for a number of samples.
pub fn secs(n: i64) -> f64 {
    n as f64 / SR as f64
}
