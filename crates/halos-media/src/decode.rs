//! Decoding video frames and still images into RGBA, with a shared frame cache.
//!
//! Each video is read by an `ffmpeg` process that outputs raw RGBA frames at the
//! sequence frame rate and the requested size. Reading forward (playback) just keeps
//! reading the pipe; jumping elsewhere restarts the process at the new position.

use std::collections::HashMap;
use std::io::Read;
use std::process::{Child, ChildStdout, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::ffmpeg;

/// An 8-bit RGBA picture (straight alpha).
#[derive(Debug, Clone, PartialEq)]
pub struct RgbaFrame {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl RgbaFrame {
    pub fn new(width: u32, height: u32) -> Self {
        RgbaFrame { width, height, data: vec![0; (width * height * 4) as usize] }
    }

    pub fn bytes(&self) -> usize {
        self.data.len()
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct FrameKey {
    path: Arc<str>,
    w: u32,
    h: u32,
    rate: (i64, i64),
    index: i64,
}

/// LRU cache of decoded frames, bounded by memory.
struct Cache {
    map: HashMap<FrameKey, (Arc<RgbaFrame>, u64)>,
    tick: u64,
    bytes: usize,
    budget: usize,
}

impl Cache {
    fn get(&mut self, k: &FrameKey) -> Option<Arc<RgbaFrame>> {
        self.tick += 1;
        let t = self.tick;
        self.map.get_mut(k).map(|(f, used)| {
            *used = t;
            f.clone()
        })
    }

    fn put(&mut self, k: FrameKey, f: Arc<RgbaFrame>) {
        self.tick += 1;
        self.bytes += f.bytes();
        if let Some((old, _)) = self.map.insert(k, (f, self.tick)) {
            self.bytes -= old.bytes();
        }
        if self.bytes > self.budget {
            // Evict the least recently used quarter in one pass.
            let mut by_age: Vec<(u64, FrameKey)> = self.map.iter().map(|(k, (_, t))| (*t, k.clone())).collect();
            by_age.sort_by_key(|(t, _)| *t);
            for (_, k) in by_age {
                if self.bytes <= self.budget * 3 / 4 {
                    break;
                }
                if let Some((f, _)) = self.map.remove(&k) {
                    self.bytes -= f.bytes();
                }
            }
        }
    }
}

struct Reader {
    child: Child,
    out: ChildStdout,
    /// Index of the frame the next read returns.
    next: i64,
    last: Option<Arc<RgbaFrame>>,
    eof: bool,
    used: Instant,
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct ReaderKey {
    path: Arc<str>,
    /// Who reads: two places of one file shown at once (in a transition) each need a
    /// process of their own, or they would restart it in turns.
    stream: u128,
    w: u32,
    h: u32,
    rate: (i64, i64),
}

/// How far ahead a running reader may skip instead of restarting (in frames).
const SKIP_AHEAD: i64 = 48;
const MAX_READERS: usize = 12;
/// A reader of the same file that stood still this long makes room for a new one.
const PASSED: Duration = Duration::from_millis(2500);
/// Pictures kept at their full size, to show them larger or smaller without reading the
/// file again. The newest one is kept whatever its size (20 megapixels are 76 MB).
const STILLS_BYTES: usize = 96 << 20;

/// A picture file as it was read (`None`: it can't be), and when it was last needed.
type Still = (Option<Arc<image::RgbaImage>>, Instant);

/// Decodes media for one consumer (preview or export). Safe to use from several threads;
/// each video gets its own reader.
pub struct Decoder {
    cache: Arc<Mutex<Cache>>,
    readers: Mutex<HashMap<ReaderKey, Arc<Mutex<Option<Reader>>>>>,
    stills: Mutex<HashMap<String, Still>>,
}

/// A frame cache shared by several decoders.
#[derive(Clone)]
pub struct SharedCache(Arc<Mutex<Cache>>);

impl SharedCache {
    pub fn new(budget_bytes: usize) -> Self {
        SharedCache(Arc::new(Mutex::new(Cache { map: HashMap::new(), tick: 0, bytes: 0, budget: budget_bytes })))
    }

    pub fn set_budget(&self, bytes: usize) {
        self.0.lock().unwrap().budget = bytes.max(64 << 20);
    }

    pub fn used_bytes(&self) -> usize {
        self.0.lock().unwrap().bytes
    }

    pub fn clear(&self) {
        let mut c = self.0.lock().unwrap();
        c.map.clear();
        c.bytes = 0;
    }
}

impl Decoder {
    pub fn new(cache: &SharedCache) -> Self {
        Decoder { cache: cache.0.clone(), readers: Mutex::new(HashMap::new()), stills: Mutex::new(HashMap::new()) }
    }

    /// Stops the reader processes and drops the full-size pictures nobody needed for
    /// `age`: an open FFmpeg holds 100 MB or more. They come back on demand.
    pub fn close_unused(&self, age: Duration) {
        // A reader that is busy is in use.
        self.readers.lock().unwrap().retain(|_, r| r.try_lock().map_or(true, |g| g.as_ref().is_some_and(|r| r.used.elapsed() < age)));
        self.stills.lock().unwrap().retain(|_, (_, used)| used.elapsed() < age);
    }

    /// Closes the readers not used for `recent`, except the `keep` used last: scrubbing
    /// over many videos would leave one FFmpeg open for each.
    pub fn close_beyond(&self, keep: usize, recent: Duration) {
        let mut readers = self.readers.lock().unwrap();
        if readers.len() <= keep {
            return;
        }
        let mut idle: Vec<(Option<Instant>, ReaderKey)> = readers.iter().filter_map(|(k, r)| r.try_lock().ok().map(|g| (g.as_ref().map(|r| r.used), k.clone()))).collect();
        idle.sort_by_key(|(used, _)| std::cmp::Reverse(*used));
        for (used, k) in idle.into_iter().skip(keep) {
            if used.is_none_or(|u| u.elapsed() >= recent) {
                readers.remove(&k);
            }
        }
    }

    /// Frees everything, decoded frames too.
    pub fn clear(&self) {
        self.close_unused(Duration::ZERO);
        SharedCache(self.cache.clone()).clear();
    }

    /// (reader processes, bytes of full-size pictures) held now.
    pub fn holds(&self) -> (usize, usize) {
        let stills = self.stills.lock().unwrap().values().filter_map(|(p, _)| p.as_ref().map(|p| p.as_raw().len())).sum();
        (self.readers.lock().unwrap().len(), stills)
    }

    /// Frame `index` (counted at `rate`, i.e. time = index / rate) of a video, scaled to
    /// `w`×`h`. Past the end of the video the last frame is returned.
    pub fn video_frame(&self, path: &str, rate: (i64, i64), index: i64, w: u32, h: u32) -> Option<Arc<RgbaFrame>> {
        self.stream_frame(0, path, rate, index, w, h)
    }

    /// Like [`Decoder::video_frame`], for one of several places of a file read at the same
    /// time: each `stream` reads on by itself.
    pub fn stream_frame(&self, stream: u128, path: &str, rate: (i64, i64), index: i64, w: u32, h: u32) -> Option<Arc<RgbaFrame>> {
        let (w, h) = (w.max(2) & !1, h.max(2) & !1);
        let index = index.max(0);
        let pkey: Arc<str> = path.into();
        let key = FrameKey { path: pkey.clone(), w, h, rate, index };
        if let Some(f) = self.cache.lock().unwrap().get(&key) {
            return Some(f);
        }
        let rkey = ReaderKey { path: pkey, stream, w, h, rate };
        let slot = {
            let mut readers = self.readers.lock().unwrap();
            if !readers.contains_key(&rkey) {
                readers.retain(|k, r| k.path != rkey.path || r.try_lock().map_or(true, |g| g.as_ref().is_some_and(|r| r.used.elapsed() < PASSED)));
            }
            if readers.len() >= MAX_READERS && !readers.contains_key(&rkey) {
                // Close the reader that was used longest ago (if it isn't busy).
                let oldest = readers
                    .iter()
                    .filter_map(|(k, r)| r.try_lock().ok().map(|g| (g.as_ref().map(|r| r.used), k.clone())))
                    .min_by_key(|(u, _)| *u)
                    .map(|(_, k)| k);
                if let Some(k) = oldest {
                    readers.remove(&k);
                }
            }
            readers.entry(rkey.clone()).or_insert_with(|| Arc::new(Mutex::new(None))).clone()
        };
        let mut guard = slot.lock().unwrap();
        // Another thread may have decoded it while we waited.
        if let Some(f) = self.cache.lock().unwrap().get(&key) {
            return Some(f);
        }
        let usable = guard.as_ref().is_some_and(|r| index >= r.next && index <= r.next + SKIP_AHEAD && !r.eof)
            || guard.as_ref().is_some_and(|r| r.eof && index >= r.next);
        if !usable {
            // Going backwards (reverse playback, scrubbing left): start a little earlier so
            // the frames just before this one get cached too.
            let backwards = guard.as_ref().is_some_and(|r| index < r.next);
            let back = if backwards { index.min(15) } else { 0 };
            *guard = None;
            *guard = spawn(path, rate, index - back, w, h);
        }
        let r = guard.as_mut()?;
        r.used = Instant::now();
        let size = (w * h * 4) as usize;
        while r.next <= index {
            if r.eof {
                return r.last.clone();
            }
            let mut buf = vec![0u8; size];
            if r.out.read_exact(&mut buf).is_err() {
                r.eof = true;
                return r.last.clone();
            }
            let f = Arc::new(RgbaFrame { width: w, height: h, data: buf });
            self.cache.lock().unwrap().put(FrameKey { index: r.next, ..key.clone() }, f.clone());
            r.last = Some(f);
            r.next += 1;
        }
        r.last.clone()
    }

    /// A still image scaled to `w`×`h`.
    pub fn still(&self, path: &str, w: u32, h: u32) -> Option<Arc<RgbaFrame>> {
        let (w, h) = (w.max(1), h.max(1));
        let key = FrameKey { path: path.into(), w, h, rate: (0, 0), index: -1 };
        if let Some(f) = self.cache.lock().unwrap().get(&key) {
            return Some(f);
        }
        let img = {
            let mut s = self.stills.lock().unwrap();
            if !s.contains_key(path) {
                let new = load_image(path).map(Arc::new);
                let size = |p: &Option<Arc<image::RgbaImage>>| p.as_ref().map_or(0, |p| p.as_raw().len());
                let mut all = size(&new) + s.values().map(|(p, _)| size(p)).sum::<usize>();
                while all > STILLS_BYTES {
                    let Some(oldest) = s.iter().filter(|(_, (p, _))| p.is_some()).min_by_key(|(_, (_, used))| *used).map(|(k, _)| k.clone()) else { break };
                    all -= s.remove(&oldest).map_or(0, |(p, _)| size(&p));
                }
                s.insert(path.to_string(), (new, Instant::now()));
            }
            let (img, used) = s.get_mut(path)?;
            *used = Instant::now();
            img.clone()?
        };
        let scaled = if img.width() == w && img.height() == h {
            img.as_ref().clone()
        } else {
            image::imageops::resize(img.as_ref(), w, h, image::imageops::FilterType::Triangle)
        };
        let f = Arc::new(RgbaFrame { width: w, height: h, data: scaled.into_raw() });
        self.cache.lock().unwrap().put(key, f.clone());
        Some(f)
    }
}

fn spawn(path: &str, rate: (i64, i64), index: i64, w: u32, h: u32) -> Option<Reader> {
    // A little early: a file's times are rounded (MKV: to 1/1000 s), and a frame that
    // begins just before the time asked for would be left out.
    let t = (index as f64 - 0.25).max(0.0) * rate.1 as f64 / rate.0 as f64;
    let vf = format!("fps={}/{},scale={w}:{h}:flags=bilinear,format=rgba", rate.0, rate.1);
    let mut child = ffmpeg::command("ffmpeg")
        .args(["-v", "error", "-nostdin", "-ss", &format!("{t:.6}"), "-i", &crate::packed::ffmpeg_input(path), "-an", "-sn", "-vf", &vf, "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let out = child.stdout.take()?;
    Some(Reader { child, out, next: index, last: None, eof: false, used: Instant::now() })
}

/// Loads a picture file, using the `image` crate and falling back to FFmpeg.
pub fn load_image(path: &str) -> Option<image::RgbaImage> {
    if crate::packed::parse(path).is_some() {
        // Inside a project file: decode from its bytes.
        if let Ok(img) = crate::packed::read(path).and_then(|b| image::load_from_memory(&b).map_err(std::io::Error::other)) {
            return Some(img.to_rgba8());
        }
    } else if let Ok(img) = image::open(path) {
        return Some(img.to_rgba8());
    }
    let out = ffmpeg::command("ffmpeg")
        .args(["-v", "error", "-i", &crate::packed::ffmpeg_input(path), "-frames:v", "1", "-f", "image2pipe", "-vcodec", "png", "pipe:1"])
        .stdout(Stdio::piped())
        .output()
        .ok()?;
    image::load_from_memory(&out.stdout).ok().map(|i| i.to_rgba8())
}

/// A small preview picture of a video (taken at `at` seconds) or image.
pub fn thumbnail(path: &str, is_video: bool, at: f64, w: u32, h: u32) -> Option<RgbaFrame> {
    if !is_video {
        let img = load_image(path)?;
        let s = image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle);
        return Some(RgbaFrame { width: w, height: h, data: s.into_raw() });
    }
    let vf = format!("scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,format=rgba");
    let run = |t: f64| {
        ffmpeg::command("ffmpeg")
            .args(["-v", "error", "-nostdin", "-ss", &format!("{t:.3}"), "-i", &crate::packed::ffmpeg_input(path), "-frames:v", "1", "-vf", &vf, "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
            .stdout(Stdio::piped())
            .output()
            .ok()
            .filter(|o| o.stdout.len() == (w * h * 4) as usize)
    };
    let out = run(at).or_else(|| run(0.0))?;
    Some(RgbaFrame { width: w, height: h, data: out.stdout })
}

/// Largest size with the aspect of `w`×`h` that fits inside `max_w`×`max_h`, rounded to
/// even numbers (FFmpeg's scaler wants those). Never upscales.
pub fn fit_size(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (max_w & !1, max_h & !1);
    }
    let s = (max_w as f64 / w as f64).min(max_h as f64 / h as f64).min(1.0);
    let even = |v: f64| ((v.round() as u32).max(2)) & !1;
    (even(w as f64 * s), even(h as f64 * s))
}

/// A small picture of an image file (first frame for GIFs) fitting inside
/// `max_w`×`max_h`, plus the image's original size.
pub fn image_thumbnail(path: &str, max_w: u32, max_h: u32) -> Option<(RgbaFrame, u32, u32)> {
    let img = load_image(path)?;
    let (ow, oh) = img.dimensions();
    let (w, h) = fit_size(ow, oh, max_w, max_h);
    // `thumbnail` is a fast box filter, made for big downscales.
    let t = image::imageops::thumbnail(&img, w, h);
    Some((RgbaFrame { width: w, height: h, data: t.into_raw() }, ow, oh))
}

/// A silent, looping, real-time-paced stream of small frames, for hover previews of
/// videos and animated GIFs. Stops the `ffmpeg` process when dropped.
pub struct PreviewStream {
    child: Child,
    out: ChildStdout,
    pub width: u32,
    pub height: u32,
}

impl PreviewStream {
    /// `max_fps` thins out high-frame-rate sources (e.g. 60 → 30) to save CPU.
    pub fn spawn(path: &str, w: u32, h: u32, src_fps: f64, max_fps: f64) -> Option<Self> {
        let (w, h) = (w.max(2) & !1, h.max(2) & !1);
        let fps = if src_fps > max_fps { format!("fps={max_fps},") } else { String::new() };
        let vf = format!("{fps}scale={w}:{h}:flags=bilinear,format=rgba");
        let mut child = ffmpeg::command("ffmpeg")
            // -re: decode at playback speed, not as fast as possible. -an: no sound.
            .args(["-v", "error", "-nostdin", "-re", "-stream_loop", "-1", "-i", &crate::packed::ffmpeg_input(path), "-an", "-sn", "-dn", "-vf", &vf, "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
            .stdout(Stdio::piped())
            .spawn()
            .ok()?;
        let out = child.stdout.take()?;
        Some(PreviewStream { child, out, width: w, height: h })
    }

    /// Blocks until the next frame arrives; `None` when the stream ended or failed.
    pub fn next_frame(&mut self) -> Option<RgbaFrame> {
        let mut data = vec![0u8; (self.width * self.height * 4) as usize];
        self.out.read_exact(&mut data).ok()?;
        Some(RgbaFrame { width: self.width, height: self.height, data })
    }
}

impl Drop for PreviewStream {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Audio peak levels (0..1), `per_sec` values per second, of the first audio stream: its
/// loudest channel at each moment. Channels are read as they are, never mixed: FFmpeg's
/// mixing to mono or stereo changes the level by 3 dB.
/// The samples are read as they come and never kept, so an hour of sound needs only
/// the peaks in memory (100 a second: about 1.4 MB).
pub fn waveform(path: &str, per_sec: u32) -> Option<Vec<f32>> {
    let sr = 8000u32;
    let input = crate::packed::ffmpeg_input(path);
    let probe = ffmpeg::command("ffprobe")
        .args(["-v", "error", "-select_streams", "a:0", "-show_entries", "stream=channels", "-of", "csv=p=0", &input])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let channels: usize = String::from_utf8_lossy(&probe.stdout).trim().parse().ok().filter(|c| (1..=64).contains(c))?;
    let mut child = ffmpeg::command("ffmpeg")
        .args(["-v", "error", "-nostdin", "-i", &input, "-map", "0:a:0", "-ar", &sr.to_string(), "-f", "f32le", "pipe:1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let bucket = (sr / per_sec.max(1)).max(1) as usize;
    let (mut peaks, mut peak, mut n) = (Vec::new(), 0.0f32, 0usize);
    let mut buf = vec![0u8; 64 * 1024];
    let mut carry = 0usize;
    loop {
        let got = match out.read(&mut buf[carry..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => k,
        };
        let have = carry + got;
        // Whole sample frames (one sample per channel) only; the rest waits for the next read.
        let frame = channels * 4;
        let whole = have / frame * frame;
        for f in buf[..whole].chunks_exact(frame) {
            peak = f.chunks_exact(4).fold(peak, |m, b| m.max(f32::from_le_bytes([b[0], b[1], b[2], b[3]]).abs()));
            n += 1;
            if n == bucket {
                peaks.push(peak.min(1.0));
                (peak, n) = (0.0, 0);
            }
        }
        buf.copy_within(whole..have, 0);
        carry = have - whole;
    }
    let _ = child.wait();
    if n > 0 {
        peaks.push(peak.min(1.0));
    }
    (!peaks.is_empty()).then_some(peaks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_places_of_a_file_read_side_by_side() {
        if !ffmpeg::available() {
            return;
        }
        let video = format!("{}/../../samples/Color_Bars.mp4", env!("CARGO_MANIFEST_DIR"));
        let d = Decoder::new(&SharedCache::new(64 << 20));
        let next = |stream: u128| {
            let r = d.readers.lock().unwrap();
            let r = r.iter().find(|(k, _)| k.stream == stream).expect("open").1.clone();
            let g = r.lock().unwrap();
            let g = g.as_ref().unwrap();
            (g.child.id(), g.next)
        };
        let get = |stream: u128, i: i64| d.stream_frame(stream, &video, (30, 1), i, 64, 36).unwrap();
        (get(1, 5), get(2, 70));
        let (a, b) = (next(1), next(2));
        for i in 1..20 {
            (get(1, 5 + i), get(2, 70 + i));
        }
        assert_eq!((next(1), next(2)), ((a.0, a.1 + 19), (b.0, b.1 + 19)), "neither restarted");
    }

    #[test]
    fn unused_pictures_and_readers_are_let_go() {
        let dir = halos_scratch::dir().join(format!("halos-stills-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let d = Decoder::new(&SharedCache::new(8 << 20));
        // 16 MB each: never more than the limit, however many are looked at.
        for k in 0..9u8 {
            let path = dir.join(format!("{k}.png"));
            image::RgbaImage::from_pixel(2048, 2048, image::Rgba([k, 0, 0, 255])).save(&path).unwrap();
            assert_eq!(d.still(&path.to_string_lossy(), 64, 64).unwrap().data[0], k);
        }
        let (_, bytes) = d.holds();
        assert!(bytes > 0 && bytes <= STILLS_BYTES, "{bytes}");
        assert!(d.still("nothing here.png", 64, 64).is_none());
        if ffmpeg::available() {
            let video = format!("{}/../../samples/Color_Bars.mp4", env!("CARGO_MANIFEST_DIR"));
            let first = d.video_frame(&video, (30, 1), 10, 64, 36).unwrap();
            d.close_unused(Duration::from_secs(60));
            assert_eq!(d.holds().0, 1, "in use a moment ago");
            // (Files of their own: readers of one file make room for each other on a slow computer.)
            for w in [32, 48, 80, 96] {
                let copy = dir.join(format!("{w}.mp4"));
                std::fs::copy(&video, &copy).unwrap();
                d.video_frame(&copy.to_string_lossy(), (30, 1), 10, w, 36).unwrap();
            }
            d.close_beyond(2, Duration::from_secs(60));
            assert_eq!(d.holds().0, 5, "all used a moment ago");
            d.close_beyond(2, Duration::ZERO);
            assert_eq!(d.holds().0, 2);
            d.clear();
            assert_eq!(d.holds(), (0, 0));
            assert_eq!(d.video_frame(&video, (30, 1), 10, 64, 36).unwrap(), first, "it comes back");
        }
        d.clear();
        assert_eq!(d.holds(), (0, 0));
        std::fs::remove_dir_all(&dir).ok();
    }
}
