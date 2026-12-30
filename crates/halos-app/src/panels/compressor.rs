//! The Compressor page: a list of picture, sound and video files on the left, and how to
//! shrink each kind on the right. The settings live in `halos_export::compress`, shared
//! with the AI tools.

use std::path::{Path, PathBuf};

use egui::{Color32, CornerRadius, RichText, Sense, Stroke, vec2};
use egui_phosphor::regular as icon;
use halos_core::MediaKind;
use halos_export::compress::{self, AUDIO_KBPS, AudioFormat, Level, PICTURE_SIDES, PictureFormat, Settings, VIDEO_HEIGHTS, VideoCodec};

use crate::app::{Editor, Workspace};
use crate::theme;

const CARD_W: f32 = 380.0;
/// Widest the Project Files list gets.
const SIDE_W: f32 = 300.0;
const GREEN: Color32 = Color32::from_rgb(126, 182, 140);
const BLUE: Color32 = Color32::from_rgb(124, 168, 206);
const SAND: Color32 = Color32::from_rgb(214, 184, 134);

/// A file waiting to be compressed.
pub struct Item {
    pub path: PathBuf,
    pub kind: MediaKind,
    /// Size on disk when it was added.
    pub bytes: u64,
}

/// What the Compressor page holds between frames.
pub struct Page {
    pub files: Vec<Item>,
    pub settings: Settings,
    /// Which of the project's files the Project Files list shows.
    pub show: Shown,
}

/// The Project Files list's filter: every file of the project, or those a workspace uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shown {
    #[default]
    All,
    VideoEdit,
    Animation,
}

impl Default for Page {
    /// Copies go to Documents\Compressed until another folder is picked.
    fn default() -> Self {
        let folder = std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Documents").join("Compressed"));
        Page { files: Vec::new(), settings: Settings { folder, ..Settings::default() }, show: Shown::All }
    }
}

impl Page {
    /// Adds the files the compressor can shrink (a folder adds the files in it), skipping
    /// others and ones already listed. Returns how many were added.
    pub fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>) -> usize {
        let mut n = 0;
        for path in paths {
            if path.is_dir() {
                let mut inside: Vec<PathBuf> = std::fs::read_dir(&path).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
                inside.sort();
                n += self.add(inside);
                continue;
            }
            let Some(kind) = compress::kind_of(&path) else { continue };
            if self.files.iter().any(|f| f.path == path) {
                continue;
            }
            let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            self.files.push(Item { path, kind, bytes });
            n += 1;
        }
        n
    }

    fn has(&self, path: &Path) -> bool {
        self.files.iter().any(|f| f.path == path)
    }

    fn count(&self, kind: MediaKind) -> usize {
        self.files.iter().filter(|f| f.kind == kind).count()
    }
}

/// Where a file's Send button puts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    VideoEdit,
    Animation,
}

/// What a click on a file's row asked for.
enum RowAction {
    Remove,
    Send(Target),
}

pub fn show(ui: &mut egui::Ui, ed: &mut Editor) {
    let page = &mut ed.compressor;
    // Files dropped onto the window from Explorer.
    let dropped: Vec<PathBuf> = ui.ctx().input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
    if !dropped.is_empty() {
        let n = page.add(dropped);
        let msg = if n == 0 { "Nothing to compress there".into() } else { format!("Added {n} file{}", if n == 1 { "" } else { "s" }) };
        ed.status = msg;
    }
    let (page, project) = (&mut ed.compressor, &ed.project);

    let full = ui.available_rect_before_wrap();
    let gap = 16.0;
    let card = egui::Rect::from_min_max(egui::pos2(full.right() - CARD_W - gap, full.top() + gap), egui::pos2(full.right() - gap, full.bottom() - gap));
    let left = egui::Rect::from_min_max(full.min + vec2(gap, gap), egui::pos2(card.left() - gap, full.bottom() - gap));
    let action = ui
        .scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
            header(ui, page);
            let rest = ui.available_rect_before_wrap();
            let side_w = (rest.width() * 0.32).clamp(220.0, SIDE_W);
            let side = egui::Rect::from_min_size(rest.min, vec2(side_w, rest.height()));
            let main = egui::Rect::from_min_max(egui::pos2(side.right() + gap, rest.top()), rest.max);
            ui.scope_builder(egui::UiBuilder::new().max_rect(side), |ui| project_files(ui, project, page));
            ui.scope_builder(egui::UiBuilder::new().max_rect(main), |ui| file_list(ui, page)).inner
        })
        .inner;
    ui.scope_builder(egui::UiBuilder::new().max_rect(card), |ui| {
        egui::Frame::new().fill(theme::PANEL).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(CornerRadius::same(10)).inner_margin(18).show(ui, |ui| {
            ui.set_min_size(card.size() - vec2(36.0, 36.0));
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| settings(ui, page));
        });
    });
    match action {
        Some((i, RowAction::Remove)) => {
            ed.compressor.files.remove(i);
        }
        Some((i, RowAction::Send(to))) => {
            let ctx = ui.ctx().clone();
            send(ed, &ctx, i, to);
        }
        None => {}
    }
}

/// The file Send uses: the compressed copy once it's made, else the original.
fn file_to_send(page: &Page, item: &Item) -> PathBuf {
    let copy = page.settings.out_path(&item.path);
    if copy.is_file() { copy } else { item.path.clone() }
}

/// Puts a listed file on the Video Edit timeline (at the playhead) or under the Animation
/// (sound; a picture becomes its background), and opens that workspace. It runs the same
/// tools an AI would: import_media, then add_media_clip, add_sound or set_background.
pub fn send(ed: &mut Editor, ctx: &egui::Context, index: usize, to: Target) {
    let Some(item) = ed.compressor.files.get(index) else { return };
    let (kind, path) = (item.kind, file_to_send(&ed.compressor, item));
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let run = |ed: &mut Editor| -> Result<(), String> {
        let v = crate::agent::run_tool(ed, ctx, "import_media", &serde_json::json!({ "paths": [path.to_string_lossy()] }))?;
        let id = v["media"][0]["id"].as_str().ok_or_else(|| v["problems"][0].as_str().unwrap_or("couldn't import it").to_string())?.to_string();
        let (tool, args) = match (to, kind) {
            (Target::VideoEdit, _) => ("add_media_clip", serde_json::json!({ "media": id })),
            (Target::Animation, MediaKind::Image) => ("set_background", serde_json::json!({ "picture": id })),
            (Target::Animation, _) => ("add_sound", serde_json::json!({ "media": id })),
        };
        crate::agent::run_tool(ed, ctx, tool, &args).map(|_| ())
    };
    match run(ed) {
        Ok(()) => {
            let (place, ws) = match to {
                Target::VideoEdit => ("Video Edit", Workspace::VideoEdit),
                Target::Animation => ("Animation", Workspace::Animate),
            };
            ed.status = format!("Sent {name} to {place}");
            ed.go_to = Some(ws);
        }
        Err(e) => ed.status = e,
    }
}

fn pick_files(page: &mut Page) {
    if let Some(paths) = rfd::FileDialog::new().set_title("Add files").add_filter("Video, sound and pictures", &compress::EXTENSIONS).pick_files() {
        page.add(paths);
    }
}

/// The title, with the list's size and a Clear button once files are in it.
fn header(ui: &mut egui::Ui, page: &mut Page) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new("Compressor").size(24.0).strong());
            ui.label(RichText::new("Shrink video, sound and pictures. Originals stay as they are.").color(theme::TEXT_DIM));
        });
        if !page.files.is_empty() {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(format!("{}  Clear", icon::TRASH)).on_hover_text("Remove every file from the list").clicked() {
                    page.files.clear();
                }
                let total: u64 = page.files.iter().map(|f| f.bytes).sum();
                let n = page.files.len();
                ui.label(RichText::new(format!("{n} file{}  ·  {}", if n == 1 { "" } else { "s" }, human(total))).color(theme::TEXT_DIM));
            });
        }
    });
    ui.add_space(12.0);
}

/// Media ids a workspace uses: clips of its sequences, and the animation's background picture.
fn used_by(project: &halos_core::Project, kind: halos_core::SeqKind) -> std::collections::HashSet<halos_core::Id> {
    let mut ids = std::collections::HashSet::new();
    for s in project.sequences.iter().filter(|s| s.kind == kind) {
        for c in s.tracks.iter().flat_map(|t| &t.clips) {
            if let halos_core::ClipSource::Media(id) = c.source {
                ids.insert(id);
            }
        }
        if let halos_core::backdrop::Background::Picture(id) = s.drawing.background {
            ids.insert(id);
        }
    }
    ids
}

/// The project's own files (what Video Edit, Animation and the other workspaces use):
/// click one to add it to the list, again to take it off.
fn project_files(ui: &mut egui::Ui, project: &halos_core::Project, page: &mut Page) {
    let used = match page.show {
        Shown::All => None,
        Shown::VideoEdit => Some(used_by(project, halos_core::SeqKind::Edit)),
        Shown::Animation => Some(used_by(project, halos_core::SeqKind::Animation)),
    };
    let files: Vec<&halos_core::MediaItem> =
        project.media.iter().filter(|m| !m.path.is_empty() && compress::kind_of(Path::new(&m.path)).is_some() && used.as_ref().is_none_or(|u| u.contains(&m.id))).collect();
    let rect = ui.available_rect_before_wrap();
    egui::Frame::new().fill(theme::PANEL).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(CornerRadius::same(10)).inner_margin(12).show(ui, |ui| {
        ui.set_min_size(rect.size() - vec2(24.0, 24.0));
        ui.horizontal(|ui| {
            ui.label(RichText::new("PROJECT FILES").size(11.0).strong().color(theme::TEXT_DIM));
            let missing: Vec<PathBuf> = files.iter().map(|m| PathBuf::from(&m.path)).filter(|p| !page.has(p)).collect();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let b = egui::Button::new(RichText::new(format!("{}  Add all", icon::PLUS)).size(11.5)).frame(false);
                if ui.add_enabled(!missing.is_empty(), b).on_hover_text("Add every file shown to the list").clicked() {
                    page.add(missing);
                }
            });
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            for (shown, label) in [(Shown::All, "All"), (Shown::VideoEdit, "Video Edit"), (Shown::Animation, "Animation")] {
                ui.selectable_value(&mut page.show, shown, label);
            }
        });
        ui.add_space(6.0);
        if files.is_empty() {
            let why = match page.show {
                Shown::All => "No files in this project yet",
                Shown::VideoEdit => "Video Edit uses no files yet",
                Shown::Animation => "The Animation uses no files yet",
            };
            ui.add_space(8.0);
            ui.label(RichText::new(why).color(theme::TEXT_DIM));
            return;
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for m in files {
                project_row(ui, m, page);
            }
        });
    });
}

/// One project file: its kind, name and length; a click adds it to the list or takes it off.
fn project_row(ui: &mut egui::Ui, m: &halos_core::MediaItem, page: &mut Page) {
    let path = PathBuf::from(&m.path);
    let added = page.has(&path);
    let (glyph, label, color) = kind_look(m.kind);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    let p = ui.painter_at(rect);
    if resp.hovered() || added {
        p.rect_filled(rect, CornerRadius::same(6), if resp.hovered() { theme::WIDGET_HOVER } else { theme::mix(theme::PANEL, theme::ACCENT_SOFT, 0.35) });
    }
    let icon_r = egui::Rect::from_center_size(egui::pos2(rect.left() + 20.0, rect.center().y), vec2(28.0, 28.0));
    p.rect_filled(icon_r, CornerRadius::same(5), theme::mix(theme::PANEL, color, 0.18));
    p.text(icon_r.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(15.0), color);
    let mark = if added { (icon::CHECK, theme::ON) } else { (icon::PLUS, theme::TEXT_DIM) };
    p.text(egui::pos2(rect.right() - 14.0, rect.center().y), egui::Align2::CENTER_CENTER, mark.0, egui::FontId::proportional(14.0), mark.1);
    let detail = match m.duration_secs {
        Some(s) if m.kind != MediaKind::Image => format!("{label}  ·  {}:{:02}", (s / 60.0) as u32, (s % 60.0) as u32),
        _ => label.to_string(),
    };
    let text_w = rect.width() - 72.0;
    let x = icon_r.right() + 10.0;
    let job = egui::text::LayoutJob {
        wrap: egui::text::TextWrapping::truncate_at_width(text_w),
        ..egui::text::LayoutJob::simple_singleline(m.name.clone(), egui::FontId::proportional(13.0), theme::TEXT)
    };
    let name = ui.fonts_mut(|f| f.layout_job(job));
    p.galley(egui::pos2(x, rect.top() + 5.0), name, theme::TEXT);
    p.text(egui::pos2(x, rect.top() + 23.0), egui::Align2::LEFT_TOP, detail, egui::FontId::proportional(11.0), theme::TEXT_DIM);
    let resp = resp.on_hover_text(if added { "In the list. Click to take it off" } else { "Click to add it to the list" });
    if resp.clicked() {
        if added {
            page.files.retain(|f| f.path != path);
        } else {
            page.add([path]);
        }
    }
}

/// The files to compress, or a drop area while there are none. Returns a row's Remove or
/// Send click.
fn file_list(ui: &mut egui::Ui, page: &mut Page) -> Option<(usize, RowAction)> {
    let hovering = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
    let area = ui.available_rect_before_wrap();
    if page.files.is_empty() {
        let resp = ui.allocate_rect(area, Sense::click());
        let p = ui.painter_at(area);
        let hot = hovering || resp.hovered();
        p.rect_filled(area, CornerRadius::same(10), if hovering { theme::mix(theme::BG_DEEP, theme::ACCENT_SOFT, 0.35) } else { theme::BG_DEEP });
        p.rect_stroke(area, CornerRadius::same(10), Stroke::new(if hovering { 2.0 } else { 1.0 }, if hot { theme::ON } else { theme::BORDER }), egui::StrokeKind::Inside);
        let c = area.center();
        p.text(c - vec2(0.0, 30.0), egui::Align2::CENTER_CENTER, icon::ARROWS_IN, egui::FontId::proportional(40.0), if hot { theme::ON } else { theme::TEXT_DIM });
        p.text(c + vec2(0.0, 18.0), egui::Align2::CENTER_CENTER, "Drop files or a folder here", egui::FontId::proportional(16.0), theme::TEXT);
        p.text(c + vec2(0.0, 42.0), egui::Align2::CENTER_CENTER, "or click to choose", egui::FontId::proportional(13.0), theme::TEXT_DIM);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            pick_files(page);
        }
        return None;
    }

    if hovering {
        ui.painter().rect_stroke(area, CornerRadius::same(8), Stroke::new(2.0, theme::ON), egui::StrokeKind::Outside);
    }
    let mut action = None;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for (i, item) in page.files.iter().enumerate() {
            let out = page.settings.out_path(&item.path);
            if let Some(a) = file_row(ui, item, &out) {
                action = Some((i, a));
            }
            ui.add_space(4.0);
        }
    });
    action
}

fn kind_look(kind: MediaKind) -> (&'static str, &'static str, Color32) {
    match kind {
        MediaKind::Video => (icon::FILM_STRIP, "Video", SAND),
        MediaKind::Audio => (icon::WAVEFORM, "Sound", GREEN),
        MediaKind::Image => (icon::IMAGE, "Picture", BLUE),
    }
}

/// A small icon button for a file row.
fn row_button(ui: &mut egui::Ui, glyph: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(glyph).size(15.0)).frame(false).min_size(vec2(26.0, 26.0)))
}

/// What a Send button's tooltip says: where it goes and which file it sends.
fn send_tip(ui: &mut egui::Ui, to: Target, kind: MediaKind, out: &Path) {
    let what = match (to, kind) {
        (Target::VideoEdit, _) => "Put it on the Video Edit timeline, at the playhead",
        (Target::Animation, MediaKind::Image) => "Make it the Animation's background",
        (Target::Animation, MediaKind::Video) => "Put its sound under the Animation",
        (Target::Animation, MediaKind::Audio) => "Put it under the Animation",
    };
    ui.label(what);
    // Only looked up while the tooltip shows.
    let which = if out.is_file() { "Sends the compressed copy" } else { "Not compressed yet: sends the original" };
    ui.label(RichText::new(which).color(theme::TEXT_DIM));
}

/// One file: its kind, name, size and the copy it will become, with Send and Remove buttons.
fn file_row(ui: &mut egui::Ui, item: &Item, out: &Path) -> Option<RowAction> {
    let (glyph, label, color) = kind_look(item.kind);
    let name = item.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let out_name = out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut action = None;
    egui::Frame::new().fill(theme::PANEL).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
            ui.painter().rect_filled(r, CornerRadius::same(6), theme::mix(theme::PANEL, color, 0.18));
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(18.0), color);
            ui.add_space(4.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if row_button(ui, icon::X).on_hover_text("Remove from the list").clicked() {
                    action = Some(RowAction::Remove);
                }
                ui.add_space(6.0);
                if row_button(ui, icon::NOTE_PENCIL).on_hover_ui(|ui| send_tip(ui, Target::Animation, item.kind, out)).clicked() {
                    action = Some(RowAction::Send(Target::Animation));
                }
                if row_button(ui, icon::FILM_STRIP).on_hover_ui(|ui| send_tip(ui, Target::VideoEdit, item.kind, out)).clicked() {
                    action = Some(RowAction::Send(Target::VideoEdit));
                }
                ui.vertical(|ui| {
                    ui.add(egui::Label::new(RichText::new(&name).strong()).truncate()).on_hover_text(item.path.to_string_lossy());
                    ui.add(egui::Label::new(RichText::new(format!("{label}  ·  {}   {}  {out_name}", human(item.bytes), icon::ARROW_RIGHT)).size(11.5).color(theme::TEXT_DIM)).truncate())
                        .on_hover_text(out.to_string_lossy());
                });
            });
        });
    });
    action
}

fn section(ui: &mut egui::Ui, glyph: &str, title: &str, files: usize) {
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{glyph}  {title}")).size(11.0).strong().color(theme::TEXT_DIM));
        if files > 0 {
            ui.label(RichText::new(format!("{files}")).size(11.0).color(theme::TEXT));
        }
    });
    ui.add_space(2.0);
}

fn row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.add_sized([96.0, 22.0], egui::Label::new(RichText::new(label).color(theme::TEXT_DIM)));
        add(ui);
    });
}

fn settings(ui: &mut egui::Ui, page: &mut Page) {
    let counts = (page.count(MediaKind::Video), page.count(MediaKind::Audio), page.count(MediaKind::Image));
    let s = &mut page.settings;
    ui.spacing_mut().combo_width = 200.0;

    section(ui, icon::FILM_STRIP, "VIDEO", counts.0);
    row(ui, "Shrink", |ui| {
        let shown = if s.video.target_mb.is_some() { "Target size" } else { s.video.level.label() };
        egui::ComboBox::from_id_salt("cmp_level").selected_text(shown).show_ui(ui, |ui| {
            for l in Level::ALL {
                if ui.selectable_label(s.video.target_mb.is_none() && s.video.level == l, l.label()).clicked() {
                    s.video.level = l;
                    s.video.target_mb = None;
                }
            }
            if ui.selectable_label(s.video.target_mb.is_some(), "Target size").clicked() {
                s.video.target_mb = Some(s.video.target_mb.unwrap_or(25.0));
            }
        });
    });
    if let Some(mb) = &mut s.video.target_mb {
        row(ui, "Target", |ui| {
            ui.add(egui::DragValue::new(mb).range(1.0..=10_000.0).speed(0.5).suffix(" MB"));
            ui.label(RichText::new("per file").color(theme::TEXT_DIM));
        });
    }
    row(ui, "Resolution", |ui| {
        let shown = s.video.max_height.map_or("Original".to_string(), |h| format!("{h}p"));
        egui::ComboBox::from_id_salt("cmp_height").selected_text(shown).show_ui(ui, |ui| {
            ui.selectable_value(&mut s.video.max_height, None, "Original");
            for h in VIDEO_HEIGHTS {
                ui.selectable_value(&mut s.video.max_height, Some(h), format!("{h}p"));
            }
        });
    });
    row(ui, "Codec", |ui| {
        egui::ComboBox::from_id_salt("cmp_codec").selected_text(s.video.codec.label()).show_ui(ui, |ui| {
            for c in VideoCodec::ALL {
                let hint = if c == VideoCodec::H264 { "plays everywhere" } else { "smaller file" };
                ui.selectable_value(&mut s.video.codec, c, format!("{}  ·  {hint}", c.label()));
            }
        });
    });
    row(ui, "Sound", |ui| kbps_combo(ui, "cmp_vkbps", &mut s.video.audio_kbps));

    section(ui, icon::WAVEFORM, "SOUND", counts.1);
    row(ui, "Format", |ui| {
        egui::ComboBox::from_id_salt("cmp_afmt").selected_text(s.audio.format.label()).show_ui(ui, |ui| {
            for f in AudioFormat::ALL {
                ui.selectable_value(&mut s.audio.format, f, f.label());
            }
        });
    });
    row(ui, "Bitrate", |ui| kbps_combo(ui, "cmp_akbps", &mut s.audio.kbps));

    section(ui, icon::IMAGE, "PICTURES", counts.2);
    row(ui, "Format", |ui| {
        egui::ComboBox::from_id_salt("cmp_pfmt").selected_text(s.picture.format.label()).show_ui(ui, |ui| {
            for f in PictureFormat::ALL {
                ui.selectable_value(&mut s.picture.format, f, f.label());
            }
        });
    });
    if s.picture.format.has_quality() {
        row(ui, "Quality", |ui| {
            ui.spacing_mut().slider_width = 150.0;
            ui.add(egui::Slider::new(&mut s.picture.quality, 1..=100));
        });
    }
    row(ui, "Longest side", |ui| {
        let shown = s.picture.max_side.map_or("Original".to_string(), |px| format!("{px} px"));
        egui::ComboBox::from_id_salt("cmp_side").selected_text(shown).show_ui(ui, |ui| {
            ui.selectable_value(&mut s.picture.max_side, None, "Original");
            for px in PICTURE_SIDES {
                ui.selectable_value(&mut s.picture.max_side, Some(px), format!("{px} px"));
            }
        });
    });

    section(ui, icon::FOLDER, "SAVE TO", 0);
    ui.horizontal(|ui| {
        let mut text = s.folder.as_ref().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        let edit = egui::TextEdit::singleline(&mut text).hint_text("Choose a folder").desired_width(ui.available_width() - 40.0);
        if ui.add(edit).changed() {
            s.folder = (!text.trim().is_empty()).then(|| PathBuf::from(text.trim()));
        }
        if ui.button(icon::FOLDER_OPEN).on_hover_text("Choose a folder").clicked() {
            let mut d = rfd::FileDialog::new().set_title("Save compressed files to");
            if let Some(dir) = s.folder.as_ref().filter(|d| d.is_dir()) {
                d = d.set_directory(dir);
            }
            if let Some(dir) = d.pick_folder() {
                s.folder = Some(dir);
            }
        }
    });

    ui.add_space(18.0);
    let n = page.files.len();
    let text = if n == 0 { "Compress".to_string() } else { format!("Compress {n} file{}", if n == 1 { "" } else { "s" }) };
    let go = egui::Button::new(RichText::new(format!("{}  {text}", icon::ARROWS_IN)).size(15.0).strong().color(Color32::WHITE)).fill(theme::ACCENT).min_size(vec2(ui.available_width(), 38.0));
    ui.add_enabled(false, go).on_disabled_hover_text(if n == 0 { "Add files first" } else { "Compressing comes in the next update" });
}

fn kbps_combo(ui: &mut egui::Ui, id: &str, kbps: &mut u32) {
    egui::ComboBox::from_id_salt(id).selected_text(format!("{kbps} kbps")).show_ui(ui, |ui| {
        for k in AUDIO_KBPS {
            ui.selectable_value(kbps, k, format!("{k} kbps"));
        }
    });
}

/// A file size people read easily: "840 KB", "24.3 MB", "1.25 GB".
pub fn human(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1e9 {
        format!("{:.2} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.1} MB", b / 1e6)
    } else if b >= 1e3 {
        format!("{:.0} KB", b / 1e3)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(ed: &mut Editor) {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1600.0, 900.0))), ..Default::default() }, |ui| show(ui, ed));
        out.textures_delta.clear();
    }

    #[test]
    fn adds_only_media_once_and_draws() {
        let mut ed = Editor::new(halos_core::Project::new("C"));
        assert!(ed.compressor.settings.folder.as_ref().is_some_and(|d| d.ends_with("Documents/Compressed")), "copies go to a folder from the start");
        draw(&mut ed);
        let n = ed.compressor.add(["C:/a/clip.mp4", "C:/a/song.wav", "C:/a/photo.PNG", "C:/a/notes.txt", "C:/a/clip.mp4"].map(PathBuf::from));
        assert_eq!(n, 3, "text files and repeats are skipped");
        assert_eq!(ed.compressor.count(MediaKind::Image), 1);
        ed.compressor.settings.video.target_mb = Some(10.0);
        ed.compressor.settings.picture.format = PictureFormat::Png;
        draw(&mut ed);
        assert_eq!(ed.compressor.files.len(), 3);
    }

    #[test]
    fn send_puts_files_in_video_edit_and_animation() {
        if !halos_media::ffmpeg::available() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("halos-app-send-{}", std::process::id()));
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let png = dir.join("logo.png");
        image::RgbaImage::from_pixel(40, 30, image::Rgba([200, 10, 10, 255])).save(&png).unwrap();
        let wav = dir.join("beat.wav");
        halos_audio::tone_wav(&wav, 1.0, 0.5);
        let ctx = egui::Context::default();
        let mut ed = Editor::new(halos_core::Project::new("Send"));
        ed.compressor.settings.folder = Some(out.clone());
        ed.compressor.add([png.clone(), wav.clone()]);

        // Not compressed yet: the original goes on the Video Edit timeline.
        send(&mut ed, &ctx, 0, Target::VideoEdit);
        assert_eq!(ed.go_to, Some(Workspace::VideoEdit), "{}", ed.status);
        assert_eq!(ed.project.media[0].path, png.to_string_lossy());
        assert!(ed.project.sequences[ed.seq_index].tracks.iter().any(|t| !t.clips.is_empty()));

        // Once the copy is there, it's what gets sent; sound goes under the Animation.
        // (A stand-in copy: the WAV under the name the MP3 copy will have.)
        std::fs::copy(&wav, out.join("beat_small.mp3")).unwrap();
        ed.compressor.settings.audio.format = halos_export::compress::AudioFormat::Mp3;
        assert_eq!(file_to_send(&ed.compressor, &ed.compressor.files[1]), out.join("beat_small.mp3"));
        ed.go_to = None;
        send(&mut ed, &ctx, 1, Target::Animation);
        assert_eq!(ed.go_to, Some(Workspace::Animate), "{}", ed.status);
        assert_eq!(ed.seq().kind, halos_core::SeqKind::Animation);
        assert!(ed.project.media.iter().any(|m| m.path == out.join("beat_small.mp3").to_string_lossy()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn project_files_know_which_workspace_uses_them() {
        use halos_core::{Clip, ClipSource, MediaItem, SeqKind};
        let mut p = halos_core::Project::new("Files");
        let (clip, song, spare) = (
            MediaItem::new("clip.mp4", "C:/a/clip.mp4", MediaKind::Video, ""),
            MediaItem::new("song.mp3", "C:/a/song.mp3", MediaKind::Audio, ""),
            MediaItem::new("spare.png", "C:/a/spare.png", MediaKind::Image, ""),
        );
        let (cid, sid) = (clip.id, song.id);
        p.media.extend([clip, song, spare]);
        let e = p.ensure_edit();
        p.sequences[e].tracks[0].clips.push(Clip::new("clip", ClipSource::Media(cid), 0, 30));
        let a = p.ensure_animation();
        p.sequences[a].tracks.push(halos_core::Track::new(halos_core::TrackKind::Audio, "A1"));
        p.sequences[a].tracks[0].clips.push(Clip::new("song", ClipSource::Media(sid), 0, 30));
        assert_eq!(used_by(&p, SeqKind::Edit), [cid].into());
        assert_eq!(used_by(&p, SeqKind::Animation), [sid].into());

        // The page draws with each filter.
        let mut ed = Editor::new(p);
        for shown in [Shown::All, Shown::VideoEdit, Shown::Animation] {
            ed.compressor.show = shown;
            draw(&mut ed);
        }
    }

    #[test]
    fn sizes_read_easily() {
        assert_eq!(human(512), "512 B");
        assert_eq!(human(840_000), "840 KB");
        assert_eq!(human(24_300_000), "24.3 MB");
        assert_eq!(human(1_250_000_000), "1.25 GB");
    }
}
