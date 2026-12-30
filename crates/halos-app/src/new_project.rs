//! The "New Project" dialog: shown when Halos starts and from File → New Project.
//! Asks for the project's name, frame size and rate, and what it is mainly for.
//! Animations get the animation frame rates (the same as the Animation workspace's) and
//! a custom rate of 1-120 fps.

use egui::{Color32, Rect, RichText, Stroke, pos2, vec2};
use egui_phosphor::regular as icon;
use halos_core::{FrameRate, Project, ProjectKind};

use crate::theme;

/// Frame size presets: (name, note, width, height). The cinema sizes are the DCI
/// (Digital Cinema) containers used for animated shorts and films; HD and 4K UHD are what
/// TV shows and streaming deliver in.
const SIZES: [(&str, &str, u32, u32); 11] = [
    ("1080p HD", "16:9", 1920, 1080),
    ("4K UHD", "16:9", 3840, 2160),
    ("720p HD", "16:9", 1280, 720),
    ("2K Flat", "1.85:1 · cinema", 1998, 1080),
    ("2K Scope", "2.39:1 · cinema", 2048, 858),
    ("2K DCI", "1.90:1 · cinema", 2048, 1080),
    ("4K DCI", "1.90:1 · cinema", 4096, 2160),
    ("HD Widescreen", "2.39:1 · letterbox", 1920, 804),
    ("Vertical", "9:16 · phone", 1080, 1920),
    ("Square", "1:1", 1080, 1080),
    ("Portrait", "4:5", 1080, 1350),
];
/// Canvas presets for drawings.
const CANVASES: [(&str, &str, u32, u32); 11] = [
    ("Square", "1:1", 2048, 2048),
    ("Screen HD", "16:9", 1920, 1080),
    ("4K", "16:9", 3840, 2160),
    ("A4", "300 dpi · print", 2480, 3508),
    ("A4 Landscape", "300 dpi · print", 3508, 2480),
    ("A5", "300 dpi · print", 1748, 2480),
    ("Photo 4 × 6 in", "300 dpi · print", 1800, 1200),
    ("Comic Page", "300 dpi · 6.6 × 10.2 in", 1988, 3056),
    ("Poster", "2:3", 2400, 3600),
    ("Post", "4:5 · social", 1080, 1350),
    ("Phone", "9:16", 1080, 1920),
];
/// Presets for pictures; those from [`PIXELS_FROM`] on are for pixel art.
pub const IMAGES: [(&str, &str, u32, u32); 11] = [
    ("Full HD", "16:9", 1920, 1080),
    ("Square", "1:1", 2048, 2048),
    ("4K", "16:9", 3840, 2160),
    ("Thumbnail", "16:9 · video", 1280, 720),
    ("Post", "4:5 · social", 1080, 1350),
    ("Phone", "9:16", 1080, 1920),
    ("A4", "300 dpi · print", 2480, 3508),
    ("Pixel Icon", "pixel art", 16, 16),
    ("Pixel Character", "pixel art", 32, 32),
    ("Pixel Scene", "pixel art", 64, 64),
    ("Pixel Large", "pixel art", 128, 128),
];
pub const PIXELS_FROM: usize = 7;
/// Index meaning "Custom" (after the presets; the lists are as long).
const CUSTOM: usize = SIZES.len();

/// The presets for a kind of project.
fn sizes(k: ProjectKind) -> &'static [(&'static str, &'static str, u32, u32); CUSTOM] {
    match k {
        ProjectKind::Drawing => &CANVASES,
        ProjectKind::Image => &IMAGES,
        _ => &SIZES,
    }
}

/// Frame rates for video (and every kind but Animation).
const RATES: [(&str, FrameRate); 6] = [
    ("24 fps", FrameRate::FPS_24),
    ("25 fps", FrameRate::FPS_25),
    ("29.97 fps", FrameRate::NTSC_2997),
    ("30 fps", FrameRate::FPS_30),
    ("60 fps", FrameRate::FPS_60),
    ("120 fps", FrameRate::FPS_120),
];

fn kind_icon(k: ProjectKind) -> &'static str {
    match k {
        ProjectKind::Video => icon::FILM_STRIP,
        ProjectKind::Audio => icon::WAVEFORM,
        ProjectKind::Image => icon::IMAGE,
        ProjectKind::Drawing => icon::PAINT_BRUSH,
        ProjectKind::Animation => icon::NOTE_PENCIL,
        ProjectKind::Converter => icon::ARROWS_CLOCKWISE,
        ProjectKind::Compressor => icon::ARROWS_IN,
    }
}

/// The window that comes first when Halos starts, before the dialog: what testers can
/// expect. True once Next is clicked. Goes away when Halos leaves alpha.
fn alpha_note(ui: &mut egui::Ui) -> bool {
    ui.set_width(WIDTH);
    ui.spacing_mut().item_spacing.y = 6.0;
    ui.horizontal(|ui| {
        theme::logo(ui, 44.0);
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(RichText::new("Halos Forge").size(20.0).strong().color(theme::TEXT));
            ui.label(RichText::new("Alpha Testing").color(theme::CARE));
        });
    });
    ui.add_space(14.0);
    ui.label(RichText::new("This app is still in alpha, and it's free to use.").size(14.0).color(theme::TEXT));
    ui.label(RichText::new("You will find bugs and missing features. Your feedback helps make it better.").size(14.0).color(theme::TEXT));
    ui.add_space(16.0);
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let next = egui::Button::new(RichText::new("Next").strong().color(Color32::WHITE)).fill(theme::ACCENT).min_size(vec2(110.0, 32.0));
            ui.add(next).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter))
        })
        .inner
    })
    .inner
}

/// What the user chose in the dialog.
pub enum Choice {
    Create(Project),
    /// "Open Existing…": the app shows the file picker.
    OpenExisting,
    /// Go on with unsaved work from a Halos that didn't close properly.
    Recover,
}

/// Width of the dialog's contents, and its margin.
const WIDTH: f32 = 560.0;
const MARGIN: f32 = 22.0;

/// Size of the window when Halos starts, with the alpha note on it (it then fits its height
/// to what it shows).
pub const STARTUP_SIZE: [f32; 2] = [WIDTH + 2.0 * MARGIN, 208.0];
/// About how high it is with the dialog.
const DIALOG_HEIGHT: f32 = 372.0;

pub struct NewProjectDialog {
    /// Name of a project with unsaved work to offer (see `autosave.rs`).
    pub recover: Option<String>,
    /// The alpha note comes first (when Halos starts).
    note: bool,
    open: bool,
    /// False on first launch: there is no project to go back to yet.
    can_cancel: bool,
    /// Focus the name field (with its text selected) on the dialog's first frame.
    focus_name: bool,
    name: String,
    kind: ProjectKind,
    size: usize,
    width: u32,
    height: u32,
    /// What is typed in the custom width and height boxes.
    width_text: String,
    height_text: String,
    /// Index into [`RATES`].
    rate: usize,
    /// An animation's frame rate (one of `FrameRate::ANIMATION_CHOICES`, or custom).
    anim_fps: i64,
    /// The animation's rate is typed in rather than picked.
    anim_custom: bool,
}

impl Default for NewProjectDialog {
    fn default() -> Self {
        NewProjectDialog { recover: None, note: false, open: false, can_cancel: true, focus_name: false, name: String::new(), kind: ProjectKind::Video, size: 0, width: 1920, height: 1080, width_text: "1920".into(), height_text: "1080".into(), rate: 3, anim_fps: 24, anim_custom: false }
    }
}

impl NewProjectDialog {
    /// Opens the dialog. Size, rate and kind keep their last choices.
    pub fn open(&mut self, can_cancel: bool) {
        self.open = true;
        self.can_cancel = can_cancel;
        self.note = !can_cancel;
        self.focus_name = true;
        self.name = "Untitled Project".into();
    }

    /// Shows the dialog again as it was (after "Open Existing…" was cancelled).
    pub fn reopen(&mut self) {
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Open when Halos starts: there is no project yet, so nothing shows behind it.
    pub fn is_startup(&self) -> bool {
        self.open && !self.can_cancel
    }

    fn frame_rate(&self) -> FrameRate {
        if matches!(self.kind, ProjectKind::Animation | ProjectKind::Drawing) { FrameRate::animation(self.anim_fps) } else { RATES[self.rate].1 }
    }

    fn project(&self) -> Project {
        let name = self.name.trim();
        let mut p = Project::new(if name.is_empty() { "Untitled Project" } else { name });
        p.kind = self.kind;
        let (w, h) = if self.size == CUSTOM { (self.width, self.height) } else { (sizes(self.kind)[self.size].2, sizes(self.kind)[self.size].3) };
        let seq = &mut p.sequences[0];
        // Video encoders need even sizes.
        seq.width = (w.clamp(16, 8192) + 1) & !1;
        seq.height = (h.clamp(16, 8192) + 1) & !1;
        seq.rate = self.frame_rate();
        if matches!(self.kind, ProjectKind::Animation | ProjectKind::Drawing) {
            // An animation project starts with just the animation; a video edit is made
            // the first time the Video Edit workspace opens.
            *seq = halos_core::Sequence::animation("Animation", seq.rate, seq.width, seq.height);
            // A drawing is one picture; the frames can be turned on later.
            p.view.draw.frames_open = self.kind == ProjectKind::Animation;
        }
        if self.kind == ProjectKind::Image {
            let max = halos_core::canvas_ops::CANVAS_MAX;
            *seq = halos_core::Sequence::image("Image", w.clamp(1, max), h.clamp(1, max));
            let pixels = (PIXELS_FROM..CUSTOM).contains(&self.size);
            let background = if pixels { halos_core::backdrop::Background::Clear } else { halos_core::backdrop::Background::Color([255; 3]) };
            seq.drawing = halos_core::Drawing { background, pixel_art: pixels, ..halos_core::Drawing::starter() };
        }
        p
    }

    /// The dialog, over the open project (Esc or a click outside cancels it).
    pub fn show(&mut self, ctx: &egui::Context) -> Option<Choice> {
        if !self.open {
            return None;
        }
        let (mut choice, mut cancel) = (None, false);
        let modal = egui::Modal::new(egui::Id::unique("new_project_dialog"))
            .frame(egui::Frame::new().fill(theme::PANEL).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(10).inner_margin(MARGIN))
            .show(ctx, |ui| self.contents(ui, &mut choice, &mut cancel));
        // Esc or a click outside closes it, but only when there is a project to go back to.
        if self.can_cancel && modal.should_close() {
            cancel = true;
        }
        if cancel || choice.is_some() {
            self.open = false;
        }
        choice
    }

    /// The dialog as the whole window, when Halos starts: the window is just the dialog
    /// (see [`STARTUP_SIZE`]). Drag it by the top, by the title; the × closes Halos. Returns the
    /// choice, and the height the window should be to fit the dialog.
    pub fn show_startup(&mut self, ui: &mut egui::Ui) -> (Option<Choice>, f32) {
        let mut choice = None;
        let mut height = STARTUP_SIZE[1];
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::PANEL).inner_margin(MARGIN)).show(ui, |ui| {
            let whole = ui.max_rect().expand(MARGIN);
            // The strip along the top, by the title, moves the window (as a title bar
            // would); it stays clear of the widgets so their clicks aren't taken.
            let strip = Rect::from_min_max(whole.min, pos2(whole.right() - 52.0, whole.top() + MARGIN + 30.0));
            if ui.interact(strip, egui::Id::unique("np_window_drag"), egui::Sense::drag()).drag_started() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            let mut cancel = false;
            // Measured on its own: the panel itself always reports the whole window.
            let used = ui.scope(|ui| {
                if !self.note {
                    self.contents(ui, &mut choice, &mut cancel);
                } else if alpha_note(ui) {
                    self.note = false;
                    // The dialog is higher: it opens around the same middle.
                    if let Some(r) = ui.input(|i| i.viewport().outer_rect) {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::OuterPosition(r.min - vec2(0.0, (DIALOG_HEIGHT - r.height()) / 2.0)));
                    }
                    ui.ctx().request_repaint();
                }
            }).response.rect;
            height = used.height() + 2.0 * MARGIN;
            // The ×, in the corner, outside the layout.
            let close = Rect::from_center_size(whole.right_top() + vec2(-30.0, 30.0), vec2(28.0, 28.0));
            let r = ui.interact(close, egui::Id::unique("np_window_close"), egui::Sense::click()).on_hover_text("Quit Halos Forge");
            if r.hovered() {
                ui.painter().circle_filled(close.center(), 14.0, theme::WIDGET_HOVER);
            }
            ui.painter().text(close.center(), egui::Align2::CENTER_CENTER, icon::X, egui::FontId::proportional(15.0), if r.hovered() { theme::TEXT } else { theme::TEXT_DIM });
            if r.clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
        if choice.is_some() {
            self.open = false;
        }
        (choice, height)
    }

    fn contents(&mut self, ui: &mut egui::Ui, choice: &mut Option<Choice>, cancel: &mut bool) {
        ui.set_width(WIDTH);
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.label(RichText::new("New Project").size(20.0).strong().color(theme::TEXT));
        ui.add_space(10.0);
        if let Some(name) = &self.recover {
            egui::Frame::new().fill(theme::WIDGET).corner_radius(6).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::CLOCK_COUNTER_CLOCKWISE).size(16.0).color(theme::ACCENT));
                    ui.label(format!("\"{name}\" has unsaved work"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new("Recover").color(egui::Color32::WHITE)).fill(theme::ACCENT)).clicked() {
                            *choice = Some(Choice::Recover);
                        }
                    });
                });
            });
            ui.add_space(8.0);
        }

        // Name.
        ui.label(RichText::new("Project name").color(theme::TEXT_DIM));
        let mut out = egui::TextEdit::singleline(&mut self.name).desired_width(f32::INFINITY).font(egui::FontId::proportional(15.0)).margin(vec2(8.0, 6.0)).show(ui);
        if self.focus_name {
            self.focus_name = false;
            out.response.response.request_focus();
            let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(self.name.chars().count()));
            out.state.cursor.set_char_range(Some(all));
            out.state.store(ui.ctx(), out.response.response.id);
        }
        ui.add_space(12.0);

        // Kind.
        let full = ui.available_width();
        ui.label(RichText::new("What are you making?").color(theme::TEXT_DIM));
        egui::ComboBox::from_id_salt("np_kind")
            .width(full)
            .selected_text(RichText::new(format!("{}  {}", kind_icon(self.kind), self.kind.label())).size(14.0))
            .show_ui(ui, |ui| {
                for k in ProjectKind::ALL {
                    let was = self.kind;
                    ui.selectable_value(&mut self.kind, k, RichText::new(format!("{}  {}", kind_icon(k), k.label())).size(14.0));
                    if sizes(was)[0] != sizes(self.kind)[0] && self.size != CUSTOM {
                        // The other list of sizes, from its first one.
                        self.size = 0;
                    }
                }
            });
        ui.add_space(12.0);

        // Frame size.
        ui.label(RichText::new(if matches!(self.kind, ProjectKind::Drawing | ProjectKind::Image) { "Canvas size" } else { "Frame size" }).color(theme::TEXT_DIM));
        let kind = self.kind;
        let size_text = |i: usize| match sizes(kind).get(i) {
            Some((n, note, w, h)) => format!("{n}  ·  {w}×{h}  ·  {note}"),
            None => "Custom".to_string(),
        };
        let before = self.size;
        egui::ComboBox::from_id_salt("np_size").width(full).selected_text(RichText::new(size_text(self.size)).size(14.0)).show_ui(ui, |ui| {
            for i in 0..=CUSTOM {
                ui.selectable_value(&mut self.size, i, RichText::new(size_text(i)).size(14.0));
            }
        });
        if self.size == CUSTOM && before != CUSTOM {
            // Start the custom size from the preset that was chosen.
            (self.width, self.height) = (sizes(kind)[before].2, sizes(kind)[before].3);
            (self.width_text, self.height_text) = (self.width.to_string(), self.height.to_string());
        }
        if self.size == CUSTOM {
            // Width × height, typed in.
            ui.horizontal(|ui| {
                let num_box = |ui: &mut egui::Ui, text: &mut String, value: &mut u32, hint: &str| {
                    let r = ui.add(egui::TextEdit::singleline(text).desired_width(90.0).hint_text(hint).font(egui::FontId::proportional(14.0)).margin(vec2(8.0, 5.0)).align(egui::Align2::CENTER_CENTER));
                    if r.changed() {
                        text.retain(|c| c.is_ascii_digit());
                        text.truncate(5);
                        if let Ok(v) = text.parse::<u32>() {
                            *value = v;
                        }
                    }
                    r
                };
                num_box(ui, &mut self.width_text, &mut self.width, "Width").on_hover_text("Width in pixels");
                ui.label(RichText::new("×").size(16.0).color(theme::TEXT_DIM));
                num_box(ui, &mut self.height_text, &mut self.height, "Height").on_hover_text("Height in pixels");
                ui.label(RichText::new("px").color(theme::TEXT_DIM));
                if ui.add(egui::Button::new(icon::ARROWS_LEFT_RIGHT).frame(false)).on_hover_text("Swap width and height").clicked() {
                    std::mem::swap(&mut self.width, &mut self.height);
                    std::mem::swap(&mut self.width_text, &mut self.height_text);
                }
            });
            let note = if kind == ProjectKind::Image { "1 to 16384 pixels." } else { "16 to 8192 pixels; odd sizes are rounded up to even." };
            ui.label(RichText::new(note).size(11.0).color(theme::TEXT_DIM));
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if self.kind == ProjectKind::Image {
                ui.label(RichText::new("Paint, edit photos, or make pixel art").color(theme::TEXT_DIM));
                return;
            }
            ui.label(RichText::new("Frame rate").color(theme::TEXT_DIM));
            if self.kind == ProjectKind::Drawing {
                ui.label(RichText::new("A single picture; it can become an animation later").color(theme::TEXT_DIM));
            } else if self.kind == ProjectKind::Animation {
                self.animation_rate(ui);
            } else {
                egui::ComboBox::from_id_salt("np_rate").width(100.0).selected_text(RATES[self.rate].0).show_ui(ui, |ui| {
                    for (i, (n, _)) in RATES.iter().enumerate() {
                        ui.selectable_value(&mut self.rate, i, *n);
                    }
                });
            }
        });

        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if ui.button(format!("{}  Open Existing…", icon::FOLDER_OPEN)).clicked() {
                *choice = Some(Choice::OpenExisting);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let create = egui::Button::new(RichText::new("Create Project").strong().color(Color32::WHITE)).fill(theme::ACCENT).min_size(vec2(130.0, 32.0));
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.add(create).clicked() || enter {
                    *choice = Some(Choice::Create(self.project()));
                }
                if self.can_cancel && ui.add(egui::Button::new("Cancel").min_size(vec2(80.0, 32.0))).clicked() {
                    *cancel = true;
                }
            });
        });
    }
}

impl NewProjectDialog {
    /// An animation's frame rate: the animation rates, or Custom with a number to type
    /// or drag (1-120).
    fn animation_rate(&mut self, ui: &mut egui::Ui) {
        let text = if self.anim_custom { "Custom".to_string() } else { format!("{} fps", self.anim_fps) };
        egui::ComboBox::from_id_salt("np_anim_rate").width(100.0).selected_text(text).show_ui(ui, |ui| {
            for r in FrameRate::ANIMATION_CHOICES {
                if ui.selectable_label(!self.anim_custom && self.anim_fps == r, format!("{r} fps")).clicked() {
                    (self.anim_fps, self.anim_custom) = (r, false);
                }
            }
            ui.separator();
            if ui.selectable_label(self.anim_custom, "Custom…").clicked() {
                self.anim_custom = true;
            }
        });
        if self.anim_custom {
            let range = FrameRate::ANIMATION_RANGE;
            ui.add(egui::DragValue::new(&mut self.anim_fps).range(range.clone()).speed(0.2).suffix(" fps")).on_hover_text(format!("{}-{} frames per second: drag, or click to type", range.start(), range.end()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_the_chosen_project() {
        let mut d = NewProjectDialog::default();
        d.open(false);
        d.name = "  Trip  ".into();
        d.kind = ProjectKind::Animation;
        d.size = SIZES.iter().position(|s| s.0 == "Vertical").expect("preset");
        d.anim_fps = 12;
        let p = d.project();
        assert_eq!(p.name, "Trip");
        assert_eq!(p.kind, ProjectKind::Animation);
        assert_eq!((p.sequences[0].width, p.sequences[0].height), (1080, 1920));
        assert_eq!(p.sequences[0].rate, FrameRate::animation(12), "animations take the animation rate");
        // A custom animation rate stays within 1-120 fps.
        d.anim_fps = 500;
        assert_eq!(d.project().sequences[0].rate.as_f64(), 120.0);
        // Video takes the video rates, 120 fps included.
        d.kind = ProjectKind::Video;
        d.rate = RATES.iter().position(|r| r.0 == "120 fps").expect("120 fps");
        assert_eq!(d.project().sequences[0].rate, FrameRate::FPS_120);
        // Every preset size is even (video encoders need it).
        assert!(SIZES.iter().chain(&CANVASES).all(|s| s.2 % 2 == 0 && s.3 % 2 == 0));
        // A drawing is an animation with one frame and no frame bar.
        d.kind = ProjectKind::Drawing;
        d.size = CANVASES.iter().position(|s| s.0 == "A4").expect("preset");
        let p2 = d.project();
        assert_eq!((p2.sequences[0].width, p2.sequences[0].height), (2480, 3508));
        assert!(!p2.view.draw.frames_open && p.view.draw.frames_open);
        assert_eq!(p2.sequences[0].kind, halos_core::SeqKind::Animation);
        assert!(p.sequences[0].tracks.iter().all(|t| t.kind == halos_core::TrackKind::Video), "no audio tracks to start");
    }

    #[test]
    fn recover_is_offered_and_can_be_clicked() {
        let mut d = NewProjectDialog::default();
        d.open(false);
        d.recover = Some("Demo".into());
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut run = |events: Vec<egui::Event>, find: &str| {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(STARTUP_SIZE[0], 520.0))), events, ..Default::default() };
            let mut choice = None;
            let mut out = ctx.run_ui(input, |ui| choice = d.show_startup(ui).0);
            out.textures_delta.clear();
            let at = out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == find => Some(t.visual_bounding_rect().center()),
                _ => None,
            });
            (choice, at)
        };
        let mut click = |text: &str| {
            run(vec![], text);
            let pos = run(vec![], text).1.unwrap_or_else(|| panic!("{text} shows"));
            let press = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            run(vec![egui::Event::PointerMoved(pos)], text);
            run(vec![press(true)], text);
            run(vec![press(false)], text).0
        };
        // The alpha note comes first, on its own.
        assert!(click("Next").is_none());
        assert!(matches!(click("Recover"), Some(Choice::Recover)));
    }

    #[test]
    fn custom_size_is_even_and_bounded() {
        let mut d = NewProjectDialog::default();
        d.size = CUSTOM;
        (d.width, d.height) = (1001, 5);
        let s = &d.project().sequences[0];
        assert_eq!((s.width, s.height), (1002, 16));
        d.name = "   ".into();
        assert_eq!(d.project().name, "Untitled Project");
    }

    #[test]
    fn kind_is_saved_and_old_files_open_as_video() {
        let mut p = Project::new("K");
        p.kind = ProjectKind::Audio;
        let back = Project::from_ron(&p.to_ron().unwrap()).unwrap();
        assert_eq!(back.kind, ProjectKind::Audio);
        // A file written before projects had a kind.
        let old: String = p.to_ron().unwrap().lines().filter(|l| !l.starts_with("    kind:")).collect::<Vec<_>>().join("\n");
        assert!(!old.contains("kind: Audio"), "test setup");
        assert_eq!(Project::from_ron(&old).unwrap().kind, ProjectKind::Video);
        // A file saved when "General" was a kind.
        let general = p.to_ron().unwrap().replace("kind: Audio", "kind: General");
        assert!(general.contains("kind: General"), "test setup");
        assert_eq!(Project::from_ron(&general).unwrap().kind, ProjectKind::Video);
    }
}
