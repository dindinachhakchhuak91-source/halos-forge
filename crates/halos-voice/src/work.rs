//! Giving recordings another voice, done by a program of its own.

use std::io::Write;
use std::path::{Path, PathBuf};

use halos_effects::light;
use halos_encore::{Progress, hear, say, talk};
use serde::{Deserialize, Serialize};

use crate::engine::{Engine, Where};
use crate::install;
use crate::sound::{RATE, STEP, loudness, middle, pieces, third};
use crate::voices::VOICES;

/// The argument that makes Halos only do one job of this and end.
pub const CHANGE: &str = "--change-voice";
const MARK: &str = "halos-voice ";
/// Its models and what they work with, in MB: less memory than this on the card, and the
/// processor does it.
const CARD_MB: u64 = 1900;

/// Recordings that all get the same voice.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub pieces: Vec<Piece>,
    /// Its place in [`VOICES`].
    pub voice: usize,
    /// Semitones on top of where the new voice speaks, or on top of the recording.
    pub pitch: f32,
    /// Keep the pitch of the recording, as for singing.
    pub same_pitch: bool,
}

/// One file to change: bare 32-bit samples, one channel, 48 kHz. So is what comes out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    /// Who speaks in it, by number: how high somebody speaks is found from all of theirs.
    pub who: usize,
    pub from: PathBuf,
    pub to: PathBuf,
}

/// Has `program` (Halos itself) do the job. `at` hears how far it is and may stop it.
pub fn change(program: &Path, job: &Job, at: Progress) -> Result<(), String> {
    let text = serde_json::to_string(job).map_err(|e| e.to_string())?;
    at(0.0)?;
    let mut done = 0.0;
    talk(halos_encore::Part::Voice, program, CHANGE, &text, MARK, "The computer may be out of memory: close other programs and try again", &mut |line| {
        if let Some(v) = line.and_then(|l| l.parse().ok()) {
            done = v;
        }
        at(done)
    })
}

/// The other side of [`change`].
pub fn answer(job: &str) {
    match serde_json::from_str::<Job>(&hear(job)).map_err(|e| e.to_string()).and_then(|j| work(&j, &|v| say(MARK, &format!("{v:.4}")))) {
        Ok(()) => say(MARK, "done"),
        Err(e) => say(MARK, &format!("failed {}", e.replace(['\n', '\r'], " "))),
    }
}

fn read(p: &Path) -> Result<Vec<f32>, String> {
    let b = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
}

fn work(job: &Job, tell: &dyn Fn(f64)) -> Result<(), String> {
    let (libs, dir) = (light::folder(), install::folder());
    install::graphs(&dir)?;
    // The processor can always do it, if a card or its driver can't.
    let card = light::best_gpu().filter(|g| g.memory_mb >= CARD_MB && std::env::var_os("HALOS_VOICE_CPU").is_none());
    if let Some(g) = card {
        match Engine::new(&libs, &dir, Where::Card(g.adapter)).and_then(|mut e| with(&mut e, job, tell)) {
            Ok(()) => return Ok(()),
            Err(e) => eprintln!("on {}: {e}", g.name),
        }
    }
    with(&mut Engine::new(&libs, &dir, Where::Processor)?, job, tell)
}

struct Heard {
    /// So that quiet recordings are heard as well as loud ones.
    gain: f32,
    f0: Vec<f32>,
    parts: Vec<(usize, usize)>,
}

fn with(e: &mut Engine, job: &Job, tell: &dyn Fn(f64)) -> Result<(), String> {
    let voice = VOICES.get(job.voice).ok_or("There is no such voice")?;
    // The melody of everything first. Only one recording is in memory at a time.
    let mut all = Vec::new();
    for p in &job.pieces {
        let sound = read(&p.from)?;
        let top = sound.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let gain = (0.7 / top.max(1e-6)).min(40.0);
        let low: Vec<f32> = third(&sound).iter().map(|v| v * gain).collect();
        let f0 = e.melody(&low)?;
        let parts = pieces(&loudness(&sound, STEP), 12.0);
        all.push(Heard { gain, f0, parts });
        tell(0.0);
    }
    let total = all.iter().flat_map(|h| &h.parts).map(|(a, b)| b - a).sum::<usize>();
    if total == 0 {
        return Err("There is nothing to hear in it".into());
    }
    let by: Vec<f32> = job.pieces.iter().map(|p| shift(job, voice.pitch, middle(all.iter().zip(&job.pieces).filter(|(_, o)| o.who == p.who).flat_map(|(h, _)| h.f0.iter().copied())))).collect();
    let mut done = 0;
    let who = voice.mix();
    for ((h, p), by) in all.iter_mut().zip(&job.pieces).zip(by) {
        h.f0.iter_mut().for_each(|f| *f *= by);
        let sound = read(&p.from)?;
        let bad = |e: std::io::Error| format!("{}: {e}", p.to.display());
        let mut f = std::io::BufWriter::new(std::fs::File::create(&p.to).map_err(bad)?);
        let mut at = 0;
        for (a, b) in &h.parts {
            let mut y = e.speak(&sound, &h.f0, &who, (*a, *b), h.gain)?;
            soft(&mut y);
            y.truncate(sound.len().saturating_sub(a * STEP));
            write(&mut f, &y, a * STEP - at).map_err(bad)?;
            at = a * STEP + y.len();
            done += b - a;
            tell(done as f64 / total as f64);
        }
        write(&mut f, &[], sound.len().saturating_sub(at)).and_then(|()| f.flush()).map_err(bad)?;
    }
    Ok(())
}

/// How much higher somebody has to speak who speaks at `now`.
fn shift(job: &Job, to: f32, now: Option<f32>) -> f32 {
    let base = match now {
        Some(now) if !job.same_pitch => to / now,
        _ => 1.0,
    };
    base * (job.pitch / 12.0).exp2()
}

/// Silence, and then samples.
fn write(f: &mut impl Write, y: &[f32], silence: usize) -> std::io::Result<()> {
    std::io::copy(&mut std::io::Read::take(std::io::repeat(0), silence as u64 * 4), f)?;
    y.iter().try_for_each(|v| f.write_all(&v.clamp(-1.0, 1.0).to_le_bytes()))
}

/// Its ends slide in and out, so that nothing clicks.
fn soft(y: &mut [f32]) {
    const EDGE: usize = RATE / 250;
    let n = y.len();
    for (i, v) in y.iter_mut().enumerate() {
        *v *= ((i + 1).min(n - i) as f32 / EDGE as f32).min(1.0);
    }
}

pub(crate) fn survey(wav: &Path, out: &Path, hz: Option<f32>, who: &[String]) -> Result<(), String> {
    use crate::engine::SPEAKERS;
    install::graphs(&install::folder())?;
    let b = std::fs::read(wav).map_err(|e| e.to_string())?;
    let x: Vec<f32> = b[44..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect();
    let on = light::best_gpu().filter(|_| std::env::var_os("HALOS_VOICE_CPU").is_none()).map_or(Where::Processor, |g| Where::Card(g.adapter));
    let t = std::time::Instant::now();
    let mut e = Engine::new(&light::folder(), &install::folder(), on)?;
    // The same work wherever it is done, to compare.
    e.whole = 100;
    println!("{on:?}: awake after {:.1} s", t.elapsed().as_secs_f32());
    let gain = (0.7 / x.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-6)).min(40.0);
    let mut f0 = e.melody(&third(&x).iter().map(|v| v * gain).collect::<Vec<_>>())?;
    if let (Some(hz), Some(now)) = (hz, middle(f0.iter().copied())) {
        f0.iter_mut().for_each(|f| *f *= hz / now);
    }
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let mut one = |name: &str, m: &[f32; SPEAKERS], f0: &[f32]| -> Result<(), String> {
        let t = std::time::Instant::now();
        let y = e.speak(&x, f0, m, (0, x.len() / STEP), gain)?;
        println!("{name}: {:.2} s for {:.1} s", t.elapsed().as_secs_f32(), y.len() as f32 / RATE as f32);
        std::fs::write(out.join(format!("{name}.f32")), y.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()).map_err(|e| e.to_string())
    };
    let now = middle(f0.iter().copied()).ok_or("nobody speaks")?;
    let at = |f0: &[f32], hz: f32| f0.iter().map(|f| f * hz / now).collect::<Vec<_>>();
    if who.first().is_some_and(|w| w == "voices") {
        // The voices there are, each where it speaks.
        return VOICES.iter().try_for_each(|v| one(v.name, &v.mix(), &at(&f0, v.pitch)));
    }
    let all: Vec<String> = if who.is_empty() { (1..SPEAKERS).map(|i| i.to_string()).collect() } else { who.to_vec() };
    for w in &all {
        // "94+96@205": a mix, and where it speaks.
        let (of, hz) = w.split_once('@').map_or((w.as_str(), None), |(a, b)| (a, b.parse().ok()));
        let of: Vec<usize> = of.split('+').filter_map(|i| i.parse().ok()).filter(|i| *i < SPEAKERS).collect();
        one(w, &crate::voices::mix(&of), &hz.map_or(f0.clone(), |hz| at(&f0, hz)))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_changes_nothing_is_an_error_and_not_a_wait() {
        // Any program that ends without the lines: this test's own, asked for no tests.
        let me = std::env::current_exe().unwrap();
        let job = Job { pieces: vec![], voice: 0, pitch: 0.0, same_pitch: false };
        assert!(change(&me, &job, &|_| Ok(())).unwrap_err().contains("stopped"));
        assert_eq!(change(&me, &job, &|_| Err("Stopped".into())).unwrap_err(), "Stopped");
    }

    #[test]
    fn somebody_is_moved_to_where_the_voice_speaks() {
        let job = |pitch, same_pitch| Job { pieces: vec![], voice: 0, pitch, same_pitch };
        assert_eq!(shift(&job(0.0, false), 200.0, Some(100.0)), 2.0);
        assert_eq!(shift(&job(12.0, false), 200.0, Some(100.0)), 4.0);
        // Singing stays in its key; whispers have no pitch to move.
        assert_eq!((shift(&job(0.0, true), 200.0, Some(100.0)), shift(&job(-12.0, false), 200.0, None)), (1.0, 0.5));
    }

    #[test]
    fn what_comes_out_has_its_silences_and_soft_ends() {
        let mut y = vec![2.0f32; 1000];
        soft(&mut y);
        let mut b = Vec::new();
        write(&mut b, &y, 3).unwrap();
        let x: Vec<f32> = b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        assert!(x.len() == 1003 && x[..3] == [0.0; 3] && x[3] < 0.02 && x[1002] < 0.02 && x[500] == 1.0);
    }
}
