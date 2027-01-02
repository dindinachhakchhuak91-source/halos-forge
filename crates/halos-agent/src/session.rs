//! A project edited without the app (headless), for `halos-mcp`.

use std::path::PathBuf;

use halos_core::{Edit, EditError, Frame, History, Id, Parked, Project};

use crate::{Host, project_file};

pub struct Session {
    pub project: Project,
    pub path: Option<PathBuf>,
    history: History,
    /// Sequence being edited, and the other sequences' history and playhead.
    seq: usize,
    parked: Parked,
    playhead: Frame,
    selection: Vec<Id>,
    dirty: bool,
    /// The user's brush library, read the first time a tool needs it.
    brushes: Option<halos_core::BrushLibrary>,
    sound_steps: halos_core::SoundSteps,
    shelf: Option<halos_core::SoundShelf>,
}

impl Session {
    /// Uses `brushes` as the user's brush library (instead of the one in their settings).
    pub fn with_brushes(mut self, brushes: halos_core::BrushLibrary) -> Self {
        self.brushes = Some(brushes);
        self
    }

    pub fn new(project: Project) -> Self {
        Session { project, path: None, history: History::default(), seq: 0, parked: Parked::default(), playhead: 0, selection: Vec::new(), dirty: false, brushes: None, sound_steps: Default::default(), shelf: None }
    }
}

impl Default for Session {
    fn default() -> Self {
        Session::new(Project::new("Untitled Project"))
    }
}

/// Loads a project file and tidies it the way the app does when opening it.
pub fn load(path: &std::path::Path) -> Result<Project, String> {
    let mut p = project_file::open(path)?;
    if p.sequences.is_empty() {
        return Err("that project has no sequences".into());
    }
    p.repair_folders();
    for s in &mut p.sequences {
        s.renumber_tracks();
    }
    Ok(p)
}

impl Host for Session {
    fn mode(&self) -> &'static str {
        "headless"
    }
    fn project(&self) -> &Project {
        &self.project
    }
    fn project_mut(&mut self) -> &mut Project {
        self.dirty = true;
        &mut self.project
    }
    fn seq_index(&self) -> usize {
        self.seq
    }
    fn use_sequence(&mut self, index: usize) {
        if index == self.seq || index >= self.project.sequences.len() {
            return;
        }
        let mut ph = self.playhead as f64;
        self.parked.switch(self.project.sequences[self.seq].id, &mut self.history, &mut ph, self.project.sequences[index].id);
        self.playhead = ph as Frame;
        self.seq = index;
        self.selection.clear();
    }
    fn remove_sequence(&mut self, index: usize) {
        if index != self.seq && index < self.project.sequences.len() {
            self.project.sequences.remove(index);
            self.seq -= usize::from(index < self.seq);
            self.dirty = true;
        }
    }
    fn apply(&mut self, edit: Edit) -> Result<(), EditError> {
        self.history.apply(&mut self.project.sequences[self.seq], &edit)?;
        self.dirty = true;
        Ok(())
    }
    fn undo(&mut self) -> bool {
        let ok = self.history.undo(&mut self.project.sequences[self.seq]);
        self.project.restore_used_media();
        self.dirty |= ok;
        ok
    }
    fn redo(&mut self) -> bool {
        let ok = self.history.redo(&mut self.project.sequences[self.seq]);
        self.project.restore_used_media();
        self.dirty |= ok;
        ok
    }
    fn playhead(&self) -> Frame {
        self.playhead
    }
    fn set_playhead(&mut self, at: Frame) {
        self.playhead = at.max(0);
    }
    fn selection(&self) -> Vec<Id> {
        self.selection.clone()
    }
    fn select(&mut self, clips: Vec<Id>) {
        self.selection = clips;
    }
    fn project_path(&self) -> Option<PathBuf> {
        self.path.clone()
    }
    fn dirty(&self) -> bool {
        self.dirty
    }
    fn save(&mut self, path: Option<PathBuf>) -> Result<String, String> {
        let target = path.or_else(|| self.path.clone()).ok_or("no file yet: give a path ending in .hls")?;
        let target = if target.extension().is_some_and(|e| e.eq_ignore_ascii_case(project_file::EXT)) { target } else { target.with_extension(project_file::EXT) };
        let current = self.path.clone().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(project_file::EXT)));
        let saved = project_file::save_blocking(&self.project, target, current.as_deref())?;
        project_file::use_packed_media(&mut self.project, &saved.path, &saved.index);
        self.path = Some(saved.path.clone());
        self.dirty = false;
        Ok(if saved.missing.is_empty() {
            format!("Saved {}", saved.path.display())
        } else {
            format!("Saved {} (not found, left out: {})", saved.path.display(), saved.missing.join(", "))
        })
    }
    fn open(&mut self, path: PathBuf) -> Result<(), String> {
        let p = load(&path)?;
        *self = Session::new(p);
        self.path = Some(path);
        Ok(())
    }
    fn new_project(&mut self, project: Project) {
        let (brushes, shelf) = (self.brushes.take(), self.shelf.take());
        *self = Session::new(project);
        (self.brushes, self.shelf) = (brushes, shelf);
    }
    fn brushes(&mut self) -> &mut halos_core::BrushLibrary {
        // Tests never touch the user's own file.
        self.brushes.get_or_insert_with(|| if cfg!(test) { Default::default() } else { halos_core::BrushLibrary::load_default() })
    }
    fn sound_step(&mut self, name: &str) {
        self.sound_steps.keep(&self.project.sound, name);
    }
    fn sound_steps(&mut self) -> &mut halos_core::SoundSteps {
        &mut self.sound_steps
    }
    fn shelf(&mut self) -> &mut halos_core::SoundShelf {
        self.shelf.get_or_insert_with(|| if cfg!(test) { Default::default() } else { halos_core::SoundShelf::load_default() })
    }
    fn sound_show(&mut self, _: Option<usize>, _: Option<Id>, _: Option<f64>, _: Option<bool>) -> Result<(), String> {
        Err("sound_play needs the Halos app open: call launch_app first (sound_measure and sound_look work without it)".into())
    }
}
