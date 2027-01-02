//! Halos Encore (in the top menu): a window with every AI model of Halos, which of them are
//! on this computer, and which one works right now.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use egui::RichText;
use halos_agent::encore_tools as parts;
use halos_audio::measure::Work;
use halos_encore::Part;

use crate::connect::{button, row};
use crate::theme;

struct Getting {
    part: Part,
    work: Work,
    done: Receiver<Result<(), String>>,
}

#[derive(Default)]
pub struct EncoreWindow {
    open: bool,
    /// Each part: the bytes to download, and why it can't run here.
    parts: Vec<(Part, u64, Option<String>)>,
    awake: Option<Part>,
    looked: Option<Instant>,
    getting: Option<Getting>,
    notice: String,
}

impl EncoreWindow {
    pub fn open(&mut self) {
        self.open = true;
        self.notice.clear();
        self.looked = None;
    }

    /// Looks at the disk now and then, not every frame.
    fn look(&mut self) {
        if self.looked.is_some_and(|t| t.elapsed() < Duration::from_millis(900)) {
            return;
        }
        self.looked = Some(Instant::now());
        self.parts = Part::ALL.map(|p| (p, parts::to_download(p), parts::needs(p))).to_vec();
        self.awake = halos_encore::active();
    }

    /// Also while the window is closed: a download goes on.
    pub fn show(&mut self, ctx: &egui::Context) {
        if let Some(g) = &self.getting {
            let r = match g.done.try_recv() {
                Ok(r) => Some(r),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err("it stopped unexpectedly".into())),
            };
            if let Some(r) = r {
                self.notice = match r {
                    Ok(()) => format!("{} is ready. It works without the internet now.", g.part.name()),
                    Err(e) if e == "Stopped" => "Stopped. It goes on from here next time.".into(),
                    Err(e) => format!("Couldn't get {}: {e}", g.part.name()),
                };
                (self.getting, self.looked) = (None, None);
            }
        }
        if !self.open {
            return;
        }
        let builder = egui::ViewportBuilder::default().with_title("Halos Encore — Halos Forge").with_inner_size([520.0, 474.0]).with_resizable(false).with_icon(theme::app_icon_cached());
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("halos_encore"), builder, |ui, _class| {
            if ui.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) {
                self.open = false;
            }
            self.look();
            ui.ctx().request_repaint_after(Duration::from_millis(if self.getting.is_some() { 200 } else { 1000 }));
            egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::symmetric(20, 16))).show(ui, |ui| self.contents(ui));
        });
    }

    pub(crate) fn contents(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.label(RichText::new(halos_encore::NAME).size(18.0).strong());
        ui.label(RichText::new("The AI models in Halos. Only the one in use is awake; then it closes.").color(theme::TEXT_DIM));
        ui.add_space(6.0);
        let mut get = None;
        for (p, left, needs) in &self.parts {
            let word = |ui: &mut egui::Ui, t: &str, c| ui.label(RichText::new(t).size(12.5).color(c));
            let getting = self.getting.as_ref();
            row(ui, p.name(), p.about(), false, |ui| {
                if self.awake == Some(*p) {
                    word(ui, "Working", theme::ON);
                } else if let Some(g) = getting.filter(|g| g.part == *p) {
                    if ui.small_button("Stop").clicked() {
                        g.work.stop();
                    }
                    ui.add(egui::ProgressBar::new(g.work.progress.get()).desired_width(90.0).desired_height(6.0).fill(theme::ON));
                } else if let Some(n) = needs {
                    word(ui, "Not on this PC", theme::TEXT_DIM).on_hover_text(n);
                } else if *left == 0 {
                    word(ui, "Ready", theme::GOOD);
                } else if ui.add_enabled_ui(getting.is_none(), |ui| button(ui, &format!("Get, {} MB", left.div_ceil(1_000_000)), false)).inner {
                    get = Some(*p);
                }
            });
        }
        if let Some(part) = get {
            self.get(part, ui.ctx());
        }
        ui.add_space(4.0);
        let text = if self.notice.is_empty() { "They run on this computer: nothing you make is sent anywhere. Downloads come from huggingface.co and nuget.org." } else { &self.notice };
        ui.label(RichText::new(text).size(12.0).color(if self.notice.is_empty() { theme::TEXT_DIM } else { theme::TEXT }));
    }

    fn get(&mut self, part: Part, ctx: &egui::Context) {
        self.notice.clear();
        let (tx, done) = channel();
        let (work, ctx) = (Work::default(), ctx.clone());
        let w = work.clone();
        let r = std::thread::Builder::new().name("halos-encore-get".into()).spawn(move || {
            let _ = tx.send(parts::install(part, &w));
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        });
        match r {
            Ok(_) => self.getting = Some(Getting { part, work, done }),
            Err(e) => self.notice = e.to_string(),
        }
    }

    #[cfg(test)]
    pub(crate) fn for_picture(awake: Option<Part>) -> EncoreWindow {
        let mut w = EncoreWindow { open: true, ..Default::default() };
        w.look();
        w.awake = awake;
        (w.parts[1].1, w.parts[4].1) = (0, 0);
        w
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_lists_every_part_and_says_which_one_works() {
        let mut w = EncoreWindow::for_picture(Some(Part::Voice));
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| w.contents(ui));
        out.textures_delta.clear();
        let mut said = String::new();
        fn read(s: &egui::Shape, to: &mut String) {
            match s {
                egui::Shape::Text(t) => {
                    to.push_str(t.galley.text());
                    to.push('\n');
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| read(s, to)),
                _ => {}
            }
        }
        out.shapes.iter().for_each(|s| read(&s.shape, &mut said));
        assert!(Part::ALL.iter().all(|p| said.contains(p.name())), "{said}");
        assert!(said.contains("Working") && said.contains("Ready"), "{said}");
        assert!(w.getting.is_none(), "nothing is downloaded by looking");
    }
}
