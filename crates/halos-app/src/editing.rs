//! Editing commands shared by the menus, shortcuts and the timeline's right-click menu:
//! clipboard, speed, freeze frame, transitions, adjustment layers, subtitles, frame size.

use halos_core::{Edit, Frame, Id, SeqKind, TrackKind, Transition, ops, subtitles};

use crate::app::Editor;

/// Frame sizes offered in the Project menu: name, width, height.
pub const FRAME_SIZES: [(&str, u32, u32); 6] =
    [("16:9  Widescreen", 1920, 1080), ("9:16  Vertical", 1080, 1920), ("1:1  Square", 1080, 1080), ("4:5  Portrait", 1080, 1350), ("4:3  Classic", 1440, 1080), ("16:9  4K", 3840, 2160)];

fn count(n: usize) -> String {
    if n == 1 { "1 clip".into() } else { format!("{n} clips") }
}

impl Editor {
    /// Goes on with unsaved work found after a crash. It stays unsaved until saved.
    pub fn recover(&mut self, project: halos_core::Project, path: Option<std::path::PathBuf>) {
        self.new_project(project);
        self.project_path = path;
        self.dirty = true;
        self.just_opened = true;
        self.restore_media_view = true;
        self.status = "Recovered your unsaved work: save it to keep it".into();
    }

    fn is_edit(&self) -> bool {
        self.seq().kind == SeqKind::Edit
    }

    /// Copies the selected clips.
    pub fn copy_clips(&mut self, ctx: &egui::Context) -> bool {
        let c = ops::copy(self.seq(), &self.selection);
        if c.is_empty() {
            self.status = "Select clips to copy".into();
            return false;
        }
        self.status = format!("Copied {}", count(c.len()));
        // The system only reports Ctrl+V while its own clipboard holds something.
        ctx.copy_text(format!("Halos: {}", count(c.len())));
        self.clipboard = c;
        true
    }

    pub fn cut_clips(&mut self, ctx: &egui::Context) {
        if self.copy_clips(ctx) {
            self.selected_mask = None;
            self.delete_selected(false);
            self.status = format!("Cut {}", count(self.clipboard.len()));
        }
    }

    /// Pastes at the playhead and selects the new clips.
    pub fn paste_clips(&mut self) {
        if self.clipboard.is_empty() || !self.is_edit() {
            self.status = "Nothing to paste".into();
            return;
        }
        let made = ops::paste(self.seq(), &self.clipboard, self.playhead_frame());
        self.finish_new(made, "Pasted");
    }

    pub fn duplicate_clips(&mut self) {
        let made = ops::duplicate(self.seq(), &self.selection);
        self.finish_new(made, "Duplicated");
    }

    fn finish_new(&mut self, made: Result<(Edit, Vec<Id>), halos_core::EditError>, what: &str) {
        match made {
            Ok((edit, ids)) => {
                if self.edit(edit) {
                    self.status = format!("{what} {}", count(ids.len()));
                    self.selected_mask = None;
                    self.selection = ids;
                }
            }
            Err(_) => self.status = "Select clips first".into(),
        }
    }

    /// Gives the selected clips the copied clip's look (or sound settings).
    pub fn paste_look(&mut self) {
        let mut edits = Vec::new();
        // The first copied picture clip and the first copied sound clip.
        for kind in [TrackKind::Video, TrackKind::Audio] {
            if let Some(from) = self.clipboard.iter().find(|c| c.kind == kind) {
                edits.extend(ops::paste_look(self.seq(), from, &self.selection).ok());
            }
        }
        if edits.is_empty() {
            self.status = "Copy a clip, then select the clips to give its look".into();
        } else if self.edit(Edit::Batch(edits)) {
            self.status = "Pasted look".into();
        }
    }

    /// Freezes the selected clip (else the top one) at the playhead for 2 seconds.
    pub fn freeze_frame(&mut self) {
        let at = self.playhead_frame();
        let seq = self.seq();
        let here = |id: &Id| seq.find_clip(*id).is_some_and(|(t, c)| t.kind == TrackKind::Video && c.contains(at));
        let top = || seq.tracks_of(TrackKind::Video).filter(|t| !t.locked).filter_map(|t| t.clip_at(at)).last().map(|c| c.id);
        let Some(clip) = self.selection.iter().copied().find(here).or_else(top) else {
            self.status = "Put the playhead on a clip to freeze it".into();
            return;
        };
        match ops::freeze_frame(seq, clip, at, seq.rate.seconds_to_frames(2.0)) {
            Ok((edit, id)) => {
                if self.edit(edit) {
                    self.select_only(id);
                    self.status = "Froze the frame for 2 s: drag its edge to change that".into();
                }
            }
            Err(e) => self.status = format!("Can't freeze: {e}"),
        }
    }

    /// Changes the speed of a clip and what's linked to it; later clips move along.
    pub fn set_speed(&mut self, clip: Id, speed: f32, reverse: bool) {
        match ops::set_speed(self.seq(), clip, speed, reverse) {
            Ok(edit) => {
                if self.edit(edit) {
                    self.status = format!("Speed {speed:.0}%{}", if reverse { ", reversed" } else { "" });
                }
            }
            Err(e) => self.status = format!("Can't change speed: {e}"),
        }
    }

    /// Does this clip show a video (so that Smooth Slow-Mo can do something)?
    pub fn is_video(&self, c: &halos_core::Clip) -> bool {
        let of_video = matches!(c.source, halos_core::ClipSource::Media(m) if self.project.media(m).is_some_and(|m| m.kind == halos_core::MediaKind::Video));
        of_video && self.seq().find_clip(c.id).is_some_and(|(t, _)| t.kind == halos_core::TrackKind::Video)
    }

    /// Smooth slow motion for a clip: how, or off.
    pub fn set_smooth(&mut self, clip: Id, how: Option<halos_core::Smooth>) {
        let Some((_, c)) = self.seq().find_clip(clip) else { return };
        let mut c = c.clone();
        c.set_smooth(how);
        if self.edit(Edit::ReplaceClip { clip: c }) {
            self.status = if how.is_some() { "Smooth slow motion on".into() } else { "Smooth slow motion off".into() };
        }
    }

    pub fn set_enabled(&mut self, on: bool) {
        let edits: Vec<Edit> = self.selection.iter().filter_map(|id| self.seq().find_clip(*id)).map(|(_, c)| Edit::ReplaceClip { clip: halos_core::Clip { disabled: !on, ..c.clone() } }).collect();
        if self.edit(Edit::Batch(edits)) {
            self.status = if on { "Clip on".into() } else { "Clip off: it doesn't show or play".into() };
        }
    }

    /// Adds a 5-second adjustment layer at the playhead (or over the selection).
    pub fn add_adjustment(&mut self) {
        if !self.is_edit() {
            return;
        }
        let seq = self.seq();
        let picked: Vec<_> = self.selection.iter().filter_map(|id| seq.find_clip(*id)).filter(|(t, _)| t.kind == TrackKind::Video).map(|(_, c)| (c.start, c.end())).collect();
        let (start, end) = match (picked.iter().map(|p| p.0).min(), picked.iter().map(|p| p.1).max()) {
            (Some(a), Some(b)) => (a, b),
            _ => (self.playhead_frame(), self.playhead_frame() + seq.rate.seconds_to_frames(5.0)),
        };
        let (edit, id) = ops::adjustment_layer(seq, start, end - start);
        if self.edit(edit) {
            self.select_only(id);
            self.status = "Added an adjustment layer: its color and effects change everything below".into();
        }
    }

    /// Adds a transition at the cut nearest the playhead: of the selected clips if any,
    /// else of any clip.
    pub fn add_transition(&mut self, kind: &str) {
        let at = self.playhead_frame();
        let seq = self.seq();
        let any = self.selection.is_empty();
        let near = seq
            .tracks
            .iter()
            .rev()
            .filter(|t| !t.locked && (!any || t.kind == TrackKind::Video))
            .flat_map(|t| &t.clips)
            .filter(|c| any || self.is_selected(c.id))
            .flat_map(|c| [(c.id, true, (c.start - at).abs()), (c.id, false, (c.end() - at).abs())])
            .min_by_key(|x| x.2);
        match near {
            Some((clip, start, _)) => self.put_transition(clip, start, kind),
            None => self.status = "Add a clip first".into(),
        }
    }

    /// Puts a transition with default settings on one edge of a clip.
    pub fn put_transition(&mut self, clip: Id, at_start: bool, kind: &str) {
        let Some(spec) = halos_effects::catalog::transition(kind) else { return };
        let tr = Transition { kind: spec.id.into(), duration: transition_length(self.seq()), params: spec.defaults(), pace: Default::default() };
        self.change_transition(clip, at_start, Some(tr), None);
        self.status = format!("Added {}", spec.name);
        self.pick_transition(clip, at_start);
    }

    /// Picks a transition, for the Inspector and Delete, instead of any clips.
    pub fn pick_transition(&mut self, clip: Id, at_start: bool) {
        self.selection.clear();
        self.selected_mask = None;
        self.selected_transition = Some((clip, at_start));
    }

    /// The transition picked on the timeline, if it is still there.
    pub fn picked_transition(&self) -> Option<(Id, bool)> {
        let (clip, at_start) = self.selected_transition.filter(|_| self.selection.is_empty())?;
        let (track, _) = self.seq().find_clip(clip)?;
        ops::transition_of(track, clip, at_start)?;
        Some((clip, at_start))
    }

    pub fn change_transition(&mut self, clip: Id, at_start: bool, tr: Option<Transition>, merge: Option<u64>) {
        match ops::set_transition(self.seq(), clip, at_start, tr) {
            Ok(edit) => {
                self.edit_merging(edit, merge);
            }
            Err(e) => self.status = format!("Can't do that: {e}"),
        }
    }

    pub fn set_frame_size(&mut self, width: u32, height: u32) {
        let s = self.seq();
        let edit = Edit::SetSequenceSettings { name: s.name.clone(), width, height, rate: s.rate };
        if self.edit(edit) {
            self.status = format!("Frame size {width}×{height}");
        }
    }

    /// Asks for an `.srt` or `.vtt` file and puts its subtitles on a new top track.
    pub fn import_subtitles(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("Subtitles", &["srt", "vtt"]).pick_file() else { return };
        let cues = std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| subtitles::parse(&String::from_utf8_lossy(&b)));
        match cues {
            Ok(cues) => {
                let (edit, track, n) = subtitles::import(self.seq(), &cues, 0, &subtitles::style());
                if self.edit(edit) {
                    self.selection = self.seq().track(track).map(|t| t.clips.iter().map(|c| c.id).collect()).unwrap_or_default();
                    self.status = format!("Added {n} subtitles on a new track");
                }
            }
            Err(e) => self.status = format!("Subtitles: {e}"),
        }
    }

    pub fn export_subtitles(&mut self) {
        let text = match subtitles::to_srt(self.seq(), None) {
            Ok(t) => t,
            Err(e) => {
                self.status = format!("Subtitles: {e}");
                return;
            }
        };
        let Some(path) = rfd::FileDialog::new().add_filter("Subtitles", &["srt"]).set_file_name(format!("{}.srt", self.project.name)).save_file() else { return };
        self.status = match std::fs::write(&path, text) {
            Ok(()) => format!("Saved {}", path.display()),
            Err(e) => format!("Subtitles: {e}"),
        };
    }
}

/// How long a new transition is: a second.
pub fn transition_length(seq: &halos_core::Sequence) -> Frame {
    seq.rate.seconds_to_frames(1.0).max(2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use halos_core::{Clip, ClipSource, Project};

    fn editor() -> (Editor, Id, Id) {
        let mut ed = Editor::new(Project::new("T"));
        let mk = |start| Clip::new("c", ClipSource::Color { rgba: [255; 4] }, start, 60);
        let (a, b) = (mk(0), mk(60));
        let ids = (a.id, b.id);
        let track = ed.seq().tracks[0].id;
        ed.edit(Edit::Batch(vec![Edit::AddClip { track, clip: a }, Edit::AddClip { track, clip: b }]));
        (ed, ids.0, ids.1)
    }

    #[test]
    fn copy_paste_and_transitions() {
        let (mut ed, a, _) = editor();
        let ctx = egui::Context::default();
        ed.select_only(a);
        ed.copy_clips(&ctx);
        ed.playhead = 200.0;
        ed.paste_clips();
        assert_eq!(ed.selection.len(), 1);
        assert_eq!(ed.seq().find_clip(ed.selection[0]).unwrap().1.start, 200);
        // With nothing selected, the cut nearest the playhead gets it.
        ed.selection.clear();
        ed.playhead = 55.0;
        ed.add_transition("wipe");
        let spans: Vec<_> = ed.seq().tracks[0].transitions().map(|s| (s.start, s.end)).collect();
        assert_eq!(spans, [(45, 75)]);
        ed.undo();
        ed.undo();
        assert_eq!(ed.seq().tracks[0].clips.len(), 2, "one undo step each");
    }

    #[test]
    fn recovered_work_opens_unsaved() {
        let (old, a, _) = editor();
        let mut ed = Editor::new(Project::new("Empty"));
        ed.recover(old.project.clone(), Some("trip.hls".into()));
        assert!(ed.seq().find_clip(a).is_some() && ed.dirty);
        assert_eq!((ed.project.name.as_str(), ed.project_path.clone()), ("T", Some("trip.hls".into())));
    }

    #[test]
    fn freeze_and_adjust() {
        let (mut ed, a, _) = editor();
        ed.playhead = 30.0;
        ed.freeze_frame();
        assert!(ed.seq().find_clip(ed.selection[0]).unwrap().1.freeze);
        ed.select_only(a);
        ed.add_adjustment();
        let c = ed.seq().find_clip(ed.selection[0]).unwrap().1;
        assert_eq!((c.source.clone(), c.start, c.duration), (ClipSource::Adjustment, 0, 30));
    }
}
