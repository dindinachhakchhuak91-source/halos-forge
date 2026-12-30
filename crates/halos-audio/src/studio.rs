//! The mixer of the sound editor: tracks, groups, shared effects and the finished mix, the
//! same for playing and for saving. Everything is pulled: whoever needs a moment of sound
//! asks for it, and what an effect comes out late is asked for earlier, so all stays
//! together to the sample however many effects are on.

use std::collections::VecDeque;
use std::sync::Arc;

use halos_core::Id;
use halos_core::sound::{Kind, LineOf, SoundEdit, SoundEffect, SoundTrack, line_at};
use halos_core::sound_fx::{PLUGIN, Voice};

use crate::derive::{Clips, Media, Missing, Room, Wait, secs};
use crate::filters::{RATE, S, SR, amp, mix};
use crate::fx::{self, Around, Fx};
use crate::pcm::{Pcm, State, Turn, hash, store};
use crate::voice::{Duck, Voiced, asked};

/// Samples worked out at a time.
pub const BLOCK: usize = 512;
/// Before any sample.
const NONE: i64 = i64::MIN / 4;
/// How far back what a track made can still be read.
const RING: usize = 1 << 16;

/// One effect at work, and what it was made from.
struct Stage {
    /// None: the voice controls.
    id: Option<Id>,
    values: Vec<f32>,
    now: Vec<f32>,
    fx: Box<dyn Fx>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum What {
    Track(Id),
    Bus(usize),
    Master,
}

struct Node {
    what: What,
    /// Everything its stages were made from, but the values that can change on the go.
    made_of: String,
    clips: Clips,
    /// What its clips were made from.
    clips_of: String,
    stages: Vec<Stage>,
    late: i64,
    tail: i64,
    ring: Vec<S>,
    /// It has made everything before this sample.
    made: i64,
    /// Up to here the ring still holds what an older self made.
    kept: i64,
    /// What the older self would have gone on with, to slide over.
    old: Vec<S>,
    /// How the sound was let out last: left and right from left and right.
    gain: [f32; 4],
    quiet: i64,
    /// Its effects haven't heard what came before.
    cold: bool,
    duck: Option<Duck>,
    frozen: Option<Arc<Pcm>>,
    peaks: VecDeque<(i64, [f32; 2])>,
    missing: Missing,
    buf: Vec<S>,
    side: Vec<S>,
    room: Room,
}

/// Plays and saves a [`SoundEdit`].
pub struct Studio {
    doc: Arc<SoundEdit>,
    files: Media,
    wait: Wait,
    nodes: Vec<Node>,
    pos: i64,
    /// Hear only this track, as it goes into the mix.
    pub alone: Option<Id>,
}

/// Samples an effect must hear before what it makes is right.
fn before(tail: i64, voice: Option<&Voice>) -> i64 {
    RATE as i64 / 2 + tail.min(RATE as i64 * 3) + if voice.is_some_and(|v| v.even > 0.0) { RATE as i64 / 2 } else { 0 }
}

/// `n` samples, or a few more to make whole blocks.
fn blocks(n: i64) -> i64 {
    (n + BLOCK as i64 - 1) / BLOCK as i64 * BLOCK as i64
}

/// What a moment of a track is let through with: left and right from left and right.
fn fader(volume: f32, pan: f32) -> [f32; 4] {
    let g = amp(volume);
    let p = (pan / 100.0).clamp(-1.0, 1.0);
    let (l, r) = (fx::pan([1.0, 0.0], p), fx::pan([0.0, 1.0], p));
    [l[0] * g, r[0] * g, l[1] * g, r[1] * g]
}

impl Node {
    fn new(what: What, at: i64) -> Node {
        Node {
            what,
            made_of: String::new(),
            clips: Clips::default(),
            clips_of: "?".into(),
            stages: Vec::new(),
            late: 0,
            tail: 0,
            ring: vec![[0.0; 2]; RING],
            made: at,
            kept: NONE,
            old: Vec::new(),
            gain: [f32::NAN; 4],
            quiet: 0,
            cold: true,
            duck: None,
            frozen: None,
            peaks: VecDeque::new(),
            missing: Missing::default(),
            buf: vec![[0.0; 2]; BLOCK],
            side: Vec::new(),
            room: Room::default(),
        }
    }

    fn read(&self, at: i64, out: &mut [S], g: impl Fn(usize) -> f32) {
        for (i, o) in out.iter_mut().enumerate() {
            let s = self.ring[(at + i as i64).rem_euclid(RING as i64) as usize];
            let g = g(i);
            *o = [o[0] + s[0] * g, o[1] + s[1] * g];
        }
    }

    /// The sounds of a track, as they go into its effects.
    fn sounds(&mut self, t: &SoundTrack, x: i64) {
        let by = (t.delay * SR / 1000.0) as i64;
        self.clips.read(x - by, &mut self.buf, &mut self.room);
        if t.mono || t.flip {
            for s in &mut self.buf {
                if t.mono {
                    *s = [(s[0] + s[1]) / 2.0; 2];
                }
                if t.flip {
                    *s = [-s[0], -s[1]];
                }
            }
        }
    }

    /// Runs `buf`, from sample `x` on, through the effects.
    fn effects(&mut self, lines: Option<&SoundTrack>, x: i64) {
        let silent = self.buf.iter().all(|s| *s == [0.0; 2]);
        self.quiet = if silent { self.quiet + BLOCK as i64 } else { 0 };
        // Nothing goes in and nothing rings any more: nothing to work out.
        if self.quiet > self.late + self.tail + 4 * BLOCK as i64 {
            return;
        }
        let mut x = x;
        for s in &mut self.stages {
            if let Some(t) = lines.filter(|t| !t.lines.is_empty()) {
                let now = secs(x);
                let mut moved = false;
                match s.id {
                    None => {
                        if let Some(v) = t.line(LineOf::Clarity).and_then(|p| line_at(p, now)) {
                            moved = s.now.first() != Some(&v);
                            s.now = vec![v];
                        }
                    }
                    Some(id) => {
                        for l in &t.lines {
                            if let LineOf::Effect(e, k) = l.of
                                && e == id
                                && let (Some(v), Some(n)) = (line_at(&l.points, now), s.now.get_mut(k))
                                && *n != v
                            {
                                *n = v;
                                moved = true;
                            }
                        }
                    }
                }
                if moved {
                    s.fx.set(&s.now);
                }
            }
            s.fx.run(x, &mut self.buf);
            x -= s.fx.delay() as i64;
        }
    }

    /// Lets `buf` out as the samples from `made` on, `to` loud.
    fn let_out(&mut self, to: [f32; 4]) {
        if self.gain[0].is_nan() {
            self.gain = to;
        }
        let was = self.gain;
        let mut top = [0.0f32; 2];
        for (i, s) in self.buf.iter().enumerate() {
            let k = (i + 1) as f32 / BLOCK as f32;
            let g = |j: usize| was[j] + (to[j] - was[j]) * k;
            let mut o = [s[0] * g(0) + s[1] * g(1), s[0] * g(2) + s[1] * g(3)];
            let n = self.made + i as i64;
            if n < self.kept {
                continue;
            }
            if let Some(w) = self.old.get((n - self.kept) as usize) {
                let k = (n - self.kept) as f32 / self.old.len() as f32;
                o = [mix(w[0], o[0], k), mix(w[1], o[1], k)];
            }
            top = [top[0].max(o[0].abs()), top[1].max(o[1].abs())];
            self.ring[n.rem_euclid(RING as i64) as usize] = o;
        }
        self.gain = to;
        self.peaks.push_back((self.made, top));
        if self.peaks.len() > 256 {
            self.peaks.pop_front();
        }
        self.made += BLOCK as i64;
    }
}

/// What the effects of a track know about its recordings.
fn around(doc: &SoundEdit, i: Option<usize>, clips: &Clips, like: Option<Arc<Pcm>>, files: &Media, wait: Wait, m: &mut Missing) -> Around {
    let mut a = Around { like, key: doc.key, scale: doc.scale, decay: 0.4, ..Default::default() };
    // The recording that is heard the longest.
    let mut long: Vec<(Id, i64, usize)> = Vec::new();
    for (k, c) in clips.all.iter().enumerate() {
        match long.iter_mut().find(|l| l.0 == c.media()) {
            Some(l) => l.1 += c.end - c.start,
            None => long.push((c.media(), c.end - c.start, k)),
        }
    }
    if let Some(l) = long.iter().max_by_key(|l| l.1) {
        let c = &clips.all[l.2];
        let g = c.volume() * c.volume();
        let h = &c.pcm().heard;
        a.print = h.noise.iter().map(|v| v * g).collect();
        a.tone = h.tone.iter().map(|v| v * g).collect();
        a.hum = h.hum;
        a.decay = c.pcm().decay();
        if let Some((media, from, to)) = i.and_then(|i| doc.tracks[i].noise_print)
            && let Some(path) = files.get(&media)
        {
            // The noise was shown to it.
            let ready = if wait == Wait::Yes { store().media_now(path).ok() } else if let State::Ready(p) = store().media(path) { Some(p) } else { None };
            match ready {
                Some(p) => {
                    let mut b = vec![[0.0; 2]; (((to - from) * RATE as f64) as usize).clamp(2048, RATE as usize * 20)];
                    p.read((from * RATE as f64) as i64, &mut b);
                    let x: Vec<f32> = b.iter().map(|s| (s[0] + s[1]) / 2.0).collect();
                    a.print = crate::spectrum::power(&x, crate::pcm::PRINT).iter().map(|v| v * g).collect();
                }
                None => m.later = true,
            }
        }
    }
    a
}

/// The effects of a track, group, shared effect or the mix, made new.
fn stages(doc: &SoundEdit, i: Option<usize>, effects: &[SoundEffect], clips: &Clips, files: &Media, wait: Wait, m: &mut Missing) -> Vec<Stage> {
    let mut out = Vec::new();
    if let Some(i) = i {
        let t = &doc.tracks[i];
        let v = asked(&t.voice, &t.fixes);
        let moves = t.line(LineOf::Clarity).is_some();
        if v.changed() || moves {
            let a = around(doc, Some(i), clips, None, files, wait, m);
            if let Some(f) = Voiced::new(&v, t.kind == Kind::Voice, &a, moves) {
                out.push(Stage { id: None, values: vec![v.clarity], now: vec![v.clarity], fx: Box::new(f) });
            }
        }
    }
    for e in effects.iter().filter(|e| e.on) {
        let fx: Box<dyn Fx> = if e.kind == PLUGIN {
            match e.plugin.as_ref().map(|p| crate::plugins::open(p, &e.values)) {
                Some(Ok(f)) => f,
                Some(Err(why)) => {
                    if !m.failed.contains(&why) {
                        m.failed.push(why);
                    }
                    continue;
                }
                None => continue,
            }
        } else {
            let like = e.like.and_then(|id| files.get(&id)).and_then(|p| match if wait == Wait::Yes { store().media_now(p).map_or_else(State::Failed, State::Ready) } else { store().media(p) } {
                State::Ready(p) => Some(p),
                State::Working(_) => {
                    m.later = true;
                    None
                }
                State::Failed(w) => {
                    m.failed.push(w);
                    None
                }
            });
            let mut a = around(doc, i, clips, like, files, wait, m);
            if e.info().name == "Remove Bleed" {
                // What the other microphones recorded, as it was.
                let mut others: Vec<Clips> = doc.tracks.iter().enumerate().filter(|(k, t)| Some(*k) != i && t.kind == Kind::Voice && !t.group && !t.mute).map(|(_, t)| Clips::new(t, doc.crossfade, files, wait)).collect();
                let (mut room, mut b) = (Room::default(), Vec::new());
                a.others = Some(Box::new(move |at, out: &mut [S]| {
                    out.fill([0.0; 2]);
                    for c in &mut others {
                        b.resize(out.len(), [0.0; 2]);
                        c.read(at, &mut b, &mut room);
                        out.iter_mut().zip(&b).for_each(|(o, b)| *o = [o[0] + b[0], o[1] + b[1]]);
                    }
                }));
            }
            fx::make(e.kind, &e.values, a)
        };
        out.push(Stage { id: Some(e.id), values: e.values.clone(), now: e.values.clone(), fx });
    }
    out
}

/// All that a set of effects is made of, but the values that change on the go.
fn made_of(doc: &SoundEdit, i: Option<usize>, effects: &[SoundEffect], clips: &Clips) -> String {
    let mut s = String::new();
    if let Some(i) = i {
        let t = &doc.tracks[i];
        s += &format!("{:?} {:?} {:?} {}", asked(&t.voice, &t.fixes), t.kind, t.noise_print, t.line(LineOf::Clarity).is_some());
    }
    for e in effects.iter().filter(|e| e.on) {
        let first = fx::needs_new(e.kind, &[0.0], &[1.0]).then(|| e.values.first());
        s += &format!("|{:?} {} {:?} {first:?} {:?}", e.id, e.kind, e.like, e.plugin.as_ref().map(|p| (&p.path, &p.id)));
    }
    if !s.is_empty() {
        s += &format!(" {} {}", doc.key, doc.scale);
        // Other recordings: other noise.
        let mut media: Vec<Id> = clips.all.iter().map(|c| c.media()).collect();
        media.dedup();
        s += &format!("{media:?}");
    }
    s
}

/// What a track's clips are made of.
fn clips_of(t: &SoundTrack, crossfade: bool, files: &Media) -> String {
    let mut s = format!("{crossfade} {:?}", t.sounds);
    for x in &t.sounds {
        s += files.get(&x.media).map_or("", |p| p);
    }
    s
}

fn at(secs: f64) -> i64 {
    (secs * RATE as f64).round() as i64
}

/// Works out a track with its effects once, for good.
fn frozen(doc: &SoundEdit, i: usize, files: &Media, wait: Wait, m: &mut Missing) -> Option<Arc<Pcm>> {
    let t = &doc.tracks[i];
    let of = format!("{} {:?} {} {} {:?} {} {} {:?}", clips_of(t, doc.crossfade, files), t.effects, t.mono, t.flip, (&t.voice, &t.fixes[..3], t.noise_print), doc.key, doc.scale, t.lines);
    let key = format!("track-{}", hash(&[of.as_bytes()]));
    let ask = || {
        let (doc, files) = (doc.clone(), files.clone());
        store().make(&key, Turn::Track, move |out, p| {
            bake(&doc, i, &files, 0.0, None, |b, k| {
                p.set(k);
                out.write(b)
            })
        })
    };
    let s = if wait == Wait::Yes { store().wait(ask).map_or_else(State::Failed, State::Ready) } else { ask() };
    match s {
        State::Ready(p) => Some(p),
        State::Working(_) => {
            m.later = true;
            None
        }
        State::Failed(e) => {
            m.failed.push(e);
            None
        }
    }
}

/// A track with its voice controls and effects, without its fader, from second `from` to
/// `to` (or until it has died away). `write` gets the samples and how far it is.
pub fn bake(doc: &SoundEdit, i: usize, files: &Media, from: f64, to: Option<f64>, mut write: impl FnMut(&[S], f64) -> Result<(), String>) -> Result<(), String> {
    // Earlier or later than the others is up to who plays it.
    let t = &SoundTrack { delay: 0.0, ..doc.tracks[i].clone() };
    let mut n = Node::new(What::Track(t.id), at(from));
    n.clips = Clips::new(t, doc.crossfade, files, Wait::Yes);
    if let Some(e) = n.clips.missing.failed.first() {
        return Err(e.clone());
    }
    let mut m = Missing::default();
    n.stages = stages(doc, Some(i), &t.effects, &n.clips, files, Wait::Yes, &mut m);
    if let Some(e) = m.failed.first() {
        return Err(e.clone());
    }
    n.measure();
    let end = to.map_or(n.clips.end() + n.tail, at);
    let start = at(from);
    let mut out = start - before(n.tail, Some(&asked(&t.voice, &t.fixes)));
    // Whole blocks, so the first one kept starts right at the start.
    out = start - blocks(start - out);
    while out < end {
        let x = out + n.late;
        n.sounds(t, x);
        n.effects(Some(t), x);
        if out >= start {
            let k = (end - out).min(BLOCK as i64) as usize;
            write(&n.buf[..k], (out - start) as f64 / (end - start).max(1) as f64)?;
        }
        out += BLOCK as i64;
    }
    Ok(())
}

impl Node {
    fn measure(&mut self) {
        self.late = self.stages.iter().map(|s| s.fx.delay() as i64).sum();
        self.tail = (self.stages.iter().map(|s| s.fx.tail()).sum::<f32>() * SR) as i64;
    }
}

impl Studio {
    pub fn new(wait: Wait) -> Studio {
        Studio { doc: Arc::new(SoundEdit::default()), files: Media::new(), wait, nodes: vec![Node::new(What::Master, 0)], pos: 0, alone: None }
    }

    /// Ready to save or measure `doc`: waits for everything it needs.
    pub fn ready(doc: &SoundEdit, files: &Media, from: f64) -> Result<Studio, String> {
        let mut s = Studio::new(Wait::Yes);
        s.seek(at(from));
        s.set(Arc::new(doc.clone()), files);
        match s.missing().failed.first() {
            Some(e) => Err(e.clone()),
            None => Ok(s),
        }
    }

    pub fn doc(&self) -> &SoundEdit {
        &self.doc
    }

    /// The edit and where its files are.
    pub fn both(&self) -> (Arc<SoundEdit>, Media) {
        (self.doc.clone(), self.files.clone())
    }

    /// Works out the first moment now, so it comes at once later.
    pub fn prepare(&mut self) {
        self.warm();
        let m = self.nodes.len() - 1;
        self.make(m, self.pos + BLOCK as i64);
    }

    pub fn pos(&self) -> i64 {
        self.pos
    }

    /// Something that isn't there yet, or can't be.
    pub fn missing(&self) -> Missing {
        let mut m = Missing::default();
        for n in &self.nodes {
            for x in [&n.missing, &n.clips.missing] {
                m.later |= x.later;
                x.failed.iter().for_each(|f| if !m.failed.contains(f) { m.failed.push(f.clone()) });
            }
        }
        m
    }

    /// Starts anywhere else.
    pub fn seek(&mut self, pos: i64) {
        self.pos = pos;
        for n in &mut self.nodes {
            (n.made, n.kept, n.cold, n.quiet) = (pos, NONE, true, 0);
            n.old.clear();
            n.gain = [f32::NAN; 4];
            n.peaks.clear();
            // Fresh ones: nothing from elsewhere rings on.
            n.made_of.clear();
        }
        let (doc, files) = (self.doc.clone(), self.files.clone());
        if !doc.tracks.is_empty() {
            self.set(doc, &files);
        }
    }

    /// Another edit: only what changed is made anew, the rest plays on.
    pub fn set(&mut self, doc: Arc<SoundEdit>, files: &Media) {
        let mut old = std::mem::take(&mut self.nodes);
        let whats: Vec<What> = doc.tracks.iter().map(|t| What::Track(t.id)).chain((0..doc.buses.len()).map(What::Bus)).chain([What::Master]).collect();
        for (k, what) in whats.iter().enumerate() {
            let i = (k < doc.tracks.len()).then_some(k);
            let mut n = match old.iter().position(|n| n.what == *what) {
                Some(p) => old.swap_remove(p),
                None => Node::new(*what, self.pos),
            };
            let effects = match what {
                What::Track(_) => &doc.tracks[k].effects,
                What::Bus(b) => &doc.buses[*b].effects,
                What::Master => &doc.master.effects,
            };
            n.missing = Missing::default();
            let mut again = false;
            if let Some(i) = i {
                let t = &doc.tracks[i];
                let of = clips_of(t, doc.crossfade, files);
                if n.clips_of != of || n.clips.missing.later {
                    n.clips = Clips::new(t, doc.crossfade, files, self.wait);
                    n.clips_of = of;
                }
                n.frozen = if t.frozen && !t.group { frozen(&doc, i, files, self.wait, &mut n.missing) } else { None };
                again = n.frozen.is_some() != n.made_of.starts_with("frozen");
                n.duck = if t.fixes[3].0 && t.fixes[3].1 > 0.0 {
                    let floor = doc.tracks.iter().filter(|v| v.kind == Kind::Voice).flat_map(|v| &v.sounds).find_map(|s| match store().media(files.get(&s.media)?) {
                        State::Ready(p) => Some(p.floor_db()),
                        _ => None,
                    });
                    let d = Duck::new(t.fixes[3].1, floor.unwrap_or(-60.0));
                    Some(match n.duck.take() {
                        Some(mut was) => {
                            (was.less, was.from) = (d.less, d.from);
                            was
                        }
                        None => d,
                    })
                } else {
                    None
                };
            }
            let of = if n.frozen.is_some() { "frozen".into() } else { made_of(&doc, i, effects, &n.clips) };
            // One that waited for something looks again.
            if of != n.made_of || again || n.stages.iter().any(|s| s.values.is_empty() && s.id.is_none()) {
                if !n.cold && self.wait == Wait::No {
                    self.go_on(&mut n, i);
                }
                n.stages = if n.frozen.is_some() { Vec::new() } else { stages(&doc, i, effects, &n.clips, files, self.wait, &mut n.missing) };
                n.made_of = if n.missing.later { format!("{of} later") } else { of };
                n.measure();
                n.cold = true;
            } else {
                for s in &mut n.stages {
                    if let Some(e) = effects.iter().find(|e| Some(e.id) == s.id)
                        && s.values != e.values
                    {
                        (s.values, s.now) = (e.values.clone(), e.values.clone());
                        s.fx.set(&s.now);
                    }
                }
            }
            self.nodes.push(n);
        }
        self.doc = doc;
        self.files = files.clone();
    }

    /// Keeps a moment more of what a track was making, to slide over to what it becomes.
    fn go_on(&self, n: &mut Node, i: Option<usize>) {
        n.kept = n.made;
        n.old.clear();
        let Some(t) = i.and_then(|_| self.doc.tracks.iter().find(|t| What::Track(t.id) == n.what)) else { return };
        if n.frozen.is_some() || t.group {
            return;
        }
        let x = n.made + n.late;
        n.sounds(t, x);
        n.effects(Some(t), x);
        let g = n.gain;
        if !g[0].is_nan() {
            n.old = n.buf.iter().map(|s| [s[0] * g[0] + s[1] * g[1], s[0] * g[2] + s[1] * g[3]]).collect();
        }
    }

    /// How a node lets its sound out at sample `x`.
    fn loud(&self, k: usize, x: i64) -> [f32; 4] {
        let (d, t) = (&*self.doc, secs(x));
        match self.nodes[k].what {
            What::Track(_) => {
                let tr = &d.tracks[k];
                let line = |of| tr.line(of).and_then(|p| line_at(p, t));
                if self.silent(k) || line(LineOf::Mute).is_some_and(|v| v >= 0.5) {
                    return [0.0; 4];
                }
                fader(tr.volume + line(LineOf::Volume).unwrap_or(0.0), tr.pan + line(LineOf::Pan).unwrap_or(0.0))
            }
            What::Bus(b) => if d.buses[b].mute { [0.0; 4] } else { fader(d.buses[b].volume, 0.0) },
            // The fader comes before the effects, so the limiter has the last word.
            What::Master => fader(0.0, 0.0),
        }
    }

    fn silent(&self, k: usize) -> bool {
        match self.alone {
            Some(id) => !(self.doc.tracks[k].id == id || self.doc.tracks[k].into == Some(id) || self.doc.tracks.iter().any(|t| t.id == id && t.into == Some(self.doc.tracks[k].id))),
            None => !self.doc.heard(k),
        }
    }

    /// Makes node `k` have everything before sample `to`.
    fn make(&mut self, k: usize, to: i64) {
        if self.nodes[k].made >= to {
            return;
        }
        let track = matches!(self.nodes[k].what, What::Track(_));
        if track && self.silent(k) && self.nodes[k].gain.iter().all(|g| *g == 0.0 || g.is_nan()) {
            // Nobody hears it: nothing is worked out.
            let n = &mut self.nodes[k];
            while n.made < to {
                n.buf.fill([0.0; 2]);
                n.let_out([0.0; 4]);
            }
            n.cold = true;
            return;
        }
        if self.nodes[k].cold {
            // First what came a little before, so its effects know it.
            let voice = track.then(|| asked(&self.doc.tracks[k].voice, &self.doc.tracks[k].fixes));
            let n = &mut self.nodes[k];
            n.cold = false;
            if n.stages.is_empty() && n.duck.is_none() {
                n.kept = n.kept.max(n.made);
            } else {
                let pre = blocks(before(n.tail, voice.as_ref()));
                n.kept = n.kept.max(n.made);
                n.made -= pre;
                // Fresh effects ring only once they have heard something.
                n.quiet = RATE as i64 * 3600;
            }
        }
        while self.nodes[k].made < to {
            self.block(k);
        }
    }

    fn block(&mut self, k: usize) {
        let doc = self.doc.clone();
        let made = self.nodes[k].made;
        let x = made + self.nodes[k].late;
        let end = x + BLOCK as i64;
        let mut buf = std::mem::take(&mut self.nodes[k].buf);
        match self.nodes[k].what {
            What::Track(id) if doc.tracks[k].group => {
                buf.fill([0.0; 2]);
                for j in 0..doc.tracks.len() {
                    if j != k && doc.tracks[j].into == Some(id) && !doc.tracks[j].group {
                        self.take(j, k, x, end, &mut buf, |_| 1.0);
                    }
                }
                self.nodes[k].buf = buf;
                self.nodes[k].effects(Some(&doc.tracks[k]), x);
            }
            What::Track(_) => {
                let n = &mut self.nodes[k];
                n.buf = buf;
                match n.frozen.clone() {
                    Some(p) => {
                        let by = (doc.tracks[k].delay * SR / 1000.0) as i64;
                        p.read(made - by, &mut n.buf);
                    }
                    None => {
                        n.sounds(&doc.tracks[k], x);
                        n.effects(Some(&doc.tracks[k]), x);
                    }
                }
            }
            What::Bus(b) => {
                buf.fill([0.0; 2]);
                for (j, t) in doc.tracks.iter().enumerate() {
                    let line = t.line(LineOf::Send(b));
                    let g = |x: i64| line.and_then(|p| line_at(p, secs(x))).unwrap_or(t.send(b)) / 100.0;
                    let (from, to) = (g(x), g(end));
                    if from > 0.0 || to > 0.0 {
                        self.take(j, k, x, end, &mut buf, |i| from + (to - from) * i as f32 / BLOCK as f32);
                    }
                }
                self.nodes[k].buf = buf;
                self.nodes[k].effects(None, x);
            }
            What::Master => {
                buf.fill([0.0; 2]);
                let g = amp(doc.master.volume);
                for j in 0..self.nodes.len() - 1 {
                    let grouped = doc.tracks.get(j).is_some_and(|t| t.into.is_some_and(|g| g != t.id && doc.track_index(g).is_some_and(|g| doc.tracks[g].group && !t.group)));
                    if !grouped {
                        self.take(j, k, x, end, &mut buf, |_| g);
                    }
                }
                self.nodes[k].buf = buf;
                self.nodes[k].effects(None, x);
            }
        }
        if let Some(mut d) = self.nodes[k].duck.take() {
            // The others' voices, from their sounds as they were recorded.
            let mut side = std::mem::take(&mut self.nodes[k].side);
            side.clear();
            side.resize(BLOCK, [0.0; 2]);
            let mut room = std::mem::take(&mut self.nodes[k].room);
            for (j, t) in doc.tracks.iter().enumerate() {
                if j != k && t.kind == Kind::Voice && !t.group && doc.heard(j) {
                    let by = (t.delay * SR / 1000.0) as i64;
                    self.nodes[j].clips.peek(made + Duck::AHEAD - by, &mut side, &mut room);
                }
            }
            let n = &mut self.nodes[k];
            d.run(&side, &mut n.buf);
            (n.side, n.room, n.duck) = (side, room, Some(d));
        }
        let to = self.loud(k, made + BLOCK as i64);
        self.nodes[k].let_out(to);
    }

    /// Adds what node `j` made from `x` to `end` to `buf`, for node `k`.
    fn take(&mut self, j: usize, k: usize, x: i64, end: i64, buf: &mut [S], g: impl Fn(usize) -> f32) {
        if j == k {
            return;
        }
        // What was before all this began can't be asked for any more, once it plays.
        if self.nodes[j].made - RING as i64 > x {
            return;
        }
        if self.nodes[j].cold && self.nodes[j].made > x && self.nodes[j].kept == NONE {
            self.nodes[j].made = x;
        }
        self.make(j, end);
        self.nodes[j].read(x, buf, g);
    }

    /// The next moments of the finished mix.
    pub fn render(&mut self, out: &mut [S]) {
        // The tracks are apart from each other: at the start, when each has a while to work
        // out, they do it side by side. So they do all along when nobody waits to hear it.
        if self.wait == Wait::Yes {
            const FAR: i64 = 16384;
            let to = self.pos + self.nodes.last().map_or(0, |n| n.late) + out.len() as i64;
            if (0..self.doc.tracks.len()).any(|k| self.alongside(k) && self.nodes[k].made < to) {
                self.aside(to + FAR, false);
            }
        }
        self.warm();
        let m = self.nodes.len() - 1;
        let to = self.pos + out.len() as i64;
        self.make(m, to);
        out.fill([0.0; 2]);
        self.nodes[m].read(self.pos, out, |_| 1.0);
        self.pos = to;
    }

    fn warm(&mut self) {
        let ahead: i64 = self.nodes.last().map_or(0, |n| n.late);
        self.aside(self.pos + ahead + BLOCK as i64, true);
    }

    /// Whether a track can be worked out without the others.
    fn alongside(&self, k: usize) -> bool {
        let n = &self.nodes[k];
        !self.doc.tracks[k].group && !n.stages.is_empty() && n.duck.is_none() && !self.silent(k)
    }

    /// Works out the tracks (all, or those that start) up to sample `to`, side by side.
    fn aside(&mut self, to: i64, starting: bool) {
        let doc = self.doc.clone();
        let cold: Vec<usize> = (0..doc.tracks.len()).filter(|k| self.alongside(*k) && (!starting || self.nodes[*k].cold)).collect();
        if cold.len() < 2 {
            return;
        }
        // Each with a mixer of its own, that has only that track.
        let mut parts: Vec<(usize, Studio)> = cold
            .iter()
            .map(|k| {
                let node = std::mem::replace(&mut self.nodes[*k], Node::hollow());
                let one = SoundEdit { tracks: vec![SoundTrack { solo: false, mute: false, into: None, ..doc.tracks[*k].clone() }], buses: Vec::new(), ..SoundEdit::default() };
                (*k, Studio { doc: Arc::new(one), files: Media::new(), wait: self.wait, nodes: vec![node], pos: self.pos, alone: None })
            })
            .collect();
        std::thread::scope(|sc| {
            for (_, s) in &mut parts {
                sc.spawn(move || s.make(0, to));
            }
        });
        for (k, mut s) in parts {
            self.nodes[k] = s.nodes.pop().expect("its one track");
        }
    }

    /// The loudest left and right of each track, each shared effect and the mix around
    /// sample `pos`.
    pub fn peaks(&self, pos: i64) -> Vec<[f32; 2]> {
        self.nodes.iter().map(|n| n.peaks.iter().rev().find(|p| p.0 <= pos).map_or([0.0; 2], |p| p.1)).collect()
    }

    /// Where everything has died away.
    pub fn end(&self) -> i64 {
        let tail = self.nodes.iter().map(|n| n.tail).max().unwrap_or(0);
        self.nodes.iter().map(|n| n.clips.end()).max().unwrap_or(0) + tail
    }
}

impl Node {
    /// Holds the place of one that is away.
    fn hollow() -> Node {
        Node { ring: Vec::new(), buf: Vec::new(), ..Node::new(What::Master, 0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::db;
    use crate::filters::tests::{at_hz, rms};
    use halos_core::sound::{Sound, Take};
    use halos_core::sound_fx::{LIMITER, REVERB, effect_named};
    use std::path::PathBuf;

    struct Here(PathBuf, Media);

    impl Here {
        fn new() -> Here {
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let d = std::env::temp_dir().join(format!("halos-studio-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
            std::fs::create_dir_all(&d).unwrap();
            Here(d, Media::new())
        }

        /// A file with these samples.
        fn file(&mut self, x: &[S]) -> Id {
            let id = Id::new();
            let p = self.0.join(format!("{}.wav", self.1.len()));
            let mut b = Vec::new();
            let n = x.len() as u32 * 8;
            b.extend(b"RIFF");
            b.extend((36 + n).to_le_bytes());
            b.extend(b"WAVEfmt ");
            b.extend(16u32.to_le_bytes());
            b.extend(3u16.to_le_bytes());
            b.extend(2u16.to_le_bytes());
            b.extend(RATE.to_le_bytes());
            b.extend((RATE * 8).to_le_bytes());
            b.extend(8u16.to_le_bytes());
            b.extend(32u16.to_le_bytes());
            b.extend(b"data");
            b.extend(n.to_le_bytes());
            x.as_flattened().iter().for_each(|v| b.extend(v.to_le_bytes()));
            std::fs::write(&p, b).unwrap();
            self.1.insert(id, p.to_string_lossy().into_owned());
            id
        }

        fn tone(&mut self, hz: f32, a: f32, secs: f32) -> Id {
            let x = crate::filters::tests::tone(hz, a, (secs * SR) as usize);
            self.file(&x)
        }
    }

    impl Drop for Here {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn play(d: &SoundEdit, h: &Here, from: f64, secs: f64) -> Vec<S> {
        let mut s = Studio::ready(d, &h.1, from).unwrap();
        let mut out = vec![[0.0; 2]; (secs * RATE as f64) as usize];
        out.chunks_mut(700).for_each(|c| s.render(c));
        out
    }

    fn edit(h: &mut Here, hz: f32) -> SoundEdit {
        let f = h.tone(hz, 0.5, 4.0);
        let mut d = SoundEdit::default();
        d.master.effects.clear();
        let t = d.add_track("A", Kind::Voice);
        d.tracks[t].sounds.push(Sound::new("A", f, 1.0, 3.0));
        d
    }

    fn jump(x: &[S]) -> f32 {
        x.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn sounds_are_where_they_are_put_to_the_sample() {
        let mut h = Here::new();
        let mut d = edit(&mut h, 440.0);
        let f = d.tracks[0].sounds[0].media;
        let want = |n: i64| ((n - 48000) as f32 / SR * 440.0 * std::f32::consts::TAU).sin() * 0.5;
        let x = play(&d, &h, 0.0, 5.0);
        assert!(x[..48000].iter().all(|s| s[0] == 0.0) && x[192001..].iter().all(|s| s[0] == 0.0));
        assert!((48200..190000).all(|i| (x[i][0] - want(i as i64)).abs() < 0.002));
        // Cut in four with effects that come out late: still the same, without a click.
        let id = d.tracks[0].sounds[0].id;
        let b = d.cut(id, 1.777).unwrap();
        d.cut(b, 2.3333).unwrap();
        for name in ["Limiter", "Fix Distortion", "Remove Clicks", "Gate"] {
            let mut e = SoundEffect::new(effect_named(name).unwrap());
            if name == "Limiter" {
                e.values = vec![0.0, 0.0, 80.0];
            }
            d.tracks[0].effects.push(e);
        }
        let y = play(&d, &h, 0.0, 5.0);
        let off = (50000..190000).map(|i| (y[i][0] - want(i as i64)).abs()).fold(0.0, f32::max);
        assert!(off < 0.02, "{off}");
        // From the middle it is the same as from the start.
        let z = play(&d, &h, 2.0, 1.0);
        let off = z.iter().zip(&y[96000..]).map(|(a, b)| (a[0] - b[0]).abs()).fold(0.0, f32::max);
        assert!(off < 1e-3, "{off}");
        // Backwards it is a mirror.
        d = edit(&mut h, 440.0);
        d.tracks[0].sounds[0].reverse = true;
        d.tracks[0].sounds[0].media = f;
        let y = play(&d, &h, 0.0, 5.0);
        let off = (1000..140000).map(|i| (y[48000 + i][0] - x[191999 - i][0]).abs()).fold(0.0, f32::max);
        assert!(off < 1e-3, "{off}");
    }

    #[test]
    fn speed_and_pitch_are_apart() {
        let mut h = Here::new();
        let mut d = edit(&mut h, 440.0);
        d.tracks[0].sounds[0].stretch = 1;
        d.tracks[0].sounds[0].set_speed(150.0);
        let x = play(&d, &h, 0.0, 4.0);
        assert!((d.tracks[0].sounds[0].len - 2.0).abs() < 1e-9);
        assert!(at_hz(&x[60000..130000], 440.0) > 0.4, "{}", at_hz(&x[60000..130000], 440.0));
        d.tracks[0].sounds[0].set_speed(100.0);
        d.tracks[0].sounds[0].pitch = 12.0;
        let x = play(&d, &h, 0.0, 4.0);
        assert!(at_hz(&x[60000..180000], 880.0) > 0.4 && at_hz(&x[60000..180000], 440.0) < 0.02);
        // Tape: both together.
        d.tracks[0].sounds[0].pitch = 0.0;
        d.tracks[0].sounds[0].stretch = 3;
        d.tracks[0].sounds[0].set_speed(200.0);
        let x = play(&d, &h, 0.0, 4.0);
        assert!(at_hz(&x[60000..110000], 880.0) > 0.45 && rms(&x[121000..]) == 0.0);
        // A click stays where it is in a slowed down sound.
        let mut c = vec![[0.0; 2]; 192000];
        for k in 1..8 {
            c[k * 24000] = [0.9; 2];
        }
        let f = h.file(&c);
        d.tracks[0].sounds[0] = Sound { stretch: 2, ..Sound::new("C", f, 0.0, 4.0) };
        d.tracks[0].sounds[0].set_speed(80.0);
        let x = play(&d, &h, 0.0, 5.0);
        for k in 1..8 {
            let at = k * 30000;
            let top = (at - 9000..at + 9000).max_by(|a, b| x[*a][0].abs().total_cmp(&x[*b][0].abs())).unwrap();
            assert!(top.abs_diff(at) < 600, "click {k} is {} samples off", top as i64 - at as i64);
        }
    }

    #[test]
    fn what_overlaps_blends_or_covers_and_nothing_clicks() {
        let mut h = Here::new();
        let mut d = edit(&mut h, 200.0);
        let f = h.tone(700.0, 0.5, 4.0);
        d.tracks[0].sounds.push(Sound::new("B", f, 2.0, 1.0));
        d.crossfade = false;
        let x = play(&d, &h, 0.0, 5.0);
        assert!(at_hz(&x[100000..140000], 700.0) > 0.48 && at_hz(&x[100000..140000], 200.0) < 0.01, "the later one is on top");
        assert!(at_hz(&x[150000..185000], 200.0) > 0.48, "and the one below goes on");
        assert!(jump(&x) < 0.06, "{}", jump(&x));
        d.crossfade = true;
        d.tracks[0].sounds[1].len = 3.0;
        let x = play(&d, &h, 0.0, 5.0);
        // In the middle of the blend both are 3 dB down.
        let (a, b) = (at_hz(&x[139000..149000], 200.0), at_hz(&x[139000..149000], 700.0));
        assert!((a - 0.354).abs() < 0.04 && (b - 0.354).abs() < 0.04, "{a} {b}");
        // Takes: each part from its own recording, and no click between.
        let g = h.tone(300.0, 0.5, 4.0);
        let mut s = Sound::new("T", f, 0.0, 4.0);
        s.takes = vec![Take { name: "1".into(), media: f, offset: 0.0 }, Take { name: "2".into(), media: g, offset: 0.0 }];
        s.parts = vec![(0.5, 0), (1.0, 1)];
        d.tracks[0].sounds = vec![s];
        let x = play(&d, &h, 0.0, 4.0);
        assert!(at_hz(&x[10000..90000], 700.0) > 0.48 && at_hz(&x[100000..190000], 300.0) > 0.48);
        assert!(jump(&x) < 0.06);
        // Again and again to fill four seconds from one.
        let one = h.tone(480.0, 0.5, 1.0);
        d.tracks[0].sounds = vec![Sound { repeat: true, ..Sound::new("R", one, 0.0, 4.0) }];
        let x = play(&d, &h, 0.0, 4.0);
        assert!(rms(&x[150000..190000]) > 0.34);
    }

    #[test]
    fn faders_sends_groups_and_solo() {
        let mut h = Here::new();
        let mut d = edit(&mut h, 440.0);
        let b = h.tone(1000.0, 0.5, 4.0);
        let t = d.add_track("B", Kind::Music);
        d.tracks[t].sounds.push(Sound::new("B", b, 1.0, 3.0));
        d.tracks[0].volume = -6.0;
        d.tracks[1].pan = 100.0;
        let mid = |x: &[S]| x[100000..180000].to_vec();
        let x = mid(&play(&d, &h, 0.0, 4.0));
        assert!((db(at_hz(&x, 440.0)) + 12.0).abs() < 0.2);
        let (l, _): (Vec<S>, Vec<S>) = x.iter().map(|s| ([s[0]; 2], [s[1]; 2])).unzip();
        assert!(at_hz(&l, 1000.0) < 0.001, "all the way right");
        d.tracks[1].solo = true;
        assert!(at_hz(&mid(&play(&d, &h, 0.0, 4.0)), 440.0) < 1e-4);
        d.tracks[1].solo = false;
        d.tracks[1].pan = 0.0;
        // A group turns both down; a line turns one up over time.
        let g = d.add_track("G", Kind::Music);
        d.tracks[g].group = true;
        d.tracks[g].volume = -10.0;
        let id = d.tracks[g].id;
        (d.tracks[0].into, d.tracks[1].into) = (Some(id), Some(id));
        d.tracks[1].set_point(LineOf::Volume, 1.0, -40.0, 0.0);
        d.tracks[1].set_point(LineOf::Volume, 3.0, 0.0, 0.0);
        let x = play(&d, &h, 0.0, 5.0);
        assert!((db(at_hz(&x[100000..180000], 440.0)) + 22.0).abs() < 0.3);
        assert!((db(at_hz(&x[94000..98000], 1000.0)) + 36.0).abs() < 1.0, "half way is -20: {}", db(at_hz(&x[94000..98000], 1000.0)));
        // Sent to the shared reverb it rings on.
        assert!(rms(&x[193000..]) == 0.0);
        d.tracks[0].set_send(0, 100.0);
        let x = play(&d, &h, 0.0, 5.0);
        assert!(db(rms(&x[196000..206000])) > -45.0, "{}", db(rms(&x[196000..206000])));
        assert!((db(at_hz(&x[100000..180000], 1000.0)) + 16.0).abs() < 3.0);
    }

    #[test]
    fn late_effects_leave_everything_together() {
        let mut h = Here::new();
        let mut c = vec![[0.0; 2]; 192000];
        c[48000] = [0.8; 2];
        let f = h.file(&c);
        let mut d = SoundEdit::default();
        for (name, fx) in [("A", None), ("B", Some("Fix Distortion")), ("C", Some("Limiter"))] {
            let t = d.add_track(name, Kind::Effects);
            d.tracks[t].sounds.push(Sound::new(name, f, 0.0, 4.0));
            d.tracks[t].volume = -12.0;
            d.tracks[t].effects.extend(fx.map(|f| SoundEffect::new(effect_named(f).unwrap())));
        }
        let g = d.add_track("G", Kind::Effects);
        d.tracks[g].group = true;
        d.tracks[g].effects.push(SoundEffect::new(effect_named("Match Tone").unwrap()));
        d.tracks[g].effects.push(SoundEffect::new(LIMITER));
        d.tracks[2].into = Some(d.tracks[g].id);
        // A shared effect that is only late.
        let b = d.add_bus("Late", effect_named("Gate").unwrap());
        d.buses[b].effects[0].values = vec![-80.0, 500.0, 1000.0];
        d.tracks[0].set_send(b, 50.0);
        let x = play(&d, &h, 0.5, 2.0);
        let loud: Vec<usize> = (0..x.len()).filter(|i| x[*i][0].abs() > 0.02).collect();
        assert!(loud.iter().all(|i| i.abs_diff(24000) <= 1), "clicks at {loud:?}");
        assert!(x[24000][0] > 0.7, "all four on the same sample: {}", x[24000][0]);
    }

    #[test]
    fn changes_while_playing_only_touch_what_changed() {
        let mut h = Here::new();
        let mut d = edit(&mut h, 440.0);
        let b = h.tone(1000.0, 0.3, 4.0);
        let t = d.add_track("B", Kind::Music);
        d.tracks[t].sounds.push(Sound::new("B", b, 0.0, 4.0));
        d.tracks[1].effects.push(SoundEffect::new(REVERB));
        for t in &d.tracks {
            for s in &t.sounds {
                store().media_now(&h.1[&s.media]).unwrap();
            }
        }
        let mut s = Studio::new(Wait::No);
        s.set(Arc::new(d.clone()), &h.1);
        s.seek(72000);
        let mut out: Vec<S> = Vec::new();
        let mut go = |s: &mut Studio, n: usize| {
            let mut b = vec![[0.0; 2]; n];
            s.render(&mut b);
            out.extend(b);
        };
        go(&mut s, 24000);
        assert!(!s.missing().later);
        // An effect more, a fader down, an effect less, a mute.
        d.tracks[0].effects.push(SoundEffect { values: vec![-3.0, 0.0, 80.0], ..SoundEffect::new(LIMITER) });
        s.set(Arc::new(d.clone()), &h.1);
        go(&mut s, 12000);
        d.tracks[0].volume = -20.0;
        s.set(Arc::new(d.clone()), &h.1);
        go(&mut s, 12000);
        d.tracks[1].effects[0].values[5] = 60.0;
        s.set(Arc::new(d.clone()), &h.1);
        go(&mut s, 12000);
        d.tracks[1].effects.clear();
        d.tracks[0].mute = true;
        s.set(Arc::new(d.clone()), &h.1);
        go(&mut s, 24000);
        assert!(jump(&out) < 0.09, "no click anywhere: {}", jump(&out));
        assert!(at_hz(&out[50000..60000], 440.0) < 0.06 && at_hz(&out[70000..], 440.0) < 1e-3);
        assert!(at_hz(&out[70000..], 1000.0) > 0.28);
        let p = s.peaks(s.pos() - 4000);
        assert_eq!(p.len(), 5, "two tracks, two shared effects, the mix");
        assert!(p[0][0] == 0.0 && (p[1][0] - 0.3).abs() < 0.02);
    }

    #[test]
    fn a_frozen_track_sounds_the_same() {
        let mut h = Here::new();
        let mut d = edit(&mut h, 440.0);
        d.tracks[0].effects.push(SoundEffect::new(REVERB));
        d.tracks[0].delay = 20.0;
        let x = play(&d, &h, 0.0, 4.5);
        d.tracks[0].frozen = true;
        let y = play(&d, &h, 0.0, 4.5);
        let off = x.iter().zip(&y).map(|(a, b)| (a[0] - b[0]).abs()).fold(0.0, f32::max);
        // (The reverb sways a little, and starts elsewhere.)
        assert!(off < 0.02, "{off}");
    }

    #[test]
    fn music_makes_room_for_a_voice() {
        let mut h = Here::new();
        let mut d = edit(&mut h, 440.0);
        let b = h.tone(1000.0, 0.3, 8.0);
        let t = d.add_track("Music", Kind::Music);
        d.tracks[t].sounds.push(Sound::new("M", b, 0.0, 8.0));
        d.tracks[t].fixes[3] = (true, 60.0);
        let x = play(&d, &h, 0.0, 8.0);
        let at = |a: usize| db(at_hz(&x[a..a + 9600], 1000.0) / 0.3);
        assert!(at(10000) > -0.5 && at(60000) < -10.0 && at(320000) > -1.0, "{} {} {}", at(10000), at(60000), at(320000));
    }

    /// What a heavy edit costs: `cargo test -p halos-audio --lib heavy -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn heavy_edit_speed() {
        let mut h = Here::new();
        let f = h.file(&crate::repair::tests::talking());
        let mut d = SoundEdit::default();
        let time = |d: &SoundEdit, h: &Here, what: &str| {
            let t = std::time::Instant::now();
            let mut s = Studio::ready(d, &h.1, 2.0).unwrap();
            let mut b = vec![[0.0; 2]; 512];
            let ready = t.elapsed();
            s.render(&mut b);
            let first = t.elapsed();
            for _ in 0..500 {
                s.render(&mut b);
            }
            let all = (t.elapsed() - first).as_secs_f64() / (500.0 * 512.0 / 48000.0);
            println!("{what}: ready {ready:.0?}, first {:.0?}, {:.2}% of a core", first - ready, all * 100.0);
        };
        for i in 0..8 {
            let t = d.add_track("V", Kind::Voice);
            d.tracks[t].sounds.push(Sound::new("V", f, 0.0, 9.0));
            if i == 0 {
                time(&d, &h, "one plain track");
            }
        }
        time(&d, &h, "eight plain tracks");
        d.tracks[0].voice.fix();
        time(&d, &h, "one fixed voice");
        d.tracks.iter_mut().for_each(|t| t.voice.fix());
        time(&d, &h, "eight fixed voices");
        d.tracks.truncate(1);
        d.tracks[0].voice = Voice::default();
        for k in 0..45 {
            d.tracks[0].effects = vec![SoundEffect::new(k)];
            time(&d, &h, halos_core::sound_fx::EFFECTS[k].name);
        }
    }

    /// Counting in starts before the first second: silence, then exactly the same.
    #[test]
    fn it_plays_from_before_the_start() {
        let x = crate::filters::tests::tone(440.0, 0.4, 48000);
        let id = Id::new();
        let mut d = SoundEdit::default();
        let t = d.add_track("One", halos_core::sound::Kind::Voice);
        d.tracks[t].effects.push(halos_core::sound::SoundEffect::new(LIMITER));
        d.tracks[t].sounds.push(Sound::new("One", id, 0.25, 1.0));
        let files = Media::from([(id, crate::pcm::as_file(&x))]);
        let play = |from: i64| {
            let mut s = Studio::ready(&d, &files, 0.0).unwrap();
            s.seek(from);
            let mut out = vec![[0.0; 2]; 60000 + (-from) as usize];
            out.chunks_mut(512).for_each(|c| s.render(c));
            out.split_off((-from) as usize)
        };
        let (a, b) = (play(0), play(-48000));
        let off = a.iter().zip(&b).map(|(a, b)| (a[0] - b[0]).abs()).fold(0.0, f32::max);
        assert!(off < 1e-3 && b[20000][0].abs() + b[20030][0].abs() > 0.01, "{off}");
    }
}
