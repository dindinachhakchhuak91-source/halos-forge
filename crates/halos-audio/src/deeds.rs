//! What the menus, panels and windows of the sound editor do, and the AI tools with them:
//! each [`Deed`] first works on a copy of the edit (that may take a while and happens
//! beside everything else), and then says what to change. Nothing is lost when the edit
//! went on in the meantime.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use halos_core::Id;
use halos_core::model::{MediaItem, MediaKind, Sequence, TrackKind};
use halos_core::sound::*;
use halos_core::sound_fx::{EFFECTS, LIMITER, TARGETS, effect_named, nearest_note};

use crate::derive::Media;
use crate::filters::{RATE, S, amp, db};
use crate::measure::{self, Problem, Work};
use crate::pcm::{Pcm, store};
use crate::speech::{self, Learned, Model, Speaker};
use crate::{pitch, save, split, studio, synth, wav};

#[derive(Clone, Debug)]
pub enum Deed {
    /// Each sound as loud as it can be: its highest peak at `to` dB.
    Normalize { sounds: Vec<Id>, to: f32 },
    /// The mix as loud as its target wants it.
    MatchLoudness,
    /// Sets the effects on the whole mix by listening to it.
    Finish,
    Silence { sounds: Vec<Id>, below: f32, longer: f64, keep: f64 },
    CutPauses { sounds: Vec<Id> },
    /// Moves recordings of the same moment over each other: all to the first one.
    LineUp { sounds: Vec<Id> },
    Tempo { sound: Id },
    /// Bends a sound so its beats are on the beats of the edit.
    ToBeat { sound: Id },
    /// `people`: how many speakers (0 = found out).
    Split { sound: Id, way: usize, people: usize },
    /// Writes down what is said.
    Hear { sounds: Vec<Id>, model: Option<Model>, language: String },
    /// Uses the clearest take for every part.
    BestTake { sound: Id },
    /// Renders sounds into one new file: takes joined, or neighbors made one.
    One { sounds: Vec<Id> },
    /// Finds the notes of a sound.
    Notes { sound: Id },
    /// The key a sound is in.
    Key { sound: Id },
    FixAll { problems: Vec<Problem> },
    Chapters,
    /// A sound from the library, or described in words.
    Make { item: usize, wish: synth::Wish, at: f64, track: Option<Id> },
    Speak { text: String, who: Speaker, mood: usize, speed: f32, me: Option<Learned>, at: f64, track: Option<Id> },
    /// Says another word in the same voice, where the old one was.
    FixWord { media: Id, word: usize, text: String },
    /// Every line of the text said again, as `lines` say it (another language).
    SayAgain { lines: Vec<(f64, f64, String)>, who: Speaker },
    /// Learns what the noise of a track sounds like, from a part of it or its quietest part.
    LearnNoise { track: Id, part: Option<(f64, f64)> },
    /// Brings a voice near to that of another recording.
    MatchVoice { track: Id, like: Id },
    /// Somebody else says it, acted the same: `voice` in [`halos_voice::voices::VOICES`],
    /// `pitch` in semitones on top. `same_pitch`: in the key it is in, for singing. Each
    /// sound gets it as a new take. Downloads the model if it isn't there: ask before.
    ChangeVoice { sounds: Vec<Id>, voice: usize, pitch: f32, same_pitch: bool },
    /// Files added at a place, one after another or each on its own track.
    Import { files: Vec<PathBuf>, at: f64, track: Option<Id> },
}

/// Adds a file to the project's media and says its id.
pub type Add<'a> = &'a mut dyn FnMut(&Path, &str) -> Id;
/// Changes the edit; says what was done, in a few words.
pub type Apply = Box<dyn FnOnce(&mut SoundEdit, Add) -> Result<String, String> + Send>;

fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

impl Deed {
    /// What it is called while it works.
    pub fn name(&self) -> &'static str {
        match self {
            Deed::Normalize { .. } => "Normalize",
            Deed::MatchLoudness => "Match the loudness",
            Deed::Finish => "Finish the mix",
            Deed::Silence { .. } => "Remove silence",
            Deed::CutPauses { .. } => "Cut at every pause",
            Deed::LineUp { .. } => "Line up recordings",
            Deed::Tempo { .. } => "Find the beat",
            Deed::ToBeat { .. } => "To the beat",
            Deed::Split { .. } => "Split a sound",
            Deed::Hear { .. } => "Write down the words",
            Deed::BestTake { .. } => "Pick the best parts",
            Deed::One { .. } => "Make it one sound",
            Deed::Notes { .. } => "Find the notes",
            Deed::Key { .. } => "Find the key",
            Deed::FixAll { .. } => "Fix problems",
            Deed::Chapters => "Find chapters",
            Deed::Make { .. } => "Add a sound",
            Deed::Speak { .. } => "Text to voice",
            Deed::FixWord { .. } => "Fix a word",
            Deed::SayAgain { .. } => "Say it in another language",
            Deed::LearnNoise { .. } => "Learn the noise",
            Deed::MatchVoice { .. } => "Match a voice",
            Deed::ChangeVoice { .. } => "Change the voice",
            Deed::Import { .. } => "Add sounds",
        }
    }

    /// Works it out. Slow: not on the thread that draws.
    pub fn work(self, doc: &SoundEdit, files: &Media, work: &Work) -> Result<Apply, String> {
        match self {
            Deed::Normalize { sounds, to } => normalize(doc, files, sounds, to, work),
            Deed::MatchLoudness => match_loudness(doc, files, work),
            Deed::Finish => finish(doc, files, work),
            Deed::Silence { sounds, below, longer, keep } => silence(doc, files, sounds, below, longer, keep, work),
            Deed::CutPauses { sounds } => cut_pauses(doc, files, sounds, work),
            Deed::LineUp { sounds } => line_up(doc, files, sounds, work),
            Deed::Tempo { sound } => tempo(doc, files, sound),
            Deed::ToBeat { sound } => to_beat(doc, files, sound),
            Deed::Split { sound, way, people } => split_up(doc, files, sound, way, people, work),
            Deed::Hear { sounds, model, language } => hear(doc, files, sounds, model, &language, work),
            Deed::BestTake { sound } => best_take(doc, files, sound, work),
            Deed::One { sounds } => one(doc, files, sounds, work),
            Deed::Notes { sound } => notes(doc, files, sound),
            Deed::Key { sound } => key(doc, files, sound),
            Deed::FixAll { problems } => fix_all(files, problems),
            Deed::Chapters => chapters(doc, files),
            Deed::Make { item, wish, at, track } => make(item, wish, at, track),
            Deed::Speak { text, who, mood, speed, me, at, track } => speak(text, who, mood, speed, me, at, track, work),
            Deed::FixWord { media, word, text } => fix_word(doc, files, media, word, text, work),
            Deed::SayAgain { lines, who } => say_again(lines, who, work),
            Deed::LearnNoise { track, part } => learn_noise(doc, files, track, part),
            Deed::MatchVoice { track, like } => match_voice(doc, files, track, like),
            Deed::ChangeVoice { sounds, voice, pitch, same_pitch } => {
                let from = if halos_voice::installed() { 0.0 } else { 0.5 };
                halos_voice::install(&|v| work.at(v * from))?;
                let program = halos_encore::program()?;
                part(work, from, 1.0 - from, |w| change_voice(doc, files, &sounds, (voice, pitch, same_pitch), w, &|job, at| halos_voice::change(&program, job, at)))
            }
            Deed::Import { files: list, at, track } => import(list, at, track, work),
        }
    }
}

const GONE: &str = "It isn't there anymore";

/// The file a sound reads.
pub fn file_of(files: &Media, media: Id) -> Result<Arc<Pcm>, String> {
    store().media_now(files.get(&media).ok_or("Its file is missing")?)
}

fn sound(doc: &SoundEdit, id: Id) -> Result<&Sound, String> {
    doc.sound(id).ok_or_else(|| GONE.into())
}

/// What a sound reads of its file, in seconds of it.
fn span(s: &Sound, p: &Pcm) -> (f64, f64) {
    (s.offset, (s.offset + s.len * s.rate()).min(p.secs()))
}

fn normalize(doc: &SoundEdit, files: &Media, ids: Vec<Id>, to: f32, work: &Work) -> Result<Apply, String> {
    let mut set = Vec::new();
    for (k, id) in ids.iter().enumerate() {
        let s = sound(doc, *id)?;
        // As it comes out, but for its volume and fades.
        let mut most = 0.0f32;
        alone(doc, files, &[Sound { volume: 0.0, fade_in: 0.0, fade_out: 0.0, muted: false, ..s.clone() }], &Work::default(), |x| {
            most = x.iter().flatten().fold(most, |m, v| m.max(v.abs()));
            Ok(())
        })?;
        if most > 1e-5 {
            set.push((*id, (to - db(most)).clamp(-60.0, 36.0)));
        }
        work.at((k + 1) as f64 / ids.len() as f64)?;
    }
    if set.is_empty() {
        return Err("It is silent".into());
    }
    Ok(Box::new(move |doc, _| {
        for (id, v) in &set {
            doc.sound_mut(*id).ok_or(GONE)?.volume = *v;
        }
        Ok(if let [(_, v)] = set[..] { format!("Normalized: {v:+.1} dB") } else { format!("Normalized {}", count(set.len(), "sound")) })
    }))
}

/// Works out some sounds of one track by themselves: no effects, fader or lines.
fn alone(doc: &SoundEdit, files: &Media, sounds: &[Sound], work: &Work, mut out: impl FnMut(&[S]) -> Result<(), String>) -> Result<(), String> {
    let t = SoundTrack { sounds: sounds.to_vec(), kind: Kind::Music, ..Default::default() };
    let (a, b) = (sounds.iter().map(|s| s.start).fold(f64::INFINITY, f64::min), t.end());
    let d = SoundEdit { tracks: vec![t], crossfade: doc.crossfade, ..Default::default() };
    studio::bake(&d, 0, files, a, Some(b), |x, u| {
        work.at(u)?;
        out(x)
    })
}

/// How loud the mix comes out with its master changed by `by` dB.
fn loud(doc: &SoundEdit, files: &Media, by: f32, work: &Work, from: f64, part: f64) -> Result<measure::Numbers, String> {
    let mut d = doc.clone();
    d.master.volume += by;
    let inner = Work::default();
    let mut m = measure::Meter::default();
    measure::render(&d, files, None, &inner, |x| {
        m.hear(x);
        work.at(from + inner.progress.get() as f64 * part)
    })?;
    Ok(m.done())
}

/// The change of the master that brings the mix to its target, and how loud it is then.
fn master_for(doc: &SoundEdit, files: &Media, work: &Work, from: f64) -> Result<(f32, f32), String> {
    let goal = TARGETS[doc.target.min(TARGETS.len() - 1)].1;
    let first = loud(doc, files, 0.0, work, from, (1.0 - from) * 0.4)?.lufs;
    if first < -69.0 {
        return Err("There is nothing to hear yet".into());
    }
    let mut k = 0;
    measure::reach(goal, goal - first, 30.0 - doc.master.volume, |by| {
        k += 1;
        let at = 1.0 - (1.0 - from) * 0.6 * 0.6f64.powi(k - 1);
        Ok(loud(doc, files, by, work, at, (1.0 - at) * 0.4)?.lufs)
    })
}

fn match_loudness(doc: &SoundEdit, files: &Media, work: &Work) -> Result<Apply, String> {
    let mut d = doc.clone();
    limit(&mut d);
    let (by, _) = master_for(&d, files, work, 0.0)?;
    let goal = TARGETS[doc.target.min(TARGETS.len() - 1)];
    Ok(Box::new(move |doc, _| {
        limit(doc);
        doc.master.volume += by;
        Ok(format!("{}: {:.0} LUFS ({by:+.1} dB)", goal.0, goal.1))
    }))
}

/// The limiter of the mix is there and on.
fn limit(doc: &mut SoundEdit) {
    match doc.master.effects.iter_mut().find(|e| e.kind == LIMITER) {
        Some(e) => e.on = true,
        None => {
            let mut e = SoundEffect::new(LIMITER);
            e.values = vec![-1.0, 0.0, 80.0];
            doc.master.effects.push(e);
        }
    }
}

/// Effects for the whole mix: what they are called there, the effect, and its settings.
pub const FINISH: [(&str, &str, &[f32]); 5] = [
    ("Equalizer", "Equalizer", &[80.0, 0.0, 250.0, -1.0, 1000.0, 0.0, 3500.0, 0.8, 10000.0, 1.5]),
    ("Glue: Hold It Together", "Compressor", &[-20.0, 2.0, 30.0, 200.0, 12.0, 1.0]),
    ("Warmth", "Warmth", &[18.0, 0.0, 60.0]),
    ("Wider", "Stereo Width", &[125.0, 120.0]),
    ("Limiter: Never Too Loud", "Limiter", &[-1.0, 0.0, 80.0]),
];

/// Turns one of [`FINISH`] on or off. They stay in this order, the limiter last.
pub fn set_finish(doc: &mut SoundEdit, k: usize, on: bool) {
    let kind = |k: usize| effect_named(FINISH[k].1).unwrap_or(0);
    if let Some(e) = doc.master.effects.iter_mut().find(|e| e.kind == kind(k)) {
        e.on = on;
    } else if on {
        let mut e = SoundEffect::new(kind(k));
        e.values = FINISH[k].2.to_vec();
        let at = doc.master.effects.iter().position(|e| (0..5).position(|j| kind(j) == e.kind).is_some_and(|j| j > k)).unwrap_or(doc.master.effects.len());
        doc.master.effects.insert(at, e);
    }
}

pub fn has_finish(doc: &SoundEdit, k: usize) -> bool {
    effect_named(FINISH[k].1).is_some_and(|kind| doc.master.effects.iter().any(|e| e.kind == kind && e.on))
}

fn finish(doc: &SoundEdit, files: &Media, work: &Work) -> Result<Apply, String> {
    // Heard without what is on it now.
    let mut d = doc.clone();
    d.master.effects.clear();
    d.master.volume = 0.0;
    let inner = Work::default();
    let (mut m, mut l) = (measure::Meter::default(), crate::pcm::Listen::default());
    measure::render(&d, files, None, &inner, |x| {
        m.hear(x);
        l.hear(x);
        work.at(inner.progress.get() as f64 * 0.3)
    })?;
    let (n, heard) = (m.done(), l.done());
    if n.lufs < -69.0 {
        return Err("There is nothing to hear yet".into());
    }
    // Its tone against finished music and speech, which fall about 4.5 dB per octave above
    // 100 Hz (Elowsson and Friberg, "Long-term average spectrum in popular music").
    let bins = heard.tone.len();
    let band = |a: f32, b: f32| {
        let bin = |hz: f32| ((hz / 24000.0 * (bins - 1) as f32) as usize).min(bins - 1);
        let (a, b) = (bin(a), bin(b).max(bin(a) + 1));
        10.0 * (heard.tone[a..b].iter().sum::<f32>() / (b - a) as f32 + 1e-12).log10()
    };
    let usual = |hz: f32| -4.5 * (hz / 1000.0).log2();
    let places = [(60.0, 110.0, 80.0f32), (180.0, 350.0, 250.0), (700.0, 1400.0, 1000.0), (2500.0, 5000.0, 3500.0), (7000.0, 14000.0, 10000.0)];
    let off: Vec<f32> = places.iter().map(|(a, b, hz)| band(*a, *b) - usual(*hz)).collect();
    let mean = off[1..4].iter().sum::<f32>() / 3.0;
    let mut eq = Vec::new();
    for (k, (_, _, hz)) in places.iter().enumerate() {
        // A third of the way: a mix keeps its character. Nothing that isn't there is lifted.
        let by = if off[k] - mean < -24.0 { 0.0 } else { ((mean - off[k]) * 0.33).clamp(-3.5, 3.0) };
        eq.extend([*hz, (by * 10.0).round() / 10.0]);
    }
    // The threshold where the loud parts are; more for a mix that jumps.
    let ratio = (1.4 + (n.range - 4.0).max(0.0) * 0.12).min(3.0);
    let glue = vec![(n.rms + 4.0).clamp(-45.0, -6.0), ratio, 30.0, 200.0, 12.0, 0.0];
    let talks = doc.tracks.iter().filter(|t| t.kind == Kind::Voice && !t.sounds.is_empty()).count() * 2 > doc.tracks.iter().filter(|t| !t.sounds.is_empty()).count();
    let wide = !talks && (0.6..0.97).contains(&n.together);
    let set = move |doc: &mut SoundEdit| {
        doc.master.volume = 0.0;
        for (k, on) in [(0, eq.chunks(2).any(|c| c[1].abs() > 0.3)), (1, true), (2, false), (3, wide), (4, true)] {
            set_finish(doc, k, on);
            let kind = effect_named(FINISH[k].1);
            if let Some(e) = doc.master.effects.iter_mut().find(|e| Some(e.kind) == kind) {
                e.values = match k {
                    0 => eq.clone(),
                    1 => glue.clone(),
                    _ => FINISH[k].2.to_vec(),
                };
            }
        }
    };
    let mut d = doc.clone();
    set(&mut d);
    let (by, now) = master_for(&d, files, work, 0.3)?;
    Ok(Box::new(move |doc, _| {
        set(doc);
        doc.master.volume = by;
        Ok(format!("Finished: tone, level and {now:.1} LUFS"))
    }))
}

/// The silent parts of a sound, in seconds of the edit.
pub fn silent(s: &Sound, p: &Pcm, below: f32, longer: f64, keep: f64) -> Vec<(f64, f64)> {
    let (a, b) = span(s, p);
    let mut v: Vec<(f64, f64)> = measure::silences(p, a, b, below, longer * s.rate(), keep * s.rate()).into_iter().map(|(x, y)| (s.heard_at(x), s.heard_at(y))).map(|(x, y)| (x.min(y).max(s.start), x.max(y).min(s.end()))).filter(|(x, y)| y - x > 0.02).collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v
}

fn silence(doc: &SoundEdit, files: &Media, ids: Vec<Id>, below: f32, longer: f64, keep: f64, work: &Work) -> Result<Apply, String> {
    let mut cuts: Vec<(Id, Vec<(f64, f64)>)> = Vec::new();
    for (k, id) in ids.iter().enumerate() {
        let s = sound(doc, *id)?;
        let v = silent(s, &*file_of(files, s.media)?, below, longer, keep);
        cuts.push((*id, v.into_iter().map(|(a, b)| (a - s.start, b - s.start)).collect()));
        work.at((k + 1) as f64 / ids.len() as f64)?;
    }
    if cuts.iter().all(|c| c.1.is_empty()) {
        return Err("No silence that long".into());
    }
    Ok(Box::new(move |doc, _| {
        let (mut n, mut gone) = (0, 0.0);
        // The last ones first: what is before them stays where it is.
        cuts.sort_by(|a, b| doc.sound(b.0).map_or(0.0, |s| s.start).total_cmp(&doc.sound(a.0).map_or(0.0, |s| s.start)));
        for (id, v) in &cuts {
            let (t, k) = doc.find(*id).ok_or(GONE)?;
            let at = doc.tracks[t].sounds[k].start;
            let v: Vec<(f64, f64)> = v.iter().map(|(a, b)| (a + at, b + at)).collect();
            n += v.len();
            gone += doc.remove_parts(t, &v);
        }
        Ok(format!("Removed {}, {gone:.1} s", count(n, "silence")))
    }))
}

fn cut_pauses(doc: &SoundEdit, files: &Media, ids: Vec<Id>, work: &Work) -> Result<Apply, String> {
    let mut at = Vec::new();
    for id in &ids {
        let s = sound(doc, *id)?;
        let p = file_of(files, s.media)?;
        at.extend(silent(s, &p, measure::quiet_level(&p), 0.35, 0.0).into_iter().map(|(a, b)| (*id, (a + b) / 2.0)).filter(|(_, t)| *t > s.start + 0.05 && *t < s.end() - 0.05));
        work.at(0.9)?;
    }
    if at.is_empty() {
        return Err("No pauses in it".into());
    }
    at.sort_by(|a, b| b.1.total_cmp(&a.1));
    Ok(Box::new(move |doc, _| {
        let n = at.iter().filter(|(id, t)| doc.cut(*id, *t).is_some()).count();
        Ok(format!("Cut at {}", count(n, "pause")))
    }))
}

fn line_up(doc: &SoundEdit, files: &Media, ids: Vec<Id>, work: &Work) -> Result<Apply, String> {
    let (Some(first), true) = (ids.first(), ids.len() > 1) else { return Err("Put the recordings on tracks of their own, or pick them all".into()) };
    let a = sound(doc, *first)?;
    let pa = file_of(files, a.media)?;
    let mut to = Vec::new();
    let mut unsure = 0;
    for (k, id) in ids[1..].iter().enumerate() {
        let b = sound(doc, *id)?;
        match measure::lined_up(&pa, &*file_of(files, b.media)?) {
            // Where their files begin on the timeline, and from there the sound.
            Some((late, sure)) if sure > 0.12 => to.push((*id, a.start - a.offset + late + b.offset)),
            _ => unsure += 1,
        }
        work.at((k + 1) as f64 / ids.len() as f64)?;
    }
    if to.is_empty() {
        return Err("They don't sound like the same moment".into());
    }
    let first = *first;
    Ok(Box::new(move |doc, _| {
        // Nothing can be before the start: then all of them move later.
        let early = to.iter().map(|t| t.1).fold(0.0, f64::min);
        for (id, at) in to.iter().copied().chain([(first, doc.sound(first).ok_or(GONE)?.start)]) {
            doc.sound_mut(id).ok_or(GONE)?.start = at - early;
        }
        doc.tracks.iter_mut().for_each(SoundTrack::sort);
        Ok(format!("Lined up {}{}", count(to.len() + 1, "recording"), if unsure > 0 { format!(", {unsure} didn't fit") } else { String::new() }))
    }))
}

fn beats_of(doc: &SoundEdit, files: &Media, id: Id) -> Result<(Sound, measure::Beats), String> {
    let s = sound(doc, id)?;
    let p = file_of(files, s.media)?;
    let (a, b) = span(s, &p);
    Ok((s.clone(), measure::beats(&p, a, b).filter(|b| b.sure > 0.05).ok_or("No clear beat in it")?))
}

fn tempo(doc: &SoundEdit, files: &Media, id: Id) -> Result<Apply, String> {
    let (s, b) = beats_of(doc, files, id)?;
    let t = (b.tempo as f64 * s.rate()) as f32;
    // Whole numbers are what music is made in.
    let t = if (t - t.round()).abs() < 0.35 { t.round() } else { (t * 10.0).round() / 10.0 };
    Ok(Box::new(move |doc, _| {
        doc.tempo = t.clamp(20.0, 300.0);
        Ok(format!("{t} BPM"))
    }))
}

fn to_beat(doc: &SoundEdit, files: &Media, id: Id) -> Result<Apply, String> {
    let (s, b) = beats_of(doc, files, id)?;
    if s.reverse || !s.takes.is_empty() {
        return Err("Make it one sound first".into());
    }
    let beat = 60.0 / doc.tempo.max(20.0) as f64;
    // Each beat goes to the next free one of the edit.
    let mut to: Vec<(f64, f64)> = Vec::new();
    for t in &b.at {
        let heard = s.heard_at(*t);
        let mut k = (heard / beat).round();
        if let Some(l) = to.last() {
            k = k.max((l.1 / beat).round() + 1.0);
        }
        to.push((*t, k * beat));
    }
    // Beats that go twice as fast or slow would sound wrong: then the tempo is another one.
    let per = (to[to.len() - 1].1 - to[0].1) / (to[to.len() - 1].0 - to[0].0);
    if !(0.5..2.0).contains(&(per * s.rate())) {
        return Err(format!("Its beat is {:.0} BPM, too far from {:.0}", b.tempo, doc.tempo));
    }
    let end = s.offset + s.len * s.rate();
    let mut pieces = Vec::new();
    let piece = |a: f64, b: f64, x: f64, y: f64| Sound { id: Id::new(), start: x, len: y - x, offset: a, speed: ((b - a) / (y - x) * 100.0) as f32, fade_in: 0.0, fade_out: 0.0, stretch: 2, ..s.clone() };
    // What is before the first and after the last beat keeps its speed.
    let (f, l) = (to[0], to[to.len() - 1]);
    let lead = ((f.0 - s.offset) / s.rate()).min(f.1);
    if lead > 0.02 {
        pieces.push(piece(f.0 - lead * s.rate(), f.0, f.1 - lead, f.1));
    }
    pieces.extend(to.windows(2).map(|w| piece(w[0].0, w[1].0, w[0].1, w[1].1)));
    if end - l.0 > 0.02 {
        pieces.push(piece(l.0, end, l.1, l.1 + (end - l.0) / s.rate()));
    }
    if let Some(p) = pieces.first_mut() {
        p.fade_in = s.fade_in;
    }
    if let Some(p) = pieces.last_mut() {
        p.fade_out = s.fade_out;
    }
    let n = to.len();
    Ok(Box::new(move |doc, _| {
        let (t, k) = doc.find(id).ok_or(GONE)?;
        doc.tracks[t].sounds.remove(k);
        doc.tracks[t].sounds.extend(pieces);
        doc.tracks[t].sort();
        Ok(format!("Moved {} onto the beat", count(n, "hit")))
    }))
}

fn split_up(doc: &SoundEdit, files: &Media, id: Id, way: usize, people: usize, work: &Work) -> Result<Apply, String> {
    let s = sound(doc, id)?.clone();
    if !s.takes.is_empty() {
        return Err("Make it one sound first".into());
    }
    let p = file_of(files, s.media)?;
    if way == 2 {
        let who = people_in(&p, span(&s, &p), people);
        work.at(0.95)?;
        let n = who.iter().map(|w| w.2 + 1).max().unwrap_or(0);
        if n < 2 {
            return Err("Only one person talks in it".into());
        }
        return Ok(Box::new(move |doc, _| {
            let (t, k) = doc.find(id).ok_or(GONE)?;
            doc.tracks[t].sounds[k].muted = true;
            for person in 0..n {
                let at = doc.add_track(&format!("Speaker {}", person + 1), Kind::Voice);
                let mut list = Vec::new();
                for (a, b, _) in who.iter().filter(|w| w.2 == person) {
                    let mut c = Sound { id: Id::new(), muted: false, ..s.clone() };
                    let (x, y) = (s.heard_at(*a), s.heard_at(*b));
                    c.trim_start(x.min(y).max(s.start));
                    c.trim_end(x.max(y).min(s.end()));
                    // Short, so nothing clicks at the cuts.
                    (c.fade_in, c.fade_out) = (0.02, 0.05);
                    list.push(c);
                }
                doc.tracks[at].sounds = list;
                let new = doc.tracks.remove(at);
                doc.tracks.insert(t + 1 + person, new);
            }
            Ok(format!("{n} people, each on their own track"))
        }));
    }
    let made = split::split(&p, &s.name, way, work)?;
    Ok(Box::new(move |doc, add| {
        let (t, k) = doc.find(id).ok_or(GONE)?;
        doc.tracks[t].sounds[k].muted = true;
        let n = made.len();
        for (i, (path, name, kind)) in made.into_iter().enumerate() {
            let media = add(&path, &format!("{}, {name}", s.name));
            let at = doc.add_track(name, kind);
            doc.tracks[at].sounds = vec![Sound { id: Id::new(), media, name: name.into(), muted: false, ..s.clone() }];
            let new = doc.tracks.remove(at);
            doc.tracks.insert(t + 1 + i, new);
        }
        Ok(format!("Split into {n}; the original is muted"))
    }))
}

/// Who talks when: (from, to, who), in seconds of the file.
fn people_in(p: &Pcm, (a, b): (f64, f64), people: usize) -> Vec<(f64, f64, usize)> {
    let mut parts = Vec::new();
    let mut from = a;
    for (x, y) in measure::silences(p, a, b, measure::quiet_level(p), 0.25, 0.0).into_iter().chain([(b, b)]) {
        if x - from > 0.08 {
            parts.push((from, x));
        }
        from = y;
    }
    // Long ones may hold two people who left no pause: looked at in halves.
    let parts: Vec<(f64, f64)> = parts.into_iter().flat_map(|(x, y)| { let n = ((y - x) / 4.0).ceil().max(1.0); (0..n as usize).map(move |k| (x + (y - x) * k as f64 / n, x + (y - x) * (k + 1) as f64 / n)) }).collect();
    let prints: Vec<_> = parts.iter().map(|(x, y)| speech::print_of(p, *x, *y)).collect();
    let who = speech::cluster(&prints, people);
    let mut out: Vec<(f64, f64, usize)> = Vec::new();
    for ((x, y), w) in parts.into_iter().zip(who) {
        match out.last_mut() {
            Some(l) if l.2 == w => l.1 = y,
            // Both sides of a pause get half of it.
            Some(l) => {
                let mid = (l.1 + x) / 2.0;
                l.1 = mid.min(l.1 + 0.15);
                out.push((mid.max(x - 0.1), y, w));
            }
            None => out.push(((x - 0.1).max(a), y, w)),
        }
    }
    out
}

fn hear(doc: &SoundEdit, files: &Media, ids: Vec<Id>, model: Option<Model>, language: &str, work: &Work) -> Result<Apply, String> {
    let mut media: Vec<Id> = Vec::new();
    for id in &ids {
        let m = sound(doc, *id)?.media;
        if !media.contains(&m) {
            media.push(m);
        }
    }
    let mut out = Vec::new();
    for (k, m) in media.iter().enumerate() {
        let p = file_of(files, *m)?;
        let inner = Work::default();
        let (n, inner2) = (media.len() as f64, inner.clone());
        // Its own progress is a part of ours.
        let words = std::thread::scope(|sc| {
            let h = sc.spawn(|| speech::words(&p, model, language, &inner2));
            while !h.is_finished() {
                std::thread::sleep(std::time::Duration::from_millis(30));
                if work.at((k as f64 + inner.progress.get() as f64 * 0.95) / n).is_err() {
                    inner.stop();
                }
            }
            h.join().unwrap_or_else(|_| Err("It can't be written down".into()))
        })?;
        let who = speech::who_speaks(&p, &words, 0);
        out.push((*m, words, who));
    }
    let said: usize = out.iter().map(|o| o.1.iter().filter(|w| w.kind != Said::Pause).count()).sum();
    if said == 0 {
        return Err("Nobody talks in it".into());
    }
    Ok(Box::new(move |doc, _| {
        for (m, words, who) in out {
            let base = if doc.words_of(m).is_some() || doc.words.is_empty() { 0 } else { doc.people.len() };
            let mut turns: Vec<(usize, usize)> = Vec::new();
            for (k, w) in who.iter().enumerate() {
                if turns.last().is_none_or(|t| t.1 != w + base) {
                    turns.push((k, w + base));
                }
                while doc.people.len() <= w + base {
                    doc.people.push(format!("Speaker {}", doc.people.len() + 1));
                }
            }
            let list = Words { media: m, words: Arc::new(words), who: turns };
            match doc.words_of(m) {
                Some(k) => doc.words[k] = list,
                None => doc.words.push(list),
            }
        }
        Ok(count(said, "word"))
    }))
}

/// How well a part of a take was recorded: far over its noise, not cut off, and full.
fn grade(p: &Pcm, a: f64, b: f64) -> f32 {
    let n = ((b - a) * RATE as f64) as usize;
    let mut x = vec![[0.0; 2]; n.min(RATE as usize * 60)];
    p.read((a * RATE as f64) as i64, &mut x);
    let mut parts: Vec<f32> = x.chunks(960).map(|c| c.iter().map(|s| ((s[0] + s[1]) / 2.0).powi(2)).sum::<f32>() / c.len() as f32).collect();
    if parts.is_empty() {
        return -100.0;
    }
    parts.sort_by(f32::total_cmp);
    let at = |q: f32| 10.0 * (parts[((parts.len() - 1) as f32 * q) as usize] + 1e-10).log10();
    let (floor, loud) = (at(0.1).max(p.floor_db()), at(0.9));
    let flat = x.windows(3).filter(|w| w[1][0].abs() > 0.98 && w[0][0] == w[1][0] && w[1][0] == w[2][0]).count();
    // Past 45 dB nobody hears a difference; a mumbled part counts less.
    (loud - floor).min(45.0) + (loud + 20.0).clamp(-15.0, 0.0) * 0.6 - (flat as f32).min(20.0)
}

fn best_take(doc: &SoundEdit, files: &Media, id: Id, work: &Work) -> Result<Apply, String> {
    let s = sound(doc, id)?;
    if s.takes.len() < 2 {
        return Err("Record it again first: one take has no better one".into());
    }
    let takes: Vec<(Arc<Pcm>, f64)> = s.takes.iter().map(|t| Ok((file_of(files, t.media)?, t.offset))).collect::<Result<_, String>>()?;
    // Switched only where every take is quiet, nearly.
    let step = 0.02;
    let n = (s.len / step) as usize;
    let most = |k: usize| takes.iter().map(|(p, o)| p.peak_between(o + k as f64 * step * s.rate(), o + (k + 1) as f64 * step * s.rate()) / amp(measure::quiet_level(p))).fold(0.0, f32::max);
    let quiet: Vec<f32> = (0..n).map(most).collect();
    let mut cuts = vec![0.0];
    let mut k = 0;
    while k < n {
        if quiet[k] < 1.0 {
            let from = k;
            while k < n && quiet[k] < 1.0 {
                k += 1;
            }
            let at = (from + k) as f64 / 2.0 * step;
            if (k - from) as f64 * step > 0.15 && at - cuts[cuts.len() - 1] > 1.0 && s.len - at > 0.6 {
                cuts.push(at);
            }
        }
        k += 1;
    }
    cuts.push(s.len);
    let mut parts: Vec<(f32, usize)> = Vec::new();
    for w in cuts.windows(2) {
        let best = takes.iter().enumerate().map(|(i, (p, o))| (i, grade(p, o + w[0] * s.rate(), o + w[1] * s.rate()))).max_by(|a, b| a.1.total_cmp(&b.1)).map_or(0, |b| b.0);
        match parts.last_mut() {
            Some(l) if l.1 == best => l.0 = (w[1] / s.len) as f32,
            _ => parts.push(((w[1] / s.len) as f32, best)),
        }
        work.at(w[1] / s.len)?;
    }
    if let Some(l) = parts.last_mut() {
        l.0 = 1.0;
    }
    Ok(Box::new(move |doc, _| {
        let s = doc.sound_mut(id).ok_or(GONE)?;
        let mut used: Vec<usize> = parts.iter().map(|p| p.1).collect();
        used.sort_unstable();
        used.dedup();
        s.parts = parts;
        Ok(format!("Made from {}", count(used.len(), "take")))
    }))
}

fn one(doc: &SoundEdit, files: &Media, ids: Vec<Id>, work: &Work) -> Result<Apply, String> {
    let mut list: Vec<Sound> = ids.iter().map(|id| sound(doc, *id).cloned()).collect::<Result<_, _>>()?;
    let track = doc.find(*ids.first().ok_or("Pick a sound first")?).ok_or(GONE)?.0;
    if ids.iter().any(|id| doc.find(*id).is_none_or(|f| f.0 != track)) {
        return Err("They are on different tracks".into());
    }
    list.sort_by(|a, b| a.start.total_cmp(&b.start));
    let takes = list.len() == 1;
    if takes {
        // Its volume and fades stay with it, so they can still be changed.
        (list[0].volume, list[0].fade_in, list[0].fade_out) = (0.0, 0.0, 0.0);
    }
    let name = list[0].name.clone();
    let dir = synth::folder().join("Joined");
    std::fs::create_dir_all(&dir).map_err(|e| format!("can't make {}: {e}", dir.display()))?;
    let path = dir.join(format!("{} {}.wav", save::file_name(&name), &crate::pcm::hash(&[format!("{list:?}").as_bytes()])[..6]));
    let tmp = path.with_extension("part");
    let mut w = wav::Wav::create(&tmp, RATE, 2, wav::Bits::F32).map_err(|e| e.to_string())?;
    let r = alone(doc, files, &list, work, |x| w.write(x.as_flattened()).map_err(|e| format!("the disk is full? {e}")));
    if let Err(e) = r.and_then(|()| w.finish().map(drop).map_err(|e| e.to_string())) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    let (start, end) = (list[0].start, list.iter().map(Sound::end).fold(0.0, f64::max));
    Ok(Box::new(move |doc, add| {
        let media = add(&path, &name);
        if takes {
            let s = doc.sound_mut(ids[0]).ok_or(GONE)?;
            // What was changed about it is in the file now.
            let all = std::mem::take(&mut s.takes);
            let whole = Take { name: "All in One".into(), media, offset: 0.0 };
            *s = Sound { media, offset: 0.0, speed: 100.0, pitch: 0.0, stretch: 0, reverse: false, repeat: false, sides: 0, notes: Vec::new(), mends: Vec::new(), steady: 0.0, parts: Vec::new(), ..s.clone() };
            if all.len() > 1 {
                s.takes = all.into_iter().chain([whole]).collect();
                let k = s.takes.len() - 1;
                s.use_take(k);
            }
            return Ok("One sound now; the takes are kept".into());
        }
        let t = doc.find(ids[0]).ok_or(GONE)?.0;
        doc.tracks[t].sounds.retain(|s| !ids.contains(&s.id));
        let mut s = Sound::new(&name, media, start, end - start);
        s.id = ids[0];
        doc.tracks[t].sounds.push(s);
        doc.tracks[t].sort();
        Ok(format!("Joined {}", count(ids.len(), "sound")))
    }))
}

/// The pitch of what a sound reads of its file, every 10 ms.
pub fn curve_of(s: &Sound, p: &Pcm) -> Vec<f32> {
    let (a, b) = span(s, p);
    let from = (a * RATE as f64) as i64;
    pitch::curve(|at, x| p.read(from + at, x), ((b - a) * RATE as f64).max(0.0) as usize)
}

fn notes(doc: &SoundEdit, files: &Media, id: Id) -> Result<Apply, String> {
    let s = sound(doc, id)?;
    let found = pitch::notes(&curve_of(s, &*file_of(files, s.media)?), s.offset);
    if found.is_empty() {
        return Err("No notes in it: one voice or instrument at a time works best".into());
    }
    Ok(Box::new(move |doc, _| {
        let n = found.len();
        doc.sound_mut(id).ok_or(GONE)?.notes = found;
        Ok(count(n, "note"))
    }))
}

fn key(doc: &SoundEdit, files: &Media, id: Id) -> Result<Apply, String> {
    let s = sound(doc, id)?;
    let p = file_of(files, s.media)?;
    let found = pitch::notes(&curve_of(s, &p), s.offset);
    // One voice says it with its notes; music with all that sounds.
    let sung: f64 = found.iter().map(|n| n.len).sum();
    let k = if sung > s.len * 0.3 { pitch::find_key(&found) } else { pitch::key_of(&chroma(&p, span(s, &p))) };
    let (key, scale) = k.ok_or("No key in it")?;
    Ok(Box::new(move |doc, _| {
        (doc.key, doc.scale) = (key, scale);
        Ok(format!("{} {}", halos_core::sound_fx::KEYS[key], halos_core::sound_fx::SCALES[scale].0))
    }))
}

/// How much of each of the twelve notes sounds.
fn chroma(p: &Pcm, (a, b): (f64, f64)) -> [f32; 12] {
    const N: usize = 8192;
    let (fwd, _) = crate::spectrum::plan(N);
    let win = crate::spectrum::hann(N);
    let mut spec = fwd.make_output_vec();
    let (mut buf, mut x) = (vec![[0.0; 2]; N], vec![0.0; N]);
    let mut out = [0.0f32; 12];
    let step = ((b - a) / 400.0).max(0.1);
    let mut t = a;
    while t < b {
        p.read((t * RATE as f64) as i64, &mut buf);
        x.iter_mut().zip(&buf).zip(&win).for_each(|((x, s), w)| *x = (s[0] + s[1]) / 2.0 * w);
        let _ = fwd.process(&mut x, &mut spec);
        for (k, c) in spec.iter().enumerate().skip(10) {
            let hz = k as f32 * RATE as f32 / N as f32;
            if hz > 2000.0 {
                break;
            }
            // Only real tones: higher than both neighbors.
            let m = c.norm();
            if m > spec[k - 1].norm() && m > spec[k + 1].norm() {
                out[(pitch::midi(hz).round() as i32).rem_euclid(12) as usize] += m.sqrt();
            }
        }
        t += step;
    }
    out
}

fn fix_all(files: &Media, problems: Vec<Problem>) -> Result<Apply, String> {
    let files = files.clone();
    Ok(Box::new(move |doc, _| {
        let n = problems.iter().filter(|p| measure::fix(doc, p, &files)).count();
        if n == 0 { Err("Nothing left to fix".into()) } else { Ok(format!("Fixed {}", count(n, "problem"))) }
    }))
}

fn chapters(doc: &SoundEdit, files: &Media) -> Result<Apply, String> {
    let least = (doc.length() / 12.0).clamp(20.0, 300.0);
    let found = measure::chapters(doc, files, least)?;
    if found.is_empty() {
        return Err("No long pauses to start chapters after".into());
    }
    Ok(Box::new(move |doc, _| {
        let n = found.len();
        doc.marks.retain(|m| m.kind != MarkKind::Chapter);
        doc.marks.extend(found);
        doc.marks.sort_by(|a, b| a.at.total_cmp(&b.at));
        Ok(count(n, "chapter"))
    }))
}

/// Puts a sound at `at` on a track with room for it: the given one, or one of its kind, or
/// a new one.
pub fn place(doc: &mut SoundEdit, s: Sound, track: Option<Id>, kind: Kind) -> Id {
    let room = |t: &SoundTrack| !t.group && !t.locked && t.sounds.iter().all(|o| o.end() <= s.start + 1e-6 || o.start >= s.end() - 1e-6);
    let i = track.and_then(|t| doc.track_index(t)).filter(|i| !doc.tracks[*i].group && !doc.tracks[*i].locked).or_else(|| doc.tracks.iter().position(|t| t.kind == kind && room(t))).unwrap_or_else(|| doc.add_track(kind.name(), kind));
    let id = s.id;
    doc.tracks[i].sounds.push(s);
    doc.tracks[i].sort();
    id
}

fn make(item: usize, wish: synth::Wish, at: f64, track: Option<Id>) -> Result<Apply, String> {
    let path = synth::file(item, &wish)?;
    let secs = store().media_now(&path.to_string_lossy())?.secs();
    let it = &synth::ITEMS[item];
    let kind = match it.shelf {
        synth::Shelf::Music => Kind::Music,
        synth::Shelf::Ambience => Kind::Ambience,
        _ => Kind::Effects,
    };
    Ok(Box::new(move |doc, add| {
        let media = add(&path, it.name);
        place(doc, Sound::new(it.name, media, at, secs), track, kind);
        Ok(format!("Added {}", it.name))
    }))
}

#[allow(clippy::too_many_arguments)]
fn speak(text: String, who: Speaker, mood: usize, speed: f32, me: Option<Learned>, at: f64, track: Option<Id>, work: &Work) -> Result<Apply, String> {
    let made = speech::speak(&text, &who, mood, speed, me.as_ref(), work)?;
    let path = speech::file(&text, &who, mood, speed);
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("can't make {}: {e}", d.display()))?;
    }
    wav::save(&path, &made.sound, wav::Bits::I24)?;
    let secs = made.sound.len() as f64 / RATE as f64;
    Ok(Box::new(move |doc, add| {
        let name = path.file_stem().map_or(who.name.clone(), |s| s.to_string_lossy().rsplit_once(' ').map_or(String::new(), |n| n.0.to_string()));
        let media = add(&path, &name);
        place(doc, Sound::new(&name, media, at, secs), track, Kind::Voice);
        // What it says is known: no need to listen to it.
        let person = doc.people.iter().position(|p| *p == who.name).unwrap_or_else(|| {
            doc.people.push(who.name.clone());
            doc.people.len() - 1
        });
        doc.words.retain(|w| w.media != media);
        doc.words.push(Words { media, words: Arc::new(made.words), who: vec![(0, person)] });
        Ok(format!("{} says it in {secs:.1} s", who.name))
    }))
}

fn fix_word(doc: &SoundEdit, files: &Media, media: Id, word: usize, text: String, work: &Work) -> Result<Apply, String> {
    let list = doc.words_of(media).ok_or("Its words aren't known yet")?;
    let w = doc.words[list].words.get(word).ok_or(GONE)?.clone();
    let p = file_of(files, media)?;
    let me = speech::learn(&[p.clone()]).ok_or("There is too little of the voice to learn it")?;
    let who = speech::like(&me).ok_or("There are no voices on this computer")?;
    let made = speech::speak(&text, &who, 0, 100.0, Some(&me), work)?;
    // As loud as what is around it.
    let level = |x: &[S]| {
        let mut v: Vec<f32> = x.chunks(480).map(|c| c.iter().map(|s| s[0] * s[0] + s[1] * s[1]).sum::<f32>() / c.len() as f32).collect();
        v.sort_by(f32::total_cmp);
        10.0 * (v.get(v.len() * 9 / 10).copied().unwrap_or(0.0) + 1e-12).log10()
    };
    let mut near = vec![[0.0; 2]; RATE as usize * 6];
    p.read(((w.start as f64 - 3.0) * RATE as f64) as i64, &mut near);
    let by = (level(&near) - level(&made.sound)).clamp(-24.0, 24.0);
    let path = speech::file(&text, &who, 0, 100.0).with_file_name(format!("{} {}.wav", save::file_name(&text), &crate::pcm::hash(&[format!("{media:?} {word} {text}").as_bytes()])[..6]));
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("can't make {}: {e}", d.display()))?;
    }
    wav::save(&path, &made.sound, wav::Bits::I24)?;
    let secs = made.sound.len() as f64 / RATE as f64;
    Ok(Box::new(move |doc, add| {
        let list = doc.words_of(media).ok_or(GONE)?;
        // Where it is heard, before it goes.
        let h = doc.heard_words().into_iter().find(|h| h.list == list && h.word == word && !h.cut).ok_or("That word isn't heard")?;
        let place = doc.tracks[h.track].sounds.iter().find(|s| s.media == media && s.holds((h.start + h.end) / 2.0)).cloned().ok_or(GONE)?;
        doc.tracks[h.track].remove_part(h.start, h.end, true);
        if let Some(over) = doc.tracks[h.track].sounds.iter().find(|s| s.start < h.start - 1e-6 && s.end() > h.start + 1e-6).map(|s| s.id) {
            doc.cut(over, h.start);
        }
        doc.tracks[h.track].make_room(h.start, secs);
        let new = add(&path, &text);
        let mut s = Sound::new(&text, new, h.start, secs);
        s.volume = (place.volume + by).clamp(-60.0, 36.0);
        doc.tracks[h.track].sounds.push(s);
        doc.tracks[h.track].sort();
        let person = doc.words[list].speaker(word);
        let mut words = made.words;
        words.retain(|w| w.kind != Said::Pause);
        doc.words.push(Words { media: new, words: Arc::new(words), who: vec![(0, person)] });
        Ok(format!("Said \"{text}\" instead"))
    }))
}

fn say_again(lines: Vec<(f64, f64, String)>, who: Speaker, work: &Work) -> Result<Apply, String> {
    let lines: Vec<_> = lines.into_iter().filter(|l| !l.2.trim().is_empty()).collect();
    if lines.is_empty() {
        return Err("Type what should be said".into());
    }
    let mut made = Vec::new();
    for (k, (a, b, text)) in lines.iter().enumerate() {
        let quiet = Work::default();
        let mut speed = 100.0;
        let mut s = speech::speak(text, &who, 0, speed, None, &quiet)?;
        // As long as the original, as far as that still sounds natural.
        let room = lines.get(k + 1).map_or(b + 1.5, |n| n.0 - 0.1).max(b - 0.01) - a;
        let secs = s.sound.len() as f64 / RATE as f64;
        if secs > room {
            speed = (100.0 * secs / room).min(150.0) as f32;
            s = speech::speak(text, &who, 0, speed, None, &quiet)?;
        }
        let path = speech::file(text, &who, 0, speed);
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("can't make {}: {e}", d.display()))?;
        }
        wav::save(&path, &s.sound, wav::Bits::I24)?;
        made.push((*a, path, text.clone(), s));
        work.at((k + 1) as f64 / lines.len() as f64)?;
    }
    Ok(Box::new(move |doc, add| {
        let i = doc.add_track("Other Language", Kind::Voice);
        let n = made.len();
        let person = doc.people.iter().position(|p| *p == who.name).unwrap_or_else(|| {
            doc.people.push(who.name.clone());
            doc.people.len() - 1
        });
        let mut from = 0.0f64;
        for (at, path, text, s) in made {
            let media = add(&path, &text.chars().take(40).collect::<String>());
            let secs = s.sound.len() as f64 / RATE as f64;
            // Never over the line before.
            let at = at.max(from);
            from = at + secs;
            doc.tracks[i].sounds.push(Sound::new(&text.chars().take(40).collect::<String>(), media, at, secs));
            doc.words.retain(|w| w.media != media);
            doc.words.push(Words { media, words: Arc::new(s.words), who: vec![(0, person)] });
        }
        Ok(format!("Said {} again, on a new track", count(n, "line")))
    }))
}

fn learn_noise(doc: &SoundEdit, files: &Media, track: Id, part: Option<(f64, f64)>) -> Result<Apply, String> {
    let t = &doc.tracks[doc.track_index(track).ok_or(GONE)?];
    let found = match part {
        Some((a, b)) => {
            let s = t.sounds.iter().filter(|s| s.start < b && s.end() > a).max_by(|x, y| (x.end().min(b) - x.start.max(a)).total_cmp(&(y.end().min(b) - y.start.max(a)))).ok_or("There is no sound in that part")?;
            let (x, y) = (s.source_at(a.max(s.start)), s.source_at(b.min(s.end())));
            Some((s.media, x.min(y), x.max(y)))
        }
        None => {
            // The quietest half second that isn't digital silence.
            let mut best: Option<(f32, (Id, f64, f64))> = None;
            for s in &t.sounds {
                let p = file_of(files, s.media)?;
                let (mut a, b) = span(s, &p);
                while a + 0.5 < b {
                    let l = p.peak_between(a, a + 0.5);
                    if l > 1e-5 && best.is_none_or(|x| l < x.0) {
                        best = Some((l, (s.media, a, a + 0.5)));
                    }
                    a += 0.1;
                }
            }
            best.map(|b| b.1)
        }
    };
    let (m, a, b) = found.ok_or("There is no quiet part to learn from")?;
    if b - a < 0.15 {
        return Err("Pick a longer part, half a second or more".into());
    }
    Ok(Box::new(move |doc, _| {
        let i = doc.track_index(track).ok_or(GONE)?;
        let t = &mut doc.tracks[i];
        t.noise_print = Some((m, a, b));
        if t.voice.noise == 0.0 {
            t.voice.noise = 70.0;
        }
        Ok(format!("Learned the noise from {:.1} s", b - a))
    }))
}

fn match_voice(doc: &SoundEdit, files: &Media, track: Id, like: Id) -> Result<Apply, String> {
    let t = &doc.tracks[doc.track_index(track).ok_or(GONE)?];
    let mut own = Vec::new();
    for s in &t.sounds {
        own.push(file_of(files, s.media)?);
    }
    own.dedup_by(|a, b| Arc::ptr_eq(a, b));
    let (mine, other) = (speech::learn(&own).ok_or("There is no voice on this track")?, speech::learn(&[file_of(files, like)?]).ok_or("Nobody talks in that recording")?);
    let by = (other.note - mine.note).clamp(-12.0, 12.0);
    Ok(Box::new(move |doc, _| {
        let i = doc.track_index(track).ok_or(GONE)?;
        let t = &mut doc.tracks[i];
        (t.voice.pitch, t.voice.body) = if by.abs() < 0.4 { (0.0, 0.0) } else { (by, by * 0.45) };
        let kind = effect_named("Match Tone").unwrap_or(12);
        t.effects.retain(|e| e.kind != kind);
        let mut e = SoundEffect::new(kind);
        e.like = Some(like);
        t.effects.insert(0, e);
        Ok(format!("Closer now: {by:+.1} semitones, and the same tone"))
    }))
}

/// Guesses what a file is from how it sounds.
pub fn kind_of(p: &Pcm, name: &str) -> Kind {
    let low = name.to_lowercase();
    let has = |w: &[&str]| w.iter().any(|w| low.contains(w));
    if has(&["voice", "talk", "podcast", "interview", "vocal", "speech", "narrat", "recording", "mic"]) {
        return Kind::Voice;
    }
    if has(&["music", "song", "beat", "loop", "theme"]) {
        return Kind::Music;
    }
    if p.secs() < 6.0 {
        return Kind::Effects;
    }
    // Talking stops and starts; music and rain go on.
    let n = (p.frames as usize).min(RATE as usize * 60);
    let v = pitch::curve(|at, b| p.read(at, b), n);
    let sung = v.iter().filter(|v| **v > 33.0 && **v < 72.0).count() as f32 / v.len().max(1) as f32;
    let gaps = measure::silences(p, 0.0, p.secs().min(60.0), measure::quiet_level(p), 0.12, 0.0).len() as f64 / (p.secs().min(60.0) / 10.0);
    if sung > 0.15 && gaps > 1.2 {
        return Kind::Voice;
    }
    if measure::beats(p, 0.0, p.secs().min(60.0)).is_some_and(|b| b.sure > 0.25) { Kind::Music } else if has(&["rain", "wind", "room", "ambien", "noise", "sea", "forest"]) { Kind::Ambience } else { Kind::Music }
}

fn import(list: Vec<PathBuf>, at: f64, track: Option<Id>, work: &Work) -> Result<Apply, String> {
    let mut read = Vec::new();
    let mut bad = Vec::new();
    for (k, f) in list.iter().enumerate() {
        let name = f.file_stem().map_or("Sound".into(), |s| s.to_string_lossy().into_owned());
        match store().media_now(&f.to_string_lossy()) {
            Ok(p) => read.push((f.clone(), kind_of(&p, &name), p.secs(), name)),
            Err(_) => bad.push(name),
        }
        work.at((k + 1) as f64 / list.len() as f64)?;
    }
    if read.is_empty() {
        return Err(format!("No sound in {}", bad.join(", ")));
    }
    Ok(Box::new(move |doc, add| {
        let n = read.len();
        let mut from = at;
        for (path, kind, secs, name) in read {
            let media = add(&path, &path.file_name().map_or(name.clone(), |f| f.to_string_lossy().into_owned()));
            // Dropped on a track they follow each other there; else each finds its own.
            place(doc, Sound::new(&name, media, from, secs), track, kind);
            if track.is_some() {
                from += secs;
            }
        }
        Ok(format!("Added {}{}", count(n, "sound"), if bad.is_empty() { String::new() } else { format!("; no sound in {}", bad.join(", ")) }))
    }))
}

// ---------------------------------------------------------------------------------
// Many files at once

pub const STEPS: [&str; 6] = ["Remove Noise", "Better Voice", "Remove Silence", "Match Loudness", "Fade In and Out", "Another Format"];

/// Does the same `steps` to a file, and saves it into `out`.
pub fn batch(file: &Path, steps: &[usize], target: usize, format: &save::Save, out: &Path, work: &Work) -> Result<save::Saved, String> {
    let p = store().media_now(&file.to_string_lossy())?;
    let name = file.file_stem().map_or("Sound".into(), |s| s.to_string_lossy().into_owned());
    let media = Id::new();
    let files: Media = [(media, file.to_string_lossy().into_owned())].into();
    let mut d = SoundEdit { target, ..Default::default() };
    let i = d.add_track("Voice", kind_of(&p, &name));
    d.tracks[i].sounds.push(Sound::new(&name, media, 0.0, p.secs()));
    // As it is, unless a step says otherwise.
    d.master.effects.clear();
    let mut s = save::Save { what: save::What::Mix, loudness: None, ..format.clone() };
    for step in steps {
        match step {
            0 => d.tracks[i].voice.noise = 70.0,
            1 => d.tracks[i].voice.set_quality(2),
            2 => {
                let id = d.tracks[i].sounds[0].id;
                if let Ok(f) = silence(&d, &files, vec![id], measure::quiet_level(&p), 0.7, 0.2, &Work::default()) {
                    f(&mut d, &mut |_, _| media)?;
                }
            }
            3 => s.loudness = Some(TARGETS[target.min(TARGETS.len() - 1)].1),
            4 => {
                let n = d.tracks[i].sounds.len() - 1;
                d.tracks[i].sounds[0].fade_in = 0.5;
                d.tracks[i].sounds[n].fade_out = 1.5;
            }
            _ => {}
        }
    }
    if !steps.contains(&5) {
        // The same kind of file as it was, if we can write it.
        let ext = file.extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase());
        s.format = save::FORMATS.iter().position(|f| f.ext == ext).unwrap_or(0);
    }
    s.title = name.clone();
    let mut path = out.join(format!("{}.{}", save::file_name(&name), save::FORMATS[s.format].ext));
    // Never over the original, nor another one.
    let mut k = 2;
    while path.exists() {
        path = out.join(format!("{} {k}.{}", save::file_name(&name), save::FORMATS[s.format].ext));
        k += 1;
    }
    save::save(&d, &files, &path, &s, work)?.into_iter().next().ok_or_else(|| "Nothing was saved".into())
}

// ---------------------------------------------------------------------------------
/// The same to many files, one after another. Says how it went.
pub fn batch_all(files: &[PathBuf], steps: &[usize], target: usize, form: &save::Save, out: &Path, work: &Work) -> Result<String, String> {
    let mut bad = Vec::new();
    let n = files.len();
    for (k, f) in files.iter().enumerate() {
        // Each file's own progress is a part of the whole.
        let r = part(work, k as f64 / n as f64, 1.0 / n as f64, |w| batch(f, steps, target, form, out, w));
        work.at((k + 1) as f64 / n as f64)?;
        if let Err(e) = r {
            bad.push(format!("{}: {e}", f.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned())));
        }
    }
    let done = n - bad.len();
    if done == 0 {
        return Err(if n == 0 { "Pick files first".into() } else { bad.join("; ") });
    }
    Ok(format!("{done} of {n} saved in {}{}", out.display(), if bad.is_empty() { String::new() } else { format!(". Not {}", bad.join("; ")) }))
}

/// Does something with its own progress as a part of `work`'s, and stops it with it.
fn part<T: Send>(work: &Work, from: f64, size: f64, f: impl FnOnce(&Work) -> Result<T, String> + Send) -> Result<T, String> {
    let inner = Work::default();
    let i = inner.clone();
    std::thread::scope(|sc| {
        let h = sc.spawn(move || f(&i));
        while !h.is_finished() {
            std::thread::sleep(std::time::Duration::from_millis(20));
            if work.at(from + inner.progress.get() as f64 * size).is_err() {
                inner.stop();
            }
        }
        h.join().unwrap_or_else(|_| Err("it can't be read".into()))
    })
}

/// Where recordings with another voice are kept.
const VOICES: &str = "Voices";

/// Which of [`halos_voice::voices::VOICES`] says a sound now. None: whoever was recorded.
pub fn voice_of(s: &Sound) -> Option<usize> {
    halos_voice::voices::named(s.takes.get(s.parts.first()?.1)?.name.strip_prefix("As ")?)
}

/// Hears the recording again where a changed voice is heard.
pub fn as_recorded(s: &mut Sound) {
    let voice = |t: &Take| t.name.strip_prefix("As ").is_some_and(|n| halos_voice::voices::named(n).is_some());
    if voice_of(s).is_some()
        && let Some(k) = s.takes[..s.parts[0].1].iter().rposition(|t| !voice(t))
    {
        s.use_take(k);
    }
}

/// The recording a sound is made from, also when a changed voice is heard now: the file and
/// where the sound starts in it.
fn recording(files: &Media, s: &Sound) -> Result<(Id, f64), String> {
    if s.takes.is_empty() || s.parts.is_empty() {
        return Ok((s.media, s.offset));
    }
    let dir = synth::folder().join(VOICES);
    let made = |t: &Take| files.get(&t.media).is_some_and(|p| Path::new(p).parent() == Some(&dir));
    let mut from: Vec<(Id, f64)> = Vec::new();
    for (_, k) in &s.parts {
        // A changed voice comes after what it was made from.
        let t = s.takes[..=(*k).min(s.takes.len() - 1)].iter().rev().find(|t| !made(t)).ok_or("The recording of it is missing")?;
        if !from.contains(&(t.media, t.offset)) {
            from.push((t.media, t.offset));
        }
    }
    if from.len() == 1 { Ok(from[0]) } else { Err(format!("{} is put together from several takes: use Make It One Sound first", s.name)) }
}

/// A folder for a while.
struct Room(PathBuf);

impl Room {
    fn new() -> Result<Room, String> {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("halos-work-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| format!("can't make {}: {e}", dir.display()))?;
        Ok(Room(dir))
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One file to give another voice: only the parts of it that are heard.
struct Changing {
    media: Id,
    /// The track it is on: everybody there counts as one person.
    track: usize,
    side: usize,
    /// Seconds of the file.
    parts: Vec<(f64, f64)>,
    to: PathBuf,
}

/// `run` is what does the job, with the model.
fn change_voice(doc: &SoundEdit, files: &Media, ids: &[Id], (voice, up, same_pitch): (usize, f32, bool), work: &Work, run: &dyn Fn(&halos_voice::Job, halos_encore::Progress) -> Result<(), String>) -> Result<Apply, String> {
    use std::io::{Read, Write};
    let name = format!("As {}", halos_voice::voices::VOICES.get(voice).ok_or("There is no such voice")?.name);
    let mut list: Vec<Changing> = Vec::new();
    let mut use_of: Vec<(Id, usize, f64)> = Vec::new();
    for id in ids {
        let s = sound(doc, *id)?;
        let track = doc.find(*id).ok_or(GONE)?.0;
        let (media, offset) = recording(files, s)?;
        let end = file_of(files, media)?.secs();
        // A bit more than is heard, so it can still be made longer. One that starts again and
        // again needs a file that ends where its own does.
        let to = if s.repeat { end } else { offset + s.len * s.rate() + 1.0 };
        let heard = ((offset - 1.0).max(0.0), to.min(end));
        if heard.1 - heard.0 < 0.05 {
            continue;
        }
        let side = if s.sides == 1 || s.sides == 2 { s.sides } else { 0 };
        let k = list.iter().position(|c| (c.media, c.track, c.side) == (media, track, side)).unwrap_or_else(|| {
            list.push(Changing { media, track, side, parts: Vec::new(), to: PathBuf::new() });
            list.len() - 1
        });
        list[k].parts.push(heard);
        use_of.push((*id, k, offset));
    }
    if list.is_empty() {
        return Err("There is nothing to hear in it".into());
    }
    for c in &mut list {
        c.parts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut one: Vec<(f64, f64)> = Vec::new();
        for p in std::mem::take(&mut c.parts) {
            match one.last_mut().filter(|l| p.0 <= l.1 + 1.0) {
                Some(l) => l.1 = l.1.max(p.1),
                None => one.push(p),
            }
        }
        c.parts = one;
    }
    // The same again is there already. How high somebody is moved depends on all of it.
    let all: Vec<String> = list.iter().map(|c| format!("{:?} {} {} {:?}", files.get(&c.media), c.track, c.side, c.parts)).collect();
    let dir = synth::folder().join(VOICES);
    std::fs::create_dir_all(&dir).map_err(|e| format!("can't make {}: {e}", dir.display()))?;
    for (k, c) in list.iter_mut().enumerate() {
        let of = files.get(&c.media).and_then(|p| Path::new(p).file_stem()).map_or("Voice".into(), |n| n.to_string_lossy().into_owned());
        let key = crate::pcm::hash(&[format!("{all:?} {k} {name} {up} {same_pitch}").as_bytes()]);
        c.to = dir.join(format!("{} {name} {}.wav", save::file_name(&of), &key[..6]));
    }
    if !list.iter().all(|c| c.to.is_file()) {
        let room = Room::new()?;
        let disk = |e: std::io::Error| format!("the disk is full? {e}");
        let mut job = halos_voice::Job { pieces: Vec::new(), voice, pitch: up, same_pitch };
        let total: f64 = list.iter().flat_map(|c| &c.parts).map(|p| p.1 - p.0).sum();
        let mut read = 0.0;
        let mut buf = vec![[0.0; 2]; RATE as usize];
        let at = |t: f64| (t * RATE as f64).round() as i64;
        for c in &list {
            let p = file_of(files, c.media)?;
            for (a, b) in &c.parts {
                let n = job.pieces.len();
                let piece = halos_voice::Piece { who: c.track, from: room.0.join(format!("{n}.in")), to: room.0.join(format!("{n}.out")) };
                let mut f = std::io::BufWriter::new(std::fs::File::create(&piece.from).map_err(disk)?);
                let (mut i, end) = (at(*a), at(*b));
                while i < end {
                    let k = ((end - i) as usize).min(buf.len());
                    p.read(i, &mut buf[..k]);
                    for s in &buf[..k] {
                        let v = match c.side {
                            1 => s[0],
                            2 => s[1],
                            _ => (s[0] + s[1]) / 2.0,
                        };
                        f.write_all(&v.to_le_bytes()).map_err(disk)?;
                    }
                    i += k as i64;
                    read += k as f64 / RATE as f64;
                    work.at(read / total * 0.04)?;
                }
                f.flush().map_err(disk)?;
                job.pieces.push(piece);
            }
        }
        run(&job, &|v| work.at(0.04 + v * 0.92))?;
        // Every file keeps the times of its recording, silent where nothing of it is heard:
        // trims, words and repairs fit as they are.
        let mut done = job.pieces.iter();
        for c in &list {
            let tmp = c.to.with_extension("part");
            let mut go = || -> std::io::Result<()> {
                let mut w = wav::Wav::create(&tmp, RATE, 1, wav::Bits::I24)?;
                let none = vec![0.0f32; RATE as usize];
                for ((a, b), piece) in c.parts.iter().zip(&mut done) {
                    while (w.frames as i64) < at(*a) {
                        let k = (at(*a) - w.frames as i64).min(none.len() as i64) as usize;
                        w.write(&none[..k])?;
                    }
                    let mut f = std::io::BufReader::new(std::fs::File::open(&piece.to)?);
                    let (mut left, mut raw, mut x) = ((at(*b) - at(*a)) as usize, vec![0u8; 1 << 16], Vec::new());
                    while left > 0 {
                        let k = left.min(raw.len() / 4);
                        f.read_exact(&mut raw[..k * 4])?;
                        x.clear();
                        x.extend(raw[..k * 4].chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])));
                        w.write(&x)?;
                        left -= k;
                    }
                }
                w.finish().map(drop)
            };
            if let Err(e) = go().and_then(|()| std::fs::rename(&tmp, &c.to)) {
                let _ = std::fs::remove_file(&tmp);
                return Err(disk(e));
            }
        }
    }
    work.at(1.0)?;
    let to: Vec<PathBuf> = list.into_iter().map(|c| c.to).collect();
    Ok(Box::new(move |doc, add| {
        let media: Vec<Id> = to.iter().map(|p| add(p, &p.file_stem().unwrap_or_default().to_string_lossy())).collect();
        let mut n = 0;
        for (id, k, was) in &use_of {
            let Some(s) = doc.sound_mut(*id) else { continue };
            // It may have been trimmed in the meantime: the times of both files are the same.
            let now = if s.takes.is_empty() { s.offset } else { s.takes.get(s.part_at(0.0)).map_or(*was, |t| t.offset) };
            // The same voice once more takes the place of what it was before.
            match s.takes.iter().position(|t| t.name == name) {
                Some(i) => {
                    (s.takes[i].media, s.takes[i].offset) = (media[*k], now);
                    s.use_take(i);
                }
                None => drop(doc.add_take(*id, Some(&name), media[*k], now)),
            }
            n += 1;
        }
        if n == 0 {
            return Err(GONE.into());
        }
        Ok(format!("{name}. The recording is kept as a take"))
    }))
}

/// A name in `dir` that isn't taken.
fn free_name(dir: &Path, name: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{name}.{ext}"));
    if !first.exists() {
        return first;
    }
    (2..).map(|n| dir.join(format!("{name} {n}.{ext}"))).find(|p| !p.exists()).unwrap_or(first)
}

/// Where a sound made here goes: a folder of its own among the user's music.
fn shelf_file(shelf: &str, name: &str) -> Result<PathBuf, String> {
    let dir = synth::folder().join(shelf);
    std::fs::create_dir_all(&dir).map_err(|e| format!("can't make {}: {e}", dir.display()))?;
    Ok(free_name(&dir, &save::file_name(name), "wav"))
}

/// The files on the voice tracks, for what learns from them.
pub fn voice_files(doc: &SoundEdit, files: &Media) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in doc.tracks.iter().filter(|t| t.kind == Kind::Voice).flat_map(|t| &t.sounds) {
        if let Some(f) = files.get(&s.media)
            && !out.contains(f)
        {
            out.push(f.clone());
        }
    }
    out.truncate(8);
    out
}

/// The voice nearest to that in these recordings, and what was learned from them.
pub fn my_voice(files: &[String]) -> Result<(Speaker, Learned), String> {
    let p: Vec<_> = files.iter().filter_map(|f| store().media_now(f).ok()).collect();
    let me = speech::learn(&p).ok_or("There is too little talking in it to learn from")?;
    Ok((speech::like(&me).ok_or("This computer has no voices")?, me))
}

/// Saves a sound as it is now, to use in other projects: its file, and its name.
pub fn keep_mine(doc: &SoundEdit, files: &Media, id: Id, work: &Work) -> Result<(PathBuf, String), String> {
    let s = Sound { start: 0.0, ..sound(doc, id)?.clone() };
    let name = s.name.clone();
    let mut d = SoundEdit { master: Master { volume: 0.0, effects: Vec::new() }, ..Default::default() };
    let i = d.add_track("One", Kind::Effects);
    d.tracks[i].sounds.push(s);
    let path = shelf_file("My Sounds", &name)?;
    save::save(&d, files, &path, &save::Save::default(), work)?;
    Ok((path, name))
}

/// A file as media of the project; the one it already has if there is one.
pub fn add_file(media: &mut Vec<MediaItem>, path: &Path, name: &str, kind: MediaKind, folder: &str) -> Id {
    let key = path.to_string_lossy();
    if let Some(m) = media.iter().find(|m| m.path == key) {
        return m.id;
    }
    let mut m = MediaItem::new(name, key, kind, folder.to_string());
    m.has_audio = true;
    m.duration_secs = Some(10.0);
    let id = m.id;
    media.push(m);
    id
}

// The video edit

/// Reads every sound of the video edit, so nothing waits for it later.
pub fn read_video(seq: &Sequence, media: &[MediaItem], work: &Work) -> Result<(), String> {
    let on = |m: &MediaItem| seq.tracks.iter().filter(|t| t.kind == TrackKind::Audio).flat_map(|t| &t.clips).any(|c| matches!(c.source, halos_core::ClipSource::Media(id) if id == m.id));
    let used: Vec<&MediaItem> = media.iter().filter(|m| on(m)).collect();
    for (k, m) in used.iter().enumerate() {
        let _ = store().media_now(&m.path);
        work.at((k + 1) as f64 / used.len() as f64)?;
    }
    Ok(())
}

/// The finished mix as a file for the video edit, and how long it is.
pub fn finished(doc: &SoundEdit, files: &Media, name: &str, work: &Work) -> Result<(PathBuf, f64), String> {
    let r = save::save(doc, files, &shelf_file("Finished", name)?, &save::Save::default(), work)?;
    Ok((r[0].path.clone(), r[0].secs))
}

/// The sound of the video edit as tracks here (replacing what came from it before).
/// Returns how many sounds.
pub fn from_video(doc: &mut SoundEdit, seq: &Sequence, media: &[MediaItem]) -> usize {
    let mut n = 0;
    let old: Vec<String> = doc.taken.iter().filter_map(|id| seq.tracks.iter().find(|t| t.id == *id)).map(|t| format!("{} (video)", t.name)).collect();
    doc.tracks.retain(|t| !old.contains(&t.name));
    doc.taken.clear();
    let solo = seq.tracks.iter().any(|t| t.kind == TrackKind::Audio && t.enabled && t.solo);
    for t in seq.tracks.iter().filter(|t| t.kind == TrackKind::Audio && t.enabled && (!solo || t.solo) && !t.clips.is_empty()) {
        let mut one = seq.clone();
        one.tracks.retain(|x| x.id == t.id);
        let parts = crate::plan::audio_parts(&one, media, 0, seq.duration().max(1));
        if parts.is_empty() {
            continue;
        }
        let i = doc.add_track(&format!("{} (video)", t.name), Kind::Voice);
        doc.taken.push(t.id);
        for p in parts {
            let Some(m) = media.iter().find(|m| m.path == p.path) else { continue };
            let name = m.name.rsplit_once('.').map_or(m.name.as_str(), |n| n.0);
            let mut s = Sound::new(name, m.id, p.start_secs(), p.mix_secs());
            (s.offset, s.speed, s.volume) = (p.source_secs, p.speed, p.volume_db);
            (s.fade_in, s.fade_out) = ((p.fade_in / p.rate()) as f32, (p.fade_out / p.rate()) as f32);
            if !p.gain.is_empty() {
                // Its volume keyframes, with a level part on each side.
                let at = |k: f64| s.start + (k / p.rate()).clamp(0.0, s.len);
                let t = &mut doc.tracks[i];
                for (k, v) in &p.gain {
                    t.set_point(LineOf::Volume, at(*k), *v, 1e-4);
                }
            }
            n += 1;
            doc.tracks[i].sounds.push(s);
        }
        doc.tracks[i].sort();
        // One kind for the track, by its longest sound.
        if let Some(s) = doc.tracks[i].sounds.iter().max_by(|a, b| a.len.total_cmp(&b.len))
            && let Some(m) = media.iter().find(|m| m.id == s.media)
            && let Ok(p) = store().media_now(&m.path)
        {
            doc.tracks[i].kind = kind_of(&p, &m.name);
        }
    }
    n
}

/// The audio track of the video edit the finished sound goes to.
pub const FINISHED: &str = "Audio Edit";

/// Puts the finished sound (`media`, `secs` long) on the video edit's Audio Edit track, in
/// place of the one from before, and turns off the tracks whose sound came here.
pub fn to_video(seq: &Sequence, doc: &SoundEdit, media: Id, name: &str, secs: f64) -> halos_core::Edit {
    use halos_core::{Clip, ClipSource, Edit, Track};
    let clip = Clip::new(name, ClipSource::Media(media), 0, seq.rate.seconds_to_frames(secs).max(1));
    let mut all = Vec::new();
    match seq.tracks.iter().find(|t| t.kind == TrackKind::Audio && t.name == FINISHED && !t.locked) {
        Some(t) => {
            all.extend(t.clips.iter().map(|c| Edit::RemoveClip { clip: c.id }));
            if !t.enabled {
                all.push(Edit::SetTrack { track: t.id, name: t.name.clone(), locked: false, enabled: true, solo: t.solo });
            }
            all.push(Edit::AddClip { track: t.id, clip });
        }
        None => {
            let mut t = Track::new(TrackKind::Audio, FINISHED);
            t.clips.push(clip);
            all.push(Edit::AddTrack { track: t });
        }
    }
    // What is in the finished sound would be heard twice.
    all.extend(seq.tracks.iter().filter(|t| t.enabled && doc.taken.contains(&t.id)).map(|t| Edit::SetTrack { track: t.id, name: t.name.clone(), locked: t.locked, enabled: false, solo: false }));
    Edit::Batch(all)
}

/// All notes to the nearest one in the key, `pull` percent of the way.
pub fn tune(s: &mut Sound, key: usize, scale: usize, pull: f32) {
    for n in &mut s.notes {
        n.to = n.pitch + (nearest_note(n.pitch, key, scale) - n.pitch) * pull / 100.0;
    }
}

/// The name of an effect that takes one trouble away, for the Repair menu.
pub fn repair(doc: &mut SoundEdit, track: usize, effect: &str) -> Option<usize> {
    let kind = effect_named(effect)?;
    let t = doc.tracks.get_mut(track)?;
    if let Some(k) = t.effects.iter().position(|e| e.kind == kind) {
        t.effects[k].on = true;
        return Some(k);
    }
    // Repairs come before anything that colors the sound.
    let at = t.effects.iter().position(|e| EFFECTS[e.kind].group != "Repair").unwrap_or(t.effects.len());
    t.effects.insert(at, SoundEffect::new(kind));
    Some(at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::tests::rms;
    use crate::pcm::as_file;
    use crate::repair::tests::talking;

    struct Desk {
        doc: SoundEdit,
        files: Media,
    }

    impl Desk {
        fn new(sounds: &[(&str, Kind, &[S], f64)]) -> (Desk, Vec<Id>) {
            let mut d = Desk { doc: SoundEdit::default(), files: Media::new() };
            let ids = sounds
                .iter()
                .map(|(name, kind, x, at)| {
                    let m = Id::new();
                    d.files.insert(m, as_file(x));
                    let i = d.doc.add_track(name, *kind);
                    let s = Sound::new(name, m, *at, x.len() as f64 / RATE as f64);
                    let id = s.id;
                    d.doc.tracks[i].sounds.push(s);
                    id
                })
                .collect();
            (d, ids)
        }

        fn run(&mut self, deed: Deed) -> Result<String, String> {
            let f = deed.work(&self.doc, &self.files, &Work::default())?;
            let files = &mut self.files;
            f(&mut self.doc, &mut |p, _| {
                let id = files.iter().find(|f| f.1 == &p.to_string_lossy()).map_or_else(Id::new, |f| *f.0);
                files.insert(id, p.to_string_lossy().into_owned());
                id
            })
        }

        fn mix(&self) -> Vec<S> {
            let mut out = Vec::new();
            measure::render(&self.doc, &self.files, None, &Work::default(), |x| { out.extend(x); Ok(()) }).unwrap();
            out
        }
    }

    fn quiet(secs: f64) -> Vec<S> {
        vec![[0.0; 2]; (secs * RATE as f64) as usize]
    }

    #[test]
    fn loudness_silence_and_joining() {
        let v = talking();
        let x = [v.clone(), quiet(2.0), v.clone(), quiet(1.5)].concat();
        let (mut d, ids) = Desk::new(&[("Voice", Kind::Voice, &x, 1.0)]);
        d.run(Deed::Normalize { sounds: ids.clone(), to: -1.0 }).unwrap();
        d.doc.master.effects.clear();
        let most = d.mix().iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((db(most) + 1.0).abs() < 0.1, "{}", db(most));
        println!("{}", d.run(Deed::MatchLoudness).unwrap());
        let n = measure::mix(&d.doc, &d.files, None, &Work::default()).unwrap();
        assert!((n.lufs + 14.0).abs() < 0.4 && n.peak < -0.8, "{n:?}");
        println!("{}", d.run(Deed::Finish).unwrap());
        let n = measure::mix(&d.doc, &d.files, None, &Work::default()).unwrap();
        assert!((n.lufs + 14.0).abs() < 0.4 && n.peak < -0.8, "{} {}", n.lufs, n.peak);
        // The two silences go, but for what is left at their sides.
        let was = d.doc.length();
        println!("{}", d.run(Deed::Silence { sounds: ids.clone(), below: -45.0, longer: 1.2, keep: 0.1 }).unwrap());
        let gone = was - d.doc.length();
        assert!((3.0..3.8).contains(&gone), "{gone}");
        assert_eq!(d.doc.tracks[0].sounds.len(), 2);
        let list: Vec<Id> = d.doc.tracks[0].sounds.iter().map(|s| s.id).collect();
        let (before, len) = (d.mix(), d.doc.length());
        d.run(Deed::One { sounds: list }).unwrap();
        assert!(d.doc.tracks[0].sounds.len() == 1 && (d.doc.length() - len).abs() < 1e-6);
        let after = d.mix();
        let off: Vec<S> = before.iter().zip(&after).map(|(a, b)| [a[0] - b[0], a[1] - b[1]]).collect();
        assert!(rms(&off) < 1e-3, "it sounds the same: {}", rms(&off));
        assert!(d.run(Deed::CutPauses { sounds: vec![d.doc.tracks[0].sounds[0].id] }).unwrap().starts_with("Cut at"));
    }

    #[test]
    fn the_best_take_is_found_part_by_part() {
        let v = talking();
        let v = &v[..(4.0 * RATE as f64) as usize];
        let hiss = |x: &[S], g: f32| -> Vec<S> { x.iter().enumerate().map(|(i, s)| { let n = crate::filters::noise(i as u64) * g; [s[0] + n, s[1] + n] }).collect() };
        // Take 1 is clean first and noisy then; take 2 the other way.
        let a = [v.to_vec(), quiet(0.6), hiss(v, 0.05)].concat();
        let b = [hiss(v, 0.05), quiet(0.6), v.to_vec()].concat();
        let (mut d, ids) = Desk::new(&[("Take", Kind::Voice, &a, 0.0)]);
        let m = Id::new();
        d.files.insert(m, as_file(&b));
        d.doc.add_take(ids[0], None, m, 0.0);
        println!("{}", d.run(Deed::BestTake { sound: ids[0] }).unwrap());
        let s = d.doc.sound(ids[0]).unwrap();
        assert_eq!((s.parts[0].1, s.parts[s.parts.len() - 1].1), (0, 1), "{:?}", s.parts);
        assert!(s.parts.iter().any(|p| (p.0 - 0.5).abs() < 0.05));
        println!("{}", d.run(Deed::One { sounds: ids.clone() }).unwrap());
        let s = d.doc.sound(ids[0]).unwrap();
        assert!(s.takes.len() == 3 && s.parts == [(1.0, 2)]);
    }

    #[test]
    fn a_changed_voice_is_a_take_that_fits_the_recording() {
        let v = talking();
        let (mut d, ids) = Desk::new(&[("Interview", Kind::Voice, &v, 2.0)]);
        // Two parts of it are heard, from its middle.
        let s = d.doc.sound_mut(ids[0]).unwrap();
        s.trim_start(3.0);
        s.trim_end(4.0);
        let was = d.mix();
        // A stand-in for the model: the same, half as loud.
        let jobs = std::sync::Mutex::new(Vec::new());
        let half = |job: &halos_voice::Job, at: halos_encore::Progress| {
            for p in &job.pieces {
                let x = std::fs::read(&p.from).unwrap();
                let y: Vec<u8> = x.chunks_exact(4).flat_map(|c| (f32::from_le_bytes(c.try_into().unwrap()) / 2.0).to_le_bytes()).collect();
                std::fs::write(&p.to, y).unwrap();
            }
            jobs.lock().unwrap().push(job.clone());
            at(1.0)
        };
        let go = |d: &mut Desk, voice: usize, up: f32| {
            let f = change_voice(&d.doc, &d.files, &ids, (voice, up, false), &Work::default(), &half).unwrap();
            let files = &mut d.files;
            f(&mut d.doc, &mut |p, _| {
                let id = Id::new();
                files.insert(id, p.to_string_lossy().into_owned());
                id
            })
            .unwrap()
        };
        assert!(go(&mut d, 0, 0.5).starts_with("As Atlas"));
        let now = d.mix();
        assert_eq!(was.len(), now.len());
        // In the same place, to the sample.
        let off: Vec<S> = was.iter().zip(&now).map(|(a, b)| [(a[0] + a[1]) / 4.0 - b[0]; 2]).collect();
        assert!(rms(&now) > 0.005 && rms(&off) < 1e-4, "{} {}", rms(&now), rms(&off));
        let s = d.doc.sound(ids[0]).unwrap();
        assert_eq!((s.takes.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), s.parts.as_slice()), (vec!["Take 1", "As Atlas"], &[(1.0, 1)][..]));
        // Another voice is made from the recording, not from the changed one; the same voice
        // again takes its own place, and the same wish again is not worked out twice.
        go(&mut d, 1, 0.5);
        go(&mut d, 1, 2.0);
        go(&mut d, 1, 2.0);
        let s = d.doc.sound(ids[0]).unwrap();
        assert_eq!((s.takes.len(), s.parts.as_slice()), (3, &[(1.0, 2)][..]));
        assert!((rms(&d.mix()) / rms(&now) - 1.0).abs() < 0.01);
        // And back.
        let mut back = s.clone();
        assert_eq!(voice_of(&back), Some(1));
        as_recorded(&mut back);
        assert_eq!((voice_of(&back), back.parts.as_slice()), (None, &[(1.0, 0)][..]));
        let jobs = jobs.lock().unwrap();
        assert_eq!(jobs.len(), 3);
        assert!(jobs.iter().all(|j| !j.pieces[0].from.exists()), "nothing is left behind");
        // Only what is heard of a long recording is worked on.
        assert!(jobs[0].pieces.len() == 1);
        for t in &s.takes[1..] {
            let _ = std::fs::remove_file(&d.files[&t.media]);
        }
    }

    #[test]
    fn recordings_line_up_and_drums_land_on_the_beat() {
        // Said in no rhythm: a rhythm fits in many places.
        let v = speech::speak("The long way home goes past the lake, over two bridges and through the wood. Nobody takes it in winter.", &speech::speakers()[0], 0, 100.0, None, &Work::default()).unwrap().sound;
        let late = [quiet(1.5), v.iter().map(|s| [s[0] * 0.5, s[1] * 0.5]).collect()].concat();
        let (mut d, ids) = Desk::new(&[("One", Kind::Voice, &v, 3.0), ("Two", Kind::Voice, &late, 7.0)]);
        d.run(Deed::LineUp { sounds: ids.clone() }).unwrap();
        let at: Vec<f64> = ids.iter().map(|i| d.doc.sound(*i).unwrap().start).collect();
        assert!((at[1] - (at[0] - 1.5)).abs() < 0.002, "{at:?}");
        // Hits at 100 a minute, a little uneven, onto 104.
        let hits: Vec<f64> = (0..20).map(|k| 0.3 + k as f64 * 0.6 + if k % 3 == 0 { 0.02 } else { 0.0 }).collect();
        let x: Vec<S> = (0..RATE as usize * 13).map(|i| { let t = i as f64 / RATE as f64; let e: f64 = hits.iter().filter(|h| **h <= t).map(|h| (-(t - h) * 40.0).exp()).sum(); [crate::filters::noise(i as u64) * e as f32 * 0.5; 2] }).collect();
        let (mut d, ids) = Desk::new(&[("Drums", Kind::Music, &x, 0.0)]);
        assert_eq!(d.run(Deed::Tempo { sound: ids[0] }).unwrap(), "100 BPM");
        d.doc.tempo = 104.0;
        println!("{}", d.run(Deed::ToBeat { sound: ids[0] }).unwrap());
        d.doc.master.effects.clear();
        let y = d.mix();
        let beat = 60.0 / 104.0;
        // Around every beat it is loud right after and quiet just before.
        let part = |a: f64, b: f64| rms(&y[(a * RATE as f64) as usize..(b * RATE as f64) as usize]);
        let good = (4..16).filter(|k| { let t = *k as f64 * beat; part(t + 0.004, t + 0.03) > 3.0 * part(t - 0.05, t - 0.015) }).count();
        assert!(good >= 11, "{good} of 12");
    }

    #[test]
    fn a_voice_is_written_down_fixed_and_split_by_speaker() {
        let all = speech::speakers();
        let who = |n: &str| all.iter().find(|s| s.name.starts_with(n)).unwrap().clone();
        let mut d = Desk { doc: SoundEdit::default(), files: Media::new() };
        let mut at = 0.0;
        for (n, t) in [("David", "We are going to the old station on Friday, if the weather is good."), ("Zira", "That sounds wonderful, I will bring something to eat."), ("David", "Then I will take the camera with me.")] {
            println!("{}", d.run(Deed::Speak { text: t.into(), who: who(n), mood: 0, speed: 100.0, me: None, at, track: d.doc.tracks.first().map(|t| t.id) }).unwrap());
            at = d.doc.length() + 0.5;
        }
        assert_eq!((d.doc.tracks.len(), d.doc.people.len(), d.doc.words.len()), (1, 2, 3));
        let ids: Vec<Id> = d.doc.tracks[0].sounds.iter().map(|s| s.id).collect();
        d.run(Deed::One { sounds: ids }).unwrap();
        d.doc.words.clear();
        d.doc.people.clear();
        let id = d.doc.tracks[0].sounds[0].id;
        println!("{}", d.run(Deed::Hear { sounds: vec![id], model: None, language: String::new() }).unwrap());
        let text = d.doc.words[0].words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
        println!("{text} {:?}", d.doc.words[0].who);
        assert!(d.doc.people.len() == 2 && d.doc.words[0].who.len() == 3);
        let was = d.doc.length();
        let k = d.doc.words[0].words.iter().position(|w| w.text.to_lowercase().starts_with("friday")).expect("Friday was heard");
        println!("{}", d.run(Deed::FixWord { media: d.doc.words[0].media, word: k, text: "Saturday".into() }).unwrap());
        assert!(d.doc.tracks[0].sounds.len() == 3 && (d.doc.length() - was).abs() < 0.6);
        let said: Vec<String> = d.doc.heard_words().iter().filter(|h| !h.cut).map(|h| d.doc.words[h.list].words[h.word].text.clone()).collect();
        assert!(said.contains(&"Saturday".to_string()) && !said.iter().any(|s| s.starts_with("Friday")), "{said:?}");
        let id = d.doc.tracks[0].sounds[2].id;
        println!("{}", d.run(Deed::Split { sound: id, way: 2, people: 2 }).unwrap());
        assert_eq!(d.doc.tracks.len(), 3);
    }

    #[test]
    fn files_go_through_the_same_steps() {
        let v = talking();
        let x = [quiet(0.2), v.iter().enumerate().map(|(i, s)| { let n = crate::filters::noise(i as u64) * 0.004; [s[0] * 0.2 + n, s[1] * 0.2 + n] }).collect(), quiet(2.0)].concat();
        let file = PathBuf::from(as_file(&x));
        let out = halos_scratch::dir().join(format!("halos-batch-{}", std::process::id()));
        std::fs::create_dir_all(&out).unwrap();
        let w = Work::default();
        let s = batch(&file, &[0, 1, 2, 3, 4, 5], 1, &save::Save { format: 1, ..Default::default() }, &out, &w).unwrap();
        println!("{s:?}");
        assert!(s.path.extension().unwrap() == "flac" && (s.lufs + 16.0).abs() < 0.5 && s.secs < x.len() as f64 / RATE as f64 - 1.0);
        let again = batch(&file, &[3], 0, &save::Save::default(), &out, &w).unwrap();
        assert!(again.path != s.path && again.path.exists());
        std::fs::remove_dir_all(&out).unwrap();
    }

    #[test]
    fn a_voice_learns_its_noise_and_follows_another() {
        let v = talking();
        let x: Vec<S> = [quiet(1.0), v.clone(), quiet(1.0)].concat().iter().enumerate().map(|(i, s)| { let n = crate::filters::noise(i as u64) * 0.01; [s[0] + n, s[1] + n] }).collect();
        let (mut d, _) = Desk::new(&[("Voice", Kind::Voice, &x, 0.0)]);
        let t = d.doc.tracks[0].id;
        println!("{}", d.run(Deed::LearnNoise { track: t, part: None }).unwrap());
        assert!(d.doc.tracks[0].noise_print.is_some_and(|p| p.2 < 1.1 || p.1 > v.len() as f64 / RATE as f64 + 0.9));
        d.run(Deed::LearnNoise { track: t, part: Some((0.2, 0.9)) }).unwrap();
        assert_eq!(d.doc.tracks[0].noise_print.map(|p| ((p.1 * 10.0).round(), (p.2 * 10.0).round())), Some((2.0, 9.0)));
        let all = speech::speakers();
        let other = speech::speak("This is somebody else who talks for a while about nothing at all.", &all[1], 0, 100.0, None, &Work::default()).unwrap();
        let like = Id::new();
        d.files.insert(like, as_file(&other.sound));
        println!("{}", d.run(Deed::MatchVoice { track: t, like }).unwrap());
        assert!(d.doc.tracks[0].effects[0].like == Some(like));
        assert!(d.doc.media().contains(&like));
    }
}
