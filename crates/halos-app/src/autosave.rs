//! Keeps a copy of unsaved work, so a crash or power cut loses at most a couple of
//! minutes. The copy is only the edit (media stays where it is), so it is tiny and
//! written in the background; it goes away once the project is saved.

use std::fs::File;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use halos_core::Project;
use serde::{Deserialize, Serialize};

/// Time between copies while there are unsaved changes.
const EVERY: Duration = Duration::from_secs(90);

#[derive(Serialize, Deserialize)]
struct Saved {
    /// The project's own file, if it had one.
    path: Option<PathBuf>,
    project: String,
}

/// Unsaved work found when Halos starts.
pub struct Recovered {
    file: PathBuf,
    pub path: Option<PathBuf>,
    pub project: Project,
}

impl Recovered {
    /// The copy isn't needed anymore.
    pub fn forget(&self) {
        let _ = std::fs::remove_file(&self.file);
        let _ = std::fs::remove_file(self.file.with_extension("lock"));
    }
}

pub struct Autosave {
    dir: Option<PathBuf>,
    /// This run's copy, named after the process, with a lock file held open while Halos
    /// runs (so another Halos doesn't take it for a crashed one's).
    file: Option<PathBuf>,
    lock: Option<File>,
    last: Instant,
    written: bool,
    /// The copy being written, if any.
    writing: Option<std::thread::JoinHandle<()>>,
}

fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("Halos").join("autosave"))
}

impl Autosave {
    pub fn new() -> Self {
        Self::in_dir(folder())
    }

    fn in_dir(dir: Option<PathBuf>) -> Self {
        Autosave { dir, file: None, lock: None, last: Instant::now(), written: false, writing: None }
    }

    /// The newest copy left by a Halos that is no longer running.
    pub fn find(&self) -> Option<Recovered> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(self.dir.as_ref()?).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "ron")).collect();
        files.sort_by_key(|p| std::cmp::Reverse(p.metadata().and_then(|m| m.modified()).ok()));
        files.into_iter().filter(|f| Some(f) != self.file.as_ref()).find_map(|file| {
            let running = File::open(file.with_extension("lock")).is_ok_and(|l| l.try_lock().is_err());
            if running {
                return None;
            }
            let s: Saved = ron::from_str(&std::fs::read_to_string(&file).ok()?).ok()?;
            let project = Project::from_ron(&s.project).ok().filter(|p| !p.sequences.is_empty())?;
            Some(Recovered { file, path: s.path, project })
        })
    }

    /// Call every frame. `changed` = there are unsaved changes.
    pub fn tick(&mut self, ctx: &egui::Context, changed: bool, project: &Project, path: Option<&PathBuf>) {
        if !changed {
            if self.written {
                self.clear();
            }
            self.last = Instant::now();
            return;
        }
        let since = self.last.elapsed();
        if since < EVERY {
            ctx.request_repaint_after(EVERY - since);
            return;
        }
        self.write(project, path);
    }

    /// Writes a copy right away and waits until it is on disk.
    pub fn write_now(&mut self, project: &Project, path: Option<&PathBuf>) {
        self.write(project, path);
        self.finish();
    }

    fn finish(&mut self) {
        if let Some(w) = self.writing.take() {
            let _ = w.join();
        }
    }

    fn write(&mut self, project: &Project, path: Option<&PathBuf>) {
        self.last = Instant::now();
        let Some(dir) = &self.dir else { return };
        let file = self.file.get_or_insert_with(|| dir.join(format!("{}.ron", halos_core::Id::new().0))).clone();
        if self.lock.is_none() && std::fs::create_dir_all(dir).is_ok() {
            self.lock = File::create(file.with_extension("lock")).ok().filter(|l| l.try_lock().is_ok());
        }
        self.written = true;
        let (project, path) = (project.clone(), path.cloned());
        self.finish();
        self.writing = Some(std::thread::spawn(move || {
            let Ok(project) = project.to_ron() else { return };
            let Ok(text) = ron::to_string(&Saved { path, project }) else { return };
            // Written next to it first, so a crash never leaves half a file.
            let tmp = file.with_extension("tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, &file);
            }
        }));
    }

    /// Removes this run's copy: the work is saved, or was given up on purpose.
    pub fn clear(&mut self) {
        // A copy still being written would come back after its file is removed.
        self.finish();
        self.written = false;
        self.lock = None;
        if let Some(f) = self.file.take() {
            let _ = std::fs::remove_file(&f);
            let _ = std::fs::remove_file(f.with_extension("lock"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsaved_work_is_found_after_a_crash_only() {
        let dir = halos_scratch::dir().join(format!("halos-autosave-{}", std::process::id()));
        let mut a = Autosave::in_dir(Some(dir.clone()));
        a.write_now(&Project::new("Lost"), Some(&PathBuf::from("x.hls")));
        let b = Autosave::in_dir(Some(dir.clone()));
        assert!(b.find().is_none(), "the first Halos still runs");
        // It "crashes": its lock goes, its file stays.
        a.lock = None;
        let r = b.find().expect("found");
        assert_eq!((r.project.name.as_str(), r.path.clone()), ("Lost", Some(PathBuf::from("x.hls"))));
        r.forget();
        assert!(b.find().is_none());
        // Saving right after a copy started leaves nothing to recover.
        let mut c = Autosave::in_dir(Some(dir.clone()));
        c.write(&Project::new("Saved"), None);
        c.clear();
        assert!(b.find().is_none());
        std::fs::remove_dir_all(&dir).ok();
    }
}
