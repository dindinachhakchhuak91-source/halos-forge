//! Reading basic information about a media file with `ffprobe`.

use std::process::Stdio;

use crate::ffmpeg;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Probe {
    pub duration: Option<f64>,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_video: bool,
    pub has_audio: bool,
    /// A single picture (PNG, JPG, or a one-frame video stream).
    pub is_still: bool,
}

fn rate(s: &str) -> f64 {
    match s.split_once('/') {
        Some((a, b)) => {
            let (a, b) = (a.parse::<f64>().unwrap_or(0.0), b.parse::<f64>().unwrap_or(0.0));
            if b > 0.0 { a / b } else { 0.0 }
        }
        None => s.parse().unwrap_or(0.0),
    }
}

pub fn probe(path: &str) -> Result<Probe, String> {
    if !ffmpeg::available() {
        return Err("FFmpeg was not found".into());
    }
    let out = ffmpeg::command("ffprobe")
        .args(["-v", "error", "-show_entries", "format=duration:stream=codec_type,width,height,avg_frame_rate,r_frame_rate,nb_frames,duration", "-of", "json"])
        .arg(crate::packed::ffmpeg_input(path))
        .stdout(Stdio::piped())
        .output()
        .map_err(|e| format!("could not run ffprobe: {e}"))?;
    if !out.status.success() {
        return Err("ffprobe could not read the file".into());
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let mut p = Probe::default();
    let fmt_dur = v["format"]["duration"].as_str().and_then(|d| d.parse::<f64>().ok());
    let mut stream_dur = None;
    for s in v["streams"].as_array().into_iter().flatten() {
        match s["codec_type"].as_str() {
            Some("video") if !p.has_video => {
                p.has_video = true;
                p.width = s["width"].as_u64().unwrap_or(0) as u32;
                p.height = s["height"].as_u64().unwrap_or(0) as u32;
                let avg = rate(s["avg_frame_rate"].as_str().unwrap_or("0"));
                p.fps = if avg > 0.0 { avg } else { rate(s["r_frame_rate"].as_str().unwrap_or("0")) };
                stream_dur = s["duration"].as_str().and_then(|d| d.parse::<f64>().ok());
                let frames = s["nb_frames"].as_str().and_then(|n| n.parse::<u64>().ok());
                if frames == Some(1) {
                    p.is_still = true;
                }
            }
            Some("audio") => p.has_audio = true,
            _ => {}
        }
    }
    p.duration = fmt_dur.or(stream_dur).filter(|d| *d > 0.0);
    let lower = path.to_ascii_lowercase();
    let still_ext = [".png", ".jpg", ".jpeg", ".bmp", ".webp", ".tif", ".tiff"].iter().any(|e| lower.ends_with(e));
    if still_ext || (p.has_video && !p.has_audio && p.duration.is_none_or(|d| d < 0.05)) {
        p.is_still = p.has_video;
    }
    if !p.has_video && !p.has_audio {
        return Err("no audio or video streams".into());
    }
    Ok(p)
}
