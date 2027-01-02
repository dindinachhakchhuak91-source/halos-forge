//! Following what is outlined in one picture of a clip through the others, done by a program
//! of its own.

use std::io::Read;
use std::path::Path;
use std::process::Stdio;

use halos_core::Frame;
use halos_core::roto::{self, Fit, Outline};
use serde::{Deserialize, Serialize};

use crate::edge::{Picture, fill, refine};
use crate::install;
use crate::track::{Found, Seen, Tracker};

/// The argument that makes Halos only do one job of this and end.
pub const FOLLOW: &str = "--follow-outline";
const MARK: &str = "halos-roto ";

/// What to follow, and where. All frames are source frames in the sequence's rate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    /// The picture or video, as the project names it.
    pub source: String,
    pub still: bool,
    pub width: u32,
    pub height: u32,
    /// The sequence's frames per second, as a fraction.
    pub rate: (i64, i64),
    /// How big the picture is in the clip's own pixels, which outlines are in.
    pub size: [f32; 2],
    /// The picture that is outlined.
    pub at: Frame,
    /// It is followed from here ...
    pub from: Frame,
    /// ... up to here (not included).
    pub to: Frame,
    /// Every picture (1), or only every second and so on; outlines move on in between.
    pub step: Frame,
    pub outline: Outline,
    /// Take the outline as it is, instead of fitting it to what is roughly inside.
    pub exact: bool,
    /// Outlines corrected by hand elsewhere in the clip, to learn from and to leave alone.
    pub known: Vec<(Frame, Outline)>,
    /// How finely circles follow the shape: 1 is usual, 2 twice as fine.
    pub detail: f32,
    /// Numbers from here on are free for new circles.
    pub next_id: u32,
}

impl Job {
    /// How many pictures it takes.
    pub fn pictures(&self) -> usize {
        let step = self.step.max(1);
        (1 + (self.to - 1 - self.at).max(0) / step + (self.at - self.from).max(0) / step) as usize
    }

    /// The size it works in: big enough for a fine edge, small enough to be quick.
    fn working(&self) -> (usize, usize) {
        let (w, h) = (self.width.max(2) as f32, self.height.max(2) as f32);
        let k = (1280.0 / w.max(h)).min(1.0);
        (((w * k / 2.0).round() as usize * 2).max(2), ((h * k / 2.0).round() as usize * 2).max(2))
    }

    fn fit(&self) -> Fit {
        let k = self.size[0].max(self.size[1]) / 1920.0 / self.detail.clamp(0.25, 4.0);
        Fit { miss: 3.2 * k, gap: 14.0 * k }
    }
}

/// Has `program` (Halos itself) do the job. `each` gets every outline as it is found, and is
/// asked a few times a second whether to go on; an error from it stops the work.
pub fn follow(program: &Path, job: &Job, each: &mut dyn FnMut(Option<(Frame, Outline)>) -> Result<(), String>) -> Result<(), String> {
    let text = serde_json::to_string(job).map_err(|e| e.to_string())?;
    halos_encore::talk(halos_encore::Part::Rotoscope, program, FOLLOW, &text, MARK, "The computer may be out of memory: close other programs and try again", &mut |line| each(line.and_then(|l| serde_json::from_str(l).ok())))
}

/// The other side of [`follow`].
pub fn answer(job: &str) {
    let job = halos_encore::hear(job);
    let give = |f: Frame, o: &Outline| halos_encore::say(MARK, &serde_json::to_string(&(f, o)).unwrap_or_default());
    match serde_json::from_str::<Job>(&job).map_err(|e| e.to_string()).and_then(|j| work(&j, &give)) {
        Ok(()) => halos_encore::say(MARK, "done"),
        Err(e) => halos_encore::say(MARK, &format!("failed {}", e.replace(['\n', '\r'], " "))),
    }
}

/// Pictures of the clip from frame `from`, every `step`, `count` of them.
fn read(job: &Job, from: Frame, count: usize, each: &mut dyn FnMut(Frame, Picture) -> bool) -> Result<(), String> {
    let (w, h) = job.working();
    if job.still {
        let img = halos_media::decode::load_image(&job.source).ok_or("The picture can't be read")?;
        let rgba = Picture { w: img.width() as usize, h: img.height() as usize, rgb: img.as_raw().chunks_exact(4).flat_map(|p| [0, 1, 2].map(|c| (p[c] as u32 * p[3] as u32 / 255) as u8)).collect() };
        each(from, rgba.sized(w, h));
        return Ok(());
    }
    let (num, den) = job.rate;
    let mut run = halos_media::ffmpeg::command("ffmpeg")
        .args(["-v", "error", "-nostdin", "-ss", &format!("{:.6}", from as f64 * den as f64 / num as f64), "-i", &halos_media::packed::ffmpeg_input(&job.source), "-an", "-sn"])
        .args(["-vf", &format!("fps={num}/{},scale={w}:{h}:flags=area,format=rgb24", den * job.step), "-frames:v", &count.to_string(), "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("FFmpeg can't be started: {e}"))?;
    let mut out = run.stdout.take().ok_or("no pictures")?;
    for i in 0..count {
        let mut rgb = vec![0u8; w * h * 3];
        if out.read_exact(&mut rgb).is_err() || !each(from + i as Frame * job.step, Picture { w, h, rgb }) {
            break;
        }
    }
    drop(out);
    let _ = run.kill();
    let _ = run.wait();
    Ok(())
}

/// Pictures that fit in memory at once, for going backwards.
const BUNCH: usize = 24;

struct Look {
    at: Frame,
    pic: Picture,
    seen: Seen,
}

fn work(job: &Job, give: &dyn Fn(Frame, &Outline)) -> Result<(), String> {
    let step = job.step.max(1);
    // More threads than strong cores only get in each other's way.
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let (mut eye, mut tracker) = Tracker::new(&install::runtime(), &install::folder(), (cores / 2).clamp(1, 4))?;
    let ahead = ((job.to - 1 - job.at).max(0) / step) as usize;
    let behind = ((job.at - job.from).max(0) / step) as usize;
    // The closest ones teach it most.
    let mut known: Vec<&(Frame, Outline)> = job.known.iter().filter(|(f, o)| *f != job.at && !o.rings.is_empty()).collect();
    known.sort_by_key(|(f, _)| (f - job.at).abs());
    known.truncate(3);
    let lessons: Vec<Frame> = known.iter().map(|k| k.0).collect();
    std::thread::scope(|sc| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Result<Look, String>>(2);
        sc.spawn(move || {
            let mut look = |at: Frame, pic: Picture| {
                let seen = eye.look(&pic.square());
                tx.send(seen.map(|seen| Look { at, pic, seen })).is_ok()
            };
            let all = (|| -> Result<(), String> {
                for f in lessons {
                    read(job, f, 1, &mut look)?;
                }
                read(job, job.at, ahead + 1, &mut look)?;
                let mut left = behind;
                let mut end = job.at;
                while left > 0 {
                    let n = left.min(BUNCH);
                    let first = end - n as Frame * step;
                    let mut bunch = Vec::with_capacity(n);
                    read(job, first, n, &mut |f, p| {
                        bunch.push((f, p));
                        true
                    })?;
                    for (f, p) in bunch.into_iter().rev() {
                        if !look(f, p) {
                            return Ok(());
                        }
                    }
                    (left, end) = (left - n, first);
                }
                Ok(())
            })();
            if let Err(e) = all {
                let _ = tx.send(Err(e));
            }
        });
        follow_all(job, known, &mut tracker, rx, give)
    })
}

fn follow_all(job: &Job, known: Vec<&(Frame, Outline)>, tracker: &mut Tracker, looks: std::sync::mpsc::Receiver<Result<Look, String>>, give: &dyn Fn(Frame, &Outline)) -> Result<(), String> {
    let fit = job.fit();
    let mut id = job.next_id;
    let parts = |o: &Outline| fill(&o.rings.iter().map(|r| roto::line(r, fit.gap).iter().map(|(p, _)| [p[0] / job.size[0] + 0.5, p[1] / job.size[1] + 0.5]).collect()).collect::<Vec<_>>());
    let mut outline = |look: &Look, f: &Found, last: Option<&Outline>| -> Outline {
        let (w, h) = (look.pic.w, look.pic.h);
        let Some(c) = f.there.then(|| refine(&look.pic, &f.mask)).flatten() else { return Outline::default() };
        let (kx, ky) = (job.size[0] / w as f32, job.size[1] / h as f32);
        let lines: Vec<Vec<[f32; 2]>> = c.lines(w, h).into_iter().map(|l| l.into_iter().map(|p| [p[0] * kx - job.size[0] / 2.0, p[1] * ky - job.size[1] / 2.0]).collect()).collect();
        roto::follow(last, &lines, |p| c.soft([(p[0] + job.size[0] / 2.0) / kx, (p[1] + job.size[1] / 2.0) / ky]) * (kx + ky) / 2.0, fit, &mut id)
    };
    for k in &known {
        let Ok(look) = looks.recv() else { break };
        let look = look?;
        let f = tracker.given(&look.seen, parts(&k.1))?;
        tracker.show(&look.seen, &f)?;
    }
    let first = looks.recv().map_err(|_| "There is no picture to look at")??;
    let found = if job.exact { tracker.given(&first.seen, parts(&job.outline))? } else { tracker.pick(&first.seen, &parts(&job.outline))? };
    tracker.show(&first.seen, &found)?;
    let start = if job.exact { job.outline.clone() } else { Outline { hand: true, ..outline(&first, &found, None) } };
    if start.rings.is_empty() {
        return Err("Nothing was found inside the outline. Draw it closer around the subject".into());
    }
    give(job.at, &start);
    // The last two outlines: the newer one is only given once the one after it is known, which
    // shows what was trembling.
    let mut before = start.clone();
    let mut held: Option<(Frame, Outline)> = None;
    let mut backwards = false;
    let small = fit.miss * 1.5;
    for look in looks {
        let look = look?;
        if look.at < job.at && !backwards {
            backwards = true;
            if let Some((f, o)) = held.take() {
                give(f, &o);
            }
            tracker.rewind();
            before = start.clone();
        }
        let found = tracker.next(&look.seen)?;
        let now = match job.known.iter().find(|k| k.0 == look.at) {
            // Somebody already said where it is here.
            Some((_, o)) => o.clone(),
            None => outline(&look, &found, Some(held.as_ref().map_or(&before, |h| &h.1)).filter(|o| !o.rings.is_empty())),
        };
        if let Some((f, mut o)) = held.replace((look.at, now)) {
            if !o.hand {
                roto::steady(&before, &mut o, &held.as_ref().expect("just put there").1, small);
            }
            give(f, &o);
            before = o;
        }
    }
    if let Some((f, o)) = held {
        give(f, &o);
    }
    Ok(())
}
