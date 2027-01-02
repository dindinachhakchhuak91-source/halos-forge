//! User-made folders in the media pool.
//!
//! A folder is identified by its path, e.g. `"Footage/Interviews"`; `""` is the project
//! root. `Project::bins` lists every folder path and `MediaItem::bin` is the folder an
//! item lives in. Paths keep the file format simple and old flat bins load unchanged.

use crate::model::Project;

pub const SEP: char = '/';

/// Parent of a folder path (`""` for top-level folders and the root).
pub fn parent(path: &str) -> &str {
    path.rfind(SEP).map(|i| &path[..i]).unwrap_or("")
}

/// Last component of a folder path.
pub fn name(path: &str) -> &str {
    path.rfind(SEP).map(|i| &path[i + 1..]).unwrap_or(path)
}

pub fn join(parent: &str, name: &str) -> String {
    if parent.is_empty() { name.to_string() } else { format!("{parent}{SEP}{name}") }
}

/// True if `path` is `ancestor` or lies inside it.
pub fn is_within(path: &str, ancestor: &str) -> bool {
    ancestor.is_empty() || path == ancestor || (path.starts_with(ancestor) && path[ancestor.len()..].starts_with(SEP))
}

/// A folder name without separators or surrounding spaces; `None` if nothing is left.
fn clean(name: &str) -> Option<String> {
    let n: String = name.chars().filter(|c| *c != SEP && *c != '\\' && !c.is_control()).collect();
    let n = n.trim();
    (!n.is_empty()).then(|| n.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderError {
    NoSuchFolder,
    EmptyName,
    NameTaken,
    /// A folder can't be moved into itself or one of its subfolders.
    IntoItself,
}

impl std::fmt::Display for FolderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            FolderError::NoSuchFolder => "folder not found",
            FolderError::EmptyName => "folder name is empty",
            FolderError::NameTaken => "a folder with that name is already there",
            FolderError::IntoItself => "a folder can't go inside itself",
        })
    }
}

impl std::error::Error for FolderError {}

impl Project {
    pub fn has_folder(&self, path: &str) -> bool {
        path.is_empty() || self.bins.iter().any(|b| b == path)
    }

    /// Direct subfolders of `parent`, sorted by name (case-insensitive).
    pub fn subfolders(&self, parent_path: &str) -> Vec<&str> {
        let mut v: Vec<&str> = self.bins.iter().map(String::as_str).filter(|b| parent(b) == parent_path).collect();
        v.sort_by_cached_key(|b| name(b).to_lowercase());
        v
    }

    /// Creates a folder inside `parent`, adding " 2", " 3", ... if the name is taken.
    /// Returns the new folder's path.
    pub fn add_folder(&mut self, parent_path: &str, wanted: &str) -> Result<String, FolderError> {
        if !self.has_folder(parent_path) {
            return Err(FolderError::NoSuchFolder);
        }
        let base = clean(wanted).ok_or(FolderError::EmptyName)?;
        let mut path = join(parent_path, &base);
        let mut n = 2;
        while self.has_folder(&path) {
            path = join(parent_path, &format!("{base} {n}"));
            n += 1;
        }
        self.bins.push(path.clone());
        Ok(path)
    }

    /// Renames a folder, keeping its subfolders and media. Returns the new path.
    pub fn rename_folder(&mut self, path: &str, new_name: &str) -> Result<String, FolderError> {
        if path.is_empty() || !self.has_folder(path) {
            return Err(FolderError::NoSuchFolder);
        }
        let new_name = clean(new_name).ok_or(FolderError::EmptyName)?;
        let to = join(parent(path), &new_name);
        if to == path {
            return Ok(to);
        }
        // Same name in a different case is a rename of this folder, not a clash.
        if self.has_folder(&to) && to.to_lowercase() != path.to_lowercase() {
            return Err(FolderError::NameTaken);
        }
        self.repath(path, &to);
        Ok(to)
    }

    /// Moves a folder (with everything in it) into `new_parent`. Returns the new path.
    pub fn move_folder(&mut self, path: &str, new_parent: &str) -> Result<String, FolderError> {
        if path.is_empty() || !self.has_folder(path) || !self.has_folder(new_parent) {
            return Err(FolderError::NoSuchFolder);
        }
        if is_within(new_parent, path) {
            return Err(FolderError::IntoItself);
        }
        let to = join(new_parent, name(path));
        if to == path {
            return Ok(to);
        }
        if self.has_folder(&to) {
            return Err(FolderError::NameTaken);
        }
        self.repath(path, &to);
        Ok(to)
    }

    /// Deletes a folder with its subfolders and the media in them. Returns how many media
    /// items went. Like [`Project::delete_media`], take them out of what uses them first.
    pub fn delete_folder(&mut self, path: &str) -> Result<usize, FolderError> {
        if path.is_empty() || !self.has_folder(path) {
            return Err(FolderError::NoSuchFolder);
        }
        let inside = self.media_within(path);
        self.bins.retain(|b| !is_within(b, path));
        Ok(self.delete_media(&inside))
    }

    /// Puts a media item into a folder.
    pub fn move_media(&mut self, media: crate::model::Id, folder: &str) -> Result<(), FolderError> {
        if !self.has_folder(folder) {
            return Err(FolderError::NoSuchFolder);
        }
        let m = self.media_mut(media).ok_or(FolderError::NoSuchFolder)?;
        m.bin = folder.to_string();
        Ok(())
    }

    /// Makes `bins` consistent: every media folder and every ancestor of a folder exists.
    /// Call after loading a project (older files or hand edits may miss some).
    pub fn repair_folders(&mut self) {
        let mut wanted: Vec<String> = self.bins.iter().chain(self.media.iter().map(|m| &m.bin)).filter(|b| !b.is_empty()).cloned().collect();
        let mut i = 0;
        while i < wanted.len() {
            let p = parent(&wanted[i]).to_string();
            if !p.is_empty() {
                wanted.push(p);
            }
            i += 1;
        }
        for w in wanted {
            if !self.has_folder(&w) {
                self.bins.push(w);
            }
        }
    }

    /// Rewrites `from` (and everything under it) to `to`, for folders and media.
    fn repath(&mut self, from: &str, to: &str) {
        let swap = |p: &mut String| {
            if is_within(p, from) && !p.is_empty() {
                *p = format!("{to}{}", &p[from.len()..]);
            }
        };
        self.bins.iter_mut().for_each(swap);
        self.media.iter_mut().for_each(|m| swap(&mut m.bin));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MediaItem, MediaKind};

    fn project() -> Project {
        let mut p = Project::new("T");
        p.bins.clear();
        p
    }

    #[test]
    fn create_nested_and_unique_names() {
        let mut p = project();
        let a = p.add_folder("", "Footage").unwrap();
        let b = p.add_folder(&a, "Interviews").unwrap();
        assert_eq!(b, "Footage/Interviews");
        assert_eq!(p.add_folder(&a, "Interviews").unwrap(), "Footage/Interviews 2");
        assert_eq!(p.add_folder("", " a/b ").unwrap(), "ab", "separators are stripped");
        assert_eq!(p.add_folder("", "  "), Err(FolderError::EmptyName));
        assert_eq!(p.add_folder("Nope", "x"), Err(FolderError::NoSuchFolder));
        assert_eq!(p.subfolders("Footage"), vec!["Footage/Interviews", "Footage/Interviews 2"]);
    }

    #[test]
    fn rename_and_move_carry_contents() {
        let mut p = project();
        p.add_folder("", "A").unwrap();
        p.add_folder("A", "B").unwrap();
        p.add_folder("", "C").unwrap();
        let m = MediaItem::new("clip.mp4", "clip.mp4", MediaKind::Video, "A/B");
        let id = m.id;
        p.media.push(m);

        assert_eq!(p.rename_folder("A", "Shots").unwrap(), "Shots");
        assert_eq!(p.media(id).unwrap().bin, "Shots/B");
        assert!(p.has_folder("Shots/B") && !p.has_folder("A"));
        assert_eq!(p.rename_folder("Shots", "C"), Err(FolderError::NameTaken));

        assert_eq!(p.move_folder("Shots", "Shots/B"), Err(FolderError::IntoItself));
        assert_eq!(p.move_folder("Shots", "C").unwrap(), "C/Shots");
        assert_eq!(p.media(id).unwrap().bin, "C/Shots/B");
        // A sibling whose name merely starts the same is untouched.
        p.add_folder("", "Cx").unwrap();
        p.rename_folder("C", "D").unwrap();
        assert!(p.has_folder("Cx") && p.has_folder("D/Shots/B"));
    }

    #[test]
    fn delete_takes_what_is_inside() {
        let mut p = project();
        p.add_folder("", "A").unwrap();
        p.add_folder("A", "B").unwrap();
        let m = MediaItem::new("x.wav", "x.wav", MediaKind::Audio, "A/B");
        let id = m.id;
        p.media.push(m);
        // Not in it, though the name begins the same.
        p.add_folder("", "AB").unwrap();
        p.media.push(MediaItem::new("y.wav", "y.wav", MediaKind::Audio, "AB"));
        p.media.push(MediaItem::new("z.wav", "z.wav", MediaKind::Audio, ""));
        assert_eq!(p.delete_folder("A").unwrap(), 1);
        assert_eq!(p.bins, ["AB"]);
        assert!(p.media(id).is_none() && p.media.len() == 2);
        assert_eq!(p.delete_folder(""), Err(FolderError::NoSuchFolder));
    }

    #[test]
    fn repair_adds_missing_folders() {
        let mut p = project();
        p.media.push(MediaItem::new("x", "x", MediaKind::Image, "Old/Stills"));
        p.repair_folders();
        assert!(p.has_folder("Old") && p.has_folder("Old/Stills"));
    }
}
