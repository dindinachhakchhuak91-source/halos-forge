//! Halos for AI agents.
//!
//! Every editing tool of Halos is a named tool that takes JSON and returns JSON
//! ([`tools`]). The same tools run in two places:
//!
//! - **Live**, inside the open app ([`Host`] is implemented by the app's editor): the
//!   agent edits what the user sees, with undo, and can take snapshots of the picture.
//! - **Headless**, in the `halos-mcp` server when the app isn't open ([`Session`]):
//!   the agent opens, edits and saves `.hls` projects in the background.
//!
//! `halos-mcp` speaks the Model Context Protocol over stdio, which Claude, OpenAI and
//! Gemini clients all support, so no model needs training to use Halos: the tool list
//! and its descriptions are the manual.

pub use halos_core::adjust;
pub mod bridge;
pub mod project_file;
pub mod canvas_tools;
pub mod character_tools;
pub mod image_tools;
pub mod encore_tools;
pub mod flare_tools;
pub mod light_tools;
pub mod roto_tools;
pub mod photo_tools;
pub mod session;
pub mod sound_tools;
pub mod text;
pub mod time;
pub mod tools;

use std::path::PathBuf;

use halos_core::{Edit, EditError, Frame, Id, Project};

pub use session::Session;

/// What the tools work on: the app's editor, or a headless [`Session`].
pub trait Host {
    /// "live" (the open app) or "headless".
    fn mode(&self) -> &'static str;
    fn project(&self) -> &Project;
    /// For changes that aren't timeline edits (media pool, folders). Marks the project
    /// unsaved.
    fn project_mut(&mut self) -> &mut Project;
    /// Index of the sequence being edited.
    fn seq_index(&self) -> usize;
    /// Work on another sequence (the video edit or the animation). Each keeps its own undo
    /// history and playhead. Live, the app's workspace follows.
    fn use_sequence(&mut self, index: usize);
    /// Removes a sequence that isn't the one being edited, which stays open.
    fn remove_sequence(&mut self, index: usize);
    /// Applies an edit as one undo step.
    fn apply(&mut self, edit: Edit) -> Result<(), EditError>;
    fn undo(&mut self) -> bool;
    fn redo(&mut self) -> bool;
    fn playhead(&self) -> Frame;
    fn set_playhead(&mut self, at: Frame);
    fn selection(&self) -> Vec<Id>;
    fn select(&mut self, clips: Vec<Id>);
    fn project_path(&self) -> Option<PathBuf>;
    fn dirty(&self) -> bool;
    /// Saves to `path` (or the project's own file). Returns a short report.
    fn save(&mut self, path: Option<PathBuf>) -> Result<String, String>;
    fn open(&mut self, path: PathBuf) -> Result<(), String>;
    fn new_project(&mut self, project: Project);
    /// The user's brush library (favorite brushes and their own), shared by all projects.
    /// Save it with [`BrushLibrary::save`] after changing it.
    fn brushes(&mut self) -> &mut halos_core::BrushLibrary;
    /// Remembers the sound edit (`project().sound`) as it is now as a step called `name`,
    /// if it changed since the last one ("" = named by what changed).
    fn sound_step(&mut self, name: &str);
    /// The steps of the sound edit, to go back and forth in.
    fn sound_steps(&mut self) -> &mut halos_core::SoundSteps;
    /// What the user keeps of sound for all projects: voices, their own sounds, plug-ins.
    fn shelf(&mut self) -> &mut halos_core::SoundShelf;
    /// Shows the sound edit to the user and plays it (only in the open app).
    fn sound_show(&mut self, track: Option<usize>, sound: Option<Id>, at: Option<f64>, play: Option<bool>) -> Result<(), String>;
}

/// Standard base64 (for PNG snapshots in tool results).
pub fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(super::base64(b"Man"), "TWFu");
        assert_eq!(super::base64(b"Ma"), "TWE=");
        assert_eq!(super::base64(b"M"), "TQ==");
        assert_eq!(super::base64(b""), "");
    }
}
