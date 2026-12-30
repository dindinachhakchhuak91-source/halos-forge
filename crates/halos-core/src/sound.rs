//! The sound edit (the Audio Edit workspace): tracks of sounds with their effects, voice
//! settings, volume lines, takes, tuned notes, markers and words, and every change to them.
//! It only says what is heard; `halos-audio` makes it heard. The app and the AI tools
//! change it through the same functions here, and [`SoundSteps`] remembers every step.
//!
//! Times are seconds. A sound reads its media file from `offset` on, `speed` percent as
//! fast; nothing here ever changes a file.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::model::Id;
use crate::sound_fx::{EFFECTS, EffectInfo, Voice, bend};

/// The shortest sound left by a cut.
pub const MIN_LEN: f64 = 0.005;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Kind {
    #[default]
    Voice,
    Music,
    Ambience,
    Effects,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Voice, Kind::Music, Kind::Ambience, Kind::Effects];

    pub fn name(self) -> &'static str {
        ["Voice", "Music", "Ambience", "Effects"][self as usize]
    }

    pub fn color(self) -> [u8; 3] {
        [[249, 115, 22], [20, 184, 166], [132, 204, 22], [14, 165, 233]][self as usize]
    }
}

/// One of several recordings of the same part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Take {
    pub name: String,
    pub media: Id,
    /// Where in the file the sound's start is.
    pub offset: f64,
}

/// A sung or spoken note: where it is in the file, how long, the pitch it was sung at and
/// the pitch it is moved to (60 is middle C).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub at: f64,
    pub len: f64,
    pub pitch: f32,
    pub to: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MendKind {
    /// Filled from what is around it.
    Heal,
    /// Turned down (by `Mend::db`).
    Quieter,
    /// Only what is inside is kept (the other half of taking it out).
    Only,
}

/// A repair to one area of the spectrum: (seconds in the file, Hz) corners of a closed
/// shape, or the middle line of a brush stroke `brush` wide.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mend {
    pub kind: MendKind,
    pub shape: Vec<(f64, f32)>,
    /// Half the brush's width: seconds and octaves (0 = a closed shape).
    #[serde(default)]
    pub brush: (f64, f32),
    #[serde(default)]
    pub db: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sound {
    pub id: Id,
    pub name: String,
    pub media: Id,
    /// Where it sits, and how long it plays, in seconds.
    pub start: f64,
    pub len: f64,
    /// Where it starts reading its file, in seconds of the file.
    pub offset: f64,
    pub fade_in: f32,
    pub fade_out: f32,
    /// How its fades bend, in [`crate::sound_fx::SHAPES`].
    pub shape: usize,
    pub volume: f32,
    /// Semitones; the speed stays.
    pub pitch: f32,
    /// Percent; the pitch stays (but for Tape).
    pub speed: f32,
    /// What it is, so stretching keeps it clean: voice, music, drums, tape.
    pub stretch: usize,
    pub reverse: bool,
    pub muted: bool,
    /// Starts again from `offset` when its file ends.
    pub repeat: bool,
    pub locked: bool,
    pub takes: Vec<Take>,
    /// Which take is heard: (where the part ends, 0 to 1; its place in `takes`).
    pub parts: Vec<(f32, usize)>,
    /// Takes are switched without a crossfade.
    pub hard_joins: bool,
    /// Which side of the file is heard, in [`SIDES`].
    pub sides: usize,
    pub notes: Vec<Note>,
    /// How even the notes are held, percent.
    pub steady: f32,
    pub mends: Vec<Mend>,
}

impl Default for Sound {
    fn default() -> Self {
        Sound {
            id: Id::new(),
            name: String::new(),
            media: Id::new(),
            start: 0.0,
            len: 1.0,
            offset: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            shape: 1,
            volume: 0.0,
            pitch: 0.0,
            speed: 100.0,
            stretch: 0,
            reverse: false,
            muted: false,
            repeat: false,
            locked: false,
            takes: Vec::new(),
            parts: Vec::new(),
            hard_joins: false,
            sides: 0,
            notes: Vec::new(),
            steady: 0.0,
            mends: Vec::new(),
        }
    }
}

/// Which side of a file is heard, for recordings with only one good side.
pub const SIDES: [&str; 4] = ["Both", "Left", "Right", "Swapped"];

impl Sound {
    pub fn new(name: &str, media: Id, start: f64, len: f64) -> Sound {
        Sound { name: name.into(), media, start, len: len.max(MIN_LEN), ..Default::default() }
    }

    pub fn end(&self) -> f64 {
        self.start + self.len
    }

    pub fn holds(&self, t: f64) -> bool {
        (self.start..self.end()).contains(&t)
    }

    /// Seconds of the file per second heard.
    pub fn rate(&self) -> f64 {
        (self.speed as f64 / 100.0).clamp(0.05, 20.0)
    }

    /// The second of the file heard at `t` (sequence time).
    pub fn source_at(&self, t: f64) -> f64 {
        let into = t - self.start;
        self.offset + if self.reverse { self.len - into } else { into } * self.rate()
    }

    /// When a second of the file is heard.
    pub fn heard_at(&self, source: f64) -> f64 {
        let into = (source - self.offset) / self.rate();
        self.start + if self.reverse { self.len - into } else { into }
    }

    /// How much its fades let through, `t` seconds in.
    pub fn fade(&self, t: f64) -> f32 {
        let i = if self.fade_in > 0.0 { (t as f32 / self.fade_in).clamp(0.0, 1.0) } else { 1.0 };
        let o = if self.fade_out > 0.0 { ((self.len - t) as f32 / self.fade_out).clamp(0.0, 1.0) } else { 1.0 };
        bend(self.shape, i) * bend(self.shape, o)
    }

    /// The part that is heard `u` (0 to 1) of the way: its number.
    pub fn part_at(&self, u: f32) -> usize {
        self.parts.iter().position(|p| u < p.0).unwrap_or(self.parts.len().saturating_sub(1))
    }

    /// Cuts it in two at `t` (sequence time): it becomes the first half, and the other
    /// half is returned.
    fn cut_at(&mut self, t: f64) -> Option<Sound> {
        if t <= self.start + MIN_LEN || t >= self.end() - MIN_LEN {
            return None;
        }
        let mut b = self.clone();
        b.id = Id::new();
        b.trim_start(t);
        self.trim_end(t);
        (self.fade_out, b.fade_in) = (0.0, 0.0);
        Some(b)
    }

    /// Moves its start to `t`, keeping what is heard where it is.
    pub fn trim_start(&mut self, t: f64) {
        let t = t.min(self.end() - MIN_LEN);
        let by = t - self.start;
        if !self.reverse {
            let read = by * self.rate();
            self.offset += read;
            self.takes.iter_mut().for_each(|k| k.offset += read);
        }
        self.reshape(by / self.len, 1.0);
        self.start = t;
        self.len -= by;
        self.fit_fades();
    }

    /// Moves its end to `t`.
    pub fn trim_end(&mut self, t: f64) {
        let len = (t - self.start).max(MIN_LEN);
        if self.reverse {
            let read = (self.len - len) * self.rate();
            self.offset += read;
            self.takes.iter_mut().for_each(|k| k.offset += read);
        }
        self.reshape(0.0, len / self.len);
        self.len = len;
        self.fit_fades();
    }

    /// Keeps the takes' parts where they are when only `from..to` of it (0 to 1) stays.
    fn reshape(&mut self, from: f64, to: f64) {
        if self.parts.is_empty() || to <= from {
            return;
        }
        let mut out: Vec<(f32, usize)> = Vec::new();
        for (end, k) in &self.parts {
            let e = ((*end as f64 - from) / (to - from)) as f32;
            if e > 0.001 {
                out.push((e.min(1.0), *k));
            }
            if e >= 1.0 {
                break;
            }
        }
        match out.last_mut() {
            Some(l) => l.0 = 1.0,
            None => out.push((1.0, self.parts.last().map_or(0, |p| p.1))),
        }
        self.parts = out;
    }

    fn fit_fades(&mut self) {
        let all = self.fade_in + self.fade_out;
        if all as f64 > self.len {
            let k = self.len as f32 / all;
            (self.fade_in, self.fade_out) = (self.fade_in * k, self.fade_out * k);
        }
    }

    /// Another speed: it gets longer or shorter from its start.
    pub fn set_speed(&mut self, percent: f32) {
        let percent = percent.clamp(5.0, 2000.0);
        self.len = (self.len * self.speed as f64 / percent as f64).max(MIN_LEN);
        self.speed = percent;
        self.fit_fades();
    }

    /// Hears one take through the whole sound.
    pub fn use_take(&mut self, k: usize) {
        if k < self.takes.len() {
            self.parts = vec![(1.0, k)];
        }
    }

    /// Forgets a take; what was heard of it is heard from the one before. The last stays.
    pub fn remove_take(&mut self, k: usize) {
        if k >= self.takes.len() || self.takes.len() < 2 {
            return;
        }
        self.takes.remove(k);
        for p in &mut self.parts {
            if p.1 > k || p.1 == k && k > 0 {
                p.1 -= 1;
            }
        }
        let mut out: Vec<(f32, usize)> = Vec::new();
        for p in std::mem::take(&mut self.parts) {
            match out.last_mut().filter(|l| l.1 == p.1) {
                Some(l) => l.0 = p.0,
                None => out.push(p),
            }
        }
        self.parts = out;
    }

    /// Hears take `k` between `a` and `b` (0 to 1 of the sound).
    pub fn use_take_in(&mut self, a: f32, b: f32, k: usize) {
        if k >= self.takes.len() || b <= a {
            return;
        }
        let was = |u: f32, s: &Sound| s.parts.get(s.part_at(u)).map_or(0, |p| p.1);
        let mut ends: Vec<f32> = self.parts.iter().map(|p| p.0).chain([a, b, 1.0]).filter(|e| *e > 0.001).collect();
        ends.sort_by(f32::total_cmp);
        ends.dedup_by(|x, y| (*x - *y).abs() < 0.001);
        let mut from = 0.0;
        let mut out: Vec<(f32, usize)> = Vec::new();
        for e in ends {
            let mid = (from + e) / 2.0;
            let k = if (a..b).contains(&mid) { k } else { was(mid, self) };
            match out.last_mut() {
                Some(l) if l.1 == k => l.0 = e,
                _ => out.push((e, k)),
            }
            from = e;
        }
        self.parts = out;
    }
}

/// An effect made by others, and how it was left.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Plugin {
    pub path: String,
    pub id: String,
    pub name: String,
    /// Its controls: id, name, lowest, highest, start.
    pub controls: Vec<(u32, String, f32, f32, f32)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundEffect {
    pub id: Id,
    /// Its place in [`EFFECTS`]; saved by name.
    #[serde(with = "effect_name")]
    pub kind: usize,
    pub on: bool,
    pub values: Vec<f32>,
    /// The sound it listens to (Real Room's room, the one Match Tone and Match Room follow).
    #[serde(default)]
    pub like: Option<Id>,
    #[serde(default)]
    pub plugin: Option<Plugin>,
}

mod effect_name {
    use super::EFFECTS;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(k: &usize, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(EFFECTS[(*k).min(EFFECTS.len() - 1)].name)
    }

    pub fn deserialize<'d, D: Deserializer<'d>>(d: D) -> Result<usize, D::Error> {
        let name = String::deserialize(d)?;
        crate::sound_fx::effect_named(&name).ok_or_else(|| serde::de::Error::custom(format!("no effect called {name}")))
    }
}

impl SoundEffect {
    pub fn new(kind: usize) -> SoundEffect {
        SoundEffect { id: Id::new(), kind, on: true, values: EFFECTS[kind].controls.iter().map(|c| c.3).collect(), like: None, plugin: None }
    }

    /// One every edit starts with: always the same, so an edit nothing was done to is too.
    fn first(id: u128, kind: usize) -> SoundEffect {
        SoundEffect { id: Id(uuid::Uuid::from_u128(id)), ..SoundEffect::new(kind) }
    }

    pub fn info(&self) -> &'static EffectInfo {
        &EFFECTS[self.kind]
    }

    pub fn name(&self) -> &str {
        self.plugin.as_ref().map_or(self.info().name, |p| &p.name)
    }
}

/// What a line over a track changes while it plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineOf {
    /// Decibels on top of the fader.
    Volume,
    /// -100 left to 100 right, on top of the track's own.
    Pan,
    /// 1 is silent.
    Mute,
    /// Percent sent to a shared effect.
    Send(usize),
    /// Percent of the voice's clarity.
    Clarity,
    /// One control of an effect.
    Effect(Id, usize),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub of: LineOf,
    /// (seconds, value), in order.
    pub points: Vec<(f64, f32)>,
}

/// The value of a line at `t`: straight between its points.
pub fn line_at(points: &[(f64, f32)], t: f64) -> Option<f32> {
    let i = points.partition_point(|p| p.0 <= t);
    Some(match (i.checked_sub(1).and_then(|k| points.get(k)), points.get(i)) {
        (Some(a), Some(b)) => a.1 + (b.1 - a.1) * ((t - a.0) / (b.0 - a.0).max(1e-9)) as f32,
        (Some(p), None) | (None, Some(p)) => p.1,
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundTrack {
    pub id: Id,
    pub name: String,
    pub kind: Kind,
    /// Its own color, or its kind's.
    pub color: Option<[u8; 3]>,
    pub sounds: Vec<Sound>,
    /// Fader in decibels, and left/right from -100 to 100.
    pub volume: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    /// Ready to record.
    pub armed: bool,
    pub locked: bool,
    /// Its effects are worked out once and kept, to save power.
    pub frozen: bool,
    pub voice: Voice,
    /// The quick fixes: on, and how much (percent), as in [`crate::sound_fx::FIXES`].
    pub fixes: [(bool, f32); 4],
    pub effects: Vec<SoundEffect>,
    /// Percent sent to each shared effect, as in [`SoundEdit::buses`].
    pub sends: Vec<f32>,
    /// Earlier or later than the others, in milliseconds.
    pub delay: f32,
    pub mono: bool,
    pub flip: bool,
    pub lines: Vec<Line>,
    /// A group: other tracks go `into` it, and it has no sounds of its own.
    pub group: bool,
    /// The group it goes into, or straight to the master.
    pub into: Option<Id>,
    /// What it records, by name ("" = the microphone Windows uses).
    pub input: String,
    /// The part where only noise is heard: (media, from, to) in seconds of the file.
    pub noise_print: Option<(Id, f64, f64)>,
}

impl Default for SoundTrack {
    fn default() -> Self {
        SoundTrack {
            id: Id::new(),
            name: String::new(),
            kind: Kind::Voice,
            color: None,
            sounds: Vec::new(),
            volume: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            armed: false,
            locked: false,
            frozen: false,
            voice: Voice::default(),
            fixes: [(false, 50.0); 4],
            effects: Vec::new(),
            sends: Vec::new(),
            delay: 0.0,
            mono: false,
            flip: false,
            lines: Vec::new(),
            group: false,
            into: None,
            input: String::new(),
            noise_print: None,
        }
    }
}

impl SoundTrack {
    pub fn new(name: &str, kind: Kind) -> SoundTrack {
        SoundTrack { name: name.into(), kind, ..Default::default() }
    }

    pub fn tint(&self) -> [u8; 3] {
        self.color.unwrap_or(self.kind.color())
    }

    pub fn end(&self) -> f64 {
        self.sounds.iter().map(Sound::end).fold(0.0, f64::max)
    }

    pub fn send(&self, bus: usize) -> f32 {
        self.sends.get(bus).copied().unwrap_or(0.0)
    }

    pub fn set_send(&mut self, bus: usize, percent: f32) {
        if self.sends.len() <= bus {
            self.sends.resize(bus + 1, 0.0);
        }
        self.sends[bus] = percent;
    }

    pub fn line(&self, of: LineOf) -> Option<&[(f64, f32)]> {
        self.lines.iter().find(|l| l.of == of).map(|l| &l.points[..]).filter(|p| !p.is_empty())
    }

    /// The line's points, made if there are none.
    pub fn line_mut(&mut self, of: LineOf) -> &mut Vec<(f64, f32)> {
        let i = self.lines.iter().position(|l| l.of == of).unwrap_or_else(|| {
            self.lines.push(Line { of, points: Vec::new() });
            self.lines.len() - 1
        });
        &mut self.lines[i].points
    }

    /// Puts a point on a line; one closer than `near` seconds moves instead.
    pub fn set_point(&mut self, of: LineOf, at: f64, v: f32, near: f64) {
        let p = self.line_mut(of);
        p.retain(|q| (q.0 - at).abs() > near);
        let i = p.partition_point(|q| q.0 < at);
        p.insert(i, (at.max(0.0), v));
    }

    pub fn effect(&self, id: Id) -> Option<&SoundEffect> {
        self.effects.iter().find(|e| e.id == id)
    }

    pub fn sort(&mut self) {
        self.sounds.sort_by(|a, b| a.start.total_cmp(&b.start));
    }

    /// Removes `a..b` (sequence seconds) from its sounds. With `close`, what is after it
    /// moves up. Locked sounds stay whole. True if anything changed.
    pub fn remove_part(&mut self, a: f64, b: f64, close: bool) -> bool {
        if b - a < 1e-6 || self.locked {
            return false;
        }
        let mut out = Vec::with_capacity(self.sounds.len() + 1);
        let mut changed = false;
        for mut s in std::mem::take(&mut self.sounds) {
            if s.locked {
                out.push(s);
                continue;
            }
            if s.end() <= a + 1e-9 {
                out.push(s);
                continue;
            }
            if s.start >= b - 1e-9 {
                if close {
                    s.start -= b - a;
                    changed = true;
                }
                out.push(s);
                continue;
            }
            changed = true;
            let tail = if s.end() > b + MIN_LEN {
                let mut t = s.clone();
                t.id = Id::new();
                t.trim_start(b);
                t.fade_in = 0.0;
                if close {
                    t.start -= b - a;
                }
                Some(t)
            } else {
                None
            };
            if s.start < a - MIN_LEN {
                s.trim_end(a);
                s.fade_out = 0.0;
                out.push(s);
            }
            out.extend(tail);
        }
        self.sounds = out;
        if close {
            // Its lines and what they say move with the sound.
            for l in &mut self.lines {
                l.points.retain(|p| p.0 < a || p.0 >= b);
                l.points.iter_mut().filter(|p| p.0 >= b).for_each(|p| p.0 -= b - a);
            }
        }
        self.sort();
        changed
    }

    /// Moves everything from `at` on by `by` seconds later.
    pub fn make_room(&mut self, at: f64, by: f64) {
        for s in &mut self.sounds {
            if s.start >= at - 1e-9 && !s.locked {
                s.start += by;
            }
        }
        for l in &mut self.lines {
            l.points.iter_mut().filter(|p| p.0 >= at).for_each(|p| p.0 += by);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Said {
    Word,
    /// "Um", "uh", "you know".
    Filler,
    Pause,
    /// Said again, better, right after.
    Retake,
}

/// A word, and where it is in the file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub text: String,
    pub start: f32,
    pub end: f32,
    pub kind: Said,
}

/// The words of one media file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Words {
    pub media: Id,
    pub words: Arc<Vec<Word>>,
    /// Who speaks from a word on: (its place in `words`, the place in [`SoundEdit::people`]).
    #[serde(default)]
    pub who: Vec<(usize, usize)>,
}

impl Words {
    pub fn speaker(&self, word: usize) -> usize {
        self.who.iter().rev().find(|w| w.0 <= word).map_or(0, |w| w.1)
    }

    /// Says who speaks the words from `a` to `b` (not `b` itself).
    pub fn set_speaker(&mut self, a: usize, b: usize, who: usize) {
        let after = self.speaker(b);
        self.who.retain(|w| w.0 < a || w.0 > b);
        self.who.push((a, who));
        if b < self.words.len() {
            self.who.push((b, after));
        }
        self.who.sort_by_key(|w| w.0);
        self.who.dedup_by_key(|w| w.1);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MarkKind {
    Marker,
    Chapter,
    Region,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundMark {
    pub kind: MarkKind,
    pub at: f64,
    /// A region's length in seconds.
    pub len: f64,
    pub name: String,
}

/// A shared effect: tracks send some of their sound to it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bus {
    pub name: String,
    pub volume: f32,
    pub mute: bool,
    pub effects: Vec<SoundEffect>,
}

/// The whole mix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Master {
    pub volume: f32,
    pub effects: Vec<SoundEffect>,
}

impl Default for Master {
    fn default() -> Self {
        // Off until asked for, except the limiter that keeps the mix from being cut off.
        let mut limiter = SoundEffect::first(1, crate::sound_fx::LIMITER);
        limiter.values = vec![-1.0, 0.0, 80.0];
        Master { volume: 0.0, effects: vec![limiter] }
    }
}

/// How the tracks were mixed, to compare with another way.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mix {
    /// Track, volume, pan, mute, solo, sends.
    pub tracks: Vec<(Id, f32, f32, bool, bool, Vec<f32>)>,
    pub buses: Vec<f32>,
    pub master: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundEdit {
    pub tracks: Vec<SoundTrack>,
    pub buses: Vec<Bus>,
    pub master: Master,
    pub marks: Vec<SoundMark>,
    pub words: Vec<Words>,
    pub people: Vec<String>,
    pub tempo: f32,
    /// What the finished sound is made for, in [`crate::sound_fx::TARGETS`].
    pub target: usize,
    /// Sounds that overlap on a track blend into each other.
    pub crossfade: bool,
    /// The key notes are tuned to.
    pub key: usize,
    pub scale: usize,
    pub mixes: [Option<Mix>; 3],
    pub mix: usize,
    /// The video edit's audio tracks whose sound came here: sent back, the finished sound
    /// takes their place.
    pub taken: Vec<Id>,
}

impl Default for SoundEdit {
    fn default() -> Self {
        let bus = |name: &str, kind, volume, mix: usize| {
            let mut e = SoundEffect::first(kind as u128 + 100, kind);
            // Only the effect: the sound itself comes from its track.
            e.values[mix] = 100.0;
            Bus { name: name.into(), volume, mute: false, effects: vec![e] }
        };
        SoundEdit {
            tracks: Vec::new(),
            buses: vec![bus("Reverb", crate::sound_fx::REVERB, -6.0, 5), bus("Echo", crate::sound_fx::ECHO, -9.0, 3)],
            master: Master::default(),
            marks: Vec::new(),
            words: Vec::new(),
            people: Vec::new(),
            tempo: 120.0,
            target: 0,
            crossfade: true,
            key: 0,
            scale: 1,
            mixes: [None, None, None],
            mix: 0,
            taken: Vec::new(),
        }
    }
}

/// Where effects can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rack {
    /// A track, by its place.
    Track(usize),
    /// A shared effect, as in [`SoundEdit::buses`].
    Bus(usize),
    Master,
}

/// A word on the timeline: (words list, word, track, when it is heard); `cut` ones are no
/// longer heard, and their time is where they would come back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeardWord {
    pub list: usize,
    pub word: usize,
    pub track: usize,
    pub start: f64,
    pub end: f64,
    pub cut: bool,
}

/// Words said in one go by one person.
#[derive(Debug, Clone, PartialEq)]
pub struct Spoken {
    pub who: usize,
    pub list: usize,
    pub track: usize,
    pub words: Vec<HeardWord>,
}

impl Mend {
    /// A box from `a` to `b` seconds of the file and `lo` to `hi` Hz.
    pub fn area(a: f64, b: f64, lo: f32, hi: f32) -> Mend {
        Mend { kind: MendKind::Heal, shape: vec![(a, lo), (b, lo), (b, hi), (a, hi)], brush: (0.0, 0.0), db: 0.0 }
    }
}

/// How much of a long pause stays when pauses are cut.
pub const PAUSE_KEPT: f64 = 0.5;

impl SoundEdit {
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    /// Nothing was ever done with sound: projects don't save it then.
    pub fn untouched(&self) -> bool {
        *self == SoundEdit::default()
    }

    pub fn length(&self) -> f64 {
        self.tracks.iter().map(SoundTrack::end).fold(0.0, f64::max)
    }

    pub fn track_index(&self, id: Id) -> Option<usize> {
        self.tracks.iter().position(|t| t.id == id)
    }

    /// (track, place) of a sound.
    pub fn find(&self, id: Id) -> Option<(usize, usize)> {
        self.tracks.iter().enumerate().find_map(|(i, t)| t.sounds.iter().position(|s| s.id == id).map(|k| (i, k)))
    }

    pub fn sound(&self, id: Id) -> Option<&Sound> {
        self.find(id).map(|(t, k)| &self.tracks[t].sounds[k])
    }

    pub fn sound_mut(&mut self, id: Id) -> Option<&mut Sound> {
        self.find(id).map(|(t, k)| &mut self.tracks[t].sounds[k])
    }

    /// Whether a track is heard: not muted (nor its group), and no other one plays alone.
    pub fn heard(&self, track: usize) -> bool {
        let Some(t) = self.tracks.get(track) else { return false };
        let up = t.into.and_then(|g| self.track_index(g)).filter(|g| *g != track);
        if t.mute || up.is_some_and(|g| self.tracks[g].mute) {
            return false;
        }
        if !self.tracks.iter().any(|t| t.solo) {
            return true;
        }
        // Solo a group and its tracks are heard; solo one of them and the group lets it by.
        t.solo || up.is_some_and(|g| self.tracks[g].solo) || t.group && self.tracks.iter().any(|m| m.solo && m.into == Some(t.id))
    }

    /// Adds a track with a name nobody has yet. Returns its place.
    pub fn add_track(&mut self, name: &str, kind: Kind) -> usize {
        let mut free = name.to_string();
        let mut n = 1;
        while self.tracks.iter().any(|t| t.name == free) {
            n += 1;
            free = format!("{name} {n}");
        }
        self.tracks.push(SoundTrack::new(&free, kind));
        self.tracks.len() - 1
    }

    pub fn remove_track(&mut self, i: usize) {
        if i < self.tracks.len() {
            let t = self.tracks.remove(i);
            self.tracks.iter_mut().filter(|m| m.into == Some(t.id)).for_each(|m| m.into = None);
        }
    }

    pub fn duplicate_track(&mut self, i: usize) -> usize {
        let mut t = self.tracks[i].clone();
        t.id = Id::new();
        t.name += " copy";
        t.armed = false;
        let mut same = Vec::new();
        for e in &mut t.effects {
            let was = std::mem::replace(&mut e.id, Id::new());
            same.push((was, e.id));
        }
        for l in &mut t.lines {
            if let LineOf::Effect(e, _) = &mut l.of
                && let Some(n) = same.iter().find(|s| s.0 == *e)
            {
                *e = n.1;
            }
        }
        t.sounds.iter_mut().for_each(|s| s.id = Id::new());
        self.tracks.insert(i + 1, t);
        i + 1
    }

    /// Another shared effect every track can send to.
    pub fn add_bus(&mut self, name: &str, effect: usize) -> usize {
        let mut e = SoundEffect::new(effect);
        if let Some(m) = e.info().controls.iter().position(|c| c.0 == "Mix") {
            e.values[m] = 100.0;
        }
        self.buses.push(Bus { name: name.into(), volume: -6.0, mute: false, effects: vec![e] });
        self.buses.len() - 1
    }

    pub fn remove_bus(&mut self, b: usize) {
        if b >= 2 && b < self.buses.len() {
            self.buses.remove(b);
            for t in &mut self.tracks {
                if b < t.sends.len() {
                    t.sends.remove(b);
                }
                t.lines.retain(|l| l.of != LineOf::Send(b));
                for l in &mut t.lines {
                    if let LineOf::Send(k) = &mut l.of
                        && *k > b
                    {
                        *k -= 1;
                    }
                }
            }
        }
    }

    pub fn rack(&self, r: Rack) -> Option<&Vec<SoundEffect>> {
        match r {
            Rack::Track(i) => self.tracks.get(i).map(|t| &t.effects),
            Rack::Bus(b) => self.buses.get(b).map(|b| &b.effects),
            Rack::Master => Some(&self.master.effects),
        }
    }

    pub fn rack_mut(&mut self, r: Rack) -> Option<&mut Vec<SoundEffect>> {
        match r {
            Rack::Track(i) => self.tracks.get_mut(i).map(|t| &mut t.effects),
            Rack::Bus(b) => self.buses.get_mut(b).map(|b| &mut b.effects),
            Rack::Master => Some(&mut self.master.effects),
        }
    }

    // -- editing ----------------------------------------------------------------------

    /// Cuts a sound in two at `t`. Returns the second half.
    pub fn cut(&mut self, id: Id, t: f64) -> Option<Id> {
        let (i, k) = self.find(id)?;
        if self.tracks[i].locked || self.tracks[i].sounds[k].locked {
            return None;
        }
        let b = self.tracks[i].sounds[k].cut_at(t)?;
        let new = b.id;
        self.tracks[i].sounds.insert(k + 1, b);
        Some(new)
    }

    /// Takes sounds away; with `close`, what follows each on its track moves up.
    pub fn delete(&mut self, ids: &[Id], close: bool) -> usize {
        let mut n = 0;
        for id in ids {
            let Some((i, k)) = self.find(*id) else { continue };
            let t = &mut self.tracks[i];
            if t.locked || t.sounds[k].locked {
                continue;
            }
            let s = t.sounds.remove(k);
            n += 1;
            if close {
                // Only the gap it leaves: another sound over it keeps its place.
                let next = t.sounds.iter().filter(|o| o.start >= s.start).map(|o| o.start).fold(f64::INFINITY, f64::min);
                let by = next.min(s.end()) - s.start;
                if by > 0.0 && !t.sounds.iter().any(|o| o.start < s.start && o.end() > s.start + 1e-6) {
                    t.sounds.iter_mut().filter(|o| o.start >= s.end() - 1e-6 && !o.locked).for_each(|o| o.start -= by);
                }
            }
        }
        n
    }

    /// The tracks a picked part covers, or all of them.
    fn those(&self, tracks: &[usize]) -> Vec<usize> {
        if tracks.is_empty() { (0..self.tracks.len()).collect() } else { tracks.iter().copied().filter(|i| *i < self.tracks.len()).collect() }
    }

    /// Removes `a..b` from `tracks` (none = all). `close` moves the rest up; over all
    /// tracks the markers go along.
    pub fn remove_range(&mut self, tracks: &[usize], a: f64, b: f64, close: bool) -> bool {
        let list = self.those(tracks);
        let mut any = false;
        for i in &list {
            any |= self.tracks[*i].remove_part(a, b, close);
        }
        if close && list.len() == self.tracks.len() {
            self.marks.retain_mut(|m| {
                if m.at >= b {
                    m.at -= b - a;
                } else if m.at >= a && m.kind != MarkKind::Region {
                    return false;
                } else {
                    let end = m.at + m.len;
                    let gone = (end.min(b) - m.at.max(a)).max(0.0);
                    if m.at > a {
                        m.at = a;
                    }
                    m.len -= gone;
                    return m.kind != MarkKind::Region || m.len > 0.01;
                }
                true
            });
        }
        any
    }

    /// Keeps only `a..b` of `tracks`, where it is: the other tracks stay in time with it.
    pub fn keep_part(&mut self, tracks: &[usize], a: f64, b: f64) -> bool {
        let end = self.length() + 1.0;
        self.remove_range(tracks, b, end, false) | self.remove_range(tracks, 0.0, a, false)
    }

    /// Cuts the sounds of `tracks` (none = all) at `a` and `b`; returns what is inside.
    pub fn cut_free(&mut self, tracks: &[usize], a: f64, b: f64) -> Vec<Id> {
        let mut inside = Vec::new();
        for i in (0..self.tracks.len()).filter(|i| tracks.is_empty() || tracks.contains(i)) {
            for id in self.tracks[i].sounds.iter().filter(|s| s.start < b && s.end() > a).map(|s| s.id).collect::<Vec<_>>() {
                let id = self.cut(id, a).unwrap_or(id);
                self.cut(id, b);
                inside.push(id);
            }
        }
        inside
    }

    /// Repairs areas of the spectrum of a sound. [`MendKind::Only`] also puts what was in
    /// them on a track of its own, whose place is returned.
    pub fn mend(&mut self, id: Id, shapes: Vec<Mend>, what: MendKind) -> Result<Option<usize>, &'static str> {
        let (i, k) = self.find(id).ok_or("The sound isn't there any more")?;
        if self.tracks[i].locked || self.tracks[i].sounds[k].locked {
            return Err("It is locked");
        }
        let mut new = None;
        if what == MendKind::Only {
            let mut one = self.tracks[i].sounds[k].clone();
            one.id = Id::new();
            one.name = format!("{}: taken out", one.name);
            one.mends.extend(shapes.iter().cloned().map(|m| Mend { kind: MendKind::Only, ..m }));
            let (volume, pan) = (self.tracks[i].volume, self.tracks[i].pan);
            let t = self.add_track("Taken Out", Kind::Effects);
            (self.tracks[t].volume, self.tracks[t].pan) = (volume, pan);
            self.tracks[t].sounds.push(one);
            new = Some(t);
        }
        let quieter = what == MendKind::Quieter;
        let kind = if quieter { MendKind::Quieter } else { MendKind::Heal };
        self.tracks[i].sounds[k].mends.extend(shapes.into_iter().map(|m| Mend { kind, db: if !quieter { 0.0 } else if m.db < 0.0 { m.db } else { -12.0 }, ..m }));
        Ok(new)
    }

    /// Puts another file, `secs` long, in a sound's place.
    pub fn swap_file(&mut self, id: Id, media: Id, name: &str, secs: f64) -> bool {
        let Some(s) = self.sound_mut(id) else { return false };
        s.media = media;
        s.name = name.into();
        s.offset = 0.0;
        (s.takes, s.parts, s.notes, s.mends) = Default::default();
        if !s.repeat {
            s.len = s.len.min(secs / s.rate()).max(MIN_LEN);
        }
        true
    }

    /// Keeps only `a..b` of `tracks` (none = all) and moves it to where the first one began
    /// (the start, over all tracks).
    pub fn keep_range(&mut self, tracks: &[usize], a: f64, b: f64) -> bool {
        let end = self.length();
        let late = self.remove_range(tracks, b, end.max(b) + 1.0, false);
        self.remove_range(tracks, 0.0, a, true) || late
    }

    /// A copy of `a..b` of `tracks` (none = all), its times from 0.
    pub fn copy_range(&self, tracks: &[usize], a: f64, b: f64) -> Vec<(usize, Sound)> {
        let mut out = Vec::new();
        for i in self.those(tracks) {
            let mut t = SoundTrack { sounds: self.tracks[i].sounds.clone(), ..Default::default() };
            t.sounds.iter_mut().for_each(|s| s.locked = false);
            t.remove_part(b, self.length().max(b) + 1.0, false);
            if a > 0.0 {
                t.remove_part(0.0, a, false);
            }
            out.extend(t.sounds.into_iter().map(|mut s| {
                s.id = Id::new();
                s.start -= a;
                (i, s)
            }));
        }
        out
    }

    /// Puts copied sounds at `at`: on the tracks they came from, or, all from one track,
    /// on `track`. Returns the new ones.
    pub fn paste(&mut self, copied: &[(usize, Sound)], at: f64, track: Option<usize>, room: bool) -> Vec<Id> {
        if self.tracks.is_empty() && !copied.is_empty() {
            self.add_track("Voice", Kind::Voice);
        }
        let first = copied.iter().map(|c| c.0).min().unwrap_or(0);
        let len = copied.iter().map(|c| c.1.end()).fold(0.0, f64::max);
        let mut out = Vec::new();
        let mut opened = Vec::new();
        for (i, s) in copied {
            let to = (track.map_or(*i, |t| t + (i - first))).min(self.tracks.len() - 1);
            if self.tracks[to].locked || self.tracks[to].group {
                continue;
            }
            if room && !opened.contains(&to) {
                opened.push(to);
                if let Some(over) = self.tracks[to].sounds.iter().find(|o| o.start < at - 1e-6 && o.end() > at + 1e-6).map(|o| o.id) {
                    self.cut(over, at);
                }
                self.tracks[to].make_room(at, len);
            }
            let mut n = s.clone();
            n.id = Id::new();
            n.start += at;
            out.push(n.id);
            self.tracks[to].sounds.push(n);
            self.tracks[to].sort();
        }
        out
    }

    /// Moves sounds by `by` seconds and `down` tracks, all or none.
    pub fn move_by(&mut self, ids: &[Id], by: f64, down: isize) -> bool {
        let places: Vec<(usize, usize)> = ids.iter().filter_map(|id| self.find(*id)).collect();
        if places.is_empty() {
            return false;
        }
        let to = |i: usize| (i as isize + down).try_into().ok().filter(|t: &usize| self.tracks.get(*t).is_some_and(|t| !t.group && !t.locked));
        if places.iter().any(|(i, k)| to(*i).is_none() || self.tracks[*i].locked || self.tracks[*i].sounds[*k].locked) {
            return false;
        }
        let early = places.iter().map(|(i, k)| self.tracks[*i].sounds[*k].start).fold(f64::INFINITY, f64::min);
        let by = by.max(-early);
        for id in ids {
            let Some((i, k)) = self.find(*id) else { continue };
            let mut s = self.tracks[i].sounds.remove(k);
            s.start += by;
            let t = &mut self.tracks[(i as isize + down) as usize];
            t.sounds.push(s);
            t.sort();
        }
        true
    }

    /// Joins a sound with the next one on its track if they read on in the same file with
    /// the same settings. Otherwise says why not (the app then makes one new file of both).
    pub fn join(&mut self, id: Id) -> Result<Id, &'static str> {
        let (i, k) = self.find(id).ok_or("no such sound")?;
        let t = &mut self.tracks[i];
        let Some(n) = t.sounds.get(k + 1).cloned() else { return Err("nothing after it to join") };
        let s = &t.sounds[k];
        let same = s.media == n.media && s.speed == n.speed && s.pitch == n.pitch && s.reverse == n.reverse && s.volume == n.volume && s.takes.is_empty() && n.takes.is_empty() && s.mends == n.mends && s.notes == n.notes && s.muted == n.muted;
        let (a, b) = if s.reverse { (n.offset + n.len * n.rate(), s.offset) } else { (s.offset + s.len * s.rate(), n.offset) };
        if !same || (a - b).abs() > 0.002 || (s.end() - n.start).abs() > 0.002 {
            return Err("they are different sounds");
        }
        t.sounds.remove(k + 1);
        let s = &mut t.sounds[k];
        if s.reverse {
            s.offset = n.offset;
        }
        s.len += n.len;
        s.fade_out = n.fade_out;
        Ok(s.id)
    }

    /// Removes the quiet `parts` of a sound (seconds of the sequence, in order), and closes
    /// the gaps they leave on its track.
    pub fn remove_parts(&mut self, track: usize, parts: &[(f64, f64)]) -> f64 {
        let mut gone = 0.0;
        for (a, b) in parts.iter().rev() {
            if self.tracks[track].remove_part(*a, *b, true) {
                gone += b - a;
            }
        }
        gone
    }

    /// The nearest place worth stopping at within `near` seconds: the edges of sounds,
    /// markers, the playhead, the start and beats.
    pub fn snap(&self, t: f64, near: f64, skip: &[Id], playhead: f64, beats: bool) -> f64 {
        let beat = 60.0 / self.tempo.max(1.0) as f64;
        let edges = self.tracks.iter().flat_map(|t| &t.sounds).filter(|s| !skip.contains(&s.id)).flat_map(|s| [s.start, s.end()]);
        let marks = self.marks.iter().flat_map(|m| [m.at, m.at + m.len]);
        edges.chain(marks).chain([0.0, playhead]).chain(beats.then(|| (t / beat).round() * beat)).filter(|e| (e - t).abs() <= near).min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs())).unwrap_or(t)
    }

    pub fn add_mark(&mut self, kind: MarkKind, at: f64, len: f64, name: Option<&str>) {
        let n = self.marks.iter().filter(|m| m.kind == kind).count() + 1;
        let auto = format!("{} {n}", ["Marker", "Chapter", "Region"][kind as usize]);
        self.marks.push(SoundMark { kind, at: at.max(0.0), len: len.max(0.0), name: name.map_or(auto, String::from) });
        self.marks.sort_by(|a, b| a.at.total_cmp(&b.at));
    }

    /// Gives a sound more takes: the first keeps what it had.
    pub fn add_take(&mut self, id: Id, name: Option<&str>, media: Id, offset: f64) -> Option<usize> {
        let s = self.sound_mut(id)?;
        if s.takes.is_empty() {
            s.takes.push(Take { name: "Take 1".into(), media: s.media, offset: s.offset });
        }
        s.takes.push(Take { name: name.map_or(format!("Take {}", s.takes.len() + 1), String::from), media, offset });
        let k = s.takes.len() - 1;
        s.use_take(k);
        Some(k)
    }

    // -- text -------------------------------------------------------------------------

    pub fn words_of(&self, media: Id) -> Option<usize> {
        self.words.iter().position(|w| w.media == media)
    }

    /// Every word in the order it is heard, and the ones cut out in between.
    pub fn heard_words(&self) -> Vec<HeardWord> {
        let mut out = Vec::new();
        for (track, t) in self.tracks.iter().enumerate() {
            // What each file has said so far on this track, to know what was cut out.
            for (k, s) in t.sounds.iter().enumerate() {
                let Some(list) = self.words_of(s.media) else { continue };
                let (a, b) = (s.offset, s.offset + s.len * s.rate());
                let words = &self.words[list].words;
                // The words lost before this sound: from where the same file was left.
                let before = t.sounds[..k].iter().rev().find(|p| p.media == s.media).map(|p| p.offset + p.len * p.rate());
                if let Some(from) = before.filter(|f| *f < a && !s.reverse) {
                    for (word, _) in words.iter().enumerate().filter(|(_, w)| middle(w) >= from && middle(w) < a) {
                        out.push(HeardWord { list, word, track, start: s.start, end: s.start, cut: true });
                    }
                }
                for (word, w) in words.iter().enumerate().filter(|(_, w)| middle(w) >= a && middle(w) < b) {
                    let (x, y) = (s.heard_at((w.start as f64).max(a)), s.heard_at((w.end as f64).min(b)));
                    out.push(HeardWord { list, word, track, start: x.min(y), end: x.max(y), cut: false });
                }
            }
        }
        out.sort_by(|a, b| a.start.total_cmp(&b.start).then((a.list, a.word).cmp(&(b.list, b.word))));
        out
    }

    /// What of the file goes when a word is cut: all of it, or most of a pause.
    fn word_span(&self, list: usize, word: usize) -> (f64, f64) {
        let words = &self.words[list].words;
        let w = &words[word];
        let (a, b) = (w.start as f64, w.end as f64);
        if w.kind == Said::Pause {
            let keep = (PAUSE_KEPT / 2.0).min((b - a) / 2.0);
            return (a + keep, b - keep);
        }
        // Up to the next word, so no crumb of silence stays behind.
        let next = words.get(word + 1).filter(|n| n.start as f64 - b < 0.25).map_or(b, |n| n.start as f64);
        (a, next)
    }

    /// Cuts words out of the sound (what is after them on the track moves up).
    pub fn cut_words(&mut self, list: usize, words: &[usize]) -> usize {
        let media = self.words[list].media;
        let mut spans: Vec<(f64, f64)> = words.iter().map(|w| self.word_span(list, *w)).filter(|s| s.1 - s.0 > 0.01).collect();
        spans.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut n = 0;
        for (a, b) in spans {
            // Late ones first, so earlier times still hold.
            for i in 0..self.tracks.len() {
                let hits: Vec<(f64, f64)> = self.tracks[i]
                    .sounds
                    .iter()
                    .filter(|s| s.media == media && s.offset < b - 1e-6 && s.offset + s.len * s.rate() > a + 1e-6)
                    .map(|s| {
                        let (x, y) = (s.heard_at(a), s.heard_at(b));
                        (x.min(y).max(s.start), x.max(y).min(s.end()))
                    })
                    .collect();
                for (x, y) in hits.into_iter().rev() {
                    n += self.tracks[i].remove_part(x, y, true) as usize;
                }
            }
        }
        n
    }

    /// Brings a cut word back where it was.
    pub fn restore_word(&mut self, list: usize, word: usize) -> bool {
        let media = self.words[list].media;
        let (a, b) = self.word_span(list, word);
        for i in 0..self.tracks.len() {
            let t = &mut self.tracks[i];
            for k in 0..t.sounds.len() {
                if t.sounds[k].media != media || t.sounds[k].reverse {
                    continue;
                }
                let end = t.sounds[k].offset + t.sounds[k].len * t.sounds[k].rate();
                let next = t.sounds[k + 1..].iter().position(|n| n.media == media).map(|n| n + k + 1);
                let Some(next) = next.filter(|n| end <= a + 1e-3 && t.sounds[*n].offset >= b - 1e-3) else { continue };
                // A piece of its own between the two; joined with what it touches.
                let mut piece = t.sounds[k].clone();
                piece.id = Id::new();
                (piece.fade_in, piece.fade_out) = (0.0, 0.0);
                piece.offset = a;
                piece.len = (b - a) / piece.rate();
                piece.start = t.sounds[next].start;
                let (at, len) = (piece.start, piece.len);
                t.make_room(at, len);
                let id = piece.id;
                t.sounds.push(piece);
                t.sort();
                let _ = self.join(id);
                if let Some((i, k)) = self.find(id)
                    && k > 0
                {
                    let before = self.tracks[i].sounds[k - 1].id;
                    let _ = self.join(before);
                }
                return true;
            }
        }
        false
    }

    /// The words in lines: another speaker, the end of a sentence or a long wait starts a
    /// new one.
    pub fn spoken(&self) -> Vec<Spoken> {
        let mut out: Vec<Spoken> = Vec::new();
        for h in self.heard_words() {
            let words = &self.words[h.list];
            let who = words.speaker(h.word);
            let w = &words.words[h.word];
            let new = out.last().is_none_or(|l| {
                let last = &l.words[l.words.len() - 1];
                // A sentence ends at its last word, not at the pause after it.
                let end = l.words.iter().rev().map(|x| &self.words[x.list].words[x.word]).find(|x| x.kind != Said::Pause).is_some_and(|x| x.text.ends_with(['.', '?', '!']));
                l.who != who || l.list != h.list || l.track != h.track || w.kind != Said::Pause && (l.words.len() >= 90 || l.words.len() >= 12 && end) || h.start - last.end > 4.0
            });
            if new {
                out.push(Spoken { who, list: h.list, track: h.track, words: Vec::new() });
            }
            out.last_mut().expect("there is one now").words.push(h);
        }
        out
    }

    /// How many of a kind are in the text, and how many of them are cut. "You know" is two
    /// words but one of them.
    pub fn count_said(&self, kind: Said) -> (usize, usize) {
        let mut last: Option<(usize, usize)> = None;
        let (mut n, mut cut) = (0, 0);
        for h in self.heard_words() {
            if self.words[h.list].words[h.word].kind != kind {
                continue;
            }
            if kind == Said::Pause || last != Some((h.list, h.word.wrapping_sub(1))) {
                n += 1;
                cut += h.cut as usize;
            }
            last = Some((h.list, h.word));
        }
        (n, cut)
    }

    /// Cuts every word of a kind, or brings them all back. Returns how many.
    pub fn cut_said(&mut self, kind: Said, cut: bool) -> usize {
        let mut n = 0;
        for list in 0..self.words.len() {
            let mut words: Vec<usize> = self.heard_words().iter().filter(|h| h.list == list && h.cut != cut && self.words[list].words[h.word].kind == kind).map(|h| h.word).collect();
            words.sort_unstable();
            words.dedup();
            if cut {
                n += self.cut_words(list, &words);
            } else {
                n += words.iter().filter(|w| self.restore_word(list, **w)).count();
            }
        }
        n
    }

    pub fn person(&self, k: usize) -> String {
        self.people.get(k).filter(|n| !n.trim().is_empty()).cloned().unwrap_or(format!("Speaker {}", k + 1))
    }

    // -- mixes ------------------------------------------------------------------------

    /// A group at `at`; the track that was there goes into it. Returns its place.
    pub fn add_group(&mut self, at: usize) -> usize {
        let at = at.min(self.tracks.len());
        let g = self.add_track("Group", Kind::Effects);
        self.tracks[g].group = true;
        let t = self.tracks.remove(g);
        let id = t.id;
        self.tracks.insert(at, t);
        if let Some(t) = self.tracks.get_mut(at + 1).filter(|t| !t.group) {
            t.into = Some(id);
        }
        at
    }

    /// Every track with something else than a voice goes quiet while someone talks.
    /// Returns how many.
    pub fn duck(&mut self) -> usize {
        let mut n = 0;
        for t in self.tracks.iter_mut().filter(|t| t.kind != Kind::Voice && !t.group && !t.sounds.is_empty()) {
            t.fixes[3].0 = true;
            n += 1;
        }
        n
    }

    /// The edit with only one track heard: its effects, but not what finishes the mix.
    pub fn alone(&self, track: usize) -> SoundEdit {
        let mut d = self.clone();
        let into = d.tracks[track].into;
        for (k, t) in d.tracks.iter_mut().enumerate() {
            t.solo = false;
            if k == track {
                t.mute = false;
            } else if Some(t.id) != into {
                t.volume = -120.0;
                t.lines.clear();
                t.sends.iter_mut().for_each(|v| *v = 0.0);
            }
        }
        d.master = Master { volume: 0.0, effects: Vec::new() };
        d
    }

    /// Keeps the mix as it is and goes to another of the three (a new one starts as a copy).
    pub fn use_mix(&mut self, m: usize) {
        if m > 2 || m == self.mix {
            return;
        }
        self.mixes[self.mix] = Some(Mix { tracks: self.tracks.iter().map(|t| (t.id, t.volume, t.pan, t.mute, t.solo, t.sends.clone())).collect(), buses: self.buses.iter().map(|b| b.volume).collect(), master: self.master.volume });
        self.mix = m;
        if let Some(x) = self.mixes[m].take() {
            for (id, volume, pan, mute, solo, sends) in x.tracks {
                if let Some(t) = self.tracks.iter_mut().find(|t| t.id == id) {
                    (t.volume, t.pan, t.mute, t.solo, t.sends) = (volume, pan, mute, solo, sends);
                }
            }
            self.buses.iter_mut().zip(x.buses).for_each(|(b, v)| b.volume = v);
            self.master.volume = x.master;
        }
    }

    /// Every media file it uses.
    pub fn media(&self) -> Vec<Id> {
        let mut v: Vec<Id> = self.tracks.iter().flat_map(|t| &t.sounds).flat_map(|s| std::iter::once(s.media).chain(s.takes.iter().map(|k| k.media))).collect();
        v.extend(self.tracks.iter().flat_map(|t| &t.effects).chain(self.buses.iter().flat_map(|b| &b.effects)).chain(&self.master.effects).filter_map(|e| e.like));
        v.extend(self.tracks.iter().filter_map(|t| t.noise_print.map(|n| n.0)));
        v.sort();
        v.dedup();
        v
    }
}

fn middle(w: &Word) -> f64 {
    (w.start as f64 + w.end as f64) / 2.0
}

/// Marks what in a list of words is a filler or was said again, and puts the pauses in.
pub fn sort_words(raw: Vec<Word>) -> Vec<Word> {
    const LONG: f32 = 0.8;
    let bare = |t: &str| t.chars().filter(|c| c.is_alphanumeric() || *c == '\'').collect::<String>().to_lowercase();
    let mut w = raw;
    for k in 0..w.len() {
        let me = bare(&w[k].text);
        let hum = matches!(me.as_str(), "um" | "uh" | "uhm" | "umm" | "uhh" | "er" | "erm" | "ah" | "hmm" | "mm" | "mhm");
        if hum {
            w[k].kind = Said::Filler;
        }
        // "you know" only between commas or pauses: else it means something.
        if me == "you" && k + 1 < w.len() && bare(&w[k + 1].text) == "know" && w[k + 1].text.ends_with(',') && (k == 0 || w[k - 1].text.ends_with(',')) {
            w[k].kind = Said::Filler;
            w[k + 1].kind = Said::Filler;
        }
    }
    // Said twice: the same three or more words again soon after; the first time goes.
    let words: Vec<(usize, String)> = w.iter().enumerate().filter(|(_, x)| x.kind == Said::Word).map(|(i, x)| (i, bare(&x.text))).collect();
    let mut i = 0;
    while i < words.len() {
        let again = (i + 2..words.len().min(i + 25)).find(|j| {
            let same = (0..j - i).take_while(|n| j + n < words.len() && words[i + n].1 == words[j + n].1).count();
            // Two words are enough when they follow each other at once ("I was I was").
            same >= 3 || same == 2 && j - i == 2
        });
        if let Some(j) = again {
            for k in words[i].0..words[j].0 {
                if w[k].kind == Said::Word {
                    w[k].kind = Said::Retake;
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    let mut out: Vec<Word> = Vec::with_capacity(w.len());
    for x in w {
        if let Some(gap) = out.last().map(|l| (l.end, x.start)).filter(|g| g.1 - g.0 >= LONG) {
            out.push(Word { text: format!("{:.1} s", gap.1 - gap.0), start: gap.0, end: gap.1, kind: Said::Pause });
        }
        out.push(x);
    }
    out
}

/// One step of the sound edit: what was done, and everything as it was after it. Tracks
/// that didn't change are shared with the step before.
#[derive(Debug, Clone)]
struct Moment {
    name: String,
    tracks: Vec<Arc<SoundTrack>>,
    /// The rest, without its tracks.
    rest: SoundEdit,
}

impl Moment {
    fn of(name: &str, e: &SoundEdit, last: Option<&Moment>) -> Moment {
        let tracks = e.tracks.iter().map(|t| last.and_then(|l| l.tracks.iter().find(|o| o.id == t.id && ***o == *t)).cloned().unwrap_or_else(|| Arc::new(t.clone()))).collect();
        Moment { name: name.into(), tracks, rest: e.without_tracks() }
    }

    fn is(&self, e: &SoundEdit) -> bool {
        self.tracks.len() == e.tracks.len() && self.tracks.iter().zip(&e.tracks).all(|(a, b)| **a == *b) && self.rest == e.without_tracks()
    }

    fn back(&self) -> SoundEdit {
        SoundEdit { tracks: self.tracks.iter().map(|t| (**t).clone()).collect(), ..self.rest.clone() }
    }
}

impl SoundEdit {
    fn without_tracks(&self) -> SoundEdit {
        SoundEdit { tracks: Vec::new(), buses: self.buses.clone(), master: self.master.clone(), marks: self.marks.clone(), words: self.words.clone(), people: self.people.clone(), mixes: self.mixes.clone(), taken: self.taken.clone(), ..*self }
    }
}

/// What is different in `b`, in a few words, for the list of steps.
pub fn what_changed(a: &SoundEdit, b: &SoundEdit) -> String {
    let name = |n: &str| if n.chars().count() > 24 { format!("{}…", n.chars().take(23).collect::<String>()) } else { n.to_string() };
    if a.tracks.len() != b.tracks.len() {
        let (more, less, what) = if b.tracks.len() > a.tracks.len() { (b, a, "Added track") } else { (a, b, "Removed track") };
        let new: Vec<&SoundTrack> = more.tracks.iter().filter(|t| less.track_index(t.id).is_none()).collect();
        return match new[..] {
            [t] => format!("{what} {}", name(&t.name)),
            _ => format!("{what}s"),
        };
    }
    if a.tracks.iter().zip(&b.tracks).any(|(a, b)| a.id != b.id) {
        return "Moved a track".into();
    }
    let all = |e: &SoundEdit| e.tracks.iter().map(|t| t.sounds.len()).sum::<usize>();
    let (na, nb) = (all(a), all(b));
    let changed: Vec<&Sound> = b.tracks.iter().flat_map(|t| &t.sounds).filter(|s| a.sound(s.id) != Some(*s) || a.find(s.id).map(|f| f.0) != b.find(s.id).map(|f| f.0)).collect();
    if nb != na {
        let new: Vec<&&Sound> = changed.iter().filter(|s| a.sound(s.id).is_none()).collect();
        return match (nb > na, new.as_slice()) {
            (true, [s]) if a.tracks.iter().flat_map(|t| &t.sounds).any(|o| o.media == s.media && o.holds(s.start + 1e-6)) => format!("Cut {}", name(&s.name)),
            (true, [s]) => format!("Added {}", name(&s.name)),
            (true, _) => format!("Added {} sounds", new.len()),
            _ => {
                let gone: Vec<&Sound> = a.tracks.iter().flat_map(|t| &t.sounds).filter(|s| b.sound(s.id).is_none()).collect();
                if let [s] = gone[..] { format!("Removed {}", name(&s.name)) } else { format!("Removed {} sounds", gone.len()) }
            }
        };
    }
    if let Some(s) = changed.first() {
        let Some(o) = a.sound(s.id) else { return "Replaced sounds".into() };
        let what = if a.find(s.id).map(|f| f.0) != b.find(s.id).map(|f| f.0) || (o.start != s.start && o.len == s.len) {
            "Moved"
        } else if o.speed != s.speed {
            "Speed of"
        } else if o.len != s.len || o.offset != s.offset {
            "Trimmed"
        } else if (o.fade_in, o.fade_out, o.shape) != (s.fade_in, s.fade_out, s.shape) {
            "Faded"
        } else if o.volume != s.volume {
            "Volume of"
        } else if o.pitch != s.pitch {
            "Pitch of"
        } else if o.notes != s.notes || o.steady != s.steady {
            "Tuned"
        } else if o.mends != s.mends {
            "Mended"
        } else if o.parts != s.parts || o.takes != s.takes {
            "Takes of"
        } else if o.reverse != s.reverse {
            "Turned around"
        } else if o.muted != s.muted {
            if s.muted { "Muted" } else { "Unmuted" }
        } else if o.locked != s.locked {
            if s.locked { "Locked" } else { "Unlocked" }
        } else if o.name != s.name {
            "Renamed"
        } else {
            "Changed"
        };
        return if changed.len() == 1 { format!("{what} {}", name(&s.name)) } else { format!("{what} {} sounds", changed.len()) };
    }
    let rack = |who: &str, x: &[SoundEffect], y: &[SoundEffect]| -> Option<String> {
        if x == y {
            return None;
        }
        if let Some(e) = y.iter().find(|e| x.iter().all(|o| o.id != e.id)) {
            return Some(format!("Added {} to {who}", e.name()));
        }
        if let Some(e) = x.iter().find(|e| y.iter().all(|o| o.id != e.id)) {
            return Some(format!("Removed {} from {who}", e.name()));
        }
        Some(match x.iter().zip(y).find(|(a, b)| a != b) {
            Some((a, b)) if a.id != b.id => format!("Order of effects on {who}"),
            Some((a, b)) if a.on != b.on => format!("{} {} on {who}", b.name(), if b.on { "on" } else { "off" }),
            Some((_, b)) => format!("{} on {who}", b.name()),
            None => format!("Effects on {who}"),
        })
    };
    if let Some((o, t)) = a.tracks.iter().zip(&b.tracks).find(|(a, b)| a != b) {
        let who = name(&t.name);
        if let Some(s) = rack(&who, &o.effects, &t.effects) {
            return s;
        }
        let v = (&o.voice, &t.voice);
        return if v.0 != v.1 {
            match () {
                _ if v.0.after != v.1.after => format!("{} on {who}", if v.1.after { "After" } else { "Before" }),
                _ if v.1.changed() && v.0.noise != v.1.noise && v.0.quality != v.1.quality => format!("Fixed {who}"),
                _ if v.0.noise != v.1.noise || v.0.remove != v.1.remove => format!("Noise of {who}"),
                _ if (v.0.style, v.0.pitch, v.0.body, v.0.amount) != (v.1.style, v.1.pitch, v.1.body, v.1.amount) => format!("Sound of {who}"),
                _ => format!("Quality of {who}"),
            }
        } else if o.lines != t.lines {
            format!("Line on {who}")
        } else if o.volume != t.volume {
            format!("Volume of {who}")
        } else if o.pan != t.pan {
            format!("Side of {who}")
        } else if o.mute != t.mute {
            format!("{} {who}", if t.mute { "Muted" } else { "Unmuted" })
        } else if o.solo != t.solo {
            format!("Solo {who}")
        } else if o.fixes != t.fixes {
            let k = o.fixes.iter().zip(&t.fixes).position(|(a, b)| a != b).unwrap_or(0);
            format!("{} on {who}", crate::sound_fx::FIXES[k].0)
        } else if o.sends != t.sends {
            format!("Shared effects of {who}")
        } else if o.name != t.name {
            format!("Renamed {who}")
        } else {
            format!("Changed {who}")
        };
    }
    if let Some(s) = rack("the mix", &a.master.effects, &b.master.effects) {
        return s;
    }
    if let Some(s) = a.buses.iter().zip(&b.buses).find_map(|(x, y)| rack(&y.name, &x.effects, &y.effects)) {
        return s;
    }
    let rest = [(a.master.volume != b.master.volume, "Volume of the mix"), (a.buses != b.buses, "Shared effects"), (a.marks != b.marks, "Markers"), (a.words != b.words || a.people != b.people, "Words"), (a.tempo != b.tempo, "Tempo"), (a.target != b.target, "What it is made for"), (a.crossfade != b.crossfade, "Crossfades"), ((a.key, a.scale) != (b.key, b.scale), "Key"), (a.mix != b.mix, "Another mix")];
    rest.iter().find(|r| r.0).map_or("Changed".into(), |r| r.1.into())
}

/// Every step of the sound edit, by name: undo, redo, and going to any of them.
#[derive(Debug, Default)]
pub struct SoundSteps {
    all: Vec<Moment>,
    at: usize,
}

impl SoundSteps {
    pub const MAX: usize = 200;

    /// Remembers the sound edit as it is now, as `name`. False if nothing changed.
    /// Call it with the edit as it was opened first.
    /// Without a name it is told by what changed.
    pub fn keep(&mut self, e: &SoundEdit, name: &str) -> bool {
        if !name.is_empty() && self.all.is_empty() {
            self.all.push(Moment::of(name, e, None));
            self.at = 0;
            return true;
        }
        if self.all.is_empty() {
            return self.keep(e, "Opened");
        }
        if self.all[self.at].is(e) {
            return false;
        }
        self.all.truncate(self.at + 1);
        let told = if name.is_empty() { what_changed(&self.all[self.at].back(), e) } else { name.into() };
        let m = Moment::of(&told, e, self.all.last());
        self.all.push(m);
        if self.all.len() > Self::MAX {
            self.all.remove(1);
        }
        self.at = self.all.len() - 1;
        true
    }

    /// Whether the edit differs from the last step kept.
    pub fn changed(&self, e: &SoundEdit) -> bool {
        self.all.get(self.at).is_none_or(|m| !m.is(e))
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.all.iter().map(|m| m.name.as_str())
    }

    pub fn at(&self) -> usize {
        self.at
    }

    pub fn go(&mut self, to: usize) -> Option<SoundEdit> {
        let m = self.all.get(to)?;
        self.at = to;
        Some(m.back())
    }

    pub fn can_undo(&self) -> bool {
        self.at > 0
    }

    pub fn can_redo(&self) -> bool {
        self.at + 1 < self.all.len()
    }

    /// Goes back a step: what was undone, and how it is now.
    pub fn undo(&mut self) -> Option<(String, SoundEdit)> {
        let name = self.all.get(self.at)?.name.clone();
        let e = self.at.checked_sub(1).and_then(|to| self.go(to))?;
        Some((name, e))
    }

    pub fn redo(&mut self) -> Option<(String, SoundEdit)> {
        let e = self.go(self.at + 1)?;
        Some((self.all[self.at].name.clone(), e))
    }
}

/// What the user keeps for every project: voices, sounds they like and where to look for
/// sounds and plug-ins. In `%APPDATA%\Halos\sounds.ron`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundShelf {
    pub voices: Vec<(String, Voice)>,
    /// Folders whose sounds show under My Sounds, and single files kept there.
    pub folders: Vec<String>,
    pub mine: Vec<String>,
    pub favorites: Vec<String>,
    pub plugin_folders: Vec<String>,
    /// The plug-ins found there, so they needn't be opened again to list them.
    pub plugins: Vec<Plugin>,
    /// Lists of steps for many files: name, the steps that are on, in order.
    pub batches: Vec<(String, Vec<usize>)>,
    /// The sound card played on ("" = the one Windows uses).
    pub output: String,
    #[serde(skip)]
    path: Option<std::path::PathBuf>,
}

impl SoundShelf {
    pub fn load_default() -> SoundShelf {
        let base = std::env::var_os("APPDATA").map(std::path::PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")));
        base.map_or_else(Default::default, |b| Self::load(&b.join("Halos").join("sounds.ron")))
    }

    pub fn load(path: &std::path::Path) -> SoundShelf {
        let mut s: SoundShelf = std::fs::read_to_string(path).ok().and_then(|t| ron::from_str(&t).ok()).unwrap_or_default();
        s.path = Some(path.to_path_buf());
        s
    }

    /// Writes it where it came from (nothing for one that is only in memory).
    pub fn save(&self) -> Result<(), String> {
        let Some(path) = &self.path else { return Ok(()) };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("can't make {}: {e}", dir.display()))?;
        }
        let text = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default()).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| format!("can't save {}: {e}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One track with a 10 s sound that reads its file from 2 s on.
    fn talk() -> (SoundEdit, Id, Id) {
        let mut e = SoundEdit::default();
        let i = e.add_track("Voice", Kind::Voice);
        let media = Id::new();
        let mut s = Sound::new("Talk", media, 1.0, 10.0);
        s.offset = 2.0;
        let id = s.id;
        e.tracks[i].sounds.push(s);
        (e, id, media)
    }

    #[test]
    fn who_speaks_can_be_changed_for_some_words() {
        let word = |t: &str| Word { text: t.into(), start: 0.0, end: 0.1, kind: Said::Word };
        let mut w = Words { media: Id::new(), words: Arc::new((0..9).map(|i| word(&i.to_string())).collect()), who: vec![(0, 0), (5, 1)] };
        w.set_speaker(2, 5, 2);
        assert_eq!((0..9).map(|i| w.speaker(i)).collect::<Vec<_>>(), [0, 0, 2, 2, 2, 1, 1, 1, 1]);
        w.set_speaker(2, 5, 1);
        assert_eq!(w.who, [(0, 0), (2, 1)]);
    }

    #[test]
    fn only_a_sound_edit_with_something_in_it_is_saved() {
        assert!(SoundEdit::default().untouched());
        let mut e = SoundEdit { tempo: 90.0, ..Default::default() };
        assert!(!e.untouched());
        e.tempo = 120.0;
        assert!(e.untouched());
        e.buses[0].effects[0].values[0] += 1.0;
        assert!(!e.untouched());
        let mut p = crate::Project::new("P");
        let plain = ron::to_string(&p).unwrap();
        assert!(!plain.contains("sound:("), "{plain}");
        p.sound.add_track("Voice", Kind::Voice);
        let back: crate::Project = ron::from_str(&ron::to_string(&p).unwrap()).unwrap();
        assert_eq!(back.sound, p.sound);
    }

    #[test]
    fn two_people_who_take_turns_get_lines_of_their_own() {
        let mut e = SoundEdit::default();
        // The second one says less: the lists differ in length.
        for (name, start, n) in [("Ann", 0.0, 6), ("Ben", 10.0, 2)] {
            let i = e.add_track(name, Kind::Voice);
            let media = Id::new();
            e.tracks[i].sounds.push(Sound::new(name, media, start, 6.0));
            e.words.push(Words { media, words: Arc::new((0..n).map(|k| Word { text: format!("w{k}"), start: k as f32, end: k as f32 + 0.8, kind: Said::Word }).collect()), who: vec![(0, i)] });
        }
        let l = e.spoken();
        assert_eq!(l.iter().map(|l| (l.who, l.list, l.words.len())).collect::<Vec<_>>(), [(0, 0, 6), (1, 1, 2)]);
    }

    #[test]
    fn a_line_ends_with_a_sentence_and_not_inside_one() {
        let mut e = SoundEdit::default();
        let i = e.add_track("Ann", Kind::Voice);
        let media = Id::new();
        e.tracks[i].sounds.push(Sound::new("Ann", media, 0.0, 100.0));
        // Fifteen words and a pause, twice; and then fifty without an end.
        let mut words = Vec::new();
        for k in 0..82 {
            let (text, kind) = match k { 15 | 31 => ("", Said::Pause), 14 | 30 => ("end.", Said::Word), _ => ("w", Said::Word) };
            words.push(Word { text: text.into(), start: k as f32, end: k as f32 + 0.9, kind });
        }
        e.words.push(Words { media, words: Arc::new(words), who: Vec::new() });
        assert_eq!(e.spoken().iter().map(|l| l.words.len()).collect::<Vec<_>>(), [16, 16, 50]);
    }

    #[test]
    fn a_removed_take_leaves_the_others_as_they_were() {
        let mut s = Sound::new("Voice", Id::new(), 0.0, 4.0);
        s.takes = (0..3).map(|i| Take { name: format!("Take {}", i + 1), media: s.media, offset: i as f64 }).collect();
        s.parts = vec![(0.3, 0), (0.6, 1), (1.0, 2)];
        s.remove_take(1);
        assert_eq!((s.takes.len(), s.parts.clone()), (2, vec![(0.6, 0), (1.0, 1)]));
        s.remove_take(0);
        s.remove_take(0);
        assert_eq!((s.takes[0].offset, s.parts), (2.0, vec![(1.0, 0)]));
    }

    #[test]
    fn a_cut_keeps_every_moment_where_it_was() {
        for reverse in [false, true] {
            let (mut e, id, _) = talk();
            e.sound_mut(id).unwrap().reverse = reverse;
            e.sound_mut(id).unwrap().set_speed(200.0);
            let before = e.sound(id).unwrap().clone();
            let b = e.cut(id, 3.0).unwrap();
            for t in [1.5, 2.9, 3.1, 5.5] {
                let s = e.tracks[0].sounds.iter().find(|s| s.holds(t)).unwrap();
                assert!((s.source_at(t) - before.source_at(t)).abs() < 1e-9, "{reverse} {t}");
            }
            assert!(e.sound(b).unwrap().start == 3.0 && e.join(id) == Ok(id));
            assert!((e.sound(id).unwrap().len - before.len).abs() < 1e-9 && e.sound(b).is_none());
        }
    }

    #[test]
    fn removing_a_part_closes_the_gap_or_leaves_silence() {
        let (mut e, id, _) = talk();
        let mut quiet = e.clone();
        assert!(e.remove_range(&[], 3.0, 5.0, true));
        assert_eq!(e.tracks[0].sounds.len(), 2);
        let b = &e.tracks[0].sounds[1];
        assert!((b.start - 3.0).abs() < 1e-9 && (b.offset - 6.0).abs() < 1e-9 && (e.length() - 9.0).abs() < 1e-9);
        quiet.remove_range(&[0], 3.0, 5.0, false);
        assert!((quiet.length() - 11.0).abs() < 1e-9 && !quiet.tracks[0].sounds.iter().any(|s| s.holds(4.0)));
        let copied = quiet.copy_range(&[], 2.0, 6.0);
        assert_eq!(copied.iter().map(|c| (c.1.start, c.1.len)).collect::<Vec<_>>(), [(0.0, 1.0), (3.0, 1.0)]);
        quiet.sound_mut(id).unwrap().locked = true;
        assert!(!quiet.remove_range(&[], 1.0, 2.0, false), "a locked sound stays");
    }

    #[test]
    fn keeping_a_part_and_pasting_with_room() {
        let (mut e, _, _) = talk();
        let c = e.copy_range(&[], 2.0, 4.0);
        assert_eq!(e.paste(&c, 6.0, None, true).len(), 1);
        assert!((e.length() - 13.0).abs() < 1e-9 && e.tracks[0].sounds.len() == 3);
        assert!(e.keep_range(&[], 6.0, 8.0));
        assert!((e.length() - 2.0).abs() < 1e-9, "{}", e.length());
    }

    #[test]
    fn words_are_cut_and_come_back() {
        let (mut e, _, media) = talk();
        let w = |text: &str, start: f32, end: f32| Word { text: text.into(), start, end, kind: Said::Word };
        let words = sort_words(vec![w("Hello", 2.5, 3.0), w("um,", 3.1, 3.5), w("there", 3.6, 4.0), w("friend.", 6.0, 6.5)]);
        assert_eq!(words.iter().map(|w| w.kind).collect::<Vec<_>>(), [Said::Word, Said::Filler, Said::Word, Said::Pause, Said::Word]);
        e.words.push(Words { media, words: Arc::new(words), who: vec![] });
        let before = e.clone();
        assert_eq!(e.cut_words(0, &[1, 3]), 2);
        // The um with the breath after it (0.5 s), and all but half a second of the pause.
        assert!((e.length() - (11.0 - 0.5 - 1.5)).abs() < 1e-3, "{}", e.length());
        let heard = e.heard_words();
        assert_eq!(heard.iter().map(|h| (h.word, h.cut)).collect::<Vec<_>>(), [(0, false), (1, true), (2, false), (3, true), (4, false)]);
        assert!(e.restore_word(0, 1) && e.restore_word(0, 3));
        assert_eq!(e.tracks[0].sounds.len(), 1, "back in one piece");
        assert!((e.length() - before.length()).abs() < 1e-3);
    }

    #[test]
    fn what_was_said_twice_is_found() {
        let w = |t: &str, i: usize| Word { text: t.into(), start: i as f32 * 0.4, end: i as f32 * 0.4 + 0.3, kind: Said::Word };
        let text = "The first time I recorded the first time I recorded was in a kitchen";
        let out = sort_words(text.split(' ').enumerate().map(|(i, t)| w(t, i)).collect());
        assert_eq!(out.iter().filter(|w| w.kind == Said::Retake).count(), 5);
        let out = sort_words("it was good and it was bad and it is fine".split(' ').enumerate().map(|(i, t)| w(t, i)).collect());
        assert!(out.iter().all(|w| w.kind == Said::Word), "alike is not twice: {out:?}");
    }

    #[test]
    fn takes_are_swapped_in_parts() {
        let (mut e, id, _) = talk();
        e.add_take(id, None, Id::new(), 0.0);
        let s = e.sound_mut(id).unwrap();
        assert_eq!((s.takes.len(), s.parts.clone()), (2, vec![(1.0, 1)]));
        s.use_take_in(0.2, 0.5, 0);
        assert_eq!(s.parts, [(0.2, 1), (0.5, 0), (1.0, 1)]);
        e.cut(id, 5.0).unwrap();
        // The first 4 of 10 seconds: the middle take now ends it.
        assert_eq!(e.sound(id).unwrap().parts, [(0.5, 1), (1.0, 0)]);
    }

    #[test]
    fn steps_go_back_to_any_moment() {
        let (mut e, id, _) = talk();
        let mut steps = SoundSteps::default();
        steps.keep(&e, "Opened");
        assert!(!steps.keep(&e, "Nothing"), "no change, no step");
        e.sound_mut(id).unwrap().volume = -6.0;
        steps.keep(&e, "Volume");
        e.add_track("Music", Kind::Music);
        steps.keep(&e, "Add a Track");
        assert!(Arc::ptr_eq(&steps.all[1].tracks[0], &steps.all[2].tracks[0]), "what didn't change is kept once");
        assert_eq!(steps.names().collect::<Vec<_>>(), ["Opened", "Volume", "Add a Track"]);
        let (what, back) = steps.undo().unwrap();
        assert_eq!((what.as_str(), back.tracks.len()), ("Add a Track", 1));
        assert_eq!(steps.go(0).unwrap().sound(id).unwrap().volume, 0.0);
        assert_eq!(steps.redo().unwrap().1.sound(id).unwrap().volume, -6.0);
        let mut other = steps.go(1).unwrap();
        other.tempo = 90.0;
        steps.keep(&other, "Tempo");
        assert!(!steps.can_redo() && steps.names().count() == 3);
    }

    #[test]
    fn a_step_says_what_was_done() {
        let (mut e, id, media) = talk();
        let mut s = SoundSteps::default();
        s.keep(&e, "");
        let mut say = |e: &SoundEdit| { assert!(s.keep(e, "")); s.names().last().unwrap().to_string() };
        e.move_by(&[id], 2.0, 0);
        assert_eq!(say(&e), "Moved Talk");
        let half = e.cut(id, 6.0).unwrap();
        assert_eq!(say(&e), "Cut Talk");
        e.delete(&[half], false);
        assert_eq!(say(&e), "Removed Talk");
        e.sound_mut(id).unwrap().fade_in = 1.0;
        assert_eq!(say(&e), "Faded Talk");
        e.tracks[0].voice.fix();
        assert_eq!(say(&e), "Fixed Voice");
        e.tracks[0].effects.push(SoundEffect::new(0));
        assert_eq!(say(&e), "Added Equalizer to Voice");
        e.tracks[0].effects[0].values[1] = 3.0;
        assert_eq!(say(&e), "Equalizer on Voice");
        e.tracks[0].volume = -3.0;
        assert_eq!(say(&e), "Volume of Voice");
        e.add_track("Music", Kind::Music);
        assert_eq!(say(&e), "Added track Music");
        e.tracks[1].sounds.push(Sound::new("Song", media, 0.0, 4.0));
        assert_eq!(say(&e), "Added Song");
        e.add_mark(MarkKind::Marker, 1.0, 0.0, None);
        assert_eq!(say(&e), "Markers");
    }

    #[test]
    fn it_saves_and_opens_the_same() {
        let (mut e, id, _) = talk();
        e.tracks[0].effects.push(SoundEffect::new(36));
        e.tracks[0].set_point(LineOf::Volume, 2.0, -6.0, 0.01);
        e.tracks[0].set_point(LineOf::Volume, 1.0, 0.0, 0.01);
        assert_eq!(line_at(e.tracks[0].line(LineOf::Volume).unwrap(), 1.5), Some(-3.0));
        e.sound_mut(id).unwrap().notes.push(Note { at: 1.0, len: 0.5, pitch: 60.2, to: 60.0 });
        let text = ron::to_string(&e).unwrap();
        assert!(text.contains("Soften S"), "effects are saved by name");
        assert_eq!(ron::from_str::<SoundEdit>(&text).unwrap(), e);
        let old = ron::from_str::<SoundEdit>("()").unwrap();
        assert!(old.is_empty() && old.buses.len() == 2, "older projects have none");
    }

    #[test]
    fn solo_mute_and_groups_decide_who_is_heard() {
        let mut e = SoundEdit::default();
        for n in ["Voice", "Voice", "Music"] {
            e.add_track(n, Kind::Voice);
        }
        assert_eq!(e.tracks[1].name, "Voice 2");
        let g = e.add_track("Voices", Kind::Voice);
        e.tracks[g].group = true;
        (e.tracks[0].into, e.tracks[1].into) = (Some(e.tracks[g].id), Some(e.tracks[g].id));
        e.tracks[0].solo = true;
        assert_eq!((0..4).map(|i| e.heard(i)).collect::<Vec<_>>(), [true, false, false, true]);
        (e.tracks[0].solo, e.tracks[g].solo) = (false, true);
        assert_eq!((0..4).map(|i| e.heard(i)).collect::<Vec<_>>(), [true, true, false, true]);
        e.tracks[g].mute = true;
        assert!(!e.heard(0));
        e.remove_track(g);
        assert!(e.tracks.iter().all(|t| t.into.is_none()) && e.heard(0));
    }

    #[test]
    fn mixes_are_kept_apart() {
        let (mut e, _, _) = talk();
        e.tracks[0].volume = -3.0;
        e.use_mix(1);
        assert_eq!(e.tracks[0].volume, -3.0, "a new mix starts as a copy");
        e.tracks[0].volume = -9.0;
        e.use_mix(0);
        assert_eq!(e.tracks[0].volume, -3.0);
        e.use_mix(1);
        assert_eq!(e.tracks[0].volume, -9.0);
    }
}
