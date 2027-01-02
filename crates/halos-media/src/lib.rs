//! Halos media I/O: probing files, decoding video frames and stills, thumbnails,
//! waveforms and camera-motion analysis. Uses the FFmpeg command-line tools.

pub mod decode;
pub mod ffmpeg;
pub mod motion;
pub mod packed;
pub mod probe;
pub mod save;
pub mod smooth;

pub use decode::{Decoder, PreviewStream, RgbaFrame, SharedCache};
pub use probe::{Probe, probe};
