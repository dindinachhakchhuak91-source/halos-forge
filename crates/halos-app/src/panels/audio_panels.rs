//! The panel at the bottom of the Audio Edit page, one tab at a time: the mixer (drawn in
//! `audio_side`), the sound as text, takes, pitch, markers, measurements, the library and
//! the steps done.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{Align, Align2, Color32, CornerRadius, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use egui_phosphor::regular as icon;
use halos_audio::deeds::{self, Deed};
use halos_audio::{pcm, pitch as tones, speech, synth};
use halos_core::Id;
use halos_core::sound::*;
use halos_core::sound_fx::{KEYS, SCALES, TARGETS, nearest_note};

use super::anim_tasks::{accent_button, heading, pill, row};
use super::audio::Page;
use super::audio_act::Lib;
use super::audio_desk::{Ask, spread};
use super::audio_look::{color as tint, wave};
use super::audio_side::{self as side, slide, switch};
use super::audio_voice::{choose, field, list, wide};
use crate::theme;

pub const PANEL_H: f32 = 268.0;
pub const TABS_H: f32 = 36.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Mixer,
    Text,
    Takes,
    Pitch,
    Markers,
    Measure,
    Library,
    History,
}

pub const PANELS: [(Panel, &str, &str); 8] = [
    (Panel::Mixer, "Mixer", "Every track's volume, side and loudness"),
    (Panel::Text, "Text", "Cut the sound by cutting its words"),
    (Panel::Takes, "Takes", "Make one from the best parts of many"),
    (Panel::Pitch, "Pitch", "Move the notes of a voice"),
    (Panel::Markers, "Markers", "Markers, chapters and regions"),
    (Panel::Measure, "Measure", "Tone, stereo, loudness and problems"),
    (Panel::Library, "Library", "Music, effects and your own sounds"),
    (Panel::History, "History", "Go back to any step"),
];

/// The library's shelves; the last three are the user's own.
const SHELVES: [(&str, &str); 7] = [(icon::MUSIC_NOTES, "Music"), (icon::LIGHTNING, "Effects"), (icon::WIND, "Places"), (icon::WAVE_SINE, "Tones"), (icon::FOLDER, "My Sounds"), (icon::STAR, "Favorites"), (icon::CLIPBOARD, "Clipboard")];
pub const TONES: usize = 3;
pub const MINE: usize = 4;
const FAVORITES: usize = 5;
const CLIPS: usize = 6;

/// What the panels show and how they are set.
pub struct Desk {
    /// The text as it is drawn, made again when the edit changes.
    lines: Option<(Arc<SoundEdit>, Vec<Line>)>,
    pub find: String,
    /// A word that is said again: its file, its place, and how it should be said.
    pub fix: Option<(Id, usize, String)>,
    /// The text again in another language, line by line; none = the text itself.
    pub again: Option<Vec<(f64, f64, String, String)>>,
    pub again_who: usize,
    pub people: bool,
    /// The language that is heard ("" = found out).
    pub language: String,
    /// What was heard of a sound's takes before, to compare.
    pub before: Option<(Id, Vec<(f32, usize)>)>,
    /// A part being dragged over a take: the take, from, to.
    pub over: Option<(usize, f32, f32)>,
    pub note: Option<usize>,
    /// How far notes are pulled to the key, in percent.
    pub pull: f32,
    /// The part of the sound whose notes show: from (seconds of it), and how long.
    pub seen: (f64, f64),
    pub shelf: usize,
    pub search: String,
    pub wish: String,
    /// Measure lists its numbers instead of the problems.
    pub numbers: bool,
}

impl Default for Desk {
    fn default() -> Self {
        Desk { lines: None, find: String::new(), fix: None, again: None, again_who: 0, people: false, language: String::new(), before: None, over: None, note: None, pull: 0.0, seen: (0.0, 15.0), shelf: 0, search: String::new(), wish: String::new(), numbers: false }
    }
}

/// Words said in one go by one person.
struct Line {
    who: usize,
    list: usize,
    track: usize,
    words: Vec<HeardWord>,
    /// How tall it was the last time, at which width.
    size: (f32, f32),
}

fn lines(doc: &SoundEdit) -> Vec<Line> {
    doc.spoken().into_iter().map(|l| Line { who: l.who, list: l.list, track: l.track, words: l.words, size: (0.0, 0.0) }).collect()
}

pub fn show(ui: &mut egui::Ui, page: &mut Page, panel: Panel, r: Rect) {
    ui.painter().rect_filled(r, CornerRadius::same(10), theme::PANEL);
    ui.painter().rect_stroke(r, CornerRadius::same(10), Stroke::new(1.0, theme::BORDER), StrokeKind::Inside);
    let tabs = Rect::from_min_size(r.min + vec2(6.0, 4.0), vec2(r.width() - 12.0, TABS_H - 6.0));
    let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(tabs).layout(Layout::left_to_right(Align::Center)));
    bar.spacing_mut().item_spacing.x = 2.0;
    for (p, name, tip) in PANELS {
        if pill(&mut bar, "", name, p == panel).on_hover_text(tip).clicked() {
            page.panel = Some(p);
        }
    }
    bar.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if pill(ui, icon::X, "", false).on_hover_text("Close").clicked() {
            page.panel = None;
        }
        if panel == Panel::Mixer {
            if let Some(i) = list(ui, "audio_mix", 58.0, Some(page.doc.mix), &["Mix A", "Mix B", "Mix C"].map(|n| (n, "Keep up to three mixes and compare them"))) {
                page.doc.use_mix(i);
                page.tidy();
            }
        }
    });
    ui.painter().line_segment([pos2(r.left() + 1.0, r.top() + TABS_H), pos2(r.right() - 1.0, r.top() + TABS_H)], Stroke::new(1.0, theme::BORDER));
    let inner = Rect::from_min_max(pos2(r.left() + 8.0, r.top() + TABS_H + 7.0), r.max - vec2(8.0, 8.0));
    let mut body = ui.new_child(egui::UiBuilder::new().max_rect(inner).id_salt(("audio_panel", panel as u8)));
    body.set_clip_rect(inner.expand(2.0).intersect(ui.clip_rect()));
    let ui = &mut body;
    ui.spacing_mut().item_spacing.y = 4.0;
    match panel {
        Panel::Mixer => side::mixer(ui, page, inner),
        Panel::Text => text(ui, page, inner),
        Panel::Takes => takes(ui, page, inner),
        Panel::Pitch => pitch(ui, page, inner),
        Panel::Markers => markers(ui, page, inner),
        Panel::Measure => measure(ui, page, inner),
        Panel::Library => library(ui, page, inner),
        Panel::History => history(ui, page, inner),
    }
}

/// The panel's left column, and what is right of it.
fn split(ui: &mut egui::Ui, r: Rect, w: f32) -> (egui::Ui, egui::Ui) {
    let left = Rect::from_min_size(r.min, vec2(w, r.height()));
    let right = Rect::from_min_max(pos2(left.right() + 14.0, r.top()), r.max);
    ui.painter().line_segment([pos2(left.right() + 7.0, r.top()), pos2(left.right() + 7.0, r.bottom())], Stroke::new(1.0, theme::BORDER));
    let mut part = |r: Rect, id: &str| {
        let mut u = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt(id));
        u.spacing_mut().item_spacing.y = 4.0;
        u
    };
    (part(left, "left"), part(right, "right"))
}

fn note_text(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(theme::TEXT_DIM));
}

fn plate(p: &egui::Painter, r: Rect) {
    p.rect_filled(r, CornerRadius::same(8), theme::BG);
    p.rect_stroke(r, CornerRadius::same(8), Stroke::new(1.0, theme::BORDER), StrokeKind::Inside);
}

// ---------------------------------------------------------------------------------
// The sound as text

/// The languages the big model hears, the usual ones.
const LANGUAGES: [(&str, &str); 16] = [("", "Find Out"), ("en", "English"), ("es", "Spanish"), ("fr", "French"), ("de", "German"), ("it", "Italian"), ("pt", "Portuguese"), ("nl", "Dutch"), ("pl", "Polish"), ("ru", "Russian"), ("tr", "Turkish"), ("ar", "Arabic"), ("hi", "Hindi"), ("id", "Indonesian"), ("ja", "Japanese"), ("zh", "Chinese")];

impl Page {
    /// Writes down the words of the picked sounds, or of every voice.
    pub fn hear_words(&mut self) {
        let mut sounds = self.sounds.clone();
        if sounds.is_empty() {
            sounds = self.doc.tracks.iter().filter(|t| t.kind == Kind::Voice).flat_map(|t| &t.sounds).map(|s| s.id).collect();
        }
        if sounds.is_empty() {
            sounds = self.work_on();
        }
        self.deed(Deed::Hear { sounds, model: speech::best(), language: self.desk.language.clone() });
    }
}

/// How the words are heard, and the button that starts it.
fn hear(ui: &mut egui::Ui, page: &mut Page, w: f32) {
    let model = speech::best();
    let busy = page.engine.jobs.iter().any(|j| matches!(j.name.as_str(), "Write down the words"));
    if ui.add_enabled(!busy, egui::Button::new(RichText::new(if busy { "Listening…" } else { "Write Down the Words" }).size(12.5)).min_size(vec2(w, 26.0))).on_hover_text("Of the picked sounds, or of every voice").clicked() {
        page.hear_words();
    }
    // The small one only knows English.
    if model.is_some_and(|m| m.file == speech::MODELS[1].file) {
        field(ui, "Language", 62.0, |ui| {
            let names = LANGUAGES.map(|l| (l.1, ""));
            let now = LANGUAGES.iter().position(|l| l.0 == page.desk.language);
            let w = ui.available_width();
            if let Some(i) = list(ui, "audio_language", w, now, &names) {
                page.desk.language = LANGUAGES[i].0.into();
            }
        });
    }
}

/// What hears the words: Windows, or a model that hears better once it is fetched.
fn ears(ui: &mut egui::Ui, page: &mut Page) {
    note_text(ui, &format!("Heard by {}", speech::best().map_or("Windows", |m| m.part().name())));
    for m in speech::MODELS {
        let loading = page.engine.jobs.iter().any(|j| j.name == m.part().name());
        ui.horizontal(|ui| {
            ui.label(RichText::new(m.part().name()).size(12.5)).on_hover_text(m.about);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if m.there() {
                    note_text(ui, "Ready");
                } else if loading {
                    note_text(ui, "Getting it…");
                } else if ui.button(RichText::new(format!("Get, {} MB", m.size / 1_000_000)).size(12.0)).on_hover_text("A part of Halos Encore (Whisper), from huggingface.co. It then works without the internet").clicked() {
                    page.start(m.part().name(), false, move |w| {
                        m.download(w)?;
                        Ok(Box::new(move |_| Ok(format!("{} is ready", m.part().name()))))
                    });
                }
            });
        });
        note_text(ui, m.about);
    }
}

fn text(ui: &mut egui::Ui, page: &mut Page, r: Rect) {
    if page.desk.again.is_some() {
        return again(ui, page, r);
    }
    let (mut left, mut right) = split(ui, r, 200.0);
    let seen = page.engine.seen.clone().unwrap_or_default();
    // Made again only when something changed.
    if page.desk.lines.as_ref().is_none_or(|l| !Arc::ptr_eq(&l.0, &seen)) {
        page.desk.lines = Some((seen.clone(), lines(&seen)));
    }
    let empty = page.desk.lines.as_ref().is_none_or(|l| l.1.is_empty());
    {
        let ui = &mut left;
        egui::ScrollArea::vertical().id_salt("audio_text_tools").auto_shrink([false, false]).show(ui, |ui| {
            let w = ui.available_width();
            if empty {
                hear(ui, page, w);
                ui.add_space(4.0);
                ears(ui, page);
                return;
            }
            ui.add(egui::TextEdit::singleline(&mut page.desk.find).hint_text(format!("{}  Find a word", icon::MAGNIFYING_GLASS)).desired_width(w - 8.0));
            heading(ui, "Remove");
            for (kind, name, tip) in [(Said::Filler, "Ums and Uhs", "Um, uh, you know"), (Said::Pause, "Long Pauses", "Shortens them to half a second"), (Said::Retake, "Said Twice", "Keeps the last time it was said")] {
                let (n, cut) = seen.count_said(kind);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(name).size(12.5)).on_hover_text(tip);
                    ui.label(RichText::new(n.to_string()).size(12.0).color(theme::TEXT_DIM));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mut on = n > 0 && cut == n;
                        let was = on;
                        ui.add_enabled_ui(n > 0, |ui| switch(ui, &mut on));
                        if on != was && n > 0 {
                            page.doc.cut_said(kind, on);
                            page.step = format!("{} {}", if on { "Removed" } else { "Brought back" }, name.to_lowercase());
                        }
                    });
                });
            }
            ui.add_space(8.0);
            let uses = ui.add_sized([w, 26.0], egui::Button::new(RichText::new(format!("Use the Text  {}", icon::CARET_DOWN)).size(12.5)));
            egui::Popup::menu(&uses).show(|ui| {
                ui.set_width(208.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                for (glyph, name, tip) in [(icon::PENCIL_SIMPLE, "Fix a Word", "Type what you meant; it is said in a voice near to yours"), (icon::USERS, "Name the Speakers", "Who is who"), (icon::SUBTITLES, "Captions for the Video", "Puts the words on the video edit"), (icon::TRANSLATE, "Another Language", "Says your translation at the same times"), (icon::EXPORT, "Save the Text", "As TXT, SRT or VTT"), (icon::EAR, "Listen Again", "Writes the words down once more")] {
                    if !row(ui, glyph, name, "").on_hover_text(tip).clicked() {
                        continue;
                    }
                    match name {
                        "Fix a Word" => match page.doc.heard_words().into_iter().find(|h| !h.cut && h.end > page.playhead && page.doc.words[h.list].words[h.word].kind != Said::Pause) {
                            Some(h) => {
                                let w = &page.doc.words[h.list];
                                page.desk.fix = Some((w.media, h.word, w.words[h.word].text.clone()));
                            }
                            None => page.said = "Click the word first".into(),
                        },
                        "Name the Speakers" => page.desk.people = !page.desk.people,
                        "Captions for the Video" => page.asks.push(Ask::Captions),
                        "Another Language" => {
                            page.find_speakers();
                            page.desk.again = Some(halos_core::sound_text::captions(&page.doc).into_iter().map(|c| (c.from, c.to, c.text, String::new())).collect());
                        }
                        "Save the Text" => page.asks.push(Ask::SaveText),
                        _ => page.hear_words(),
                    }
                }
            });
            if page.desk.people {
                heading(ui, "Speakers");
                let most = seen.words.iter().flat_map(|w| &w.who).map(|w| w.1).max().unwrap_or(0) + 1;
                while page.doc.people.len() < most {
                    page.doc.people.push(String::new());
                }
                for (i, n) in page.doc.people.iter_mut().enumerate() {
                    ui.add(egui::TextEdit::singleline(n).hint_text(format!("Speaker {}", i + 1)).desired_width(w - 8.0));
                }
                note_text(ui, "Click a name in the text to say who it is.");
            }
        });
    }
    let ui = &mut right;
    if empty {
        ui.centered_and_justified(|ui| note_text(ui, "The words appear here. Cut one, and it is cut from the sound"));
        return;
    }
    if let Some((media, k, mut say)) = page.desk.fix.take() {
        let was = page.doc.words_of(media).and_then(|l| page.doc.words[l].words.get(k)).map(|w| w.text.clone());
        let mut open = was.is_some();
        ui.horizontal(|ui| {
            note_text(ui, &format!("Instead of “{}” say", was.unwrap_or_default()));
            let edit = ui.add(egui::TextEdit::singleline(&mut say).desired_width(220.0));
            let go = accent_button(ui, "Fix") || edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if go && !say.trim().is_empty() {
                page.deed(Deed::FixWord { media, word: k, text: say.trim().into() });
                open = false;
            }
            if ui.add(egui::Button::new(icon::X).frame(false)).on_hover_text("Leave it").clicked() {
                open = false;
            }
        });
        if open {
            page.desk.fix = Some((media, k, say));
        }
    }
    let find = page.desk.find.trim().to_lowercase();
    let (mut go, mut change, mut fix, mut who) = (None, None, None, None);
    let playhead = page.playhead;
    let mut all = page.desk.lines.take().expect("made above");
    egui::ScrollArea::vertical().id_salt("audio_text").auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 7.0;
        let wide = ui.available_width();
        let lines = all.1.len();
        for line in &mut all.1 {
            // Lines out of sight are only room: an hour of talking is thousands of words.
            let r = Rect::from_min_size(ui.cursor().min, vec2(wide, line.size.0));
            if line.size.1 == wide && !ui.is_rect_visible(r) {
                ui.allocate_space(r.size());
                continue;
            }
            let said = &seen.words[line.list].words;
            let out = ui.horizontal_top(|ui| {
                let at = line.words[0].start;
                ui.allocate_ui_with_layout(vec2(84.0, 34.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(84.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let color = seen.tracks.get(line.track).map_or(theme::TEXT, |t| tint(t.tint()));
                    let name = ui.add(egui::Label::new(RichText::new(seen.person(line.who)).size(12.5).strong().color(color)).truncate().sense(Sense::click())).on_hover_text("Who speaks here?");
                    egui::Popup::menu(&name).show(|ui| {
                        ui.set_width(170.0);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let most = seen.people.len().max(seen.words.iter().flat_map(|w| &w.who).map(|w| w.1 + 1).max().unwrap_or(1));
                        let part = (line.list, line.words[0].word, line.words[line.words.len() - 1].word + 1);
                        for k in 0..most {
                            if row(ui, icon::USER, &seen.person(k), if k == line.who { icon::CHECK } else { "" }).clicked() {
                                who = Some((part, k));
                            }
                        }
                        if row(ui, icon::USER_PLUS, "Someone Else", "").clicked() {
                            who = Some((part, most));
                        }
                    });
                    ui.label(RichText::new(format!("{}:{:02}", at as u32 / 60, at as u32 % 60)).size(11.0).color(theme::TEXT_DIM));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                    for h in &line.words {
                        let w = &said[h.word];
                        let now = !h.cut && (h.start..h.end).contains(&playhead);
                        let hit = !find.is_empty() && w.text.to_lowercase().contains(&find);
                        let resp = word(ui, w, h.cut, now, hit);
                        if resp.clicked() {
                            go = Some(h.start);
                        }
                        egui::Popup::context_menu(&resp).show(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            if row(ui, icon::SCISSORS, if h.cut { "Bring Back" } else { "Cut" }, "").clicked() {
                                change = Some((h.list, h.word, !h.cut));
                            }
                            if !h.cut && w.kind != Said::Pause && row(ui, icon::PENCIL_SIMPLE, "Fix by Typing…", "").clicked() {
                                fix = Some((seen.words[h.list].media, h.word, w.text.clone()));
                            }
                        });
                        resp.on_hover_text("Click to go there.  Right-click to cut or fix");
                    }
                });
            });
            line.size = (out.response.rect.height(), wide);
        }
        if lines == 0 {
            note_text(ui, "Nothing was said");
        }
    });
    page.desk.lines = Some(all);
    if let Some(t) = go {
        page.go(t);
    }
    if let Some((list, word, cut)) = change {
        let name = seen.words[list].words[word].text.clone();
        if cut { page.doc.cut_words(list, &[word]); } else { page.doc.restore_word(list, word); }
        page.step = format!("{} “{name}”", if cut { "Cut" } else { "Brought back" });
    }
    if fix.is_some() {
        page.desk.fix = fix;
    }
    if let Some(((list, a, b), k)) = who {
        page.doc.words[list].set_speaker(a, b, k);
        while page.doc.people.len() <= k {
            page.doc.people.push(String::new());
        }
        page.desk.people = true;
    }
}

/// The text said in another language: the user writes the lines, a voice of the computer
/// says each one where the first was.
fn again(ui: &mut egui::Ui, page: &mut Page, r: Rect) {
    let (mut left, mut right) = split(ui, r, 200.0);
    let voices = page.engine.speakers.clone().unwrap_or_default();
    let Some(lines) = &page.desk.again else { return };
    let lines: Vec<(f64, f64, String)> = lines.iter().filter(|l| !l.3.trim().is_empty()).map(|l| (l.0, l.1, l.3.clone())).collect();
    let mut close = false;
    {
        let ui = &mut left;
        let w = ui.available_width();
        note_text(ui, "Type or paste each line in the other language. Halos says them; it doesn't translate.");
        page.desk.again_who = page.desk.again_who.min(voices.len().saturating_sub(1));
        let names: Vec<(&str, &str)> = voices.iter().map(|v| (v.name.as_str(), v.about.as_str())).collect();
        if names.is_empty() {
            note_text(ui, "This computer has no voices.");
        } else if let Some(i) = list(ui, "again_voice", w, Some(page.desk.again_who), &names) {
            page.desk.again_who = i;
        }
        note_text(ui, "Pick a voice of that language. Windows adds more under Time & language, Speech.");
        ui.horizontal(|ui| {
            if ui.add_enabled_ui(!lines.is_empty() && !voices.is_empty(), |ui| accent_button(ui, "Say It")).inner {
                let who = voices[page.desk.again_who].clone();
                page.deed(Deed::SayAgain { lines: lines.clone(), who });
                close = true;
            }
            if ui.button("Back").clicked() {
                close = true;
            }
        });
    }
    if let Some(lines) = &mut page.desk.again {
        egui::ScrollArea::vertical().id_salt("audio_again").auto_shrink([false, false]).show(&mut right, |ui| {
            let w = (ui.available_width() - 30.0) / 2.0;
            for (_, _, was, now) in lines {
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(vec2(w, 24.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.set_width(w);
                        ui.add(egui::Label::new(RichText::new(was.as_str()).size(13.0)).wrap());
                    });
                    ui.add(egui::TextEdit::singleline(now).hint_text("The same, translated").desired_width(w));
                });
            }
        });
    }
    if close {
        page.desk.again = None;
    }
}

fn word(ui: &mut egui::Ui, w: &Word, cut: bool, now: bool, hit: bool) -> egui::Response {
    let ink = match w.kind {
        _ if cut => Color32::from_gray(95),
        _ if now => theme::ON_INK,
        Said::Word => theme::TEXT,
        Said::Filler | Said::Pause => theme::CARE,
        Said::Retake => theme::TEXT_DIM,
    };
    let font = FontId::proportional(if w.kind == Said::Pause { 11.0 } else { 14.0 });
    let text = if w.kind == Said::Pause { format!("{:.1} s", w.end - w.start) } else { w.text.clone() };
    let g = ui.painter().layout_no_wrap(text, font, ink);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 6.0, 21.0), Sense::click());
    let p = ui.painter();
    let fill = if now {
        theme::ON
    } else if hit {
        theme::ACCENT_SOFT
    } else if resp.hovered() || w.kind == Said::Pause {
        theme::WIDGET
    } else {
        Color32::TRANSPARENT
    };
    p.rect_filled(r.shrink2(vec2(1.0, 1.0)), CornerRadius::same(4), fill);
    p.galley(r.center() - g.size() / 2.0, g, ink);
    if cut {
        p.line_segment([r.left_center() + vec2(2.0, 1.0), r.right_center() + vec2(-2.0, 1.0)], Stroke::new(1.2, theme::ACCENT_TEXT));
    }
    resp
}

// ---------------------------------------------------------------------------------
// Takes

fn takes(ui: &mut egui::Ui, page: &mut Page, r: Rect) {
    let (mut left, mut right) = split(ui, r, 200.0);
    let one = page.one_to_work_on();
    let many = one.and_then(|id| page.doc.sound(id)).is_some_and(|s| s.takes.len() > 1);
    {
        let ui = &mut left;
        let w = ui.available_width();
        ui.add_enabled_ui(many, |ui| {
            if wide(ui, w, &format!("{}  Pick the Best Parts", icon::MAGIC_WAND), "Finds the clearest take for each part")
                && let Some(sound) = one
            {
                page.desk.before = page.doc.sound(sound).map(|s| (sound, s.parts.clone()));
                page.deed(Deed::BestTake { sound });
            }
        });
        let on = page.recording();
        if wide(ui, w, &format!("{}  {}", icon::RECORD, if on { "Stop" } else { "Record Another" }), "Over the same part") {
            page.record(one);
        }
        let before = page.desk.before.clone().filter(|b| Some(b.0) == one);
        ui.add_enabled_ui(before.is_some() && many, |ui| {
            if wide(ui, w, "Compare", "Switches between what is used now and what was before, also while it plays")
                && let Some((id, parts)) = before
                && let Some(s) = page.doc.sound_mut(id)
            {
                page.desk.before = Some((id, std::mem::replace(&mut s.parts, parts)));
            }
        });
        if let Some(s) = one.and_then(|id| page.doc.sound_mut(id)) {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Smooth the joins").size(12.5));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut on = !s.hard_joins;
                    switch(ui, &mut on);
                    s.hard_joins = !on;
                });
            });
        }
        ui.add_space(4.0);
        if many {
            note_text(ui, "Drag over a part of a take to use it there.");
        }
        ui.add_enabled_ui(many, |ui| {
            if wide(ui, w, "Make It One Sound", "Into a new file. Undo brings the takes back")
                && let Some(id) = one
            {
                page.deed(Deed::One { sounds: vec![id] });
            }
        });
    }
    let ui = &mut right;
    let Some(s) = one.and_then(|id| page.doc.sound(id)).filter(|_| many).cloned() else {
        ui.centered_and_justified(|ui| note_text(ui, "Record the same part again and every try is kept here"));
        return;
    };
    let color = page.doc.find(s.id).map_or(theme::TEXT, |(t, _)| tint(page.doc.tracks[t].tint()));
    let files: Vec<_> = s.takes.iter().map(|t| page.pcm(t.media).ok()).collect();
    const NAME_W: f32 = 112.0;
    let (mut use_all, mut remove, mut used) = (None, None, None);
    let mut over = page.desk.over;
    egui::ScrollArea::vertical().id_salt("audio_takes").auto_shrink([false, false]).show(ui, |ui| {
        let n = s.takes.len() + 1;
        let h = ((r.height() - 4.0 * (n - 1) as f32) / n as f32).clamp(34.0, 62.0);
        for i in 0..n {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click_and_drag());
            let lane = Rect::from_min_max(pos2(r.left() + NAME_W, r.top()), r.max);
            let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
            let take = i.checked_sub(1);
            p.rect_filled(r, CornerRadius::same(7), if take.is_none() { theme::WIDGET } else { Color32::from_gray(23) });
            let name = take.map_or("Used", |k| s.takes[k].name.as_str());
            p.with_clip_rect(r.with_max_x(lane.left() - 28.0).intersect(ui.clip_rect())).text(pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, name, FontId::proportional(12.5), theme::TEXT);
            let u = |x: f32| ((x - lane.left()) / lane.width()).clamp(0.0, 1.0);
            let mut from = 0.0;
            for (to, k) in &s.parts {
                let b = Rect::from_min_max(pos2(lane.left() + from * lane.width(), lane.top()), pos2(lane.left() + *to * lane.width() - 1.0, lane.bottom()));
                let which = take.unwrap_or(*k);
                let on = which == *k;
                p.rect_filled(b, CornerRadius::same(5), if on { theme::mix(Color32::from_gray(18), color, 0.26) } else { Color32::from_gray(26) });
                if let (Some(f), Some(t)) = (files.get(which).and_then(|f| f.as_ref()), s.takes.get(which)) {
                    let per = s.len * s.rate() / lane.width() as f64;
                    let start = t.offset + (b.left() - lane.left()) as f64 * per;
                    wave(&p, b.shrink2(vec2(0.0, 5.0)), if on { color } else { Color32::from_gray(88) }, |x| f.peak_between(start + x as f64 * per, start + (x + 1.0) as f64 * per));
                }
                if take.is_none() {
                    p.text(b.left_top() + vec2(5.0, 3.0), Align2::LEFT_TOP, k + 1, FontId::proportional(10.0), theme::TEXT);
                }
                if take.is_some() && resp.clicked() && resp.interact_pointer_pos().is_some_and(|q| b.contains(q)) {
                    used = Some((from, *to, which));
                }
                from = *to;
            }
            if let Some(k) = take {
                if resp.drag_started()
                    && let Some(q) = ui.input(|i| i.pointer.press_origin()).filter(|q| lane.contains(*q))
                {
                    over = Some((k, u(q.x), u(q.x)));
                }
                if let Some((t, a, b)) = &mut over
                    && *t == k
                {
                    if let Some(q) = resp.interact_pointer_pos() {
                        *b = u(q.x);
                    }
                    let (x, y) = (lane.left() + a.min(*b) * lane.width(), lane.left() + a.max(*b) * lane.width());
                    p.rect(Rect::from_min_max(pos2(x, lane.top()), pos2(y, lane.bottom())), CornerRadius::same(4), theme::ON.gamma_multiply(0.18), Stroke::new(1.2, theme::ON), StrokeKind::Inside);
                    if resp.drag_stopped() {
                        used = Some((a.min(*b), a.max(*b), k));
                        over = None;
                    }
                }
                let all = s.parts.iter().all(|p| p.1 == k);
                let star = Rect::from_center_size(pos2(lane.left() - 16.0, r.center().y), vec2(24.0, 24.0));
                let b = ui.interact(star, ui.scope_id().with(("take_star", k)), Sense::click());
                p.text(star.center(), Align2::CENTER_CENTER, icon::STAR, FontId::proportional(15.0), if all { theme::ON } else { Color32::from_gray(80) });
                if b.on_hover_text("The best one: use all of it").clicked() {
                    use_all = Some(k);
                }
                egui::Popup::context_menu(&resp).show(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if row(ui, icon::STAR, "Use All of It", "").clicked() {
                        use_all = Some(k);
                    }
                    if row(ui, icon::TRASH, "Remove This Take", "").clicked() {
                        remove = Some(k);
                    }
                });
            }
        }
    });
    page.desk.over = over;
    if let Some(x) = page.doc.sound_mut(s.id) {
        if let Some(k) = use_all {
            x.use_take(k);
        }
        if let Some((a, b, k)) = used.filter(|u| u.1 - u.0 > 0.004) {
            x.use_take_in(a, b, k);
        }
        if let Some(k) = remove {
            x.remove_take(k);
            page.desk.before = None;
        } else if x.parts != s.parts {
            page.desk.before = Some((s.id, s.parts.clone()));
            page.step = "Used another take".into();
        }
    }
}

// ---------------------------------------------------------------------------------
// Pitch

fn pitch(ui: &mut egui::Ui, page: &mut Page, r: Rect) {
    let (mut left, mut right) = split(ui, r, 220.0);
    let any = page.one_to_work_on();
    let one = any.filter(|id| page.doc.sound(*id).is_some_and(|s| s.takes.len() < 2 || s.parts.len() == 1));
    if let Some(id) = one {
        page.sing(id);
    }
    let sung: Vec<Note> = page.engine.sung.as_ref().filter(|s| Some(s.sound) == one).map(|s| s.notes.clone()).unwrap_or_default();
    let mut said = None;
    {
        let ui = &mut left;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Key").size(12.5).color(theme::TEXT_DIM));
            let d = &mut page.doc;
            egui::ComboBox::from_id_salt("audio_key").selected_text(KEYS[d.key % 12]).width(52.0).show_ui(ui, |ui| {
                for (i, k) in KEYS.iter().enumerate() {
                    ui.selectable_value(&mut d.key, i, *k);
                }
            });
            egui::ComboBox::from_id_salt("audio_scale").selected_text(SCALES[d.scale.min(3)].0).width(ui.available_width()).show_ui(ui, |ui| {
                for (i, s) in SCALES.iter().enumerate() {
                    ui.selectable_value(&mut d.scale, i, s.0);
                }
            });
        });
        let (key, scale) = (page.doc.key, page.doc.scale);
        let mut tune = slide(ui, "To the Key", &mut page.desk.pull, 0.0..=100.0, 0.0, "%");
        let s = one.and_then(|id| page.doc.sound_mut(id));
        let mut steady = s.as_ref().map_or(0.0, |s| s.steady);
        let held = slide(ui, "Steady", &mut steady, 0.0..=100.0, 0.0, "%");
        let w = ui.available_width();
        if wide(ui, w, &format!("{}  Tune It All", icon::MAGIC_WAND), "Every note to the nearest one in the key") {
            page.desk.pull = 100.0;
            tune = true;
        }
        if let Some(s) = s {
            if (tune || held) && s.notes.is_empty() {
                s.notes = sung.clone();
            }
            if held {
                s.steady = steady;
            }
            if tune {
                deeds::tune(s, key, scale, page.desk.pull);
                page.step = "Tuned the notes".into();
            }
        }
        if wide(ui, w, "Find the Key", "Listens for the key it is sung in") {
            said = one.map(|sound| Deed::Key { sound });
        }
        if wide(ui, w, "Back to How It Was Sung", "")
            && let Some(s) = one.and_then(|id| page.doc.sound_mut(id))
        {
            s.notes.clear();
            s.steady = 0.0;
            (page.desk.note, page.desk.pull) = (None, 0.0);
        }
        note_text(ui, "Drag a note up or down. Wheel: move along, Ctrl+wheel: closer.");
    }
    if let Some(d) = said {
        page.deed(d);
    }
    let ui = &mut right;
    let r = ui.max_rect();
    let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    plate(&p, r);
    let back = ui.interact(r, ui.scope_id().with("notes_back"), Sense::click());
    let Some(mut s) = one.and_then(|id| page.doc.sound(id)).cloned() else {
        let Some(id) = any else {
            p.text(r.center(), Align2::CENTER_CENTER, "Pick a voice to see its notes", FontId::proportional(12.0), theme::TEXT_DIM);
            return;
        };
        // Notes belong to one file.
        p.text(r.center() - vec2(0.0, 18.0), Align2::CENTER_CENTER, "It is made of several takes", FontId::proportional(12.0), theme::TEXT_DIM);
        if ui.put(Rect::from_center_size(r.center() + vec2(0.0, 12.0), vec2(150.0, 26.0)), egui::Button::new(RichText::new("Make It One Sound").size(12.5))).clicked() {
            page.deed(Deed::One { sounds: vec![id] });
        }
        return;
    };
    let mut notes = if s.notes.is_empty() { sung } else { s.notes.clone() };
    // Its range, and at least a bit more than an octave.
    let (mut low, mut high) = notes.iter().flat_map(|n| [n.pitch, n.to]).fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
    if notes.is_empty() {
        (low, high) = (52.0, 64.0);
    }
    let more = ((15.0 - (high - low)) / 2.0).max(2.0);
    // Still while a note is dragged.
    let hold = ui.scope_id().with("notes_range");
    let (low, high) = match ui.data(|d| d.get_temp::<(f32, f32)>(hold)).filter(|_| ui.input(|i| i.pointer.any_down())) {
        Some(was) => was,
        None => ((low - more).floor().max(0.0), (high + more).ceil().min(127.0)),
    };
    ui.data_mut(|d| d.insert_temp(hold, (low, high)));
    const KEY_W: f32 = 34.0;
    let wide = (r.width() - KEY_W - 12.0) as f64;
    // Which seconds of it show.
    let mut seen = page.desk.seen;
    seen.1 = seen.1.clamp(1.0, 120.0).min(s.len.max(1.0));
    if let Some(q) = ui.ctx().pointer_latest_pos().filter(|q| r.contains(*q)) {
        let (turn, near) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta()));
        let at = seen.0 + (q.x - r.left() - KEY_W - 6.0) as f64 / wide * seen.1;
        if near != 1.0 {
            let secs = (seen.1 / near as f64).clamp(1.0, 120.0);
            seen = (at - (at - seen.0) * secs / seen.1, secs);
        }
        seen.0 -= (turn.x + turn.y) as f64 / wide * seen.1;
    }
    let here = page.playhead - s.start;
    if page.playing() && page.follow && s.holds(page.playhead) && !(seen.0..seen.0 + seen.1).contains(&here) {
        seen.0 = here;
    }
    seen.0 = seen.0.clamp(0.0, (s.len - seen.1).max(0.0));
    page.desk.seen = seen;

    let row_h = r.height() / (high - low);
    let y = |pitch: f32| r.bottom() - (pitch - low + 0.5) * row_h;
    let x = |file: f64| r.left() + KEY_W + 6.0 + ((s.heard_at(file) - s.start - seen.0) / seen.1 * wide) as f32;
    let (key, scale) = (page.doc.key, page.doc.scale.min(3));
    for n in low as i32..high as i32 {
        let b = Rect::from_center_size(pos2(r.center().x, y(n as f32)), vec2(r.width(), row_h));
        if !SCALES[scale].1.contains(&(n - key as i32).rem_euclid(12)) {
            p.rect_filled(b.with_min_x(r.left() + KEY_W), CornerRadius::ZERO, Color32::from_black_alpha(90));
        }
        p.line_segment([pos2(r.left() + KEY_W, b.bottom()), pos2(r.right(), b.bottom())], Stroke::new(1.0, Color32::from_white_alpha(9)));
    }
    let color = page.doc.find(s.id).map_or(theme::TEXT, |(t, _)| tint(page.doc.tracks[t].tint()));
    let mut touched = false;
    let lane = p.with_clip_rect(r.with_min_x(r.left() + KEY_W).intersect(ui.clip_rect()));
    for i in 0..notes.len() {
        let n = &mut notes[i];
        let (a, z) = (x(n.at).min(x(n.at + n.len)), x(n.at).max(x(n.at + n.len)));
        let b = Rect::from_min_max(pos2(a, y(n.to) - row_h * 0.62), pos2(z.max(a + 3.0), y(n.to) + row_h * 0.62));
        if !b.intersects(r) {
            continue;
        }
        let resp = ui.interact(b.intersect(r.with_min_x(r.left() + KEY_W)), ui.scope_id().with(("note", i)), Sense::click_and_drag());
        if resp.clicked() || resp.drag_started() {
            page.desk.note = Some(i);
        }
        if resp.dragged() {
            n.to = (n.to - resp.drag_delta().y / row_h).clamp((n.pitch - 12.0).max(0.0), n.pitch + 12.0);
            touched = true;
        }
        if resp.drag_stopped() && !ui.input(|i| i.modifiers.alt) && (n.to - n.to.round()).abs() < 0.2 {
            // Near a note it lands on it; Alt leaves it where it is.
            n.to = n.to.round();
            touched = true;
        }
        if resp.double_clicked() {
            n.to = nearest_note(n.pitch, key, scale);
            touched = true;
        }
        let on = page.desk.note == Some(i);
        lane.rect_filled(b, CornerRadius::same(5), theme::mix(Color32::from_gray(18), color, if on || resp.hovered() { 0.62 } else { 0.4 }));
        if on {
            lane.rect_stroke(b, CornerRadius::same(5), Stroke::new(1.3, theme::ON), StrokeKind::Inside);
        }
        let by = n.to - n.pitch;
        resp.on_hover_text(format!("{}{:+.0} cents{}.  Double-click to tune", KEYS[(n.to.round() as i32).rem_euclid(12) as usize], (n.to - n.to.round()) * 100.0, if by.abs() > 0.01 { format!(", moved {by:+.1}") } else { String::new() }));
    }
    // The voice as it will be heard.
    if let Some(c) = page.engine.sung.as_ref().filter(|c| c.sound == s.id) {
        let hop = tones::HOP as f64 / 48000.0;
        let step = ((seen.1 / wide / hop) as usize).max(1);
        let mut line: Vec<Pos2> = Vec::new();
        for (i, v) in c.curve.iter().enumerate().step_by(step) {
            let t = s.offset + i as f64 * hop;
            let q = pos2(x(t), y(v + tones::move_at(&notes, s.steady, t, *v)));
            if *v > 0.0 && q.x > r.left() + KEY_W - 20.0 && q.x < r.right() + 20.0 && line.last().is_none_or(|l| (l.y - q.y).abs() < row_h * 5.0) {
                line.push(q);
            } else if line.len() > 1 {
                lane.add(egui::Shape::line(std::mem::take(&mut line), Stroke::new(1.4, theme::ON)));
            } else {
                line.clear();
            }
        }
        if line.len() > 1 {
            lane.add(egui::Shape::line(line, Stroke::new(1.4, theme::ON)));
        }
    }
    for n in low as i32..high as i32 {
        let b = Rect::from_center_size(pos2(r.left() + KEY_W / 2.0, y(n as f32)), vec2(KEY_W, row_h));
        let dark = matches!(n.rem_euclid(12), 1 | 3 | 6 | 8 | 10);
        p.rect_filled(b.shrink(0.5), CornerRadius::same(2), if dark { Color32::from_gray(40) } else { Color32::from_gray(150) });
        if row_h > 9.0 && !dark {
            p.text(pos2(r.left() + KEY_W - 4.0, b.center().y), Align2::RIGHT_CENTER, format!("{}{}", KEYS[n.rem_euclid(12) as usize], n / 12 - 1), FontId::proportional(9.0), Color32::from_gray(25));
        }
    }
    if notes.is_empty() {
        let text = if page.engine.jobs.iter().any(|j| j.name == "Notes") || page.engine.sung.is_none() { "Listening for the notes…" } else { "No notes in it: one voice or instrument at a time works best" };
        p.text(r.center(), Align2::CENTER_CENTER, text, FontId::proportional(12.0), theme::TEXT_DIM);
    }
    if s.holds(page.playhead) {
        let px = r.left() + KEY_W + 6.0 + ((here - seen.0) / seen.1 * wide) as f32;
        lane.line_segment([pos2(px, r.top()), pos2(px, r.bottom())], Stroke::new(1.2, theme::ACCENT));
    }
    if back.clicked()
        && let Some(q) = back.interact_pointer_pos()
    {
        page.desk.note = None;
        page.go(s.start + seen.0 + (q.x - r.left() - KEY_W - 6.0).max(0.0) as f64 / wide * seen.1);
    }
    if touched {
        s.notes = notes;
        if let Some(x) = page.doc.sound_mut(s.id) {
            x.notes = s.notes;
        }
        page.step = "Moved a note".into();
    }
}

// ---------------------------------------------------------------------------------
// Markers

pub fn mark_icon(m: MarkKind) -> &'static str {
    match m {
        MarkKind::Marker => icon::FLAG,
        MarkKind::Chapter => icon::BOOK_OPEN,
        MarkKind::Region => icon::SELECTION,
    }
}

fn markers(ui: &mut egui::Ui, page: &mut Page, r: Rect) {
    let (mut left, mut right) = split(ui, r, 200.0);
    {
        let ui = &mut left;
        for (kind, name, tip) in [(MarkKind::Marker, "Add Marker", "A note to yourself"), (MarkKind::Chapter, "Add Chapter", "Listeners can jump to it"), (MarkKind::Region, "Add Region", "A part with a name, to save on its own")] {
            if row(ui, mark_icon(kind), name, "").on_hover_text(tip).clicked() {
                page.mark(kind);
            }
        }
        ui.separator();
        if row(ui, icon::MAGIC_WAND, "Find Chapters", "").on_hover_text("Starts one after each long pause").clicked() {
            page.deed(Deed::Chapters);
        }
        if row(ui, icon::DOWNLOAD_SIMPLE, "Open a List…", "").on_hover_text("Lines like “1:30 Name”, or a list from Audacity").clicked() {
            page.asks.push(Ask::OpenMarks);
        }
        if row(ui, icon::EXPORT, "Save the List…", "").on_hover_text("Ready to paste under a YouTube video").clicked() {
            page.asks.push(Ask::SaveMarks);
        }
    }
    let ui = &mut right;
    if page.doc.marks.is_empty() {
        ui.centered_and_justified(|ui| note_text(ui, "No markers yet"));
        return;
    }
    let (mut go, mut remove, mut part) = (None, None, None);
    let times: Vec<String> = page.doc.marks.iter().map(|m| page.time(m.at)).collect();
    egui::ScrollArea::vertical().id_salt("audio_markers").auto_shrink([false, false]).show(ui, |ui| {
        for (i, m) in page.doc.marks.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.set_height(28.0);
                let tip = ["Marker", "Chapter", "Region"][m.kind as usize];
                ui.add_sized([22.0, 24.0], egui::Label::new(RichText::new(mark_icon(m.kind)).size(15.0).color(theme::TEXT_DIM))).on_hover_text(tip);
                if ui.add_sized([84.0, 24.0], egui::Button::new(RichText::new(&times[i]).monospace().size(12.0)).frame(false)).on_hover_text("Go there").clicked() {
                    go = Some(m.at);
                }
                ui.add(egui::TextEdit::singleline(&mut m.name).desired_width((ui.available_width() - 130.0).clamp(80.0, 420.0)));
                if m.len > 0.0 {
                    if ui.add_sized([56.0, 24.0], egui::Button::new(RichText::new(format!("{:.1} s", m.len)).size(12.0).color(theme::TEXT_DIM)).frame(false)).on_hover_text("Pick this part").clicked() {
                        part = Some((m.at, m.at + m.len));
                    }
                } else {
                    ui.add_space(62.0);
                }
                if ui.add(egui::Button::new(icon::TRASH).frame(false)).on_hover_text("Remove").clicked() {
                    remove = Some(i);
                }
            });
        }
    });
    if let Some(t) = go {
        page.go(t);
    }
    if let Some(p) = part {
        (page.range, page.span) = (Some(p), Vec::new());
    }
    if let Some(i) = remove {
        page.doc.marks.remove(i);
    }
}

// ---------------------------------------------------------------------------------
// Measure

fn measure(ui: &mut egui::Ui, page: &mut Page, r: Rect) {
    const LIST_W: f32 = 236.0;
    let gap = 8.0;
    let graphs = r.width() - LIST_W - gap;
    let (tone_w, stereo_w) = (graphs * 0.36, (graphs * 0.2).min(r.height()));
    let tone = Rect::from_min_size(r.min, vec2(tone_w, r.height()));
    let stereo = Rect::from_min_size(pos2(tone.right() + gap, r.top()), vec2(stereo_w, r.height()));
    let loud = Rect::from_min_max(pos2(stereo.right() + gap, r.top()), pos2(r.right() - LIST_W - gap, r.bottom()));
    let p = ui.painter().clone();
    let playing = page.playing();
    for (b, name) in [(tone, if playing { "Tone now" } else { "Tone" }), (stereo, "Stereo"), (loud, "Loudness")] {
        plate(&p, b);
        p.text(b.left_top() + vec2(9.0, 7.0), Align2::LEFT_TOP, name, FontId::proportional(11.5), theme::TEXT_DIM);
    }

    // How much of each pitch there is: of what plays, or on average.
    let body = Rect::from_min_max(tone.min + vec2(8.0, 26.0), tone.max - vec2(8.0, 18.0));
    let n = ((body.width() / 6.0) as usize).max(2);
    let mean = page.engine.measured.as_ref().map(|m| {
        let top = m.tone.iter().fold(1e-12f32, |a, b| a.max(*b));
        spread(&m.tone.iter().map(|v| v / top).collect::<Vec<_>>(), pcm::PRINT, n, 14.0)
    });
    let now = if playing { page.tone(n) } else { mean.clone().unwrap_or(vec![0.0; n]) };
    for i in 0..n {
        let x = body.left() + (i as f32 + 0.5) * body.width() / n as f32;
        let v = now[i];
        p.line_segment([pos2(x, body.bottom()), pos2(x, body.bottom() - v * body.height())], Stroke::new(4.0, theme::mix(theme::WIDGET_HOVER, theme::ON, v)));
        if let Some(m) = mean.as_ref().filter(|_| playing) {
            let top = body.bottom() - m[i] * body.height();
            p.line_segment([pos2(x - 2.0, top), pos2(x + 2.0, top)], Stroke::new(1.0, theme::TEXT_DIM));
        }
    }
    for (hz, name) in [(60.0_f32, "60"), (250.0, "250"), (1000.0, "1k"), (4000.0, "4k"), (12000.0, "12k")] {
        let x = body.left() + (hz / 20.0).log10() / 3.0 * body.width();
        p.text(pos2(x, tone.bottom() - 4.0), Align2::CENTER_BOTTOM, name, FontId::proportional(9.5), theme::TEXT_DIM);
    }

    // Left against right, and whether they work together.
    let c = stereo.center() - vec2(0.0, 2.0);
    let size = (stereo.width() * 0.4).min(stereo.height() * 0.34);
    p.add(egui::Shape::closed_line([(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)].map(|(x, y)| c + vec2(x, y) * size).to_vec(), Stroke::new(1.0, theme::BORDER)));
    let heard = page.tap(4096);
    let mut sums = [0.0f32; 3];
    let mut dots = egui::Mesh::default();
    for (i, s) in heard.iter().enumerate() {
        sums = [sums[0] + s[0] * s[1], sums[1] + s[0] * s[0], sums[2] + s[1] * s[1]];
        if i % 8 == 0 {
            // Left is up-left, right is up-right: both together go straight up.
            let (x, y) = ((s[1] - s[0]) * 0.5, -(s[0] + s[1]) * 0.5);
            let k = (x.abs() + y.abs()).max(1.0);
            dots.add_colored_rect(Rect::from_center_size(c + vec2(x, y) / k * size, vec2(1.6, 1.6)), theme::ON.gamma_multiply(0.5));
        }
    }
    p.add(egui::Shape::mesh(dots));
    let together = if sums[1] > 1e-6 && sums[2] > 1e-6 { Some(sums[0] / (sums[1] * sums[2]).sqrt()) } else { page.engine.measured.as_ref().map(|m| m.numbers.together) };
    let bar = Rect::from_min_max(pos2(stereo.left() + 14.0, stereo.bottom() - 20.0), pos2(stereo.right() - 14.0, stereo.bottom() - 16.0));
    p.rect_filled(bar, CornerRadius::same(2), theme::WIDGET);
    if let Some(t) = together {
        p.circle_filled(pos2(bar.left() + bar.width() * (t + 1.0) / 2.0, bar.center().y), 4.0, if t < 0.0 { theme::CARE } else { theme::ON });
    }
    for (at, align, t) in [(bar.left(), Align2::LEFT_BOTTOM, "Cancels"), (bar.right(), Align2::RIGHT_BOTTOM, "Together")] {
        p.text(pos2(at, stereo.bottom() - 3.0), align, t, FontId::proportional(9.0), theme::TEXT_DIM);
    }

    // The loudness from start to end, against the goal. Click to go there.
    let body = Rect::from_min_max(loud.min + vec2(8.0, 26.0), loud.max - vec2(8.0, 10.0));
    let y = |l: f32| body.bottom() - ((l + 42.0) / 42.0).clamp(0.0, 1.0) * body.height();
    let (name, goal) = TARGETS[page.doc.target.min(4)];
    let length = page.length().max(0.1);
    p.extend(egui::Shape::dashed_line(&[pos2(body.left(), y(goal)), pos2(body.right(), y(goal))], Stroke::new(1.0, theme::TEXT_DIM), 4.0, 4.0));
    p.text(loud.right_top() + vec2(-9.0, 8.0), Align2::RIGHT_TOP, format!("{name}: {goal:.0}"), FontId::proportional(11.0), theme::TEXT_DIM);
    if let Some(m) = &page.engine.measured {
        // At most a point every two pixels.
        let l = &m.numbers.line;
        let step = (l.len() as f32 / (body.width() / 2.0)).ceil().max(1.0) as usize;
        let line: Vec<Pos2> = l.chunks(step).enumerate().map(|(i, c)| pos2(body.left() + ((i * step) as f64 / length) as f32 * body.width(), y(c.iter().sum::<f32>() / c.len() as f32))).collect();
        p.add(egui::Shape::line(line, Stroke::new(1.6, theme::ON)));
    }
    let x = body.left() + (page.playhead / length) as f32 * body.width();
    p.line_segment([pos2(x, body.top()), pos2(x, body.bottom())], Stroke::new(1.2, theme::ACCENT));
    let resp = ui.interact(loud, ui.scope_id().with("loud"), Sense::click_and_drag());
    if let Some(at) = resp.interact_pointer_pos() {
        page.go(((at.x - body.left()) / body.width()).clamp(0.0, 1.0) as f64 * length);
    }

    // Numbers, then what is wrong and where.
    let list = Rect::from_min_max(pos2(r.right() - LIST_W, r.top()), r.max);
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(list).id_salt("numbers"));
    let (mut go, mut fix) = (None, None);
    let busy = page.engine.jobs.iter().any(|j| j.name == "Measure") || page.engine.measured.is_none();
    let any = page.doc.tracks.iter().any(|t| !t.sounds.is_empty());
    // The button stays in sight under a long list.
    let wrong = !page.desk.numbers && page.engine.measured.as_ref().is_some_and(|m| !m.problems.is_empty());
    let room = list.height() - if wrong { 32.0 } else { 0.0 };
    egui::ScrollArea::vertical().max_height(room).id_salt("audio_numbers").auto_shrink([false, false]).show(&mut ui, |ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        if let Some(i) = choose(ui, Some(page.desk.numbers as usize), &[("Problems", "What is wrong, and where"), ("Numbers", "Loudness, peaks and noise")]) {
            page.desk.numbers = i == 1;
        }
        ui.add_space(3.0);
        if !any {
            return note_text(ui, "There is no sound yet");
        }
        if busy {
            note_text(ui, if playing { "Measured once it stops" } else { "Listening…" });
        }
        let Some(m) = &page.engine.measured else { return };
        if !page.desk.numbers {
            for q in &m.problems {
                let (name, tip) = q.what.name();
                let track = q.track.and_then(|t| page.doc.track_index(t)).map_or("The mix", |i| page.doc.tracks[i].name.as_str());
                // The next place after the playhead, and round again.
                let next = q.places.iter().copied().find(|t| *t > page.playhead + 0.05).or(q.places.first().copied());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::WARNING).size(14.0).color(theme::CARE));
                    if ui.add(egui::Label::new(RichText::new(name).size(12.5)).sense(Sense::click())).on_hover_text(format!("{tip}. On {track}.  Click to go there")).clicked() {
                        go = next;
                    }
                    // Whose it is, by the color of the track.
                    if let Some(i) = q.track.and_then(|t| page.doc.track_index(t)) {
                        let (r, _) = ui.allocate_exact_size(vec2(6.0, 14.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 3.0, tint(page.doc.tracks[i].tint()));
                    }
                    if let Some(at) = q.places.first() {
                        let more = if q.places.len() > 1 { format!(" +{}", q.places.len() - 1) } else { String::new() };
                        note_text(ui, &format!("{}:{:02}{more}", *at as u32 / 60, *at as u32 % 60));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Fix").clicked() {
                            fix = Some(vec![q.clone()]);
                        }
                    });
                });
            }
            if m.problems.is_empty() {
                note_text(ui, "Nothing is wrong");
            }
            return;
        }
        let k = &m.numbers;
        let db = |v: f32| if v <= -69.0 { "–".to_string() } else { format!("{v:.1}") };
        for (name, v, tip) in [
            ("Loudness", format!("{} LUFS", db(k.lufs)), "Of all of it"),
            ("Loudest moment", format!("{} LUFS", db(k.loudest)), "Over three seconds"),
            ("Range", format!("{:.1} LU", k.range), "Between quiet and loud parts"),
            ("Highest peak", format!("{} dBTP", db(k.peak)), "Between the samples too"),
            ("Average", format!("{} dB", db(k.rms)), "RMS"),
            ("Quietest noise", format!("{} dB", db(k.noise)), "The noise under everything"),
            ("Cut-off peaks", k.cut.to_string(), "Samples at the limit"),
            ("Off center", format!("{:.1}%", k.off_center), "DC offset"),
        ] {
            ui.horizontal(|ui| {
                ui.label(RichText::new(name).size(12.0).color(theme::TEXT_DIM)).on_hover_text(tip);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new(v).size(12.0)));
            });
        }
    });
    if wrong {
        let mut b = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(list.left(), list.bottom() - 26.0), list.max)).layout(Layout::top_down(Align::Center)));
        if accent_button(&mut b, "Fix All") {
            fix = page.engine.measured.as_ref().map(|m| m.problems.clone());
        }
    }
    if let Some(t) = go {
        page.go(t);
    }
    if let Some(problems) = fix {
        page.deed(Deed::FixAll { problems });
    }
}

// ---------------------------------------------------------------------------------
// Library and history

/// The name a favorite is kept by.
fn key_of(l: &Lib) -> String {
    match l {
        Lib::Item(i) => synth::ITEMS[*i].name.into(),
        Lib::File(p) => p.to_string_lossy().into_owned(),
        Lib::Clip(i) => format!("copied {i}"),
    }
}

fn library(ui: &mut egui::Ui, page: &mut Page, r: Rect) {
    let (mut left, mut right) = split(ui, r, 170.0);
    page.find_mine();
    {
        let ui = &mut left;
        for (i, (glyph, name)) in SHELVES.iter().enumerate() {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 27.0), Sense::click());
            let on = page.desk.shelf == i;
            if on || resp.hovered() {
                ui.painter().rect_filled(r, CornerRadius::same(6), if on { theme::ACCENT_SOFT } else { theme::WIDGET });
            }
            let c = if on { Color32::WHITE } else { theme::TEXT };
            ui.painter().text(pos2(r.left() + 15.0, r.center().y), Align2::CENTER_CENTER, glyph, FontId::proportional(15.0), c);
            ui.painter().text(pos2(r.left() + 31.0, r.center().y), Align2::LEFT_CENTER, name, FontId::proportional(12.5), c);
            if resp.clicked() {
                page.desk.shelf = i;
                page.desk.search.clear();
            }
        }
    }
    let ui = &mut right;
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut page.desk.search).hint_text(format!("{}  Search", icon::MAGNIFYING_GLASS)).desired_width(220.0));
        let folder = ui.button(RichText::new("Add a Folder…").size(12.5)).on_hover_text("Its sounds appear under My Sounds");
        if folder.clicked() {
            page.asks.push(Ask::SoundFolder);
        }
        if !page.engine.shelf.folders.is_empty() {
            egui::Popup::context_menu(&folder).show(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.set_width(300.0);
                heading(ui, "Click to take one out");
                let mut gone = None;
                for (i, f) in page.engine.shelf.folders.iter().enumerate() {
                    if row(ui, icon::FOLDER, f, icon::X).clicked() {
                        gone = Some(i);
                    }
                }
                if let Some(i) = gone {
                    page.engine.shelf.folders.remove(i);
                    page.engine.mine = None;
                    page.save_shelf();
                }
            });
        }
        let make = ui.button(RichText::new("Make a Sound…").size(12.5)).on_hover_text("Describe it: “a long deep whoosh, far away”, “rain for 20 seconds”");
        egui::Popup::menu(&make).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_width(300.0);
            let edit = ui.add(egui::TextEdit::singleline(&mut page.desk.wish).hint_text("A long deep whoosh, far away").desired_width(286.0));
            if make.clicked() {
                edit.request_focus();
            }
            let asked = synth::asked(&page.desk.wish);
            let empty = page.desk.wish.trim().is_empty();
            let about = match asked {
                Some((i, w)) => format!("{}, {:.1} s", synth::ITEMS[i].name, if w.secs > 0.0 { w.secs } else { synth::ITEMS[i].secs }),
                None if empty => "Tones, effects, places and simple music".into(),
                None => "Halos can't make that one. Try rain, whoosh, bell, hum…".into(),
            };
            ui.horizontal(|ui| {
                note_text(ui, &about);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let go = ui.add_enabled_ui(asked.is_some(), |ui| accent_button(ui, "Make")).inner || edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.add_enabled(asked.is_some(), egui::Button::new(icon::PLAY)).on_hover_text("Listen").clicked()
                        && let Some((i, w)) = asked
                    {
                        page.listen(&format!("{w:?} {i}"), move |_| pcm::store().media_now(&synth::file(i, &w)?.to_string_lossy()));
                    }
                    if let Some((item, wish)) = asked.filter(|_| go) {
                        page.deed(Deed::Make { item, wish, at: page.playhead, track: None });
                        page.desk.wish.clear();
                        ui.close();
                    }
                });
            });
        });
    });
    let find = page.desk.search.trim().to_lowercase();
    let mine = page.engine.mine.clone().unwrap_or_default();
    let has = |t: &str| t.to_lowercase().contains(&find);
    let file = |p: &Path| p.file_name().is_some_and(|n| has(&n.to_string_lossy()));
    // A search looks everywhere, not only on the open shelf.
    let list: Vec<Lib> = if !find.is_empty() {
        let made = synth::ITEMS.iter().enumerate().filter(|(_, i)| has(i.name) || has(i.about) || has(i.words)).map(|(i, _)| Lib::Item(i));
        made.chain(mine.iter().filter(|p| file(p)).cloned().map(Lib::File)).collect()
    } else {
        match page.desk.shelf {
            MINE => mine.into_iter().map(Lib::File).collect(),
            FAVORITES => page.engine.shelf.favorites.iter().filter_map(|f| synth::named(f).map(Lib::Item).or_else(|| Some(PathBuf::from(f)).filter(|p| p.is_file()).map(Lib::File))).collect(),
            CLIPS => (0..page.engine.clips.len()).map(Lib::Clip).collect(),
            s => synth::ITEMS.iter().enumerate().filter(|(_, i)| i.shelf as usize == s).map(|(i, _)| Lib::Item(i)).collect(),
        }
    };
    if list.is_empty() {
        let text = match (find.is_empty(), page.desk.shelf) {
            (false, _) => "Nothing found",
            (_, MINE) => "Add a folder with sounds, or right-click a sound: Keep in My Sounds",
            (_, CLIPS) => "What you copy is kept here until Halos closes",
            _ => "Click the star of a sound to keep it here",
        };
        ui.centered_and_justified(|ui| note_text(ui, text));
        return;
    }
    let (mut add, mut star, mut hear) = (None, None, None);
    egui::ScrollArea::vertical().id_salt(("audio_library", page.desk.shelf)).auto_shrink([false, false]).show_rows(ui, 32.0, list.len(), |ui, rows| {
        for k in rows {
            let l = &list[k];
            let key = key_of(l);
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click_and_drag());
            if resp.hovered() {
                ui.painter().rect_filled(r, CornerRadius::same(6), theme::WIDGET);
            }
            if resp.drag_started() {
                egui::DragAndDrop::set_payload(ui.ctx(), l.clone());
            }
            let (name, about, kind) = match l {
                Lib::Item(i) => {
                    page.look(*i);
                    let it = &synth::ITEMS[*i];
                    (it.name.to_string(), it.about.to_string(), [Kind::Music, Kind::Effects, Kind::Ambience, Kind::Effects][it.shelf as usize])
                }
                Lib::Clip(i) => {
                    let c = page.engine.clips[*i].clone();
                    let s = &c[0].1;
                    // Its wave is that of its first sound.
                    if let Some(look) = page.pcm(s.media).ok().map(|p| (0..200).map(|k| p.peak_between(s.source_at(s.start + s.len * k as f64 / 200.0), s.source_at(s.start + s.len * (k + 1) as f64 / 200.0))).collect()) {
                        page.engine.looks.insert(key.clone(), (look, c.iter().map(|c| c.1.end()).fold(0.0, f64::max)));
                    }
                    (s.name.clone(), if c.len() > 1 { format!("{} sounds", c.len()) } else { String::new() }, page.doc.tracks.get(c[0].0).map_or(Kind::Effects, |t| t.kind))
                }
                Lib::File(f) => (f.file_stem().map_or(String::new(), |n| n.to_string_lossy().into_owned()), f.parent().and_then(|d| d.file_name()).map_or(String::new(), |d| d.to_string_lossy().into_owned()), Kind::Effects),
            };
            let playing = page.engine.listening.as_deref() == Some(&key);
            let p = ui.painter().clone();
            let y = r.center().y;
            p.text(pos2(r.left() + 16.0, y), Align2::CENTER_CENTER, if playing { icon::STOP } else { icon::PLAY }, FontId::proportional(14.0), theme::TEXT);
            let part = |a: f32, b: f32| p.with_clip_rect(Rect::from_min_max(pos2(r.left() + a, r.top()), pos2(r.left() + b, r.bottom())).intersect(ui.clip_rect()));
            part(34.0, 214.0).text(pos2(r.left() + 34.0, y), Align2::LEFT_CENTER, &name, FontId::proportional(13.0), theme::TEXT);
            part(222.0, 330.0).text(pos2(r.left() + 222.0, y), Align2::LEFT_CENTER, about, FontId::proportional(12.0), theme::TEXT_DIM);
            let b = Rect::from_min_max(pos2(r.left() + 340.0, r.top() + 5.0), pos2(r.right() - 112.0, r.bottom() - 5.0));
            let look = page.engine.looks.get(&key);
            if b.width() > 40.0
                && let Some((peaks, _)) = look
            {
                let top = peaks.iter().fold(0.05f32, |m, v| m.max(*v));
                wave(&p, b, tint(kind.color()), |x| peaks.get((x / b.width() * peaks.len() as f32) as usize).copied().unwrap_or(0.0) / top);
            }
            let secs = look.map(|l| l.1).or(if let Lib::Item(i) = l { Some(synth::ITEMS[*i].secs as f64) } else { None });
            if let Some(s) = secs {
                let text = if s < 10.0 { format!("{s:.1} s") } else { format!("{}:{:02}", s as u32 / 60, s as u32 % 60) };
                p.text(pos2(r.right() - 66.0, y), Align2::RIGHT_CENTER, text, FontId::proportional(12.0), theme::TEXT_DIM);
            }
            let mut buttons = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(6.0, 3.0))).layout(Layout::right_to_left(Align::Center)));
            if buttons.add(egui::Button::new(icon::PLUS).frame(false)).on_hover_text("Add at the playhead").clicked() {
                add = Some(l.clone());
            }
            let kept = page.engine.shelf.favorites.contains(&key);
            if !matches!(l, Lib::Clip(_)) && buttons.add(egui::Button::new(RichText::new(icon::STAR).color(if kept { theme::ON } else { Color32::from_gray(90) })).frame(false)).on_hover_text(if kept { "Take out of Favorites" } else { "Keep in Favorites" }).clicked() {
                star = Some(key.clone());
            }
            if resp.on_hover_text("Click to listen.  Drag it onto a track").clicked() {
                hear = Some(l.clone());
            }
        }
    });
    if let Some(l) = add {
        let at = page.playhead;
        page.add_lib(&l, at, None);
    }
    if let Some(k) = star {
        let f = &mut page.engine.shelf.favorites;
        match f.iter().position(|x| *x == k) {
            Some(i) => {
                f.remove(i);
            }
            None => f.push(k),
        }
        page.save_shelf();
    }
    if let Some(l) = hear {
        // Of what was copied, the file of its first sound.
        let clip = if let Lib::Clip(i) = &l { page.engine.clips[*i].first().and_then(|c| page.media.iter().find(|m| m.id == c.1.media)).map(|m| PathBuf::from(&m.path)) } else { None };
        page.listen(&key_of(&l), move |_| {
            let path = match l {
                Lib::Clip(_) => clip.ok_or("Its file is missing")?,
                Lib::Item(i) => synth::file(i, &synth::Wish::default())?,
                Lib::File(p) => p,
            };
            pcm::store().media_now(&path.to_string_lossy())
        });
    }
}

fn history(ui: &mut egui::Ui, page: &mut Page, inner: Rect) {
    let names: Vec<String> = page.engine.steps.names().map(String::from).collect();
    let at = page.engine.steps.at();
    let mut go = None;
    egui::ScrollArea::vertical().id_salt("audio_history").max_height(inner.height()).stick_to_bottom(true).auto_shrink([false, false]).show_rows(ui, 26.0, names.len(), |ui, rows| {
        for i in rows {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width().min(420.0), 26.0), Sense::click());
            let on = at == i;
            if on || resp.hovered() {
                ui.painter().rect_filled(r, CornerRadius::same(6), if on { theme::ACCENT_SOFT } else { theme::WIDGET });
            }
            // Steps after the one picked are undone.
            let c = if i > at { theme::TEXT_DIM.gamma_multiply(0.6) } else { theme::TEXT };
            let glyph = if i == 0 { icon::FOLDER_OPEN } else if i > at { icon::ARROW_U_UP_RIGHT } else { icon::CHECK };
            ui.painter().text(pos2(r.left() + 16.0, r.center().y), Align2::CENTER_CENTER, glyph, FontId::proportional(14.0), c);
            ui.painter().text(pos2(r.left() + 34.0, r.center().y), Align2::LEFT_CENTER, &names[i], FontId::proportional(12.5), c);
            if resp.on_hover_text(if i > at { "Do it again" } else { "Go back to here" }).clicked() {
                go = Some(i);
            }
        }
    });
    if let Some(i) = go {
        page.go_to_step(i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Someone who says "I um you, know went <pause> home."
    fn talk() -> SoundEdit {
        let mut d = SoundEdit::default();
        let media = Id::new();
        let i = d.add_track("Voice", Kind::Voice);
        d.tracks[i].sounds.push(Sound::new("Talk", media, 1.0, 10.0));
        let w = |t: &str, a: f32, b: f32, kind| Word { text: t.into(), start: a, end: b, kind };
        let words = vec![w("I", 0.0, 0.5, Said::Word), w("um", 0.5, 1.0, Said::Filler), w("you", 1.0, 1.4, Said::Filler), w("went", 1.5, 2.0, Said::Word), w("", 2.0, 5.0, Said::Pause), w("home.", 5.0, 5.5, Said::Word)];
        d.words.push(Words { media, words: Arc::new(words), who: vec![(0, 0)] });
        d
    }

    #[test]
    fn fillers_are_cut_from_the_sound_and_brought_back() {
        let was = talk();
        let mut d = was.clone();
        assert_eq!((d.count_said(Said::Filler), d.count_said(Said::Pause)), ((1, 0), (1, 0)), "um you is one of them");
        assert_eq!(d.cut_said(Said::Filler, true), 2);
        assert!((d.length() - (was.length() - 1.0)).abs() < 0.02, "{}", d.length());
        assert_eq!(d.count_said(Said::Filler), (1, 1));
        d.cut_said(Said::Pause, true);
        assert!((d.length() - (was.length() - 3.5)).abs() < 0.02, "half a second stays: {}", d.length());
        d.cut_said(Said::Filler, false);
        d.cut_said(Said::Pause, false);
        assert!((d.length() - was.length()).abs() < 0.02, "{}", d.length());
        assert_eq!(d.count_said(Said::Filler), (1, 0));
    }

    #[test]
    fn another_speaker_starts_a_line() {
        let mut d = talk();
        assert_eq!(lines(&d).len(), 1);
        d.words[0].set_speaker(3, 6, 1);
        let l = lines(&d);
        assert_eq!((l.len(), l[1].who, l[1].words.len()), (2, 1, 3));
        d.people = vec!["Ann".into()];
        assert_eq!((d.person(0), d.person(1)), ("Ann".into(), "Speaker 2".into()));
    }

    #[test]
    fn markers_stay_in_order_and_a_region_covers_the_picked_part() {
        let mut p = Page::default();
        p.range = Some((20.0, 26.0));
        p.playhead = 1.0;
        p.mark(MarkKind::Region);
        p.mark(MarkKind::Marker);
        assert!(p.doc.marks.is_sorted_by(|a, b| a.at <= b.at));
        assert!(p.doc.marks.iter().any(|m| m.kind == MarkKind::Region && m.at == 20.0 && m.len == 6.0));
    }
}
