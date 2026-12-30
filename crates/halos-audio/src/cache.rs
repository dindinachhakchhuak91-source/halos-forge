//! Decoded audio in blocks of a few seconds. FFmpeg decodes them on one worker thread
//! (asleep when there's nothing to do), and a size-capped cache keeps the most recently
//! used ones, so a long file never sits in memory whole.

use std::collections::{HashMap, HashSet, VecDeque};
use std::process::Stdio;
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// Seconds of audio per block.
pub const BLOCK_SECS: u32 = 4;
/// Most memory the decoded blocks may use (about 87 s of stereo audio at 48 kHz).
const CAP_BYTES: usize = 32 << 20;

/// One block: `index` counts blocks from the start of the file, at `rate` Hz.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Key {
    pub path: String,
    /// FFmpeg filters run on the sound ("" = none).
    pub filter: String,
    pub rate: u32,
    pub index: u64,
}

impl Key {
    /// Stereo frames per block at this key's rate.
    pub fn frames(&self) -> u64 {
        BLOCK_SECS as u64 * self.rate as u64
    }
}

/// Stereo interleaved samples. Shorter than a whole block at the end of a file, and empty
/// past it or when the file can't be read.
pub type Block = Arc<Vec<f32>>;

/// The decoded blocks, least recently used dropped first.
#[derive(Default)]
pub struct Blocks {
    map: HashMap<Key, (Block, u64)>,
    bytes: usize,
    tick: u64,
}

impl Blocks {
    pub fn get(&mut self, k: &Key) -> Option<Block> {
        self.tick += 1;
        let t = self.tick;
        self.map.get_mut(k).map(|e| {
            e.1 = t;
            e.0.clone()
        })
    }

    pub fn contains(&self, k: &Key) -> bool {
        self.map.contains_key(k)
    }

    pub fn insert(&mut self, k: Key, b: Block) {
        self.tick += 1;
        self.bytes += b.len() * 4;
        if let Some((old, _)) = self.map.insert(k, (b, self.tick)) {
            self.bytes -= old.len() * 4;
        }
        while self.bytes > CAP_BYTES && self.map.len() > 1 {
            let Some(oldest) = self.map.iter().min_by_key(|(_, (_, t))| *t).map(|(k, _)| k.clone()) else { break };
            if let Some((b, _)) = self.map.remove(&oldest) {
                self.bytes -= b.len() * 4;
            }
        }
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

#[derive(Default)]
struct Queue {
    todo: VecDeque<Key>,
    /// Queued or being decoded.
    busy: HashSet<Key>,
    worker: bool,
}

/// The blocks plus the worker that decodes them.
#[derive(Default)]
pub struct Cache {
    blocks: Mutex<Blocks>,
    queue: Mutex<Queue>,
    wake: Condvar,
}

/// The one cache the app's playback and the AI tools share.
pub fn shared() -> &'static Cache {
    static C: OnceLock<Cache> = OnceLock::new();
    C.get_or_init(Cache::default)
}

impl Cache {
    pub fn blocks(&self) -> &Mutex<Blocks> {
        &self.blocks
    }

    /// Asks for a block in the background; `urgent` ones (needed now) go first.
    pub fn request(&'static self, k: Key, urgent: bool) {
        if self.blocks.lock().unwrap().contains(&k) {
            return;
        }
        let mut q = self.queue.lock().unwrap();
        if !q.busy.insert(k.clone()) {
            return;
        }
        if urgent {
            q.todo.push_front(k);
        } else {
            q.todo.push_back(k);
        }
        if !q.worker {
            q.worker = true;
            std::thread::Builder::new().name("halos-audio-decode".into()).spawn(move || self.work()).expect("audio decode thread");
        }
        self.wake.notify_one();
    }

    fn work(&self) {
        loop {
            let k = {
                let mut q = self.queue.lock().unwrap();
                loop {
                    if let Some(k) = q.todo.pop_front() {
                        break k;
                    }
                    q = self.wake.wait(q).unwrap();
                }
            };
            let b = Arc::new(decode(&k));
            self.blocks.lock().unwrap().insert(k.clone(), b);
            self.queue.lock().unwrap().busy.remove(&k);
        }
    }

    /// The block, decoding it here and now if it isn't cached (for tools, not playback).
    pub fn get_now(&self, k: &Key) -> Block {
        if let Some(b) = self.blocks.lock().unwrap().get(k) {
            return b;
        }
        let b = Arc::new(decode(k));
        self.blocks.lock().unwrap().insert(k.clone(), b.clone());
        b
    }
}

/// Decodes one block with FFmpeg: stereo 32-bit float at the key's rate.
pub fn decode(k: &Key) -> Vec<f32> {
    let start = k.index as f64 * BLOCK_SECS as f64;
    // Filters remember what came before (echoes, compressors): run them in from a little
    // earlier, then drop that part, so blocks join without a seam.
    let lead = if k.filter.is_empty() { 0.0 } else { start.min(4.0) };
    let mut cmd = halos_media::ffmpeg::command("ffmpeg");
    cmd.args(["-v", "error", "-ss", &format!("{:.6}", start - lead), "-i", &halos_media::packed::ffmpeg_input(&k.path)]);
    if !k.filter.is_empty() {
        cmd.args(["-af", &format!("aresample=48000,{}", k.filter)]);
    }
    let out = cmd
        .args(["-t", &(BLOCK_SECS as f64 + lead).to_string(), "-vn", "-ac", "2", "-ar", &k.rate.to_string(), "-f", "f32le", "-"])
        .stdout(Stdio::piped())
        .output();
    match out {
        Ok(o) => {
            let mut v: Vec<f32> = o.stdout.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
            v.drain(..((lead * k.rate as f64).round() as usize * 2).min(v.len()));
            v.truncate(k.frames() as usize * 2);
            v
        }
        Err(_) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_drops_the_least_recently_used_blocks() {
        let mut b = Blocks::default();
        let key = |i| Key { path: "a.wav".into(), filter: String::new(), rate: 48000, index: i };
        let big = Arc::new(vec![0.0f32; CAP_BYTES / 4 / 3 + 1]);
        b.insert(key(0), big.clone());
        b.insert(key(1), big.clone());
        b.get(&key(0));
        b.insert(key(2), big.clone());
        // Three don't fit: block 1 was used longest ago.
        assert!(b.contains(&key(0)) && !b.contains(&key(1)) && b.contains(&key(2)));
        assert!(b.bytes() <= CAP_BYTES);
    }
}
