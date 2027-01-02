//! Export: the formats Halos writes, their settings and presets, and the FFmpeg command
//! that writes each one. The app renders the pictures (on the GPU) and pipes them in;
//! audio-only formats need no pictures, so [`export_audio`] runs anywhere.

pub mod character;
pub mod compress;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use halos_audio::AudioPart;
use halos_core::FrameRate;
use serde::{Deserialize, Serialize};

/// What a format holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Video,
    /// Moving pictures without sound (GIF, PNG sequence).
    Animation,
    /// One frame.
    Picture,
    Audio,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Video => "Video",
            Kind::Animation => "Animation",
            Kind::Picture => "Picture",
            Kind::Audio => "Audio",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    /// MP4, H.264: plays everywhere.
    #[default]
    Mp4,
    /// MP4, H.265 (HEVC): same look in a smaller file.
    Mp4Hevc,
    /// MOV, Apple ProRes 422: for further editing.
    MovProres,
    /// WebM, VP9 + Opus: for web pages.
    Webm,
    Gif,
    /// One PNG file per frame: name_00001.png, ...
    PngSequence,
    /// The frame at the playhead.
    Png,
    Jpg,
    Wav,
    Mp3,
    /// AAC sound in an .m4a file.
    M4a,
}

impl Format {
    pub const ALL: [Format; 11] = [
        Format::Mp4,
        Format::Mp4Hevc,
        Format::MovProres,
        Format::Webm,
        Format::Gif,
        Format::PngSequence,
        Format::Png,
        Format::Jpg,
        Format::Wav,
        Format::Mp3,
        Format::M4a,
    ];

    /// The name tools use, e.g. "mp4_hevc".
    pub fn id(self) -> &'static str {
        match self {
            Format::Mp4 => "mp4",
            Format::Mp4Hevc => "mp4_hevc",
            Format::MovProres => "mov_prores",
            Format::Webm => "webm",
            Format::Gif => "gif",
            Format::PngSequence => "png_sequence",
            Format::Png => "png",
            Format::Jpg => "jpg",
            Format::Wav => "wav",
            Format::Mp3 => "mp3",
            Format::M4a => "m4a",
        }
    }

    pub fn from_id(id: &str) -> Option<Format> {
        Format::ALL.into_iter().find(|f| f.id().eq_ignore_ascii_case(id))
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Mp4 => "MP4 · H.264",
            Format::Mp4Hevc => "MP4 · H.265",
            Format::MovProres => "MOV · ProRes 422",
            Format::Webm => "WebM · VP9",
            Format::Gif => "GIF",
            Format::PngSequence => "PNG sequence",
            Format::Png => "PNG frame",
            Format::Jpg => "JPEG frame",
            Format::Wav => "WAV",
            Format::Mp3 => "MP3",
            Format::M4a => "AAC (.m4a)",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            Format::Mp4 | Format::Mp4Hevc => "mp4",
            Format::MovProres => "mov",
            Format::Webm => "webm",
            Format::Gif => "gif",
            Format::PngSequence | Format::Png => "png",
            Format::Jpg => "jpg",
            Format::Wav => "wav",
            Format::Mp3 => "mp3",
            Format::M4a => "m4a",
        }
    }

    pub fn kind(self) -> Kind {
        match self {
            Format::Mp4 | Format::Mp4Hevc | Format::MovProres | Format::Webm => Kind::Video,
            Format::Gif | Format::PngSequence => Kind::Animation,
            Format::Png | Format::Jpg => Kind::Picture,
            Format::Wav | Format::Mp3 | Format::M4a => Kind::Audio,
        }
    }

    /// Whether the format has a quality setting.
    pub fn has_quality(self) -> bool {
        !matches!(self, Format::PngSequence | Format::Png | Format::Wav | Format::Gif)
    }

    /// Whether an audio bitrate applies.
    pub fn has_bitrate(self) -> bool {
        matches!(self, Format::Mp4 | Format::Mp4Hevc | Format::Webm | Format::Mp3 | Format::M4a)
    }

    /// Whether the format can carry an alpha channel (transparent background).
    pub fn has_alpha(self) -> bool {
        matches!(self, Format::Png | Format::PngSequence | Format::Gif | Format::Webm | Format::MovProres)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    #[default]
    High,
    Medium,
    /// Smallest file.
    Small,
}

impl Quality {
    pub const ALL: [Quality; 3] = [Quality::High, Quality::Medium, Quality::Small];

    pub fn label(self) -> &'static str {
        match self {
            Quality::High => "High",
            Quality::Medium => "Medium",
            Quality::Small => "Small file",
        }
    }

    fn pick<T>(self, high: T, medium: T, small: T) -> T {
        match self {
            Quality::High => high,
            Quality::Medium => medium,
            Quality::Small => small,
        }
    }
}

/// How to export. Unset sizes and rates follow the sequence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub format: Format,
    /// Output height in pixels; the width keeps the sequence's shape. None = sequence size.
    pub height: Option<u32>,
    /// Frames per second. None = the sequence's rate.
    pub fps: Option<f64>,
    pub quality: Quality,
    /// Include the sound (video formats).
    pub audio: bool,
    /// Sound bitrate in kbit/s (AAC, MP3, Opus).
    pub audio_kbps: u32,
    /// Animation only: export with a transparent background instead of the paper/texture/picture.
    #[serde(default)]
    pub transparent: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { format: Format::Mp4, height: None, fps: None, quality: Quality::High, audio: true, audio_kbps: 192, transparent: false }
    }
}

/// Output heights offered (the width follows the sequence's shape).
pub const HEIGHTS: [u32; 6] = [2160, 1440, 1080, 720, 480, 360];
/// Frame rates offered.
pub const RATES: [f64; 8] = [12.0, 15.0, 24.0, 25.0, 30.0, 50.0, 60.0, 120.0];
/// Sound bitrates offered.
pub const BITRATES: [u32; 5] = [96, 128, 192, 256, 320];

impl Settings {
    pub fn check(&self) -> Result<(), String> {
        if let Some(h) = self.height
            && !(16..=4320).contains(&h)
        {
            return Err("height must be 16 to 4320 pixels".into());
        }
        if let Some(f) = self.fps
            && !(1.0..=120.0).contains(&f)
        {
            return Err("fps must be 1 to 120".into());
        }
        if !(32..=512).contains(&self.audio_kbps) {
            return Err("audio_kbps must be 32 to 512".into());
        }
        if self.transparent && !self.format.has_alpha() {
            return Err(format!("{} doesn't support a transparent background (use PNG, PNG sequence, GIF, WebM, or MOV)", self.format.label()));
        }
        Ok(())
    }

    /// Output size for a sequence of `w`×`h` (even numbers, which video codecs need).
    pub fn size(&self, w: u32, h: u32) -> (u32, u32) {
        let even = |v: f64| ((v / 2.0).round() as u32 * 2).max(2);
        match self.height {
            Some(oh) if oh != h => (even(w as f64 * oh as f64 / h as f64), even(oh as f64)),
            _ => (even(w as f64), even(h as f64)),
        }
    }

    pub fn rate(&self, seq: FrameRate) -> f64 {
        self.fps.unwrap_or(seq.as_f64())
    }

    /// Whether the export will carry sound.
    pub fn wants_audio(&self) -> bool {
        match self.format.kind() {
            Kind::Video => self.audio,
            Kind::Audio => true,
            Kind::Animation | Kind::Picture => false,
        }
    }
}

/// Ready-made settings for common uses.
pub fn presets() -> Vec<(&'static str, Settings)> {
    let s = Settings::default();
    vec![
        ("YouTube 1080p", Settings { height: Some(1080), ..s.clone() }),
        ("YouTube 4K", Settings { height: Some(2160), audio_kbps: 320, ..s.clone() }),
        ("Small file 720p", Settings { height: Some(720), quality: Quality::Small, audio_kbps: 128, ..s.clone() }),
        ("Master · ProRes", Settings { format: Format::MovProres, ..s.clone() }),
        ("Web · WebM", Settings { format: Format::Webm, height: Some(1080), quality: Quality::Medium, audio_kbps: 160, ..s.clone() }),
        ("GIF 480p", Settings { format: Format::Gif, height: Some(480), fps: Some(15.0), ..s.clone() }),
        ("PNG sequence", Settings { format: Format::PngSequence, ..s.clone() }),
        ("Frame · PNG", Settings { format: Format::Png, ..s.clone() }),
        ("Audio · MP3", Settings { format: Format::Mp3, audio_kbps: 320, ..s.clone() }),
        ("Audio · WAV", Settings { format: Format::Wav, ..s.clone() }),
    ]
}

/// `path` with the format's extension.
pub fn with_ext(path: &Path, f: Format) -> PathBuf {
    path.with_extension(f.ext())
}

/// Where a PNG sequence's frames go: `dir/name_00001.png`, ... for `dir/name.png`.
pub fn sequence_pattern(path: &Path) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "frame".into());
    path.with_file_name(format!("{stem}_%05d.png"))
}

/// Raw pictures piped to FFmpeg's stdin.
#[derive(Debug, Clone)]
pub struct Pictures {
    pub width: u32,
    pub height: u32,
    pub rate: FrameRate,
    /// "bgra" or "rgba".
    pub pix_fmt: String,
}

/// FFmpeg arguments that write `out` in `s`'s format: from `pictures` on stdin (all but
/// audio formats) plus the `audio` parts (mixed), `secs` long.
pub fn ffmpeg_args(out: &Path, s: &Settings, pictures: Option<&Pictures>, audio: &[AudioPart], secs: f64) -> Vec<String> {
    let f = s.format;
    let mut a: Vec<String> = ["-hide_banner", "-loglevel", "error", "-y"].map(String::from).to_vec();
    let push = |a: &mut Vec<String>, xs: &[&str]| a.extend(xs.iter().map(|x| x.to_string()));
    let mut next_input = 0;
    if let Some(p) = pictures {
        let size = format!("{}x{}", p.width, p.height);
        let rate = format!("{}/{}", p.rate.num, p.rate.den);
        push(&mut a, &["-f", "rawvideo", "-pix_fmt", &p.pix_fmt, "-s", &size, "-framerate", &rate, "-i", "-"]);
        next_input = 1;
    }
    let audio: &[AudioPart] = if s.wants_audio() { audio } else { &[] };
    // Audio-only files are as long as the range: mix over silence of that length.
    let base = (f.kind() == Kind::Audio).then(|| {
        push(&mut a, &["-f", "lavfi", "-t", &format!("{secs:.4}"), "-i", "anullsrc=r=48000:cl=stereo"]);
        next_input += 1;
        next_input - 1
    });
    let first_part = next_input;
    for p in audio {
        push(&mut a, &["-ss", &format!("{:.4}", p.source_secs.max(0.0)), "-t", &format!("{:.4}", p.secs), "-i"]);
        // Media saved inside a .hls is read from its byte range there.
        a.push(halos_media::packed::ffmpeg_input(&p.path));
    }

    let mut graph: Vec<String> = Vec::new();
    if let Some(p) = pictures {
        let (w, h) = s.size(p.width, p.height);
        let mut chain: Vec<String> = Vec::new();
        if (w, h) != (p.width, p.height) {
            chain.push(format!("scale={w}:{h}:flags=lanczos"));
        }
        if let Some(fps) = s.fps
            && (fps - p.rate.as_f64()).abs() > 1e-3
        {
            chain.push(format!("fps={fps}"));
        }
        if f == Format::Gif {
            if s.transparent {
                chain.push("format=rgba,split[g0][g1];[g0]palettegen=stats_mode=diff:reserve_transparent=1[gp];[g1][gp]paletteuse=dither=sierra2_4a".into());
            } else {
                chain.push("split[g0][g1];[g0]palettegen=stats_mode=diff[gp];[g1][gp]paletteuse=dither=sierra2_4a".into());
            }
        }
        if chain.is_empty() {
            chain.push("null".into());
        }
        graph.push(format!("[0:v]{}[vout]", chain.join(",")));
    }
    let mixed = base.is_some() || !audio.is_empty();
    if mixed {
        let mut ins = String::new();
        if let Some(b) = base {
            ins.push_str(&format!("[{b}:a]"));
        }
        for (i, p) in audio.iter().enumerate() {
            // Speed: atempo takes 0.5..2 per stage, so chain stages for other speeds.
            let mut tempo = String::new();
            let mut sp = p.speed as f64 / 100.0;
            if (sp - 1.0).abs() > 1e-3 {
                while sp > 2.0 {
                    tempo.push_str("atempo=2,");
                    sp /= 2.0;
                }
                while sp < 0.5 {
                    tempo.push_str("atempo=0.5,");
                    sp /= 0.5;
                }
                tempo.push_str(&format!("atempo={sp:.4},"));
            }
            let fx = if p.filter.is_empty() { String::new() } else { format!("{},", p.filter) };
            graph.push(format!("[{}:a]aresample=48000,{fx}{},{tempo}adelay=delays={}S:all=1[a{i}]", first_part + i, p.volume_filter(), (p.delay_ms * 48.0).round() as u64));
            ins.push_str(&format!("[a{i}]"));
        }
        let n = audio.len() + base.is_some() as usize;
        // With pictures the video sets the length; alone, the silent base does.
        let tail = if pictures.is_some() { "duration=longest,apad" } else { "duration=first" };
        graph.push(format!("{ins}amix=inputs={n}:normalize=0:{tail}[aout]"));
    }
    if !graph.is_empty() {
        push(&mut a, &["-filter_complex", &graph.join(";")]);
    }
    if pictures.is_some() {
        push(&mut a, &["-map", "[vout]"]);
    }
    if mixed {
        push(&mut a, &["-map", "[aout]"]);
    }

    let q = s.quality;
    let kbps = format!("{}k", s.audio_kbps);
    match f {
        Format::Mp4 => push(&mut a, &["-c:v", "libx264", "-preset", "medium", "-crf", q.pick("16", "21", "27"), "-pix_fmt", "yuv420p", "-movflags", "+faststart"]),
        Format::Mp4Hevc => push(&mut a, &["-c:v", "libx265", "-preset", "medium", "-crf", q.pick("18", "24", "30"), "-pix_fmt", "yuv420p", "-tag:v", "hvc1", "-x265-params", "log-level=error", "-movflags", "+faststart"]),
        Format::MovProres => {
            if s.transparent {
                push(&mut a, &["-c:v", "prores_ks", "-profile:v", "4", "-pix_fmt", "yuva444p10le", "-vendor", "apl0"]);
            } else {
                push(&mut a, &["-c:v", "prores_ks", "-profile:v", q.pick("3", "2", "1"), "-pix_fmt", "yuv422p10le", "-vendor", "apl0"]);
            }
        }
        Format::Webm => push(&mut a, &["-c:v", "libvpx-vp9", "-crf", q.pick("24", "32", "40"), "-b:v", "0", "-row-mt", "1", "-deadline", "good", "-cpu-used", "4", "-pix_fmt", if s.transparent { "yuva420p" } else { "yuv420p" }]),
        Format::Gif => push(&mut a, &["-loop", "0"]),
        Format::PngSequence => push(&mut a, &["-c:v", "png", "-start_number", "1"]),
        Format::Png => push(&mut a, &["-frames:v", "1", "-c:v", "png", "-update", "1"]),
        Format::Jpg => push(&mut a, &["-frames:v", "1", "-q:v", q.pick("2", "4", "7"), "-update", "1"]),
        Format::Wav | Format::Mp3 | Format::M4a => {}
    }
    if mixed {
        match f {
            Format::Mp4 | Format::Mp4Hevc | Format::M4a => push(&mut a, &["-c:a", "aac", "-b:a", &kbps]),
            Format::Webm => push(&mut a, &["-c:a", "libopus", "-b:a", &kbps]),
            Format::MovProres | Format::Wav => push(&mut a, &["-c:a", "pcm_s16le", "-ar", "48000"]),
            Format::Mp3 => push(&mut a, &["-c:a", "libmp3lame", "-b:a", &kbps]),
            _ => {}
        }
        if pictures.is_some() {
            a.push("-shortest".into());
        }
    }
    let out = if f == Format::PngSequence { sequence_pattern(out) } else { out.to_path_buf() };
    a.push(out.to_string_lossy().into_owned());
    a
}

/// Writes an audio-only format (no pictures needed, so this runs without the app).
pub fn export_audio(out: &Path, s: &Settings, audio: &[AudioPart], secs: f64) -> Result<(), String> {
    if s.format.kind() != Kind::Audio {
        return Err(format!("{} has pictures: export it from the Halos app", s.format.label()));
    }
    if audio.is_empty() {
        return Err("nothing to hear: there are no audio clips in the range".into());
    }
    if !halos_media::ffmpeg::available() {
        return Err("FFmpeg wasn't found".into());
    }
    let mut child = halos_media::ffmpeg::command("ffmpeg")
        .args(ffmpeg_args(out, s, None, audio, secs))
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("couldn't start FFmpeg: {e}"))?;
    let mut log = String::new();
    if let Some(e) = child.stderr.as_mut() {
        let _ = e.read_to_string(&mut log);
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if status.success() { Ok(()) } else { Err(failure(&log, None)) }
}

/// A short reason from FFmpeg's error log: its first and last lines.
pub fn failure(log: &str, fallback: Option<String>) -> String {
    let lines: Vec<&str> = log.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let why = match lines.as_slice() {
        [] => fallback.unwrap_or_else(|| "unknown error".into()),
        [one] => one.to_string(),
        [first, .., last] => format!("{first} ({last})"),
    };
    format!("FFmpeg failed: {why}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part() -> AudioPart {
        AudioPart { path: "a.wav".into(), source_secs: 0.0, secs: 2.0, delay_ms: 500.0, volume_db: -3.0, speed: 100.0, ..Default::default() }
    }

    fn pics() -> Pictures {
        Pictures { width: 1920, height: 1080, rate: FrameRate::FPS_30, pix_fmt: "bgra".into() }
    }

    fn args(s: &Settings, p: Option<&Pictures>, audio: &[AudioPart]) -> String {
        ffmpeg_args(Path::new("out.x"), s, p, audio, 4.0).join(" ")
    }

    #[test]
    fn every_format_gets_its_encoder() {
        let a = [part()];
        for f in Format::ALL {
            let s = Settings { format: f, ..Default::default() };
            let p = (f.kind() != Kind::Audio).then(pics);
            let x = args(&s, p.as_ref(), &a);
            let want = match f {
                Format::Mp4 => "libx264",
                Format::Mp4Hevc => "libx265",
                Format::MovProres => "prores_ks",
                Format::Webm => "libvpx-vp9",
                Format::Gif => "palettegen",
                Format::PngSequence => "out_%05d.png",
                Format::Png => "-frames:v 1 -c:v png",
                Format::Jpg => "-frames:v 1 -q:v 2",
                Format::Wav => "pcm_s16le",
                Format::Mp3 => "libmp3lame",
                Format::M4a => "-c:a aac",
            };
            assert!(x.contains(want), "{f:?}: {x}");
            // Sound only where the format holds sound.
            assert_eq!(x.contains("[aout]"), s.wants_audio(), "{f:?}: {x}");
            assert_eq!(Format::from_id(f.id()), Some(f));
        }
    }

    #[test]
    fn video_mixes_sound_and_scales() {
        let s = Settings { height: Some(720), fps: Some(60.0), ..Default::default() };
        let x = args(&s, Some(&pics()), &[part(), part()]);
        assert!(x.contains("-pix_fmt bgra -s 1920x1080 -framerate 30/1 -i -"), "{x}");
        assert!(x.contains("[0:v]scale=1280:720:flags=lanczos,fps=60[vout]"), "{x}");
        assert!(x.contains("adelay=delays=24000S:all=1[a0]") && x.contains("[a0][a1]amix=inputs=2:normalize=0:duration=longest"), "{x}");
        assert!(x.contains("-b:a 192k") && x.contains("-shortest"), "{x}");
        // Sound off: no mixing at all.
        let x = args(&Settings { audio: false, ..Default::default() }, Some(&pics()), &[part()]);
        assert!(!x.contains("amix") && !x.contains("a.wav"), "{x}");
        // Quality picks the encoder's level.
        assert!(args(&Settings { quality: Quality::Small, ..Default::default() }, Some(&pics()), &[]).contains("-crf 27"));
    }

    #[test]
    fn audio_files_last_the_whole_range() {
        let x = args(&Settings { format: Format::Mp3, audio_kbps: 320, ..Default::default() }, None, &[part()]);
        assert!(x.contains("-t 4.0000 -i anullsrc=r=48000:cl=stereo") && x.contains("[0:a][a0]amix=inputs=2:normalize=0:duration=first"), "{x}");
        assert!(x.contains("[1:a]aresample") && x.contains("-b:a 320k") && !x.contains("-shortest") && !x.contains("rawvideo"), "{x}");
    }

    /// Runs FFmpeg for real: every format writes a file from a few generated frames and a
    /// tone (skipped without FFmpeg).
    #[test]
    fn every_format_really_encodes() {
        use std::io::Write;
        if !halos_media::ffmpeg::available() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("halos-export-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("tone.wav");
        halos_audio::tone_wav(&wav, 1.0, 0.3);
        let tone = AudioPart { path: wav.to_string_lossy().into_owned(), source_secs: 0.0, secs: 1.0, delay_ms: 0.0, volume_db: 0.0, speed: 100.0, ..Default::default() };
        let p = Pictures { width: 64, height: 36, rate: FrameRate::FPS_30, pix_fmt: "bgra".into() };
        let frames = 6;
        for f in Format::ALL {
            let s = Settings { format: f, height: Some(32), ..Default::default() };
            let out = dir.join(format!("out_{}.{}", f.id(), f.ext()));
            let pics = (f.kind() != Kind::Audio).then_some(&p);
            let mut child = halos_media::ffmpeg::command("ffmpeg")
                .args(ffmpeg_args(&out, &s, pics, std::slice::from_ref(&tone), frames as f64 / 30.0))
                .stdin(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let mut stdin = child.stdin.take().unwrap();
            if pics.is_some() {
                for i in 0..frames {
                    let px: Vec<u8> = (0..64 * 36).flat_map(|k| [(k % 64 * 4) as u8, (i * 40) as u8, 128, 255]).collect();
                    stdin.write_all(&px).unwrap();
                }
            }
            drop(stdin);
            let o = child.wait_with_output().unwrap();
            assert!(o.status.success(), "{f:?}: {}", String::from_utf8_lossy(&o.stderr));
            let written = if f == Format::PngSequence { dir.join(format!("out_{}_00001.png", f.id())) } else { out };
            assert!(std::fs::metadata(&written).map(|m| m.len() > 0).unwrap_or(false), "{f:?}: nothing at {}", written.display());
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn sizes_keep_the_shape_and_settings_parse() {
        let s = Settings { height: Some(720), ..Default::default() };
        assert_eq!(s.size(1920, 1080), (1280, 720));
        assert_eq!(s.size(1080, 1920), (406, 720));
        assert_eq!(Settings::default().size(1921, 1081), (1922, 1082));
        let s: Settings = serde_json::from_value(serde_json::json!({ "format": "webm", "height": 480, "quality": "small" })).unwrap();
        assert_eq!((s.format, s.height, s.quality, s.audio), (Format::Webm, Some(480), Quality::Small, true));
        assert!(serde_json::from_value::<Settings>(serde_json::json!({ "colour": 1 })).is_err());
        assert!(Settings { fps: Some(500.0), ..Default::default() }.check().is_err());
        for (name, p) in presets() {
            p.check().unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        assert_eq!(sequence_pattern(Path::new("C:/out/shot.png")), Path::new("C:/out/shot_%05d.png"));
        assert!(Settings { format: Format::Mp4, transparent: true, ..Default::default() }.check().is_err());
        assert!(Settings { format: Format::Png, transparent: true, ..Default::default() }.check().is_ok());
    }

    #[test]
    fn transparent_formats_keep_alpha() {
        use std::io::Write;
        if !halos_media::ffmpeg::available() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("halos-export-alpha-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = Pictures { width: 32, height: 32, rate: FrameRate::FPS_24, pix_fmt: "rgba".into() };
        // Top half transparent (alpha=0), bottom half opaque red.
        let frame: Vec<u8> = (0..32 * 32).flat_map(|i| if i / 32 < 16 { [0, 0, 0, 0] } else { [220, 40, 40, 255] }).collect();
        for f in [Format::Png, Format::Gif, Format::Webm, Format::MovProres] {
            let s = Settings { format: f, transparent: true, ..Default::default() };
            let out = dir.join(format!("alpha_{}.{}", f.id(), f.ext()));
            let mut child = halos_media::ffmpeg::command("ffmpeg")
                .args(ffmpeg_args(&out, &s, Some(&p), &[], 0.1))
                .stdin(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let mut stdin = child.stdin.take().unwrap();
            for _ in 0..2 {
                stdin.write_all(&frame).unwrap();
            }
            drop(stdin);
            let o = child.wait_with_output().unwrap();
            assert!(o.status.success(), "{f:?}: {}", String::from_utf8_lossy(&o.stderr));
            if f == Format::Png {
                let img = halos_media::decode::load_image(&out.to_string_lossy()).unwrap();
                assert_eq!(img.get_pixel(8, 4).0[3], 0, "top half stays transparent in PNG");
                assert_eq!(img.get_pixel(8, 24).0[3], 255, "bottom half stays opaque in PNG");
            }
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
