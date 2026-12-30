//! Halos audio: what is heard when ([`plan`]), decoding ([`cache`]), mixing ([`mix`]),
//! and, for the app, playing it on the sound card (`output`, behind the `output` feature).

pub mod cache;
pub mod deeds;
pub mod derive;
pub mod filters;
pub mod fx;
pub mod spectrum;
pub mod studio;
pub mod voice;
pub mod mix;
pub mod pcm;
pub mod pitch;
pub mod plan;
pub mod plugins;
pub mod repair;
#[cfg(feature = "output")]
pub mod output;
#[cfg(feature = "output")]
pub mod player;
#[cfg(feature = "output")]
pub mod record;
pub mod measure;
pub mod save;
pub mod speech;
pub mod split;
pub mod synth;
pub mod wav;

pub use mix::{Level, levels};
pub use plan::{AudioPart, audio_parts};

/// Writes a stereo 16-bit 48 kHz WAV: `secs` of a 440 Hz tone at `amp` (for tests).
#[doc(hidden)]
pub fn tone_wav(path: &std::path::Path, secs: f64, amp: f32) {
    let rate = 48000u32;
    let n = (secs * rate as f64) as u32;
    let mut b = Vec::new();
    b.extend(b"RIFF");
    b.extend((36 + n * 4).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(rate.to_le_bytes());
    b.extend((rate * 4).to_le_bytes());
    b.extend(4u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend((n * 4).to_le_bytes());
    for i in 0..n {
        let s = ((i as f32 / rate as f32 * 440.0 * std::f32::consts::TAU).sin() * amp * 32767.0) as i16;
        b.extend(s.to_le_bytes());
        b.extend(s.to_le_bytes());
    }
    std::fs::write(path, b).unwrap();
}
