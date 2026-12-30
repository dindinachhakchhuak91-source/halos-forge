//! Compressor settings: how pictures, sound and video files are shrunk, and where the
//! smaller copies go. Shared by the app's Compressor page and (next) the AI's compress tool.
//! The originals are never changed: each file gets a new, smaller copy.

use std::path::{Path, PathBuf};

use halos_core::MediaKind;
use serde::{Deserialize, Serialize};

/// Every file extension the compressor takes (for file dialogs).
pub const EXTENSIONS: [&str; 20] =
    ["mp4", "mov", "mkv", "avi", "webm", "m4v", "mxf", "wav", "mp3", "aac", "m4a", "flac", "ogg", "opus", "png", "jpg", "jpeg", "webp", "bmp", "tiff"];

/// What kind of file a path is, by its extension (None = not a file Halos compresses).
pub fn kind_of(path: &Path) -> Option<MediaKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "mp4" | "mov" | "mkv" | "avi" | "webm" | "m4v" | "mxf" => MediaKind::Video,
        "wav" | "mp3" | "aac" | "m4a" | "flac" | "ogg" | "opus" => MediaKind::Audio,
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "tif" | "tiff" => MediaKind::Image,
        _ => return None,
    })
}

/// How hard to squeeze: lighter keeps more detail, stronger makes a smaller file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Light,
    #[default]
    Balanced,
    Strong,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Light, Level::Balanced, Level::Strong];

    pub fn label(self) -> &'static str {
        match self {
            Level::Light => "Light",
            Level::Balanced => "Balanced",
            Level::Strong => "Strong",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoCodec {
    /// Plays everywhere.
    #[default]
    H264,
    /// Same look in a smaller file; some older players can't open it.
    H265,
}

impl VideoCodec {
    pub const ALL: [VideoCodec; 2] = [VideoCodec::H264, VideoCodec::H265];

    pub fn label(self) -> &'static str {
        match self {
            VideoCodec::H264 => "H.264",
            VideoCodec::H265 => "H.265",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Video {
    pub level: Level,
    /// Aim for this file size in megabytes instead of a level (None = use the level).
    pub target_mb: Option<f32>,
    /// Shrink taller pictures to this height in pixels (None = keep the size).
    pub max_height: Option<u32>,
    pub codec: VideoCodec,
    /// Sound bitrate in kbit/s.
    pub audio_kbps: u32,
}

impl Default for Video {
    fn default() -> Self {
        Video { level: Level::Balanced, target_mb: None, max_height: None, codec: VideoCodec::H264, audio_kbps: 128 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioFormat {
    #[default]
    Mp3,
    /// AAC in an .m4a file.
    M4a,
    Opus,
}

impl AudioFormat {
    pub const ALL: [AudioFormat; 3] = [AudioFormat::Mp3, AudioFormat::M4a, AudioFormat::Opus];

    pub fn label(self) -> &'static str {
        match self {
            AudioFormat::Mp3 => "MP3",
            AudioFormat::M4a => "AAC (.m4a)",
            AudioFormat::Opus => "Opus",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            AudioFormat::Mp3 => "mp3",
            AudioFormat::M4a => "m4a",
            AudioFormat::Opus => "opus",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Audio {
    pub format: AudioFormat,
    /// Bitrate in kbit/s.
    pub kbps: u32,
}

impl Default for Audio {
    fn default() -> Self {
        Audio { format: AudioFormat::Mp3, kbps: 128 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PictureFormat {
    /// Keep each picture's own format.
    #[default]
    Same,
    Jpg,
    Webp,
    /// Lossless: smaller only by resizing and better packing.
    Png,
}

impl PictureFormat {
    pub const ALL: [PictureFormat; 4] = [PictureFormat::Same, PictureFormat::Jpg, PictureFormat::Webp, PictureFormat::Png];

    pub fn label(self) -> &'static str {
        match self {
            PictureFormat::Same => "Same as original",
            PictureFormat::Jpg => "JPEG",
            PictureFormat::Webp => "WebP",
            PictureFormat::Png => "PNG",
        }
    }

    /// Whether the quality setting applies.
    pub fn has_quality(self) -> bool {
        self != PictureFormat::Png
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Picture {
    pub format: PictureFormat,
    /// 1 (smallest) to 100 (best).
    pub quality: u8,
    /// Shrink the longest side to this many pixels (None = keep the size).
    pub max_side: Option<u32>,
}

impl Default for Picture {
    fn default() -> Self {
        Picture { format: PictureFormat::Same, quality: 80, max_side: None }
    }
}

/// All compressor settings: one group per kind of file, and where the copies go.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub video: Video,
    pub audio: Audio,
    pub picture: Picture,
    /// Folder for the smaller copies (None = next to each original).
    pub folder: Option<PathBuf>,
    /// Added to each file name, e.g. "photo.jpg" -> "photo_small.jpg".
    pub suffix: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { video: Video::default(), audio: Audio::default(), picture: Picture::default(), folder: None, suffix: "_small".into() }
    }
}

/// Video heights offered.
pub const VIDEO_HEIGHTS: [u32; 4] = [1080, 720, 480, 360];
/// Longest picture sides offered.
pub const PICTURE_SIDES: [u32; 5] = [3840, 2560, 1920, 1280, 800];
/// Sound bitrates offered.
pub const AUDIO_KBPS: [u32; 6] = [64, 96, 128, 160, 192, 256];

impl Settings {
    /// The file extension a compressed copy of `input` gets.
    pub fn out_ext(&self, input: &Path) -> String {
        let own = || input.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        match kind_of(input) {
            Some(MediaKind::Video) => "mp4".into(),
            Some(MediaKind::Audio) => self.audio.format.ext().into(),
            Some(MediaKind::Image) => match self.picture.format {
                // BMP and TIFF don't really compress; they become JPEG.
                PictureFormat::Same => match own().as_str() {
                    "bmp" | "tif" | "tiff" => "jpg".into(),
                    "jpeg" => "jpg".into(),
                    e => e.into(),
                },
                PictureFormat::Jpg => "jpg".into(),
                PictureFormat::Webp => "webp".into(),
                PictureFormat::Png => "png".into(),
            },
            None => own(),
        }
    }

    /// Where the compressed copy of `input` is written. Never the original itself.
    pub fn out_path(&self, input: &Path) -> PathBuf {
        let stem = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let dir = self.folder.clone().or_else(|| input.parent().map(Path::to_path_buf)).unwrap_or_default();
        let suffix = if self.suffix.trim().is_empty() { "_small" } else { self.suffix.trim() };
        let mut out = dir.join(format!("{stem}{suffix}.{}", self.out_ext(input)));
        if out == input {
            out = dir.join(format!("{stem}{suffix}_small.{}", self.out_ext(input)));
        }
        out
    }
}

/// Points a media item at another file of the same kind (usually its compressed copy),
/// keeping its id, so every clip, animation sound and background that uses it stays as
/// it was: same place, length, trims, effects, masks and keyframes. When the new picture
/// has the same shape, the item keeps its old size, so a smaller copy fills exactly the
/// same space. Returns the file it used before.
pub fn replace_media(project: &mut halos_core::Project, media: halos_core::Id, path: &Path) -> Result<String, String> {
    let m = project.media(media).ok_or("no such media")?;
    if !path.is_file() {
        return Err(format!("{}: no such file", path.display()));
    }
    let kind = kind_of(path).ok_or_else(|| format!("{}: not a video, sound or picture file", path.display()))?;
    let what = |k: MediaKind| match k {
        MediaKind::Video => "a video",
        MediaKind::Audio => "a sound",
        MediaKind::Image => "a picture",
    };
    if kind != m.kind {
        return Err(format!("{} is {}, but the new file is {}", m.name, what(m.kind), what(kind)));
    }
    let p = halos_media::probe(&path.to_string_lossy()).map_err(|e| format!("couldn't read {} ({e})", path.display()))?;
    if m.kind == MediaKind::Video && m.has_audio && !p.has_audio {
        return Err(format!("{} has no sound, so clips using {}'s sound would go quiet", path.display(), m.name));
    }
    let shape = |w: u32, h: u32| (w > 0 && h > 0).then(|| w as f64 / h as f64);
    let same_shape = matches!((shape(m.width, m.height), shape(p.width, p.height)), (Some(a), Some(b)) if (a - b).abs() < 0.01);
    let m = project.media_mut(media).expect("found above");
    if !same_shape {
        m.width = p.width;
        m.height = p.height;
    }
    if m.kind != MediaKind::Image {
        m.duration_secs = p.duration.or(m.duration_secs);
    }
    if p.fps > 0.0 {
        m.fps = p.fps;
    }
    m.has_audio = p.has_audio;
    m.probed = true;
    Ok(std::mem::replace(&mut m.path, path.to_string_lossy().into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_go_next_to_the_original_with_the_suffix() {
        let s = Settings::default();
        assert_eq!(s.out_path(Path::new("C:/a/clip.MOV")), Path::new("C:/a/clip_small.mp4"));
        assert_eq!(s.out_path(Path::new("C:/a/song.wav")), Path::new("C:/a/song_small.mp3"));
        assert_eq!(s.out_path(Path::new("C:/a/photo.jpeg")), Path::new("C:/a/photo_small.jpg"));
        assert_eq!(s.out_path(Path::new("C:/a/scan.tiff")), Path::new("C:/a/scan_small.jpg"));
    }

    #[test]
    fn folder_format_and_empty_suffix() {
        let s = Settings {
            folder: Some(PathBuf::from("D:/out")),
            suffix: " ".into(),
            picture: Picture { format: PictureFormat::Webp, ..Default::default() },
            audio: Audio { format: AudioFormat::Opus, kbps: 96 },
            ..Default::default()
        };
        assert_eq!(s.out_path(Path::new("C:/a/photo.png")), Path::new("D:/out/photo_small.webp"));
        assert_eq!(s.out_path(Path::new("C:/a/talk.m4a")), Path::new("D:/out/talk_small.opus"));
    }

    #[test]
    fn settings_read_from_partial_json() {
        let s: Settings = serde_json::from_str(r#"{"video":{"target_mb":25},"picture":{"quality":60}}"#).unwrap();
        assert_eq!(s.video.target_mb, Some(25.0));
        assert_eq!(s.video.codec, VideoCodec::H264);
        assert_eq!(s.picture.quality, 60);
        assert_eq!(s.suffix, "_small");
    }
}
