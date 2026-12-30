//! What opens around the tracks of the Audio Edit page: the menus, the card with the track
//! or sound in use, the mixer and the effects' own controls.

use egui::{Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use egui_phosphor::regular as icon;
use halos_audio::deeds::{self, Deed};
use halos_audio::fx;
use halos_core::sound::*;
use halos_core::sound_fx::{BANDS, COMPRESSOR, EFFECTS, EQ, FIXES, PLUGIN, REVERB, SHAPES, TARGETS, presets};

use super::anim_tasks::{accent_button, check, heading, row};
use super::animation::{round_button, upright};
use super::audio::{Clock, Page, STRETCHES, Side};
use super::audio_act::{control, wants_like};
use super::audio_desk::Ask;
use super::audio_lanes::switches;
use super::audio_look::{EFFECT_GLYPHS, FIX_GLYPHS, color as tint, track_glyph};
use super::audio_voice::{self as voice, choose, field, list, more};
use super::audio_windows::Window;
use crate::theme;

pub const CARD_W: f32 = 252.0;

/// A fader's decibels at a place along it (0 bottom, 1 top), and back. The part people use
/// most, near 0 dB, gets most of the way.
pub fn fader_db(at: f32) -> f32 {
    if at <= 0.0 { -60.0 } else { 6.0 - 66.0 * (1.0 - at).powf(1.8) }
}

pub fn fader_at(db: f32) -> f32 {
    1.0 - ((6.0 - db) / 66.0).clamp(0.0, 1.0).powf(1.0 / 1.8)
}

pub fn db(v: f32) -> String {
    if v <= -60.0 {
        "-∞ dB".into()
    } else if v.abs() < 0.05 {
        "0 dB".into()
    } else {
        format!("{v:+.1} dB")
    }
}

pub fn side_name(pan: f32) -> String {
    if pan.abs() < 0.5 { "Middle".into() } else { format!("{} {:.0}", if pan < 0.0 { "Left" } else { "Right" }, pan.abs()) }
}

/// An upright level meter: green, then yellow, and red where it is too loud.
pub fn meter(p: &egui::Painter, r: Rect, level: f32) {
    p.rect_filled(r, CornerRadius::same(2), theme::BG);
    let at = if level <= 0.001 { 0.0 } else { fader_at(20.0 * level.log10()) / fader_at(0.0) };
    for (from, to, color) in [(0.0, 0.72, theme::GOOD), (0.72, 0.92, theme::CARE), (0.92, 1.0, theme::ACCENT)] {
        let top = at.min(to);
        if top > from {
            p.rect_filled(Rect::from_min_max(pos2(r.left(), r.bottom() - r.height() * top), pos2(r.right(), r.bottom() - r.height() * from)), CornerRadius::same(1), color);
        }
    }
}

// ---------------------------------------------------------------------------------
// Menus

/// Menu items that open or do what they say.
fn items(ui: &mut egui::Ui, page: &mut Page, list: &[(&str, &str, &str)]) {
    ui.spacing_mut().item_spacing.y = 0.0;
    for (glyph, name, key) in list {
        if row(ui, glyph, name, key).clicked() {
            page.act(name.trim_end_matches('…'));
        }
    }
}

/// A menu item with more of them beside it.
fn submenu(ui: &mut egui::Ui, glyph: &str, name: &str, w: f32, add: impl FnOnce(&mut egui::Ui)) {
    let r = row(ui, glyph, name, icon::CARET_RIGHT);
    egui::containers::menu::SubMenu::new().show(ui, &r, |ui| {
        ui.set_width(w);
        ui.spacing_mut().item_spacing.y = 0.0;
        add(ui);
    });
}

fn group(ui: &mut egui::Ui, page: &mut Page, glyph: &str, name: &str, list: &[(&str, &str, &str)]) {
    submenu(ui, glyph, name, 220.0, |ui| items(ui, page, list));
}

pub const ADD: &[(&str, &str, &str)] = &[(icon::DOWNLOAD_SIMPLE, "Import Sound…", "Ctrl+I"), (icon::CHAT_TEXT, "Text to Voice…", ""), (icon::MUSIC_NOTES_PLUS, "Music and Sound Effects…", ""), (icon::WAVE_SINE, "Tone or Noise…", ""), (icon::FILM_STRIP, "Sound of the Video Edit", "")];
pub const EDIT: &[(&str, &str, &str)] = &[(icon::SCISSORS, "Cut at Playhead", "C"), (icon::COPY, "Copy", "Ctrl+C"), (icon::CLIPBOARD, "Paste", "Ctrl+V"), (icon::LINK, "Join Sounds", ""), (icon::ARROWS_SPLIT, "Cut at Every Pause", ""), (icon::USERS_THREE, "Line Up Recordings", ""), (icon::ARROWS_IN_LINE_HORIZONTAL, "Remove Silence…", ""), (icon::STACK_SIMPLE, "Takes…", "")];
pub const FIND: &[(&str, &str, &str)] = &[(icon::SUBTITLES, "Edit as Text", ""), (icon::METRONOME, "Find the Beat", ""), (icon::FLAG, "Markers…", ""), (icon::CLOCK_COUNTER_CLOCKWISE, "History…", "")];
pub const RECORD: &[(&str, &str, &str)] = &[(icon::MICROPHONE, "Recording…", ""), (icon::TEXT_ALIGN_LEFT, "Script…", "")];
pub const SAVE: &[(&str, &str, &str)] = &[(icon::EXPORT, "Mix…", ""), (icon::STACK, "Every Track on Its Own…", ""), (icon::FILM_SLATE, "Send to Video Edit", ""), (icon::FILES, "Many Files at Once…", "")];
pub const FIX: &[(&str, &str, &str)] = &[(icon::SPARKLE, "Fix My Voice", ""), (icon::BROOM, "Remove Noise", ""), (icon::EQUALS, "Match Loudness", ""), (icon::ARROW_FAT_LINES_DOWN, "Duck Music Under Voice", "")];
pub const SPLIT: &[(&str, &str, &str)] = &[(icon::USER_SOUND, "Voice from Music", ""), (icon::STACK, "Drums, Bass, Voice, Rest", ""), (icon::USERS, "One Track per Speaker", "")];
pub const REPAIR: &[(&str, &str, &str)] = &[(icon::PULSE, "Find Problems…", ""), (icon::PLUG, "Remove Hum", ""), (icon::HOUSE_LINE, "Remove Echo", ""), (icon::CURSOR_CLICK, "Remove Clicks", ""), (icon::SNOWFLAKE, "Soften S Sounds", ""), (icon::EAR, "Remove Breaths", ""), (icon::CHAT_CIRCLE_DOTS, "Remove Ums and Pauses", ""), (icon::BANDAIDS, "Fix Distortion", "")];
pub const CHANGE: &[(&str, &str, &str)] = &[(icon::MUSIC_NOTE, "Pitch and Speed…", ""), (icon::MAGNET, "Correct Pitch…", ""), (icon::ROBOT, "Voice Changer…", ""), (icon::ARROWS_OUT_LINE_VERTICAL, "Normalize", ""), (icon::REWIND, "Reverse", "")];

pub fn actions_menu(ui: &mut egui::Ui, page: &mut Page) {
    ui.set_width(220.0);
    group(ui, page, icon::PLUS, "Add", ADD);
    group(ui, page, icon::SCISSORS, "Edit", EDIT);
    group(ui, page, icon::MAGNIFYING_GLASS, "Find", FIND);
    group(ui, page, icon::MICROPHONE, "Record", RECORD);
    group(ui, page, icon::EXPORT, "Save", SAVE);
    submenu(ui, icon::GEAR, "Set Up", 220.0, |ui| {
        if row(ui, icon::PLUGS_CONNECTED, "Plug-ins…", "").clicked() {
            page.act("Plug-ins");
        }
        submenu(ui, icon::SPEAKER_HIGH, "Play Through", 260.0, |ui| {
            if ui.data(|d| d.get_temp::<f64>(egui::Id::unique("audio_devices"))).is_none_or(|t| ui.input(|i| i.time) - t > 3.0) {
                page.devices();
            }
            let now = ui.input(|i| i.time);
            ui.data_mut(|d| d.insert_temp(egui::Id::unique("audio_devices"), now));
            let used = page.engine.shelf.output.clone();
            if check(ui, icon::SPEAKER_HIGH, "What Windows Uses", used.is_empty()) {
                page.use_output("");
            }
            for o in page.engine.outputs.clone() {
                if check(ui, icon::SPEAKER_HIGH, &o, used == o) {
                    page.use_output(&o);
                }
            }
        });
    });
}

pub fn fix_menu(ui: &mut egui::Ui, page: &mut Page) {
    ui.set_width(220.0);
    items(ui, page, FIX);
    ui.separator();
    group(ui, page, icon::ARROWS_SPLIT, "Split", SPLIT);
    group(ui, page, icon::BANDAIDS, "Repair", REPAIR);
    group(ui, page, icon::MUSIC_NOTE, "Change", CHANGE);
}

/// The effects to share between tracks.
fn shared_menu(ui: &mut egui::Ui, page: &mut Page) {
    for (i, e) in EFFECTS.iter().enumerate().filter(|(_, e)| matches!(e.group, "Space" | "Movement") && e.name != "Match Room") {
        if row(ui, EFFECT_GLYPHS[i], e.name, "").clicked() {
            let b = page.doc.add_bus(e.name, i);
            page.effect = Some((Rack::Bus(b), 0));
            page.said = format!("Send tracks to it with To {} under More on their cards", e.name);
        }
    }
}

pub fn track_menu(ui: &mut egui::Ui, page: &mut Page) {
    ui.set_width(200.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    for kind in Kind::ALL {
        if row(ui, super::audio_look::glyph(kind), kind.name(), "").clicked() {
            page.add_track(kind.name(), kind);
        }
    }
    ui.separator();
    if row(ui, icon::TREE_STRUCTURE, "Group of Tracks", "").on_hover_text("One fader and one set of effects for several tracks").clicked() {
        page.add_group();
    }
    submenu(ui, icon::FLOW_ARROW, "Shared Effect", 200.0, |ui| shared_menu(ui, page));
}

/// The colors a track can have.
const COLORS: [[u8; 3]; 8] = [[236, 128, 74], [222, 184, 84], [120, 190, 98], [70, 184, 164], [76, 150, 226], [214, 102, 136], [176, 140, 110], [150, 158, 168]];

/// What can be done with a track.
pub fn track_items(ui: &mut egui::Ui, page: &mut Page, i: usize) {
    ui.set_width(200.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    let Some(t) = page.doc.tracks.get_mut(i) else { return };
    if row(ui, icon::PENCIL_SIMPLE, "Rename", "").clicked() {
        page.rename = Some((t.id, t.name.clone()));
    }
    submenu(ui, icon::PALETTE, "Color", 148.0, |ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        ui.horizontal_wrapped(|ui| {
            for c in COLORS {
                let (r, resp) = ui.allocate_exact_size(vec2(30.0, 24.0), Sense::click());
                ui.painter().rect_filled(r, CornerRadius::same(6), tint(c));
                if t.color == Some(c) || resp.hovered() {
                    ui.painter().rect_stroke(r, CornerRadius::same(6), Stroke::new(1.5, theme::ON), StrokeKind::Inside);
                }
                if resp.clicked() {
                    t.color = Some(c);
                }
            }
        });
        if ui.button("Like its kind").clicked() {
            t.color = None;
        }
    });
    if !t.group {
        if check(ui, icon::SNOWFLAKE, "Freeze: Save Power", t.frozen) {
            t.frozen = !t.frozen;
        }
        if check(ui, icon::LOCK_SIMPLE, "Lock", t.locked) {
            t.locked = !t.locked;
        }
        if row(ui, icon::CLIPBOARD, "Paste Here", "").clicked() {
            page.paste(Some(i));
        }
        if row(ui, icon::EXPORT, "Save This Track…", "").clicked() {
            page.forms.only = Some(page.doc.tracks[i].id);
            page.window = Some(Window::Save);
        }
    }
    if row(ui, icon::COPY, "Duplicate", "").clicked() {
        let new = page.doc.duplicate_track(i);
        page.pick(new, None);
    }
    ui.separator();
    if row(ui, icon::TRASH, "Delete", "").clicked() {
        page.trash = Some(i);
    }
}

/// What can be done with the picked sound.
pub fn sound_items(ui: &mut egui::Ui, page: &mut Page) {
    ui.set_width(210.0);
    let Some(id) = page.one() else { return };
    items(ui, page, &[(icon::SCISSORS, "Cut at Playhead", "C"), (icon::COPY, "Copy", "Ctrl+C")]);
    if row(ui, icon::PENCIL_SIMPLE, "Rename", "").clicked()
        && let Some(s) = page.doc.sound(id)
    {
        page.rename = Some((id, s.name.clone()));
    }
    group(ui, page, icon::SLIDERS_HORIZONTAL, "Edit", &[(icon::LINK, "Join with the Next", ""), (icon::ARROWS_SPLIT, "Cut at Every Pause", ""), (icon::ARROWS_IN_LINE_HORIZONTAL, "Remove Silence…", ""), (icon::STACK_SIMPLE, "Takes…", "")]);
    group(ui, page, icon::WAVEFORM, "Sound", &[(icon::MUSIC_NOTE, "Pitch and Speed…", ""), (icon::ARROWS_OUT_LINE_VERTICAL, "Normalize", ""), (icon::USER_SOUND, "Voice from Music…", ""), (icon::STAR, "Keep in My Sounds", "")]);
    ui.separator();
    let Some(s) = page.doc.sound(id).map(|s| (s.reverse, s.muted, s.locked)) else { return };
    if check(ui, icon::REWIND, "Backwards", s.0) {
        page.each("", |x| x.reverse = !s.0);
    }
    if check(ui, icon::SPEAKER_SLASH, "Mute", s.1) {
        page.each("", |x| x.muted = !s.1);
    }
    if check(ui, icon::LOCK_SIMPLE, "Lock", s.2) {
        for id in page.sounds.clone() {
            if let Some(x) = page.doc.sound_mut(id) {
                x.locked = !s.2;
            }
        }
    }
    ui.separator();
    if row(ui, icon::TRASH, "Delete", "Del").clicked() {
        page.range = None;
        page.delete(page.ripple);
    }
}

/// What the page shows.
pub fn view_menu(ui: &mut egui::Ui, page: &mut Page) {
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.set_width(220.0);
    heading(ui, "Sounds");
    for (glyph, name, on) in [(icon::WAVEFORM, "Waves", false), (icon::CHART_BAR, "Pitches", true)] {
        if check(ui, glyph, name, page.spectrum == on) {
            page.spectrum = on;
        }
    }
    heading(ui, "Track height");
    ui.add_space(3.0);
    let sizes = [0.6, 1.0, 1.7];
    if let Some(i) = choose(ui, sizes.iter().position(|s| *s == page.tall), &[("Small", ""), ("Medium", ""), ("Large", "")]) {
        page.tall = sizes[i];
    }
    heading(ui, "Show");
    for (glyph, name, on) in [(icon::FLAG, "Markers", &mut page.marks), (icon::FILM_STRIP, "Picture of the Video", &mut page.picture), (icon::ARROW_LINE_RIGHT, "Follow While Playing", &mut page.follow), (icon::TOOLBOX, "The Tray", &mut page.tray)] {
        if check(ui, glyph, name, *on) {
            *on = !*on;
        }
    }
}

pub fn time_menu(ui: &mut egui::Ui, page: &mut Page) {
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.set_width(200.0);
    heading(ui, "Show as");
    for (c, glyph, name) in [(Clock::Time, icon::CLOCK, "Minutes and Seconds"), (Clock::Frames, icon::FILM_STRIP, "Video Frames"), (Clock::Bars, icon::MUSIC_NOTES, "Bars and Beats"), (Clock::Samples, icon::WAVE_SINE, "Samples")] {
        if check(ui, glyph, name, page.clock == c) {
            page.clock = c;
        }
    }
    heading(ui, "Tempo");
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.add(egui::DragValue::new(&mut page.doc.tempo).range(20.0..=300.0).speed(0.5).max_decimals(2).suffix(" BPM"));
        if ui.button("Tap").on_hover_text("Tap along to set the tempo").clicked() {
            let now = ui.input(|i| i.time);
            page.tap_tempo(now);
        }
        if ui.button("Find").on_hover_text("Find it in the picked music").clicked() {
            page.act("Find the Beat");
        }
    });
    ui.add_space(4.0);
    if check(ui, icon::METRONOME, "Metronome", page.metronome) {
        page.metronome = !page.metronome;
        if page.playing() && !page.recording() {
            page.go(page.playhead);
        }
    }
    if check(ui, icon::TIMER, "Count In Before Recording", page.count_in) {
        page.count_in = !page.count_in;
    }
}

impl Page {
    /// Tapped along: the time between the taps is the beat.
    pub fn tap_tempo(&mut self, now: f64) {
        if self.taps.last().is_some_and(|t| now - t > 2.0) {
            self.taps.clear();
        }
        self.taps.push(now);
        if self.taps.len() > 8 {
            self.taps.remove(0);
        }
        if let [a, .., b] = self.taps[..]
            && self.taps.len() > 2
        {
            self.doc.tempo = ((60.0 * (self.taps.len() - 1) as f64 / (b - a)).clamp(20.0, 300.0) as f32 * 2.0).round() / 2.0;
        }
    }
}

// ---------------------------------------------------------------------------------
// The card at the right

/// A name, a slider and its value in one row. Double-click the name for `start`.
pub fn slide(ui: &mut egui::Ui, name: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, start: f32, unit: &str) -> bool {
    let was = *v;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (r, resp) = ui.allocate_exact_size(vec2(62.0, 22.0), Sense::click());
        let p = ui.painter().with_clip_rect(r.expand2(vec2(3.0, 0.0)).intersect(ui.clip_rect()));
        p.text(r.left_center(), Align2::LEFT_CENTER, name, FontId::proportional(12.5), theme::TEXT_DIM);
        let tip = if name.chars().count() > 9 { format!("{name}\nDouble-click to reset") } else { "Double-click to reset".into() };
        if resp.on_hover_text(tip).double_clicked() {
            *v = start;
        }
        ui.spacing_mut().slider_width = ui.available_width() - 64.0;
        let wide = range.end() - range.start();
        let hz = unit == " Hz" && *range.start() > 0.0;
        ui.add(egui::Slider::new(v, range.clone()).show_value(false).logarithmic(hz));
        ui.spacing_mut().interact_size.x = 56.0;
        ui.add(egui::DragValue::new(v).range(range).speed(wide / 300.0).fixed_decimals(if wide <= 3.0 { 2 } else if wide < 60.0 { 1 } else { 0 }).suffix(unit));
    });
    *v != was
}

/// A small on/off switch.
pub fn switch(ui: &mut egui::Ui, on: &mut bool) {
    let (r, resp) = ui.allocate_exact_size(vec2(28.0, 18.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    let bar = Rect::from_center_size(r.center(), vec2(28.0, 16.0));
    ui.painter().rect_filled(bar, CornerRadius::same(8), if *on { theme::ON } else { theme::WIDGET_HOVER });
    let x = if *on { bar.right() - 8.0 } else { bar.left() + 8.0 };
    ui.painter().circle_filled(pos2(x, bar.center().y), 5.5, if *on { theme::ON_INK } else { theme::TEXT_DIM });
}

pub fn card(ui: &mut egui::Ui, page: &mut Page, work: Rect) {
    egui::Area::new(egui::Id::unique("audio_card")).order(egui::Order::Middle).pivot(Align2::RIGHT_TOP).fixed_pos(pos2(work.right() - 12.0, work.top() + 12.0)).show(ui.ctx(), |ui| {
        egui::Frame::new().fill(theme::PANEL).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(CornerRadius::same(10)).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
            ui.set_width(CARD_W);
            let (glyph, name) = {
                let t = &page.doc.tracks[page.track];
                (track_glyph(t), t.name.clone())
            };
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let caret = if page.card { icon::CARET_UP } else { icon::CARET_DOWN };
                    let fold = ui.add(egui::Button::new(caret).frame(false)).on_hover_text(if page.card { "Fold" } else { "Show volume and effects" });
                    let mut turn = fold.clicked();
                    if page.card {
                        let dots = ui.add(egui::Button::new(icon::DOTS_THREE).frame(false)).on_hover_text("What to do with this track");
                        egui::Popup::menu(&dots).show(|ui| track_items(ui, page, page.track));
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        turn |= ui.add(egui::Button::new(RichText::new(format!("{glyph}  {name}")).color(theme::TEXT).strong()).frame(false).truncate()).clicked();
                    });
                    if turn {
                        page.card = !page.card;
                    }
                });
            });
            if !page.card {
                return;
            }
            let room = (work.height() - 132.0).max(120.0);
            egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                let shown = page.shown();
                let t = &page.doc.tracks[page.track];
                let voice = t.kind == Kind::Voice && !t.group;
                let picked = page.picked().is_some();
                if voice || picked {
                    let tabs: Vec<(&str, Side)> = [("Voice", Side::Voice, voice), ("Track", Side::Track, true), ("Sound", Side::Sound, picked)].into_iter().filter(|t| t.2).map(|t| (t.0, t.1)).collect();
                    let names: Vec<(&str, &str)> = tabs.iter().map(|t| (t.0, "")).collect();
                    if let Some(i) = choose(ui, tabs.iter().position(|t| t.1 == shown), &names) {
                        page.side = tabs[i].1;
                    }
                    ui.add_space(4.0);
                }
                match shown {
                    Side::Voice => voice::card(ui, page),
                    Side::Sound => sound_card(ui, page),
                    Side::Track => track_card(ui, page),
                }
            });
        });
    });
}

/// The picked sounds: it shows the first, and what is changed changes all of them.
fn sound_card(ui: &mut egui::Ui, page: &mut Page) {
    let Some(was) = page.picked().cloned() else { return };
    let mut c = was.clone();
    ui.horizontal(|ui| {
        let n = page.sounds.len();
        let name = if n > 1 { format!("{} and {} more", c.name, n - 1) } else { c.name.clone() };
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(format!("{:.1} s", c.len)).size(12.0).color(theme::TEXT_DIM));
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(RichText::new(name).size(12.5)).truncate()));
        });
    });
    ui.add_enabled_ui(!was.locked, |ui| {
        slide(ui, "Volume", &mut c.volume, -60.0..=24.0, 0.0, " dB");
        let half = c.len as f32 / 2.0;
        slide(ui, "Fade In", &mut c.fade_in, 0.0..=half.max(was.fade_in), 0.0, " s");
        slide(ui, "Fade Out", &mut c.fade_out, 0.0..=half.max(was.fade_out), 0.0, " s");
        field(ui, "Shape", 62.0, |ui| {
            let w = ui.available_width();
            if let Some(i) = list(ui, "audio_fade_shape", w, Some(c.shape), &SHAPES.map(|s| (s, "How the fades bend"))) {
                c.shape = i;
            }
        });
        heading(ui, "Pitch and speed");
        slide(ui, "Pitch", &mut c.pitch, -24.0..=24.0, 0.0, " st");
        let mut speed = c.speed;
        if slide(ui, "Speed", &mut speed, 25.0..=400.0, 100.0, "%") {
            c.set_speed(speed);
        }
        field(ui, "Keep", 62.0, |ui| {
            let w = ui.available_width();
            if let Some(i) = list(ui, "audio_stretch", w, Some(c.stretch), &STRETCHES) {
                c.stretch = i;
            }
        });
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (glyph, on, tip) in [(icon::REWIND, &mut c.reverse, "Play backwards"), (icon::REPEAT, &mut c.repeat, "Repeat to fill: drag its end as far as you want"), (icon::SPEAKER_SLASH, &mut c.muted, "Mute this sound"), (icon::LOCK_SIMPLE, &mut c.locked, "Lock it in place")] {
            if round_button(ui, glyph, *on).on_hover_text(tip).clicked() {
                *on = !*on;
            }
        }
        if !c.mends.is_empty() && round_button(ui, icon::BANDAIDS, true).on_hover_text(format!("{} healed in it. Click to bring them back", if c.mends.len() == 1 { "1 noise".into() } else { format!("{} noises", c.mends.len()) })).clicked() {
            c.mends.clear();
        }
    });
    more(ui, "audio_sound_more", |ui| {
        field(ui, "Sides", 62.0, |ui| {
            let w = ui.available_width();
            if let Some(i) = list(ui, "audio_sides", w, Some(c.sides), &SIDES.map(|s| (s, "Which side of a stereo sound is heard"))) {
                c.sides = i;
            }
        });
    });
    // Only what was touched, on every picked one.
    for id in page.sounds.clone() {
        let Some(s) = page.doc.sound_mut(id) else { continue };
        if s.id != was.id && s.locked && c.locked == was.locked {
            continue;
        }
        macro_rules! same { ($($f:ident),*) => { $(if c.$f != was.$f { s.$f = c.$f.clone(); })* } }
        same!(volume, fade_in, fade_out, shape, pitch, stretch, reverse, repeat, muted, locked, sides, mends);
        if c.speed != was.speed {
            s.set_speed(c.speed);
        }
        let most = s.len as f32;
        s.fade_in = s.fade_in.min(most);
        s.fade_out = s.fade_out.min(most - s.fade_in);
    }
    ui.horizontal(|ui| {
        let w = (ui.available_width() - 6.0) / 2.0;
        ui.spacing_mut().item_spacing.x = 6.0;
        if ui.add(egui::Button::new("Normalize").min_size(vec2(w, 26.0))).on_hover_text("As loud as it can be").clicked() {
            page.act("Normalize");
        }
        if ui.add(egui::Button::new("Replace…").min_size(vec2(w, 26.0))).on_hover_text("Put another file in its place").clicked() {
            page.asks.push(Ask::Replace(was.id));
        }
    });
}

/// The list of effects to add. `typed` finds one by name.
fn add_effects(ui: &mut egui::Ui, page: &mut Page, rack: Rack, fresh: bool) {
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.set_width(204.0);
    // What was typed is forgotten when the list closes.
    let id = egui::Id::unique("audio_effect_search");
    let mut find = if fresh { String::new() } else { ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default() };
    let search = ui.add(egui::TextEdit::singleline(&mut find).hint_text(format!("{}  Find an effect", icon::MAGNIFYING_GLASS)).desired_width(ui.available_width()));
    if fresh {
        search.request_focus();
    }
    let typed = find.trim().to_lowercase();
    ui.data_mut(|d| d.insert_temp(id, find));
    let mut new = None;
    egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
        let mut group = "";
        for (i, e) in EFFECTS.iter().enumerate().filter(|(i, e)| *i != PLUGIN && (typed.is_empty() || e.name.to_lowercase().contains(&typed) || e.group.to_lowercase().contains(&typed))) {
            if e.group != group {
                group = e.group;
                heading(ui, group);
            }
            if row(ui, EFFECT_GLYPHS[i], e.name, "").clicked() {
                new = Some(SoundEffect::new(i));
            }
        }
        heading(ui, "Plug-ins");
        for p in page.engine.shelf.plugins.iter().filter(|p| typed.is_empty() || p.name.to_lowercase().contains(&typed)) {
            if row(ui, icon::PLUGS_CONNECTED, &p.name, "").clicked() {
                let mut e = SoundEffect::new(PLUGIN);
                e.values = p.controls.iter().map(|c| c.4).collect();
                e.plugin = Some(p.clone());
                new = Some(e);
            }
        }
        if row(ui, icon::PLUS, "Find Plug-ins…", "").clicked() {
            page.window = Some(Window::Plugins);
        }
    });
    if let Some(e) = new
        && let Some(l) = page.doc.rack_mut(rack)
    {
        // The limiter of the mix stays last.
        let at = if rack == Rack::Master && l.last().is_some_and(|e| EFFECTS[e.kind].name == "Limiter") { l.len() - 1 } else { l.len() };
        l.insert(at, e);
        page.effect = Some((rack, at));
        ui.close();
    }
}

/// The effects of a track, a shared effect or the mix, in the order they are heard.
fn rack_list(ui: &mut egui::Ui, page: &mut Page, rack: Rack) {
    let mut open = page.effect.filter(|(r, _)| *r == rack).map(|(_, e)| e);
    let was = open;
    ui.horizontal(|ui| {
        ui.vertical(|ui| heading(ui, "Effects"));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let plus = ui.add(egui::Button::new(icon::PLUS).frame(false)).on_hover_text("Add an effect");
            egui::Popup::menu(&plus).align(egui::RectAlign::LEFT_START).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| add_effects(ui, page, rack, plus.clicked()));
        });
    });
    let Some(list) = page.doc.rack_mut(rack) else { return };
    if list.is_empty() {
        ui.label(RichText::new("None yet").size(12.5).color(theme::TEXT_DIM));
    }
    let (mut remove, mut swap) = (None, None);
    let count = list.len();
    for (i, e) in list.iter_mut().enumerate() {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
        let picked = open == Some(i);
        ui.painter().rect_filled(r, CornerRadius::same(6), if picked { theme::ACCENT_SOFT } else if resp.hovered() { theme::WIDGET_HOVER } else { theme::WIDGET });
        let ink = if e.on { theme::TEXT } else { theme::TEXT_DIM };
        ui.painter().text(pos2(r.left() + 15.0, r.center().y), Align2::CENTER_CENTER, EFFECT_GLYPHS[e.kind], FontId::proportional(14.0), ink);
        ui.painter().with_clip_rect(r.with_max_x(r.right() - 40.0).intersect(ui.clip_rect())).text(pos2(r.left() + 30.0, r.center().y), Align2::LEFT_CENTER, e.name(), FontId::proportional(12.5), ink);
        egui::Popup::context_menu(&resp).show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if i > 0 && row(ui, icon::ARROW_UP, "Earlier", "").clicked() {
                swap = Some((i, i - 1));
            }
            if i + 1 < count && row(ui, icon::ARROW_DOWN, "Later", "").clicked() {
                swap = Some((i, i + 1));
            }
            if row(ui, icon::TRASH, "Remove", "").clicked() {
                remove = Some(i);
            }
        });
        if resp.on_hover_text("Open.  Right-click: order, remove").clicked() {
            open = if picked { None } else { Some(i) };
        }
        let mut side = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(7.0, 0.0))).layout(Layout::right_to_left(Align::Center)));
        switch(&mut side, &mut e.on);
    }
    if let Some((a, b)) = swap {
        list.swap(a, b);
        open = None;
    }
    if let Some(i) = remove {
        let gone = list.remove(i).id;
        if let Rack::Track(t) = rack {
            page.doc.tracks[t].lines.retain(|l| !matches!(l.of, LineOf::Effect(e, _) if e == gone));
            if matches!(page.line_of, LineOf::Effect(e, _) if e == gone) {
                page.line_of = LineOf::Volume;
            }
        }
        open = None;
    }
    if open != was {
        page.effect = open.map(|e| (rack, e));
    }
}

fn track_card(ui: &mut egui::Ui, page: &mut Page) {
    let track = page.track;
    let t = &mut page.doc.tracks[track];
    slide(ui, "Volume", &mut t.volume, -60.0..=6.0, 0.0, " dB");
    slide(ui, "Left, Right", &mut t.pan, -100.0..=100.0, 0.0, "");
    if !t.group {
        heading(ui, "Quick fixes");
        // A voice has its own card for the first two.
        let first = if t.kind == Kind::Voice { 2 } else { 0 };
        let last = if t.kind == Kind::Voice { 3 } else { 4 };
        for (k, ((name, tip), (on, amount))) in FIXES.iter().zip(&mut t.fixes).enumerate().take(last).skip(first) {
            ui.horizontal(|ui| {
                let (r, resp) = ui.allocate_exact_size(vec2(118.0, 24.0), Sense::click());
                let c = if *on { theme::TEXT } else { theme::TEXT_DIM };
                ui.painter().text(pos2(r.left() + 9.0, r.center().y), Align2::CENTER_CENTER, FIX_GLYPHS[k], FontId::proportional(15.0), c);
                ui.painter().text(pos2(r.left() + 25.0, r.center().y), Align2::LEFT_CENTER, name, FontId::proportional(12.5), theme::TEXT);
                if resp.on_hover_text(*tip).clicked() {
                    *on = !*on;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    switch(ui, on);
                    if *on {
                        ui.spacing_mut().slider_width = ui.available_width() - 8.0;
                        ui.add(egui::Slider::new(amount, 0.0..=100.0).show_value(false)).on_hover_text(format!("{amount:.0}%"));
                    }
                });
            });
        }
    }

    rack_list(ui, page, Rack::Track(track));

    let groups: Vec<(halos_core::Id, String)> = page.doc.tracks.iter().filter(|t| t.group).map(|t| (t.id, t.name.clone())).collect();
    let buses: Vec<String> = page.doc.buses.iter().map(|b| b.name.clone()).collect();
    more(ui, "audio_track_more", |ui| {
        for (b, name) in buses.iter().enumerate() {
            let t = &mut page.doc.tracks[track];
            let mut v = t.send(b);
            if slide(ui, &format!("To {name}"), &mut v, 0.0..=100.0, 0.0, "%") {
                t.set_send(b, v);
            }
        }
        let t = &mut page.doc.tracks[track];
        if t.group {
            return;
        }
        slide(ui, "Timing", &mut t.delay, -200.0..=200.0, 0.0, " ms");
        let input = if t.input.is_empty() { "Microphone".to_string() } else { t.input.clone() };
        let mut opened = false;
        field(ui, "Input", 62.0, |ui| {
            let w = ui.available_width();
            let r = egui::ComboBox::from_id_salt("audio_input").selected_text(input).truncate().width(w).show_ui(ui, |ui| {
                inputs(ui, &page.engine.inputs, &mut page.doc.tracks[track].input);
            });
            opened = r.response.clicked();
        });
        if opened {
            page.devices();
        }
        let t = &mut page.doc.tracks[track];
        field(ui, "Output", 62.0, |ui| {
            let now = t.into.and_then(|id| groups.iter().find(|g| g.0 == id)).map_or("Mix", |g| g.1.as_str());
            egui::ComboBox::from_id_salt("audio_output").selected_text(now).truncate().width(ui.available_width()).show_ui(ui, |ui| {
                ui.selectable_value(&mut t.into, None, "Mix");
                for (id, name) in &groups {
                    ui.selectable_value(&mut t.into, Some(*id), name);
                }
            });
        });
        for (name, tip, on) in [("Mono", "Both sides the same", &mut t.mono), ("Flip Phase", "Turns the wave upside down, for two microphones that cancel out", &mut t.flip)] {
            ui.horizontal(|ui| {
                ui.label(RichText::new(name).size(12.5).color(theme::TEXT_DIM)).on_hover_text(tip);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| switch(ui, on));
            });
        }
    });
}

/// What can be recorded: the microphone Windows uses, each one by name, and the computer.
pub fn inputs(ui: &mut egui::Ui, all: &[String], now: &mut String) {
    ui.selectable_value(now, String::new(), "Microphone").on_hover_text("The one Windows uses");
    for i in all {
        ui.selectable_value(now, i.clone(), i);
    }
    ui.selectable_value(now, halos_audio::record::COMPUTER.into(), halos_audio::record::COMPUTER).on_hover_text("What the computer plays");
}

// ---------------------------------------------------------------------------------
// An effect's controls, over the Tray

pub fn effect_panel(ui: &mut egui::Ui, page: &mut Page) {
    let Some((rack, at)) = page.effect else { return };
    let level = match rack {
        Rack::Track(i) => page.level(i),
        Rack::Bus(b) => page.bus_level(b),
        Rack::Master => page.loudness()[0].max(page.loudness()[1]),
    };
    let tone = if page.playing() && page.doc.rack(rack).and_then(|r| r.get(at)).is_some_and(|e| e.kind == EQ) { page.tone(151) } else { Vec::new() };
    let mut band = page.band;
    let mut close = false;
    let likes = page.doc.rack(rack).and_then(|r| r.get(at)?.like).and_then(|id| page.media.iter().find(|m| m.id == id)).map(|m| m.name.clone());
    let Some(e) = page.doc.rack_mut(rack).and_then(|r| r.get_mut(at)) else { return };
    let graph = matches!(e.kind, EQ | COMPRESSOR | REVERB);
    ui.set_width(if e.kind == EQ { 460.0 } else if graph { 440.0 } else { 300.0 });
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.label(RichText::new(format!("{}  {}", EFFECT_GLYPHS[e.kind], e.name())).strong());
        egui::ComboBox::from_id_salt(("audio_preset", e.kind)).selected_text("Presets").width(96.0).show_ui(ui, |ui| {
            if ui.selectable_label(false, "Reset").clicked() {
                e.values = match &e.plugin {
                    Some(p) => p.controls.iter().map(|c| c.4).collect(),
                    None => SoundEffect::new(e.kind).values,
                };
            }
            for (name, values) in presets(e.kind) {
                if ui.selectable_label(e.values == values, name).clicked() {
                    e.values = values;
                }
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.add(egui::Button::new(icon::X).frame(false)).on_hover_text("Close").clicked() {
                close = true;
            }
            switch(ui, &mut e.on);
        });
    });
    let id = e.id;
    egui::Frame::new().inner_margin(egui::Margin::symmetric(6, 2)).show(ui, |ui| match e.kind {
        EQ => equalizer(ui, e, &mut band, &tone),
        COMPRESSOR | REVERB => {
            ui.horizontal_top(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(160.0, 156.0), Sense::hover());
                if e.kind == COMPRESSOR { compressor(ui.painter(), r, &e.values, level) } else { tail(ui.painter(), r, &e.values) }
                ui.add_space(6.0);
                ui.vertical(|ui| controls(ui, e));
            });
        }
        _ => {
            ui.vertical(|ui| controls(ui, e));
            if let Some(name) = wants_like(e.kind) {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    if ui.button(name).on_hover_text("Pick a recording to follow").clicked() {
                        page.asks.push(Ask::LikeEffect(rack, id));
                    }
                    ui.add(egui::Label::new(RichText::new(likes.as_deref().unwrap_or("None picked yet: it does nothing")).size(12.0).color(theme::TEXT_DIM)).truncate());
                });
            }
        }
    });
    page.band = band;
    if close {
        page.effect = None;
    }
}

fn controls(ui: &mut egui::Ui, e: &mut SoundEffect) {
    ui.spacing_mut().item_spacing.y = 3.0;
    let n = e.values.len();
    let all: Vec<_> = (0..n).map(|c| control(e, c)).collect();
    // A plug-in can have hundreds.
    let h = 300.0f32.min(n as f32 * 28.0 + 2.0);
    egui::ScrollArea::vertical().max_height(h).min_scrolled_height(h).show(ui, |ui| {
        for (v, c) in e.values.iter_mut().zip(all) {
            let Some((name, lo, hi, start, unit)) = c else { continue };
            slide(ui, &name, v, lo..=hi, start, unit);
        }
    });
}

fn plate(p: &egui::Painter, r: Rect) {
    p.rect_filled(r, CornerRadius::same(8), theme::BG);
    p.rect_stroke(r, CornerRadius::same(8), Stroke::new(1.0, theme::BORDER), StrokeKind::Inside);
}

/// The equalizer: the curve it really has, and the sound that plays behind it.
fn equalizer(ui: &mut egui::Ui, e: &mut SoundEffect, band: &mut usize, tone: &[f32]) {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 170.0), Sense::click_and_drag());
    let (info, lit) = (e.info(), e.on);
    let v = &mut e.values;
    let x = |hz: f32| r.left() + (hz / 20.0).log10() / 3.0 * r.width();
    let y = |db: f32| r.center().y - db / 20.0 * (r.height() / 2.0 - 8.0);
    if let Some(at) = resp.interact_pointer_pos() {
        if resp.drag_started() || resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.any_pressed()) {
            let far = |b: usize| pos2(x(v[b * 2]), y(v[b * 2 + 1])).distance(at);
            *band = (0..BANDS.len()).min_by(|a, b| far(*a).total_cmp(&far(*b))).unwrap_or(0);
        }
        if resp.dragged() {
            v[*band * 2] = (20.0 * 1000.0f32.powf((at.x - r.left()) / r.width())).clamp(20.0, 20000.0);
            v[*band * 2 + 1] = ((r.center().y - at.y) / (r.height() / 2.0 - 8.0) * 20.0).clamp(-18.0, 18.0);
        }
    }
    if resp.double_clicked() {
        v[*band * 2 + 1] = 0.0;
    }
    plate(ui.painter(), r);
    let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    for (hz, name) in [(50.0, "50"), (100.0, "100"), (200.0, "200"), (500.0, "500"), (1000.0, "1k"), (2000.0, "2k"), (5000.0, "5k"), (10000.0, "10k")] {
        p.line_segment([pos2(x(hz), r.top()), pos2(x(hz), r.bottom())], Stroke::new(1.0, Color32::from_white_alpha(10)));
        p.text(pos2(x(hz) + 3.0, r.bottom() - 3.0), Align2::LEFT_BOTTOM, name, FontId::proportional(10.0), theme::TEXT_DIM);
    }
    for db in [-12.0, 0.0, 12.0] {
        p.line_segment([pos2(r.left(), y(db)), pos2(r.right(), y(db))], Stroke::new(1.0, Color32::from_white_alpha(if db == 0.0 { 34 } else { 12 })));
    }
    // The sound itself, faint behind the curve, and the curve filled to the middle.
    let ink = if lit { theme::ON } else { theme::TEXT_DIM };
    let filters = fx::bands(v);
    let mut mesh = egui::Mesh::default();
    let mut line = Vec::new();
    let n = 150;
    for i in 0..=n {
        let hz = 20.0 * 1000.0f32.powf(i as f32 / n as f32);
        let px = r.left() + r.width() * i as f32 / n as f32;
        let sound = tone.get(i).copied().unwrap_or(0.0);
        let gain = y(filters.iter().map(|f| f.response(hz)).sum::<f32>().clamp(-20.0, 20.0));
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(pos2(px, r.bottom() - sound * r.height()), Color32::from_white_alpha(30));
        mesh.colored_vertex(pos2(px, r.bottom()), Color32::from_white_alpha(8));
        mesh.colored_vertex(pos2(px, gain), ink.gamma_multiply(0.16));
        mesh.colored_vertex(pos2(px, y(0.0)), ink.gamma_multiply(0.04));
        if i > 0 {
            for k in [base - 4, base - 2] {
                mesh.add_triangle(k, k + 1, k + 4);
                mesh.add_triangle(k + 1, k + 4, k + 5);
            }
        }
        line.push(pos2(px, gain));
    }
    p.add(egui::Shape::mesh(mesh));
    p.add(egui::Shape::line(line, Stroke::new(1.8, ink)));
    for b in 0..BANDS.len() {
        let at = pos2(x(v[b * 2]), y(v[b * 2 + 1]));
        let on = b == *band;
        p.circle(at, if on { 8.0 } else { 7.0 }, if on { theme::ON } else { theme::WIDGET_HOVER }, Stroke::new(1.2, theme::BG));
        p.text(at, Align2::CENTER_CENTER, b + 1, FontId::proportional(10.0), if on { theme::ON_INK } else { theme::TEXT });
    }
    let b = *band;
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(info.controls[b * 2].0).size(12.5));
        ui.label(RichText::new("at").size(12.5).color(theme::TEXT_DIM));
        let speed = v[b * 2] / 100.0;
        ui.add(egui::DragValue::new(&mut v[b * 2]).range(20.0..=20000.0).speed(speed).fixed_decimals(0).suffix(" Hz"));
        ui.add(egui::DragValue::new(&mut v[b * 2 + 1]).range(-18.0..=18.0).speed(0.1).fixed_decimals(1).suffix(" dB"));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new("Drag a point, double-click for 0").size(11.5).color(theme::TEXT_DIM)));
    });
}

/// What comes out for what goes in, with the sound that plays on it.
fn compressor(p: &egui::Painter, r: Rect, v: &[f32], level: f32) {
    plate(p, r);
    let p = p.with_clip_rect(r.shrink(1.0));
    let (threshold, ratio, knee) = (v[0], v[1], v[4]);
    let out = |i: f32| i + fx::squeeze(i, threshold, ratio, knee);
    let at = |i: f32, o: f32| pos2(r.left() + (i + 60.0) / 60.0 * r.width(), r.bottom() - (o + 60.0) / 60.0 * r.height());
    for d in [-45.0, -30.0, -15.0] {
        let faint = Stroke::new(1.0, Color32::from_white_alpha(12));
        p.line_segment([at(d, -60.0), at(d, 0.0)], faint);
        p.line_segment([at(-60.0, d), at(0.0, d)], faint);
    }
    p.line_segment([at(-60.0, -60.0), at(0.0, 0.0)], Stroke::new(1.0, Color32::from_white_alpha(40)));
    p.line_segment([at(threshold, -60.0), at(threshold, 0.0)], Stroke::new(1.0, theme::ACCENT_TEXT.gamma_multiply(0.6)));
    p.add(egui::Shape::line((0..=60).map(|i| at(i as f32 - 60.0, out(i as f32 - 60.0))).collect(), Stroke::new(1.8, theme::ON)));
    if level > 0.001 {
        let i = (20.0 * level.log10()).clamp(-60.0, 0.0);
        p.circle_filled(at(i, out(i)), 4.5, theme::ACCENT);
        p.text(r.left_top() + vec2(8.0, 7.0), Align2::LEFT_TOP, format!("{:.1} dB", out(i) - i), FontId::proportional(11.5), theme::TEXT_DIM);
    }
}

/// How the reverb dies away: the sound, a pause, then the tail.
fn tail(p: &egui::Painter, r: Rect, v: &[f32]) {
    plate(p, r);
    let inner = r.shrink2(vec2(10.0, 12.0));
    let n = 34;
    // The width of the picture is as long as the tail needs.
    let secs = (v[1] * 1.15).max(0.4) + v[2] / 1000.0;
    for i in 0..n {
        let x = inner.left() + inner.width() * i as f32 / (n - 1) as f32;
        let t = secs * i as f32 / (n - 1) as f32 - v[2] / 1000.0;
        let h = if i == 0 {
            1.0
        } else if t < 0.0 {
            0.0
        } else {
            // 60 dB down after its length, drawn by loudness.
            (0.35 + v[5] / 100.0 * 0.5) * (1.0 - t / v[1].max(0.05)).max(0.0) * (0.86 + 0.14 * ((i * 7 % 5) as f32 / 4.0))
        };
        if h > 0.004 {
            let color = if i == 0 { theme::ON } else { theme::mix(theme::WIDGET_HOVER, theme::ON, (h * 1.6).min(1.0)) };
            p.line_segment([pos2(x, inner.bottom()), pos2(x, inner.bottom() - inner.height() * h)], Stroke::new(2.4, color));
        }
    }
    p.text(r.right_top() + vec2(-8.0, 7.0), Align2::RIGHT_TOP, format!("{:.1} s", v[1]), FontId::proportional(11.5), theme::TEXT_DIM);
}

// ---------------------------------------------------------------------------------
// The mixer

/// What a strip of the mixer changes.
#[derive(Clone, Copy)]
enum Strip {
    Track(usize),
    Bus(usize),
    Master,
}

pub fn mixer(ui: &mut egui::Ui, page: &mut Page, inner: Rect) {
    const LOUD_W: f32 = 190.0;
    const STRIP_W: f32 = 84.0;
    // The tracks scroll; the master and the loudness stay at the right.
    let fixed = Rect::from_min_max(pos2(inner.right() - LOUD_W - STRIP_W - 14.0, inner.top()), inner.max);
    let list = Rect::from_min_max(inner.min, pos2(fixed.left() - 8.0, inner.bottom()));
    let mut left = ui.new_child(egui::UiBuilder::new().max_rect(list));
    egui::ScrollArea::horizontal().id_salt("audio_mixer").auto_shrink([false, false]).show(&mut left, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for i in 0..page.doc.tracks.len() {
                strip(ui, page, Strip::Track(i), vec2(STRIP_W, inner.height()));
            }
            ui.add_space(6.0);
            let mut b = 0;
            while b < page.doc.buses.len() {
                strip(ui, page, Strip::Bus(b), vec2(STRIP_W, inner.height()));
                b += 1;
            }
            let plus = ui.add(egui::Button::new(icon::PLUS).min_size(vec2(26.0, 26.0))).on_hover_text("Another shared effect");
            egui::Popup::menu(&plus).show(|ui| {
                ui.set_width(196.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                shared_menu(ui, page);
            });
        });
    });
    ui.painter().line_segment([pos2(fixed.left() - 2.0, inner.top() + 4.0), pos2(fixed.left() - 2.0, inner.bottom() - 4.0)], Stroke::new(1.0, theme::BORDER));
    let mut right = ui.new_child(egui::UiBuilder::new().max_rect(fixed.translate(vec2(4.0, 0.0))).layout(Layout::left_to_right(Align::Min)));
    strip(&mut right, page, Strip::Master, vec2(STRIP_W, inner.height()));
    right.add_space(8.0);
    right.vertical(|ui| {
        ui.set_width(LOUD_W - 16.0);
        loudness(ui, page);
    });
}

fn strip(ui: &mut egui::Ui, page: &mut Page, what: Strip, size: egui::Vec2) {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let (name, level, picked, color) = match what {
        Strip::Track(i) => {
            if resp.clicked() {
                page.pick(i, None);
            }
            egui::Popup::context_menu(&resp).show(|ui| track_items(ui, page, i));
            let t = &page.doc.tracks[i];
            (t.name.clone(), [page.level(i); 2], page.track == i, Some(tint(t.tint())))
        }
        Strip::Bus(b) => (page.doc.buses[b].name.clone(), [page.bus_level(b); 2], page.effect.is_some_and(|e| e.0 == Rack::Bus(b)), None),
        Strip::Master => ("Mix".into(), page.loudness(), false, None),
    };
    ui.painter().rect_filled(r, CornerRadius::same(8), if picked { theme::WIDGET } else { Color32::from_gray(24) });
    if let Some(c) = color {
        ui.painter().rect_filled(Rect::from_min_size(r.min + vec2(10.0, 0.0), vec2(r.width() - 20.0, 2.5)), CornerRadius::same(1), c);
    }
    let mut job = egui::text::LayoutJob::simple_singleline(name, FontId::proportional(12.5), theme::TEXT);
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width() - 10.0);
    let text = ui.painter().layout_job(job);
    ui.painter().galley(pos2(r.center().x - text.size().x / 2.0, r.top() + 15.0 - text.size().y / 2.0), text, theme::TEXT);

    let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(r.min + vec2(6.0, 27.0), r.max - vec2(6.0, 6.0))).layout(Layout::top_down(Align::Center)));
    let ui = &mut inside;
    ui.spacing_mut().item_spacing.y = 4.0;
    match what {
        Strip::Track(i) => {
            let t = &mut page.doc.tracks[i];
            pan_line(ui, &mut t.pan);
            fader(ui, &mut t.volume, &level[..1]);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                ui.add_space((ui.available_width() - 47.0) / 2.0);
                switches(ui, t, false);
            });
        }
        Strip::Bus(b) => {
            ui.add_space(18.0);
            let open = page.effect.is_some_and(|e| e.0 == Rack::Bus(b));
            fader(ui, &mut page.doc.buses[b].volume, &level[..1]);
            let change = ui.add(egui::Button::new(RichText::new("Change").size(11.0)).min_size(vec2(56.0, 18.0))).on_hover_text("One effect for every track. How much of a track goes in is under More on its card.\nRight-click to remove it");
            if change.clicked() {
                page.effect = if open { None } else { Some((Rack::Bus(b), 0)) };
            }
            egui::Popup::context_menu(&change).show(|ui| {
                let mute = page.doc.buses[b].mute;
                if check(ui, icon::SPEAKER_SLASH, "Mute", mute) {
                    page.doc.buses[b].mute = !mute;
                }
                if b >= 2 && row(ui, icon::TRASH, "Remove", "").clicked() {
                    page.doc.remove_bus(b);
                    page.effect = None;
                }
            });
        }
        Strip::Master => {
            ui.add_space(18.0);
            fader(ui, &mut page.doc.master.volume, &level);
            let fx = ui.add(egui::Button::new(RichText::new("Finish").size(11.0)).min_size(vec2(56.0, 18.0))).on_hover_text("Effects on the whole mix");
            egui::Popup::menu(&fx).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                ui.set_width(252.0);
                ui.spacing_mut().item_spacing.y = 4.0;
                rack_finish(ui, page);
                ui.separator();
                if row(ui, icon::MAGIC_WAND, "Finish It for Me", "").on_hover_text("Sets all of these by listening to the mix").clicked() {
                    page.deed(Deed::Finish);
                    ui.close();
                }
            });
        }
    }
}

/// The effects on the mix: the usual five by name, and the whole rack to change them.
fn rack_finish(ui: &mut egui::Ui, page: &mut Page) {
    for (k, f) in deeds::FINISH.iter().enumerate() {
        let on = deeds::has_finish(&page.doc, k);
        let glyph = halos_core::sound_fx::effect_named(f.1).map_or("", |i| EFFECT_GLYPHS[i]);
        if check(ui, glyph, f.0, on) {
            deeds::set_finish(&mut page.doc, k, !on);
        }
    }
    rack_list(ui, page, Rack::Master);
}

/// Left and right: a line filled from its middle. Double-click for the middle.
fn pan_line(ui: &mut egui::Ui, pan: &mut f32) {
    let (r, resp) = ui.allocate_exact_size(vec2(56.0, 14.0), Sense::click_and_drag());
    if let Some(at) = resp.interact_pointer_pos() {
        let v = ((at.x - r.center().x) / (r.width() / 2.0) * 100.0).clamp(-100.0, 100.0);
        *pan = if v.abs() < 6.0 { 0.0 } else { v };
    }
    if resp.double_clicked() {
        *pan = 0.0;
    }
    let (y, x) = (r.center().y, r.center().x + *pan / 100.0 * r.width() / 2.0);
    ui.painter().line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(3.0, theme::WIDGET_HOVER));
    ui.painter().line_segment([pos2(r.center().x, y), pos2(x, y)], Stroke::new(3.0, theme::TEXT_DIM));
    ui.painter().circle_filled(pos2(x, y), 4.5, theme::ON);
    resp.on_hover_text(side_name(*pan));
}

fn fader(ui: &mut egui::Ui, v: &mut f32, level: &[f32]) {
    let h = ui.available_height() - 46.0;
    let (r, _) = ui.allocate_exact_size(vec2(60.0, h), Sense::hover());
    let mut at = fader_at(*v);
    let mut side = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(r.min, vec2(32.0, h))));
    side.spacing_mut().slider_width = h;
    let s = upright(&mut side, egui::Slider::new(&mut at, 0.0..=1.0).vertical().show_value(false));
    if s.changed() {
        *v = fader_db(at);
    }
    if s.double_clicked() {
        *v = 0.0;
    }
    for (k, l) in level.iter().enumerate() {
        let x = if level.len() > 1 { 36.0 + 7.0 * k as f32 } else { 38.0 };
        meter(ui.painter(), Rect::from_min_size(pos2(r.left() + x, r.top() + 2.0), vec2(5.0, h - 4.0)), *l);
    }
    for d in [0.0, -12.0, -24.0, -48.0] {
        let y = r.bottom() - 2.0 - (fader_at(d) / fader_at(0.0)).min(1.0) * (h - 4.0);
        ui.painter().text(pos2(r.left() + 52.0, y.max(r.top() + 5.0)), Align2::LEFT_CENTER, format!("{:.0}", d.abs()), FontId::proportional(9.0), theme::TEXT_DIM);
    }
    ui.label(RichText::new(db(*v)).size(11.5));
}

/// How loud the whole mix is, against what it is made for. While it plays, how loud it is
/// right now.
fn loudness(ui: &mut egui::Ui, page: &mut Page) {
    ui.spacing_mut().item_spacing.y = 5.0;
    let live = page.playing().then_some(page.engine.levels.short).filter(|l| *l > -69.0);
    heading(ui, if live.is_some() { "Loudness now" } else { "Loudness" });
    let m = page.engine.measured.as_ref().map(|m| (m.numbers.lufs, m.numbers.peak, m.numbers.range));
    let now = live.or(m.map(|m| m.0)).filter(|l| *l > -69.0);
    let (_, goal) = TARGETS[page.doc.target.min(4)];
    ui.horizontal(|ui| {
        ui.label(RichText::new(now.map_or("–".into(), |n| format!("{n:.1}"))).size(28.0).color(Color32::WHITE));
        ui.label(RichText::new("LUFS").size(11.5).color(theme::TEXT_DIM));
        if page.engine.jobs.iter().any(|j| j.name == "Measure") {
            ui.add(egui::Spinner::new().size(12.0));
        }
    });
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 12.0), Sense::hover());
    let x = |l: f32| r.left() + ((l + 36.0) / 36.0).clamp(0.0, 1.0) * r.width();
    let line = |a: f32, b: f32| Rect::from_min_max(pos2(a, r.center().y - 2.5), pos2(b, r.center().y + 2.5));
    ui.painter().rect_filled(line(r.left(), r.right()), CornerRadius::same(2), theme::BG);
    if let Some(now) = now {
        ui.painter().rect_filled(line(r.left(), x(now)), CornerRadius::same(2), if (now - goal).abs() <= 1.5 { theme::GOOD } else { theme::CARE });
    }
    ui.painter().line_segment([pos2(x(goal), r.top()), pos2(x(goal), r.bottom())], Stroke::new(2.0, theme::ON));
    ui.horizontal(|ui| {
        ui.label(RichText::new("For").size(12.5).color(theme::TEXT_DIM));
        target(ui, "audio_target", &mut page.doc.target);
    });
    for (name, v) in [("Highest peak", m.map(|m| format!("{:.1} dB", m.1))), ("Range", m.map(|m| format!("{:.1} LU", m.2)))] {
        ui.horizontal(|ui| {
            ui.label(RichText::new(name).size(12.0).color(theme::TEXT_DIM));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new(v.unwrap_or("–".into())).size(12.0)));
        });
    }
    ui.add_space(2.0);
    if accent_button(ui, &format!("Match {goal:.0}")) {
        page.deed(Deed::MatchLoudness);
    }
}

/// What the finished sound is made for.
pub fn target(ui: &mut egui::Ui, id: &str, now: &mut usize) {
    egui::ComboBox::from_id_salt(id).selected_text(TARGETS[(*now).min(4)].0).width(ui.available_width()).show_ui(ui, |ui| {
        for (i, (name, l)) in TARGETS.iter().enumerate() {
            ui.selectable_value(now, i, format!("{name}  {l:.0} LUFS"));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fader_lands_where_it_was_left() {
        for v in [-48.0, -12.0, -3.0, 0.0, 6.0] {
            assert!((fader_db(fader_at(v)) - v).abs() < 0.05, "{v}");
        }
        assert!(fader_at(0.0) > 0.7, "0 dB is near the top");
        assert_eq!(db(-60.0), "-∞ dB");
    }

    #[test]
    fn the_drawn_curve_is_the_one_that_is_heard() {
        let mut e = SoundEffect::new(EQ);
        e.values[5] = 6.0;
        let at = |e: &SoundEffect, hz: f32| fx::bands(&e.values).iter().map(|f| f.response(hz)).sum::<f32>();
        assert!((at(&e, 1000.0) - 6.0).abs() < 0.1 && at(&e, 60.0).abs() < 0.3);
    }

    #[test]
    fn tapping_along_sets_the_tempo() {
        let mut p = Page::default();
        for k in 0..6 {
            p.tap_tempo(10.0 + k as f64 * 0.5);
        }
        assert_eq!(p.doc.tempo, 120.0);
        p.tap_tempo(30.0);
        assert_eq!((p.doc.tempo, p.taps.len()), (120.0, 1), "a long wait starts again");
    }
}
