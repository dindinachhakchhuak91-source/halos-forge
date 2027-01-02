//! The part of Halos Encore that follows somebody or something through a clip, for the
//! Rotoscope tool.
//!
//! - [`install`]: downloads the small model (EfficientTAM, 77 MB) and the library that runs
//!   it, when the user says so. It runs on the processor, so that every computer can.
//! - [`follow`]: has a program of its own follow what is outlined, which gives its outlines
//!   one by one; what there is when it is stopped can be kept.
//! - [`answer`]: that program's side; `halos` and `halos-mcp` call it when started with
//!   [`FOLLOW`].

mod edge;
mod install;
mod track;
mod work;

pub use install::{folder, install, installed, to_download};
pub use work::{FOLLOW, Job, answer, follow};
