//! The map of a picture, or of the part of a video a clip uses, made by a program of its own.

use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use halos_effects::light::{self, Quality};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::install::{Progress, hex};
use crate::run::Runner;

/// The argument that makes Halos only make one map and end.
pub const MAKE: &str = "--make-normals";
/// What its lines start with, to tell them from what graphics drivers write.
const MARK: &str = "halos-normals ";
/// Bumped when maps come out differently, so that kept ones are made again.
const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    /// The picture or video, as the project names it.
    pub source: String,
    /// 1 High, 2 Detailed.
    pub quality: usize,
    pub width: u32,
    pub height: u32,
    /// The part of a video to make it for; none for a picture.
    pub part: Option<Part>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    /// Seconds into the video.
    pub start: f64,
    pub seconds: f64,
    /// Pictures per second, as a fraction.
    pub rate: (i64, i64),
}

impl Part {
    fn frames(&self) -> u64 {
        (self.seconds * self.rate.0 as f64 / self.rate.1 as f64).round().max(1.0) as u64
    }
}

impl Job {
    fn quality(&self) -> Quality {
        Quality::from_value(self.quality as f32)
    }

    /// How many pictures the model has to look at.
    pub fn pictures(&self) -> u64 {
        self.part.map_or(1, |p| p.frames())
    }

    /// The size the model sees: in steps of 28 pixels, which it wants. Videos are made
    /// smaller, as each second of them is many pictures.
    fn size(&self) -> (u32, u32) {
        let long = match (self.quality(), self.part.is_some()) {
            (Quality::Detailed, true) => 644.0,
            (_, true) => 560.0,
            (_, false) => 1064.0,
        };
        let (w, h) = (self.width.max(1) as f32, self.height.max(1) as f32);
        let k = long / w.max(h);
        let fit = |v: f32| ((v * k / 28.0).round() as u32).max(1) * 28;
        (fit(w), fit(h))
    }

    /// Where its map is kept: the same picture, part and quality is only made once.
    pub fn file(&self) -> PathBuf {
        let on_disk = halos_media::packed::parse(&self.source).map_or(self.source.clone(), |p| p.pack.to_string());
        let stamp = std::fs::metadata(on_disk).map(|m| (m.len(), m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis()))).unwrap_or_default();
        let name = hex(&Sha256::digest(format!("{VERSION} {stamp:?} {self:?}")))[..24].to_string();
        light::folder().join("Maps").join(format!("{name}.{}", if self.part.is_some() { "mp4" } else { "png" }))
    }
}

/// Makes the map with `program` (Halos itself), and says where it is. At once if it was
/// made before.
pub fn make(program: &Path, job: &Job, at: Progress) -> Result<PathBuf, String> {
    let out = job.file();
    if out.is_file() {
        return Ok(out);
    }
    at(0.0)?;
    let mut done = 0.0;
    talk(program, MAKE, &serde_json::to_string(job).map_err(|e| e.to_string())?, MARK, "The graphics card may be out of memory: close other programs and try again", &mut |line| {
        if let Some(v) = line.and_then(|l| l.parse().ok()) {
            done = v;
        }
        at(done)
    })?;
    if out.is_file() { Ok(out) } else { Err("The AI engine made no map".into()) }
}

/// Has `program` (Halos itself) do a job in a process of its own and hears its lines, those
/// that start with `mark`, until it says "done" or "failed ...". `each` also gets to say stop
/// a few times a second when there is no line. `why` is what may be wrong if it just ends.
pub fn talk(program: &Path, flag: &str, job: &str, mark: &'static str, why: &str, each: &mut dyn FnMut(Option<&str>) -> Result<(), String>) -> Result<(), String> {
    let mut c = Command::new(program);
    c.arg(flag);
    // A job can be longer than a command line may be.
    let long = job.len() > 8000;
    c.arg(if long { "-" } else { job }).stdin(if long { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window. Not below normal priority: on a busy computer that took five times as long.
        c.creation_flags(0x0800_0000);
    }
    let mut child = c.spawn().map_err(|e| format!("Can't start the AI engine: {e}"))?;
    if let Some(mut to) = child.stdin.take() {
        let job = job.to_string();
        std::thread::spawn(move || to.write_all(job.as_bytes()));
    }
    let lines = child.stdout.take().ok_or("no answer")?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for l in std::io::BufReader::new(lines).split(b'\n').map_while(Result::ok) {
            if let Some(l) = String::from_utf8_lossy(&l).trim().strip_prefix(mark)
                && tx.send(l.to_string()).is_err()
            {
                break;
            }
        }
    });
    let end = loop {
        let line = match rx.recv_timeout(std::time::Duration::from_millis(150)) {
            Ok(l) if l == "done" => break Ok(()),
            Ok(l) => match l.strip_prefix("failed ") {
                Some(e) => break Err(e.to_string()),
                None => Some(l),
            },
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
            Err(_) => break Err(format!("The AI engine stopped. {why}")),
        };
        if let Err(e) = each(line.as_deref()) {
            break Err(e);
        }
    };
    if end.is_err() {
        let _ = child.kill();
    }
    let _ = child.wait();
    end
}

/// The job somebody started this program with through [`talk`].
pub fn hear(job: &str) -> String {
    if job != "-" {
        return job.to_string();
    }
    let mut all = String::new();
    let _ = std::io::stdin().read_to_string(&mut all);
    all
}

/// Says a line to whoever started this program.
pub fn say(mark: &str, what: &str) {
    let mut o = std::io::stdout();
    // Nobody listens any more: the editor was closed, or the work isn't wanted.
    if writeln!(o, "{mark}{what}").and_then(|_| o.flush()).is_err() {
        std::process::exit(1);
    }
}

fn tell(what: &str) {
    say(MARK, what);
}

/// The other side of [`make`].
pub fn answer(job: &str) {
    match serde_json::from_str::<Job>(&hear(job)).map_err(|e| e.to_string()).and_then(|j| work(&j)) {
        Ok(()) => tell("done"),
        Err(e) => tell(&format!("failed {}", e.replace(['\n', '\r'], " "))),
    }
}

fn work(job: &Job) -> Result<(), String> {
    let q = job.quality();
    let dir = light::folder();
    let gpu = light::best_gpu().ok_or("No graphics card was found")?;
    let model = dir.join(light::model_file(q).ok_or("Standard needs no map")?);
    let (w, h) = job.size();
    let out = job.file();
    std::fs::create_dir_all(out.parent().ok_or("no folder")?).map_err(|e| e.to_string())?;
    let tmp = out.with_extension(if job.part.is_some() { "part.mp4" } else { "part.png" });
    // Before the model, which takes longer: is there a picture at all?
    let first = match job.part {
        Some(_) => None,
        None => Some(image::imageops::resize(&halos_media::decode::load_image(&job.source).ok_or("The picture can't be read")?, w, h, image::imageops::FilterType::Triangle).into_raw()),
    };
    let mut runner = Runner::new(&dir, &model, gpu.adapter, w, h)?;
    let made = match (job.part, first) {
        (Some(part), _) => video(job, part, &mut runner, &tmp),
        (None, Some(mut px)) => {
            ground(&mut px);
            let map = encode(&runner.run(&px)?);
            image::save_buffer(&tmp, &map, w, h, image::ExtendedColorType::Rgb8).map_err(|e| e.to_string())
        }
        _ => unreachable!("a picture was read above"),
    };
    if let Err(e) = made {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, &out).map_err(|e| e.to_string())
}

fn video(job: &Job, part: Part, runner: &mut Runner, out: &Path) -> Result<(), String> {
    let (w, h) = (runner.w, runner.h);
    let size = (w * h) as usize;
    let fps = format!("{}/{}", part.rate.0, part.rate.1);
    let no_ffmpeg = |e: std::io::Error| format!("FFmpeg can't be started: {e}");
    let mut read = halos_media::ffmpeg::command("ffmpeg")
        .args(["-v", "error", "-nostdin", "-ss", &format!("{:.6}", part.start), "-i", &halos_media::packed::ffmpeg_input(&job.source), "-an", "-sn"])
        .args(["-vf", &format!("fps={fps},scale={w}:{h}:flags=area,format=rgba"), "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(no_ffmpeg)?;
    let mut write = halos_media::ffmpeg::command("ffmpeg")
        .args(["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", &format!("{w}x{h}"), "-r", &fps, "-i", "pipe:0"])
        // Every color kept, and a full picture often, to jump around in it quickly.
        .args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "14", "-g", "30", "-pix_fmt", "yuv444p"])
        .arg(out)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(no_ffmpeg)?;
    let (mut from, mut to) = (read.stdout.take().ok_or("no pictures")?, write.stdin.take().ok_or("no way to write")?);
    let all = part.frames();
    let mut steady = Steady::default();
    let mut px = vec![0u8; size * 4];
    let mut made = 0;
    let result = (|| {
        while made < all && from.read_exact(&mut px).is_ok() {
            ground(&mut px);
            let mut n = runner.run(&px)?;
            steady.calm(&px, &mut n);
            to.write_all(&encode(&n)).map_err(|e| format!("The map can't be written: {e}"))?;
            made += 1;
            tell(&format!("{:.4}", made as f64 / all as f64));
        }
        if made == 0 { Err("The video can't be read".to_string()) } else { Ok(()) }
    })();
    drop((from, to));
    let _ = read.kill();
    let _ = read.wait();
    let ok = write.wait().is_ok_and(|s| s.success());
    result?;
    if ok { Ok(()) } else { Err("The map can't be written".into()) }
}

/// See-through parts stand on gray: what their colors say is nothing anybody sees.
fn ground(px: &mut [u8]) {
    for p in px.chunks_exact_mut(4).filter(|p| p[3] < 255) {
        let a = p[3] as u32;
        for c in &mut p[..3] {
            *c = ((*c as u32 * a + 128 * (255 - a)) / 255) as u8;
        }
        p[3] = 255;
    }
}

/// Directions as colors, as every 3D program writes them: red to the right, green up, blue
/// to the camera. The model's point down and away.
fn encode(n: &[[f32; 3]]) -> Vec<u8> {
    n.iter()
        .flat_map(|v| {
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            let u = if l.is_finite() && l > 1e-4 { [v[0] / l, -v[1] / l, -v[2] / l] } else { [0.0, 0.0, 1.0] };
            u.map(|c| ((c * 0.5 + 0.5) * 255.0).round() as u8)
        })
        .collect()
}

/// The model sees every picture for the first time, so what stands still would shimmer a
/// little. Where the picture stays the same, the surface mostly does too.
#[derive(Default)]
struct Steady {
    last: Option<(Vec<u8>, Vec<[f32; 3]>)>,
}

impl Steady {
    fn calm(&mut self, px: &[u8], n: &mut Vec<[f32; 3]>) {
        if let Some((was, old)) = &self.last {
            for (i, v) in n.iter_mut().enumerate() {
                let d = (0..3).map(|c| px[i * 4 + c].abs_diff(was[i * 4 + c])).max().unwrap_or(0) as f32;
                // All of it up to the noise of a camera, nothing once something moved.
                let keep = 0.75 * (1.0 - ((d - 6.0) / 18.0).clamp(0.0, 1.0));
                if keep > 0.0 && old[i].iter().all(|x| x.is_finite()) {
                    *v = std::array::from_fn(|c| v[c] + (old[i][c] - v[c]) * keep);
                }
            }
        }
        self.last = Some((px.to_vec(), n.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(w: u32, h: u32, part: Option<Part>) -> Job {
        Job { source: "nowhere.mp4".into(), quality: 1, width: w, height: h, part }
    }

    #[test]
    fn sizes_are_what_the_model_wants_and_keep_the_shape() {
        let part = Some(Part { start: 1.5, seconds: 2.0, rate: (30000, 1001) });
        for (w, h) in [(1920, 1080), (1080, 1920), (500, 500), (4000, 100), (0, 0)] {
            for p in [None, part] {
                let (a, b) = job(w, h, p).size();
                assert!(a % 28 == 0 && b % 28 == 0 && a >= 28 && b >= 28 && a.max(b) <= 1064, "{a}x{b}");
            }
        }
        assert_eq!((job(1920, 1080, part).size(), job(1920, 1080, part).pictures()), ((560, 308), 60));
        // Another part or quality is another map.
        let (a, b) = (job(1920, 1080, part), job(1920, 1080, None));
        assert!(a.file() == a.clone().file() && a.file() != b.file() && a.file() != Job { quality: 2, ..a.clone() }.file());
    }

    #[test]
    fn directions_become_the_usual_colors() {
        // To the camera, right, and up.
        assert_eq!(encode(&[[0.0, 0.0, -1.0], [2.0, 0.0, 0.0], [0.0, -1.0, 0.0]]), [128, 128, 255, 255, 128, 128, 128, 255, 128]);
        assert_eq!(encode(&[[f32::NAN, 0.0, 0.0]]), [128, 128, 255], "what the model doesn't know is flat");
        let mut px = [200, 200, 200, 0, 200, 10, 10, 255];
        ground(&mut px);
        assert_eq!(px, [128, 128, 128, 255, 200, 10, 10, 255]);
    }

    #[test]
    fn what_stands_still_is_calmed_and_what_moves_is_not() {
        let mut s = Steady::default();
        let still = [100u8, 100, 100, 255, 100, 100, 100, 255];
        s.calm(&still, &mut vec![[0.0, 0.0, -1.0]; 2]);
        let mut n = vec![[1.0, 0.0, 0.0]; 2];
        s.calm(&[102, 100, 100, 255, 180, 100, 100, 255], &mut n);
        assert!(n[0][0] < 0.3 && n[1] == [1.0, 0.0, 0.0], "{n:?}");
    }

    #[test]
    fn a_program_that_makes_nothing_is_an_error_and_not_a_wait() {
        // Any program that ends without the lines: this test's own, asked for no tests.
        let me = std::env::current_exe().unwrap();
        assert!(make(&me, &job(640, 360, None), &|_| Ok(())).unwrap_err().contains("stopped"));
        assert_eq!(make(&me, &job(640, 360, None), &|_| Err("Stopped".into())).unwrap_err(), "Stopped");
    }
}
