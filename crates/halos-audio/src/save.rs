//! Saves the sound edit: the mix, every track on its own, chapters, in any usual format,
//! as loud as it should be, with its name and picture. FFmpeg writes the files.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use halos_core::sound::{MarkKind, SoundEdit, SoundMark};

use crate::derive::Media;
use crate::filters::{RATE, S, amp};
use crate::fx::{Fx, Limiter};
use crate::measure::{Meter, Work, render};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    Mix,
    /// One file for each track.
    Tracks,
    /// One file for each chapter and region.
    Chapters,
}

pub struct Format {
    pub name: &'static str,
    pub about: &'static str,
    pub ext: &'static str,
}

pub const FORMATS: [Format; 6] = [
    Format { name: "WAV", about: "Full quality, big", ext: "wav" },
    Format { name: "FLAC", about: "Full quality, half the size", ext: "flac" },
    Format { name: "MP3", about: "Plays everywhere", ext: "mp3" },
    Format { name: "M4A", about: "Smaller, for Apple and video", ext: "m4a" },
    Format { name: "OGG", about: "Small and free, for games", ext: "ogg" },
    Format { name: "OPUS", about: "Smallest, for calls and web", ext: "opus" },
];
pub const RATES: [(&str, u32); 4] = [("44.1 kHz", 44100), ("48 kHz", 48000), ("96 kHz", 96000), ("192 kHz", 192000)];
pub const BITS: [(&str, u32); 3] = [("16-bit", 16), ("24-bit", 24), ("32-bit", 32)];
pub const KBPS: [(&str, u32); 5] = [("96 kbps", 96), ("128 kbps", 128), ("192 kbps", 192), ("256 kbps", 256), ("320 kbps", 320)];

pub fn format_named(name: &str) -> Option<usize> {
    let n = name.trim().trim_start_matches('.');
    FORMATS.iter().position(|f| f.name.eq_ignore_ascii_case(n) || f.ext.eq_ignore_ascii_case(n))
}

#[derive(Clone, Debug)]
pub struct Save {
    pub what: What,
    /// Only from the one second to the other.
    pub range: Option<(f64, f64)>,
    /// Its place in [`FORMATS`].
    pub format: usize,
    pub rate: u32,
    pub bits: u32,
    pub kbps: u32,
    /// How loud it should be, in LUFS.
    pub loudness: Option<f32>,
    pub title: String,
    pub by: String,
    pub album: String,
    pub cover: Option<PathBuf>,
    /// Players show the chapters.
    pub chapters: bool,
}

impl Default for Save {
    fn default() -> Self {
        Save { what: What::Mix, range: None, format: 0, rate: 48000, bits: 24, kbps: 192, loudness: None, title: String::new(), by: String::new(), album: String::new(), cover: None, chapters: true }
    }
}

/// A file that was saved, and how loud it became.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub path: PathBuf,
    pub secs: f64,
    pub lufs: f32,
    pub peak: f32,
}

/// Highest peak a file matched to a loudness may have, in dB.
const TOP: f32 = -1.0;

/// A name that can be a file.
pub fn file_name(name: &str) -> String {
    let n: String = name.chars().map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { '-' } else { c }).collect();
    let n = n.trim().trim_end_matches('.').to_string();
    if n.is_empty() { "Sound".into() } else { n.chars().take(100).collect() }
}

/// Saves `doc` to `path` (its extension is put right). More than one file go beside it,
/// with their own names.
pub fn save(doc: &SoundEdit, files: &Media, path: &Path, s: &Save, work: &Work) -> Result<Vec<Saved>, String> {
    if doc.tracks.iter().all(|t| t.sounds.is_empty()) {
        return Err("There is nothing to save yet".into());
    }
    let ext = FORMATS[s.format.min(5)].ext;
    let main = path.with_extension(ext);
    let stem = path.file_stem().map_or("Sound".into(), |s| s.to_string_lossy().into_owned());
    let beside = |name: &str| path.with_file_name(format!("{stem} - {}.{ext}", file_name(name)));
    let mut jobs: Vec<(PathBuf, SoundEdit, Option<(f64, f64)>, String)> = Vec::new();
    match s.what {
        What::Mix => jobs.push((main, doc.clone(), s.range, s.title.clone())),
        What::Tracks => {
            // All as long as the whole, so they line up again elsewhere.
            let all = s.range.unwrap_or((0.0, doc.length()));
            for (i, t) in doc.tracks.iter().enumerate() {
                if t.sounds.is_empty() || !doc.heard(i) {
                    continue;
                }
                let mut d = doc.clone();
                d.tracks.iter_mut().for_each(|x| x.solo = false);
                // Its shared effects come along; the finishing of the mix doesn't.
                for (k, x) in d.tracks.iter_mut().enumerate() {
                    if k != i && Some(x.id) != t.into {
                        x.volume = -120.0;
                        x.lines.clear();
                        x.sends.iter_mut().for_each(|v| *v = 0.0);
                    }
                }
                d.master = halos_core::sound::Master { volume: 0.0, effects: Vec::new() };
                jobs.push((beside(&t.name), d, Some(all), t.name.clone()));
            }
        }
        What::Chapters => {
            let end = doc.length();
            let marks: Vec<&SoundMark> = doc.marks.iter().filter(|m| m.kind != MarkKind::Marker).collect();
            for m in &marks {
                let to = match m.kind {
                    MarkKind::Region => m.at + m.len,
                    _ => marks.iter().filter(|n| n.kind == MarkKind::Chapter && n.at > m.at).map(|n| n.at).fold(end, f64::min),
                };
                if to - m.at > 0.05 {
                    jobs.push((beside(&m.name), doc.clone(), Some((m.at, to)), m.name.clone()));
                }
            }
            if jobs.is_empty() {
                return Err("Add chapters or regions first".into());
            }
        }
    }
    // The same name twice would write over the first.
    for i in 1..jobs.len() {
        let mut n = 2;
        while jobs[..i].iter().any(|j| j.0 == jobs[i].0) {
            jobs[i].0 = beside(&format!("{} {n}", jobs[i].3));
            n += 1;
        }
    }
    let n = jobs.len();
    let mut out = Vec::new();
    for (i, (path, d, range, title)) in jobs.into_iter().enumerate() {
        let s = Save { title, ..s.clone() };
        let step = |v: f64| work.at((i as f64 + v) / n as f64);
        out.push(one(&d, files, &path, range, &s, &step)?);
    }
    Ok(out)
}

fn one(doc: &SoundEdit, files: &Media, path: &Path, range: Option<(f64, f64)>, s: &Save, step: &dyn Fn(f64) -> Result<(), String>) -> Result<Saved, String> {
    // First into a file of its own, listening: only then it is known how loud it is.
    let tmp = std::env::temp_dir().join(format!("halos-save-{}-{}.f32", std::process::id(), halos_core::Id::new().0));
    let clean = Clean(tmp.clone());
    let io = |e: std::io::Error| format!("the disk is full? {e}");
    let mut f = std::io::BufWriter::with_capacity(1 << 18, std::fs::File::create(&tmp).map_err(io)?);
    let mut m = Meter::default();
    let inner = Work::default();
    render(doc, files, range, &inner, |x| {
        step(inner.progress.get() as f64 * 0.7)?;
        m.hear(x);
        x.as_flattened().iter().try_for_each(|v| f.write_all(&v.to_le_bytes())).map_err(io)
    })?;
    f.flush().map_err(io)?;
    drop(f);
    let was = m.done();
    let frames = (was.secs * RATE as f64).round() as u64;
    // As loud as asked, its peaks held under the top. Holding them takes some loudness away,
    // so it is measured again and brought there.
    let mut gain = 0.0;
    if let Some(l) = s.loudness.filter(|_| was.lufs > -69.0) {
        gain = l - was.lufs;
        if was.peak + gain > TOP {
            gain = crate::measure::reach(l, gain, gain + 15.0, |g| {
                let mut m = Meter::default();
                loud(&tmp, frames, g, |x| {
                    m.hear(x);
                    step(0.75)
                })?;
                Ok(m.done().lufs)
            })?.0;
        }
    }
    let mut cmd = command(doc, path, range, s, was.secs);
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("FFmpeg can't be started: {e}"))?;
    let mut err = child.stderr.take();
    let said = std::thread::spawn(move || {
        let mut t = String::new();
        let _ = err.as_mut().map(|e| e.read_to_string(&mut t));
        t
    });
    let mut stdin = std::io::BufWriter::with_capacity(1 << 17, child.stdin.take().ok_or("FFmpeg doesn't listen")?);
    let mut now = Meter::default();
    let (mut done, mut broke) = (0u64, false);
    let mut write = |x: &[S]| {
        now.hear(x);
        done += x.len() as u64;
        broke |= x.as_flattened().iter().try_for_each(|v| stdin.write_all(&v.to_le_bytes())).is_err();
        if broke { Err("FFmpeg stopped".to_string()) } else { step(0.8 + 0.2 * done as f64 / frames.max(1) as f64) }
    };
    let went = if s.loudness.is_some() { loud(&tmp, frames, gain, &mut write) } else { loud(&tmp, frames, f32::NAN, &mut write) };
    drop(stdin);
    drop(clean);
    if went.is_err() && !broke {
        let _ = child.kill();
    }
    let ok = child.wait().is_ok_and(|s| s.success());
    let said = said.join().unwrap_or_default();
    if let Err(e) = went.and_then(|()| if ok { Ok(()) } else { Err(String::new()) }) {
        let _ = std::fs::remove_file(path);
        let why = said.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("").to_string();
        return Err(if e == "Stopped" { e } else { format!("{} can't be saved: {}", path.display(), if why.is_empty() { e } else { why }) });
    }
    let n = now.done();
    Ok(Saved { path: path.into(), secs: n.secs, lufs: n.lufs, peak: n.peak })
}

struct Clean(PathBuf);

impl Drop for Clean {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Reads the kept mix again, `gain` dB louder and under the top (NaN: as it is).
fn loud(tmp: &Path, frames: u64, gain: f32, mut out: impl FnMut(&[S]) -> Result<(), String>) -> Result<(), String> {
    let mut f = std::io::BufReader::with_capacity(1 << 18, std::fs::File::open(tmp).map_err(|e| e.to_string())?);
    let as_is = gain.is_nan();
    // A little under: what is between the samples stays under too.
    let mut lim = Limiter::at(TOP - 0.3);
    let late = if as_is { 0 } else { lim.delay() };
    let g = if as_is { 1.0 } else { amp(gain) };
    let mut b = vec![0u8; 4096 * 8];
    let mut buf: Vec<S> = Vec::new();
    let (mut at, mut skip) = (0u64, late);
    while at < frames + late as u64 {
        let n = (frames + late as u64 - at).min(4096) as usize;
        let have = (frames.saturating_sub(at)).min(n as u64) as usize;
        f.read_exact(&mut b[..have * 8]).map_err(|e| e.to_string())?;
        buf.clear();
        buf.extend(b[..have * 8].as_chunks::<8>().0.iter().map(|c| [f32::from_le_bytes([c[0], c[1], c[2], c[3]]) * g, f32::from_le_bytes([c[4], c[5], c[6], c[7]]) * g]));
        buf.resize(n, [0.0; 2]);
        if !as_is {
            lim.run(at as i64, &mut buf);
        }
        let k = skip.min(n);
        skip -= k;
        at += n as u64;
        if k < n {
            out(&buf[k..])?;
        }
    }
    Ok(())
}

fn command(doc: &SoundEdit, path: &Path, range: Option<(f64, f64)>, s: &Save, secs: f64) -> std::process::Command {
    let mut c = halos_media::ffmpeg::command("ffmpeg");
    let form = FORMATS[s.format.min(5)].ext;
    c.args(["-y", "-v", "error", "-f", "f32le", "-ar", "48000", "-ac", "2", "-i", "pipe:0"]);
    let mut inputs = 1;
    // OGG and OPUS keep pictures another way, which FFmpeg can't write from here.
    let cover = s.cover.as_ref().filter(|_| matches!(form, "mp3" | "m4a" | "flac"));
    if let Some(p) = cover {
        c.arg("-i").arg(p);
        inputs += 1;
    }
    // Chapters come from a small text file FFmpeg reads.
    let (a, b) = range.unwrap_or((0.0, secs));
    let marks: Vec<&SoundMark> = doc.marks.iter().filter(|m| m.kind == MarkKind::Chapter && m.at < b - 0.05 && s.chapters && s.what == What::Mix).collect();
    if !marks.is_empty() {
        let mut t = String::from(";FFMETADATA1\n");
        for (i, m) in marks.iter().enumerate() {
            let end = marks.get(i + 1).map_or(b, |n| n.at);
            if end <= a {
                continue;
            }
            let name: String = m.name.chars().flat_map(|c| if "=;#\\".contains(c) { vec!['\\', c] } else { vec![c] }).filter(|c| *c != '\n').collect();
            t += &format!("[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={name}\n", ((m.at - a).max(0.0) * 1000.0) as i64, ((end - a) * 1000.0) as i64);
        }
        // In the command itself, so no file has to be kept until it is read.
        c.args(["-f", "ffmetadata", "-i"]).arg(format!("data:text/plain;base64,{}", base64(t.as_bytes())));
        if form == "ogg" {
            // Vorbis files have them among their other notes.
            for (i, m) in marks.iter().enumerate() {
                let t = (m.at - a).max(0.0);
                let (h, min) = ((t / 3600.0) as u32, (t / 60.0) as u32 % 60);
                c.arg("-metadata").arg(format!("CHAPTER{i:03}={h:02}:{min:02}:{:06.3}", t % 60.0));
                c.arg("-metadata").arg(format!("CHAPTER{i:03}NAME={}", m.name));
            }
        }
        c.args(["-map_metadata", &inputs.to_string(), "-map_chapters", &inputs.to_string()]);
    }
    c.args(["-map", "0:a"]);
    if cover.is_some() {
        c.args(["-map", "1:v", "-c:v", "mjpeg", "-vf", "scale='min(1400,iw)':-2", "-disposition:v", "attached_pic"]);
    }
    for (k, v) in [("title", &s.title), ("artist", &s.by), ("album", &s.album)] {
        if !v.is_empty() {
            c.arg("-metadata").arg(format!("{k}={v}"));
        }
    }
    // MP3, Opus and Vorbis can't go as high as the others.
    let rate = match form {
        "opus" => 48000,
        "mp3" | "ogg" => s.rate.min(48000),
        "m4a" => s.rate.min(96000),
        _ => s.rate,
    };
    let to = |fmt: &str, dither: bool| format!("aresample={rate}:resampler=swr:filter_size=64:phase_shift=10:cutoff=0.975:osf={fmt}{}", if dither { ":dither_method=triangular" } else { "" });
    let kb = format!("{}k", s.kbps);
    match form {
        "wav" => {
            let (codec, fmt) = match s.bits {
                16 => ("pcm_s16le", "s16"),
                32 => ("pcm_f32le", "flt"),
                _ => ("pcm_s24le", "s32"),
            };
            c.args(["-af", &to(fmt, s.bits == 16), "-c:a", codec, "-rf64", "auto"]);
        }
        "flac" => {
            c.args(["-af", &to(if s.bits == 16 { "s16" } else { "s32" }, s.bits == 16), "-c:a", "flac", "-compression_level", "8"]);
            if s.bits != 16 {
                c.args(["-bits_per_raw_sample", "24"]);
            }
        }
        "mp3" => {
            c.args(["-af", &to("fltp", false), "-c:a", "libmp3lame", "-compression_level", "0", "-b:a", &kb, "-id3v2_version", "3"]);
        }
        "m4a" => {
            c.args(["-af", &to("fltp", false), "-c:a", "aac", "-b:a", &kb, "-movflags", "+faststart"]);
        }
        "ogg" => {
            c.args(["-af", &to("fltp", false), "-c:a", "libvorbis", "-b:a", &kb]);
        }
        _ => {
            c.args(["-af", &to("flt", false), "-c:a", "libopus", "-b:a", &kb]);
        }
    }
    c.arg(path);
    c
}

fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    b.chunks(3)
        .flat_map(|c| {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            (0..4).map(move |i| if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcm::{as_file, store};
    use crate::repair::tests::talking;
    use halos_core::Id;
    use halos_core::sound::{Kind, Sound};

    fn made() -> (SoundEdit, Media, PathBuf) {
        let x = talking();
        let id = Id::new();
        let f = Media::from([(id, as_file(&x))]);
        let mut d = SoundEdit::default();
        for (n, at) in [("Voice", 0.0), ("Second", 2.0)] {
            let t = d.add_track(n, Kind::Voice);
            d.tracks[t].sounds.push(Sound::new(n, id, at, x.len() as f64 / RATE as f64));
        }
        d.tracks[1].volume = -12.0;
        d.add_mark(MarkKind::Chapter, 0.0, 0.0, Some("Start; here"));
        d.add_mark(MarkKind::Chapter, 5.0, 0.0, Some("The rest"));
        let dir = std::env::temp_dir().join(format!("halos-save-test-{}-{}", std::process::id(), Id::new().0));
        std::fs::create_dir_all(&dir).unwrap();
        (d, f, dir)
    }

    fn probe(p: &Path) -> String {
        let o = halos_media::ffmpeg::command("ffprobe").args(["-v", "error", "-show_format", "-show_streams", "-show_chapters"]).arg(p).stdout(Stdio::piped()).output().unwrap();
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    #[test]
    fn every_format_is_saved_as_loud_as_asked_with_its_name_and_picture() {
        let (d, f, dir) = made();
        let png = dir.join("cover.png");
        let o = halos_media::ffmpeg::command("ffmpeg").args(["-v", "error", "-f", "lavfi", "-i", "color=red:s=300x300", "-frames:v", "1"]).arg(&png).status().unwrap();
        assert!(o.success());
        std::thread::scope(|sc| {
            for (i, form) in FORMATS.iter().enumerate() {
                let (d, f, dir, png) = (&d, &f, &dir, &png);
                sc.spawn(move || {
                    let s = Save { format: i, loudness: Some(-14.0), rate: 44100, bits: 16, title: "My Show".into(), by: "Me".into(), album: "All".into(), cover: Some(png.clone()), ..Default::default() };
                    let out = save(d, f, &dir.join(form.name), &s, &Work::default()).unwrap_or_else(|e| panic!("{}: {e}", form.name));
                    let o = &out[0];
                    let t = probe(&o.path);
                    let back = store().media_now(&o.path.to_string_lossy()).unwrap();
                    println!("{}: {:.1} LUFS, {:.1} dB peak, {} bytes", form.name, back.heard.lufs, back.heard.peak, std::fs::metadata(&o.path).unwrap().len());
                    assert!((back.heard.lufs + 14.0).abs() < 0.4, "{}: {}", form.name, back.heard.lufs);
                    assert!(o.peak < -0.9 && back.heard.peak < 0.3, "{}: {} {}", form.name, o.peak, back.heard.peak);
                    assert!(t.contains("My Show") && t.contains(if form.ext == "opus" { "sample_rate=48000" } else { "sample_rate=44100" }), "{t}");
                    if form.ext != "wav" && form.ext != "flac" {
                        assert!(t.contains("Start; here") && t.contains("The rest"), "{}: {t}", form.name);
                    }
                    assert_eq!(t.contains("attached_pic=1"), matches!(form.ext, "mp3" | "m4a" | "flac"), "{}", form.name);
                });
            }
        });
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn saved_tracks_add_up_to_the_mix() {
        let (mut d, f, dir) = made();
        d.master.effects.clear();
        let raw = |what| Save { what, bits: 32, chapters: false, ..Default::default() };
        let all = save(&d, &f, &dir.join("All.wav"), &raw(What::Tracks), &Work::default()).unwrap();
        assert_eq!(all.len(), 2);
        assert!(all[0].path.ends_with("All - Voice.wav"));
        let mix = save(&d, &f, &dir.join("Mix"), &raw(What::Mix), &Work::default()).unwrap();
        let open = |p: &Path| store().media_now(&p.to_string_lossy()).unwrap();
        let (a, b, m) = (open(&all[0].path), open(&all[1].path), open(&mix[0].path));
        let n = 48000 * 6;
        let get = |p: &crate::pcm::Pcm| {
            let mut v = vec![[0.0; 2]; n];
            p.read(48000, &mut v);
            v
        };
        let (a, b, m) = (get(&a), get(&b), get(&m));
        let off = (0..n).map(|i| (a[i][0] + b[i][0] - m[i][0]).abs()).fold(0.0, f32::max);
        assert!(off < 1e-5, "{off}");
        let ch = save(&d, &f, &dir.join("Part"), &Save { what: What::Chapters, format: 1, ..Default::default() }, &Work::default()).unwrap();
        assert_eq!(ch.len(), 2);
        assert!((ch[0].secs - 5.0).abs() < 0.01 && ch[0].path.ends_with("Part - Start; here.flac"), "{ch:?}");
        let w = Work::default();
        w.stop();
        assert_eq!(save(&d, &f, &dir.join("No"), &raw(What::Mix), &w).unwrap_err(), "Stopped");
        assert!(!dir.join("No.wav").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
