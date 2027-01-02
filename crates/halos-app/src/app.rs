//! Top-level application: editor state, top bar, docked panels and shortcuts.

use egui_phosphor::regular as icon;
use halos_core::{Edit, Frame, History, Id, Project, SeqKind, Sequence};
use egui::RichText;
use egui_dock::{DockArea, DockState, NodeIndex, Style};

use crate::keymap::{Action, Keymap, Place};
use crate::panels;
use crate::panels::shortcuts::ShortcutsWindow;
use crate::theme;
use crate::timeline::TimelineView;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tab {
    Media,
    EffectsBrowser,
    Transitions,
    Monitor,
    Inspector,
    Properties,
    ClipEffects,
    Graph,
    Timeline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Workspace {
    VideoEdit,
    AudioEdit,
    Image,
    Animate,
    Converter,
    Compressor,
    Export,
}

impl Workspace {
    const ALL: [(Workspace, &'static str, &'static str); 7] = [
        (Workspace::VideoEdit, icon::FILM_STRIP, "Video Edit"),
        (Workspace::AudioEdit, icon::WAVEFORM, "Audio Edit"),
        (Workspace::Image, icon::IMAGE, "Image"),
        (Workspace::Animate, icon::NOTE_PENCIL, "Animation"),
        (Workspace::Converter, icon::ARROWS_CLOCKWISE, "Converter"),
        (Workspace::Compressor, icon::ARROWS_IN, "Compressor"),
        (Workspace::Export, icon::EXPORT, "Export"),
    ];
}

/// See [`Editor::make_light_map`].
pub struct LightJob {
    pub clip: Id,
    pub work: halos_audio::measure::Work,
    done: std::sync::mpsc::Receiver<Result<halos_agent::sound_tools::After, String>>,
}

impl Drop for LightJob {
    fn drop(&mut self) {
        // The engine is a program of its own: it mustn't go on for nobody.
        self.work.stop();
    }
}

/// Everything the panels read and change.
pub struct Editor {
    pub project: Project,
    pub project_path: Option<std::path::PathBuf>,
    /// The user's favorite brushes and brushes of their own (all projects share it).
    pub brushes: halos_core::BrushLibrary,
    /// A brush being made or changed in the brush editor (open while set).
    pub brush_draft: Option<crate::panels::brush_editor::Draft>,
    /// A save running in the background.
    pub saving: Option<crate::project_file::SaveJob>,
    /// An AI map for Advance Lighting being made in the background.
    pub light_job: Option<LightJob>,
    /// Set when a project was opened: the Media panel restores its saved folder view.
    pub restore_media_view: bool,
    /// Set by the Timeline's graph button: bring the Graph tab to the front.
    pub show_graph: bool,
    /// Where the Sequence monitor drew the picture this frame (for AI snapshots).
    pub picture_rect: Option<egui::Rect>,
    /// Draw the picture without selection outlines and handles (an AI snapshot).
    pub clean_picture: bool,
    /// A video export in progress (File → Export Video).
    pub export: Option<Box<crate::export::Export>>,
    /// Asked for this frame, started where the GPU renderer is at hand.
    pub export_request: Option<ExportRequest>,
    /// The Export page's settings, file and range.
    pub export_settings: halos_export::Settings,
    pub export_path: Option<std::path::PathBuf>,
    /// The format `export_path`'s extension was last matched to.
    pub export_path_format: Option<halos_export::Format>,
    /// Export only In..Out (when they're set).
    pub export_in_out: bool,
    /// How the last export ended: the file written, or why it failed.
    pub last_export: Option<Result<std::path::PathBuf, String>>,
    /// The Compressor page's files and settings.
    pub compressor: crate::panels::compressor::Page,
    /// Workspace to switch to next frame (asked for by a page).
    pub go_to: Option<Workspace>,
    pub history: History,
    pub seq_index: usize,
    pub playhead: f64,
    pub playing: bool,
    /// Wall-clock time of the last playback advance (`None` while paused).
    play_tick: Option<std::time::Instant>,
    /// Ping-Pong is on its way back.
    pub play_back: bool,
    /// Selected clips, in the order they were selected.
    pub selection: Vec<Id>,
    /// Media folder open in the Media tab ("" = project root).
    pub folder: String,
    /// Folder being renamed in the Media tab: (path, text typed so far).
    pub renaming: Option<(String, String)>,
    /// What the Media tab asks about before deleting it.
    pub deleting: Option<crate::panels::media::Deleting>,
    pub timeline: TimelineView,
    pub status: String,
    pub dirty: bool,
    /// CPU time of the last UI frame, in milliseconds (shown in the status bar).
    pub frame_ms: f32,
    /// Media thumbnails and hover previews.
    pub thumbs: crate::thumbs::Thumbs,
    /// Sound waveforms of audio clips, read in the background.
    pub waves: crate::waves::Waves,
    /// The animation background's textures and pictures.
    pub backdrops: crate::backdrops::Backdrops,
    /// Video frames and pictures shown in the Sequence monitor.
    pub frames: crate::preview::Frames,
    /// Draws effects, color, blend modes and transitions (`None` without a GPU).
    pub gpu: Option<crate::compositor::Shared>,
    /// The Sequence monitor's resolution: 1 = full, 0.5 = half, 0.25 = a quarter.
    pub quality: f32,
    /// Copied clips (Ctrl+C), pasted at the playhead.
    pub clipboard: Vec<halos_core::ops::Copied>,
    /// The preview monitor fills the whole screen (Esc leaves).
    pub fullscreen: bool,
    /// Set when a project file was just opened, so the app switches to its workspace.
    pub just_opened: bool,
    /// Tool used on the Sequence monitor's picture.
    pub canvas_tool: CanvasTool,
    /// The Rotoscope tool.
    pub roto: crate::panels::roto::State,
    /// Shape the shape tool draws (the last one picked).
    pub shape_kind: halos_core::ShapeKind,
    /// Mask being drawn with the pen: (clip, mask).
    pub pen: Option<(Id, Id)>,
    /// Mask picked on the picture: (clip, mask). The Inspector then shows only it.
    pub selected_mask: Option<(Id, Id)>,
    /// Transition picked on the timeline: (clip, at its start). Only while no clip is
    /// selected; see [`Editor::picked_transition`].
    pub selected_transition: Option<(Id, bool)>,
    /// What a press on the picture is doing until release.
    pub canvas_drag: Option<crate::panels::canvas::CanvasDrag>,
    /// Text being typed with the text tool.
    pub text_draft: Option<crate::panels::canvas::TextDraft>,
    /// Zoom and pan of the Animation workspace's canvas.
    pub anim_view: crate::panels::animation::View,
    /// Strokes in progress and drawing textures of the Animation canvas.
    pub anim_paint: crate::panels::anim_paint::Paint,
    /// The Audio Edit page (its look only, for now).
    pub audio_page: crate::panels::audio::Page,
    /// Undo histories and playheads of the sequences not open (see `switch_to`).
    parked: halos_core::Parked,
}

/// An export asked for by the menu or an AI agent.
pub struct ExportRequest {
    pub path: std::path::PathBuf,
    pub settings: halos_export::Settings,
    /// Sequence frames, end exclusive; `None` exports in..out (or the whole sequence).
    pub range: Option<(Frame, Frame)>,
    pub reply: Option<std::sync::mpsc::Sender<Result<serde_json::Value, String>>>,
}

/// Tools for the Sequence monitor's picture (shown on the Timeline tab's bar).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanvasTool {
    /// Click to select, drag to move; drag mask points.
    Select,
    /// Draw masks on the selected clip.
    Pen,
    /// Drag out a shape (see `Editor::shape_kind`).
    Shape,
    /// Click to type text.
    Text,
    /// Draw around somebody, who is then followed through the clip.
    Roto,
}

impl Editor {
    pub fn new(project: Project) -> Self {
        Editor {
            project,
            project_path: None,
            brushes: halos_core::BrushLibrary::default(),
            brush_draft: None,
            saving: None,
            light_job: None,
            restore_media_view: false,
            show_graph: false,
            picture_rect: None,
            clean_picture: false,
            export: None,
            export_request: None,
            export_settings: halos_export::Settings::default(),
            export_path: None,
            export_path_format: None,
            export_in_out: true,
            last_export: None,
            compressor: Default::default(),
            go_to: None,
            history: History::default(),
            seq_index: 0,
            playhead: 0.0,
            playing: false,
            play_tick: None,
            play_back: false,
            selection: Vec::new(),
            folder: String::new(),
            renaming: None,
            deleting: None,
            timeline: TimelineView::default(),
            status: "Ready".into(),
            dirty: false,
            frame_ms: 0.0,
            thumbs: Default::default(),
            waves: Default::default(),
            backdrops: Default::default(),
            frames: Default::default(),
            gpu: None,
            quality: 1.0,
            clipboard: Vec::new(),
            fullscreen: false,
            just_opened: false,
            canvas_tool: CanvasTool::Select,
            roto: Default::default(),
            shape_kind: halos_core::ShapeKind::Rectangle,
            pen: None,
            selected_transition: None,
            selected_mask: None,
            canvas_drag: None,
            text_draft: None,
            anim_view: Default::default(),
            anim_paint: Default::default(),
            audio_page: Default::default(),
            parked: Default::default(),
        }
    }

    /// Everything the picture shows is decoded and on the GPU.
    pub fn picture_settled(&self) -> bool {
        self.frames.settled() && !self.gpu.as_ref().is_some_and(|g| g.borrow().stale())
    }

    /// Replaces the project being worked on, keeping what isn't part of it.
    fn replace_project(&mut self, project: Project) {
        let old = std::mem::replace(self, Editor::new(project));
        self.brushes = old.brushes;
        self.project.view.draw.recall_colors(&self.brushes.recent);
        self.gpu = old.gpu;
        self.quality = old.quality;
        self.clipboard = old.clipboard;
        // The user's own voices and folders, and the sound card, belong to no project.
        self.audio_page.engine.shelf = old.audio_page.engine.shelf;
    }

    /// Remembers the drawing color as just used, for this project and the next ones.
    pub fn used_color(&mut self) {
        let d = &mut self.project.view.draw;
        d.used_color();
        if self.brushes.recent != d.recent {
            self.brushes.recent.clone_from(&d.recent);
        }
    }

    pub fn seq(&self) -> &Sequence {
        &self.project.sequences[self.seq_index]
    }

    /// Opens another sequence of the project (the video edit or the animation). Each one
    /// keeps its own undo history and playhead; playback stops and the selection clears.
    pub fn switch_to(&mut self, index: usize) {
        if index == self.seq_index || index >= self.project.sequences.len() {
            return;
        }
        let (from, to) = (self.seq().id, self.project.sequences[index].id);
        self.playing = false;
        self.play_tick = None;
        self.parked.switch(from, &mut self.history, &mut self.playhead, to);
        self.seq_index = index;
        self.selection.clear();
        self.selected_mask = None;
        self.pen = None;
        self.canvas_drag = None;
        self.text_draft = None;
        // Each canvas is seen whole when it opens.
        self.anim_paint.cancel();
        self.anim_view = Default::default();
        self.project.view.draw.selection = None;
    }

    /// Removes a sequence that isn't open.
    pub fn remove_sequence(&mut self, index: usize) {
        if index != self.seq_index && index < self.project.sequences.len() {
            self.project.sequences.remove(index);
            self.seq_index -= usize::from(index < self.seq_index);
            self.dirty = true;
        }
    }

    pub fn playhead_frame(&self) -> Frame {
        self.playhead.floor() as Frame
    }

    /// Applies an edit through undo history and reports failures in the status bar.
    pub fn edit(&mut self, edit: Edit) -> bool {
        self.edit_merging(edit, None)
    }

    pub fn edit_merging(&mut self, edit: Edit, merge_key: Option<u64>) -> bool {
        let seq = &mut self.project.sequences[self.seq_index];
        match self.history.apply_merging(seq, &edit, merge_key) {
            Ok(()) => {
                self.dirty = true;
                self.fix_selection();
                true
            }
            Err(e) => {
                self.status = format!("Can't do that: {e}");
                false
            }
        }
    }

    pub fn undo(&mut self) {
        let ok = self.history.undo(&mut self.project.sequences[self.seq_index]);
        self.project.restore_used_media();
        self.status = if ok { "Undo".into() } else { "Nothing to undo".into() };
        self.fix_selection();
    }

    pub fn redo(&mut self) {
        let ok = self.history.redo(&mut self.project.sequences[self.seq_index]);
        self.project.restore_used_media();
        self.status = if ok { "Redo".into() } else { "Nothing to redo".into() };
        self.fix_selection();
    }

    /// Drops selected ids whose clips no longer exist (after delete, undo, ...).
    pub(crate) fn fix_selection(&mut self) {
        let seq = &self.project.sequences[self.seq_index];
        self.selection.retain(|c| seq.find_clip(*c).is_some());
    }

    pub fn is_selected(&self, clip: Id) -> bool {
        self.selection.contains(&clip)
    }

    /// The clip shown in the Inspector: when one clip is selected, or one linked group
    /// (a video and its sound) — then the clip that was clicked, which comes first.
    pub fn single_selected(&self) -> Option<Id> {
        match self.selection.as_slice() {
            [one] => Some(*one),
            [first, ..] => {
                let link = self.seq().find_clip(*first).and_then(|(_, c)| c.link)?;
                let all_linked = self.selection.iter().all(|id| self.seq().find_clip(*id).is_some_and(|(_, c)| c.link == Some(link)));
                all_linked.then_some(*first)
            }
            _ => None,
        }
    }

    /// `clip` first, then the clips linked to it (its video or sound).
    pub fn with_links(&self, clip: Id) -> Vec<Id> {
        let mut v = vec![clip];
        v.extend(self.seq().linked(clip).into_iter().filter(|id| *id != clip));
        v
    }

    /// Selects `clip` and the clips linked to it.
    pub fn select_only(&mut self, clip: Id) {
        self.selected_mask = None;
        self.selection = self.with_links(clip);
    }

    /// Selects just `clip`, not its linked clips (Alt+click: edit one side alone).
    pub fn select_single(&mut self, clip: Id) {
        self.selected_mask = None;
        self.selection = vec![clip];
    }

    /// Adds or removes `clip` (with its linked clips) from the selection.
    pub fn toggle_selected(&mut self, clip: Id) {
        let group = self.with_links(clip);
        if self.selection.contains(&clip) {
            self.selection.retain(|c| !group.contains(c));
        } else {
            for c in group {
                if !self.selection.contains(&c) {
                    self.selection.push(c);
                }
            }
        }
    }

    pub fn select_all(&mut self) {
        self.selection = self.seq().tracks.iter().filter(|t| !t.locked).flat_map(|t| t.clips.iter().map(|c| c.id)).collect();
        self.status = format!("{} clips selected", self.selection.len());
    }

    /// Razor at the playhead: cuts the selected clips under the playhead, or, if none of
    /// them is under it, every clip under the playhead.
    pub fn split_at_playhead(&mut self) {
        let at = self.playhead_frame();
        // A Split also cuts the clips linked to it, so cut each link group only once.
        let mut done_links = Vec::new();
        let under: Vec<Edit> = self
            .selection
            .iter()
            .filter_map(|id| self.seq().find_clip(*id).map(|(_, c)| c))
            .filter(|c| at > c.start && at < c.end())
            .filter(|c| match c.link {
                Some(l) if done_links.contains(&l) => false,
                Some(l) => {
                    done_links.push(l);
                    true
                }
                None => true,
            })
            .map(|c| Edit::Split { clip: c.id, at })
            .collect();
        let edit = if under.is_empty() { Edit::SplitAll { at } } else { Edit::Batch(under) };
        if self.edit(edit) {
            self.status = format!("Cut at {}", self.seq().rate.timecode(at));
        }
    }

    /// Deletes every selected clip as one undo step.
    /// Is the rotoscope of this clip being worked on? Then the whole picture is shown.
    pub fn works_on_roto(&self, clip: Id) -> bool {
        self.canvas_tool == CanvasTool::Roto && !self.playing && !self.clean_picture && self.export.is_none() && self.single_selected() == Some(clip)
    }

    /// The mask picked on the picture, if it belongs to the one selected clip.
    pub fn picked_mask(&self) -> Option<(Id, Id)> {
        let (c, m) = self.selected_mask?;
        let id = self.single_selected()?;
        let (_, clip) = self.seq().find_clip(id)?;
        (c == id && clip.masks.iter().any(|x| x.id == m)).then_some((c, m))
    }

    /// The selected clip and the playhead's frame inside it, for keyframing.
    fn keyframe_target(&self) -> Option<(halos_core::Clip, Frame)> {
        let id = self.single_selected()?;
        let (t, c) = self.seq().find_clip(id)?;
        let at = self.playhead_frame();
        (t.kind == halos_core::TrackKind::Video && at >= c.start && at < c.end()).then(|| (c.clone(), at - c.start))
    }

    /// Is there a keyframe at the playhead on what the keyframe buttons act on (the
    /// picked mask's path, else the clip's transform)? `None` when nothing can be keyed.
    pub fn key_at_playhead(&self) -> Option<bool> {
        let (c, rel) = self.keyframe_target()?;
        Some(match self.picked_mask() {
            Some((_, m)) => c.masks.iter().find(|x| x.id == m).is_some_and(|x| x.path.key_index(rel).is_some()),
            None => c.params().iter().any(|p| p.key_index(rel).is_some()),
        })
    }

    /// Adds a keyframe at the playhead: on the picked mask's path, or on the clip's
    /// transform (every animated property; all of them if none is animated yet).
    pub fn add_keyframe(&mut self) {
        let Some((mut c, rel)) = self.keyframe_target() else {
            self.status = "Select a video clip under the playhead to keyframe it".into();
            return;
        };
        match self.picked_mask() {
            Some((_, m)) => {
                let Some(mask) = c.masks.iter_mut().find(|x| x.id == m) else { return };
                if !mask.path.is_animated() {
                    mask.path.toggle_animation(rel);
                } else if mask.path.key_index(rel).is_none() {
                    mask.path.toggle_key(rel);
                }
            }
            None => {
                // Every animated value (transform, effects...) gets a key; with none
                // animated yet, the transform starts animating.
                let any = c.params().iter().any(|p| p.is_animated());
                if any {
                    for p in c.params_mut() {
                        if p.is_animated() && p.key_index(rel).is_none() {
                            p.toggle_key(rel);
                        }
                    }
                } else {
                    let t = &mut c.transform;
                    for p in [&mut t.pos_x, &mut t.pos_y, &mut t.scale, &mut t.rotation, &mut t.opacity] {
                        p.toggle_animation(rel);
                    }
                }
            }
        }
        if self.seq().find_clip(c.id).is_some_and(|(_, old)| *old != c) {
            self.edit(Edit::ReplaceClip { clip: c });
            self.status = "Keyframe added".into();
        }
    }

    /// Removes the keyframes at the playhead (picked mask's path, or the clip's transform).
    pub fn remove_keyframe(&mut self) {
        let Some((mut c, rel)) = self.keyframe_target() else { return };
        match self.picked_mask() {
            Some((_, m)) => {
                if let Some(mask) = c.masks.iter_mut().find(|x| x.id == m)
                    && mask.path.key_index(rel).is_some()
                {
                    mask.path.toggle_key(rel);
                }
            }
            None => {
                for p in c.params_mut() {
                    if p.key_index(rel).is_some() {
                        p.toggle_key(rel);
                    }
                }
            }
        }
        if self.seq().find_clip(c.id).is_some_and(|(_, old)| *old != c) {
            self.edit(Edit::ReplaceClip { clip: c });
            self.status = "Keyframe removed".into();
        }
    }

    /// Deletes the picked mask (Del with a mask picked on the picture).
    pub fn delete_picked_mask(&mut self) -> bool {
        let Some((c, m)) = self.picked_mask() else { return false };
        let Some((_, clip)) = self.seq().find_clip(c) else { return false };
        let mut clip = clip.clone();
        clip.masks.retain(|x| x.id != m);
        if self.pen.is_some_and(|(_, pm)| pm == m) {
            self.pen = None;
        }
        self.selected_mask = None;
        self.edit(Edit::ReplaceClip { clip });
        self.status = "Mask deleted".into();
        true
    }

    pub fn delete_selected(&mut self, ripple: bool) {
        if let Some((clip, at_start)) = self.picked_transition() {
            self.selected_transition = None;
            self.change_transition(clip, at_start, None, None);
            self.status = "Transition deleted".into();
            return;
        }
        if self.selection.is_empty() {
            return;
        }
        if !ripple && self.delete_picked_mask() {
            return;
        }
        let n = self.selection.len();
        let edits = self.selection.iter().map(|&clip| if ripple { Edit::RippleDelete { clip } } else { Edit::RemoveClip { clip } }).collect();
        if self.edit(Edit::Batch(edits)) {
            self.selection.clear();
            let what = if n == 1 { "clip".to_string() } else { format!("{n} clips") };
            self.status = if ripple { format!("Ripple deleted {what}") } else { format!("Deleted {what}") };
        }
    }

    /// Saves the project and all its media into one `.hls` file, in the background.
    pub fn save_project(&mut self, ctx: &egui::Context, save_as: bool) {
        use crate::project_file::EXT;
        if self.saving.is_some() {
            self.status = "Still saving…".into();
            return;
        }
        // Older `.halos` projects are saved as `.hls` from now on.
        let current = self.project_path.clone().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXT)));
        let path = match (&current, save_as) {
            (Some(p), false) => Some(p.clone()),
            _ => rfd::FileDialog::new().add_filter("Halos project", &[EXT]).set_file_name(format!("{}.{EXT}", self.project.name)).save_file(),
        };
        if let Some(path) = path {
            self.save_project_to(ctx, path);
        }
    }

    /// Saves to `path` (made to end in `.hls`) in the background.
    pub fn save_project_to(&mut self, ctx: &egui::Context, path: std::path::PathBuf) {
        use crate::project_file::EXT;
        if self.saving.is_some() {
            self.status = "Still saving…".into();
            return;
        }
        let path = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXT)) { path } else { path.with_extension(EXT) };
        let current = self.project_path.clone().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXT)));
        // The folder view goes with the project (not an edit: no undo step).
        self.project.view = crate::panels::media::current_view(ctx, self);
        let c = ctx.clone();
        self.saving = Some(crate::project_file::start_save(&self.project, path, current.as_deref(), move || c.request_repaint()));
        // Changes made while saving mark it unsaved again.
        self.dirty = false;
        self.status = "Saving…".into();
    }

    /// Has an AI model make the normal map of a clip, beside the app, which goes on as
    /// always. The same work as the AI tool `make_light_map`; the button it was asked with
    /// says what it downloads.
    pub fn make_light_map(&mut self, ctx: &egui::Context, clip: Id, q: halos_effects::light::Quality) {
        if self.light_job.is_some() {
            return;
        }
        let args = serde_json::json!({ "clip": clip, "quality": q.name(), "download": true });
        let slow = match halos_agent::light_tools::begin(&mut crate::agent::Live { ed: self, ctx }, &args) {
            Ok(halos_agent::sound_tools::Answer::Later(s)) => s,
            Ok(_) => return,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        let work = halos_audio::measure::Work::default();
        let (tx, done) = std::sync::mpsc::channel();
        let (w, c) = (work.clone(), ctx.clone());
        let started = std::thread::Builder::new().name("halos-light-map".into()).spawn(move || {
            let _ = tx.send((slow.run)(&w));
            c.request_repaint();
        });
        match started {
            Ok(_) => {
                self.status = "Making the light map…".into();
                self.light_job = Some(LightJob { clip, work, done });
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// Call every frame: gives a clip its light map once it is made.
    pub fn poll_light_map(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.light_job else { return };
        let r = match job.done.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                // Often enough for the bar to move.
                ctx.request_repaint_after(std::time::Duration::from_millis(400));
                return;
            }
            Err(_) => Err("It stopped unexpectedly".into()),
        };
        self.light_job = None;
        self.status = match r.and_then(|after| after(&mut crate::agent::Live { ed: self, ctx })) {
            Ok(_) => "Light map made".into(),
            Err(e) if e == "Stopped" => "Light map canceled".into(),
            Err(e) => format!("No light map: {e}"),
        };
    }

    /// Call every frame: shows save progress and finishes a save that's done.
    pub fn poll_save(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.saving else { return };
        match crate::project_file::poll(job) {
            None => {
                self.status = format!("Saving… {:.0}%", job.progress() * 100.0);
                ctx.request_repaint_after(std::time::Duration::from_millis(150));
            }
            Some(result) => {
                self.saving = None;
                match result {
                    Ok(saved) => {
                        // From now on the media is read from inside the project file.
                        crate::project_file::use_packed_media(&mut self.project, &saved.path, &saved.index);
                        self.status = if saved.missing.is_empty() {
                            format!("Saved {}", saved.path.display())
                        } else {
                            format!("Saved {} — not found, left out: {}", saved.path.display(), saved.missing.join(", "))
                        };
                        self.project_path = Some(saved.path);
                    }
                    Err(e) => {
                        self.dirty = true;
                        self.status = format!("Save failed: {e}");
                    }
                }
            }
        }
    }

    pub fn open_project(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("Halos project", &[crate::project_file::EXT, "halos"]).pick_file() else { return };
        self.open_path(path);
    }

    /// Opens a project file (from the Open dialog or the command line).
    pub fn open_path(&mut self, path: std::path::PathBuf) {
        if self.saving.is_some() {
            self.status = "Wait for the save to finish".into();
            return;
        }
        match crate::project_file::open(&path) {
            Ok(mut p) if !p.sequences.is_empty() => {
                p.repair_folders();
                // Older files numbered video tracks from the bottom.
                for s in &mut p.sequences {
                    s.renumber_tracks();
                }
                self.replace_project(p);
                self.restore_media_view = true;
                self.playhead = 0.0;
                self.status = format!("Opened {}", path.display());
                self.project_path = Some(path);
                self.just_opened = true;
            }
            Ok(_) => self.status = "That project has no sequences".into(),
            Err(e) => self.status = format!("Open failed: {e}"),
        }
    }

    /// Switches the picture tool. Finishes a mask being drawn with the pen.
    pub fn set_canvas_tool(&mut self, tool: CanvasTool) {
        if tool != CanvasTool::Pen {
            crate::panels::canvas::finish_pen(self);
        }
        self.roto.rest();
        self.canvas_tool = tool;
        if tool == CanvasTool::Roto {
            crate::panels::roto::pick_clip(self);
        }
        self.status = match tool {
            CanvasTool::Select => "Select tool — click the picture to pick a clip, drag to move it".into(),
            CanvasTool::Pen => "Pen tool — select a clip, then click points on the picture to draw a mask".into(),
            CanvasTool::Shape => format!("Shape tool — drag on the picture to draw a {} (Shift keeps it even)", self.shape_kind.label().to_lowercase()),
            CanvasTool::Roto => "Rotoscope — draw around somebody or something, then Track".into(),
            CanvasTool::Text => "Text tool — click the picture to type text, or click existing text to change it".into(),
        };
    }

    /// Starts working on a new project made by the New Project dialog.
    pub fn new_project(&mut self, project: Project) {
        self.replace_project(project);
        self.status = format!("New project \"{}\"", self.project.name);
    }
}

pub struct HalosApp {
    pub ed: Editor,
    pub(crate) dock: DockState<Tab>,
    workspace: Workspace,
    /// Lives here (not in Editor) so opening a project keeps your shortcuts.
    keymap: Keymap,
    shortcuts_window: ShortcutsWindow,
    pub(crate) connect_window: crate::connect::ConnectWindow,
    pub(crate) encore_window: crate::encore::EncoreWindow,
    /// Whether the window was last told to be fullscreen (follows `ed.fullscreen`).
    window_fullscreen: bool,
    new_dialog: crate::new_project::NewProjectDialog,
    /// AI agents connected through `halos-mcp` (see agent.rs).
    agents: Option<crate::agent::Agents>,
    /// Sound output, opened the first time something audible plays.
    audio: Option<halos_audio::output::Player>,
    /// No sound card could be opened: play silently on the system clock.
    audio_failed: bool,
    /// Workspace and sequence as last matched up (see `sync_sequence`).
    synced: Option<(Workspace, halos_core::Id)>,
    /// What the Animation workspace had open: the animation or a character.
    animated: Option<halos_core::Id>,
    /// The playhead as the sound clock last set it (a different value means the user
    /// moved it, so the sound jumps there too).
    audio_last: f64,
    /// The window is still the small borderless one that holds only the New Project
    /// dialog (Halos just started); it becomes the editor window once there's a project.
    startup_window: bool,
    /// Copies of unsaved work, for after a crash.
    autosave: crate::autosave::Autosave,
    /// Unsaved work of a Halos that didn't close properly, offered at the start.
    recovered: Option<crate::autosave::Recovered>,
    /// Closing with unsaved changes: ask first.
    closing: Closing,
}

/// Closing the window with unsaved changes.
#[derive(Clone, Copy, PartialEq)]
enum Closing {
    No,
    /// Asking what to do with them.
    Ask,
    /// Saving; then close.
    AfterSave,
    Yes,
}

/// The project file Halos was started with (`halos.exe some.hls`, e.g. double-clicking
/// a project file), if any.
pub fn project_arg() -> Option<std::path::PathBuf> {
    std::env::args_os().nth(1).map(std::path::PathBuf::from).filter(|p| crate::project_file::is_project_file(p))
}

/// Asks Windows 11 to round the corners of the borderless startup window, like its other
/// windows (the drop shadow comes with borderless windows already).
fn round_corners(cc: &eframe::CreationContext<'_>) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
        if let Ok(RawWindowHandle::Win32(h)) = cc.window_handle().map(|h| h.as_raw()) {
            let hwnd = windows::Win32::Foundation::HWND(h.hwnd.get() as *mut _);
            // Fails harmlessly before Windows 11.
            let _ = unsafe { DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&DWMWCP_ROUND as *const windows::Win32::Graphics::Dwm::DWM_WINDOW_CORNER_PREFERENCE).cast(), std::mem::size_of_val(&DWMWCP_ROUND) as u32) };
        }
    }
    #[cfg(not(windows))]
    let _ = cc;
}

impl HalosApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        theme::install_fonts(&cc.egui_ctx);
        // A blank project sits behind the New Project dialog until one is made or opened.
        let mut ed = Editor::new(Project::new("Untitled Project"));
        ed.brushes = halos_core::BrushLibrary::load_default();
        ed.project.view.draw.recall_colors(&ed.brushes.recent);
        ed.audio_page.engine.shelf = halos_core::SoundShelf::load_default();
        ed.gpu = cc.wgpu_render_state.as_ref().map(crate::compositor::Compositor::new);
        let mut new_dialog = crate::new_project::NewProjectDialog::default();
        // `halos.exe some.hls` (e.g. double-clicking a project file) opens it directly;
        // otherwise Halos starts by asking for the new project's details.
        let startup_window = match project_arg() {
            Some(path) => {
                ed.open_path(path);
                false
            }
            None => {
                new_dialog.open(false);
                round_corners(cc);
                true
            }
        };
        let autosave = crate::autosave::Autosave::new();
        let recovered = startup_window.then(|| autosave.find()).flatten();
        new_dialog.recover = recovered.as_ref().map(|r| r.project.name.clone());
        HalosApp {
            autosave,
            recovered,
            closing: Closing::No,
            ed,
            dock: default_layout(),
            workspace: Workspace::VideoEdit,
            keymap: Keymap::load(),
            shortcuts_window: ShortcutsWindow::default(),
            connect_window: Default::default(),
            encore_window: Default::default(),
            window_fullscreen: false,
            new_dialog,
            startup_window,
            agents: crate::agent::Agents::start(&cc.egui_ctx),
            audio: None,
            audio_failed: false,
            audio_last: 0.0,
            synced: None,
            animated: None,
        }
    }

    /// Keeps the workspace and the open sequence matched: Video Edit works on the edit
    /// sequence and Animation on the animation's own sequence (made when first opened), so
    /// an animation runs on its own whatever the video timeline holds. When the workspace
    /// changes, its sequence opens; when the sequence changes under it (an AI tool, a
    /// project opened), the workspace follows.
    fn sync_sequence(&mut self) {
        let cur = self.ed.seq().id;
        match self.synced {
            Some((w, id)) if w == self.workspace && id == cur => return,
            Some((w, _)) if w == self.workspace => {
                match self.ed.seq().kind {
                    SeqKind::Animation | SeqKind::Character => self.workspace = Workspace::Animate,
                    SeqKind::Image => self.workspace = Workspace::Image,
                    SeqKind::Edit if self.workspace.is_canvas() => self.workspace = Workspace::VideoEdit,
                    SeqKind::Edit => {}
                }
            }
            _ => match self.workspace {
                Workspace::Animate => {
                    let last = self.animated.and_then(|id| self.ed.project.sequences.iter().position(|s| s.id == id));
                    let i = last.unwrap_or_else(|| self.ed.project.ensure_animation());
                    self.ed.switch_to(i);
                }
                Workspace::Image => {
                    let i = self.ed.project.ensure_image();
                    self.ed.switch_to(i);
                }
                Workspace::VideoEdit => {
                    let i = self.ed.project.ensure_edit();
                    self.ed.switch_to(i);
                }
                // The other workspaces use whichever sequence is open.
                _ => {}
            },
        }
        self.synced = Some((self.workspace, self.ed.seq().id));
        if self.workspace == Workspace::Animate {
            self.animated = Some(self.ed.seq().id);
        }
    }

    /// Shows the New Project dialog (when open) and acts on what was chosen.
    fn new_project_dialog(&mut self, ctx: &egui::Context) {
        let choice = self.new_dialog.show(ctx);
        self.take_dialog_choice(choice);
    }

    /// Makes or opens the project picked in the New Project dialog.
    fn take_dialog_choice(&mut self, choice: Option<crate::new_project::Choice>) {
        use crate::new_project::Choice;
        match choice {
            Some(Choice::Create(p)) => {
                self.ed.new_project(p);
                self.workspace = Workspace::for_kind(self.ed.project.kind);
            }
            Some(Choice::Recover) => {
                let Some(r) = self.recovered.take() else { return };
                self.ed.recover(r.project.clone(), r.path.clone());
                self.workspace = Workspace::for_kind(self.ed.project.kind);
                self.new_dialog.recover = None;
                // Kept safe under this run's own name before the old copy goes.
                self.autosave.write_now(&self.ed.project, self.ed.project_path.as_ref());
                r.forget();
            }
            Some(Choice::OpenExisting) => {
                self.ed.open_project();
                // File picker cancelled (or the file wouldn't open): back to the dialog.
                if !self.ed.just_opened {
                    self.new_dialog.reopen();
                }
            }
            None => {}
        }
    }

    /// Turns the small startup window into the editor's: title bar back, resizable, and
    /// filling the screen (1440×860, centered where the dialog was, when un-maximized).
    fn become_editor_window(&mut self, ctx: &egui::Context) {
        use egui::ViewportCommand as V;
        self.startup_window = false;
        let size = egui::vec2(1440.0, 860.0);
        let center = ctx.input(|i| i.viewport().outer_rect).map(|r| r.center());
        ctx.send_viewport_cmd(V::Decorations(true));
        ctx.send_viewport_cmd(V::Resizable(true));
        ctx.send_viewport_cmd(V::MinInnerSize(egui::vec2(960.0, 600.0)));
        ctx.send_viewport_cmd(V::InnerSize(size));
        if let Some(c) = center {
            ctx.send_viewport_cmd(V::OuterPosition(c - size / 2.0 - egui::vec2(0.0, 16.0)));
        }
        ctx.send_viewport_cmd(V::Maximized(true));
    }

    /// Asks before closing with unsaved changes.
    fn close_prompt(&mut self, ctx: &egui::Context) {
        use egui::ViewportCommand as V;
        let unsaved = self.ed.dirty || self.ed.saving.is_some();
        if ctx.input(|i| i.viewport().close_requested()) && self.closing != Closing::Yes {
            if unsaved {
                ctx.send_viewport_cmd(V::CancelClose);
                if self.closing == Closing::No {
                    self.closing = Closing::Ask;
                }
            } else {
                self.autosave.clear();
            }
        }
        if self.closing == Closing::AfterSave && self.ed.saving.is_none() {
            // A save that failed (or was cancelled) keeps Halos open.
            self.closing = if self.ed.dirty { Closing::No } else { Closing::Yes };
            if self.closing == Closing::Yes {
                self.autosave.clear();
                ctx.send_viewport_cmd(V::Close);
            }
        }
        if self.closing != Closing::Ask {
            return;
        }
        let modal = egui::Modal::new(egui::Id::unique("close_prompt")).frame(egui::Frame::new().fill(theme::PANEL).stroke(egui::Stroke::new(1.0, theme::BORDER)).corner_radius(10).inner_margin(20)).show(ctx, |ui| {
            ui.set_width(320.0);
            ui.label(RichText::new(format!("Save \"{}\"?", self.ed.project.name)).size(16.0).strong());
            ui.add_space(4.0);
            ui.label(RichText::new("Your latest changes aren't saved.").color(theme::TEXT_DIM));
            ui.add_space(14.0);
            let mut pick = None;
            ui.horizontal(|ui| {
                if ui.button("Don't Save").clicked() {
                    pick = Some(Closing::Yes);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::new(RichText::new("Save").strong().color(egui::Color32::WHITE)).fill(theme::ACCENT).min_size(egui::vec2(80.0, 28.0))).clicked() {
                        pick = Some(Closing::AfterSave);
                    }
                    if ui.add(egui::Button::new("Cancel").min_size(egui::vec2(70.0, 28.0))).clicked() {
                        pick = Some(Closing::No);
                    }
                });
            });
            pick
        });
        let pick = modal.inner.or(modal.should_close().then_some(Closing::No));
        match pick {
            Some(Closing::Yes) => {
                self.closing = Closing::Yes;
                self.autosave.clear();
                ctx.send_viewport_cmd(V::Close);
            }
            Some(Closing::AfterSave) => {
                self.closing = Closing::AfterSave;
                if self.ed.saving.is_none() {
                    self.ed.save_project(ctx, false);
                }
                ctx.request_repaint();
            }
            Some(p) => self.closing = p,
            None => {}
        }
    }

    /// Puts the window in or out of fullscreen when the preview's fullscreen mode changes.
    fn sync_fullscreen(&mut self, ctx: &egui::Context) {
        if self.ed.fullscreen != self.window_fullscreen {
            self.window_fullscreen = self.ed.fullscreen;
            if self.ed.fullscreen {
                // Controls start visible, then hide after 2 s of no input.
                panels::monitor::show_fullscreen_controls(ctx);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.ed.fullscreen));
        }
    }

    /// Moves the playhead by real elapsed time and schedules the next repaint for the
    /// next frame boundary of the sequence, so playback redraws at the sequence frame
    /// rate (e.g. 30 fps) instead of the monitor refresh rate.
    ///
    /// With audio clips to hear, the sound card is the clock (so picture and sound stay
    /// together); otherwise the system clock is.
    fn advance_playback(&mut self, ctx: &egui::Context) {
        let ed = &mut self.ed;
        let stop_sound = |audio: &mut Option<halos_audio::output::Player>| {
            if let Some(a) = audio.as_mut().filter(|a| a.is_playing()) {
                a.pause();
            }
        };
        if !ed.playing {
            ed.play_tick = None;
            stop_sound(&mut self.audio);
            return;
        }
        let fps = ed.seq().rate.as_f64();
        let mode = ed.seq().drawing.play;
        let animating = self.workspace == Workspace::Animate;
        if ed.play_tick.is_none() && !self.audio.as_ref().is_some_and(|a| a.is_playing()) {
            // Starting: forward, and from the first frame again after it played to the end once.
            ed.play_back = false;
            let end = ed.seq().duration() as f64;
            if animating && mode == halos_core::PlayMode::Once && ed.playhead >= end - 1.0 {
                ed.playhead = 0.0;
            }
        }
        // Sound only runs forward, so with it Ping-Pong loops.
        let back_and_forth = animating && mode == halos_core::PlayMode::PingPong;
        let parts = halos_audio::audio_parts(ed.seq(), &ed.project.media, 0, ed.seq().duration());
        if !parts.is_empty() && self.audio.is_none() && !self.audio_failed {
            match halos_audio::output::Player::new() {
                Ok(p) => self.audio = Some(p),
                Err(e) => {
                    self.audio_failed = true;
                    ed.status = format!("No sound: {e}");
                }
            }
        }
        match self.audio.as_mut().filter(|_| !parts.is_empty()) {
            Some(a) => {
                if !a.is_playing() {
                    a.play(ed.playhead / fps, parts);
                } else {
                    a.set_parts(&parts);
                    if (ed.playhead - self.audio_last).abs() > 0.5 {
                        a.seek(ed.playhead / fps);
                    }
                }
                ed.playhead = a.time() * fps;
                self.audio_last = ed.playhead;
                ed.play_tick = None;
            }
            None => {
                stop_sound(&mut self.audio);
                let now = std::time::Instant::now();
                if let Some(prev) = ed.play_tick {
                    let step = now.duration_since(prev).as_secs_f64() * fps;
                    ed.playhead += if back_and_forth && ed.play_back { -step } else { step };
                }
                ed.play_tick = Some(now);
            }
        }
        let end = ed.seq().duration() as f64;
        if animating && end > 0.0 {
            let turn_back = back_and_forth && ed.play_tick.is_some() && end > 1.0;
            if turn_back && (ed.play_back && ed.playhead <= 0.0 || !ed.play_back && ed.playhead >= end) {
                // The first and last frames show once at each turn.
                ed.playhead = if ed.play_back { 1.0 } else { end - 1.001 };
                ed.play_back = !ed.play_back;
            } else if mode != halos_core::PlayMode::Once && ed.playhead >= end {
                ed.playhead %= end;
            }
        }
        if ed.playhead >= end {
            // An animation that plays once rests on its last frame.
            ed.playhead = if animating { (end - 1.0).max(0.0) } else { end };
            ed.playing = false;
            ed.play_tick = None;
            stop_sound(&mut self.audio);
            return;
        }
        let to_next_frame = if back_and_forth && ed.play_back { ed.playhead - ed.playhead.floor() } else { ed.playhead.floor() + 1.0 - ed.playhead } / fps;
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(to_next_frame.max(0.001)));
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        // Don't steal keys while typing in a text field.
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let here = if self.workspace.is_canvas() { Place::Animation } else { Place::Video };
        for action in self.keymap.pressed(ctx, here) {
            self.run(action, ctx);
        }
    }

    /// Performs an action, whether it came from a shortcut or a menu.
    fn run(&mut self, action: Action, ctx: &egui::Context) {
        use crate::timeline::Tool;
        if self.workspace.is_canvas() && panels::animation::run(ctx, &mut self.ed, action) {
            ctx.request_repaint();
            return;
        }
        if self.workspace == Workspace::AudioEdit && panels::audio::run(&mut self.ed, action) {
            ctx.request_repaint();
            return;
        }
        let ed = &mut self.ed;
        let tl = &mut ed.timeline;
        match action {
            Action::NewProject => self.new_dialog.open(true),
            Action::OpenProject => ed.open_project(),
            Action::SaveProject => ed.save_project(ctx, false),
            Action::SaveProjectAs => ed.save_project(ctx, true),
            // The Export page: format, size, quality, sound, range and file.
            Action::ExportVideo => self.workspace = Workspace::Export,
            Action::ImportMedia => panels::media::import_dialog(ed),
            Action::Undo => ed.undo(),
            Action::Redo => ed.redo(),
            Action::CutAtPlayhead => ed.split_at_playhead(),
            Action::CopyClips => {
                ed.copy_clips(ctx);
            }
            Action::CutClips => ed.cut_clips(ctx),
            Action::PasteClips => ed.paste_clips(),
            Action::PasteLook => ed.paste_look(),
            Action::DuplicateClips => ed.duplicate_clips(),
            Action::FreezeFrame => ed.freeze_frame(),
            Action::AddTransition => ed.add_transition("cross_dissolve"),
            Action::AddAdjustment => ed.add_adjustment(),
            Action::Delete => ed.delete_selected(false),
            Action::RippleDelete => ed.delete_selected(true),
            Action::SelectAll => ed.select_all(),
            Action::Deselect => {
                // Esc first finishes a mask being drawn with the pen.
                if ed.pen.is_some() {
                    crate::panels::canvas::finish_pen(ed);
                } else if ed.roto.cancel() {
                    ed.status = "Outline canceled".into();
                } else if ed.picked_mask().is_some() {
                    // Then back from the mask to its clip.
                    ed.selected_mask = None;
                } else if ed.picked_transition().is_some() {
                    ed.selected_transition = None;
                } else if !ed.selection.is_empty() {
                    ed.selection.clear();
                    ed.status = "Selection cleared".into();
                }
            }
            Action::PlayPause => ed.playing = !ed.playing,
            Action::StepBack => ed.playhead = (ed.playhead.floor() - 1.0).max(0.0),
            Action::StepForward => ed.playhead = ed.playhead.floor() + 1.0,
            Action::StepBack10 => ed.playhead = (ed.playhead.floor() - 10.0).max(0.0),
            Action::StepForward10 => ed.playhead = ed.playhead.floor() + 10.0,
            Action::GoToStart => ed.playhead = 0.0,
            Action::GoToEnd => ed.playhead = ed.seq().duration() as f64,
            Action::SelectionTool => {
                tl.tool = Tool::Select;
                ed.set_canvas_tool(CanvasTool::Select);
            }
            Action::PenTool => ed.set_canvas_tool(CanvasTool::Pen),
            Action::ShapeTool => ed.set_canvas_tool(CanvasTool::Shape),
            Action::TextTool => ed.set_canvas_tool(CanvasTool::Text),
            Action::RotoTool => ed.set_canvas_tool(CanvasTool::Roto),
            Action::RazorTool => tl.tool = Tool::Razor,
            Action::ToggleSnapping => {
                tl.snapping = !tl.snapping;
                ed.status = if tl.snapping { "Snapping on".into() } else { "Snapping off".into() };
            }
            Action::ZoomIn => tl.px_per_frame = (tl.px_per_frame * 1.25).min(40.0),
            Action::ZoomOut => tl.px_per_frame = (tl.px_per_frame / 1.25).max(0.02),
            Action::ZoomToFit => tl.fit_request = true,
            Action::ShowShortcuts => self.shortcuts_window.open = true,
            // The Animation workspace's own (see `panels::animation::run`).
            a if a.place() == Place::Animation => {}
            _ => {}
        }
        ctx.request_repaint();
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("top_bar")
            .exact_size(40.0)
            .frame(egui::Frame::new().fill(theme::BG_DEEP).inner_margin(egui::Margin::symmetric(10, 6)))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    theme::logo(ui, 22.0);
                    ui.label(RichText::new("Forge").size(15.0).strong());
                    ui.add_space(16.0);
                    // Menus are plain text: no button box, only a faint highlight on hover.
                    ui.scope(|ui| {
                        let w = &mut ui.visuals_mut().widgets;
                        w.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
                        w.inactive.bg_fill = egui::Color32::TRANSPARENT;
                        w.inactive.bg_stroke = egui::Stroke::NONE;
                        w.hovered.bg_stroke = egui::Stroke::NONE;
                        w.active.bg_stroke = egui::Stroke::NONE;
                        w.open.bg_stroke = egui::Stroke::NONE;
                        ui.spacing_mut().item_spacing.x = 2.0;
                        self.menus(ui);
                    });
                    // Workspace switcher on the right edge. Right-to-left layout places the
                    // last item first, so walk the list backwards to keep the usual order.
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        for (ws, icon, name) in Workspace::ALL.into_iter().rev() {
                            if workspace_button(ui, ws, icon, name, self.workspace == ws).clicked() {
                                self.workspace = ws;
                            }
                        }
                    });
                });
            });
    }

    fn menus(&mut self, ui: &mut egui::Ui) {
        // Menu clicks are collected and run afterwards, through the same path as shortcuts.
        let mut fire: Vec<Action> = Vec::new();
        let km = &self.keymap;
        let ed = &self.ed;
        let item = |ui: &mut egui::Ui, fire: &mut Vec<Action>, a: Action, enabled: bool| {
            if ui.add_enabled(enabled, egui::Button::new(a.label()).shortcut_text(km.text(a))).clicked() {
                fire.push(a);
                ui.close();
            }
        };
        let mut reset_layout = false;
        let mut subs = None;
        let mut frame_size = None;
        ui.menu_button("File", |ui| {
            item(ui, &mut fire, Action::NewProject, true);
            item(ui, &mut fire, Action::OpenProject, true);
            item(ui, &mut fire, Action::SaveProject, true);
            item(ui, &mut fire, Action::SaveProjectAs, true);
            ui.separator();
            item(ui, &mut fire, Action::ImportMedia, true);
            item(ui, &mut fire, Action::ExportVideo, ed.export.is_none());
            ui.separator();
            if ui.button("Import Subtitles…").on_hover_text("Puts an .srt or .vtt file on its own track").clicked() {
                subs = Some(true);
                ui.close();
            }
            if ui.button("Export Subtitles…").on_hover_text("Saves the titles as an .srt file").clicked() {
                subs = Some(false);
                ui.close();
            }
            ui.separator();
            if ui.button("Exit").clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
        ui.menu_button("Edit", |ui| {
            item(ui, &mut fire, Action::Undo, ed.history.can_undo());
            item(ui, &mut fire, Action::Redo, ed.history.can_redo());
            ui.separator();
            let has_sel = !ed.selection.is_empty();
            let copied = !ed.clipboard.is_empty();
            item(ui, &mut fire, Action::CutClips, has_sel);
            item(ui, &mut fire, Action::CopyClips, has_sel);
            item(ui, &mut fire, Action::PasteClips, copied);
            item(ui, &mut fire, Action::PasteLook, copied && has_sel);
            item(ui, &mut fire, Action::DuplicateClips, has_sel);
            ui.separator();
            item(ui, &mut fire, Action::CutAtPlayhead, true);
            item(ui, &mut fire, Action::FreezeFrame, true);
            item(ui, &mut fire, Action::AddTransition, true);
            item(ui, &mut fire, Action::AddAdjustment, true);
            ui.separator();
            item(ui, &mut fire, Action::Delete, has_sel || ed.picked_transition().is_some());
            item(ui, &mut fire, Action::RippleDelete, has_sel);
            ui.separator();
            item(ui, &mut fire, Action::SelectAll, true);
            item(ui, &mut fire, Action::Deselect, has_sel);
        });
        ui.menu_button("View", |ui| {
            if ui.button("Reset Panel Layout").clicked() {
                reset_layout = true;
                ui.close();
            }
            let floating = self.dock.iter_all_tabs().any(|(p, _)| !p.surface.is_main());
            if ui.add_enabled(floating, egui::Button::new("Put Back Floating Panels")).on_hover_text("Move ejected panels back into the main window").clicked() {
                put_back_all(&mut self.dock);
                ui.close();
            }
            ui.separator();
            item(ui, &mut fire, Action::ZoomIn, true);
            item(ui, &mut fire, Action::ZoomOut, true);
            item(ui, &mut fire, Action::ZoomToFit, true);
        });
        ui.menu_button("Project", |ui| {
            ui.label(RichText::new("Frame size").size(11.0).color(theme::TEXT_DIM));
            let now = (ed.seq().width, ed.seq().height);
            for (name, w, h) in crate::editing::FRAME_SIZES {
                if ui.selectable_label(now == (w, h), format!("{name}   {w}×{h}")).clicked() {
                    frame_size = Some((w, h));
                    ui.close();
                }
            }
        });
        ui.menu_button("Tools", |ui| {
            item(ui, &mut fire, Action::SelectionTool, true);
            item(ui, &mut fire, Action::RazorTool, true);
            item(ui, &mut fire, Action::ToggleSnapping, true);
        });
        if ui.button("Encore").on_hover_text("The AI models in Halos").clicked() {
            self.encore_window.open();
        }
        if ui.button("MCP").on_hover_text("Let Claude, Codex, Cursor and others edit in Halos").clicked() {
            self.connect_window.open();
        }
        ui.menu_button("Help", |ui| {
            if ui.add(egui::Button::new(format!("{}  Keyboard Shortcuts…", icon::KEYBOARD)).shortcut_text(km.text(Action::ShowShortcuts))).clicked() {
                fire.push(Action::ShowShortcuts);
                ui.close();
            }
            ui.separator();
            ui.label(RichText::new("Halos Forge 0.1").color(theme::TEXT_DIM));
        });

        if reset_layout {
            self.dock = default_layout();
        }
        match subs {
            Some(true) => self.ed.import_subtitles(),
            Some(false) => self.ed.export_subtitles(),
            None => {}
        }
        if let Some((w, h)) = frame_size {
            self.ed.set_frame_size(w, h);
        }
        let ctx = ui.ctx().clone();
        for a in fire {
            self.run(a, &ctx);
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("status_bar")
            .exact_size(22.0)
            .frame(egui::Frame::new().fill(theme::BG_DEEP).inner_margin(egui::Margin::symmetric(10, 3)))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(RichText::new(&self.ed.status).size(11.5).color(theme::TEXT_DIM));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let seq = self.ed.seq();
                        let dirty = if self.ed.dirty { " • unsaved" } else { "" };
                        ui.label(
                            RichText::new(format!(
                                "UI {:.1} ms   {}{dirty}   {}×{}  {:.2} fps  {} kHz",
                                self.ed.frame_ms,
                                self.ed.project.name,
                                seq.width,
                                seq.height,
                                seq.rate.as_f64(),
                                seq.sample_rate / 1000
                            ))
                            .size(11.5)
                            .color(theme::TEXT_DIM),
                        );
                    });
                });
            });
    }
}

fn default_layout() -> DockState<Tab> {
    let mut dock = DockState::new(vec![Tab::Monitor]);
    let tree = dock.main_surface_mut();
    let [top, _timeline] = tree.split_below(NodeIndex::root(), 0.58, vec![Tab::Timeline]);
    let [top, _media] = tree.split_left(top, 0.31, vec![Tab::Media, Tab::EffectsBrowser, Tab::Transitions]);
    tree.split_right(top, 0.70, vec![Tab::Inspector, Tab::Properties, Tab::ClipEffects, Tab::Graph]);
    dock
}

struct Viewer<'a> {
    ed: &'a mut Editor,
    /// Height of the dock's tab bars and the tab bodies' inner margin, to place the
    /// Tray (picture tools) on the Timeline tab's bar.
    tab_bar_h: f32,
    body_margin: egui::Margin,
    /// Floating panels whose "Put Back" was clicked this frame.
    put_back: Vec<Tab>,
}

/// Panels that start out together in one tab group (see `default_layout`).
const TAB_GROUPS: [&[Tab]; 4] = [
    &[Tab::Media, Tab::EffectsBrowser, Tab::Transitions],
    &[Tab::Monitor],
    &[Tab::Inspector, Tab::Properties, Tab::ClipEffects, Tab::Graph],
    &[Tab::Timeline],
];

/// Moves a floating (ejected) panel back into the main window: next to the panels it
/// started out with, or where it was in the default layout if they are gone too.
fn put_back(dock: &mut DockState<Tab>, tab: Tab) {
    let Some(path) = dock.find_tab(&tab) else { return };
    if path.surface.is_main() {
        return;
    }
    dock.remove_tab(path);
    let group = TAB_GROUPS.iter().find(|g| g.contains(&tab)).copied().unwrap_or(&[]);
    let tree = dock.main_surface_mut();
    if let Some((node, _)) = group.iter().find_map(|t| tree.find_tab(t)) {
        tree.set_focused_node(node);
        tree.push_to_focused_leaf(tab);
        return;
    }
    match tab {
        Tab::Timeline => {
            tree.split_below(NodeIndex::root(), 0.58, vec![tab]);
        }
        Tab::Inspector | Tab::Properties | Tab::ClipEffects | Tab::Graph => {
            tree.split_right(NodeIndex::root(), 0.78, vec![tab]);
        }
        Tab::Media | Tab::EffectsBrowser | Tab::Transitions => {
            tree.split_left(NodeIndex::root(), 0.25, vec![tab]);
        }
        Tab::Monitor => tree.push_to_first_leaf(tab),
    }
}

/// Brings a panel to the front, adding it to its usual group if it was closed.
pub(crate) fn show_tab(dock: &mut DockState<Tab>, tab: Tab) {
    if dock.find_tab(&tab).is_none() {
        let group = TAB_GROUPS.iter().find(|g| g.contains(&tab)).copied().unwrap_or(&[]);
        let tree = dock.main_surface_mut();
        match group.iter().find_map(|t| tree.find_tab(t)) {
            Some((node, _)) => {
                tree.set_focused_node(node);
                tree.push_to_focused_leaf(tab);
            }
            None => {
                tree.split_right(NodeIndex::root(), 0.78, vec![tab]);
            }
        }
    }
    if let Some(path) = dock.find_tab(&tab) {
        let _ = dock.set_active_tab(path);
    }
}

/// Puts every floating panel back into the main window.
fn put_back_all(dock: &mut DockState<Tab>) {
    let floating: Vec<Tab> = dock.iter_all_tabs().filter(|(p, _)| !p.surface.is_main()).map(|(_, t)| *t).collect();
    for tab in floating {
        put_back(dock, tab);
    }
}

impl egui_dock::TabViewer for Viewer<'_> {
    type Tab = Tab;

    fn id(&mut self, tab: &mut Tab) -> egui::Id {
        egui::Id::unique(("dock_tab", *tab))
    }

    fn title(&mut self, tab: &mut Tab) -> egui::WidgetText {
        match tab {
            Tab::Media => "Media".into(),
            Tab::EffectsBrowser => "Effects".into(),
            Tab::Transitions => "Transitions".into(),
            Tab::Monitor => "Sequence".into(),
            Tab::Inspector => "Inspector".into(),
            Tab::Properties => "Properties".into(),
            Tab::ClipEffects => "Effects ".into(),
            Tab::Graph => "Graph".into(),
            Tab::Timeline => "Timeline".into(),
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Tab) {
        match tab {
            Tab::Media => panels::media::ui(ui, self.ed),
            Tab::EffectsBrowser => panels::browser::effects(ui, self.ed),
            Tab::Transitions => panels::browser::transitions(ui, self.ed),
            Tab::Monitor => panels::monitor::ui(ui, self.ed),
            Tab::Inspector => panels::inspector::ui(ui, self.ed),
            Tab::Properties => panels::inspector::properties(ui, self.ed),
            Tab::ClipEffects => panels::inspector::clip_effects(ui, self.ed),
            Tab::Graph => panels::graph::ui(ui, self.ed),
            Tab::Timeline => {
                // The Tray (picture tools) sits in the middle of this tab's bar (the row with
                // its "Timeline" tab), above the timeline itself.
                let body = ui.max_rect();
                let m = self.body_margin;
                let bar = egui::Rect::from_min_max(
                    egui::pos2(body.left() - m.left as f32, body.top() - m.top as f32 - self.tab_bar_h),
                    egui::pos2(body.right() + m.right as f32, body.top() - m.top as f32),
                );
                let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(bar).layout(egui::Layout::left_to_right(egui::Align::Center)));
                bar_ui.set_clip_rect(bar);
                crate::panels::canvas::tray(&mut bar_ui, self.ed, bar);
                crate::timeline::ui(ui, self.ed)
            }
        }
    }

    fn is_closeable(&self, _tab: &Tab) -> bool {
        false
    }

    /// Right-click on a tab: floating panels get "Put Back in Main Window".
    fn context_menu(&mut self, ui: &mut egui::Ui, tab: &mut Tab, path: egui_dock::NodePath) {
        if !path.surface.is_main() && ui.button(format!("{}  Put Back in Main Window", egui_phosphor::regular::ARROW_SQUARE_IN)).clicked() {
            self.put_back.push(*tab);
            ui.close();
        }
    }

    fn scroll_bars(&self, tab: &Tab) -> [bool; 2] {
        match tab {
            Tab::Monitor | Tab::Timeline => [false, false],
            _ => [false, true],
        }
    }
}

impl eframe::App for HalosApp {
    fn on_exit(&mut self) {
        let _ = self.ed.brushes.save_recent();
    }

    /// Runs before every frame and also while the window is hidden or minimized, so AI
    /// agents are answered even when Halos isn't on screen.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(a) = &mut self.agents {
            a.serve(ctx, &mut self.ed);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Some(cpu) = frame.info().cpu_usage {
            // Smoothed so the number is readable.
            self.ed.frame_ms = self.ed.frame_ms * 0.9 + cpu * 1000.0 * 0.1;
        }
        // Esc leaves fullscreen preview (and does nothing else that press).
        if self.ed.fullscreen && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.ed.fullscreen = false;
        }
        if !self.new_dialog.is_open() {
            self.shortcuts(&ctx);
        }
        // A project file was opened: switch to the workspace its kind opens in.
        if self.ed.just_opened {
            self.ed.just_opened = false;
            self.workspace = Workspace::for_kind(self.ed.project.kind);
        }
        // A page sent something to another workspace (the Compressor's Send buttons).
        if let Some(w) = self.ed.go_to.take() {
            self.workspace = w;
        }
        // Tool calls from AI agents were run in `logic` (before this).
        self.ed.picture_rect = None;
        if let Some(a) = &mut self.agents {
            // An agent made or opened a project: it's what the user works on now.
            if a.last_tool.take().is_some_and(|t| t == "new_project" || t == "open_project") {
                self.new_dialog.close();
                self.workspace = Workspace::for_kind(self.ed.project.kind);
            }
            self.ed.clean_picture = a.snapping();
        }
        self.sync_sequence();
        // Finished thumbnails, and real durations/sizes read from newly imported files.
        self.ed.thumbs.begin_frame(&ctx, &mut self.ed.project);
        self.ed.waves.begin_frame(&ctx);
        crate::panels::cast::poll(&ctx, &mut self.ed);
        self.ed.backdrops.begin_frame(&ctx);
        self.ed.frames.begin_frame(&ctx);
        // Video export: start one that was asked for, then render its next frame.
        if let Some(r) = self.ed.export_request.take() {
            crate::export::begin(&mut self.ed, frame, r.path, r.settings, r.range, r.reply);
        }
        crate::export::step(&ctx, frame, &mut self.ed);

        self.ed.poll_save(&ctx);
        self.ed.poll_light_map(&ctx);
        crate::panels::roto::poll(&mut self.ed, &ctx);
        self.autosave.tick(&ctx, self.ed.dirty || self.ed.saving.is_some(), &self.ed.project, self.ed.project_path.as_ref());
        self.close_prompt(&ctx);
        self.advance_playback(&ctx);
        if !ctx.input(|i| i.pointer.any_down()) {
            self.ed.history.break_merge();
        }

        if self.ed.fullscreen {
            // Only the preview, on black, covering the whole screen.
            egui::CentralPanel::default().frame(egui::Frame::new().fill(egui::Color32::BLACK)).show(ui, |ui| {
                panels::monitor::ui(ui, &mut self.ed);
            });
            self.sync_fullscreen(&ctx);
            self.ed.thumbs.end_frame();
            if let Some(a) = &mut self.agents {
                a.after_frame(&ctx, &self.ed);
            }
            return;
        }

        if self.new_dialog.is_startup() {
            // Halos just started: no project yet, so the window is only the New Project
            // dialog, sized to fit it.
            let (choice, height) = self.new_dialog.show_startup(ui);
            let size = egui::vec2(crate::new_project::STARTUP_SIZE[0], height.round());
            if (ctx.content_rect().size() - size).abs().max_elem() > 1.0 {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
            }
            self.take_dialog_choice(choice);
            self.ed.thumbs.end_frame();
            if let Some(a) = &mut self.agents {
                a.after_frame(&ctx, &self.ed);
            }
            return;
        }

        if self.startup_window {
            self.become_editor_window(&ctx);
        }
        self.top_bar(ui);
        self.status_bar(ui);
        self.shortcuts_window.show(&ctx, &mut self.keymap);
        self.connect_window.show(&ctx);
        self.encore_window.show(&ctx);
        self.new_project_dialog(&ctx);
        panels::brush_editor::show(&ctx, &mut self.ed);

        // The sound page's work goes on, and what an AI does there is noticed.
        if self.workspace != Workspace::AudioEdit {
            panels::audio_desk::tick(&ctx, &mut self.ed, false);
        }
        // These pages never show the edit's picture: free what drew it.
        if (matches!(self.workspace, Workspace::Animate | Workspace::Image | Workspace::Compressor) || self.workspace == Workspace::AudioEdit && !self.ed.audio_page.picture)
            && self.ed.export.is_none()
            && let Some(g) = &self.ed.gpu
        {
            g.borrow_mut().rest();
        }

        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG).inner_margin(4)).show(ui, |ui| {
            if self.workspace == Workspace::Export {
                panels::export_page::show(ui, &mut self.ed);
                return;
            }
            if self.workspace == Workspace::Compressor {
                panels::compressor::show(ui, &mut self.ed);
                return;
            }
            if self.workspace.is_canvas() {
                panels::animation::show(ui, &mut self.ed);
                return;
            }
            if self.workspace == Workspace::AudioEdit {
                panels::audio::show(ui, &mut self.ed);
                return;
            }
            if self.workspace != Workspace::VideoEdit {
                panels::placeholder_workspace(ui, self.workspace);
                return;
            }
            let mut style = Style::from_egui(ui.style());
            style.separator.width = 6.0;
            style.separator.color_idle = theme::BG;
            style.separator.color_hovered = theme::ACCENT_SOFT;
            style.separator.color_dragged = theme::ON;
            // Each panel is a rounded card with folder tabs: the open one has the card's color
            // and one outline runs around both; the line under the others stops at it.
            style.tab_bar.bg_fill = theme::TABS;
            style.tab_bar.hline_color = theme::BORDER;
            style.tab.hline_below_active_tab_name = false;
            style.tab.tab_body.bg_fill = theme::PANEL;
            style.tab.tab_body.stroke = egui::Stroke::new(1.0, theme::BORDER);
            let top = egui::CornerRadius { nw: 9, ne: 9, sw: 0, se: 0 };
            style.tab_bar.corner_radius = top;
            style.tab.tab_body.corner_radius = egui::CornerRadius { nw: 0, ne: 0, sw: 9, se: 9 };
            let t = &mut style.tab;
            for (tab, fill, outline, text) in [
                (&mut t.active, theme::PANEL, theme::BORDER, theme::TEXT),
                (&mut t.active_with_kb_focus, theme::PANEL, theme::BORDER, theme::TEXT),
                (&mut t.focused, theme::PANEL, theme::BORDER, egui::Color32::WHITE),
                (&mut t.focused_with_kb_focus, theme::PANEL, theme::BORDER, egui::Color32::WHITE),
                (&mut t.hovered, theme::PANEL, egui::Color32::TRANSPARENT, theme::TEXT),
                (&mut t.inactive, egui::Color32::TRANSPARENT, egui::Color32::TRANSPARENT, theme::TEXT_DIM),
                (&mut t.inactive_with_kb_focus, theme::PANEL, egui::Color32::TRANSPARENT, theme::TEXT),
            ] {
                (tab.bg_fill, tab.outline_color, tab.text_color, tab.corner_radius) = (fill, outline, text, top);
            }
            // Dragging a panel over another one highlights the half (or tab bar) it
            // would land in: easier to aim at than the small drop icons.
            style.overlay.overlay_type = egui_dock::OverlayType::HighlightedAreas;
            style.overlay.selection_color = theme::ON.gamma_multiply(0.25);
            let (tab_bar_h, body_margin) = (style.tab_bar.height, style.tab.tab_body.inner_margin);
            let mut viewer = Viewer { ed: &mut self.ed, tab_bar_h, body_margin, put_back: Vec::new() };
            DockArea::new(&mut self.dock)
                .style(style)
                .show_close_buttons(false)
                .show_leaf_close_all_buttons(false)
                .show_leaf_collapse_buttons(false)
                .show_inside(ui, &mut viewer);
            for tab in viewer.put_back {
                put_back(&mut self.dock, tab);
            }
            if std::mem::take(&mut self.ed.show_graph) {
                show_tab(&mut self.dock, Tab::Graph);
            }
        });

        self.sync_fullscreen(&ctx);
        self.ed.thumbs.end_frame();
        if let Some(a) = &mut self.agents {
            a.after_frame(&ctx, &self.ed);
        }

        // Windows has no grab/grabbing hand cursor: winit would fall back to the four-way
        // move cross. Instead: plain arrow when merely hovering something draggable, and
        // the hand while something is held (pressed on, or being dragged).
        // While a drag-and-drop is in progress egui switches a *Default* cursor to
        // Grabbing at the very end of the frame, so it must be set explicitly here.
        let holding = ctx.input(|i| i.pointer.primary_down());
        let dnd = egui::DragAndDrop::has_any_payload(&ctx);
        ctx.output_mut(|o| {
            o.cursor_icon = match o.cursor_icon {
                egui::CursorIcon::Grab if holding => egui::CursorIcon::PointingHand,
                egui::CursorIcon::Grab => egui::CursorIcon::Default,
                egui::CursorIcon::Grabbing => egui::CursorIcon::PointingHand,
                egui::CursorIcon::Default if dnd => egui::CursorIcon::PointingHand,
                other => other,
            };
        });
    }
}

/// Ease-out with a small overshoot: rises past 1 by about 10%, then settles back.
fn ease_out_bounce10(t: f32) -> f32 {
    const C1: f32 = 1.70158; // the classic "back" constant: ~10% overshoot
    const C3: f32 = C1 + 1.0;
    let u = t - 1.0;
    1.0 + C3 * u * u * u + C1 * u * u
}

/// A workspace switcher button: just the icon, or icon and name when it is the open one.
/// Switching animates: the highlight grows from the middle (taller and wider) and the
/// name slides out, with a slight bounce.
fn workspace_button(ui: &mut egui::Ui, ws: Workspace, icon: &str, name: &str, selected: bool) -> egui::Response {
    const H: f32 = 28.0;
    const ICON_W: f32 = 32.0;
    let t = ui.ctx().animate_bool_with_time_and_easing(egui::Id::unique(("workspace_anim", ws as u8)), selected, 0.38, ease_out_bounce10);
    let icon_font = egui::FontId::proportional(15.0);
    let name_galley = ui.painter().layout_no_wrap(name.to_owned(), egui::FontId::proportional(13.0), theme::ON_INK.gamma_multiply(t.clamp(0.0, 1.0)));
    let full_w = ICON_W + name_galley.size().x + 12.0;
    let w = ICON_W + (full_w - ICON_W) * t.max(0.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, H), egui::Sense::click());
    let resp = if selected { resp } else { resp.on_hover_text(name) };
    let p = ui.painter_at(rect.expand(4.0));
    if resp.hovered() && t < 0.5 {
        p.rect_filled(rect, egui::CornerRadius::same(6), ui.visuals().widgets.hovered.weak_bg_fill);
    }
    if t > 0.01 {
        // Highlight pill: grows vertically from the middle, overshooting a little.
        let pill = egui::Rect::from_center_size(rect.center(), egui::vec2(rect.width(), H * (0.55 + 0.45 * t)));
        let alpha = t.clamp(0.0, 1.0);
        p.rect_filled(pill, egui::CornerRadius::same(6), theme::ON.gamma_multiply(alpha));
    }
    let fg = if selected { theme::mix(theme::TEXT, theme::ON_INK, t.clamp(0.0, 1.0)) } else if resp.hovered() { theme::TEXT } else { theme::TEXT_DIM };
    p.text(egui::pos2(rect.left() + ICON_W / 2.0, rect.center().y), egui::Align2::CENTER_CENTER, icon, icon_font, fg);
    if t > 0.01 {
        // The name (faded in with the animation), revealed by the widening button.
        let pos = egui::pos2(rect.left() + ICON_W - 4.0, rect.center().y - name_galley.size().y / 2.0);
        ui.painter_at(rect).galley(pos, name_galley, theme::ON_INK);
    }
    resp
}

impl Workspace {
    /// Draws on a canvas (one picture, or an animation).
    fn is_canvas(self) -> bool {
        matches!(self, Workspace::Animate | Workspace::Image)
    }

    /// The workspace a project of this kind opens in.
    pub fn for_kind(kind: halos_core::ProjectKind) -> Workspace {
        use halos_core::ProjectKind as K;
        match kind {
            K::Video => Workspace::VideoEdit,
            K::Audio => Workspace::AudioEdit,
            K::Image => Workspace::Image,
            K::Animation | K::Drawing => Workspace::Animate,
            K::Converter => Workspace::Converter,
            K::Compressor => Workspace::Compressor,
        }
    }

    pub fn label(self) -> &'static str {
        Workspace::ALL.iter().find(|(w, _, _)| *w == self).map(|(_, _, n)| *n).unwrap_or("")
    }
}

/// A one-line text box for renaming in place. It takes the keyboard focus as soon as it
/// appears, with the whole name selected, so typing replaces the old name.
pub fn rename_field(ui: &mut egui::Ui, buf: &mut String, width: f32, font: Option<egui::FontId>) -> egui::Response {
    let mut te = egui::TextEdit::singleline(buf).desired_width(width);
    if let Some(f) = font {
        te = te.font(f);
    }
    let mut out = te.show(ui);
    let resp = out.response.response.clone();
    if !resp.has_focus() && !resp.lost_focus() {
        resp.request_focus();
        let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(buf.chars().count()));
        out.state.cursor.set_char_range(Some(all));
        out.state.store(ui.ctx(), resp.id);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;
    use halos_core::{Clip, ClipSource, MediaItem, MediaKind, Track, TrackKind};

    /// A project with one video clip and its sound, linked, on V1 and A1.
    fn linked() -> (Editor, Id, Id) {
        let mut p = Project::new("T");
        let m = MediaItem::new("v.mp4", "v.mp4", MediaKind::Video, "");
        let mid = m.id;
        p.media.push(m);
        let seq = &mut p.sequences[0];
        seq.tracks.push(Track::new(TrackKind::Audio, "A1"));
        let link = Some(Id::new());
        let mut v = Clip::new("v", ClipSource::Media(mid), 0, 100);
        v.link = link;
        let mut a = Clip::new("v", ClipSource::Media(mid), 0, 100);
        a.link = link;
        let (vid, aid) = (v.id, a.id);
        seq.tracks[0].clips.push(v);
        seq.tracks[3].clips.push(a);
        (Editor::new(p), vid, aid)
    }

    #[test]
    fn selecting_one_side_selects_both_unless_single() {
        let (mut ed, v, a) = linked();
        ed.select_only(a);
        assert_eq!(ed.selection, vec![a, v], "clicked clip first");
        assert_eq!(ed.single_selected(), Some(a), "a linked pair still shows in the Inspector");
        ed.select_single(v);
        assert_eq!(ed.selection, vec![v]);
        ed.toggle_selected(v);
        assert!(ed.selection.is_empty());
        ed.toggle_selected(v);
        assert_eq!(ed.selection.len(), 2);
    }

    /// What a panel writes on screen.
    fn words(ed: &mut Editor, panel: fn(&mut egui::Ui, &mut Editor)) -> String {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 2400.0));
        let mut text = String::new();
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| panel(ui, ed));
            out.textures_delta.clear();
            text = out.shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(format!("{}\n", t.galley.text())) } else { None }).collect();
        }
        text
    }

    #[test]
    fn a_video_linked_to_its_sound_has_its_controls() {
        use crate::panels::{browser, inspector};
        let (mut ed, v, a) = linked();
        // Clicked on the timeline, still linked: its settings, and effects go to the picture.
        ed.select_only(v);
        browser::add_effect(&mut ed, "gaussian_blur");
        assert_eq!(ed.seq().find_clip(v).unwrap().1.effects.len(), 1);
        assert!(ed.seq().find_clip(a).unwrap().1.effects.is_empty());
        let (look, fx) = (words(&mut ed, inspector::ui), words(&mut ed, inspector::clip_effects));
        assert!(look.contains("Transform") && !look.contains("clips selected"), "{look}");
        assert!(fx.contains("Gaussian Blur") && !fx.contains("clips selected"), "{fx}");
        // Clicking the sound shows the sound.
        ed.select_only(a);
        let look = words(&mut ed, inspector::ui);
        assert!(look.contains(egui_phosphor::regular::WAVEFORM) && !look.contains("Transform"), "{look}");
        // A third clip with them is a group again.
        let other = halos_core::Clip::new("t", halos_core::ClipSource::Color { rgba: [0, 0, 0, 255] }, 200, 10);
        let id = other.id;
        ed.project.sequences[0].tracks[0].clips.push(other);
        ed.toggle_selected(id);
        assert!(words(&mut ed, inspector::ui).contains("3 clips selected"));
        assert!(words(&mut ed, inspector::clip_effects).contains("3 clips selected"));
    }

    /// Ejects `tab` into a floating window, like the tab menu's "Eject".
    fn eject(dock: &mut DockState<Tab>, tab: Tab) {
        let path = dock.find_tab(&tab).unwrap();
        dock.remove_tab(path);
        dock.add_window(vec![tab]);
    }

    #[test]
    fn ejected_panels_can_be_put_back() {
        let mut dock = default_layout();
        eject(&mut dock, Tab::Properties);
        eject(&mut dock, Tab::Timeline);
        assert!(!dock.find_tab(&Tab::Timeline).unwrap().surface.is_main());
        // Next to the panels it started with.
        put_back(&mut dock, Tab::Properties);
        let props = dock.find_tab(&Tab::Properties).unwrap();
        assert!(props.surface.is_main());
        assert_eq!(props.node, dock.find_tab(&Tab::Inspector).unwrap().node);
        // Its group is gone (it was alone): a new strip along the bottom.
        put_back_all(&mut dock);
        assert!(dock.iter_all_tabs().all(|(p, _)| p.surface.is_main()));
        assert_eq!(dock.iter_all_tabs().count(), 9, "no panel lost or doubled");
    }

    #[test]
    fn cutting_a_linked_pair_cuts_both_once() {
        let (mut ed, v, _) = linked();
        ed.select_only(v);
        ed.playhead = 40.0;
        ed.split_at_playhead();
        let seq = ed.seq();
        assert_eq!(seq.tracks[0].clips.len(), 2, "video cut");
        assert_eq!(seq.tracks[3].clips.len(), 2, "sound cut");
        assert_eq!(seq.tracks[0].clips[1].link, seq.tracks[3].clips[1].link, "right halves stay linked");
    }
}

#[cfg(test)]
#[path = "app_pictures.rs"]
mod pictures;

#[cfg(test)]
#[path = "app_soak.rs"]
mod soak;
