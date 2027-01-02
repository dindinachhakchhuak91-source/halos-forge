//! Mixing audio parts into stereo samples: what playback sends to the sound card and
//! what `audio_levels` measures for the AI.

use crate::cache::{BLOCK_SECS, Blocks, Key};
use crate::plan::AudioPart;

/// Of a sample: times that should be equal differ by less, so that clips join exactly.
const TINY: f64 = 1e-4;

/// Adds `parts` into `out` (stereo interleaved, `rate` Hz), starting at mix time `t0`
/// seconds. Parts whose block isn't decoded yet stay silent, and that block's key is
/// added to `want`. A clip at another speed is resampled (its pitch changes with it).
pub fn render(parts: &[AudioPart], blocks: &mut Blocks, rate: u32, t0: f64, out: &mut [f32], want: &mut Vec<Key>) {
    let n = out.len() / 2;
    let r = rate as f64;
    let per_block = BLOCK_SECS as u64 * rate as u64;
    for p in parts {
        let (a, b) = (p.start_secs(), p.start_secs() + p.mix_secs());
        let i0 = ((a - t0) * r - TINY).ceil().max(0.0) as usize;
        let i1 = (((b - t0) * r - TINY).ceil().max(0.0) as usize).min(n);
        let speed = p.rate();
        let mut cur: Option<(u64, crate::cache::Block)> = None;
        let mut missing: Option<u64> = None;
        let mut g = 0.0f32;
        for i in i0..i1 {
            let into = ((t0 + i as f64 / r) - a) * speed;
            if (i - i0).is_multiple_of(32) {
                g = 10f32.powf(p.gain_db(into) / 20.0);
            }
            let f = (p.source_secs + into) * r;
            let idx = (f + TINY).floor().max(0.0) as u64;
            let (bi, off) = (idx / per_block, (idx % per_block) as usize);
            if missing == Some(bi) {
                continue;
            }
            if cur.as_ref().is_none_or(|c| c.0 != bi) {
                let k = Key { path: p.path.clone(), filter: p.filter.clone(), rate, index: bi };
                match blocks.get(&k) {
                    Some(blk) => cur = Some((bi, blk)),
                    None => {
                        if !want.contains(&k) {
                            want.push(k);
                        }
                        missing = Some(bi);
                        continue;
                    }
                }
            }
            let blk = &cur.as_ref().unwrap().1;
            if off * 2 + 1 >= blk.len() {
                continue;
            }
            let (mut l, mut rr) = (blk[off * 2], blk[off * 2 + 1]);
            if speed != 1.0 && off * 2 + 3 < blk.len() {
                let t = (f - idx as f64).max(0.0) as f32;
                l += (blk[off * 2 + 2] - l) * t;
                rr += (blk[off * 2 + 3] - rr) * t;
            }
            out[i * 2] += l * g;
            out[i * 2 + 1] += rr * g;
        }
    }
}

/// The blocks `parts` read between mix times `from` and `from + secs`.
pub fn needed(parts: &[AudioPart], rate: u32, from: f64, secs: f64) -> Vec<Key> {
    let mut keys = Vec::new();
    for p in parts {
        let (a, b) = (p.start_secs().max(from), (p.start_secs() + p.mix_secs()).min(from + secs));
        if b <= a {
            continue;
        }
        let src = |t: f64| p.source_secs + (t - p.start_secs()) * p.rate();
        let (first, last) = ((src(a) / BLOCK_SECS as f64).floor() as u64, (src(b) / BLOCK_SECS as f64).floor() as u64);
        for index in first..=last {
            let k = Key { path: p.path.clone(), filter: p.filter.clone(), rate, index };
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
    }
    keys
}

/// Loudness of the mix over a stretch of time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Level {
    /// Start of the stretch, seconds.
    pub at: f64,
    /// Loudest sample, dBFS (-120 = silence).
    pub peak_db: f32,
    /// Average loudness (RMS), dBFS.
    pub rms_db: f32,
}

fn db(x: f32) -> f32 {
    if x <= 1e-6 { -120.0 } else { (20.0 * x.log10()).max(-120.0) }
}

/// Measures the mix from `from` to `to` seconds in steps of `step` seconds, decoding what
/// it needs (blocking). For tools, not playback.
pub fn levels(parts: &[AudioPart], from: f64, to: f64, step: f64) -> Vec<Level> {
    const RATE: u32 = 48000;
    let cache = crate::cache::shared();
    for k in needed(parts, RATE, from, to - from) {
        cache.get_now(&k);
    }
    let mut out = Vec::new();
    let mut t = from;
    while t < to - 1e-9 {
        let secs = step.min(to - t);
        let mut buf = vec![0.0f32; (secs * RATE as f64).round().max(1.0) as usize * 2];
        let mut want = Vec::new();
        {
            let mut blocks = cache.blocks().lock().unwrap();
            render(parts, &mut blocks, RATE, t, &mut buf, &mut want);
        }
        // A block evicted while measuring a long stretch: decode it and measure again.
        if !want.is_empty() {
            for k in &want {
                cache.get_now(k);
            }
            buf.iter_mut().for_each(|s| *s = 0.0);
            render(parts, &mut cache.blocks().lock().unwrap(), RATE, t, &mut buf, &mut Vec::new());
        }
        let peak = buf.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let rms = (buf.iter().map(|s| s * s).sum::<f32>() / buf.len() as f32).sqrt();
        out.push(Level { at: t, peak_db: db(peak), rms_db: db(rms) });
        t += step;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mix_follows_start_volume_and_fades() {
        if !halos_media::ffmpeg::available() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("halos-audio-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("tone.wav");
        crate::tone_wav(&wav, 6.0, 0.5);
        // Starts 0.5 s into the mix at -6 dB; a 6 s file crosses a block boundary.
        let part = AudioPart { path: wav.to_string_lossy().into_owned(), source_secs: 0.0, secs: 6.0, delay_ms: 500.0, volume_db: -6.0, speed: 100.0, ..Default::default() };
        let l = levels(std::slice::from_ref(&part), 0.0, 6.5, 0.5);
        assert_eq!(l.len(), 13);
        assert_eq!(l[0].peak_db, -120.0, "silent before the clip: {l:?}");
        for x in &l[1..] {
            assert!((x.peak_db + 12.0).abs() < 0.5, "0.5 at -6 dB is about -12 dBFS: {l:?}");
        }
        // No gap or jump where one block ends and the next begins (4 s).
        let mut blocks = crate::cache::shared().blocks().lock().unwrap();
        let mut buf = vec![0.0f32; 480 * 2];
        render(std::slice::from_ref(&part), &mut blocks, 48000, 4.5 - 0.005, &mut buf, &mut Vec::new());
        drop(blocks);
        let jumps = buf.chunks(2).collect::<Vec<_>>().windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0f32, f32::max);
        assert!(jumps < 0.05, "smooth across blocks: {jumps}");
        // A fade from 0 to -60 dB over the first 2 s of the clip.
        let fade = AudioPart { gain: vec![(0.0, 0.0), (2.0, -60.0)], ..part };
        let l = levels(&[fade], 0.5, 3.5, 1.0);
        assert!(l[0].rms_db > l[1].rms_db + 15.0 && l[1].rms_db > l[2].rms_db + 15.0, "{l:?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_split_clip_sounds_as_if_it_was_whole() {
        use halos_core::{Clip, ClipSource, Edit, MediaItem, MediaKind, Sequence, Track, TrackKind};
        if !halos_media::ffmpeg::available() {
            return;
        }
        let wav = std::env::temp_dir().join(format!("halos-split-test-{}.wav", std::process::id()));
        crate::tone_wav(&wav, 4.0, 0.5);
        let item = MediaItem::new("tone", wav.to_string_lossy(), MediaKind::Audio, "");
        let mut project = halos_core::Project::new("T");
        let seq: &mut Sequence = &mut project.sequences[0];
        let (t, c) = (Track::new(TrackKind::Audio, "A9"), Clip::new("t", ClipSource::Media(item.id), 0, 90));
        let (tid, id) = (t.id, c.id);
        let media = [item];
        halos_core::edit::apply(seq, &Edit::Batch(vec![Edit::AddTrack { track: t }, Edit::AddClip { track: tid, clip: c }])).unwrap();
        let hear = |seq: &Sequence| {
            let parts = crate::plan::audio_parts(seq, &media, 0, 90);
            levels(&parts, 0.0, 3.0, 1.0);
            let mut blocks = crate::cache::shared().blocks().lock().unwrap();
            let mut buf = vec![0.0f32; 48000 * 3 * 2];
            render(&parts, &mut blocks, 48000, 0.0, &mut buf, &mut Vec::new());
            buf
        };
        let whole = hear(seq);
        for at in [31, 50, 76] {
            let c = seq.tracks.iter().flat_map(|t| &t.clips).find(|c| c.contains(at)).unwrap().id;
            halos_core::edit::apply(seq, &Edit::Split { clip: c, at }).unwrap();
        }
        // A transition between two halves must not make it swell.
        let tr = halos_core::Transition { kind: "cross_dissolve".into(), duration: 10, params: vec![], pace: Default::default() };
        let e = halos_core::ops::set_transition(seq, id, false, Some(tr)).unwrap();
        halos_core::edit::apply(seq, &e).unwrap();
        let split = hear(seq);
        let worst = whole.iter().zip(&split).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(whole.iter().any(|v| v.abs() > 0.4) && worst < 1e-3, "off by {worst}");
        std::fs::remove_file(&wav).ok();
    }
}
