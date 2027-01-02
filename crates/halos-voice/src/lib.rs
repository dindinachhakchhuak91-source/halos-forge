//! Advance Voice Changer, a part of Halos Encore: somebody else says it, and how it was
//! acted stays. Speech goes in and speech comes out; nothing is written down in between.
//!
//! - ContentVec (`ears`) hears what is said, whoever says it.
//! - SwiftF0 (`pitch`) hears the melody, which is moved to where the new voice speaks.
//! - RVC v2 (`voice`) says it again as another person, and the loudness of the original is
//!   put back on top: the shouts, the whispers and the pauses.
//!
//! - [`voices`]: who there is. Each is a mix of several of the model's speakers (volunteers
//!   of the open VCTK recordings), so none of them is a real person.
//! - [`install`]: downloads the two big files when the user says so. The graphs in `models/`
//!   only point into them (made by `scripts/encore/voice_graphs.py`).
//! - [`change`]: has a program of its own do it, on the graphics card if there is a good one.
//! - [`answer`]: that program's side; `halos` and `halos-mcp` call it when started with
//!   [`CHANGE`].

mod engine;
mod install;
pub mod sound;
pub mod voices;
mod work;

pub use install::{folder, install, installed, to_download};
pub use work::{CHANGE, Job, Piece, answer, change};

/// For `examples/survey.rs`.
#[doc(hidden)]
pub fn survey(wav: &std::path::Path, out: &std::path::Path, hz: Option<f32>, who: &[String]) -> Result<(), String> {
    work::survey(wav, out, hz, who)
}
