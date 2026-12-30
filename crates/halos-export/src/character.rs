//! A character as a video with nothing behind it, for the video edit.

use std::io::{Read, Write};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicI64, Ordering};

use halos_core::character::{Puppet, puppet};
use halos_core::{MediaItem, Sequence};

use crate::{Format, Pictures, Settings, failure, ffmpeg_args};

/// Writes the whole of character `s` to `out` (ProRes 4444 with transparency, .mov) with its
/// sound, counting the frames done in `done`. Needs no GPU.
pub fn film(s: &Sequence, media: &[MediaItem], out: &Path, done: &AtomicI64) -> Result<(), String> {
    let (Some(p), Some(c)) = (Puppet::new(s), s.drawing.character.as_deref()) else { return Err("nothing is drawn on this character yet".into()) };
    if !halos_media::ffmpeg::available() {
        return Err("FFmpeg wasn't found".into());
    }
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("couldn't make {}: {e}", dir.display()))?;
    }
    let long = s.duration();
    let set = Settings { format: Format::MovProres, transparent: true, ..Default::default() };
    let parts = halos_audio::audio_parts(s, media, 0, long);
    let pics = Pictures { width: s.width, height: s.height, rate: s.rate, pix_fmt: "rgba".into() };
    let mut child = halos_media::ffmpeg::command("ffmpeg")
        .args(ffmpeg_args(out, &set, Some(&pics), &parts, s.rate.frames_to_seconds(long)))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("couldn't start FFmpeg: {e}"))?;
    // Read as it comes, so a long log can't block the pictures.
    let mut err = child.stderr.take();
    let log = std::thread::spawn(move || {
        let mut t = String::new();
        if let Some(e) = &mut err {
            let _ = e.read_to_string(&mut t);
        }
        t
    });
    let mut pipe = child.stdin.take().ok_or("FFmpeg takes no pictures")?;
    let mut last: Option<(f32, Vec<u8>)> = None;
    // Hair and cloth move on while a pose is held.
    let loose = c.parts.iter().any(|p| p.loose > 0.0);
    for t in 0..long {
        let at = puppet::held(c, t as f32);
        if loose || last.as_ref().is_none_or(|l| l.0 != at) {
            let mut px = p.paint_at(c, at, (s.width, s.height), [1.0, 0.0, 0.0]);
            // Video files keep colors apart from how see-through they are.
            for q in px.chunks_exact_mut(4).filter(|q| q[3] != 0 && q[3] != 255) {
                let a = q[3] as u32;
                for v in &mut q[..3] {
                    *v = ((*v as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
            last = Some((at, px));
        }
        if pipe.write_all(&last.as_ref().unwrap().1).is_err() {
            break;
        }
        done.store(t + 1, Ordering::Relaxed);
    }
    drop(pipe);
    let status = child.wait().map_err(|e| e.to_string())?;
    let log = log.join().unwrap_or_default();
    if status.success() { Ok(()) } else { Err(failure(&log, None)) }
}
