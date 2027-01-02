//! The part of Halos Encore that makes normal maps, for Advance Lighting's High and Detailed qualities.
//!
//! - [`install`]: downloads the model and the library that runs it, when the user says so.
//! - [`make`]: has a program of its own make the map of a picture or a part of a video, so
//!   that a graphics driver that gives up, or a card that runs out of memory, never takes
//!   the editor with it, and all its memory is free again afterwards.
//! - [`answer`]: that program's side; `halos` and `halos-mcp` call it when started with
//!   [`MAKE`].

mod install;
mod make;
mod run;

pub use install::{install, to_download};
pub use make::{Job, MAKE, Part, answer, make};
