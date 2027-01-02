//! The Audio Edit workspace: tracks across the whole page, with the same floating bars as
//! Animation around them. The page works on the project's own sound edit
//! (`halos_core::sound`); what is heard, recorded and worked out runs in `audio_desk`, the
//! tracks are in `audio_lanes`, and what the menus and keys do is in `audio_act`.
//!
//! What a beginner needs is always out: play, record, the tracks, a few tools, and the Voice
//! card (`audio_voice`) that takes noise away, betters a voice or changes how it sounds. The
//! rest of a full audio editor is one step away, never all at once: menus with parts,
//! dropdowns, folds (`More`), the panel at the bottom with its tabs
//! (`audio_panels`), the windows (`audio_windows`), the effects with their graphs and the
//! volume lines.

use egui::{Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, RichText, Sense, Stroke, pos2, vec2};
use egui_phosphor::regular as icon;
use halos_core::sound::*;
use halos_core::sound_fx::{SHAPES, bend};
use halos_core::{Id, MediaItem};

use super::anim_tasks::{menu_scroll, pill, row};
use super::animation::{TRAY_GAP, TRAY_H, bar_frame, divider, menu_button, round_button, spring};
use super::audio_act::{self as act, Area};
use super::audio_desk::{self as desk, Engine};
use super::audio_lanes::{Grab, Scale, lanes};
use super::audio_panels::{self as panels, Desk, PANEL_H, Panel};
use super::audio_side as side;
use super::audio_voice::list;
use super::audio_windows::{self as windows, Forms, Window};
use crate::app::Editor;
use crate::keymap::Action;
use crate::theme;

/// The strip the bars at the top float in, the ruler, and a track's header.
pub const BARS_H: f32 = 60.0;
pub const RULER_H: f32 = 36.0;
pub const HEADER_W: f32 = 184.0;
pub const GAP: f32 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Select,
    Range,
    Cut,
    Fade,
    Volume,
    Stretch,
    Erase,
}

const TOOLS: [(Tool, &str, &str); 7] = [
    (Tool::Select, icon::CURSOR, "Select and move  (V)"),
    (Tool::Range, icon::SELECTION, "Pick a part: drag over the tracks"),
    (Tool::Cut, icon::SCISSORS, "Cut a sound in two  (B)"),
    (Tool::Fade, icon::TREND_UP, "Fade: drag into a sound from its start or end"),
    (Tool::Volume, icon::LINE_SEGMENTS, "Volume line: click to add a point, right-click to remove it"),
    (Tool::Stretch, icon::ARROWS_HORIZONTAL, "Stretch: longer or shorter, same pitch"),
    (Tool::Erase, icon::ERASER, "Silence: drag over what to remove"),
];

/// How the time is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clock {
    Time,
    Frames,
    Bars,
    Samples,
}

/// What the card at the right shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The easy voice controls; tracks that aren't voices show their track or sound.
    Voice,
    Track,
    Sound,
}

pub struct Page {
    /// The project's sound edit and its files, while the page works on them ([`desk::with`]).
    pub doc: SoundEdit,
    pub media: Vec<MediaItem>,
    /// The media folder new files go into, and the frames per second of the video.
    pub folder: String,
    pub fps: f64,
    /// The track in use, and the sounds picked: the first is the one the card shows.
    pub track: usize,
    pub sounds: Vec<Id>,
    pub tool: Tool,
    /// The part picked with the Range tool, in seconds, and the tracks it is over (none =
    /// all).
    pub range: Option<(f64, f64)>,
    pub span: Vec<usize>,
    /// What is picked in the pitches of a sound.
    pub area: Option<Area>,
    pub playhead: f64,
    /// 1 shows it all; the first second on screen; how many seconds "all" is.
    pub zoom: f64,
    pub from: f64,
    pub room: f64,
    /// It showed all before what is dragged now made more room.
    pub whole: bool,
    /// How tall the tracks are: 1 fills the page.
    pub tall: f32,
    /// Where the first track is on screen, and the height of each.
    pub rows: (f32, f32),
    pub scale: Option<Scale>,
    pub grab: Option<Grab>,
    /// Where what is dragged stops, shown while it is dragged.
    pub snapped: Option<f64>,
    /// The playhead is being dragged.
    pub scrub: bool,
    /// Markers show on the ruler; the page moves along while playing.
    pub marks: bool,
    pub follow: bool,
    pub looped: bool,
    pub snap: bool,
    pub ripple: bool,
    /// The panel open at the bottom.
    pub panel: Option<Panel>,
    pub desk: Desk,
    pub window: Option<Window>,
    pub forms: Forms,
    /// The video's picture, in a small window.
    pub picture: bool,
    pub tray: bool,
    pub spectrum: bool,
    pub card: bool,
    pub side: Side,
    /// Which part of the Voice card shows its finer controls.
    pub voice_part: Option<usize>,
    /// What the Advance Voice Changer is set to.
    pub changer: super::audio_voice::Changer,
    pub more: bool,
    /// The effect being changed: where, and its place in the rack.
    pub effect: Option<(Rack, usize)>,
    /// The equalizer's picked band.
    pub band: usize,
    pub clock: Clock,
    pub metronome: bool,
    pub count_in: bool,
    /// What the volume tool's line changes, and how it is written while playing.
    pub line_of: LineOf,
    pub line_mode: usize,
    /// The tool for picking in the spectrum, in [`MENDS`].
    pub mend: usize,
    /// A track to delete once everything is drawn.
    pub trash: Option<usize>,
    /// A track or sound that is getting another name.
    pub rename: Option<(Id, String)>,
    /// What was copied: (track, sound), its times from 0.
    pub copied: Vec<(usize, Sound)>,
    /// When the tempo was tapped.
    pub taps: Vec<f64>,
    pub engine: Engine,
    pub asks: Vec<desk::Ask>,
    /// What the next step is called (else it is told by what changed).
    pub step: String,
    /// The project has to be saved.
    pub dirty: bool,
    /// For the status bar.
    pub said: String,
}

impl Default for Page {
    fn default() -> Self {
        Page {
            doc: SoundEdit::default(),
            media: Vec::new(),
            folder: String::new(),
            fps: 30.0,
            track: 0,
            sounds: Vec::new(),
            tool: Tool::Select,
            range: None,
            span: Vec::new(),
            area: None,
            playhead: 0.0,
            zoom: 1.0,
            from: 0.0,
            room: 20.0,
            whole: false,
            tall: 1.0,
            rows: (0.0, 1.0),
            scale: None,
            grab: None,
            snapped: None,
            scrub: false,
            marks: true,
            follow: true,
            looped: false,
            snap: true,
            ripple: false,
            panel: None,
            desk: Desk::default(),
            window: None,
            forms: Forms::default(),
            picture: false,
            tray: true,
            spectrum: false,
            card: true,
            side: Side::Voice,
            voice_part: Some(0),
            changer: Default::default(),
            more: false,
            effect: None,
            band: 3,
            clock: Clock::Time,
            metronome: false,
            count_in: true,
            line_of: LineOf::Volume,
            line_mode: 0,
            mend: 0,
            trash: None,
            rename: None,
            copied: Vec::new(),
            taps: Vec::new(),
            engine: Engine::default(),
            asks: Vec::new(),
            step: String::new(),
            dirty: false,
            said: String::new(),
        }
    }
}

impl Page {
    pub fn add_track(&mut self, name: &str, kind: Kind) {
        let i = self.doc.add_track(name, kind);
        self.pick(i, None);
    }

    pub fn pick(&mut self, track: usize, sound: Option<Id>) {
        self.track = track;
        self.sounds = sound.into_iter().collect();
        // The Voice card stays out while going from voice to voice.
        if self.side != Side::Voice {
            self.side = if sound.is_some() { Side::Sound } else { Side::Track };
        }
        if self.effect.is_some_and(|(r, _)| r != Rack::Track(track)) {
            self.effect = None;
        }
    }

    /// The first picked sound.
    pub fn one(&self) -> Option<Id> {
        self.sounds.first().copied()
    }

    pub fn picked(&self) -> Option<&Sound> {
        self.one().and_then(|id| self.doc.sound(id))
    }

    /// What the card has to show: the voice only for a voice, a sound only if one is picked.
    pub fn shown(&self) -> Side {
        let voice = self.doc.tracks.get(self.track).is_some_and(|t| t.kind == Kind::Voice && !t.group);
        match self.side {
            Side::Voice if voice => Side::Voice,
            Side::Voice | Side::Sound if !self.sounds.is_empty() => Side::Sound,
            _ => Side::Track,
        }
    }

    /// Opens the easy voice controls, on the voice in use or else the first one.
    pub fn open_voice(&mut self) {
        let voice = |t: &SoundTrack| t.kind == Kind::Voice && !t.group;
        if !self.doc.tracks.get(self.track).is_some_and(voice) {
            match self.doc.tracks.iter().position(voice) {
                Some(i) => self.pick(i, None),
                None => return self.said = "Add a voice first".into(),
            }
        }
        (self.card, self.side) = (true, Side::Voice);
    }

    /// Opens a panel at the bottom. Only the library works without any sounds.
    pub fn open_panel(&mut self, panel: Panel) {
        if self.doc.tracks.is_empty() && panel != Panel::Library {
            self.said = "Add a sound first".into();
        } else {
            self.panel = Some(panel);
        }
    }

    pub fn length(&self) -> f64 {
        self.doc.length()
    }

    /// Whether a track is heard: not muted, and no other one plays alone.
    pub fn heard(&self, track: usize) -> bool {
        self.doc.heard(track)
    }

    pub fn time(&self, t: f64) -> String {
        let t = t.max(0.0);
        // 12.4 is a hair less in binary; it still reads 12.40.
        let shown = t + 0.0005;
        let (m, s) = (shown as u64 / 60, shown as u64 % 60);
        let m = if m >= 60 { format!("{}:{:02}", m / 60, m % 60) } else { format!("{m:02}") };
        match self.clock {
            Clock::Time => format!("{m}:{s:02}.{:02}", (shown.fract() * 100.0) as u32),
            Clock::Frames => format!("{m}:{s:02}:{:02}", (shown.fract() * self.fps) as u32),
            Clock::Bars => {
                let beat = t * self.doc.tempo as f64 / 60.0 + 1e-6;
                format!("{}.{}.{:02}", beat as u64 / 4 + 1, beat as u64 % 4 + 1, (beat.fract() * 100.0) as u32)
            }
            Clock::Samples => format!("{}", (t * 48000.0).round() as u64),
        }
    }
}

/// Runs a shortcut or menu item here. False for the ones that are about the whole project;
/// the rest never reach the video edit behind this page.
pub fn run(ed: &mut Editor, action: Action) -> bool {
    if matches!(action, Action::NewProject | Action::OpenProject | Action::SaveProject | Action::SaveProjectAs | Action::ExportVideo | Action::ShowShortcuts) {
        return false;
    }
    desk::with(ed, |page| page.key(action));
    act::answer(ed);
    true
}

pub fn show(ui: &mut egui::Ui, ed: &mut Editor) {
    // The video edit's sound would play over this one's.
    ed.playing = false;
    let ctx = ui.ctx().clone();
    desk::tick(&ctx, ed, true);
    let full = ui.available_rect_before_wrap();
    ui.allocate_rect(full, Sense::hover());
    let picture = desk::with(ed, |page| {
        page.draw(ui, full);
        page.settle(&ctx);
        page.picture
    });
    if picture {
        windows::picture(ui, ed, full);
    }
    act::answer(ed);
}

impl Page {
    fn draw(&mut self, ui: &mut egui::Ui, full: Rect) {
        self.tidy();
        if !self.spectrum {
            self.drop_pictures();
            self.area = None;
        }
        act::drops(ui, self, full);
        let panel = self.panel.filter(|p| !self.doc.tracks.is_empty() || *p == Panel::Library);
        let work = if panel.is_some() { Rect::from_min_max(full.min, pos2(full.right(), (full.bottom() - PANEL_H - GAP).max(full.top() + 120.0))) } else { full };
        if self.doc.tracks.is_empty() {
            empty(ui, self, work);
        } else {
            let right = if self.card { work.right() - side::CARD_W - 40.0 } else { work.right() - 12.0 };
            lanes(ui, self, Rect::from_min_max(pos2(work.left() + 12.0, work.top() + BARS_H), pos2(right, work.bottom())));
            side::card(ui, self, work);
            let up = spring(ui, egui::Id::unique("audio_tray_shown"), if self.tray { 1.0 } else { 0.0 });
            let middle = Rect::from_min_max(work.min, pos2(right, work.bottom()));
            if up > 0.001 {
                tray(ui, self, middle, up);
            }
            options(ui, self, middle, up);
            zoom_bar(ui, self, work);
        }
        working(ui, self, work);
        let left = top_bar(ui, self, work);
        transport(ui, self, work, left);
        if let Some(p) = panel {
            if self.wants_measure() {
                self.measure_soon();
            }
            panels::show(ui, self, p, Rect::from_min_max(pos2(full.left(), full.bottom() - PANEL_H), full.max));
        }
        windows::show(ui, self, full);
        if let Some(i) = self.trash.take() {
            self.doc.remove_track(i);
            (self.effect, self.sounds) = (None, Vec::new());
            self.tidy();
        }
    }
}

/// What is being worked out, with how far it is, at the lower left.
fn working(ui: &mut egui::Ui, page: &mut Page, work: Rect) {
    let mut jobs: Vec<(String, f32, Option<usize>)> = page.engine.jobs.iter().enumerate().filter(|(_, j)| !j.quiet).map(|(i, j)| (j.name.clone(), j.work.progress.get(), Some(i))).collect();
    if jobs.is_empty()
        && let Some((n, at)) = halos_audio::pcm::store().busy()
        && page.doc.media().iter().any(|m| page.pcm(*m).is_err_and(|e| e.is_ok()))
    {
        jobs.push((if n == 1 { "Reading a sound".into() } else { format!("Reading {n} sounds") }, at, None));
    }
    // One AI model works at a time.
    if let Some(w) = halos_encore::waiting()
        && let Some(j) = jobs.iter_mut().find(|j| j.0 == "Change the voice" || j.0 == "Write down the words")
    {
        j.0 = w;
    }
    if jobs.is_empty() {
        return;
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
    egui::Area::new(egui::Id::unique("audio_working")).order(egui::Order::Middle).pivot(Align2::LEFT_BOTTOM).fixed_pos(pos2(work.left() + 12.0, work.bottom() - 12.0)).show(ui.ctx(), |ui| {
        egui::Frame::new().fill(theme::PANEL).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
            ui.set_width(HEADER_W - 20.0);
            ui.spacing_mut().item_spacing.y = 3.0;
            for (name, at, job) in jobs {
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(RichText::new(name).size(12.0)).truncate());
                    if let Some(i) = job {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(egui::Button::new(RichText::new(icon::X).size(11.0)).frame(false)).on_hover_text("Stop").clicked()
                                && let Some(j) = page.engine.jobs.get(i)
                            {
                                j.work.stop();
                            }
                        });
                    }
                });
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 3.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(1), theme::BG);
                ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(r.width() * at.clamp(0.02, 1.0), 3.0)), CornerRadius::same(1), theme::ON);
            }
        });
    });
}

/// Nothing here yet: the three ways to start.
fn empty(ui: &mut egui::Ui, page: &mut Page, work: Rect) {
    let area = Rect::from_center_size(work.center(), vec2(420.0, 190.0));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(Layout::top_down(Align::Center)));
    ui.label(RichText::new(icon::WAVEFORM).size(38.0).color(theme::TEXT_DIM));
    ui.add_space(4.0);
    ui.label(RichText::new("Drop a sound here").size(19.0));
    ui.label(RichText::new("or start with one of these").color(theme::TEXT_DIM));
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        let w = 122.0;
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add_space((ui.available_width() - w * 3.0 - 16.0) / 2.0);
        for (glyph, name) in [(icon::DOWNLOAD_SIMPLE, "Import"), (icon::RECORD, "Record"), (icon::CHAT_TEXT, "Text to Voice")] {
            if ui.add(egui::Button::new(format!("{glyph}  {name}")).min_size(vec2(w, 34.0))).clicked() {
                match name {
                    "Record" => page.window = Some(Window::Record),
                    "Text to Voice" => page.window = Some(Window::Speech),
                    _ => page.asks.push(desk::Ask::Import { at: 0.0, track: None }),
                }
            }
        }
    });
}

// ---------------------------------------------------------------------------------
// Bars at the top

/// Returns where the bar ends.
fn top_bar(ui: &mut egui::Ui, page: &mut Page, work: Rect) -> f32 {
    egui::Area::new(egui::Id::unique("audio_top_bar")).order(egui::Order::Middle).fixed_pos(work.min + vec2(12.0, 12.0)).show(ui.ctx(), |ui| {
        bar_frame().show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                let r = round_button(ui, icon::WRENCH, false).on_hover_text("Actions: add, edit, save");
                egui::Popup::menu(&r).gap(10.0).show(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    menu_scroll(work).show(ui, |ui| side::actions_menu(ui, page));
                });
                let r = round_button(ui, icon::MAGIC_WAND, false).on_hover_text("Fix and improve: noise, voice, loudness, split");
                egui::Popup::menu(&r).gap(10.0).show(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    menu_scroll(work).show(ui, |ui| side::fix_menu(ui, page));
                });
                // The way to clean and change a voice, by name where there is room.
                let on = page.card && page.shown() == Side::Voice && !page.doc.tracks.is_empty();
                if voice_button(ui, on, work.width() > 1250.0).on_hover_text("Your voice: remove noise, better quality, another sound").clicked() {
                    if on { page.side = if !page.sounds.is_empty() { Side::Sound } else { Side::Track } } else { page.open_voice() }
                }
                divider(ui);
                let open = page.panel.is_some();
                if round_button(ui, icon::FADERS, open).on_hover_text(if open { "Hide the panel" } else { "Mixer, text, takes, pitch, markers and more" }).clicked() {
                    if open { page.panel = None } else { page.open_panel(Panel::Mixer) }
                }
                divider(ui);
                let (back, on) = (page.engine.steps.can_undo() || page.unkept(), page.engine.steps.can_redo());
                if ui.add_enabled_ui(back, |ui| round_button(ui, icon::ARROW_U_UP_LEFT, false)).inner.on_hover_text("Undo  (Ctrl+Z)").clicked() {
                    page.undo();
                }
                if ui.add_enabled_ui(on, |ui| round_button(ui, icon::ARROW_U_UP_RIGHT, false)).inner.on_hover_text("Redo  (Ctrl+Y)").clicked() {
                    page.redo();
                }
            });
        });
    })
    .response
    .rect
    .right()
}

fn voice_button(ui: &mut egui::Ui, on: bool, named: bool) -> egui::Response {
    let ink = if on { theme::ON_INK } else { theme::TEXT };
    let text = ui.painter().layout_no_wrap("Voice".into(), FontId::proportional(13.0), ink);
    let (r, resp) = ui.allocate_exact_size(vec2(if named { text.size().x + 42.0 } else { 32.0 }, 32.0), Sense::click());
    let fill = if on { theme::ON } else if resp.hovered() { theme::WIDGET_HOVER } else { theme::WIDGET };
    ui.painter().rect_filled(r.shrink(1.0), CornerRadius::same(15), fill);
    ui.painter().text(pos2(r.left() + 16.0, r.center().y), Align2::CENTER_CENTER, icon::USER_SOUND, FontId::proportional(17.0), ink);
    if named {
        ui.painter().galley(pos2(r.left() + 29.0, r.center().y - text.size().y / 2.0), text, ink);
    }
    resp
}

/// Play, record and the time, in the middle over the tracks.
fn transport(ui: &mut egui::Ui, page: &mut Page, work: Rect, left: f32) {
    let id = egui::Id::unique("audio_transport_width");
    let w = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(330.0);
    let right = if page.card && !page.doc.tracks.is_empty() { work.right() - side::CARD_W - 40.0 } else { work.right() };
    let x = ((work.left() + right - w) / 2.0).max(left + 12.0);
    let r = egui::Area::new(egui::Id::unique("audio_transport")).order(egui::Order::Middle).fixed_pos(pos2(x, work.top() + 12.0)).show(ui.ctx(), |ui| {
        bar_frame().show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                if round_button(ui, icon::SKIP_BACK, false).on_hover_text("To the start  (Home)").clicked() {
                    page.go(0.0);
                }
                let playing = page.playing();
                if round_button(ui, if playing { icon::PAUSE } else { icon::PLAY }, false).on_hover_text(if playing { "Stop  (Space)" } else { "Play  (Space)" }).clicked() {
                    page.toggle_play();
                }
                let recording = page.recording();
                if record_button(ui, recording).on_hover_text(if recording { "Stop recording  (Space)" } else { "Record on the tracks that are ready  (their red dot)" }).clicked() {
                    page.record(None);
                }
                if ui.add(egui::Button::new(RichText::new(icon::CARET_DOWN).size(11.0).color(theme::TEXT_DIM)).frame(false).min_size(vec2(16.0, 32.0))).on_hover_text("Microphone, count in, takes").clicked() {
                    page.window = if page.window == Some(Window::Record) { None } else { Some(Window::Record) };
                }
                if round_button(ui, icon::REPEAT, page.looped).on_hover_text("Repeat the picked part").clicked() {
                    page.looped = !page.looped;
                    if page.playing() && !page.recording() {
                        page.go(page.playhead);
                    }
                }
                divider(ui);
                let text = RichText::new(page.time(page.playhead)).monospace().size(17.0).color(if page.recording() { theme::ACCENT_TEXT } else { Color32::WHITE });
                let time = ui.add(egui::Button::new(text).frame(false).min_size(vec2(94.0, 32.0))).on_hover_text("Time, tempo and metronome");
                egui::Popup::menu(&time).gap(10.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| side::time_menu(ui, page));
            });
        });
    });
    ui.data_mut(|d| d.insert_temp(id, r.response.rect.width()));
}

fn record_button(ui: &mut egui::Ui, on: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    if resp.hovered() {
        ui.painter().circle_filled(r.center(), 15.0, theme::WIDGET_HOVER);
    }
    ui.painter().circle_stroke(r.center(), 9.0, Stroke::new(1.4, theme::TEXT));
    if on {
        ui.painter().rect_filled(Rect::from_center_size(r.center(), vec2(9.0, 9.0)), CornerRadius::same(2), theme::ACCENT);
    } else {
        ui.painter().circle_filled(r.center(), 6.0, theme::ACCENT);
    }
    resp
}

fn zoom_bar(ui: &mut egui::Ui, page: &mut Page, work: Rect) {
    egui::Area::new(egui::Id::unique("audio_zoom")).order(egui::Order::Middle).pivot(Align2::RIGHT_BOTTOM).fixed_pos(work.max - vec2(12.0, 12.0)).show(ui.ctx(), |ui| {
        bar_frame().show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.spacing_mut().slider_width = 92.0;
            ui.horizontal(|ui| {
                if round_button(ui, icon::MINUS, false).on_hover_text("Zoom out").clicked() {
                    page.zoom_by(1.0 / 1.5);
                }
                let mut z = page.zoom;
                if ui.add(egui::Slider::new(&mut z, 1.0..=page.most()).logarithmic(true).show_value(false)).on_hover_text("Zoom  (Ctrl+wheel)").changed() {
                    page.zoom_by(z / page.zoom);
                }
                if round_button(ui, icon::PLUS, false).on_hover_text("Zoom in").clicked() {
                    page.zoom_by(1.5);
                }
                if ui.add(egui::Button::new(RichText::new("Fit").size(12.0)).frame(false).min_size(vec2(30.0, 20.0))).on_hover_text("Show it all").clicked() {
                    page.zoom = 1.0;
                }
                let eye = round_button(ui, icon::EYE, false).on_hover_text("What to show: waves or pitches, track height, markers, the Tray");
                egui::Popup::menu(&eye).gap(10.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| side::view_menu(ui, page));
            });
        });
    });
}

// ---------------------------------------------------------------------------------
// The Tray

fn tray(ui: &mut egui::Ui, page: &mut Page, area: Rect, up: f32) {
    // As in Animation: the options spring out at its right end, and it stays centered.
    let (width_id, opts_id) = (egui::Id::unique("audio_tray_width"), egui::Id::unique("audio_tray_options"));
    let (width, opts_w) = ui.data(|d| (d.get_temp::<f32>(width_id), d.get_temp::<f32>(opts_id).unwrap_or(200.0)));
    let out = spring(ui, egui::Id::unique("audio_tray_spring"), if page.more { 1.0 } else { 0.0 });
    let shown = if out > 0.001 { TRAY_GAP + opts_w * out } else { 0.0 };
    let bottom = area.bottom() - 12.0 + (1.0 - up) * (TRAY_H + 16.0);
    let pos = pos2(area.center().x - (width.unwrap_or(340.0) + shown) / 2.0, bottom);
    egui::Area::new(egui::Id::unique("audio_tray")).order(egui::Order::Middle).pivot(Align2::LEFT_BOTTOM).fixed_pos(pos).constrain(false).interactable(page.tray).show(ui.ctx(), |ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(area));
        ui.set_opacity(up.clamp(0.0, 1.0));
        bar_frame().show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = TRAY_GAP;
            ui.horizontal(|ui| {
                let left = ui.min_rect().left();
                for (i, (tool, glyph, tip)) in TOOLS.into_iter().enumerate() {
                    if round_button(ui, glyph, page.tool == tool).on_hover_text(tip).clicked() {
                        page.tool = tool;
                    }
                    if i == 1 {
                        divider(ui);
                    }
                }
                divider(ui);
                if menu_button(ui, page.more, out).on_hover_text(if page.more { "Fewer options" } else { "More: snap, close gaps, crossfade" }).clicked() {
                    page.more = !page.more;
                }
                let w = ui.min_rect().right() - left + 12.0;
                if out > 0.001 {
                    let (slot, _) = ui.allocate_exact_size(vec2(opts_w * out, 32.0), Sense::hover());
                    let full = Rect::from_min_size(slot.min, vec2(1000.0, slot.height()));
                    let mut opts = ui.new_child(egui::UiBuilder::new().max_rect(full).layout(Layout::left_to_right(Align::Center)));
                    opts.set_clip_rect(slot.intersect(ui.clip_rect()));
                    opts.set_opacity((out * 1.4).clamp(0.0, 1.0) * up.clamp(0.0, 1.0));
                    opts.spacing_mut().item_spacing.x = TRAY_GAP;
                    divider(&mut opts);
                    for (glyph, on, tip) in [
                        (icon::MAGNET, &mut page.snap, "Snap to sounds, beats and markers  (S)"),
                        (icon::ARROW_LINE_LEFT, &mut page.ripple, "Close the gap when a sound is removed"),
                        (icon::INTERSECT, &mut page.doc.crossfade, "Crossfade sounds that overlap"),
                    ] {
                        if round_button(&mut opts, glyph, *on).on_hover_text(tip).clicked() {
                            *on = !*on;
                        }
                    }
                    divider(&mut opts);
                    if round_button(&mut opts, icon::FLAG, false).on_hover_text("Add a marker here").clicked() {
                        page.mark(MarkKind::Marker);
                    }
                    opts.add_space(2.0);
                    let measured = opts.min_rect().width();
                    ui.data_mut(|d| d.insert_temp(opts_id, measured));
                }
                ui.data_mut(|d| d.insert_temp(width_id, w));
            });
        });
    });
}

/// How a line is written while it plays.
const WRITES: [(&str, &str); 4] = [("Play", "Follows the line"), ("Touch", "Writes while you hold a slider, then goes back"), ("Latch", "Writes from when you move a slider until it stops"), ("Write", "Writes over everything")];
/// What a stretched sound is, so it stays clean: name, what it does.
pub const STRETCHES: [(&str, &str); 4] = [("Voice", "Keeps the voice natural"), ("Music", "Keeps chords clean"), ("Drums", "Keeps the hits sharp"), ("Tape", "The pitch changes too")];
pub const MENDS: [(&str, &str, &str); 4] = [(icon::SELECTION, "Box", "Pick a time and a range of pitch"), (icon::LASSO, "Lasso", "Draw around a noise"), (icon::PAINT_BRUSH, "Brush", "Paint over a noise"), (icon::MAGIC_WAND, "Same Sound", "Click a noise; every one like it is picked")];

/// What a line changes, by name.
pub fn line_name(doc: &SoundEdit, track: usize, of: LineOf) -> String {
    match of {
        LineOf::Volume => "Volume".into(),
        LineOf::Pan => "Left, Right".into(),
        LineOf::Mute => "Mute".into(),
        LineOf::Send(b) => format!("To {}", doc.buses.get(b).map_or("?", |b| b.name.as_str())),
        LineOf::Clarity => "Clarity".into(),
        LineOf::Effect(id, c) => doc.tracks.get(track).and_then(|t| t.effect(id)).map_or("Effect Control".into(), |e| format!("{}: {}", e.name(), act::control_name(e, c))),
    }
}

/// What shows over the Tray.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Over {
    Effect(usize),
    Range,
    Fade,
    Line,
    Stretch,
    Mend,
}

/// Over the Tray: the effect being changed, what to do with the picked part, or the options
/// of the tool in use.
fn options(ui: &mut egui::Ui, page: &mut Page, area: Rect, up: f32) {
    let pos = pos2(area.center().x, area.bottom() - 12.0 - (TRAY_H + 8.0) * up);
    let effect = page.effect.and_then(|(r, e)| page.doc.rack(r)?.get(e)).map(|e| e.kind);
    let kind = match (effect, page.range, page.tool) {
        (Some(e), ..) => Over::Effect(e),
        (_, Some(_), _) => Over::Range,
        (.., Tool::Fade) => Over::Fade,
        (.., Tool::Volume) => Over::Line,
        (.., Tool::Stretch) => Over::Stretch,
        _ if page.spectrum => Over::Mend,
        _ => return,
    };
    egui::Area::new(egui::Id::unique(("audio_options", kind))).order(egui::Order::Middle).pivot(Align2::CENTER_BOTTOM).fixed_pos(pos).constrain_to(area).show(ui.ctx(), |ui| {
        bar_frame().show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(3.0, 5.0);
            match kind {
                Over::Effect(_) => return side::effect_panel(ui, page),
                Over::Range => {}
                _ => {
                    ui.horizontal(|ui| tool_options(ui, page, kind));
                    return;
                }
            }
            ui.horizontal(|ui| {
                let (a, b) = page.range.unwrap_or_default();
                ui.add_space(8.0);
                let over = match page.span[..] {
                    [i] => page.doc.tracks[i].name.clone(),
                    [] => "all tracks".into(),
                    _ => format!("{} tracks", page.span.len()),
                };
                ui.label(RichText::new(format!("{:.2} s", b - a)).size(12.5).color(theme::TEXT_DIM)).on_hover_text(format!("Picked on {over}"));
                divider(ui);
                for (glyph, name, tip) in [
                    (icon::SCISSORS, "Cut", "Cut it out"),
                    (icon::COPY, "Copy", "Copy it"),
                    (icon::CROP, "Keep Only", "Remove everything else"),
                    (icon::SPEAKER_SLASH, "Silence", "Make it silent"),
                ] {
                    if pill(ui, glyph, name, false).on_hover_text(tip).clicked() {
                        page.part(name);
                    }
                }
                let r = pill(ui, icon::DOTS_THREE, "", false).on_hover_text("More to do with this part");
                egui::Popup::menu(&r).show(|ui| {
                    ui.set_width(196.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (glyph, name, tip) in [
                        (icon::ARROWS_OUT_LINE_VERTICAL, "Normalize", "As loud as it can be"),
                        (icon::BROOM, "Learn Noise", "Use this part to know what the noise sounds like"),
                        (icon::EXPORT, "Save", "Save it as a sound of its own"),
                    ] {
                        if row(ui, glyph, name, "").on_hover_text(tip).clicked() {
                            page.part(name);
                        }
                    }
                    if row(ui, icon::BOOKMARKS, "Region", "").on_hover_text("Give this part a name").clicked() {
                        page.mark(MarkKind::Region);
                    }
                });
                divider(ui);
                if pill(ui, icon::X, "", false).on_hover_text("Let go  (Esc)").clicked() {
                    page.range = None;
                }
            });
        });
    });
}

fn tool_options(ui: &mut egui::Ui, page: &mut Page, kind: Over) {
    ui.add_space(4.0);
    match kind {
        Over::Fade => {
            // The fades of the picked sounds; each shape is drawn.
            let now = page.picked().map(|s| s.shape);
            for (i, name) in SHAPES.iter().enumerate() {
                let r = pill(ui, "", &format!("       {name}"), now == Some(i));
                let b = Rect::from_center_size(pos2(r.rect.left() + 18.0, r.rect.center().y), vec2(15.0, 11.0));
                let line = (0..=12).map(|k| pos2(b.left() + k as f32 / 12.0 * b.width(), b.bottom() - bend(i, k as f32 / 12.0) * b.height()));
                ui.painter().add(egui::Shape::line(line.collect(), Stroke::new(1.5, theme::TEXT)));
                if r.clicked() {
                    page.each("Pick a sound first", |s| s.shape = i);
                }
            }
            divider(ui);
            if pill(ui, icon::INTERSECT, "Crossfade", page.doc.crossfade).on_hover_text("Blend sounds that overlap").clicked() {
                page.doc.crossfade = !page.doc.crossfade;
            }
        }
        Over::Line => {
            let track = page.track;
            let name = line_name(&page.doc, track, page.line_of);
            egui::ComboBox::from_id_salt("audio_line_of").selected_text(name).width(150.0).height(420.0).show_ui(ui, |ui| {
                let mut all = vec![LineOf::Volume, LineOf::Pan, LineOf::Mute];
                all.extend((0..page.doc.buses.len()).map(LineOf::Send));
                if page.doc.tracks[track].kind == Kind::Voice {
                    all.push(LineOf::Clarity);
                }
                for of in all {
                    ui.selectable_value(&mut page.line_of, of, line_name(&page.doc, track, of));
                }
                for e in &page.doc.tracks[track].effects {
                    super::anim_tasks::heading(ui, e.name());
                    for c in 0..e.values.len() {
                        ui.selectable_value(&mut page.line_of, LineOf::Effect(e.id, c), act::control_name(e, c));
                    }
                }
            });
            divider(ui);
            if let Some(i) = list(ui, "audio_line_mode", 76.0, Some(page.line_mode), &WRITES) {
                page.line_mode = i;
            }
            divider(ui);
            if pill(ui, icon::TRASH, "Clear", false).on_hover_text("Back to one level all the way").clicked() {
                let of = page.line_of;
                page.doc.tracks[track].lines.retain(|l| l.of != of);
            }
        }
        Over::Stretch => {
            let now = page.picked().map(|s| s.stretch);
            for (i, (name, tip)) in STRETCHES.iter().enumerate() {
                if pill(ui, "", name, now == Some(i)).on_hover_text(*tip).clicked() {
                    page.each("Pick a sound first", |s| s.stretch = i);
                }
            }
            divider(ui);
            if pill(ui, icon::METRONOME, "To the Beat", false).on_hover_text("Moves the hits onto the beats").clicked() {
                page.act("To the Beat");
            }
        }
        _ => {
            for (i, (glyph, name, tip)) in MENDS.iter().enumerate() {
                if pill(ui, glyph, name, page.tool == Tool::Range && page.mend == i).on_hover_text(*tip).clicked() {
                    (page.mend, page.tool, page.area) = (i, Tool::Range, None);
                }
            }
            divider(ui);
            for (glyph, name, tip) in [(icon::BANDAIDS, "Heal", "Fills it from what is around it"), (icon::SPEAKER_LOW, "Quieter", "Turns it down"), (icon::EXPORT, "Take Out", "Puts it on its own track")] {
                if pill(ui, glyph, name, false).on_hover_text(tip).clicked() {
                    page.mend(name);
                }
            }
        }
    }
    ui.add_space(4.0);
}
