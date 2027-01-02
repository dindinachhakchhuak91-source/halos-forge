//! Media tab: user-made folders on the left, the open folder's contents on the right,
//! import, and drag to the timeline or into folders.

use egui_phosphor::regular as icon;
use halos_core::{Id, MediaItem, MediaKind, folders};
use egui::collapsing_header::CollapsingState;
use egui::{Align2, Color32, CornerRadius, FontId, RichText, Sense, Stroke, StrokeKind, pos2, vec2};

use crate::app::Editor;
use crate::theme;

/// Drag-and-drop payload: a media item dragged from the Media tab.
#[derive(Debug, Clone, Copy)]
pub struct MediaDrag(pub Id);

pub fn kind_of(path: &std::path::Path) -> Option<MediaKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "mp4" | "mov" | "mkv" | "avi" | "webm" | "m4v" | "mxf" => MediaKind::Video,
        "wav" | "mp3" | "aac" | "m4a" | "flac" | "ogg" | "opus" => MediaKind::Audio,
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "tif" | "tiff" | "gif" => MediaKind::Image,
        _ => return None,
    })
}

/// Imports one file (or finds it if it's already in the pool); returns its media id.
pub fn import_one(ed: &mut Editor, path: std::path::PathBuf) -> Option<Id> {
    let key = path.to_string_lossy().into_owned();
    if let Some(m) = ed.project.media.iter().find(|m| m.path == key) {
        return Some(m.id);
    }
    add_paths(ed, vec![path]);
    ed.project.media.iter().rev().find(|m| m.path == key).map(|m| m.id)
}

fn add_paths(ed: &mut Editor, paths: Vec<std::path::PathBuf>) {
    let mut added = 0;
    for path in paths {
        let Some(kind) = kind_of(&path) else { continue };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // Imported files go into the folder that is open.
        let mut item = MediaItem::new(name, path.to_string_lossy(), kind, ed.folder.clone());
        // Placeholder length until the file is probed (`probed` stays false).
        if kind != MediaKind::Image {
            item.duration_secs = Some(10.0);
        }
        ed.project.media.push(item);
        added += 1;
    }
    ed.dirty |= added > 0;
    ed.status = format!("Imported {added} item(s) into {}", folder_label(&ed.folder));
}

pub fn import_dialog(ed: &mut Editor) {
    if let Some(paths) = rfd::FileDialog::new()
        .add_filter("Media", &["mp4", "mov", "mkv", "avi", "webm", "m4v", "wav", "mp3", "aac", "m4a", "flac", "ogg", "png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "gif"])
        .pick_files()
    {
        add_paths(ed, paths);
    }
}

/// Drag-and-drop payload: a folder dragged in the folder tree.
#[derive(Debug, Clone)]
pub struct FolderDrag(pub String);

/// Something the Media tab asks about before deleting it.
pub struct Deleting {
    target: Target,
    title: String,
    text: String,
}

#[derive(Debug, Clone, PartialEq)]
enum Target {
    Media(Id),
    Folder(String),
}

/// Folder changes asked for while drawing, applied once drawing is done.
enum Op {
    Open(String),
    NewIn(String),
    StartRename(String),
    Rename(String, String),
    CancelRename,
    Delete(Target),
    MoveFolder(String, String),
    MoveMedia(Id, String),
    /// Swap a media item's file for this one (its compressed copy), keeping every edit.
    Replace(Id, std::path::PathBuf),
    /// Ask which file replaces a media item's.
    PickReplacement(Id),
}

fn folder_label(path: &str) -> String {
    if path.is_empty() { "Project".into() } else { format!("\"{}\"", folders::name(path)) }
}

fn collapse_id(path: &str) -> egui::Id {
    egui::Id::unique(("media_folder", path))
}

/// The Media panel's open folder and expanded folders, to save with the project.
pub fn current_view(ctx: &egui::Context, ed: &Editor) -> halos_core::ProjectView {
    halos_core::ProjectView {
        open_folder: ed.folder.clone(),
        expanded_folders: ed.project.bins.iter().filter(|b| CollapsingState::load(ctx, collapse_id(b)).is_some_and(|s| s.is_open())).cloned().collect(),
        draw: ed.project.view.draw.clone(),
    }
}

/// Puts the Media panel back the way the project was saved.
fn restore_view(ctx: &egui::Context, ed: &mut Editor) {
    let view = ed.project.view.clone();
    for b in &ed.project.bins {
        let mut st = CollapsingState::load_with_default_open(ctx, collapse_id(b), false);
        st.set_open(view.expanded_folders.contains(b));
        st.store(ctx);
    }
    if ed.project.has_folder(&view.open_folder) {
        ed.folder = view.open_folder;
    }
}

/// Expands every folder above `path` (and `path` itself) in the tree.
fn reveal(ctx: &egui::Context, path: &str) {
    let mut p = path;
    while !p.is_empty() {
        let mut st = CollapsingState::load_with_default_open(ctx, collapse_id(p), false);
        st.set_open(true);
        st.store(ctx);
        p = folders::parent(p);
    }
}

/// Keeps `cur` pointing at the same folder after `from` was renamed/moved to `to`.
fn rebase(cur: &mut String, from: &str, to: &str) {
    if !cur.is_empty() && folders::is_within(cur, from) {
        *cur = format!("{to}{}", &cur[from.len()..]);
    }
}

fn apply(ctx: &egui::Context, ed: &mut Editor, op: Op) {
    match op {
        Op::Open(p) => {
            reveal(ctx, folders::parent(&p));
            ed.folder = p;
        }
        Op::NewIn(parent) => match ed.project.add_folder(&parent, "New Folder") {
            Ok(path) => {
                reveal(ctx, &parent);
                ed.renaming = Some((path.clone(), folders::name(&path).to_string()));
                ed.dirty = true;
            }
            Err(e) => ed.status = format!("Can't add folder: {e}"),
        },
        Op::StartRename(p) => ed.renaming = Some((p.clone(), folders::name(&p).to_string())),
        Op::CancelRename => ed.renaming = None,
        Op::Rename(from, name) => {
            ed.renaming = None;
            match ed.project.rename_folder(&from, &name) {
                Ok(to) if to != from => {
                    rebase(&mut ed.folder, &from, &to);
                    reveal(ctx, folders::parent(&to));
                    ed.dirty = true;
                }
                Ok(_) => {}
                Err(e) => ed.status = format!("Can't rename folder: {e}"),
            }
        }
        // Asks first when more goes than what was clicked.
        Op::Delete(target) => match warning(&ed.project, &target) {
            Some((title, text)) => ed.deleting = Some(Deleting { target, title, text }),
            None => delete(ctx, ed, target),
        },
        Op::MoveFolder(from, into) => match ed.project.move_folder(&from, &into) {
            Ok(to) if to != from => {
                rebase(&mut ed.folder, &from, &to);
                reveal(ctx, &into);
                ed.status = format!("Moved folder {} into {}", folder_label(&to), folder_label(&into));
                ed.dirty = true;
            }
            Ok(_) => {}
            Err(e) => ed.status = format!("Can't move folder: {e}"),
        },
        Op::Replace(id, path) => replace(ctx, ed, id, path),
        Op::PickReplacement(id) => {
            let Some(kind) = ed.project.media(id).map(|m| m.kind) else { return };
            let exts: Vec<&str> = halos_export::compress::EXTENSIONS.into_iter().filter(|e| halos_export::compress::kind_of(std::path::Path::new(&format!("x.{e}"))) == Some(kind)).collect();
            let mut d = rfd::FileDialog::new().set_title("Replace file").add_filter("Same kind of file", &exts);
            if let Some(dir) = ed.compressor.settings.folder.as_ref().filter(|d| d.is_dir()) {
                d = d.set_directory(dir);
            }
            if let Some(path) = d.pick_file() {
                replace(ctx, ed, id, path);
            }
        }
        Op::MoveMedia(id, into) => {
            let from = ed.project.media(id).map(|m| m.bin.clone());
            if from.as_deref() == Some(into.as_str()) {
                return;
            }
            match ed.project.move_media(id, &into) {
                Ok(()) => {
                    let name = ed.project.media(id).map(|m| m.name.clone()).unwrap_or_default();
                    ed.status = format!("Moved {name} into {}", folder_label(&into));
                    ed.dirty = true;
                }
                Err(e) => ed.status = format!("Can't move: {e}"),
            }
        }
    }
}

/// The title and text to ask with before deleting `target`; `None` if nothing else goes.
fn warning(p: &halos_core::Project, target: &Target) -> Option<(String, String)> {
    let (name, ids) = match target {
        Target::Media(id) => (p.media(*id)?.name.as_str(), vec![*id]),
        Target::Folder(path) => (folders::name(path), p.media_within(path)),
    };
    let used = p.media_use(&ids);
    let mut text = match (target, ids.len()) {
        (Target::Folder(_), 0) => return None,
        (Target::Folder(_), 1) => "The file inside is deleted with it.".to_string(),
        (Target::Folder(_), n) => format!("The {n} files inside are deleted with it."),
        (Target::Media(_), _) if !used.any() => return None,
        (Target::Media(_), _) => "It is in use.".to_string(),
    };
    if used.any() {
        text += &format!(" This also removes {} from your project.", used.text());
    }
    Some((format!("Delete \"{name}\"?"), text + "\n\nFiles on your disk aren't touched."))
}

/// Deletes media or a folder (through the AI's tools for it).
fn delete(ctx: &egui::Context, ed: &mut Editor, target: Target) {
    let (ids, name) = match &target {
        Target::Media(id) => (vec![*id], ed.project.media(*id).map(|m| m.name.clone()).unwrap_or_default()),
        Target::Folder(path) => (ed.project.media_within(path), format!("folder {}", folder_label(path))),
    };
    let done = match &target {
        Target::Media(id) => crate::agent::run_tool(ed, ctx, "delete_media", &serde_json::json!({ "media": [id.0.to_string()], "confirm": true })),
        Target::Folder(path) => crate::agent::run_tool(ed, ctx, "delete_folder", &serde_json::json!({ "path": path, "confirm": true })),
    };
    if let Err(e) = done {
        ed.status = format!("Can't delete: {e}");
        return;
    }
    for id in ids {
        ed.thumbs.forget(id);
        ed.waves.forget(id);
    }
    if let Target::Folder(path) = &target
        && folders::is_within(&ed.folder, path)
    {
        ed.folder = folders::parent(path).to_string();
    }
    ed.status = format!("Deleted {name}");
}

/// Asks before deleting something that takes more along.
fn delete_prompt(ctx: &egui::Context, ed: &mut Editor) {
    let Some(d) = &ed.deleting else { return };
    let frame = egui::Frame::new().fill(theme::PANEL).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(10).inner_margin(20);
    let modal = egui::Modal::new(egui::Id::unique("delete_media_prompt")).frame(frame).show(ctx, |ui| {
        ui.set_width(320.0);
        ui.add(egui::Label::new(RichText::new(&d.title).size(16.0).strong()).wrap());
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(&d.text).color(theme::TEXT_DIM)).wrap());
        ui.add_space(14.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            let yes = ui.add(egui::Button::new(RichText::new("Delete").strong().color(Color32::WHITE)).fill(theme::ACCENT).min_size(vec2(80.0, 28.0))).clicked();
            let no = ui.add(egui::Button::new("Cancel").min_size(vec2(70.0, 28.0))).clicked();
            (yes || no).then_some(yes)
        })
        .inner
    });
    let Some(yes) = modal.inner.or(modal.should_close().then_some(false)) else { return };
    let d = ed.deleting.take().expect("asked above");
    if yes {
        delete(ctx, ed, d.target);
    }
}

pub fn ui(ui: &mut egui::Ui, ed: &mut Editor) {
    // A project was just opened: show its folders as they were saved.
    if std::mem::take(&mut ed.restore_media_view) {
        restore_view(ui.ctx(), ed);
    }
    // Files dropped onto the window from Explorer.
    let dropped: Vec<_> = ui.ctx().input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
    if !dropped.is_empty() {
        add_paths(ed, dropped);
    }
    // The open folder may have vanished (undo of an import, opened another project, ...).
    if !ed.project.has_folder(&ed.folder) {
        ed.folder.clear();
    }

    let mut ops = Vec::new();
    egui::Panel::left("media_folders").resizable(true).default_size(170.0).min_size(120.0).show(ui, |ui| {
        folder_tree(ui, ed, &mut ops);
    });
    egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(6)).show(ui, |ui| {
        ui.horizontal(|ui| {
            if ui.button(format!("{}  Import", icon::PLUS)).on_hover_text("Import files into the open folder").clicked() {
                import_dialog(ed);
            }
            if ui.button(format!("{}  New Folder", icon::FOLDER_PLUS)).on_hover_text("New folder inside the open folder").clicked() {
                ops.push(Op::NewIn(ed.folder.clone()));
            }
        });
        breadcrumb(ui, ed, &mut ops);
        ui.add_space(2.0);
        cards(ui, ed, &mut ops);
    });

    let ctx = ui.ctx().clone();
    for op in ops {
        apply(&ctx, ed, op);
    }
    delete_prompt(&ctx, ed);
}

/// "Project › Footage › Interviews", each part clickable.
fn breadcrumb(ui: &mut egui::Ui, ed: &Editor, ops: &mut Vec<Op>) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let mut parts = vec![String::new()];
        let mut acc = String::new();
        for part in ed.folder.split(folders::SEP).filter(|p| !p.is_empty()) {
            acc = folders::join(&acc, part);
            parts.push(acc.clone());
        }
        let last = parts.len() - 1;
        for (i, p) in parts.iter().enumerate() {
            let text = if p.is_empty() { format!("{}  Project", icon::HOUSE) } else { folders::name(p).to_string() };
            let color = if i == last { theme::TEXT } else { theme::TEXT_DIM };
            if ui.add(egui::Button::new(RichText::new(text).size(11.5).color(color)).frame(false)).clicked() && i != last {
                ops.push(Op::Open(p.clone()));
            }
            if i != last {
                ui.label(RichText::new(icon::CARET_RIGHT).size(10.0).color(theme::TEXT_DIM));
            }
        }
    });
}

fn folder_tree(ui: &mut egui::Ui, ed: &mut Editor, ops: &mut Vec<Op>) {
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("FOLDERS").size(11.0).strong().color(theme::TEXT_DIM));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let b = egui::Button::new(RichText::new(icon::FOLDER_PLUS).size(14.0)).frame(false);
            if ui.add(b).on_hover_text("New folder inside the selected folder").clicked() {
                ops.push(Op::NewIn(ed.folder.clone()));
            }
        });
    });
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        folder_children(ui, ed, "", ops);
        if ed.project.bins.is_empty() {
            ui.add(egui::Label::new(RichText::new("No folders yet").size(11.0).color(theme::TEXT_DIM)).wrap());
        }
        // Empty space below the tree stands for the top level: click to go back there,
        // drop media or folders to move them there, right-click for a new top-level folder.
        let rest = ui.allocate_response(vec2(ui.available_width(), ui.available_height().max(24.0)), Sense::click());
        if rest.clicked() {
            ops.push(Op::Open(String::new()));
        }
        drop_target(ui, &rest, "", ops);
        rest.context_menu(|ui| {
            if ui.button(format!("{}  New Folder", icon::FOLDER_PLUS)).clicked() {
                ops.push(Op::NewIn(String::new()));
                ui.close();
            }
        });
    });
}

fn folder_children(ui: &mut egui::Ui, ed: &mut Editor, parent: &str, ops: &mut Vec<Op>) {
    let subs: Vec<String> = ed.project.subfolders(parent).into_iter().map(String::from).collect();
    for path in subs {
        if ed.project.subfolders(&path).is_empty() {
            ui.horizontal(|ui| {
                // Line up with folders that have an expand arrow.
                ui.add_space(ui.spacing().icon_width);
                folder_row(ui, ed, &path, ops);
            });
        } else {
            CollapsingState::load_with_default_open(ui.ctx(), collapse_id(&path), false)
                .show_header(ui, |ui| folder_row(ui, ed, &path, ops))
                .body(|ui| folder_children(ui, ed, &path, ops));
        }
    }
}

/// Highlights `resp` while media or a folder is dragged over it, and handles the drop.
fn drop_target(ui: &egui::Ui, resp: &egui::Response, folder: &str, ops: &mut Vec<Op>) {
    let media_over = resp.dnd_hover_payload::<MediaDrag>().is_some();
    let folder_over = resp.dnd_hover_payload::<FolderDrag>().is_some_and(|f| !folders::is_within(folder, &f.0));
    if media_over || folder_over {
        ui.painter().rect_stroke(resp.rect.expand(1.0), CornerRadius::same(4), Stroke::new(1.5, theme::ON), StrokeKind::Inside);
    }
    if let Some(m) = super::browser::dropped::<MediaDrag>(&resp) {
        ops.push(Op::MoveMedia(m.0, folder.to_string()));
    }
    if let Some(f) = super::browser::dropped::<FolderDrag>(&resp)
        && f.0 != folder
    {
        ops.push(Op::MoveFolder(f.0.clone(), folder.to_string()));
    }
}

/// One folder in the tree: click to open, double-click to rename, right-click for more,
/// drag to move it into another folder, drop media or folders onto it.
fn folder_row(ui: &mut egui::Ui, ed: &mut Editor, path: &str, ops: &mut Vec<Op>) {
    if let Some((rp, buf)) = ed.renaming.as_mut().filter(|(rp, _)| rp == path) {
        let width = ui.available_width().max(60.0);
        let r = crate::app::rename_field(ui, buf, width, None);
        if r.lost_focus() {
            let cancel = ui.input(|i| i.key_pressed(egui::Key::Escape));
            ops.push(if cancel { Op::CancelRename } else { Op::Rename(rp.clone(), buf.clone()) });
        }
        return;
    }
    let selected = ed.folder == path;
    let glyph = if path.is_empty() {
        icon::HOUSE
    } else if selected {
        icon::FOLDER_OPEN
    } else {
        icon::FOLDER
    };
    let text = if path.is_empty() { "Project" } else { folders::name(path) };
    let label = format!("{glyph}  {text}");
    // One widget that senses clicks AND drags. (Wrapping the label in `dnd_drag_source`
    // put a drag-only layer over it that swallowed right-clicks and double-clicks.)
    let resp = ui.add(egui::Button::selectable(selected, label).sense(Sense::click_and_drag()));
    if !path.is_empty() {
        super::browser::drag_out(&resp, FolderDrag(path.to_string()));
        if resp.dragged_by(egui::PointerButton::Primary)
            && let Some(pos) = ui.ctx().pointer_interact_pos()
        {
            // The folder name follows the pointer while it is dragged.
            egui::Area::new(egui::Id::unique(("media_folder_drag_ghost", path)))
                .order(egui::Order::Tooltip)
                .fixed_pos(pos + vec2(14.0, 6.0))
                .interactable(false)
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| ui.label(format!("{}  {text}", icon::FOLDER)));
                });
        }
    }
    if resp.clicked() {
        ops.push(Op::Open(path.to_string()));
    }
    if resp.double_clicked() && !path.is_empty() {
        ops.push(Op::StartRename(path.to_string()));
    }
    drop_target(ui, &resp, path, ops);
    folder_menu(&resp, path, ops);
}

fn folder_menu(resp: &egui::Response, path: &str, ops: &mut Vec<Op>) {
    resp.context_menu(|ui| {
        if ui.button(format!("{}  New Folder Inside", icon::FOLDER_PLUS)).clicked() {
            ops.push(Op::NewIn(path.to_string()));
            ui.close();
        }
        if !path.is_empty() {
            if ui.button(format!("{}  Rename", icon::PENCIL_SIMPLE)).clicked() {
                ops.push(Op::StartRename(path.to_string()));
                ui.close();
            }
            if ui.button(format!("{}  Delete Folder", icon::TRASH)).on_hover_text("With everything in it").clicked() {
                ops.push(Op::Delete(Target::Folder(path.to_string())));
                ui.close();
            }
        }
    });
}

enum Entry<'a> {
    Folder(&'a str),
    Media(&'a MediaItem),
}

/// The open folder's subfolders, then its media, as a grid of cards.
fn cards(ui: &mut egui::Ui, ed: &Editor, ops: &mut Vec<Op>) {
    let rate = ed.seq().rate;
    let mut items: Vec<Entry> = ed.project.subfolders(&ed.folder).into_iter().map(Entry::Folder).collect();
    items.extend(ed.project.media.iter().filter(|m| m.bin == ed.folder).map(Entry::Media));
    if items.is_empty() {
        ui.add_space(6.0);
        ui.label(RichText::new("This folder is empty. Drop files here, click Import, or drag media onto a folder.").color(theme::TEXT_DIM));
        return;
    }
    let card_w = 98.0;
    let thumb_h = 52.0;
    // Explicit grid: horizontal_wrapped doesn't wrap drag-source widgets reliably.
    let gap = 10.0;
    // Leave room for the scrollbar so the column count doesn't flip when it appears.
    let cols = (((ui.available_width() - 12.0 + gap) / (card_w + gap)).floor() as usize).max(1);
    let rows = items.len().div_ceil(cols);
    ui.spacing_mut().item_spacing = vec2(gap, gap);
    // Only the rows in view are laid out and painted, however big the folder is.
    egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, thumb_h + 30.0, rows, |ui, visible_rows| {
        for row in visible_rows.map(|r| &items[r * cols..((r + 1) * cols).min(items.len())]) {
            ui.horizontal(|ui| {
                for entry in row {
                    match *entry {
                        Entry::Folder(path) => folder_card(ui, path, ed.project.media.iter().filter(|m| m.bin == path).count(), card_w, thumb_h, ops),
                        Entry::Media(m) => media_card(ui, ed, m, rate, card_w, thumb_h, ops),
                    }
                }
            });
        }
    });
}

fn folder_card(ui: &mut egui::Ui, path: &str, n: usize, card_w: f32, thumb_h: f32, ops: &mut Vec<Op>) {
    let (rect, resp) = ui.allocate_exact_size(vec2(card_w, thumb_h + 30.0), Sense::click());
    let thumb = egui::Rect::from_min_size(rect.min, vec2(card_w, thumb_h));
    let p = ui.painter();
    p.rect_filled(thumb, CornerRadius::same(4), if resp.hovered() { theme::WIDGET_HOVER } else { theme::WIDGET });
    p.text(thumb.center(), Align2::CENTER_CENTER, icon::FOLDER, FontId::proportional(26.0), theme::TEXT);
    p.text(pos2(rect.left() + 2.0, thumb.bottom() + 4.0), Align2::LEFT_TOP, folders::name(path), FontId::proportional(11.5), theme::TEXT);
    p.text(pos2(rect.left() + 2.0, thumb.bottom() + 18.0), Align2::LEFT_TOP, format!("{n} item(s)"), FontId::proportional(10.0), theme::TEXT_DIM);
    if resp.double_clicked() {
        ops.push(Op::Open(path.to_string()));
    }
    drop_target(ui, &resp, path, ops);
    folder_menu(&resp.on_hover_text("Double-click to open. Drop media here to move it in."), path, ops);
}

fn media_card(ui: &mut egui::Ui, ed: &Editor, m: &MediaItem, rate: halos_core::FrameRate, card_w: f32, thumb_h: f32, ops: &mut Vec<Op>) {
    let id = egui::Id::unique(("media_card", m.id));
    // A drag source follows any button; only the left one drags.
    if ui.ctx().is_being_dragged(id) && !ui.input(|i| i.pointer.primary_down()) {
        ui.ctx().stop_dragging();
    }
    let card = ui.dnd_drag_source(id, MediaDrag(m.id), |ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(card_w, thumb_h + 30.0), Sense::hover());
        let thumb = egui::Rect::from_min_size(rect.min, vec2(card_w, thumb_h));
        // Videos and animated GIFs play (silently) while the pointer rests on them.
        let hovered = ui.rect_contains_pointer(thumb) && !egui::DragAndDrop::has_any_payload(ui.ctx());
        let preview = ed.thumbs.preview(m, hovered);
        let playing = preview.is_some();
        match preview.or_else(|| ed.thumbs.get(m)) {
            Some(tex) => {
                ui.painter().rect_filled(thumb, CornerRadius::same(4), Color32::BLACK);
                paint_cover(ui, thumb, &tex, 4);
            }
            None => paint_thumb(ui.painter(), thumb, m),
        }
        let p = ui.painter();
        p.rect_stroke(thumb, CornerRadius::same(4), Stroke::new(1.0, if playing { theme::ACCENT } else { theme::BORDER }), StrokeKind::Inside);
        if m.kind == MediaKind::Video && !playing {
            // Small play badge so videos are recognisable at a glance.
            let c = thumb.right_bottom() - vec2(10.0, 10.0);
            p.circle_filled(c, 7.0, Color32::from_black_alpha(150));
            p.text(c + vec2(0.5, 0.0), Align2::CENTER_CENTER, icon::PLAY, FontId::proportional(8.0), Color32::WHITE);
        }
        p.text(pos2(rect.left() + 2.0, thumb.bottom() + 4.0), Align2::LEFT_TOP, &m.name, FontId::proportional(11.5), theme::TEXT);
        let detail = match m.duration_frames(rate) {
            Some(d) => rate.timecode(d),
            None if m.width > 0 => format!("{} × {}", m.width, m.height),
            None => "Still".into(),
        };
        p.text(pos2(rect.left() + 2.0, thumb.bottom() + 18.0), Align2::LEFT_TOP, detail, FontId::proportional(10.0), theme::TEXT_DIM);
    })
    .response
    .on_hover_text(format!("{}\nDrag onto the timeline, or onto a folder. Right-click for more.", if m.path.is_empty() { &m.name } else { &m.path }));
    // Right-click menu; dragging stays with the card above.
    ui.interact(card.rect, id.with("menu"), Sense::click()).context_menu(|ui| media_menu(ui, ed, m, ops));
}

/// A media card's right-click menu: swap its file for the compressed copy (or any file of
/// the same kind; clips, animation sounds and backgrounds using it keep every edit), or
/// delete it.
fn media_menu(ui: &mut egui::Ui, ed: &Editor, m: &MediaItem, ops: &mut Vec<Op>) {
    // Only looked up while the menu is open.
    let copy = ed.compressor.settings.out_path(std::path::Path::new(&m.path));
    let has_copy = !m.path.is_empty() && copy.is_file();
    let b = ui
        .add_enabled(has_copy, egui::Button::new(format!("{}  Use compressed copy", icon::ARROWS_IN)))
        .on_hover_text(format!("{}\nEdits stay as they are", copy.display()))
        .on_disabled_hover_text("No compressed copy in the Compressor's Save To folder yet");
    if b.clicked() {
        ops.push(Op::Replace(m.id, copy));
        ui.close();
    }
    if ui.button(format!("{}  Replace file…", icon::ARROWS_LEFT_RIGHT)).on_hover_text("Pick another file of the same kind. Edits stay as they are").clicked() {
        ops.push(Op::PickReplacement(m.id));
        ui.close();
    }
    ui.separator();
    if ui.button(format!("{}  Delete", icon::TRASH)).clicked() {
        ops.push(Op::Delete(Target::Media(m.id)));
        ui.close();
    }
}

/// Swaps a media item's file (through the `replace_media` tool, as an AI would) and drops
/// what was made from the old one.
fn replace(ctx: &egui::Context, ed: &mut Editor, id: Id, path: std::path::PathBuf) {
    let args = serde_json::json!({ "media": id.0.to_string(), "path": path.to_string_lossy() });
    match crate::agent::run_tool(ed, ctx, "replace_media", &args) {
        Ok(_) => {
            ed.thumbs.forget(id);
            ed.waves.forget(id);
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            ed.status = format!("Now using {name}. Edits kept");
        }
        Err(e) => ed.status = e,
    }
}

/// UV rectangle that crops a `tex_size` picture to fill `rect` (centred), like CSS
/// `object-fit: cover`.
pub fn cover_uv(tex_size: egui::Vec2, rect: egui::Rect) -> egui::Rect {
    let (ta, ra) = (tex_size.x / tex_size.y.max(1.0), rect.width() / rect.height().max(1.0));
    if ta > ra {
        let w = ra / ta;
        egui::Rect::from_min_max(pos2(0.5 - w / 2.0, 0.0), pos2(0.5 + w / 2.0, 1.0))
    } else {
        let h = ta / ra;
        egui::Rect::from_min_max(pos2(0.0, 0.5 - h / 2.0), pos2(1.0, 0.5 + h / 2.0))
    }
}

fn paint_cover(ui: &egui::Ui, rect: egui::Rect, tex: &egui::TextureHandle, radius: u8) {
    egui::Image::new((tex.id(), tex.resolution_vec2())).uv(cover_uv(tex.resolution_vec2(), rect)).corner_radius(radius).paint_at(ui, rect);
}

/// Placeholder while the real thumbnail is being made (or for audio / unreadable files).
pub fn paint_thumb(p: &egui::Painter, rect: egui::Rect, m: &MediaItem) {
    let r = CornerRadius::same(4);
    match m.kind {
        MediaKind::Audio => {
            p.rect_filled(rect, r, theme::WIDGET);
            let n = 13;
            let w = rect.width() * 0.4;
            for i in 0..n {
                let x = rect.center().x - w / 2.0 + w * i as f32 / (n - 1) as f32;
                let h = rect.height() * (0.15 + 0.5 * (((i as f32 * 1.7).sin() * 0.5 + 0.5) * (1.0 - (i as f32 - 6.0).abs() / 7.0)));
                p.line_segment([pos2(x, rect.center().y - h / 2.0), pos2(x, rect.center().y + h / 2.0)], Stroke::new(2.0, theme::TEXT_DIM));
            }
        }
        _ => {
            let hue = theme::hue_of(&m.name);
            let top = theme::hsv(hue, 0.55, 0.55);
            let bottom = theme::hsv((hue + 0.08) % 1.0, 0.6, 0.25);
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(rect.left_top(), top);
            mesh.colored_vertex(rect.right_top(), top);
            mesh.colored_vertex(rect.right_bottom(), bottom);
            mesh.colored_vertex(rect.left_bottom(), bottom);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            p.add(mesh);
            let glyph = if m.kind == MediaKind::Image { icon::IMAGE } else { icon::FILM_STRIP };
            p.text(rect.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(16.0), Color32::from_white_alpha(170));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, Rect};

    struct Bench {
        ctx: egui::Context,
        ed: Editor,
    }

    impl Bench {
        fn new() -> Bench {
            let mut p = halos_core::Project::new("T");
            p.add_folder("", "Old").unwrap();
            p.add_folder("", "Empty").unwrap();
            for (name, folder) in [("used.mp4", ""), ("free.mp4", ""), ("inside.mp4", "Old")] {
                p.media.push(MediaItem::new(name, "", MediaKind::Video, folder));
            }
            let clip = halos_core::Clip::new("c", halos_core::ClipSource::Media(p.media[0].id), 0, 30);
            p.sequences[0].tracks[0].clips.push(clip);
            let mut b = Bench { ctx: egui::Context::default(), ed: Editor::new(p) };
            b.frame(vec![]);
            b.frame(vec![]);
            b
        }

        /// One frame; returns where each text is.
        fn frame(&mut self, events: Vec<Event>) -> Vec<(String, Rect)> {
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(900.0, 600.0));
            let mut out = self.ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |u| ui(u, &mut self.ed));
            out.textures_delta.clear();
            let mut texts = Vec::new();
            fn walk(s: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match s {
                    egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            out.shapes.iter().for_each(|s| walk(&s.shape, &mut texts));
            texts
        }

        /// The last text that ends like this (menus and the prompt are drawn last).
        fn find(&mut self, text: &str) -> Pos2 {
            let all = self.frame(vec![]);
            all.iter().rev().find(|t| t.0.ends_with(text)).unwrap_or_else(|| panic!("no {text} in {all:?}")).1.center()
        }

        fn button(&mut self, pos: Pos2, button: PointerButton, pressed: bool) {
            self.frame(vec![Event::PointerMoved(pos), Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }]);
        }

        fn click(&mut self, pos: Pos2, button: PointerButton) {
            self.frame(vec![Event::PointerMoved(pos)]);
            self.button(pos, button, true);
            self.button(pos, button, false);
            self.frame(vec![]);
            self.frame(vec![]);
        }

        /// Presses, moves 60 px and says whether something is being dragged, then lets go.
        fn drags(&mut self, pos: Pos2, button: PointerButton) -> bool {
            self.frame(vec![Event::PointerMoved(pos)]);
            self.button(pos, button, true);
            let mut any = egui::DragAndDrop::has_any_payload(&self.ctx);
            for d in [20.0, 60.0] {
                self.frame(vec![Event::PointerMoved(pos + vec2(d, 150.0))]);
                any |= egui::DragAndDrop::has_any_payload(&self.ctx) || self.ctx.dragged_id().is_some();
            }
            self.button(pos + vec2(60.0, 150.0), button, false);
            self.frame(vec![]);
            any
        }

        fn names(&self) -> Vec<&str> {
            self.ed.project.media.iter().map(|m| m.name.as_str()).collect()
        }
    }

    #[test]
    fn only_the_left_button_drags() {
        let mut b = Bench::new();
        for text in ["free.mp4", "  Old"] {
            let at = b.find(text);
            assert!(!b.drags(at, PointerButton::Secondary), "right on {text}");
            assert!(!b.drags(at, PointerButton::Middle), "middle on {text}");
            assert!(b.drags(at, PointerButton::Primary), "left on {text}");
        }
    }

    #[test]
    fn the_menu_deletes_media_and_asks_when_it_is_used() {
        let mut b = Bench::new();
        let at = b.find("free.mp4");
        b.click(at, PointerButton::Secondary);
        let at = b.find("  Delete");
        b.click(at, PointerButton::Primary);
        assert_eq!(b.names(), ["used.mp4", "inside.mp4"], "nothing uses it: gone at once");

        let at = b.find("used.mp4");
        b.click(at, PointerButton::Secondary);
        let at = b.find("  Delete");
        b.click(at, PointerButton::Primary);
        assert!(b.ed.deleting.as_ref().unwrap().text.contains("1 clip"));
        let at = b.find("Cancel");
        b.click(at, PointerButton::Primary);
        assert!(b.ed.deleting.is_none() && b.names().len() == 2);

        let id = b.ed.project.media[0].id;
        let ctx = b.ctx.clone();
        apply(&ctx, &mut b.ed, Op::Delete(Target::Media(id)));
        b.frame(vec![]);
        let at = b.find("Delete");
        b.click(at, PointerButton::Primary);
        assert_eq!(b.names(), ["inside.mp4"]);
        assert!(b.ed.seq().tracks[0].clips.is_empty());
        b.ed.undo();
        assert!(b.names().contains(&"used.mp4") && b.ed.seq().tracks[0].clips.len() == 1);
    }

    #[test]
    fn a_folder_with_files_asks_and_takes_them_along() {
        let mut b = Bench::new();
        let ctx = b.ctx.clone();
        apply(&ctx, &mut b.ed, Op::Delete(Target::Folder("Empty".into())));
        assert!(b.ed.deleting.is_none() && b.ed.project.bins == ["Old"]);

        b.ed.folder = "Old".into();
        apply(&ctx, &mut b.ed, Op::Delete(Target::Folder("Old".into())));
        assert!(b.ed.deleting.is_some() && b.names().len() == 3, "asks first");
        b.frame(vec![]);
        let at = b.find("Delete");
        b.click(at, PointerButton::Primary);
        assert_eq!(b.names(), ["used.mp4", "free.mp4"]);
        assert!(b.ed.project.bins.is_empty() && b.ed.folder.is_empty());
    }
}
