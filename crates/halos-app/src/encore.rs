//! Halos Encore: getting its models, and the window (in the top menu) with every one of them,
//! which are on this computer, and which one works right now.
//!
//! Every tool that uses a model shows [`offer`] in the place of its own controls until the
//! model is there, so that nobody thinks it can be used right away.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use egui::{Align, Align2, Color32, FontId, Layout, RichText, Sense, Stroke, vec2};
use egui_phosphor::regular as icon;
use halos_agent::encore_tools::{self as parts, Getting, State};
use halos_audio::measure::Work;
use halos_encore::Part;

use crate::connect::row;
use crate::theme;

/// Bytes still to download. Looks at the disk now and then, not every frame.
pub fn left(part: Part) -> u64 {
    static SEEN: Mutex<Option<(u64, HashMap<&'static str, (Instant, u64)>)>> = Mutex::new(None);
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let ended = parts::ended();
    let (_, all) = match &mut *seen {
        Some(s) if s.0 == ended => s,
        s => s.insert((ended, HashMap::new())),
    };
    match all.get(part.id()) {
        Some((t, n)) if t.elapsed() < Duration::from_secs(1) => *n,
        _ => {
            let n = parts::to_download(part);
            all.insert(part.id(), (Instant::now(), n));
            n
        }
    }
}

pub fn mb(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(1_000_000))
}

/// Downloads a part, beside the app. What came of it is in [`parts::state`].
fn start(part: Part, ctx: &egui::Context) {
    // Tests that press every button must not download.
    if cfg!(test) && std::env::var_os("HALOS_GET_HERE").is_none() {
        return;
    }
    let Ok(g) = Getting::begin(part, &Work::default()) else { return };
    let ctx = ctx.clone();
    // If no thread can be made, `g` is dropped and says that it failed.
    let _ = std::thread::Builder::new().name("halos-encore-get".into()).spawn(move || {
        let _ = g.run();
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    });
}

/// The round download button, or how far it is once clicked. From the right to the left.
fn end(ui: &mut egui::Ui, part: Part, bytes: u64) {
    if let Some(State::Going(work)) = parts::state(part) {
        ui.ctx().request_repaint_after(Duration::from_millis(200));
        if ui.add(egui::Button::new(RichText::new(icon::X).size(11.0)).frame(false)).on_hover_text("Stop. It goes on from here next time").clicked() {
            work.stop();
        }
        ui.add(egui::ProgressBar::new(work.progress.get()).desired_width(64.0).desired_height(6.0).fill(theme::ON));
        return;
    }
    let (r, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), format!("Download {}", part.name())));
    let (fill, ink) = if resp.hovered() { (Color32::WHITE, theme::ON_INK) } else { (theme::ON, theme::ON_INK) };
    ui.painter().circle(r.center(), 12.0, fill, Stroke::NONE);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, icon::DOWNLOAD_SIMPLE, FontId::proportional(14.0), ink);
    let tip = format!("Download, {}. Only once, from {}. It then works without the internet", mb(bytes), if matches!(part, Part::Words | Part::WordsBest) { "huggingface.co" } else { "huggingface.co and nuget.org" });
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
        start(part, ui.ctx());
    }
}

/// How far a download is. They come one after the other.
fn how_far(part: Part, work: &Work) -> String {
    let at = work.progress.get();
    let other = || Part::ALL.iter().any(|p| *p != part && matches!(parts::state(*p), Some(State::Going(w)) if w.progress.get() > 0.0));
    if at > 0.0 {
        format!("{:.0}%", at * 100.0)
    } else if other() {
        "Waiting".into()
    } else {
        "Starting…".into()
    }
}

/// What to say under the name, and why it failed.
fn below(part: Part, bytes: u64) -> (String, Option<String>) {
    match parts::state(part) {
        Some(State::Going(w)) if w.progress.get() > 0.0 => (format!("Downloading, {}", how_far(part, &w)), None),
        Some(State::Going(w)) => (how_far(part, &w), None),
        Some(State::Failed(e)) => ("It didn't work. Try again".into(), Some(e)),
        None => (format!("{}, only once", mb(bytes)), None),
    }
}

/// Stands where a tool's controls will be until its model is there: what to download, and a
/// round button that does it. True when it is there; then nothing is drawn.
pub fn offer(ui: &mut egui::Ui, part: Part, title: &str) -> bool {
    let bytes = left(part);
    if bytes == 0 {
        return true;
    }
    egui::Frame::new().fill(theme::WIDGET).corner_radius(7).inner_margin(egui::Margin::symmetric(10, 5)).show(ui, |ui| {
        let w = ui.available_width();
        ui.allocate_ui_with_layout(vec2(w, 32.0), Layout::right_to_left(Align::Center), |ui| {
            end(ui, part, bytes);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let (text, why) = below(part, bytes);
                // While it goes on, the line under it says so; the name needs the room.
                let title = if matches!(parts::state(part), Some(State::Going(_))) { title.trim_start_matches("Download ") } else { title };
                ui.add(egui::Label::new(RichText::new(title).size(12.5)).truncate());
                let r = ui.add(egui::Label::new(RichText::new(text).size(11.0).color(if why.is_some() { theme::CARE } else { theme::TEXT_DIM })).truncate());
                if let Some(e) = why {
                    r.on_hover_text(e);
                }
            });
        });
    });
    false
}

#[derive(Default)]
pub struct EncoreWindow {
    open: bool,
    awake: Option<Part>,
    /// Why one can't run here; found once each time the window opens.
    needs: Vec<(Part, String)>,
}

impl EncoreWindow {
    pub fn open(&mut self) {
        self.open = true;
        self.needs = Part::ALL.into_iter().filter_map(|p| Some((p, parts::needs(p)?))).collect();
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        let builder = egui::ViewportBuilder::default().with_title("Halos Encore — Halos Forge").with_inner_size([520.0, 474.0]).with_resizable(false).with_icon(theme::app_icon_cached());
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("halos_encore"), builder, |ui, _class| {
            if ui.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) {
                self.open = false;
            }
            if cfg!(not(test)) {
                self.awake = halos_encore::active();
            }
            ui.ctx().request_repaint_after(Duration::from_secs(1));
            egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::symmetric(20, 16))).show(ui, |ui| self.contents(ui));
        });
    }

    pub(crate) fn contents(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.label(RichText::new(halos_encore::NAME).size(18.0).strong());
        ui.label(RichText::new("The AI models in Halos. Only the one in use is awake; then it closes.").color(theme::TEXT_DIM));
        ui.add_space(6.0);
        let mut failed = None;
        for p in Part::ALL {
            row(ui, p.name(), p.about(), false, |ui| {
                let word = |ui: &mut egui::Ui, t: &str, c| ui.label(RichText::new(t).size(12.5).color(c));
                let bytes = left(p);
                if self.awake == Some(p) {
                    word(ui, "Working", theme::ON);
                } else if let Some((_, n)) = self.needs.iter().find(|n| n.0 == p) {
                    word(ui, "Not on this PC", theme::TEXT_DIM).on_hover_text(n);
                } else if bytes == 0 {
                    word(ui, "Ready", theme::GOOD);
                } else {
                    end(ui, p, bytes);
                    word(ui, &match parts::state(p) {
                        Some(State::Going(w)) => how_far(p, &w),
                        _ => mb(bytes),
                    }, theme::TEXT_DIM);
                }
            });
            if let Some(State::Failed(e)) = parts::state(p) {
                failed = Some(format!("Couldn't download {}: {e}", p.name()));
            }
        }
        ui.add_space(4.0);
        let (text, c) = match failed {
            Some(e) => (e, theme::CARE),
            None => ("They run on this computer: nothing you make is sent anywhere. Downloads come from huggingface.co and nuget.org.".into(), theme::TEXT_DIM),
        };
        ui.label(RichText::new(text).size(12.0).color(c));
    }

    #[cfg(test)]
    pub(crate) fn for_picture(awake: Option<Part>) -> EncoreWindow {
        EncoreWindow { open: true, awake, needs: Vec::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(ctx: &egui::Context, input: egui::RawInput, add: impl FnMut(&mut egui::Ui)) -> (String, Vec<egui::Rect>) {
        fn read(s: &egui::Shape, to: &mut String, round: &mut Vec<egui::Rect>) {
            match s {
                egui::Shape::Text(t) => {
                    to.push_str(t.galley.text());
                    to.push('\n');
                }
                egui::Shape::Circle(c) => round.push(c.visual_bounding_rect()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| read(s, to, round)),
                _ => {}
            }
        }
        let mut out = ctx.run_ui(input, add);
        out.textures_delta.clear();
        let (mut t, mut round) = (String::new(), Vec::new());
        out.shapes.iter().for_each(|s| read(&s.shape, &mut t, &mut round));
        (t, round)
    }

    #[test]
    fn it_lists_every_part_and_says_which_one_works() {
        let mut w = EncoreWindow::for_picture(Some(Part::Voice));
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let (t, _) = said(&ctx, Default::default(), |ui| w.contents(ui));
        assert!(Part::ALL.iter().all(|p| t.contains(p.name())) && t.contains("Working"), "{t}");
        assert!(Part::ALL.iter().all(|p| !matches!(parts::state(*p), Some(State::Going(_)))), "nothing is downloaded by looking");
    }

    /// Until it is there: what to download, with a round button; then how far it is.
    #[test]
    fn a_tool_offers_its_download_first() {
        // No other test uses this one.
        let p = Part::LightDetailed;
        if left(p) == 0 {
            return;
        }
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut ready = true;
        let (t, round) = said(&ctx, Default::default(), |ui| ready = offer(ui, p, "Download Detailed"));
        assert!(!ready && t.contains("Download Detailed") && t.contains("MB, only once") && round.len() == 1, "{t}");
        let w = Work::default();
        w.progress.set(0.42);
        let g = Getting::begin(p, &w).unwrap();
        let (t, round) = said(&ctx, Default::default(), |ui| ready = offer(ui, p, "Download Detailed"));
        assert!(!ready && t.contains("Detailed") && !t.contains("Download D") && t.contains("Downloading, 42%") && round.is_empty(), "{t}");
        // It broke off: said, and the button is back.
        drop(g);
        let (t, round) = said(&ctx, Default::default(), |ui| ready = offer(ui, p, "Download Detailed"));
        assert!(!ready && t.contains("Try again") && round.len() == 1, "{t}");
    }
}
