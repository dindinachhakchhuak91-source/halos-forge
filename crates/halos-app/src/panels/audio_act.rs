//! What the menus, keys and drops of the Audio Edit page do. Quick changes happen here at
//! once; what takes a while is a [`Deed`] in the background; what needs a file window or
//! more of the project than its sound is an [`Ask`], done after drawing in [`answer`].

use std::path::PathBuf;

use egui::{Align2, Color32, CornerRadius, FontId, Rect, Stroke, StrokeKind, pos2, vec2};
use halos_audio::deeds::{self, Deed};
use halos_audio::pcm::store;
use halos_audio::{save, spectrum, synth};
use halos_core::sound::*;
use halos_core::sound_fx::EFFECTS;
#[cfg(test)]
use halos_core::sound_fx::effect_named;
use halos_core::{Id, sound_text, subtitles};

use super::audio::{Page, Side, Tool};
use super::audio_desk::{Ask, with};
use super::audio_panels::Panel;
use super::audio_side as side;
use super::audio_windows::Window;
use crate::app::Editor;
use crate::keymap::Action;
use crate::theme;

/// What is picked in the pitches of a sound, before it is healed or taken out.
#[derive(Debug, Clone)]
pub struct Area {
    pub sound: Id,
    pub shapes: Vec<Mend>,
}

/// Dragged out of the library.
#[derive(Debug, Clone, PartialEq)]
pub enum Lib {
    Item(usize),
    File(PathBuf),
    /// Something copied before, the newest first.
    Clip(usize),
}

// ---------------------------------------------------------------------------------
// Lines and controls

/// An effect's control: name, lowest, highest, start, unit.
pub fn control(e: &SoundEffect, c: usize) -> Option<(String, f32, f32, f32, &'static str)> {
    if let Some(p) = &e.plugin {
        return p.controls.get(c).map(|c| (c.1.clone(), c.2, c.3, c.4, ""));
    }
    e.info().controls.get(c).map(|c| (c.0.to_string(), c.1, c.2, c.3, c.4))
}

pub fn control_name(e: &SoundEffect, c: usize) -> String {
    match control(e, c) {
        // An equalizer's gains go by the name of their band.
        Some((name, .., unit)) if name.is_empty() => format!("{}{}", control(e, c.saturating_sub(1)).map_or(String::new(), |c| c.0), if unit == " dB" { " Gain" } else { "" }),
        Some((name, .., " Hz")) if e.kind == halos_core::sound_fx::EQ => format!("{name} Place"),
        Some((name, ..)) => name,
        None => format!("Control {}", c + 1),
    }
}

type Way = Box<dyn Fn(f32) -> f32>;

/// Where a line's values are on a track, from 0 (bottom) to 1; back again; and what it is
/// where there is no line.
pub fn line_place(t: &SoundTrack, of: LineOf) -> (Way, Way, f32) {
    let span = |lo: f32, hi: f32, rest: f32| -> (Way, Way, f32) { (Box::new(move |v| ((v - lo) / (hi - lo)).clamp(0.0, 1.0)), Box::new(move |u| lo + u * (hi - lo)), rest) };
    match of {
        LineOf::Volume => (Box::new(side::fader_at), Box::new(side::fader_db), 0.0),
        LineOf::Pan => span(-100.0, 100.0, 0.0),
        // Heard is up, silent is down.
        LineOf::Mute => (Box::new(|v| if v >= 0.5 { 0.0 } else { 1.0 }), Box::new(|u| (u < 0.5) as u8 as f32), 0.0),
        LineOf::Send(b) => span(0.0, 100.0, t.send(b)),
        LineOf::Clarity => span(0.0, 100.0, t.voice.clarity),
        LineOf::Effect(id, c) => match t.effect(id).and_then(|e| Some((control(e, c)?, *e.values.get(c)?))) {
            Some(((_, lo, hi, _, " Hz"), v)) if lo > 0.0 => (Box::new(move |v| ((v / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0)), Box::new(move |u| lo * (hi / lo).powf(u)), v),
            Some(((_, lo, hi, ..), v)) => span(lo, hi, v),
            None => span(0.0, 1.0, 0.0),
        },
    }
}

pub fn line_value(doc: &SoundEdit, track: usize, of: LineOf, v: f32) -> String {
    match of {
        LineOf::Volume => format!("Volume {}", side::db(v)),
        LineOf::Pan => side::side_name(v),
        LineOf::Mute => if v >= 0.5 { "Silent" } else { "Heard" }.into(),
        LineOf::Send(_) | LineOf::Clarity => format!("{} {v:.0}%", super::audio::line_name(doc, track, of)),
        LineOf::Effect(id, c) => {
            let k = doc.tracks.get(track).and_then(|t| control(t.effect(id)?, c));
            k.map_or(String::new(), |(_, lo, hi, _, unit)| format!("{} {v:.*}{unit}", super::audio::line_name(doc, track, of), if hi - lo < 60.0 { 1 } else { 0 }))
        }
    }
}

// ---------------------------------------------------------------------------------
// What is done

const PICK: &str = "Pick a sound first";

impl Page {
    /// The picked sounds, or else all on the track in use.
    pub fn work_on(&self) -> Vec<Id> {
        if !self.sounds.is_empty() {
            return self.sounds.clone();
        }
        self.doc.tracks.get(self.track).map_or(Vec::new(), |t| t.sounds.iter().map(|s| s.id).collect())
    }

    /// The picked sound, or else the one under the playhead (or the first) on the track.
    pub fn one_to_work_on(&self) -> Option<Id> {
        self.one().or_else(|| {
            let t = self.doc.tracks.get(self.track)?;
            t.sounds.iter().find(|s| s.holds(self.playhead)).or(t.sounds.first()).map(|s| s.id)
        })
    }

    /// Changes every picked sound that isn't locked.
    pub fn each(&mut self, none: &str, mut f: impl FnMut(&mut Sound)) {
        if self.sounds.is_empty() {
            return self.said = none.into();
        }
        let mut n = 0;
        for id in &self.sounds {
            let Some((t, k)) = self.doc.find(*id) else { continue };
            if !self.doc.tracks[t].locked && !self.doc.tracks[t].sounds[k].locked {
                f(&mut self.doc.tracks[t].sounds[k]);
                n += 1;
            }
        }
        if n == 0 {
            self.said = "It is locked".into();
        }
    }

    /// A marker or chapter at the playhead, or a region over the picked part.
    pub fn mark(&mut self, kind: MarkKind) {
        let (at, len) = match (kind, self.range) {
            (MarkKind::Region, Some((a, b))) => (a, b - a),
            (MarkKind::Region, None) => (self.playhead, 5.0),
            _ => (self.playhead, 0.0),
        };
        self.doc.add_mark(kind, at, len, None);
        self.marks = true;
        self.said = format!("{} added at {}", ["Marker", "Chapter", "Region"][kind as usize], self.time(at));
    }

    /// A shortcut or a menu item of the app.
    pub fn key(&mut self, a: Action) {
        match a {
            Action::ImportMedia => self.asks.push(Ask::Import { at: self.playhead, track: None }),
            Action::Undo => self.undo(),
            Action::Redo => self.redo(),
            Action::CopyClips => self.copy(false),
            Action::CutClips => self.copy(true),
            Action::PasteClips => self.paste(None),
            Action::DuplicateClips => self.duplicate(),
            Action::CutAtPlayhead => self.cut_here(),
            Action::Delete => self.delete(self.ripple),
            Action::RippleDelete => self.delete(true),
            Action::SelectAll => {
                if self.tool == Tool::Range {
                    (self.range, self.span) = (Some((0.0, self.length())).filter(|r| r.1 > 0.0), Vec::new());
                } else {
                    self.sounds = self.doc.tracks.iter().flat_map(|t| &t.sounds).map(|s| s.id).collect();
                }
            }
            Action::Deselect => {
                // One thing at a time: the window, the effect, the part, then the sounds.
                if self.window.take().is_some() || self.effect.take().is_some() || self.area.take().is_some() || self.range.take().is_some() {
                    return;
                }
                self.sounds.clear();
                self.tool = Tool::Select;
            }
            Action::PlayPause => self.toggle_play(),
            Action::StepBack => self.go(self.playhead - 1.0 / self.fps),
            Action::StepForward => self.go(self.playhead + 1.0 / self.fps),
            Action::StepBack10 => self.go(self.playhead - 1.0),
            Action::StepForward10 => self.go(self.playhead + 1.0),
            Action::GoToStart => self.go(0.0),
            Action::GoToEnd => self.go(self.length()),
            Action::SelectionTool => self.tool = Tool::Select,
            Action::RazorTool => self.tool = Tool::Cut,
            Action::EraserTool => self.tool = Tool::Erase,
            Action::ToggleSnapping => {
                self.snap = !self.snap;
                self.said = if self.snap { "Snapping is on" } else { "Snapping is off" }.into();
            }
            Action::ZoomIn => self.zoom_by(1.5),
            Action::ZoomOut => self.zoom_by(1.0 / 1.5),
            Action::ZoomToFit => self.zoom = 1.0,
            _ => {}
        }
    }

    fn cut_here(&mut self) {
        let t = self.playhead;
        // The picked ones, or everything on the track in use.
        let ids = if self.sounds.is_empty() { self.doc.tracks.get(self.track).map_or(Vec::new(), |t| t.sounds.iter().map(|s| s.id).collect()) } else { self.sounds.clone() };
        let new: Vec<Id> = ids.iter().filter_map(|id| self.doc.cut(*id, t)).collect();
        if new.is_empty() {
            self.said = "There is no sound to cut at the playhead".into();
        } else {
            self.sounds = new;
        }
    }

    fn copy(&mut self, cut: bool) {
        if let Some((a, b)) = self.range {
            return self.part(if cut { "Cut" } else if a < b { "Copy" } else { return });
        }
        let mut list: Vec<(usize, Sound)> = self.sounds.iter().filter_map(|id| self.doc.find(*id)).map(|(t, k)| (t, self.doc.tracks[t].sounds[k].clone())).collect();
        if list.is_empty() {
            return self.said = PICK.into();
        }
        let from = list.iter().map(|c| c.1.start).fold(f64::INFINITY, f64::min);
        for (_, s) in &mut list {
            s.start -= from;
            s.locked = false;
        }
        self.copied = list;
        self.keep_copied();
        if cut {
            self.delete(self.ripple);
        }
    }

    /// What was copied stays in the library's Clipboard for a while.
    fn keep_copied(&mut self) {
        let clips = &mut self.engine.clips;
        if !self.copied.is_empty() && clips.first() != Some(&self.copied) {
            clips.insert(0, self.copied.clone());
            clips.truncate(30);
        }
    }

    /// Puts what was copied at the playhead: on the tracks it came from, or, from one
    /// track, on the one in use. What is in the way moves over.
    pub fn paste(&mut self, onto: Option<usize>) {
        if self.copied.is_empty() {
            return self.said = "Copy a sound first".into();
        }
        let at = self.playhead;
        let one = self.copied.iter().all(|c| c.0 == self.copied[0].0);
        let track = onto.or(one.then_some(self.track));
        let len = self.copied.iter().map(|c| c.1.end()).fold(0.0, f64::max);
        let to = |i: usize| track.unwrap_or(i).min(self.doc.tracks.len().saturating_sub(1));
        let room = self.copied.iter().any(|(i, _)| self.doc.tracks.get(to(*i)).is_some_and(|t| t.sounds.iter().any(|s| s.start < at + len - 1e-6 && s.end() > at + 1e-6)));
        let new = self.doc.paste(&self.copied, at, track, room);
        if new.is_empty() {
            return self.said = "This track can't take it".into();
        }
        if let Some((t, _)) = self.doc.find(new[0]) {
            self.track = t;
        }
        (self.sounds, self.playhead) = (new, at + len);
    }

    fn duplicate(&mut self) {
        let was = (std::mem::take(&mut self.copied), self.playhead);
        if let Some((a, b)) = self.range {
            self.copied = self.doc.copy_range(&self.span, a, b);
            self.playhead = b;
        } else {
            // Not something the user copied: it stays out of the library's Clipboard.
            let clips = self.engine.clips.clone();
            self.copy(false);
            self.engine.clips = clips;
            self.playhead = self.sounds.iter().filter_map(|id| self.doc.sound(*id)).map(Sound::end).fold(0.0, f64::max);
        }
        if !self.copied.is_empty() {
            let one = self.copied.iter().all(|c| c.0 == self.copied[0].0).then(|| self.copied[0].0);
            self.paste(one);
        }
        (self.copied, self.playhead) = was;
    }

    pub fn delete(&mut self, close: bool) {
        if let Some((a, b)) = self.range {
            let span = self.span.clone();
            if !self.doc.remove_range(&span, a, b, close) {
                self.said = "There is nothing in it".into();
            }
            self.range = None;
        } else if self.sounds.is_empty() {
            self.said = PICK.into();
        } else if self.doc.delete(&self.sounds.clone(), close) == 0 {
            self.said = "It is locked".into();
        }
    }

    /// Something done with the picked part.
    pub fn part(&mut self, what: &str) {
        let Some((a, b)) = self.range else { return self.said = "Pick a part first: drag with the Range tool".into() };
        let span = self.span.clone();
        let all = span.is_empty() || (0..self.doc.tracks.len()).all(|i| span.contains(&i) || self.doc.tracks[i].sounds.is_empty());
        let mut any = true;
        match what {
            "Copy" | "Cut" => {
                self.copied = self.doc.copy_range(&span, a, b);
                any = !self.copied.is_empty();
                self.keep_copied();
                if what == "Cut" {
                    any = self.doc.remove_range(if all { &[] } else { &span }, a, b, true);
                    (self.range, self.playhead) = (None, a);
                }
            }
            "Keep Only" => {
                if all {
                    // The rest of the edit goes, and it moves to the start.
                    any = self.doc.keep_range(&[], a, b);
                    (self.playhead, self.from) = (0.0, 0.0);
                } else {
                    // Other tracks stay in time with it.
                    any = self.doc.keep_part(&span, a, b);
                }
                self.range = None;
            }
            "Silence" => any = self.doc.remove_range(&span, a, b, false),
            "Normalize" => {
                // Only what is inside: its ends are cut free.
                let inside = self.doc.cut_free(&span, a, b);
                any = !inside.is_empty();
                if any {
                    self.deed(Deed::Normalize { sounds: inside, to: -1.0 });
                }
            }
            "Learn Noise" => {
                let i = span.first().copied().unwrap_or(self.track);
                let track = self.doc.tracks[i].id;
                self.deed(Deed::LearnNoise { track, part: Some((a, b)) });
            }
            "Save" => {
                self.forms.what = 2;
                self.window = Some(Window::Save);
            }
            _ => {}
        }
        if !any {
            self.said = "There is no sound in that part".into();
        }
    }

    /// Something done with what is picked in the pitches.
    pub fn mend(&mut self, what: &str) {
        let Some(area) = self.area.take().filter(|a| !a.shapes.is_empty()) else { return self.said = "Pick a noise in the pitches first".into() };
        let kind = match what { "Take Out" => MendKind::Only, "Quieter" => MendKind::Quieter, _ => MendKind::Heal };
        match self.doc.mend(area.sound, area.shapes, kind) {
            Ok(Some(t)) => self.said = format!("On its own track now: {}", self.doc.tracks[t].name),
            Ok(None) => {}
            Err(e) => return self.said = e.into(),
        }
        self.step = match what { "Heal" => "Healed a noise", "Quieter" => "Turned a noise down", _ => "Took a noise out" }.into();
    }

    /// Picks the clicked noise and every one like it in the sound.
    pub fn pick_alike(&mut self, c: &Sound, t: f64, hz: f32) {
        let Ok(p) = self.pcm(c.media) else { return };
        let (id, a, b) = (c.id, c.offset, c.offset + c.len * c.rate());
        self.start("Same Sound", true, move |_| {
            let found = spectrum::alike(&p, t, hz, a, b);
            Ok(Box::new(move |page| {
                if found.is_empty() {
                    return Ok("Nothing stands out there".into());
                }
                let n = found.len();
                let shapes = found.into_iter().map(|(a, b, lo, hi)| Mend::area(a, b, lo, hi)).collect();
                page.area = Some(Area { sound: id, shapes });
                Ok(if n == 1 { "Only this one".into() } else { format!("{n} like it") })
            }))
        });
    }

    /// Adds something from the library.
    pub fn add_lib(&mut self, l: &Lib, at: f64, track: Option<Id>) {
        self.deed(match l {
            Lib::Clip(i) => {
                let Some(c) = self.engine.clips.get(*i) else { return };
                self.copied = c.clone();
                self.playhead = at;
                return self.paste(track.and_then(|t| self.doc.track_index(t)));
            }
            Lib::Item(i) => Deed::Make { item: *i, wish: synth::Wish::default(), at, track },
            Lib::File(p) => Deed::Import { files: vec![p.clone()], at, track },
        });
    }

    /// Turns on an effect that repairs the track in use, and opens it.
    fn repair(&mut self, effect: &str) {
        let i = self.track;
        if let Some(k) = deeds::repair(&mut self.doc, i, effect) {
            self.effect = Some((Rack::Track(i), k));
            (self.card, self.side) = (true, Side::Track);
            self.said = format!("{effect} is on {} now", self.doc.tracks[i].name);
        }
    }

    pub fn add_group(&mut self) {
        let i = self.doc.add_group(self.track);
        self.pick(i, None);
    }

    /// Does what a menu item says.
    pub fn act(&mut self, name: &str) {
        let panel = match name {
            "Edit as Text" | "Remove Ums and Pauses" => Some(Panel::Text),
            "Takes" => Some(Panel::Takes),
            "Correct Pitch" => Some(Panel::Pitch),
            "Markers" => Some(Panel::Markers),
            "Find Problems" | "Match Loudness" => Some(Panel::Measure),
            "Music and Sound Effects" => Some(Panel::Library),
            "Tone or Noise" => {
                self.desk.shelf = super::audio_panels::TONES;
                Some(Panel::Library)
            }
            "History" => Some(Panel::History),
            _ => None,
        };
        if let Some(p) = panel {
            if name == "Match Loudness" {
                self.desk.numbers = true;
                if self.doc.tracks.iter().any(|t| !t.sounds.is_empty()) {
                    self.deed(Deed::MatchLoudness);
                }
            } else if name == "Find Problems" {
                self.desk.numbers = false;
            }
            return self.open_panel(p);
        }
        let window = match name {
            "Mix" | "Every Track on Its Own" => {
                self.forms.what = (name != "Mix") as usize;
                Some(Window::Save)
            }
            "Many Files at Once" => Some(Window::Batch),
            "Text to Voice" => Some(Window::Speech),
            "Voice from Music" | "Drums, Bass, Voice, Rest" | "One Track per Speaker" => {
                self.forms.parts = match name {
                    "Voice from Music" => 0,
                    "One Track per Speaker" => 2,
                    _ => 1,
                };
                Some(Window::Split)
            }
            "Recording" => Some(Window::Record),
            "Script" => Some(Window::Script),
            "Plug-ins" => Some(Window::Plugins),
            _ => None,
        };
        if window.is_some() {
            return self.window = window;
        }
        match name {
            "Import Sound" => return self.asks.push(Ask::Import { at: self.playhead, track: None }),
            "Sound of the Video Edit" => return self.asks.push(Ask::FromVideo),
            "Paste" => return self.paste(None),
            _ => {}
        }
        // The rest is about sounds that are there.
        if self.doc.tracks.iter().all(|t| t.sounds.is_empty()) {
            return self.said = "Add a sound first".into();
        }
        let (all, one) = (self.work_on(), self.one_to_work_on());
        let Some(one) = one else { return self.said = PICK.into() };
        match name {
            "Fix My Voice" => {
                self.open_voice();
                if self.shown() == Side::Voice {
                    self.doc.tracks[self.track].voice.fix();
                    self.voice_changed();
                }
            }
            "Remove Noise" | "Voice Changer" => {
                self.open_voice();
                self.voice_part = Some(if name == "Remove Noise" { 0 } else { 2 });
            }
            "Remove Silence" => {
                self.quiet_from(one);
                self.window = Some(Window::Silence);
            }
            "Pitch and Speed" => {
                self.sounds = vec![one];
                (self.card, self.side) = (true, Side::Sound);
            }
            "Send to Video Edit" => self.asks.push(Ask::ToVideo),
            "Cut at Playhead" => self.cut_here(),
            "Copy" => self.copy(false),
            "Join Sounds" | "Join with the Next" => self.join(),
            "Cut at Every Pause" => self.deed(Deed::CutPauses { sounds: all }),
            "Line Up Recordings" => {
                // The picked ones; or the first sound of every voice.
                let sounds = if self.sounds.len() > 1 { all } else { self.doc.tracks.iter().filter(|t| t.kind == Kind::Voice).filter_map(|t| t.sounds.first()).map(|s| s.id).collect() };
                if sounds.len() < 2 {
                    self.said = "Pick two or more recordings of the same moment (Ctrl+click)".into();
                } else {
                    self.deed(Deed::LineUp { sounds });
                }
            }
            "Find the Beat" => self.deed(Deed::Tempo { sound: one }),
            "To the Beat" => self.deed(Deed::ToBeat { sound: one }),
            "Normalize" => self.deed(Deed::Normalize { sounds: all, to: -1.0 }),
            "Reverse" => {
                self.sounds = all;
                self.each(PICK, |s| s.reverse = !s.reverse);
            }
            "Duck Music Under Voice" => {
                let n = self.doc.duck();
                self.said = match n {
                    0 => "There is no music or other sound to turn down".into(),
                    _ if !self.doc.tracks.iter().any(|t| t.kind == Kind::Voice && !t.sounds.is_empty()) => "It goes down as soon as there is a voice".into(),
                    1 => "One track goes quiet while someone talks. How much is on its card".into(),
                    n => format!("{n} tracks go quiet while someone talks. How much is on their cards"),
                };
            }
            "Remove Hum" | "Remove Echo" | "Remove Clicks" | "Remove Breaths" | "Fix Distortion" => self.repair(name),
            "Soften S Sounds" => self.repair("Soften S"),
            "Keep in My Sounds" => self.keep_mine(one),
            _ => {}
        }
    }

    /// Hears it at once: a voice that is changed is heard with the changes.
    pub fn voice_changed(&mut self) {
        if let Some(t) = self.doc.tracks.get_mut(self.track) {
            t.voice.after = true;
        }
    }

    /// Sets the silence window to what is quiet in this sound.
    pub fn quiet_from(&mut self, id: Id) {
        if let Some(m) = self.doc.sound(id).map(|s| s.media)
            && let Ok(p) = self.pcm(m)
        {
            self.forms.below = halos_audio::measure::quiet_level(&p).clamp(-70.0, -10.0);
        }
    }

    fn join(&mut self) {
        let mut ids = self.sounds.clone();
        if ids.len() < 2 {
            let Some((t, k)) = self.one_to_work_on().and_then(|id| self.doc.find(id)) else { return self.said = PICK.into() };
            let l = &self.doc.tracks[t].sounds;
            let Some(n) = l.get(k + 1) else { return self.said = "There is nothing after it to join".into() };
            ids = vec![l[k].id, n.id];
        }
        // Cut ones just grow together; others become one new file.
        if ids.len() == 2 {
            ids.sort_by(|a, b| self.doc.sound(*a).map_or(0.0, |s| s.start).total_cmp(&self.doc.sound(*b).map_or(0.0, |s| s.start)));
            let next = self.doc.find(ids[0]).and_then(|(t, k)| self.doc.tracks[t].sounds.get(k + 1)).map(|s| s.id);
            if next == Some(ids[1]) && self.doc.join(ids[0]).is_ok() {
                self.sounds = vec![ids[0]];
                self.said = "Joined".into();
                return;
            }
        }
        self.deed(Deed::One { sounds: ids });
    }

    /// Saves a sound as it is now, to use in other projects.
    fn keep_mine(&mut self, id: Id) {
        let (doc, files) = (self.doc.clone(), self.files());
        self.start("Keep in My Sounds", false, move |w| {
            let (path, name) = deeds::keep_mine(&doc, &files, id, w)?;
            Ok(Box::new(move |p| {
                p.engine.shelf.mine.push(path.to_string_lossy().into_owned());
                p.engine.mine = None;
                p.save_shelf();
                Ok(format!("{name} is in My Sounds"))
            }))
        });
    }

    /// Saves as the window says, to `path`.
    pub fn save_to(&mut self, path: PathBuf) {
        let f = &self.forms;
        let what = match f.what { 1 => save::What::Tracks, 3 => save::What::Chapters, _ => save::What::Mix };
        let s = save::Save { what, range: self.range.filter(|_| f.what == 2), ..self.save_form() };
        let (mut doc, files) = (self.doc.clone(), self.files());
        if let Some(i) = f.only.and_then(|id| doc.track_index(id)) {
            // One track with its effects, without the finishing of the mix.
            doc = doc.alone(i);
        }
        let what = if f.only.is_some() { save::What::Mix } else { what };
        let s = save::Save { what, range: s.range.filter(|_| f.only.is_none()), ..s };
        self.start("Save", false, move |w| {
            let done = save::save(&doc, &files, &path, &s, w)?;
            Ok(Box::new(move |p| {
                p.window = p.window.filter(|w| *w != Window::Save);
                Ok(match &done[..] {
                    [one] => format!("Saved {} ({:.1} LUFS, peak {:.1} dB)", one.path.display(), one.lufs, one.peak),
                    all => format!("Saved {} files in {}", all.len(), all[0].path.parent().map_or(String::new(), |d| d.display().to_string())),
                })
            }))
        });
    }

    /// The format, quality and names set in the window.
    pub fn save_form(&self) -> save::Save {
        let f = &self.forms;
        save::Save {
            format: f.format,
            rate: save::RATES[f.rate].1,
            bits: save::BITS[f.bits].1,
            kbps: save::KBPS[f.kbps].1,
            loudness: f.match_loudness.then_some(halos_core::sound_fx::TARGETS[self.doc.target.min(4)].1),
            title: f.tags[0].trim().into(),
            by: f.tags[1].trim().into(),
            album: f.tags[2].trim().into(),
            cover: f.cover.clone(),
            chapters: f.chapters,
            ..Default::default()
        }
    }

    /// Puts another file in a sound's place.
    fn replace(&mut self, id: Id, path: PathBuf) {
        self.start("Replace", false, move |_| {
            let p = store().media_now(&path.to_string_lossy())?;
            Ok(Box::new(move |page| {
                let name = path.file_stem().map_or("Sound".into(), |n| n.to_string_lossy().into_owned());
                let file = path.file_name().map_or(name.clone(), |n| n.to_string_lossy().into_owned());
                let media = page.add_media(&path, &file);
                if !page.doc.swap_file(id, media, &name, p.secs()) {
                    return Err("The sound isn't there any more".into());
                }
                Ok(format!("{name} is in its place"))
            }))
        });
    }

    /// Does the same to many files, into `out`.
    fn batch(&mut self, out: PathBuf) {
        let f = &self.forms;
        let (files, steps, target, form) = (f.files.clone(), f.list(), self.doc.target, self.save_form());
        self.start("Many files at once", false, move |w| {
            let said = deeds::batch_all(&files, &steps, target, &form, &out, w)?;
            Ok(Box::new(move |_| Ok(said)))
        });
    }
}

// ---------------------------------------------------------------------------------
// Drops

/// Where something dropped at `at` goes: its second, and the track under it.
fn drop_place(page: &Page, at: Option<egui::Pos2>, over: Rect) -> (f64, Option<usize>) {
    let Some((at, s)) = at.filter(|p| over.contains(*p)).zip(page.scale).filter(|(at, s)| at.x >= s.left && at.y >= page.rows.0 && !page.doc.tracks.is_empty()) else { return (page.playhead, None) };
    let i = ((at.y - page.rows.0) / page.rows.1) as usize;
    let t = page.doc.tracks.get(i).filter(|t| !t.group && !t.locked).map(|_| i);
    let t0 = s.t(at.x);
    (if page.snap { page.doc.snap(t0, s.secs(8.0), &[], page.playhead, false) } else { t0 }, t)
}

/// Files dropped on the page, and what is dragged out of the library.
pub fn drops(ui: &mut egui::Ui, page: &mut Page, full: Rect) {
    let ctx = ui.ctx().clone();
    let (files, hovering, at, let_go) = ctx.input(|i| {
        let files: Vec<PathBuf> = i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect();
        (files, !i.raw.hovered_files.is_empty(), i.pointer.latest_pos(), i.pointer.any_released())
    });
    let work = if page.panel.is_some() { full.with_max_y(full.bottom() - super::audio_panels::PANEL_H) } else { full };
    if !files.is_empty() {
        if page.window == Some(Window::Batch) {
            page.forms.add_files(files);
        } else {
            let (t, i) = drop_place(page, at, work);
            page.deed(Deed::Import { files, at: t, track: i.map(|i| page.doc.tracks[i].id) });
        }
        return;
    }
    let lib = egui::DragAndDrop::payload::<Lib>(&ctx);
    if lib.is_none() && !hovering {
        return;
    }
    let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("audio_drop"));
    let p = ctx.layer_painter(layer);
    let (t, i) = drop_place(page, at, work);
    match (i, page.scale) {
        (Some(i), Some(s)) => {
            let r = Rect::from_min_size(pos2(s.left, page.rows.0 + i as f32 * page.rows.1), vec2(work.right() - s.left, page.rows.1 - 4.0));
            p.rect_stroke(r.intersect(work), CornerRadius::same(6), Stroke::new(1.5, theme::ON), StrokeKind::Inside);
            p.line_segment([pos2(s.x(t), r.top()), pos2(s.x(t), r.bottom())], Stroke::new(2.0, theme::ON));
        }
        _ if hovering || at.is_some_and(|q| work.contains(q)) => {
            let r = work.shrink(6.0);
            p.rect(r, CornerRadius::same(10), Color32::from_black_alpha(120), Stroke::new(1.5, theme::ON), StrokeKind::Inside);
            p.text(r.center(), Align2::CENTER_CENTER, if page.window == Some(Window::Batch) { "Drop to add them to the list" } else { "Drop it on a track, or here for a new one" }, FontId::proportional(17.0), Color32::WHITE);
        }
        _ => {}
    }
    if let Some(l) = lib
        && let_go
    {
        egui::DragAndDrop::clear_payload(&ctx);
        if at.is_some_and(|q| work.contains(q)) {
            page.add_lib(&l, t, i.map(|i| page.doc.tracks[i].id));
        }
    }
}

// ---------------------------------------------------------------------------------
// File windows

#[cfg(test)]
thread_local! {
    /// What the next file windows answer in tests (they never open there).
    pub static PICKED: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

const SOUNDS: [&str; 14] = ["wav", "mp3", "flac", "m4a", "aac", "ogg", "opus", "mp4", "mov", "mkv", "avi", "webm", "m4v", "mxf"];

#[derive(Clone, Copy, PartialEq)]
enum Pick {
    Files,
    File,
    Folder,
    Save,
}

/// Asks for files. `kinds`: what they are called, and their endings.
fn choose(way: Pick, name: &str, kinds: &[(&str, &[&str])]) -> Vec<PathBuf> {
    #[cfg(test)]
    {
        let _ = (way, name, kinds);
        PICKED.with(|p| std::mem::take(&mut *p.borrow_mut()))
    }
    #[cfg(not(test))]
    {
        let mut d = rfd::FileDialog::new();
        for (n, e) in kinds {
            d = d.add_filter(*n, e);
        }
        if !name.is_empty() {
            d = d.set_file_name(name);
        }
        match way {
            Pick::Files => d.pick_files().unwrap_or_default(),
            Pick::File => d.pick_file().into_iter().collect(),
            Pick::Folder => d.pick_folder().into_iter().collect(),
            Pick::Save => d.save_file().into_iter().collect(),
        }
    }
}

/// Does what the page asked for while it was drawn.
pub fn answer(ed: &mut Editor) {
    let asks = std::mem::take(&mut ed.audio_page.asks);
    for a in asks {
        let sound: &[(&str, &[&str])] = &[("Sound and video", &SOUNDS)];
        match a {
            Ask::Import { at, track } => {
                let files = choose(Pick::Files, "", sound);
                if !files.is_empty() {
                    with(ed, |p| p.deed(Deed::Import { files, at, track }));
                }
            }
            Ask::Replace(id) => {
                if let Some(f) = choose(Pick::File, "", sound).pop() {
                    with(ed, |p| p.replace(id, f));
                }
            }
            Ask::Like(track) => {
                if let Some(f) = choose(Pick::File, "", sound).pop() {
                    with(ed, |p| {
                        let name = f.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
                        let like = p.add_media(&f, &name);
                        p.deed(Deed::MatchVoice { track, like });
                    });
                }
            }
            Ask::LikeEffect(rack, id) => {
                if let Some(f) = choose(Pick::File, "", sound).pop() {
                    with(ed, |p| {
                        let name = f.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
                        let like = p.add_media(&f, &name);
                        if let Some(e) = p.doc.rack_mut(rack).and_then(|r| r.iter_mut().find(|e| e.id == id)) {
                            e.like = Some(like);
                        }
                    });
                }
            }
            Ask::Cover => {
                if let Some(f) = choose(Pick::File, "", &[("Picture", &["png", "jpg", "jpeg"])]).pop() {
                    ed.audio_page.forms.cover = Some(f);
                }
            }
            Ask::Save => {
                let f = save::FORMATS[ed.audio_page.forms.format.min(5)].ext;
                let name = match ed.audio_page.forms.tags[0].trim() { "" => ed.project.name.clone(), t => t.to_string() };
                if let Some(p) = choose(Pick::Save, &format!("{}.{f}", save::file_name(&name)), &[("Sound", &[f])]).pop() {
                    with(ed, |page| page.save_to(p));
                }
            }
            Ask::BatchFiles => {
                let files = choose(Pick::Files, "", sound);
                ed.audio_page.forms.add_files(files);
            }
            Ask::BatchStart => {
                if let Some(out) = choose(Pick::Folder, "", &[]).pop() {
                    with(ed, |p| p.batch(out));
                }
            }
            Ask::SoundFolder | Ask::PluginFolder => {
                if let Some(d) = choose(Pick::Folder, "", &[]).pop() {
                    let p = &mut ed.audio_page;
                    let d = d.to_string_lossy().into_owned();
                    let plugins = matches!(a, Ask::PluginFolder);
                    let list = if plugins { &mut p.engine.shelf.plugin_folders } else { &mut p.engine.shelf.folders };
                    if !list.contains(&d) {
                        list.push(d);
                    }
                    p.save_shelf();
                    if plugins {
                        p.look_for_plugins();
                    } else {
                        p.engine.mine = None;
                        p.desk.shelf = super::audio_panels::MINE;
                    }
                }
            }
            Ask::OpenMarks => {
                if let Some(f) = choose(Pick::File, "", &[("List", &["txt", "csv", "tsv"])]).pop() {
                    let r = std::fs::read(&f).map_err(|e| e.to_string()).and_then(|b| sound_text::read_marks(&String::from_utf8_lossy(&b)));
                    match r {
                        Ok(m) => {
                            ed.status = format!("Added {} markers", m.len());
                            with(ed, |p| {
                                p.doc.marks.extend(m);
                                p.doc.marks.sort_by(|a, b| a.at.total_cmp(&b.at));
                                p.marks = true;
                            });
                        }
                        Err(e) => ed.status = e,
                    }
                }
            }
            Ask::SaveMarks => {
                let text = sound_text::marks_text(&ed.project.sound.marks);
                write(ed, "Chapters", &[("Text", &["txt"])], |_| text.clone());
            }
            Ask::SaveText => {
                let d = &ed.project.sound;
                let (cues, plain) = (sound_text::captions(d), sound_text::transcript(d));
                write(ed, "Text", &[("Text", &["txt"]), ("Subtitles", &["srt"]), ("Web subtitles", &["vtt"])], |ext| match ext {
                    "srt" => sound_text::srt(&cues),
                    "vtt" => sound_text::vtt(&cues),
                    _ => plain.clone(),
                });
            }
            Ask::Captions => {
                let cues = sound_text::captions(&ed.project.sound);
                if cues.is_empty() {
                    ed.status = "There are no words yet".into();
                    continue;
                }
                ed.switch_to(0);
                // A second time they take the place of the first.
                let old = ed.seq().tracks.iter().find(|t| t.name == subtitles::TRACK && t.kind == halos_core::TrackKind::Video).map(|t| t.id);
                let (add, _, n) = subtitles::import(ed.seq(), &cues, 0, &subtitles::style());
                let edit = old.map_or(add.clone(), |t| halos_core::Edit::Batch(vec![add, halos_core::Edit::RemoveTrack { track: t }]));
                if ed.edit(edit) {
                    ed.status = format!("{n} captions are on the video edit now");
                }
            }
            Ask::FromVideo => {
                let (seq, media) = (ed.project.sequences[0].clone(), ed.project.media.clone());
                with(ed, |p| {
                    p.start("Sound of the video edit", false, move |w| {
                        deeds::read_video(&seq, &media, w)?;
                        Ok(Box::new(move |p| match deeds::from_video(&mut p.doc, &seq, &media) {
                            0 => Err("The video edit has no sound yet".into()),
                            n => Ok(format!("{n} {} from the video edit", if n == 1 { "sound" } else { "sounds" })),
                        }))
                    });
                });
            }
            Ask::ToVideo => {
                let name = save::file_name(&ed.project.name);
                with(ed, |p| {
                    let (doc, files) = (p.doc.clone(), p.files());
                    p.start("Send to the video edit", false, move |w| {
                        let (path, secs) = deeds::finished(&doc, &files, &name, w)?;
                        Ok(Box::new(move |p| {
                            p.asks.push(Ask::InVideo(path, secs));
                            Ok(String::new())
                        }))
                    });
                });
            }
            Ask::InVideo(path, secs) => {
                let name = path.file_stem().map_or("Audio Edit".into(), |n| n.to_string_lossy().into_owned());
                let media = with(ed, |p| {
                    let id = p.add_media(&path, &format!("{name}.wav"));
                    if let Some(m) = p.media.iter_mut().find(|m| m.id == id) {
                        m.duration_secs = Some(secs);
                    }
                    id
                });
                ed.switch_to(0);
                let edit = deeds::to_video(ed.seq(), &ed.project.sound, media, &name, secs);
                if ed.edit(edit) {
                    ed.status = format!("The finished sound is on the video edit's {} track", deeds::FINISHED);
                }
            }
        }
    }
}

/// Asks where a text goes and writes it there.
fn write(ed: &mut Editor, what: &str, kinds: &[(&str, &[&str])], text: impl Fn(&str) -> String) {
    let name = format!("{} {}.{}", save::file_name(&ed.project.name), what.to_lowercase(), kinds[0].1[0]);
    let Some(path) = choose(Pick::Save, &name, kinds).pop() else { return };
    let ext = path.extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase());
    ed.status = match std::fs::write(&path, text(&ext)) {
        Ok(()) => format!("Saved {}", path.display()),
        Err(e) => format!("Can't save it: {e}"),
    };
}

/// The effects that want to be told of another recording: what the button says.
pub fn wants_like(kind: usize) -> Option<&'static str> {
    match EFFECTS[kind].name {
        "Match Tone" => Some("Sound Like…"),
        "Match Room" => Some("Room Like…"),
        "Real Room" => Some("Room Recording…"),
        _ => None,
    }
}

/// The names in [`Page::act`] that turn on an effect, checked in a test.
#[cfg(test)]
pub fn repairs() -> impl Iterator<Item = Option<usize>> {
    ["Remove Hum", "Remove Echo", "Remove Clicks", "Remove Breaths", "Fix Distortion", "Soften S"].into_iter().map(effect_named)
}
