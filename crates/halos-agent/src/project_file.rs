//! Saving and opening `.hls` project files: the project plus every media file in its
//! media pool, in one file (see `halos_core::pack`).
//!
//! Saving runs on a background thread (copying footage can take a while), with progress
//! in the status bar. Media already inside the file being saved isn't copied again.
//! Once saved, the pool's media is read from inside the project file, so the project
//! keeps working when the original files are moved or deleted.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::Arc;

use halos_core::pack::{self, Item, PackIndex, Source, Span};
use halos_core::Project;
use halos_media::packed;

pub const EXT: &str = "hls";

/// A save running in the background.
pub struct SaveJob {
    path: PathBuf,
    done: Arc<AtomicU64>,
    total: u64,
    rx: Receiver<std::io::Result<PackIndex>>,
    /// Media that couldn't be found, so isn't in the file.
    missing: Vec<String>,
}

impl SaveJob {
    /// 0..=1.
    pub fn progress(&self) -> f32 {
        if self.total == 0 { 1.0 } else { (self.done.load(Ordering::Relaxed) as f64 / self.total as f64).min(1.0) as f32 }
    }
}

/// Paths compare the way Windows does (case doesn't matter, either slash).
fn same_file(a: &str, b: &Path) -> bool {
    let norm = |s: &str| s.replace('/', "\\").to_lowercase();
    norm(a) == norm(&b.to_string_lossy())
}

/// What to write for each media item, and the project as it's stored (media paths
/// replaced by their names: inside the file they're found by id).
fn plan(project: &Project, target: &Path, append: bool) -> (Project, Vec<Item>, Vec<String>) {
    let mut stored = project.clone();
    let mut items = Vec::new();
    let mut missing = Vec::new();
    for m in &mut stored.media {
        let (source, name) = match packed::parse(&m.path) {
            Some(p) => {
                let span = Span { offset: p.offset, len: p.len };
                let src = if append && same_file(p.pack, target) { Source::InPlace(span) } else { Source::Range(PathBuf::from(p.pack), span) };
                (src, p.name.to_string())
            }
            None => {
                let path = PathBuf::from(&m.path);
                if !path.is_file() {
                    missing.push(m.name.clone());
                    continue;
                }
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| m.name.clone());
                (Source::File(path), name)
            }
        };
        m.path = name.clone();
        items.push(Item { id: m.id, name, source });
    }
    (stored, items, missing)
}

/// Starts saving `project` to `target`. Saving again to the project's own file only adds
/// what's new; any other target gets a fresh, compact file. `done` is called on the save
/// thread when it finishes (the app asks for a repaint there).
pub fn start_save(project: &Project, target: PathBuf, current: Option<&Path>, done_cb: impl FnOnce() + Send + 'static) -> SaveJob {
    let append = current.is_some_and(|c| same_file(&c.to_string_lossy(), &target)) && pack::is_pack(&target);
    let (stored, items, missing) = plan(project, &target, append);
    let total = pack::bytes_to_copy(&items);
    let done = Arc::new(AtomicU64::new(0));
    let (tx, rx) = channel();
    let (d, path) = (done.clone(), target.clone());
    std::thread::Builder::new()
        .name("halos-save".into())
        .spawn(move || {
            let mut progress = |n: u64| {
                d.fetch_add(n, Ordering::Relaxed);
            };
            let result = if append { pack::write_append(&path, &stored, &items, &mut progress) } else { pack::write_fresh(&path, &stored, &items, &mut progress) };
            let _ = tx.send(result);
            done_cb();
        })
        .expect("spawn save thread");
    SaveJob { path: target, done, total, rx, missing }
}

/// Saves and waits (for the background AI mode, which has no frame loop).
pub fn save_blocking(project: &Project, target: PathBuf, current: Option<&Path>) -> Result<Saved, String> {
    let job = start_save(project, target, current, || {});
    let r = job.rx.recv().map_err(|e| e.to_string())?;
    r.map(|index| Saved { path: job.path.clone(), index, missing: job.missing.clone() }).map_err(|e| e.to_string())
}

/// A finished save: where it went, the file's index, and media that was left out.
pub struct Saved {
    pub path: PathBuf,
    pub index: PackIndex,
    pub missing: Vec<String>,
}

/// The result once the save is done (`None` while it's still running).
pub fn poll(job: &SaveJob) -> Option<Result<Saved, String>> {
    let r = job.rx.try_recv().ok()?;
    Some(r.map(|index| Saved { path: job.path.clone(), index, missing: job.missing.clone() }).map_err(|e| e.to_string()))
}

/// Points the project's media at their copies inside the pack file at `path`.
pub fn use_packed_media(project: &mut Project, path: &Path, index: &PackIndex) {
    let pack = path.to_string_lossy();
    for e in &index.media {
        if let Some(m) = project.media_mut(e.id) {
            m.path = packed::path(&pack, e.span.offset, e.span.len, &e.name);
        }
    }
}

/// Opens a `.hls` file, or an older plain `.halos` project.
pub fn open(path: &Path) -> Result<Project, String> {
    if pack::is_pack(path) {
        let (mut p, index) = pack::read_project(path)?;
        use_packed_media(&mut p, path, &index);
        Ok(p)
    } else {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        Project::from_ron(&text).map_err(|e| e.to_string())
    }
}

pub fn is_project_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXT) || e.eq_ignore_ascii_case("halos"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use halos_core::{MediaItem, MediaKind};

    #[test]
    fn saved_project_reads_its_media_from_inside() {
        let dir = std::env::temp_dir().join(format!("halos-projfile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("pic.png");
        image::RgbaImage::from_pixel(4, 3, image::Rgba([10, 200, 30, 255])).save(&png).unwrap();
        let mut p = Project::new("Packed");
        // Folders (one empty, one nested) and which file is in which stay as they were.
        p.bins = vec!["Footage".into(), "Footage/Interviews".into(), "Empty".into()];
        p.view = halos_core::ProjectView { open_folder: "Footage/Interviews".into(), expanded_folders: vec!["Footage".into()], ..Default::default() };
        p.media.push(MediaItem::new("pic.png", png.to_string_lossy(), MediaKind::Image, "Footage/Interviews"));
        p.media.push(MediaItem::new("gone.mp4", dir.join("gone.mp4").to_string_lossy(), MediaKind::Video, ""));
        let id = p.media[0].id;
        let target = dir.join("P.hls");
        let job = start_save(&p, target.clone(), None, || {});
        let saved = loop {
            if let Some(r) = poll(&job) {
                break r.unwrap();
            }
            std::thread::yield_now();
        };
        assert_eq!(saved.missing, ["gone.mp4"]);
        // The original can go away: the project still has the picture.
        std::fs::remove_file(&png).unwrap();
        let back = open(&target).unwrap();
        assert_eq!(back.bins, p.bins);
        assert_eq!(back.view, p.view);
        assert_eq!(back.media.iter().map(|m| (&m.name, &m.bin)).collect::<Vec<_>>(), p.media.iter().map(|m| (&m.name, &m.bin)).collect::<Vec<_>>());
        let m = back.media(id).unwrap();
        assert!(packed::parse(&m.path).is_some());
        let img = halos_media::decode::load_image(&m.path).expect("picture read from inside the project file");
        assert_eq!(img.dimensions(), (4, 3));

        // Saving again into the same file appends nothing for media already in it.
        let len = std::fs::metadata(&target).unwrap().len();
        let job = start_save(&back, target.clone(), Some(&target), || {});
        while poll(&job).is_none() {
            std::thread::yield_now();
        }
        let grew = std::fs::metadata(&target).unwrap().len() - len;
        assert!(grew < 4096, "only the project and index were added ({grew} bytes)");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn packed_video_plays_from_inside_the_file() {
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/Color_Bars.mp4");
        if !sample.is_file() || !halos_media::ffmpeg::available() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("halos-projvid-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut p = Project::new("Video");
        p.media.push(MediaItem::new("bars.mp4", sample.to_string_lossy(), MediaKind::Video, ""));
        let target = dir.join("V.hls");
        let job = start_save(&p, target.clone(), None, || {});
        while poll(&job).is_none() {
            std::thread::yield_now();
        }
        let back = open(&target).unwrap();
        let path = &back.media[0].path;
        let probe = halos_media::probe(path).expect("ffprobe reads it in place");
        assert_eq!((probe.width, probe.height), (1920, 1080));
        let dec = halos_media::Decoder::new(&halos_media::SharedCache::new(16 << 20));
        let f = dec.video_frame(path, (30, 1), 45, 320, 180).expect("a frame from the middle");
        assert_eq!((f.width, f.height), (320, 180));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
