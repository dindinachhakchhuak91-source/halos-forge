//! The windows of the Audio Edit page: saving, many files at once, text to voice, removing
//! silence, splitting a sound, recording, the script to read from, plug-ins and the video's
//! picture. What they start runs in the background (`audio_desk`).

use std::path::PathBuf;

use egui::{Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use egui_phosphor::regular as icon;

use halos_audio::deeds::{self, Deed};
use halos_audio::{pcm::store, save, speech, split};
use halos_core::Id;
use halos_core::sound::Kind;

use super::anim_tasks::{accent_button, heading, row};
use super::audio::Page;
use super::audio_desk::Ask;
use super::audio_look::{color as tint, wave};
use super::audio_side::{self as side, slide, switch, target};
use super::audio_voice::{field, list, more, wide};
use crate::app::Editor;
use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Window {
    Save,
    Batch,
    Speech,
    Silence,
    Split,
    Record,
    Script,
    Plugins,
}

impl Window {
    #[cfg(test)]
    pub const ALL: [Window; 8] = [Window::Save, Window::Batch, Window::Speech, Window::Silence, Window::Split, Window::Record, Window::Script, Window::Plugins];

    /// Its title and how wide it is.
    fn look(self) -> (&'static str, f32) {
        match self {
            Window::Save => ("Save Sound", 400.0),
            Window::Batch => ("Many Files at Once", 520.0),
            Window::Speech => ("Text to Voice", 460.0),
            Window::Silence => ("Remove Silence", 420.0),
            Window::Split => ("Split a Sound", 380.0),
            Window::Record => ("Recording", 340.0),
            Window::Script => ("Script", 520.0),
            Window::Plugins => ("Plug-ins", 400.0),
        }
    }
}

/// What was set in the windows.
pub struct Forms {
    /// The whole mix, every track, the picked part, or chapters; and for one track only, it.
    pub what: usize,
    pub only: Option<Id>,
    pub format: usize,
    pub rate: usize,
    pub bits: usize,
    pub kbps: usize,
    pub match_loudness: bool,
    pub chapters: bool,
    pub tags: [String; 3],
    pub cover: Option<PathBuf>,
    /// The steps for many files in their order, on or off, and the files.
    pub steps: Vec<(usize, bool)>,
    pub files: Vec<PathBuf>,
    pub list_name: String,
    pub speech: String,
    /// 0 is the user's own voice; the rest are the computer's.
    pub speaker: usize,
    pub mood: usize,
    pub speed: f32,
    pub below: f32,
    pub longer: f32,
    pub keep: f32,
    pub parts: usize,
    /// Speakers in a sound; 0 = find out.
    pub people: usize,
    /// "" is the microphone Windows uses.
    pub input: String,
    /// The computer's sound too, on a track of its own.
    pub both: bool,
    /// Mono, stereo, or two people on two tracks.
    pub channels: usize,
    pub gain: f32,
    pub listen: bool,
    pub clean: bool,
    pub punch: bool,
    pub again: bool,
    pub lead: f32,
    pub record_bits: usize,
    pub script: String,
    pub size: f32,
    pub scroll: f32,
    /// How far the script has moved while recording.
    pub rolled: f32,
}

impl Default for Forms {
    fn default() -> Self {
        Forms {
            what: 0,
            only: None,
            format: 0,
            rate: 1,
            bits: 1,
            kbps: 2,
            match_loudness: true,
            chapters: true,
            tags: Default::default(),
            cover: None,
            steps: (0..6).map(|i| (i, matches!(i, 0 | 1 | 3))).collect(),
            files: Vec::new(),
            list_name: String::new(),
            speech: String::new(),
            speaker: 1,
            mood: 0,
            speed: 100.0,
            below: -38.0,
            longer: 0.7,
            keep: 0.2,
            parts: 0,
            people: 0,
            input: String::new(),
            both: false,
            channels: 0,
            gain: 0.0,
            listen: false,
            clean: true,
            punch: false,
            again: false,
            lead: 2.0,
            record_bits: 1,
            script: String::new(),
            size: 26.0,
            scroll: 40.0,
            rolled: 0.0,
        }
    }
}

impl Forms {
    pub fn add_files(&mut self, files: Vec<PathBuf>) {
        for f in files {
            if !self.files.contains(&f) {
                self.files.push(f);
            }
        }
    }

    /// The steps that are on, in their order.
    pub fn list(&self) -> Vec<usize> {
        self.steps.iter().filter(|s| s.1).map(|s| s.0).collect()
    }

    fn use_list(&mut self, on: &[usize]) {
        self.steps = on.iter().map(|i| (*i, true)).chain((0..6).filter(|i| !on.contains(i)).map(|i| (i, false))).collect();
    }
}

pub fn show(ui: &mut egui::Ui, page: &mut Page, area: Rect) {
    let Some(w) = page.window else { return };
    let (title, width) = w.look();
    let mut open = true;
    egui::Window::new(title).id(egui::Id::unique(("audio_window", w as u8))).open(&mut open).collapsible(false).auto_sized().pivot(Align2::CENTER_CENTER).default_pos(area.center()).constrain_to(area).show(ui.ctx(), |ui| {
        ui.set_width(width.min(area.width() - 40.0));
        // A small app window scrolls the long ones.
        let room = (area.height() - 80.0).max(160.0);
        egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 5.0;
            match w {
                Window::Save => save(ui, page),
                Window::Batch => batch(ui, page),
                Window::Speech => speech(ui, page),
                Window::Silence => silence(ui, page),
                Window::Split => split(ui, page),
                Window::Record => record(ui, page),
                Window::Script => script(ui, page),
                Window::Plugins => plugins(ui, page),
            }
        });
    });
    if !open || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        page.window = None;
    }
    if page.window != Some(Window::Save) {
        page.forms.only = None;
    }
}

fn on_off(ui: &mut egui::Ui, name: &str, tip: &str, on: &mut bool) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(name).size(12.5)).on_hover_text(tip);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| switch(ui, on));
    });
}

fn pick(ui: &mut egui::Ui, id: &str, now: &mut usize, names: &[&str]) {
    *now = (*now).min(names.len() - 1);
    egui::ComboBox::from_id_salt(id).selected_text(names[*now]).width(ui.available_width()).show_ui(ui, |ui| {
        for (i, n) in names.iter().enumerate() {
            ui.selectable_value(now, i, *n);
        }
    });
}

/// The main button at the bottom right. True when it is pressed.
fn finish(ui: &mut egui::Ui, on: bool, label: &str) -> bool {
    ui.add_space(6.0);
    ui.horizontal(|ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.add_enabled_ui(on, |ui| accent_button(ui, label)).inner).inner).inner
}

fn dim(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.label(RichText::new(text.into()).size(12.0).color(theme::TEXT_DIM));
}

fn format(ui: &mut egui::Ui, now: &mut usize) {
    field(ui, "Format", 92.0, |ui| {
        let w = ui.available_width();
        if let Some(i) = list(ui, "save_format", w, Some(*now), &save::FORMATS.each_ref().map(|f| (f.name, f.about))) {
            *now = i;
        }
    });
}

/// How good the file is: its detail, and its depth or how small it gets.
fn quality(ui: &mut egui::Ui, f: &mut Forms) {
    // OPUS has only one.
    if f.format != 5 {
        field(ui, "Detail", 92.0, |ui| pick(ui, "save_rate", &mut f.rate, &save::RATES.map(|r| r.0)));
    }
    if f.format < 2 {
        field(ui, "Depth", 92.0, |ui| pick(ui, "save_bits", &mut f.bits, &save::BITS.map(|b| b.0)));
    } else {
        field(ui, "Quality", 92.0, |ui| pick(ui, "save_kbps", &mut f.kbps, &save::KBPS.map(|k| k.0)));
    }
}

fn save(ui: &mut egui::Ui, page: &mut Page) {
    let only = page.forms.only.and_then(|id| page.doc.track_index(id)).map(|i| page.doc.tracks[i].name.clone());
    let f = &mut page.forms;
    field(ui, "What", 92.0, |ui| {
        let w = ui.available_width();
        if let Some(name) = &only {
            ui.label(RichText::new(format!("Only {name}")).size(12.5));
        } else if let Some(i) = list(ui, "save_what", w, Some(f.what), &[("Whole Mix", ""), ("Every Track", "One file for each track"), ("Picked Part", "Only what the Range tool picked"), ("Chapters", "One file for each chapter or region")]) {
            f.what = i;
        }
    });
    format(ui, &mut f.format);
    on_off(ui, "Match the loudness", "The same loudness as other videos and shows", &mut f.match_loudness);
    if f.match_loudness {
        field(ui, "Made for", 92.0, |ui| target(ui, "save_target", &mut page.doc.target));
    }
    let mut cover = false;
    more(ui, "save_more", |ui| {
        quality(ui, f);
        heading(ui, "About it");
        for (name, value) in ["Title", "By", "Album or Show"].into_iter().zip(&mut f.tags) {
            field(ui, name, 92.0, |ui| {
                ui.add(egui::TextEdit::singleline(value).desired_width(ui.available_width()));
            });
        }
        // Only these hold a picture.
        if matches!(f.format, 1..=3) {
            field(ui, "Cover", 92.0, |ui| {
                cover = ui.button(format!("{}  Picture…", icon::IMAGE)).clicked();
                if let Some(c) = &f.cover {
                    let name = c.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
                    if ui.button(icon::X).on_hover_text("No cover").clicked() {
                        f.cover = None;
                    }
                    ui.add(egui::Label::new(RichText::new(name).size(12.0).color(theme::TEXT_DIM)).truncate());
                }
            });
        }
        on_off(ui, "Keep the chapters", "Players show them", &mut f.chapters);
    });
    if cover {
        page.asks.push(Ask::Cover);
    }
    let why = match page.forms.what {
        _ if page.length() <= 0.0 => "There is no sound yet",
        2 if only.is_none() && page.range.is_none() => "Pick a part with the Range tool first",
        3 if only.is_none() && !page.doc.marks.iter().any(|m| m.kind != halos_core::sound::MarkKind::Marker) => "Add chapters or regions first",
        _ => "",
    };
    if !why.is_empty() {
        dim(ui, why);
    }
    if finish(ui, why.is_empty(), "Save…") {
        page.asks.push(Ask::Save);
    }
}

const STEP_GLYPHS: [&str; 6] = [icon::BROOM, icon::SPARKLE, icon::ARROWS_IN_LINE_HORIZONTAL, icon::EQUALS, icon::TREND_UP, icon::SWAP];

fn batch(ui: &mut egui::Ui, page: &mut Page) {
    ui.columns(2, |cols| {
        let ui = &mut cols[0];
        heading(ui, "Files");
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 176.0), Sense::hover());
        ui.painter().rect_filled(r, CornerRadius::same(8), theme::BG);
        if page.forms.files.is_empty() {
            ui.painter().text(r.center() - vec2(0.0, 12.0), Align2::CENTER_CENTER, icon::FILES, FontId::proportional(28.0), theme::TEXT_DIM);
            ui.painter().text(r.center() + vec2(0.0, 16.0), Align2::CENTER_CENTER, "Drop sounds here", FontId::proportional(12.5), theme::TEXT_DIM);
        } else {
            let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink(6.0)));
            let mut gone = None;
            egui::ScrollArea::vertical().id_salt("batch_files").auto_shrink([false, false]).show(&mut inside, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                for (i, f) in page.forms.files.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(egui::Button::new(RichText::new(icon::X).size(11.0)).frame(false)).on_hover_text("Leave it out").clicked() {
                                gone = Some(i);
                            }
                            let name = f.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(RichText::new(name).size(12.0)).truncate()));
                        });
                    });
                }
            });
            if let Some(i) = gone {
                page.forms.files.remove(i);
            }
        }
        let w = ui.available_width();
        if wide(ui, w, "Add Files…", "") {
            page.asks.push(Ask::BatchFiles);
        }

        let ui = &mut cols[1];
        heading(ui, "Do this to each");
        let mut forget = None;
        for (step, on) in &mut page.forms.steps {
            on_off(ui, &format!("{}  {}", STEP_GLYPHS[*step], deeds::STEPS[*step]), "", on);
        }
        if page.forms.list().contains(&3) {
            field(ui, "Made for", 62.0, |ui| target(ui, "batch_target", &mut page.doc.target));
        }
        if page.forms.list().contains(&5) {
            format(ui, &mut page.forms.format);
            quality(ui, &mut page.forms);
        }
        let lists = ui.button(RichText::new(format!("My Lists  {}", icon::CARET_DOWN)).size(12.5)).on_hover_text("Keep these steps and use them again");
        egui::Popup::menu(&lists).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_width(200.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            let all = page.engine.shelf.batches.clone();
            for (i, (name, steps)) in all.iter().enumerate() {
                let r = row(ui, icon::LIST_CHECKS, name, if *steps == page.forms.list() { icon::CHECK } else { "" });
                egui::Popup::context_menu(&r).show(|ui| {
                    if row(ui, icon::TRASH, "Remove", "").clicked() {
                        forget = Some(i);
                    }
                });
                if r.on_hover_text("Right-click to remove").clicked() {
                    page.forms.use_list(steps);
                }
            }
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut page.forms.list_name).hint_text("Name this list").desired_width(ui.available_width() - 34.0));
                let name = page.forms.list_name.trim().to_string();
                if ui.add_enabled(!name.is_empty(), egui::Button::new(icon::FLOPPY_DISK)).on_hover_text("Keep this list").clicked() {
                    page.engine.shelf.batches.retain(|b| b.0 != name);
                    page.engine.shelf.batches.push((name, page.forms.list()));
                    page.forms.list_name.clear();
                    page.save_shelf();
                }
            });
        });
        if let Some(i) = forget {
            page.engine.shelf.batches.remove(i);
            page.save_shelf();
        }
    });
    let n = page.forms.files.len();
    let busy = page.engine.jobs.iter().any(|j| j.name == "Many files at once");
    dim(ui, "The originals stay as they are.");
    if finish(ui, n > 0 && !busy && !page.forms.list().is_empty(), if busy { "Working…" } else { "Start…" }) {
        page.asks.push(Ask::BatchStart);
    }
}

fn speech(ui: &mut egui::Ui, page: &mut Page) {
    page.find_speakers();
    let voices = page.engine.speakers.clone().unwrap_or_default();
    let f = &mut page.forms;
    ui.add(egui::TextEdit::multiline(&mut f.speech).hint_text("Type what should be said").desired_rows(5).desired_width(ui.available_width()));
    ui.add_space(2.0);
    f.speaker = f.speaker.min(voices.len());
    field(ui, "Voice", 62.0, |ui| {
        let w = ui.available_width();
        let mut names = vec![("Like My Voice", "One of these voices, brought near to the pitch and tone of your voice tracks. Only do this with your own voice, or with permission")];
        names.extend(voices.iter().map(|v| (v.name.as_str(), v.about.as_str())));
        if let Some(i) = list(ui, "speech_voice", w, Some(f.speaker), &names) {
            f.speaker = i;
        }
    });
    field(ui, "Mood", 62.0, |ui| pick(ui, "speech_mood", &mut f.mood, &speech::MOODS));
    slide(ui, "Speed", &mut f.speed, 50.0..=200.0, 100.0, "%");
    if page.engine.speakers.is_some() && voices.is_empty() {
        dim(ui, "This computer has no voices. Windows adds them under Time & language, Speech.");
    }
    let ready = !page.forms.speech.trim().is_empty() && !voices.is_empty();
    let key = "speech";
    let hearing = page.engine.listening.as_deref() == Some(key);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (make, hear) = ui.add_enabled_ui(ready, |ui| (accent_button(ui, "Make Voice"), ui.add(egui::Button::new(if hearing { "Stop" } else { "Listen" }).min_size(vec2(64.0, 26.0))).clicked())).inner;
            let f = &page.forms;
            let (text, mood, speed) = (f.speech.trim().to_string(), f.mood, f.speed);
            let who = f.speaker.checked_sub(1).and_then(|i| voices.get(i).cloned());
            if make || hear {
                let mine: Vec<String> = if who.is_none() { page.voice_files() } else { Vec::new() };
                if who.is_none() && mine.is_empty() {
                    page.said = "Add a recording of your voice first".into();
                } else if hear {
                    page.listen(key, move |w| {
                        let (who, me) = who_says(who, &mine)?;
                        let s = speech::speak(&text, &who, mood, speed, me.as_ref(), w)?;
                        let path = std::env::temp_dir().join(format!("halos-listen-{}.wav", Id::new().0));
                        halos_audio::wav::save(&path, &s.sound, halos_audio::wav::Bits::I24)?;
                        let p = store().media_now(&path.to_string_lossy());
                        let _ = std::fs::remove_file(&path);
                        p
                    });
                } else {
                    let at = page.playhead;
                    let track = page.doc.tracks.get(page.track).filter(|t| t.kind == Kind::Voice && !t.group && !t.locked).map(|t| t.id);
                    page.start("Text to voice", false, move |_| {
                        let (who, me) = who_says(who, &mine)?;
                        Ok(Box::new(move |p| {
                            p.deed(Deed::Speak { text, who, mood, speed, me, at, track });
                            Ok(String::new())
                        }))
                    });
                    page.window = None;
                }
            }
        });
    });
}

/// The picked voice, or the one nearest to the recordings and what was learned from them.
fn who_says(who: Option<speech::Speaker>, mine: &[String]) -> Result<(speech::Speaker, Option<speech::Learned>), String> {
    if let Some(w) = who {
        return Ok((w, None));
    }
    deeds::my_voice(mine).map(|(who, me)| (who, Some(me)))
}

impl Page {
    /// The files on the voice tracks, for what learns from them.
    pub fn voice_files(&self) -> Vec<String> {
        deeds::voice_files(&self.doc, &self.files())
    }

    pub fn look_for_plugins(&mut self) {
        use halos_audio::plugins;
        let mut dirs = plugins::folders();
        dirs.extend(self.engine.shelf.plugin_folders.iter().map(PathBuf::from));
        self.start("Look for plug-ins", false, move |w| {
            let (found, bad) = plugins::look_all(&dirs, w)?;
            Ok(Box::new(move |p| {
                let n = found.len();
                p.engine.shelf.plugins = found;
                p.save_shelf();
                Ok(match (n, bad.len()) {
                    (0, 0) => "No plug-ins in these folders".into(),
                    (n, 0) => format!("Found {n} {}", if n == 1 { "plug-in" } else { "plug-ins" }),
                    (n, _) => format!("Found {n}. Not {}", bad.join("; ")),
                })
            }))
        });
    }
}

fn silence(ui: &mut egui::Ui, page: &mut Page) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 84.0), Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::same(8), theme::BG);
    let mut text = "Pick a sound first".to_string();
    let one = page.one_to_work_on().and_then(|id| page.doc.find(id)).map(|(t, k)| (page.doc.tracks[t].sounds[k].clone(), tint(page.doc.tracks[t].tint())));
    if let Some((s, color)) = one {
        match page.pcm(s.media) {
            Ok(p) => {
                let f = &page.forms;
                let cuts = deeds::silent(&s, &p, f.below, f.longer as f64, f.keep as f64);
                let b = r.shrink2(vec2(6.0, 6.0));
                let per = s.len / b.width() as f64;
                wave(ui.painter(), b, color, |x| p.peak_between(s.source_at(s.start + x as f64 * per), s.source_at(s.start + (x + 1.0) as f64 * per)));
                for (a, z) in &cuts {
                    let c = Rect::from_min_max(pos2(b.left() + ((a - s.start) / per) as f32, r.top()), pos2(b.left() + ((z - s.start) / per) as f32, r.bottom()));
                    ui.painter().rect_filled(c, CornerRadius::same(3), theme::ACCENT.gamma_multiply(0.35));
                }
                let saved: f64 = cuts.iter().map(|(a, z)| z - a).sum();
                text = format!("{} silent {}, {saved:.1} s shorter", cuts.len(), if cuts.len() == 1 { "part" } else { "parts" });
                let n = page.sounds.len();
                if n > 1 {
                    text = format!("{text}. The other {} picked are done the same way", n - 1);
                }
            }
            Err(Ok(_)) => text = "Reading it…".into(),
            Err(Err(e)) => text = e,
        }
    }
    dim(ui, text);
    let f = &mut page.forms;
    slide(ui, "Quieter", &mut f.below, -70.0..=-10.0, -38.0, " dB");
    slide(ui, "Longer", &mut f.longer, 0.1..=5.0, 0.7, " s");
    slide(ui, "Leave", &mut f.keep, 0.0..=1.0, 0.2, " s");
    if finish(ui, page.one_to_work_on().is_some(), "Remove") {
        let sounds = if page.sounds.is_empty() { page.one_to_work_on().into_iter().collect() } else { page.sounds.clone() };
        let f = &page.forms;
        page.deed(Deed::Silence { sounds, below: f.below, longer: f.longer as f64, keep: f.keep as f64 });
        page.window = None;
    }
}

fn split(ui: &mut egui::Ui, page: &mut Page) {
    let f = &mut page.forms;
    for (i, (glyph, (name, tip))) in [icon::USER_SOUND, icon::STACK, icon::USERS, icon::FILM_SLATE].into_iter().zip(split::WAYS).enumerate() {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
        let on = f.parts == i;
        ui.painter().rect_filled(r, CornerRadius::same(8), if on { theme::ACCENT_SOFT } else if resp.hovered() { theme::WIDGET_HOVER } else { theme::WIDGET });
        ui.painter().text(pos2(r.left() + 24.0, r.center().y), Align2::CENTER_CENTER, glyph, FontId::proportional(20.0), theme::TEXT);
        ui.painter().text(pos2(r.left() + 46.0, r.top() + 15.0), Align2::LEFT_CENTER, name, FontId::proportional(13.0), Color32::WHITE);
        ui.painter().text(pos2(r.left() + 46.0, r.top() + 32.0), Align2::LEFT_CENTER, tip, FontId::proportional(11.5), theme::TEXT_DIM);
        if resp.clicked() {
            f.parts = i;
        }
    }
    if f.parts == 2 {
        field(ui, "Speakers", 62.0, |ui| pick(ui, "split_people", &mut f.people, &["Find Out", "1", "2", "3", "4", "5", "6"]));
    } else {
        dim(ui, "Some of one part can still be heard in the other. The original is kept, muted.");
    }
    let one = page.one_to_work_on();
    if let Some(s) = one.and_then(|id| page.doc.sound(id)) {
        dim(ui, format!("Splits {}", s.name));
    }
    if finish(ui, one.is_some(), "Split")
        && let Some(sound) = one
    {
        page.deed(Deed::Split { sound, way: page.forms.parts, people: page.forms.people });
        page.window = None;
    }
}

fn record(ui: &mut egui::Ui, page: &mut Page) {
    let was = ui.data(|d| d.get_temp::<bool>(egui::Id::unique("audio_asked"))).unwrap_or(false);
    if !was || page.engine.inputs.is_empty() && ui.input(|i| i.pointer.any_pressed()) {
        page.devices();
        ui.data_mut(|d| d.insert_temp(egui::Id::unique("audio_asked"), true));
    }
    let all = page.engine.inputs.clone();
    let f = &mut page.forms;
    field(ui, "From", 62.0, |ui| {
        let now = match (f.both, f.input.as_str()) {
            (true, _) => "Microphone and Computer",
            (_, "") => "Microphone",
            (_, i) => i,
        }
        .to_string();
        egui::ComboBox::from_id_salt("record_input").selected_text(now).truncate().width(ui.available_width()).show_ui(ui, |ui| {
            let mut input = if f.both { "\0".to_string() } else { f.input.clone() };
            let before = input.clone();
            side::inputs(ui, &all, &mut input);
            if input != before {
                (f.input, f.both) = (input, false);
            }
            if ui.selectable_label(f.both, "Microphone and Computer").on_hover_text("Each on its own track").clicked() {
                (f.input, f.both) = (String::new(), true);
            }
        });
    });
    // How loud it comes in, with the part to aim for.
    let (level, over) = page.engine.ear_level;
    let db = 20.0 * level[0].max(level[1]).max(1e-4).log10();
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
    let bar = Rect::from_center_size(r.center(), vec2(r.width(), 6.0));
    let x = |db: f32| bar.left() + (db.clamp(-60.0, 0.0) + 60.0) / 60.0 * bar.width();
    ui.painter().rect_filled(bar, CornerRadius::same(3), theme::BG);
    ui.painter().rect_filled(bar.with_max_x(x(db)), CornerRadius::same(3), if over { theme::ACCENT } else if db > -6.0 { theme::CARE } else { theme::GOOD });
    ui.painter().rect_stroke(Rect::from_min_max(pos2(x(-18.0), bar.top() - 3.0), pos2(x(-6.0), bar.bottom() + 3.0)), CornerRadius::same(3), Stroke::new(1.0, theme::TEXT_DIM), StrokeKind::Inside);
    slide(ui, "Input", &mut page.forms.gain, -20.0..=20.0, 0.0, " dB");
    let hint = if !page.engine.ear_error.is_empty() { page.engine.ear_error.as_str() } else if over { "Too loud: turn it down or move back" } else { "Speak: the green should end inside the box" };
    ui.label(RichText::new(hint).size(11.5).color(if over { theme::CARE } else { theme::TEXT_DIM }));
    let f = &mut page.forms;
    field(ui, "Record", 62.0, |ui| {
        let w = ui.available_width();
        if let Some(i) = list(ui, "record_channels", w, Some(f.channels), &[("Mono", "One microphone"), ("Stereo", "Left and right"), ("Two People", "One microphone each (left and right), on two tracks")]) {
            f.channels = i;
        }
    });
    on_off(ui, "Hear yourself", "Use headphones, or it will howl", &mut f.listen);
    on_off(ui, "Clean the voice while recording", "The noise goes as you speak; the original is kept", &mut f.clean);
    on_off(ui, "Count in", "Counts one bar before it starts", &mut page.count_in);
    more(ui, "record_more", |ui| {
        slide(ui, "Play First", &mut f.lead, 0.0..=10.0, 2.0, " s");
        on_off(ui, "Only the picked part", "Starts and stops by itself (punch in)", &mut f.punch);
        on_off(ui, "Again and again", "The picked part repeats, and every round is kept as a take", &mut f.again);
        field(ui, "Depth", 62.0, |ui| pick(ui, "record_bits", &mut f.record_bits, &save::BITS.map(|b| b.0)));
    });
    ui.add_space(4.0);
    let w = ui.available_width();
    if wide(ui, w, &format!("{}  Open the Script", icon::TEXT_ALIGN_LEFT), "Read from the screen while recording") {
        page.window = Some(Window::Script);
    }
    let test = match page.trial() {
        Some(at) => format!("Recording… {:.0}", 5.0 - at * 5.0),
        None => "Test the Microphone".into(),
    };
    if wide(ui, w, &test, "Records five seconds and plays them back") && page.trial().is_none() {
        page.try_microphone();
    }
    let on = page.recording();
    if finish(ui, true, if on { "Stop" } else { "Record" }) {
        page.record(None);
    }
}

fn script(ui: &mut egui::Ui, page: &mut Page) {
    // It moves along once what is said is kept.
    let running = page.engine.taking.as_ref().is_some_and(|t| page.playhead >= t.at);
    let on = page.recording();
    let f = &mut page.forms;
    if on {
        if running {
            // 100% is about 300 words a minute at the usual width.
            f.rolled += ui.input(|i| i.stable_dt).min(0.1) * f.scroll / 100.0 * f.size * 1.3 * 0.9;
        }
        let font = FontId::proportional(f.size);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 260.0), Sense::hover());
        let g = ui.painter().layout(f.script.clone(), font, Color32::WHITE, r.width() - 24.0);
        f.rolled = f.rolled.min((g.size().y - 60.0).max(0.0));
        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
        p.rect_filled(r, CornerRadius::same(8), theme::BG);
        // Read near the top, where the camera is.
        let y = r.top() + 60.0;
        p.galley(pos2(r.left() + 16.0, y - f.rolled), g, Color32::WHITE);
        p.text(pos2(r.left() + 7.0, y + f.size * 0.6), Align2::CENTER_CENTER, icon::CARET_RIGHT, FontId::proportional(13.0), theme::ACCENT_TEXT);
    } else {
        f.rolled = 0.0;
        egui::ScrollArea::vertical().id_salt("audio_script").max_height(260.0).show(ui, |ui| {
            ui.add(egui::TextEdit::multiline(&mut f.script).font(FontId::proportional(f.size)).hint_text("Type or paste what to read").desired_rows(6).desired_width(ui.available_width()));
        });
    }
    slide(ui, "Text Size", &mut f.size, 14.0..=60.0, 26.0, "");
    slide(ui, "Speed", &mut f.scroll, 0.0..=100.0, 40.0, "%");
    if finish(ui, true, if on { "Stop" } else { "Record" }) {
        page.record(None);
    }
}

fn plugins(ui: &mut egui::Ui, page: &mut Page) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 170.0), Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::same(8), theme::BG);
    if page.engine.shelf.plugins.is_empty() {
        ui.painter().text(r.center() - vec2(0.0, 14.0), Align2::CENTER_CENTER, icon::PLUGS_CONNECTED, FontId::proportional(28.0), theme::TEXT_DIM);
        ui.painter().text(r.center() + vec2(0.0, 16.0), Align2::CENTER_CENTER, "No plug-ins yet", FontId::proportional(12.5), theme::TEXT_DIM);
    } else {
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink(8.0)));
        egui::ScrollArea::vertical().id_salt("plugin_list").auto_shrink([false, false]).show(&mut inside, |ui| {
            for p in &page.engine.shelf.plugins {
                let kind = if p.path.to_lowercase().ends_with(".clap") { "CLAP" } else { "VST3" };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&p.name).size(12.5)).on_hover_text(&p.path);
                    dim(ui, format!("{kind}, {} controls", p.controls.len()));
                });
            }
        });
    }
    dim(ui, "Effects made by others, as VST3 or CLAP. They appear in the list of effects.");
    let mut gone = None;
    for (i, d) in page.engine.shelf.plugin_folders.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(egui::Button::new(RichText::new(icon::X).size(11.0)).frame(false)).on_hover_text("Don't look here").clicked() {
                    gone = Some(i);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(RichText::new(format!("{}  {d}", icon::FOLDER)).size(12.0).color(theme::TEXT_DIM)).truncate()));
            });
        });
    }
    if let Some(i) = gone {
        page.engine.shelf.plugin_folders.remove(i);
        page.save_shelf();
    }
    ui.add_space(2.0);
    let w = ui.available_width();
    if wide(ui, w, "Add a Folder…", "Where else to look for them") {
        page.asks.push(Ask::PluginFolder);
    }
    if finish(ui, !page.engine.jobs.iter().any(|j| j.name == "Look for plug-ins"), "Look for Plug-ins") {
        page.look_for_plugins();
    }
}

/// The video's picture at the playhead, to fit sound to it.
pub fn picture(ui: &mut egui::Ui, ed: &mut Editor, area: Rect) {
    let mut open = true;
    let at = ed.audio_page.playhead;
    let time = ed.audio_page.time(at);
    let level = ed.audio_page.loudness();
    egui::Window::new("Picture").id(egui::Id::unique("audio_picture")).open(&mut open).collapsible(false).auto_sized().default_pos(area.left_bottom() + vec2(14.0, -230.0)).constrain_to(area).show(ui.ctx(), |ui| {
        let seq = &ed.project.sequences[0];
        let (w, h) = (seq.width as f32, seq.height as f32);
        let k = (272.0 / w).min(230.0 / h);
        let (r, _) = ui.allocate_exact_size(vec2(w * k, h * k), Sense::hover());
        // The video edit's picture where this playhead is, whatever the edit itself shows.
        let frame = seq.rate.seconds_to_frames(at) as f64;
        let was = (std::mem::replace(&mut ed.playhead, frame), std::mem::replace(&mut ed.seq_index, 0));
        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
        super::canvas::paint_frame(&p, r, ed);
        (ed.playhead, ed.seq_index) = was;
        let ink = Color32::from_gray(225);
        p.rect_filled(Rect::from_min_max(r.left_bottom() + vec2(4.0, -20.0), r.left_bottom() + vec2(78.0, -4.0)), CornerRadius::same(4), Color32::from_black_alpha(150));
        p.text(r.left_bottom() + vec2(8.0, -5.0), Align2::LEFT_BOTTOM, time, FontId::monospace(12.0), ink);
        side::meter(&p, Rect::from_min_max(pos2(r.right() - 10.0, r.top() + 8.0), pos2(r.right() - 6.0, r.bottom() - 8.0)), level[0].max(level[1]));
    });
    ed.audio_page.picture = open;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_list_of_steps_comes_back_in_its_order() {
        let mut f = Forms::default();
        assert_eq!(f.list(), [0, 1, 3]);
        f.use_list(&[4, 0]);
        assert_eq!((f.list(), f.steps.len()), (vec![4, 0], 6));
        f.add_files(vec!["a.wav".into(), "a.wav".into()]);
        assert_eq!(f.files.len(), 1);
    }
}
