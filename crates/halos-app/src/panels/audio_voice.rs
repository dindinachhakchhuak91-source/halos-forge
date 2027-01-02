//! The easy part of the Audio Edit page: the Voice card. One button fixes a voice; under it
//! are the three things people ask for: take the noise away, better quality, another sound.
//! Each is one dropdown; its finer controls fold out under it, one at a time.
//! What is set here is heard at once, also while it plays (`halos_audio::fx`).

use egui::{Align2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Stroke, pos2, vec2};
use egui_phosphor::regular as icon;
use halos_audio::deeds::{self, Deed};
use halos_core::sound::Kind;
use halos_core::sound_fx::{LEVELS, NOISES, QUALITIES, STYLES, Voice};

use halos_voice::voices::VOICES;

use super::anim_tasks::row;
use super::audio::Page;
use super::audio_desk::Ask;
use super::audio_look::color as tint;
use super::audio_side::slide;
use crate::theme;

/// One of a few, side by side over the whole width. True when another was picked.
pub fn choose(ui: &mut egui::Ui, now: Option<usize>, names: &[(&str, &str)]) -> Option<usize> {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::same(7), theme::BG);
    let w = r.width() / names.len() as f32;
    let mut picked = None;
    for (i, (name, tip)) in names.iter().enumerate() {
        let b = Rect::from_min_size(pos2(r.left() + w * i as f32, r.top()), vec2(w, r.height())).shrink(2.0);
        let resp = ui.interact(b, ui.scope_id().with(("choose", names[0].0, i)), Sense::click());
        let on = now == Some(i);
        if on || resp.hovered() {
            ui.painter().rect_filled(b, CornerRadius::same(5), if on { theme::ACCENT_SOFT } else { theme::WIDGET });
        }
        ui.painter().text(b.center(), Align2::CENTER_CENTER, name, FontId::proportional(11.5), if on { Color32::WHITE } else { theme::TEXT_DIM });
        let resp = if tip.is_empty() { resp } else { resp.on_hover_text(*tip) };
        if resp.clicked() && !on {
            picked = Some(i);
        }
    }
    picked
}

/// One of many, by name, in a dropdown. True when another was picked.
pub fn list(ui: &mut egui::Ui, id: &str, w: f32, now: Option<usize>, names: &[(&str, &str)]) -> Option<usize> {
    pick(ui, id, w, now, names, false)
}

/// [`list`]; `told`: what each is stands beside its name, for names that don't say it.
fn pick(ui: &mut egui::Ui, id: &str, w: f32, now: Option<usize>, names: &[(&str, &str)], told: bool) -> Option<usize> {
    let mut picked = None;
    egui::ComboBox::from_id_salt(id).selected_text(now.map_or("Custom", |i| names[i].0)).width(w).height(500.0).show_ui(ui, |ui| {
        // Close together, so the longest list shows whole.
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.spacing_mut().interact_size.y = 23.0;
        ui.spacing_mut().button_padding.y = 2.0;
        for (i, (name, tip)) in names.iter().enumerate() {
            let r = if told {
                ui.add(egui::Button::selectable(now == Some(i), *name).shortcut_text(*tip).min_size(vec2(210.0, 0.0)))
            } else {
                ui.selectable_label(now == Some(i), *name)
            };
            let r = if told || tip.is_empty() { r } else { r.on_hover_text(*tip) };
            if r.clicked() {
                picked = Some(i);
            }
        }
    });
    picked
}

/// A name `w` wide at the left, and what `add` draws in the rest of the row.
pub fn field(ui: &mut egui::Ui, name: &str, w: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (r, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, name, FontId::proportional(12.5), theme::TEXT_DIM);
        add(ui);
    });
}

/// What few people need, folded away until asked for.
pub fn more(ui: &mut egui::Ui, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(2.0);
    egui::CollapsingHeader::new(RichText::new("More").size(12.5)).id_salt(id).show_unindented(ui, add);
}

/// A quiet button over the whole width (or part of it).
pub fn wide(ui: &mut egui::Ui, w: f32, text: &str, tip: &str) -> bool {
    ui.add_sized([w, 26.0], egui::Button::new(RichText::new(text).size(12.5))).on_hover_text(tip).clicked()
}

const NEW_VOICE: &str = "New Voice";

/// What the Advance Voice Changer is set to.
#[derive(Clone, Default)]
pub struct Changer {
    /// The picked one of [`VOICES`], until it is made.
    pub voice: Option<usize>,
    pitch: f32,
    same_pitch: bool,
}

/// Somebody else says it: one dropdown, and a button that does it.
fn changer(ui: &mut egui::Ui, page: &mut Page) {
    let busy = page.engine.jobs.iter().any(|j| j.name == "Change the voice");
    let heard = page.one_to_work_on().and_then(|id| page.doc.sound(id)).and_then(deeds::voice_of);
    // Made: the sound itself says who speaks now.
    page.changer.voice = page.changer.voice.filter(|v| heard != Some(*v));
    let sounds: Vec<_> = page.work_on().into_iter().filter(|id| page.doc.find(*id).is_some_and(|(t, k)| !page.doc.tracks[t].locked && !page.doc.tracks[t].sounds[k].locked)).collect();
    let names: Vec<(&str, &str)> = [("As Recorded", "")].into_iter().chain(VOICES.iter().map(|v| (v.name, v.about))).collect();
    let now = page.changer.voice.or(heard).map_or(0, |v| v + 1);
    super::heading(ui, "Advance Voice Changer");
    let mut set = page.changer.clone();
    let picked = part(ui, &mut page.voice_part, 3, NEW_VOICE, Some(now), &names, |ui| {
        slide(ui, "Pitch", &mut set.pitch, -12.0..=12.0, 0.0, " st");
        ui.checkbox(&mut set.same_pitch, RichText::new("Keep the Melody").size(12.5)).on_hover_text("For singing: it stays in its key. Otherwise it moves to where the new voice speaks");
    });
    page.changer = set;
    match picked {
        Some(0) => {
            page.changer.voice = None;
            if heard.is_some() {
                sounds.iter().for_each(|id| if let Some(s) = page.doc.sound_mut(*id) { deeds::as_recorded(s) });
                page.step = "Voice as recorded".into();
            }
        }
        Some(v) => page.changer.voice = Some(v - 1),
        None => {}
    }
    let Some(voice) = page.changer.voice.or(heard) else { return };
    let left = halos_voice::to_download().div_ceil(1_000_000);
    let text = match (busy, left) {
        (true, _) => "Changing the Voice…".into(),
        (_, 0) => "Change the Voice".to_string(),
        (_, mb) => format!("Get and Change the Voice, {mb} MB"),
    };
    let tip = if left > 0 { "Gets this part of Halos Encore once, from huggingface.co and nuget.org. It then works without the internet" } else { "Of the picked sounds, or all on this track. The recording is kept as a take" };
    let size = vec2(ui.available_width(), 28.0);
    if ui.add_enabled_ui(!busy, |ui| ui.add_sized(size, egui::Button::new(RichText::new(text).size(12.5)))).inner.on_hover_text(tip).clicked() {
        if sounds.is_empty() {
            page.said = "There is no sound to change, or it is locked".into();
            return;
        }
        let c = &page.changer;
        page.deed(Deed::ChangeVoice { sounds, voice, pitch: c.pitch, same_pitch: c.same_pitch });
    }
}

/// The voice as it is now: words in color, the noise between them in gray.
fn picture(ui: &mut egui::Ui, page: &mut Page) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(r, CornerRadius::same(7), theme::BG);
    let t = &page.doc.tracks[page.track];
    let (v, color) = (t.voice.clone(), tint(t.tint()));
    let one = page.one().and_then(|id| t.sounds.iter().find(|s| s.id == id)).or(t.sounds.iter().find(|s| s.holds(page.playhead))).or(t.sounds.first());
    let words = |text: &str| p.text(r.center(), Align2::CENTER_CENTER, text, FontId::proportional(11.5), theme::TEXT_DIM);
    let Some((media, from, len)) = one.map(|s| (s.media, s.offset, (s.len * s.rate()).min(9.0))) else {
        words("No voice on this track yet");
        return;
    };
    let pcm = match page.pcm(media) {
        Ok(pcm) => pcm,
        Err(Ok(_)) => {
            words("Reading it…");
            return;
        }
        Err(Err(e)) => {
            words(&e);
            return;
        }
    };
    let (keep, even) = if v.after { (1.0 - v.noise / 100.0, v.even / 100.0) } else { (1.0, 0.0) };
    let inner = r.shrink2(vec2(8.0, 5.0));
    let n = (inner.width() / 3.0) as usize;
    let peaks: Vec<f32> = (0..n).map(|i| pcm.peak_between(from + len * i as f64 / n as f64, from + len * (i + 1) as f64 / n as f64)).collect();
    // The quiet tenth of it is the noise; the loudest fills the picture.
    let mut order = peaks.clone();
    order.sort_by(f32::total_cmp);
    let floor = order[n / 10] * 1.5;
    let top = order[n - 1].max(0.02);
    let h = inner.height() / 2.0;
    for (i, peak) in peaks.iter().enumerate() {
        let x = inner.left() + (i as f32 + 0.5) * 3.0;
        let bar = |v: f32, c: Color32| {
            p.line_segment([pos2(x, inner.center().y - v * h), pos2(x, inner.center().y + v * h)], Stroke::new(1.8, c));
        };
        if *peak > floor * 1.6 {
            bar((peak / top).powf(0.72 * (1.0 - 0.45 * even)), color);
        }
        let gray = (peak.min(floor) / top).powf(0.72) * keep;
        bar(gray.max(0.03), Color32::from_gray(if keep > 0.05 { 118 } else { 60 }));
    }
}

/// Which noises go, in a few words.
fn noises(v: &Voice) -> String {
    let on: Vec<&str> = NOISES.iter().zip(v.remove).filter(|(_, on)| *on).map(|(n, _)| n.0).collect();
    match on.len() {
        0 => "Nothing".into(),
        n if n == NOISES.len() => "Everything".into(),
        1..=3 => on.join(", "),
        n => format!("{}, {} and {} more", on[0], on[1], n - 2),
    }
}

/// One thing to change: its name, a dropdown, and a button for the finer controls under it.
fn part(ui: &mut egui::Ui, open: &mut Option<usize>, i: usize, name: &str, now: Option<usize>, names: &[(&str, &str)], fine: impl FnOnce(&mut egui::Ui)) -> Option<usize> {
    let mut picked = None;
    let mut out = *open == Some(i);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let (r, _) = ui.allocate_exact_size(vec2(92.0, 28.0), Sense::hover());
        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, name, FontId::proportional(13.0), theme::TEXT);
        let w = ui.available_width() - 32.0;
        picked = pick(ui, name, w, now, names, name == NEW_VOICE);
        let (r, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
        if out || resp.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(6), if out { theme::ACCENT_SOFT } else { theme::WIDGET_HOVER });
        }
        ui.painter().text(r.center(), Align2::CENTER_CENTER, icon::SLIDERS_HORIZONTAL, FontId::proportional(15.0), if out { Color32::WHITE } else { theme::TEXT_DIM });
        if resp.on_hover_text(if out { "Fold" } else { "Fine-tune" }).clicked() {
            out = !out;
            *open = out.then_some(i);
        }
    });
    if out {
        egui::Frame::new().fill(Color32::from_gray(23)).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::same(7)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            fine(ui);
        });
    }
    picked
}

pub fn card(ui: &mut egui::Ui, page: &mut Page) {
    let track = page.track;
    let others = page.doc.tracks.iter().filter(|t| t.kind == Kind::Voice && !t.group).count() > 1;
    let kept: Vec<(String, Voice)> = page.engine.shelf.voices.clone();
    let (mut copy, mut learn, mut like, mut keep, mut forget) = (false, false, false, None, None);

    let fix = egui::Button::new(RichText::new(format!("{}  Fix My Voice", icon::MAGIC_WAND)).size(14.0).strong().color(Color32::WHITE));
    if ui.add_sized([ui.available_width(), 34.0], fix.fill(theme::ACCENT)).on_hover_text("Takes the noise away and makes the voice clear, close and even, in one go").clicked() {
        page.doc.tracks[track].voice.fix();
        page.step = "Fixed the voice".into();
    }
    ui.add_space(2.0);
    picture(ui, page);
    let was = page.doc.tracks[track].voice.clone();
    let taught = page.doc.tracks[track].noise_print.is_some();
    let open = &mut page.voice_part;
    let v = &mut page.doc.tracks[track].voice;
    if let Some(i) = choose(ui, Some(v.after as usize), &[("Before", "As it was recorded"), ("After", "With everything set here")]) {
        v.after = i == 1;
    }
    ui.add_space(6.0);

    let level = LEVELS.iter().position(|l| l.1 == v.noise);
    let levels = [("Off", ""), ("Light", "Takes the edge off, most natural"), ("Strong", "For a noisy room"), ("Voice Only", "Takes away everything that is not a voice")];
    let picked = part(ui, open, 0, "Remove Noise", level, &levels, |ui| {
        slide(ui, "Amount", &mut v.noise, 0.0..=100.0, 0.0, "%");
        field(ui, "Noises", 62.0, |ui| {
            // Stays open, to tick several.
            egui::ComboBox::from_id_salt("audio_noises").selected_text(noises(v)).truncate().width(ui.available_width()).height(500.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show_ui(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for ((name, tip), on) in NOISES.iter().zip(&mut v.remove) {
                    if row(ui, if *on { icon::CHECK } else { "" }, name, "").on_hover_text(*tip).clicked() {
                        *on = !*on;
                    }
                }
            });
        });
        let w = ui.available_width();
        let name = if taught { "Noise Learned: Learn Again" } else { "Learn From a Quiet Part" };
        if wide(ui, w, name, "Pick a part with only noise in it, for a cleaner result. With nothing picked, the quietest part is used") {
            learn = true;
        }
    });
    if let Some(i) = picked {
        v.noise = LEVELS[i].1;
    }

    // None of them once a slider was moved by hand.
    let set = [v.clarity, v.warmth, v.close, v.even];
    let quality = QUALITIES.iter().position(|q| q.2 == set);
    let picked = part(ui, open, 1, "Quality", quality, &QUALITIES.map(|q| (q.0, q.1)), |ui| {
        for (name, value) in [("Clarity", &mut v.clarity), ("Warmth", &mut v.warmth), ("Closeness", &mut v.close), ("Evenness", &mut v.even)] {
            slide(ui, name, value, 0.0..=100.0, 0.0, "%");
        }
    });
    if let Some(i) = picked {
        v.set_quality(i);
    }

    let picked = part(ui, open, 2, "Sounds Like", Some(v.style), &STYLES.map(|s| (s.0, s.1)), |ui| {
        if v.style > 0 {
            slide(ui, "Amount", &mut v.amount, 0.0..=100.0, 100.0, "%");
        }
        slide(ui, "Pitch", &mut v.pitch, -12.0..=12.0, STYLES[v.style].2.0, " st");
        slide(ui, "Body", &mut v.body, -12.0..=12.0, STYLES[v.style].2.1, " st");
    });
    if let Some(i) = picked {
        v.set_style(i);
    }

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let mine = ui.add_sized([ui.available_width() - 30.0, 26.0], egui::Button::new(RichText::new(format!("My Voices  {}", icon::CARET_DOWN)).size(12.5))).on_hover_text("Keep these settings and use them again");
        egui::Popup::menu(&mine).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_width(mine.rect.width() - 14.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, (name, set)) in kept.iter().enumerate() {
                let r = row(ui, icon::USER_SOUND, name, if v == set { icon::CHECK } else { "" });
                egui::Popup::context_menu(&r).show(|ui| {
                    if row(ui, icon::TRASH, "Remove", "").clicked() {
                        forget = Some(i);
                    }
                });
                if r.on_hover_text("Right-click to remove").clicked() {
                    *v = Voice { after: true, ..set.clone() };
                }
            }
            if !kept.is_empty() {
                ui.separator();
            }
            let id = egui::Id::unique("audio_voice_name");
            let mut name = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut name).hint_text("Name this voice").desired_width(ui.available_width() - 34.0));
                if ui.add_enabled(!name.trim().is_empty(), egui::Button::new(icon::FLOPPY_DISK)).on_hover_text("Keep these settings to use on other recordings").clicked() {
                    keep = Some(std::mem::take(&mut name).trim().to_string());
                    ui.close();
                }
            });
            ui.data_mut(|d| d.insert_temp(id, name));
            if row(ui, icon::EAR, "Match Another Recording…", "").on_hover_text("Sound like the voice in another file").clicked() {
                like = true;
            }
            if others && row(ui, icon::USERS, "Use on Every Voice", "").on_hover_text("The same settings on all the voice tracks").clicked() {
                copy = true;
            }
        });
        let undo = egui::Button::new(RichText::new(icon::ARROW_COUNTER_CLOCKWISE).size(15.0)).frame(false);
        if ui.add_enabled_ui(v.changed(), |ui| ui.add_sized([26.0, 26.0], undo)).inner.on_hover_text("Back to the recording").clicked() {
            *v = Voice::default();
        }
    });
    // Moved while it was off: it is heard again.
    if v.after == was.after && *v != was {
        v.after = true;
    }
    let (v, id) = (v.clone(), page.doc.tracks[track].id);
    if copy {
        page.doc.tracks.iter_mut().filter(|t| t.kind == Kind::Voice && !t.group).for_each(|t| t.voice = v.clone());
        page.said = "Every voice has these settings".into();
    }
    if let Some(name) = keep {
        page.engine.shelf.voices.retain(|k| k.0 != name);
        page.engine.shelf.voices.push((name.clone(), v));
        page.save_shelf();
        page.said = format!("{name} is in My Voices");
    }
    if let Some(i) = forget {
        page.engine.shelf.voices.remove(i);
        page.save_shelf();
    }
    if learn {
        page.deed(Deed::LearnNoise { track: id, part: page.range });
    }
    if like {
        page.asks.push(Ask::Like(id));
    }
    ui.add_space(6.0);
    changer(ui, page);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_noise_list_says_what_it_takes_away() {
        let mut v = Voice::default();
        assert_eq!(noises(&v), "Hiss, Hum, Echo");
        v.remove[3..6].fill(true);
        assert_eq!(noises(&v), "Hiss, Hum and 4 more");
        v.remove.fill(true);
        assert_eq!(noises(&v), "Everything");
        v.remove.fill(false);
        assert_eq!(noises(&v), "Nothing");
    }

    #[test]
    fn one_button_fixes_a_voice_and_keeps_who_it_is() {
        let mut v = Voice::default();
        assert!(!v.changed());
        v.set_style(1);
        v.fix();
        assert!(v.changed() && v.after && v.noise > 0.0);
        assert_eq!((v.style, v.pitch), (1, STYLES[1].2.0), "the picked sound stays");
        assert_eq!([v.clarity, v.warmth, v.close, v.even], QUALITIES[v.quality].2);
        assert!(LEVELS.iter().any(|l| l.1 == v.noise), "the fix is one of the named levels");
    }
}
