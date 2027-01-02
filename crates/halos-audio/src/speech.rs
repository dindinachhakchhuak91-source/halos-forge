//! Text to voice and voice to text, on this computer only. Windows brings the voices and a
//! quick recognizer; Whisper (through FFmpeg) writes down speech best, once its model has
//! been downloaded.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use halos_core::sound::{Said, Word, sort_words};

use crate::filters::{Biquad, RATE, S, SR, amp, db, noise};
use crate::fx::{Chain, Changer, Curve, Fx, tone_curve};
use crate::measure::{Meter, Work};
use crate::pcm::{PEAK, Pcm};
use crate::pitch::{self, HOP, Shifter};
use crate::spectrum::{C, Stft};

// ---------------------------------------------------------------------------------
// Voices

/// Somebody who can read a text out loud.
#[derive(Clone, Debug, PartialEq)]
pub struct Speaker {
    pub name: String,
    pub about: String,
    /// The Windows voice it is made from.
    pub voice: String,
    /// Semitones: its pitch, and how big the speaker is.
    pub pitch: f32,
    pub body: f32,
}

pub const MOODS: [&str; 5] = ["Neutral", "Happy", "Serious", "Excited", "Whisper"];

/// The voices there are: what Windows has, and each once more as somebody else.
pub fn speakers() -> Vec<Speaker> {
    let have = os::voices();
    let mut out: Vec<Speaker> = Vec::new();
    for (name, lang, woman) in &have {
        let short = name.trim_start_matches("Microsoft ").to_string();
        let what = if *woman { "Woman" } else { "Man" };
        out.push(Speaker { name: short, about: format!("{what}, {lang}"), voice: name.clone(), pitch: 0.0, body: 0.0 });
    }
    // Names of their own, so they are easy to pick.
    for (base, name, about, pitch, body) in [("David", "Marcus", "Man, deep and slow", -2.6, -2.2), ("Zira", "Lina", "Woman, bright and young", 2.2, 1.6), ("Mark", "Theo", "Man, light", 2.0, 1.3), ("Zira", "Grace", "Woman, warm and low", -2.4, -1.4)] {
        if let Some(v) = have.iter().find(|v| v.0.contains(base)) {
            out.push(Speaker { name: name.into(), about: about.into(), voice: v.0.clone(), pitch, body });
        }
    }
    out
}

/// How somebody sounds, learned from their recordings.
#[derive(Clone, Debug, PartialEq)]
pub struct Learned {
    /// Their usual note.
    pub note: f32,
    pub tone: Vec<f32>,
}

/// Learns a voice from recordings of it. None if nobody talks in them.
pub fn learn(from: &[Arc<Pcm>]) -> Option<Learned> {
    let mut all = Vec::new();
    let mut tone = vec![0.0f32; crate::pcm::PRINT / 2 + 1];
    for p in from {
        // Three minutes of each say enough.
        all.extend(pitch::curve(|at, b| p.read(at, b), (p.frames as usize).min(RATE as usize * 180)).into_iter().filter(|v| *v > 0.0));
        let n: f32 = p.heard.tone.iter().sum::<f32>().max(1e-20);
        tone.iter_mut().zip(&p.heard.tone).for_each(|(t, h)| *t += h / n);
    }
    if all.len() < 100 {
        return None;
    }
    all.sort_by(f32::total_cmp);
    Some(Learned { note: all[all.len() / 2], tone })
}

/// The voice that is nearest to a learned one, and tuned towards it.
pub fn like(me: &Learned) -> Option<Speaker> {
    // What each Windows voice sounds like, listened to once.
    static USUAL: std::sync::OnceLock<Vec<(String, f32)>> = std::sync::OnceLock::new();
    let usual = USUAL.get_or_init(|| {
        os::voices()
            .into_iter()
            .filter_map(|v| {
                let (x, _) = os::say("The quick brown fox jumps over the lazy dog. How are you doing today?", &v.0, 1.0).ok()?;
                let mut c: Vec<f32> = pitch::curve(|at, o| read(&x, at, o), x.len()).into_iter().filter(|v| *v > 0.0).collect();
                c.sort_by(f32::total_cmp);
                Some((v.0, *c.get(c.len() / 2)?))
            })
            .collect()
    });
    let (voice, note) = usual.iter().min_by(|a, b| (a.1 - me.note).abs().total_cmp(&(b.1 - me.note).abs()))?.clone();
    let by = (me.note - note).clamp(-7.0, 7.0);
    // Somebody higher is usually smaller, though not as much.
    Some(Speaker { name: "My Voice".into(), about: "A Windows voice, tuned to be close to yours".into(), voice, pitch: by, body: by * 0.45 })
}

/// What was made: the samples and when each word is said.
pub struct Spoken {
    pub sound: Vec<S>,
    pub words: Vec<Word>,
}

/// Reads `text` out loud. `speed` in percent; `me`: bring its tone near to this voice.
pub fn speak(text: &str, who: &Speaker, mood: usize, speed: f32, me: Option<&Learned>, work: &Work) -> Result<Spoken, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Type what should be said".into());
    }
    // Rate, pitch in semitones, how far the voice goes up and down, loudness.
    let (rate, up, range) = [(1.0, 0.0, 1.0), (1.05, 1.2, 1.45), (0.9, -1.0, 0.75), (1.14, 1.8, 1.7), (0.92, 0.0, 1.0)][mood.min(4)];
    let (raw, words) = os::say(text, &who.voice, (speed / 100.0).clamp(0.5, 3.0) * rate)?;
    work.at(0.4)?;
    let mut x = raw;
    // Its own silence at the ends goes.
    let loud = |s: &S| s[0].abs() > 0.004;
    let a = x.iter().position(loud).unwrap_or(0).saturating_sub(2400);
    let b = (x.iter().rposition(loud).unwrap_or(x.len()) + 7200).min(x.len());
    x = x[a..b.max(a + 1).min(x.len())].to_vec();
    let by = a as f32 / SR;
    let mut words: Vec<Word> = words.into_iter().map(|(t, s, e)| Word { text: t, start: (s - by).max(0.0), end: (e - by).max(0.0), kind: Said::Word }).collect();
    let n = x.len();
    if mood != 4 && (range != 1.0 || who.pitch + up != 0.0 || who.body != 0.0) {
        let curve = pitch::curve(|at, o| read(&x, at, o), n);
        let mut sung: Vec<f32> = curve.iter().copied().filter(|v| *v > 0.0).collect();
        sung.sort_by(f32::total_cmp);
        let mid = sung.get(sung.len() / 2).copied().unwrap_or(50.0);
        // How far each moment is moved, gliding where there is no pitch.
        let mut to = Vec::with_capacity(curve.len());
        let mut k = 0.0f32;
        for v in &curve {
            let want = if *v > 0.0 { (v - mid).clamp(-9.0, 9.0) * (range - 1.0) } else { k * 0.9 };
            k += (want - k) * 0.35;
            to.push(k);
        }
        let mut sh = Shifter::new();
        x.resize(n + Shifter::LATE, [0.0; 2]);
        let hop = Shifter::LATE / 8;
        let body = pitch::ratio(who.body);
        let mut i = 0usize;
        sh.run(&mut x, || {
            // The middle of the piece that is worked on now.
            let t = ((i * hop) as i64 - Shifter::LATE as i64 / 2).max(0) as usize / HOP;
            i += 1;
            (pitch::ratio(who.pitch + up + to.get(t).copied().unwrap_or(0.0)), body)
        });
        x.drain(..Shifter::LATE);
        x.truncate(n);
    }
    work.at(0.7)?;
    if mood == 4 {
        whisper(&mut x, pitch::ratio(who.body));
    }
    if let Some(me) = me.filter(|_| mood != 4) {
        let mut l = crate::pcm::Listen::default();
        l.hear(&x);
        let own = l.done();
        let g = tone_curve(&own.tone, &me.tone, 0.3).iter().map(|d| amp(d.clamp(-9.0, 9.0) * 0.8)).collect();
        run(&mut Curve::new(g), &mut x);
    }
    // As loud as a voice should be.
    let mut m = Meter::default();
    m.hear(&x);
    let now = m.done();
    if now.lufs > -69.0 {
        let g = amp((if mood == 4 { -24.0 } else { -18.0 } - now.lufs).min(-1.0 - now.peak));
        x.iter_mut().for_each(|s| *s = [s[0] * g, s[1] * g]);
    }
    let end = x.len() as f32 / SR;
    words.iter_mut().for_each(|w| w.end = w.end.min(end));
    work.at(1.0)?;
    Ok(Spoken { sound: x, words: sort_words(words) })
}

fn read(x: &[S], at: i64, o: &mut [S]) {
    for (i, s) in o.iter_mut().enumerate() {
        *s = usize::try_from(at + i as i64).ok().and_then(|k| x.get(k)).copied().unwrap_or([0.0; 2]);
    }
}

fn run(f: &mut dyn Fx, x: &mut Vec<S>) {
    let (late, n) = (f.delay(), x.len());
    x.resize(n + late, [0.0; 2]);
    x.chunks_mut(512).enumerate().for_each(|(i, c)| f.run(i as i64 * 512, c));
    x.drain(..late);
}

/// Takes the voice out of a voice: the same mouth, but only breath goes through it.
fn whisper(x: &mut Vec<S>, body: f32) {
    let mut st = Stft::new(1024, 4);
    let bins = 513;
    let (mut mag, mut smooth) = (vec![0.0f32; bins], vec![0.0f32; bins]);
    let mut k = 0u64;
    let n = x.len();
    x.resize(n + 1024, [0.0; 2]);
    st.run(x, |x| {
        for b in 0..bins {
            mag[b] = x[0][b].norm();
        }
        for b in 0..bins {
            // Wider than from one overtone to the next.
            let (a, z) = (b.saturating_sub(5), (b + 6).min(bins));
            smooth[b] = (mag[a..z].iter().map(|m| m * m).sum::<f32>() / (z - a) as f32).sqrt();
        }
        for b in 0..bins {
            let from = (b as f32 / body).min(bins as f32 - 1.0) as usize;
            let hz = b as f32 * SR / 1024.0;
            // Breath has little below, and falls off less above.
            let tilt = (hz / 700.0).min(1.0).powf(1.3) * (1.0 + hz / 3500.0).min(2.6);
            let g = (noise(k * 3 + 7).abs().max(1e-3).ln() * -1.0).sqrt() * smooth[from] * tilt * 0.6;
            let c = C::from_polar(g, noise(k * 3 + 8) * std::f32::consts::PI);
            k += 1;
            x[0][b] = c;
            x[1][b] = c;
        }
    });
    x.drain(..1024);
    x.truncate(n);
}

/// Where the voices made here are kept: `text` said by `who`.
pub fn file(text: &str, who: &Speaker, mood: usize, speed: f32) -> PathBuf {
    let first: Vec<&str> = text.split_whitespace().take(5).collect();
    let name = crate::save::file_name(first.join(" ").trim_end_matches(['.', ',', '!', '?']));
    let h = crate::pcm::hash(&[text.as_bytes(), format!("{who:?} {mood} {speed}").as_bytes()]);
    crate::synth::folder().join("Voices").join(format!("{name} {}.wav", &h[..5]))
}

/// Hears a speaker as a changed voice only (for a voice that is live).
pub fn changed(who: &Speaker) -> Chain {
    let mut c = Chain::default();
    c.add(Changer::with(who.pitch, who.body, 0.0));
    c
}

// ---------------------------------------------------------------------------------
// Writing down

/// A file that has to be downloaded once, when somebody asks for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Model {
    pub name: &'static str,
    pub about: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    /// Bytes, about.
    pub size: u64,
}

pub const MODELS: [Model; 2] = [
    Model { name: "Whisper Base", about: "English, quick and good", file: "ggml-base.en.bin", url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin", size: 147_964_211 },
    Model { name: "Whisper Small", about: "99 languages, best", file: "ggml-small.bin", url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.bin", size: 487_601_967 },
];

pub fn models() -> PathBuf {
    if let Some(d) = std::env::var_os("HALOS_MODELS") {
        return PathBuf::from(d);
    }
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Halos").join("Models")
}

impl Model {
    /// What it is in Halos Encore.
    pub fn part(&self) -> halos_encore::Part {
        if self.file == MODELS[0].file { halos_encore::Part::Words } else { halos_encore::Part::WordsBest }
    }

    pub fn path(&self) -> PathBuf {
        models().join(self.file)
    }

    pub fn there(&self) -> bool {
        self.path().is_file()
    }

    /// Downloads it. Only ever called because somebody said so.
    pub fn download(&self, work: &Work) -> Result<(), String> {
        std::fs::create_dir_all(models()).map_err(|e| e.to_string())?;
        let tmp = models().join(format!("{}.part", self.file));
        let mut c = std::process::Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
        c.args(["-L", "-f", "-s", "-S", "-C", "-", "--proto", "=https", "-o"]).arg(&tmp).arg(self.url).stderr(std::process::Stdio::piped()).stdin(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // No console window.
            c.creation_flags(0x0800_0000);
        }
        // Ends with Halos.
        let mut run = halos_encore::Held::new(c.spawn().map_err(|e| format!("can't download: {e}"))?);
        loop {
            if let Ok(Some(s)) = run.child.try_wait() {
                if s.success() {
                    break;
                }
                let mut t = String::new();
                let _ = run.child.stderr.take().map(|mut e| std::io::Read::read_to_string(&mut e, &mut t));
                return Err(format!("{} couldn't be downloaded. {}", self.name, t.trim()));
            }
            let have = std::fs::metadata(&tmp).map_or(0, |m| m.len());
            if let Err(e) = work.at(have as f64 / self.size as f64) {
                let _ = run.child.kill();
                let _ = run.child.wait();
                return Err(e);
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        // What came must be a model, and not a page that says something went wrong.
        let mut head = [0u8; 4];
        let ok = std::fs::File::open(&tmp).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head)).is_ok() && matches!(&head, b"lmgg" | b"ggml") && std::fs::metadata(&tmp).is_ok_and(|m| m.len() > self.size / 2);
        if !ok {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("{} didn't arrive whole. Try again", self.name));
        }
        std::fs::rename(&tmp, self.path()).map_err(|e| e.to_string())
    }
}

/// The best way there is now to write down speech: a downloaded model, or Windows' own.
pub fn best() -> Option<Model> {
    MODELS.iter().rev().find(|m| m.there()).copied()
}

/// Pieces of a recording, cut where nobody talks: at most `most` seconds each.
fn pieces(p: &Pcm, most: f64) -> Vec<(f64, f64)> {
    let end = p.secs();
    let step = PEAK as f64 / RATE as f64;
    let mut out = Vec::new();
    let mut a = 0.0;
    while a < end {
        if end - a <= most {
            out.push((a, end));
            break;
        }
        // The quietest place in the last part of what fits.
        let (lo, hi) = (a + most * 0.55, a + most);
        let mut best = (f32::MAX, hi);
        let mut t = lo;
        while t < hi {
            let v = p.peak_between(t - 0.12, t + 0.12);
            if v < best.0 {
                best = (v, t);
            }
            t += step * 4.0;
        }
        out.push((a, best.1));
        a = best.1;
    }
    out
}

/// Writes down what is said in a recording: every word and when it is said.
pub fn words(p: &Arc<Pcm>, model: Option<Model>, language: &str, work: &Work) -> Result<Vec<Word>, String> {
    let mut raw = match model {
        Some(m) => with_whisper(p, m, language, work)?,
        None => with_windows(p, work)?,
    };
    raw.sort_by(|a, b| a.start.total_cmp(&b.start));
    tighten(p, &mut raw);
    ums(p, &mut raw);
    Ok(sort_words(raw))
}

fn with_windows(p: &Arc<Pcm>, work: &Work) -> Result<Vec<Word>, String> {
    let parts = pieces(p, 50.0);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out = std::sync::Mutex::new((Vec::new(), 0usize, None::<String>));
    std::thread::scope(|sc| {
        for _ in 0..parts.len().min(4) {
            sc.spawn(|| {
                while let Some((a, b)) = parts.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let r = small(p, *a, *b).and_then(|f| {
                        let r = os::hear(&f.0);
                        let _ = std::fs::remove_file(&f.0);
                        r
                    });
                    let mut o = out.lock().unwrap();
                    match r {
                        Ok(w) => o.0.extend(w.into_iter().map(|w| Word { start: w.start + *a as f32, end: w.end + *a as f32, ..w })),
                        Err(e) => o.2 = Some(e),
                    }
                    o.1 += 1;
                    if work.at(o.1 as f64 / parts.len() as f64).is_err() {
                        o.2 = Some("Stopped".into());
                        break;
                    }
                }
            });
        }
    });
    let (words, _, failed) = out.into_inner().unwrap();
    match failed {
        Some(e) => Err(e),
        None => Ok(words),
    }
}

struct Small(PathBuf);

/// A part of a recording as recognizers want it: 16 kHz, one channel.
fn small(p: &Pcm, a: f64, b: f64) -> Result<Small, String> {
    let f = std::env::temp_dir().join(format!("halos-hear-{}-{}.wav", std::process::id(), halos_core::Id::new().0));
    let mut w = crate::wav::Wav::create(&f, 16000, 1, crate::wav::Bits::I16).map_err(|e| e.to_string())?;
    let mut err = Ok(());
    third(p, a, b, |x| {
        if err.is_ok() {
            err = w.write(x);
        }
    });
    err.and_then(|()| w.finish()).map_err(|e| e.to_string())?;
    Ok(Small(f))
}

/// Every third sample, after what doesn't fit is filtered away.
fn third(p: &Pcm, a: f64, b: f64, mut out: impl FnMut(&[f32])) {
    let mut f = [Biquad::low_pass(7000.0, 0.54), Biquad::low_pass(7000.0, 1.31), Biquad::high_pass(60.0, 0.7)];
    let mut at = (a * RATE as f64) as i64;
    let end = (b * RATE as f64) as i64;
    // Quiet recordings are brought up, as far as they are clean.
    let g = amp((-20.0 - p.heard.lufs).clamp(-12.0, 24.0));
    let mut buf = vec![[0.0; 2]; 4800];
    let mut x = Vec::new();
    while at < end {
        p.read(at, &mut buf);
        x.clear();
        for (i, s) in buf.iter().enumerate() {
            let mut v = (s[0] + s[1]) / 2.0 * g;
            f.iter_mut().for_each(|f| v = f.one(0, v));
            if i % 3 == 0 {
                x.push(v.clamp(-1.0, 1.0));
            }
        }
        out(&x[..x.len().min(((end - at) as usize).div_ceil(3))]);
        at += buf.len() as i64;
    }
}

/// Whisper hears half a minute at a time. Each piece is cut in a pause and filled up with
/// silence, so no word is ever cut in two.
fn with_whisper(p: &Arc<Pcm>, m: Model, language: &str, work: &Work) -> Result<Vec<Word>, String> {
    use std::io::{BufRead, Write};
    const FULL: usize = 30 * 16000;
    let parts = pieces(p, 28.0);
    let lang = if m.file.contains(".en.") { "en" } else if language.is_empty() { "auto" } else { language };
    let mut c = halos_media::ffmpeg::command("ffmpeg");
    c.args(["-v", "error", "-f", "f32le", "-ar", "16000", "-ac", "1", "-i", "pipe:0", "-af"])
        // In its folder, so no path has to be written the way filters want it.
        .arg(format!("asetnsamples=n=800:p=0,whisper=model={}:language={lang}:queue=30:max_len=1:format=json:destination=-", m.file))
        .args(["-f", "null", if cfg!(windows) { "NUL" } else { "/dev/null" }])
        .current_dir(models())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    // One model at a time, and it is gone when its work is done.
    let _turn = halos_encore::turn(m.part(), &mut || work.at(0.0))?;
    let mut run = halos_encore::Held::new(c.spawn().map_err(|e| format!("FFmpeg can't be started: {e}"))?);
    let child = &mut run.child;
    let mut stdin = child.stdin.take().ok_or("FFmpeg doesn't listen")?;
    let stdout = child.stdout.take().ok_or("FFmpeg doesn't answer")?;
    let mut stderr = child.stderr.take().ok_or("FFmpeg doesn't answer")?;
    let said = std::thread::spawn(move || {
        let mut t = String::new();
        let _ = std::io::Read::read_to_string(&mut stderr, &mut t);
        t
    });
    let mut out = Vec::new();
    let stopped = std::thread::scope(|sc| {
        let parts = &parts;
        sc.spawn(move || {
            for (a, b) in parts {
                let mut bytes = Vec::with_capacity(FULL * 4);
                third(p, *a, *b, |x| x.iter().for_each(|v| bytes.extend(v.to_le_bytes())));
                bytes.resize(FULL * 4, 0);
                if stdin.write_all(&bytes).is_err() {
                    break;
                }
            }
        });
        for line in std::io::BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some((s, e, t)) = heard(&line) {
                let k = (s / 30.0) as usize;
                let Some((a, b)) = parts.get(k) else { continue };
                let at = |t: f64| (t - k as f64 * 30.0 + a).min(*b) as f32;
                if at(s) as f64 <= *b {
                    push(&mut out, &t, at(s), at(e));
                }
                if work.at((k as f64 + 0.5) / parts.len() as f64).is_err() {
                    let _ = child.kill();
                    return true;
                }
            }
        }
        false
    });
    let ok = child.wait().is_ok_and(|s| s.success());
    let said = said.join().unwrap_or_default();
    if stopped {
        return Err("Stopped".into());
    }
    if !ok && out.is_empty() {
        return Err(said.lines().last().unwrap_or("Whisper can't hear this").to_string());
    }
    Ok(out)
}

/// One line of what FFmpeg's whisper filter writes: seconds and text.
fn heard(line: &str) -> Option<(f64, f64, String)> {
    let num = |k: &str| line.split_once(&format!("\"{k}\":"))?.1.trim_start().split(|c: char| !c.is_ascii_digit()).next()?.parse::<f64>().ok();
    let t = line.split_once("\"text\":\"")?.1;
    let t = &t[..t.rfind("\",").or_else(|| t.rfind("\"}")).unwrap_or(t.len())];
    Some((num("start")? / 1000.0, num("end")? / 1000.0, t.replace("\\\"", "\"").replace("\\n", " ")))
}

/// Adds a piece of text: with a space before it is a new word, without it belongs to the last.
fn push(out: &mut Vec<Word>, t: &str, start: f32, end: f32) {
    let bare = t.trim();
    if bare.is_empty() || bare.starts_with('[') || bare.starts_with('(') || bare.ends_with(']') {
        return;
    }
    if !t.starts_with(' ')
        && let Some(l) = out.last_mut()
        && (start - l.end).abs() < 0.4
    {
        l.text += bare;
        l.end = l.end.max(end);
        return;
    }
    out.push(Word { text: bare.into(), start, end, kind: Said::Word });
}

/// Puts the ends of words where the sound really starts and stops.
fn tighten(p: &Pcm, w: &mut [Word]) {
    let quiet = crate::filters::amp(crate::measure::quiet_level(p));
    let step = PEAK as f64 / RATE as f64;
    let loud = |t: f64| p.peak_between(t, t + step) > quiet;
    for k in 0..w.len() {
        let next = w.get(k + 1).map_or(p.secs(), |n| n.start as f64);
        let before = if k > 0 { w[k - 1].end as f64 } else { 0.0 };
        let (mut a, mut b) = (w[k].start as f64, w[k].end as f64);
        if b - a < 0.04 {
            b = (a + 0.04).min(next.max(a + 0.02));
        }
        // Back to where it starts, at most a little; or on, over silence.
        let first = a;
        while a > before && first - a < 0.12 && loud(a - step) && loud(a) {
            a -= step;
        }
        while a < b - 0.05 && !loud(a) {
            a += step;
        }
        let last = b;
        while b < next && b - last < 0.25 && loud(b) {
            b += step;
        }
        while b > a + 0.05 && !loud(b - step) {
            b -= step;
        }
        w[k].start = a.max(before.min(a + 0.02)) as f32;
        w[k].end = b.min(next.max(a + 0.02)) as f32;
    }
}

/// Recognizers leave out "um" and "uh": a held sound of one pitch where no word is.
fn ums(p: &Pcm, w: &mut Vec<Word>) {
    let quiet = amp(crate::measure::quiet_level(p));
    let step = PEAK as f64 / RATE as f64;
    let mut found = Vec::new();
    let mut edge = 0.0f64;
    let ends: Vec<(f64, f64)> = w.iter().map(|w| (w.start as f64, w.end as f64)).chain([(p.secs(), p.secs())]).collect();
    for (s, e) in ends {
        let (from, to) = (edge + 0.03, s - 0.03);
        edge = edge.max(e);
        if to - from < 0.18 {
            continue;
        }
        let mut t = from;
        let mut start = None;
        while t <= to + step {
            let on = t < to && p.peak_between(t, t + step) > quiet;
            match (on, start) {
                (true, None) => start = Some(t),
                (false, Some(a)) => {
                    start = None;
                    if (0.15..1.6).contains(&(t - a)) && held(p, a, t) {
                        found.push(Word { text: "um".into(), start: a as f32, end: t as f32, kind: Said::Filler });
                    }
                }
                _ => {}
            }
            t += step;
        }
    }
    w.extend(found);
    w.sort_by(|a, b| a.start.total_cmp(&b.start));
}

fn held(p: &Pcm, a: f64, b: f64) -> bool {
    let at = (a * RATE as f64) as i64;
    let c = pitch::curve(|i, o| p.read(at + i, o), ((b - a) * RATE as f64) as usize);
    let mut v: Vec<f32> = c.iter().copied().filter(|v| *v > 0.0).collect();
    v.sort_by(f32::total_cmp);
    // Mostly voiced, and it hardly moves.
    v.len() * 2 > c.len() && v.len() >= 8 && v[v.len() * 9 / 10] - v[v.len() / 10] < 2.6
}

/// Who speaks, for every word: voices are told apart by their pitch and their tone.
/// `people`: how many there are (0 = found out). Returns each word's speaker.
pub fn who_speaks(p: &Pcm, words: &[Word], people: usize) -> Vec<usize> {
    let turns = turns(words);
    let feel: Vec<Option<Vec<f32>>> = turns.iter().map(|(a, b)| print_of(p, words[*a].start as f64, words[*b - 1].end as f64)).collect();
    let group = cluster(&feel, people);
    let mut out = vec![0; words.len()];
    for ((a, b), g) in turns.iter().zip(group) {
        out[*a..*b].fill(g);
    }
    out
}

/// Words said in one go.
fn turns(words: &[Word]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut a = 0;
    for k in 1..=words.len() {
        let gap = k == words.len() || words[k].start - words[k - 1].end > 0.28 || words[k].kind == Said::Pause || words[k - 1].text.ends_with(['.', '?', '!']);
        if gap {
            out.push((a, k));
            a = k;
        }
    }
    out
}

/// What makes a voice itself: its usual pitch, and the shape of its spectrum (mel cepstrum).
/// None if there is too little of it.
pub fn print_of(p: &Pcm, a: f64, b: f64) -> Option<Vec<f32>> {
    const N: usize = 1024;
    const BANDS: usize = 26;
    let n = ((b - a) * RATE as f64) as usize;
    let at = (a * RATE as f64) as i64;
    if n < N * 4 {
        return None;
    }
    let mel = |k: f32| 700.0 * ((k / BANDS as f32 * 2840.0) / 1127.0).exp_m1() + 60.0;
    let (fwd, _) = crate::spectrum::plan(N);
    let win = crate::spectrum::hann(N);
    let mut spec = fwd.make_output_vec();
    let (mut buf, mut x) = (vec![[0.0; 2]; N], vec![0.0; N]);
    let mut sum = vec![0.0f32; BANDS];
    let mut frames: Vec<(f32, Vec<f32>)> = Vec::new();
    for i in 0..n / N * 2 {
        p.read(at + (i * N / 2) as i64, &mut buf);
        x.iter_mut().zip(&buf).zip(&win).for_each(|((x, s), w)| *x = (s[0] + s[1]) / 2.0 * w);
        let _ = fwd.process(&mut x, &mut spec);
        let e: f32 = spec.iter().map(|c| c.norm_sqr()).sum();
        let bands = (0..BANDS)
            .map(|k| {
                let bin = |hz: f32| (hz / SR * N as f32) as usize;
                let (lo, hi) = (bin(mel(k as f32)), bin(mel(k as f32 + 2.0)).max(bin(mel(k as f32)) + 1));
                (spec[lo..hi.min(513)].iter().map(|c| c.norm_sqr()).sum::<f32>() + 1e-9).ln()
            })
            .collect();
        frames.push((e, bands));
    }
    // The loud half is the voice.
    frames.sort_by(|a, b| b.0.total_cmp(&a.0));
    frames.truncate((frames.len() / 2).max(1));
    for (_, f) in &frames {
        sum.iter_mut().zip(f).for_each(|(s, v)| *s += v / frames.len() as f32);
    }
    let mut out: Vec<f32> = (1..13).map(|c| (0..BANDS).map(|k| sum[k] * (std::f32::consts::PI * c as f32 * (k as f32 + 0.5) / BANDS as f32).cos()).sum::<f32>() / BANDS as f32 * 2.0).collect();
    let mut c: Vec<f32> = pitch::curve(|i, o| p.read(at + i, o), n).into_iter().filter(|v| *v > 0.0).collect();
    c.sort_by(f32::total_cmp);
    // An octave apart is as much as anything.
    out.push(c.get(c.len() / 2).copied().unwrap_or(50.0) / 3.0);
    Some(out)
}

/// Puts what sounds alike together, the nearest two first, until the groups are apart.
pub fn cluster(prints: &[Option<Vec<f32>>], people: usize) -> Vec<usize> {
    let far = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f32>().sqrt();
    let mut groups: Vec<Vec<usize>> = (0..prints.len()).filter(|i| prints[*i].is_some()).map(|i| vec![i]).collect();
    let get = |i: usize| prints[i].as_deref().expect("only those that have one");
    let apart = |a: &[usize], b: &[usize]| a.iter().flat_map(|i| b.iter().map(move |j| (i, j))).map(|(i, j)| far(get(*i), get(*j))).sum::<f32>() / (a.len() * b.len()) as f32;
    let mut last = 0.0f32;
    while groups.len() > people.max(1) {
        let mut best = (f32::MAX, 0, 0);
        for i in 0..groups.len() {
            for j in i + 1..groups.len() {
                let d = apart(&groups[i], &groups[j]);
                if d < best.0 {
                    best = (d, i, j);
                }
            }
        }
        // Without a number: stop at the first big step, or when they clearly differ.
        if people == 0 && (best.0 > 2.4 || groups.len() <= 4 && last > 0.0 && best.0 > last * 1.75 && best.0 > 1.5) {
            break;
        }
        last = last.max(best.0);
        let b = groups.remove(best.2);
        groups[best.1].extend(b);
    }
    groups.iter_mut().for_each(|g| g.sort_unstable());
    groups.sort_by_key(|g| g[0]);
    let mut out = vec![usize::MAX; prints.len()];
    groups.iter().enumerate().for_each(|(k, g)| g.iter().for_each(|i| out[*i] = k));
    // Too short to tell: whoever spoke just before.
    let mut now = 0;
    for o in &mut out {
        if *o == usize::MAX { *o = now } else { now = *o }
    }
    out
}

/// How much louder than the pauses somebody talks here, in dB (for tests and tips).
pub fn clear_by(p: &Pcm) -> f32 {
    db((p.heard.tone.iter().skip(2).sum::<f32>() / 1.5).sqrt()) - p.floor_db()
}

#[cfg(not(windows))]
mod os {
    use super::*;

    pub fn voices() -> Vec<(String, String, bool)> {
        Vec::new()
    }

    pub fn say(_: &str, _: &str, _: f32) -> Result<(Vec<S>, Vec<(String, f32, f32)>), String> {
        Err("There are no voices on this computer".into())
    }

    pub fn hear(_: &Path) -> Result<Vec<Word>, String> {
        Err("Download Whisper first".into())
    }
}

#[cfg(windows)]
mod os {
    use super::*;
    use windows::Media::SpeechSynthesis::{SpeechSynthesizer, VoiceGender};
    use windows::Storage::Streams::DataReader;
    use windows::Win32::Media::Speech as sr;
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoIncrementMTAUsage, CoInitializeEx, CoTaskMemFree};
    use windows::core::{HSTRING, Interface};

    fn ready() {
        // Windows would throw its speech out of memory when the last thread that used it
        // ends, while `windows` still remembers where it was: held for as long as we run.
        static HELD: std::sync::Once = std::sync::Once::new();
        HELD.call_once(|| {
            let _ = unsafe { CoIncrementMTAUsage() };
        });
        // Fails harmlessly on a thread that is set up another way.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    }

    /// Name, language, whether it is a woman's.
    pub fn voices() -> Vec<(String, String, bool)> {
        ready();
        let Ok(all) = SpeechSynthesizer::AllVoices() else { return Vec::new() };
        all.into_iter().filter_map(|v| Some((v.DisplayName().ok()?.to_string(), v.Language().ok()?.to_string(), v.Gender().ok()? == VoiceGender::Female))).collect()
    }

    /// The samples, and each word with when it is said.
    pub fn say(text: &str, voice: &str, rate: f32) -> Result<(Vec<S>, Vec<(String, f32, f32)>), String> {
        ready();
        let err = |e: windows::core::Error| format!("Windows can't say this: {}", e.message());
        let go = || -> windows::core::Result<(Vec<u8>, Vec<(String, f32)>)> {
            let s = SpeechSynthesizer::new()?;
            if let Some(v) = SpeechSynthesizer::AllVoices()?.into_iter().find(|v| v.DisplayName().is_ok_and(|n| n.to_string() == voice)) {
                s.SetVoice(&v)?;
            }
            let o = s.Options()?;
            o.SetSpeakingRate(rate.clamp(0.5, 6.0) as f64)?;
            o.SetIncludeWordBoundaryMetadata(true)?;
            let st = s.SynthesizeTextToStreamAsync(&HSTRING::from(text))?.join()?;
            let mut marks = Vec::new();
            for t in st.TimedMetadataTracks()? {
                for c in t.Cues()? {
                    let Ok(c2) = c.cast::<windows::Media::Core::SpeechCue>() else { continue };
                    marks.push((c2.Text()?.to_string(), c.StartTime()?.Duration as f32 / 1e7));
                }
            }
            let n = st.Size()? as u32;
            let r = DataReader::CreateDataReader(&st.GetInputStreamAt(0)?)?;
            r.LoadAsync(n)?.join()?;
            let mut b = vec![0u8; n as usize];
            r.ReadBytes(&mut b)?;
            Ok((b, marks))
        };
        let (wav, marks) = go().map_err(err)?;
        let x = open(&wav)?;
        let end = x.len() as f32 / SR;
        // The words with the marks that belong to them, as they were typed.
        let mut typed = text.split_whitespace();
        let words = marks
            .iter()
            .enumerate()
            .filter(|(_, m)| m.0.chars().any(char::is_alphanumeric))
            .map(|(i, m)| {
                let key = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
                let t = typed.clone().take(4).position(|t| key(t) == key(&m.0)).and_then(|k| typed.nth(k)).unwrap_or(&m.0);
                (t.to_string(), m.1, marks.get(i + 1).map_or(end, |n| n.1))
            })
            .collect();
        Ok((x, words))
    }

    /// A small WAV in memory, at our rate.
    fn open(b: &[u8]) -> Result<Vec<S>, String> {
        let bad = "Windows sent something else than a sound";
        let u16_ = |i: usize| b.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
        let u32_ = |i: usize| b.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let (mut at, mut rate, mut ch, mut bits) = (12, 0, 0, 0);
        while let (Some(id), Some(n)) = (b.get(at..at + 4), u32_(at + 4)) {
            if id == b"fmt " {
                (ch, rate, bits) = (u16_(at + 10).ok_or(bad)?, u32_(at + 12).ok_or(bad)?, u16_(at + 22).ok_or(bad)?);
            } else if id == b"data" {
                if bits != 16 || rate == 0 || ch == 0 {
                    return Err(bad.into());
                }
                let d = &b[at + 8..(at + 8 + n as usize).min(b.len())];
                let m: Vec<f32> = d.chunks_exact(2 * ch as usize).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect();
                return Ok(ours(&m, rate));
            }
            at += 8 + n as usize + n as usize % 2;
        }
        Err(bad.into())
    }

    /// To 48 kHz (windowed sinc, 32 samples on each side).
    fn ours(m: &[f32], rate: u32) -> Vec<S> {
        let step = rate as f64 / RATE as f64;
        let n = (m.len() as f64 / step) as usize;
        (0..n)
            .map(|i| {
                let p = i as f64 * step;
                let k = p as i64;
                let mut v = 0.0;
                for j in k - 31..=k + 32 {
                    let d = p - j as f64;
                    let x = std::f64::consts::PI * d;
                    let s = if d.abs() < 1e-9 { 1.0 } else { x.sin() / x };
                    v += m.get(j as usize).copied().unwrap_or(0.0) as f64 * s * (0.5 + 0.5 * (x / 32.5).cos());
                }
                [v as f32; 2]
            })
            .collect()
    }

    /// Writes down a small WAV with the recognizer of Windows.
    pub fn hear(wav: &Path) -> Result<Vec<Word>, String> {
        ready();
        let err = |e: windows::core::Error| if e.code().0 as u32 == 0x8004_5077 || e.code().0 as u32 == 0x8004_503A { "Windows has no recognizer for your language. Download Whisper instead".to_string() } else { format!("Windows can't hear this: {}", e.message()) };
        let go = || -> windows::core::Result<Vec<Word>> {
            let mut out = Vec::new();
            unsafe {
                let r: sr::ISpRecognizer = CoCreateInstance(&sr::SpInprocRecognizer, None, CLSCTX_ALL)?;
                let st: sr::ISpStream = CoCreateInstance(&sr::SpStream, None, CLSCTX_ALL)?;
                st.BindToFile(&HSTRING::from(wav.as_os_str()), sr::SPFM_OPEN_READONLY, None, None, 0)?;
                r.SetInput(&st, true)?;
                let c = r.CreateRecoContext()?;
                c.SetNotifyWin32Event()?;
                let bit = |e: sr::SPEVENTENUM| 1u64 << e.0;
                // Two bits that must always be set.
                let want = bit(sr::SPEI_RECOGNITION) | bit(sr::SPEI_END_SR_STREAM) | 1 << 30 | 1 << 33;
                c.SetInterest(want, want)?;
                let g = c.CreateGrammar(1)?;
                g.LoadDictation(None, sr::SPLO_STATIC)?;
                g.SetDictationState(sr::SPRS_ACTIVE)?;
                'all: loop {
                    // Nothing for this long: it has given up.
                    if c.WaitForNotifyEvent(20_000).is_err() {
                        break;
                    }
                    loop {
                        let mut e = sr::SPEVENT::default();
                        let mut n = 0;
                        if c.GetEvents(1, &mut e, &mut n).is_err() || n == 0 {
                            break;
                        }
                        let id = e._bitfield & 0xffff;
                        if id == sr::SPEI_END_SR_STREAM.0 {
                            break 'all;
                        }
                        if id == sr::SPEI_RECOGNITION.0 && e.lParam.0 != 0 {
                            let res = sr::ISpRecoResult::from_raw(e.lParam.0 as *mut _);
                            let ph = res.GetPhrase()?;
                            let b = &(*ph).Base;
                            let from = b.ullAudioStreamPosition as f64 / 32000.0;
                            for k in 0..b.Rule.ulCountOfElements as usize {
                                let w = &*b.pElements.add(k);
                                let mut t = w.pszDisplayText.to_string().unwrap_or_default();
                                let a = from + w.ulAudioTimeOffset as f64 / 1e7;
                                // It says the names of signs.
                                if !t.chars().any(char::is_alphanumeric) {
                                    if let Some(l) = out.last_mut() {
                                        let l: &mut Word = l;
                                        l.text += t.trim();
                                    }
                                    continue;
                                }
                                if k == 0 && !t.is_empty() {
                                    let mut c = t.chars();
                                    t = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
                                }
                                out.push(Word { text: t, start: a as f32, end: (a + w.ulAudioSizeTime as f64 / 1e7) as f32, kind: Said::Word });
                            }
                            if let Some(l) = out.last_mut().filter(|l| !l.text.ends_with(['.', '?', '!', ','])) {
                                l.text.push('.');
                            }
                            CoTaskMemFree(Some(ph as *const _));
                        }
                    }
                }
                let _ = g.SetDictationState(sr::SPRS_INACTIVE);
            }
            Ok(out)
        };
        go().map_err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcm::keep;

    const TEXT: &str = "Hello and welcome back to the show. Today we talk about the weather in the mountains.";

    /// Threads that use the sound card close Windows' COM when they end. That must not take
    /// its speech out of memory while it is still remembered where it was.
    #[test]
    #[cfg(windows)]
    fn voices_can_be_asked_for_again_and_again() {
        use windows::Win32::System::Com::CoUninitialize;
        let ask = || {
            let ask = || {
                let n = speakers().len();
                // SAFETY: opened by `speakers` on this thread, and nothing of it is left.
                unsafe { CoUninitialize() };
                n
            };
            std::thread::spawn(ask).join().unwrap()
        };
        let n = ask();
        assert!((0..30).all(|_| ask() == n));
    }

    #[test]
    fn a_text_is_read_out_and_heard_again() {
        let all = speakers();
        println!("{all:?}");
        let w = Work::default();
        let s = speak(TEXT, &all[0], 0, 100.0, None, &w).unwrap();
        let secs = s.sound.len() as f32 / SR;
        println!("{secs:.2} s, {:?}", s.words);
        assert!((3.0..9.0).contains(&secs));
        let real: Vec<&Word> = s.words.iter().filter(|w| w.kind == Said::Word).collect();
        assert_eq!(real.len(), TEXT.split(' ').count());
        assert!(real[6].text == "show." && real.windows(2).all(|w| w[0].start < w[1].start));
        // Written down again: most of it right, and at the right times.
        let p = keep(&s.sound);
        let t = std::time::Instant::now();
        let back = words(&p, None, "", &w).unwrap();
        println!("heard in {:.1?}: {}", t.elapsed(), back.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" "));
        let key = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
        let right: Vec<_> = real.iter().filter_map(|r| back.iter().find(|b| key(&b.text) == key(&r.text) && (b.start - r.start).abs() < 0.25).map(|b| (b.start - r.start).abs())).collect();
        assert!(right.len() * 10 >= real.len() * 7, "{} of {}", right.len(), real.len());
    }

    #[test]
    fn moods_and_speakers_sound_as_they_say() {
        let all = speakers();
        let find = |n: &str| all.iter().find(|s| s.name == n).unwrap().clone();
        let w = Work::default();
        let feel = |who: &str, mood: usize| {
            let s = speak(TEXT, &find(who), mood, 100.0, None, &w).unwrap();
            let mut c: Vec<f32> = pitch::curve(|a, o| read(&s.sound, a, o), s.sound.len()).into_iter().filter(|v| *v > 0.0).collect();
            c.sort_by(f32::total_cmp);
            let q = |k: f32| c.get((c.len() as f32 * k) as usize).copied().unwrap_or(0.0);
            let r = (q(0.5), q(0.9) - q(0.1), c.len() as f32 * 480.0 / s.sound.len() as f32, s.sound.len() as f32 / SR);
            println!("{who} {}: note {:.1}, range {:.1}, voiced {:.2}, {:.1} s", MOODS[mood], r.0, r.1, r.2, r.3);
            r
        };
        let [plain, happy, serious, excited, breath] = [0, 1, 2, 3, 4].map(|m| feel("David", m));
        assert!(happy.0 > plain.0 && happy.1 > plain.1 * 1.15 && serious.0 < plain.0 && serious.1 < plain.1);
        assert!(excited.3 < plain.3 && serious.3 > plain.3);
        assert!(breath.2 < plain.2 * 0.25, "nothing is sung in a whisper");
        let deep = feel("Marcus", 0);
        assert!((deep.0 - plain.0 + 2.6).abs() < 0.9);
    }

    #[test]
    fn my_voice_comes_near_to_mine() {
        // "Me": another voice, changed; heard only as a recording.
        let w = Work::default();
        let all = speakers();
        let me = Speaker { pitch: 3.0, body: 1.0, ..all.iter().find(|s| s.name == "David").unwrap().clone() };
        let mine = keep(&speak(TEXT, &me, 0, 100.0, None, &w).unwrap().sound);
        let l = learn(&[mine.clone()]).unwrap();
        let v = like(&l).unwrap();
        println!("{v:?}");
        let said = "This is a sentence I never said before, in a voice close to mine.";
        let near = keep(&speak(said, &v, 0, 100.0, Some(&l), &w).unwrap().sound);
        let got = learn(&[near]).unwrap();
        println!("{} for {}", got.note, l.note);
        assert!((got.note - l.note).abs() < 1.5, "{} for {}", got.note, l.note);
    }

    #[test]
    fn whispers_lines_become_words() {
        assert_eq!(heard(r#"{"start":1230,"end":1560,"text":" say \"hi\""}"#), Some((1.23, 1.56, " say \"hi\"".into())));
        let mut w = Vec::new();
        for (t, a, b) in [(" Hel", 0.0, 0.2), ("lo", 0.2, 0.4), (",", 0.4, 0.4), (" you", 0.5, 0.7), ("[MUSIC]", 1.0, 2.0)] {
            push(&mut w, t, a, b);
        }
        assert_eq!(w.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(), ["Hello,", "you"]);
    }

    #[test]
    fn an_um_is_heard_between_the_words() {
        let v = |secs: f32, a: f64, b: f64| crate::pitch::tests::voice((secs * SR) as usize, move |t| a + (b - a) * (t * 3.0).sin());
        let quiet = |s: f32| vec![[0.0; 2]; (s * SR) as usize];
        let x = [v(0.6, 120.0, 150.0), quiet(0.4), v(0.45, 110.0, 111.0), quiet(0.4), v(0.7, 130.0, 100.0)].concat();
        let word = |a: f32, b: f32| Word { text: "word".into(), start: a, end: b, kind: Said::Word };
        let mut w = vec![word(0.0, 0.6), word(1.85, 2.55)];
        ums(&keep(&x), &mut w);
        assert_eq!(w.len(), 3, "{w:?}");
        assert!(w[1].kind == Said::Filler && (w[1].start - 1.0).abs() < 0.05 && (w[1].end - 1.45).abs() < 0.05, "{:?}", w[1]);
    }

    #[test]
    fn two_people_are_told_apart() {
        let all = speakers();
        let find = |n: &str| all.iter().find(|s| s.name.starts_with(n)).unwrap().clone();
        let (a, b) = (find("David"), find("Zira"));
        let w = Work::default();
        let said = [(&a, "What do you think about the new bridge?"), (&b, "I like it a lot, it saves me half an hour every morning."), (&a, "Really? I still take the train into town."), (&b, "You should try it once on a sunny day."), (&a, "Maybe I will do that next week.")];
        let mut x: Vec<S> = Vec::new();
        let (mut all_words, mut real) = (Vec::new(), Vec::new());
        for (who, t) in said {
            let s = speak(t, who, 0, 100.0, None, &w).unwrap();
            let at = x.len() as f32 / SR;
            for w in s.words.into_iter().filter(|w| w.kind == Said::Word) {
                all_words.push(Word { start: w.start + at, end: w.end + at, ..w });
                real.push((who.name == b.name) as usize);
            }
            x.extend(s.sound);
        }
        let p = keep(&x);
        for n in [0, 2] {
            let got = who_speaks(&p, &all_words, n);
            println!("{got:?}");
            let right = got.iter().zip(&real).filter(|(a, b)| a == b).count();
            assert!(right * 100 >= real.len() * 95, "{n}: {right} of {}", real.len());
        }
        // One person stays one.
        let one = who_speaks(&keep(&speak(TEXT, &a, 0, 100.0, None, &w).unwrap().sound), &sort_words(all_words[..8].to_vec()), 0);
        assert!(one.iter().all(|o| *o == 0));
    }
}
