//! Takes a finished sound apart: the voice from the music, drums and bass from the rest,
//! talking from film sound. What repeats is music, what stands in the middle and moves
//! like a voice is the voice (after Rafii and Pardo's REPET, and Fitzgerald's harmonic and
//! percussive separation), with the help of a small network that knows voices (RNNoise).
//! The parts always add up to the whole again.

use std::path::PathBuf;
use std::sync::Arc;

use halos_core::sound::Kind;

use crate::filters::{RATE, S};
use crate::measure::Work;
use crate::pcm::Pcm;
use crate::spectrum::{C, hann, plan};
use crate::wav::{Bits, Wav};

pub const WAYS: [(&str, &str); 4] = [
    ("Voice and Music", "Two tracks: the voice, and all the rest"),
    ("Every Instrument", "Voice, drums, bass and the rest"),
    ("Every Speaker", "One track for each person talking"),
    ("Film Sound", "Talking, music and effects"),
];

const N: usize = 4096;
const HOP: usize = 1024;
const BINS: usize = N / 2 + 1;
/// Pieces of the sound worked on at once, and how many of them blend into the next.
const LONG: usize = 2600;
const BLEND: usize = 96;

/// The parts one way makes: name and what they are.
pub fn parts(way: usize) -> &'static [(&'static str, Kind)] {
    match way {
        0 => &[("Voice", Kind::Voice), ("Music", Kind::Music)],
        1 => &[("Voice", Kind::Voice), ("Drums", Kind::Music), ("Bass", Kind::Music), ("Rest", Kind::Music)],
        _ => &[("Talking", Kind::Voice), ("Music", Kind::Music), ("Effects", Kind::Effects)],
    }
}

/// Splits a file into files of their own, beside each other in Music, Halos.
pub fn split(p: &Arc<Pcm>, name: &str, way: usize, work: &Work) -> Result<Vec<(PathBuf, &'static str, Kind)>, String> {
    let parts = parts(way);
    let dir = crate::synth::folder().join("Split");
    std::fs::create_dir_all(&dir).map_err(|e| format!("can't make {}: {e}", dir.display()))?;
    let id = p.path.file_stem().map_or(String::new(), |s| s.to_string_lossy().chars().take(6).collect());
    let name = crate::save::file_name(name);
    let files: Vec<PathBuf> = parts.iter().map(|x| dir.join(format!("{name} {} {id}.wav", x.0))).collect();
    let tmp: Vec<PathBuf> = files.iter().map(|f| f.with_extension("part")).collect();
    let go = || -> Result<(), String> {
        let mut out = Vec::new();
        for t in &tmp {
            out.push(Wav::create(t, RATE, 2, Bits::F32).map_err(|e| e.to_string())?);
        }
        take_apart(p, way, work, |k, x| out[k].write(x.as_flattened()).map_err(|e| format!("the disk is full? {e}")))?;
        for w in out {
            w.finish().map_err(|e| e.to_string())?;
        }
        Ok(())
    };
    if let Err(e) = go() {
        tmp.iter().for_each(|t| drop(std::fs::remove_file(t)));
        return Err(e);
    }
    for (t, f) in tmp.iter().zip(&files) {
        std::fs::rename(t, f).map_err(|e| e.to_string())?;
    }
    Ok(files.into_iter().zip(parts).map(|(f, x)| (f, x.0, x.1)).collect())
}

/// How likely somebody talks or sings, for every hop, and what a network trained on voices
/// keeps of the sound (its middle).
fn talks(p: &Pcm) -> (Vec<f32>, Vec<f32>) {
    let mut d = nnnoiseless::DenoiseState::new();
    let mut out = [0.0f32; 480];
    let mut x = [0.0f32; 480];
    let mut buf = vec![[0.0; 2]; 480];
    let n = p.frames as usize / 480 + 1;
    let mut kept = vec![0.0f32; n * 480 + 960];
    let raw: Vec<f32> = (0..n)
        .map(|i| {
            p.read(i as i64 * 480, &mut buf);
            x.iter_mut().zip(&buf).for_each(|(x, s)| *x = (s[0] + s[1]) * 0.5 * 32767.0);
            let v = d.process_frame(&mut out, &x);
            // It is one frame late.
            if i > 0 {
                kept[(i - 1) * 480..i * 480].iter_mut().zip(&out).for_each(|(k, o)| *k = o / 32767.0);
            }
            v
        })
        .collect();
    // Widened: the start and end of a word count too.
    let at = |i: usize| raw[i.saturating_sub(14)..(i + 14).min(n)].iter().copied().fold(0.0, f32::max);
    ((0..p.frames as usize / HOP + 8).map(|k| at((k * HOP / 480).min(n - 1))).collect(), kept)
}

/// Works out the parts, a piece at a time; `out` gets the number of the part and its samples.
fn take_apart(p: &Arc<Pcm>, way: usize, work: &Work, mut out: impl FnMut(usize, &[S]) -> Result<(), String>) -> Result<(), String> {
    let total = p.frames as usize;
    let frames = total / HOP + N / HOP + 1;
    let count = parts(way).len();
    let (talk, net) = talks(p);
    work.at(0.05)?;
    // Both sides nearly the same: where things stand says nothing.
    let mut same = (0.0f64, 0.0f64);
    let mut b = vec![[0.0; 2]; 4096];
    for i in 0..200 {
        p.read((total * i / 200) as i64, &mut b);
        b.iter().for_each(|s| { same.0 += ((s[0] - s[1]) as f64).powi(2); same.1 += ((s[0] + s[1]) as f64).powi(2); });
    }
    let wide = same.0 > same.1 * 0.0005;
    let step = LONG - BLEND;
    let blocks: Vec<usize> = (0..frames.div_ceil(step)).map(|k| k * step).collect();
    // A few blocks side by side, written in order.
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 6);
    let mut tail: Vec<Vec<S>> = vec![vec![[0.0; 2]; N]; count];
    let mut kept: Option<Vec<Vec<f32>>> = None;
    let mut done = 0usize;
    for (g, group) in blocks.chunks(threads).enumerate() {
        let masks: Vec<Block> = std::thread::scope(|sc| {
            let (talk, net) = (&talk, &net);
            let hands: Vec<_> = group.iter().map(|&from| sc.spawn(move || Block::new(p, from, LONG.min(frames - from), way, wide, talk, net))).collect();
            hands.into_iter().map(|h| h.join().expect("it doesn't fail")).collect()
        });
        work.at(0.05 + 0.95 * ((g * threads + group.len() / 2) as f64 / blocks.len() as f64).min(1.0))?;
        for m in masks {
            let whole = m.len == frames - m.from;
            let end = if whole { m.len } else { step.min(m.len) };
            for k in 0..count {
                let (_, inv) = plan(N);
                let win = hann(N);
                let mut time = vec![0.0f32; N];
                let mut spec = vec![C::default(); BINS];
                for t in 0..end {
                    for ch in 0..2 {
                        for b in 0..BINS {
                            let mut g = m.masks[k][t * BINS + b];
                            if let Some(o) = kept.as_ref().filter(|_| t < BLEND) {
                                let u = t as f32 / BLEND as f32;
                                g = g * u + o[k][t * BINS + b] * (1.0 - u);
                            }
                            spec[b] = m.x[ch][t * BINS + b] * g;
                        }
                        spec[0].im = 0.0;
                        spec[BINS - 1].im = 0.0;
                        let _ = inv.process(&mut spec, &mut time);
                        // Hann at both ends, four over each other: 1.5 times.
                        let s = 1.0 / (N as f32 * 1.5);
                        for i in 0..N {
                            tail[k][i][ch] += time[i] * win[i] * s;
                        }
                    }
                    // The first pieces begin before the sound does.
                    let at = (m.from + t) as i64 * HOP as i64 - (N - HOP) as i64;
                    let (a, b) = ((-at).clamp(0, HOP as i64) as usize, (total as i64 - at).clamp(0, HOP as i64) as usize);
                    if a < b {
                        out(k, &tail[k][a..b])?;
                        done += (k == 0) as usize * (b - a);
                    }
                    tail[k].copy_within(HOP.., 0);
                    tail[k][N - HOP..].fill([0.0; 2]);
                }
            }
            kept = (!whole).then(|| m.masks.iter().map(|x| x[end * BINS..].to_vec()).collect());
        }
    }
    debug_assert_eq!(done, total);
    work.at(1.0)
}

/// Some pieces of the sound and what of them belongs to each part.
struct Block {
    from: usize,
    len: usize,
    x: [Vec<C>; 2],
    masks: Vec<Vec<f32>>,
}

impl Block {
    fn new(p: &Pcm, from: usize, len: usize, way: usize, wide: bool, talk: &[f32], net: &[f32]) -> Block {
        let (fwd, _) = plan(N);
        let win = hann(N);
        let mut x = [vec![C::default(); len * BINS], vec![C::default(); len * BINS]];
        let mut mag = vec![0.0f32; len * BINS];
        let mut mid = vec![1.0f32; len * BINS];
        let mut buf = vec![[0.0; 2]; N];
        let mut time = vec![0.0f32; N];
        let mut netm = vec![0.0f32; len * BINS];
        let mut spec = vec![C::default(); BINS];
        for t in 0..len {
            let at = (from + t) as i64 * HOP as i64 - (N - HOP) as i64;
            time.iter_mut().zip(&win).enumerate().for_each(|(i, (o, w))| *o = usize::try_from(at + i as i64).ok().and_then(|k| net.get(k)).copied().unwrap_or(0.0) * w);
            let _ = fwd.process(&mut time, &mut spec);
            for b in 0..BINS {
                netm[t * BINS + b] = spec[b].norm();
            }
            p.read((from + t) as i64 * HOP as i64 - (N - HOP) as i64, &mut buf);
            for ch in 0..2 {
                time.iter_mut().zip(&buf).zip(&win).for_each(|((o, s), w)| *o = s[ch] * w);
                let _ = fwd.process(&mut time, &mut x[ch][t * BINS..(t + 1) * BINS]);
            }
            for b in 0..BINS {
                let (l, r) = (x[0][t * BINS + b], x[1][t * BINS + b]);
                let e = l.norm_sqr() + r.norm_sqr();
                mag[t * BINS + b] = (e / 2.0).sqrt();
                if wide {
                    // 1 in the middle, 0 at the sides or when they don't go together.
                    mid[t * BINS + b] = (2.0 * (l * r.conj()).re / (e + 1e-12)).clamp(0.0, 1.0).powi(6);
                }
            }
        }
        let perc = percussive(&mag, len);
        let back = repeats(&mag, len);
        let count = parts(way).len();
        let mut masks = vec![vec![0.0f32; len * BINS]; count];
        let per = RATE as f32 / N as f32;
        for t in 0..len {
            let speaks = talk.get(from + t).copied().unwrap_or(0.0);
            // A voice in a film has to be clear; under music it hides more.
            let gate = if way > 1 { ((speaks - 0.35) / 0.35).clamp(0.0, 1.0) } else { 0.06 + 0.94 * ((speaks - 0.12) / 0.4).clamp(0.0, 1.0) };
            for b in 0..BINS {
                let i = t * BINS + b;
                let hz = b as f32 * per;
                let (m, r) = (mag[i], back[i]);
                let f = (m - r).max(0.0);
                let new = f * f / (f * f + (1.6 * r).powi(2) + 1e-12);
                // What the network hears as a voice, less what repeats or stands at a side.
                let own = (netm[i] / (m + 1e-9)).min(1.0) * (0.35 + 0.65 * new) * mid[i].sqrt();
                let low = ((hz - 85.0) / 40.0).clamp(0.0, 1.0);
                let v = (own * low * gate).clamp(0.0, 1.0);
                let rest = 1.0 - v;
                match way {
                    0 => (masks[0][i], masks[1][i]) = (v, rest),
                    1 => {
                        let d = {
                            let q = perc[i];
                            q * q / (q * q + (1.0 - q).powi(2) + 1e-9)
                        };
                        let bass = (1.0 - d) * ((260.0 - hz) / 110.0).clamp(0.0, 1.0);
                        masks[0][i] = v;
                        masks[1][i] = rest * d;
                        masks[2][i] = rest * bass;
                        masks[3][i] = rest * (1.0 - d - bass).max(0.0);
                    }
                    _ => {
                        // What repeats or holds its tone is music; the rest are effects.
                        let q = 1.0 - perc[i];
                        let held = (r / (m + 1e-9)).clamp(0.0, 1.0);
                        let song = (held * 0.7 + q * 0.6 - 0.25).clamp(0.0, 1.0).powi(2);
                        masks[0][i] = v;
                        masks[1][i] = rest * song;
                        masks[2][i] = rest * (1.0 - song);
                    }
                }
            }
        }
        for m in &mut masks {
            smooth(m, len);
        }
        // Smoothing keeps their sum, but for the last bits.
        for i in 0..len * BINS {
            let s: f32 = masks.iter().map(|m| m[i]).sum();
            masks.iter_mut().for_each(|m| m[i] /= s.max(1e-6));
        }
        Block { from, len, x, masks }
    }
}

/// Takes the sharp corners off a mask: they would twitter.
fn smooth(m: &mut [f32], len: usize) {
    let was = m.to_vec();
    for t in 0..len {
        let (a, z) = (t.saturating_sub(1) * BINS, (t + 1).min(len - 1) * BINS);
        for b in 1..BINS - 1 {
            let i = t * BINS + b;
            m[i] = was[i] * 0.5 + (was[i - 1] + was[i + 1]) * 0.125 + (was[a + b] + was[z + b]) * 0.125;
        }
    }
}

/// How much of every bin is a hit and not a held tone: 0 to 1.
fn percussive(mag: &[f32], len: usize) -> Vec<f32> {
    const T: usize = 8;
    const F: usize = 8;
    let mut out = vec![0.0; mag.len()];
    let mut w = Vec::with_capacity(T.max(F) * 2 + 1);
    let middle = |w: &mut Vec<f32>| {
        let k = w.len() / 2;
        *w.select_nth_unstable_by(k, f32::total_cmp).1
    };
    for t in 0..len {
        for b in 0..BINS {
            w.clear();
            w.extend((t.saturating_sub(T)..(t + T + 1).min(len)).map(|k| mag[k * BINS + b]));
            let h = middle(&mut w);
            w.clear();
            w.extend_from_slice(&mag[t * BINS + b.saturating_sub(F)..t * BINS + (b + F + 1).min(BINS)]);
            let p = middle(&mut w);
            out[t * BINS + b] = p * p / (h * h + p * p + 1e-12);
        }
    }
    out
}

/// What is there again at moments that sound alike: the music under a voice.
fn repeats(mag: &[f32], len: usize) -> Vec<f32> {
    // Compared in about 90 bands, as an ear would.
    let edges: Vec<usize> = (0..=90).map(|k| (4.0 * (BINS as f32 / 4.0 * 0.6).powf(k as f32 / 90.0)) as usize + k / 8).collect();
    let bands = edges.len() - 1;
    let mut small = vec![0.0f32; len * bands];
    for t in 0..len {
        let o = &mut small[t * bands..(t + 1) * bands];
        for (k, o) in o.iter_mut().enumerate() {
            let (a, b) = (edges[k], edges[k + 1].max(edges[k] + 1).min(BINS));
            *o = (mag[t * BINS + a.min(b - 1)..t * BINS + b].iter().sum::<f32>() + 1e-6).ln();
        }
        let mean = o.iter().sum::<f32>() / bands as f32;
        o.iter_mut().for_each(|v| *v -= mean);
        let n = o.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
        o.iter_mut().for_each(|v| *v /= n);
    }
    // At least a second away: right beside it everything is alike.
    let near = RATE as usize / HOP;
    let mut out = vec![0.0; mag.len()];
    let mut far: Vec<(f32, usize)> = Vec::new();
    let mut w = Vec::new();
    for t in 0..len {
        let me = &small[t * bands..(t + 1) * bands];
        far.clear();
        far.extend((0..len).filter(|k| k.abs_diff(t) > near).map(|k| (me.iter().zip(&small[k * bands..(k + 1) * bands]).map(|(a, b)| a * b).sum::<f32>(), k)));
        const BEST: usize = 24;
        if far.len() > BEST {
            far.select_nth_unstable_by(BEST, |a, b| b.0.total_cmp(&a.0));
            far.truncate(BEST);
        }
        for b in 0..BINS {
            let m = mag[t * BINS + b];
            out[t * BINS + b] = if far.is_empty() {
                0.0
            } else {
                w.clear();
                w.extend(far.iter().map(|f| mag[f.1 * BINS + b]));
                let k = w.len() / 2;
                w.select_nth_unstable_by(k, f32::total_cmp).1.min(m)
            };
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::db;
    use crate::filters::tests::rms;
    use crate::pcm::keep;
    use crate::repair::tests::talking;
    use crate::synth;

    /// How far `y` is from `x`, in dB: higher is nearer (as loud as fits best).
    fn like(x: &[S], y: &[S]) -> f32 {
        let (mut xy, mut xx) = (0.0f64, 0.0f64);
        x.iter().flatten().zip(y.iter().flatten()).for_each(|(a, b)| { xy += (*a * *b) as f64; xx += (*a * *a) as f64; });
        let g = (xy / xx.max(1e-12)) as f32;
        let d: Vec<S> = x.iter().zip(y).map(|(a, b)| [a[0] * g - b[0], a[1] * g - b[1]]).collect();
        db(rms(x) * g / rms(&d).max(1e-9))
    }

    fn apart(x: &[S], way: usize) -> Vec<Vec<S>> {
        let mut out = vec![Vec::new(); parts(way).len()];
        take_apart(&keep(x), way, &Work::default(), |k, x| { out[k].extend(x); Ok(()) }).unwrap();
        out
    }

    #[test]
    fn a_voice_is_taken_out_of_music() {
        let v = talking();
        let n = v.len();
        let mut worst = f32::MAX;
        for song in ["City Walk", "Paper Planes"] {
            let m = synth::render(synth::named(song).unwrap(), &synth::Wish::default());
            let from = 48000 * 20;
            let m = &m[from..from + n];
            // As loud as each other.
            let g = rms(&v) / rms(m);
            let m: Vec<S> = m.iter().map(|s| [s[0] * g, s[1] * g]).collect();
            for mono in [false, true] {
                let m: Vec<S> = if mono { m.iter().map(|s| [(s[0] + s[1]) / 2.0; 2]).collect() } else { m.clone() };
                let x: Vec<S> = v.iter().zip(&m).map(|(a, b)| [a[0] + b[0], a[1] + b[1]]).collect();
                let t = std::time::Instant::now();
                let y = apart(&x, 0);
                let took = t.elapsed().as_secs_f32() / (n as f32 / 48000.0);
                assert_eq!(y[0].len(), n);
                let off = x.iter().zip(&y[0]).zip(&y[1]).map(|((x, a), b)| (x[0] - a[0] - b[0]).abs()).fold(0.0, f32::max);
                assert!(off < 1e-4, "they add up: {off}");
                let (a, b) = (like(&v, &y[0]) - like(&v, &x), like(&m, &y[1]) - like(&m, &x));
                println!("{song}{}: voice {:.1} dB (+{a:.1}), music {:.1} dB (+{b:.1}), {took:.2} of its length", if mono { ", mono" } else { "" }, like(&v, &y[0]), like(&m, &y[1]));
                worst = worst.min(a).min(b);
            }
        }
        assert!(worst > 0.5, "{worst}");
    }

    #[test]
    fn drums_and_bass_go_where_they_belong() {
        let beat = |i: usize| i % 24000;
        let n = 48000 * 12;
        let mut r = crate::filters::Biquad::high_pass(900.0, 0.7);
        let drums: Vec<S> = (0..n).map(|i| { let t = beat(i) as f32 / 48000.0; [r.one(0, crate::filters::noise(i as u64)) * (-t * 60.0).exp() * 0.5; 2] }).collect();
        let bass: Vec<S> = (0..n).map(|i| [(i as f32 * 82.0 / 48000.0 * std::f32::consts::TAU).sin() * 0.2; 2]).collect();
        let organ: Vec<S> = (0..n).map(|i| { let s = |h: f32| (i as f32 * h / 48000.0 * std::f32::consts::TAU).sin() * 0.06; [s(660.0) + s(990.0) + s(1320.0), s(660.0) + s(1320.0) + s(1980.0)] }).collect();
        let x: Vec<S> = (0..n).map(|i| [drums[i][0] + bass[i][0] + organ[i][0], drums[i][1] + bass[i][1] + organ[i][1]]).collect();
        let y = apart(&x, 1);
        let s = [like(&drums, &y[1]), like(&bass, &y[2]), like(&organ, &y[3])];
        println!("drums {:.1}, bass {:.1}, rest {:.1} dB; voice {:.1} dB", s[0], s[1], s[2], db(rms(&y[0]) / rms(&x)));
        assert!(s[0] > 8.0 && s[1] > 12.0 && s[2] > 8.0 && db(rms(&y[0]) / rms(&x)) < -15.0);
    }
}
