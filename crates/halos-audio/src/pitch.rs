//! Hearing and changing the pitch of a voice: a pitch detector (YIN, de Cheveigné and
//! Kawahara), a shifter that moves the notes of a voice without moving its body (a phase
//! vocoder that shifts whole peaks, Laroche and Dolson, with the voice's own spectral
//! envelope put back), and the notes and the key of a recording.

use std::f32::consts::{PI, TAU};

use halos_core::sound::Note;

use crate::filters::{Biquad, S, SR};
use crate::spectrum::{C, Stft, plan};

/// Samples between two pitches: 10 ms.
pub const HOP: usize = 480;

pub fn midi(hz: f32) -> f32 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

pub fn hz_of(midi: f32) -> f32 {
    440.0 * 2f32.powf((midi - 69.0) / 12.0)
}

pub fn ratio(semitones: f32) -> f32 {
    2f32.powf(semitones / 12.0)
}

/// Hears the pitch of what goes by, every [`HOP`] samples; each is about the moment
/// [`Ear::LATE`] samples before.
pub struct Ear {
    low: [Biquad; 2],
    buf: Vec<f32>,
    third: usize,
    since: usize,
    pub hz: f32,
    /// How sure it is, 0 to 1.
    pub sure: f32,
}

impl Default for Ear {
    fn default() -> Self {
        let f = Biquad::low_pass(4500.0, 0.707);
        Ear { low: [f; 2], buf: vec![0.0; Self::W + Self::MAX], third: 0, since: 0, hz: 0.0, sure: 0.0 }
    }
}

impl Ear {
    const W: usize = 480;
    /// 16 kHz samples in the longest wave: 62 Hz.
    const MAX: usize = 256;
    const MIN: usize = 15;
    pub const LATE: usize = (Self::W + Self::MAX) * 3 / 2;

    /// Takes one sample. True when a new pitch was heard.
    #[inline]
    pub fn hear(&mut self, x: f32) -> bool {
        let y = self.low[0].one(0, x);
        let y = self.low[1].one(0, y);
        self.third += 1;
        if self.third == 3 {
            self.third = 0;
            self.buf.push(y);
        }
        self.since += 1;
        if self.since < HOP {
            return false;
        }
        self.since = 0;
        let extra = self.buf.len() - (Self::W + Self::MAX);
        self.buf.drain(..extra);
        (self.hz, self.sure) = Self::find(&self.buf);
        true
    }

    fn find(x: &[f32]) -> (f32, f32) {
        let e: f32 = x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32;
        if e < 1e-9 {
            return (0.0, 0.0);
        }
        let mut d = [0.0f32; Self::MAX + 1];
        for (t, d) in d.iter_mut().enumerate().skip(1) {
            *d = x[..Self::W].iter().zip(&x[t..]).map(|(a, b)| (a - b) * (a - b)).sum();
        }
        // Compared with how different it is on average at shorter distances.
        let mut sum = 0.0;
        d[0] = 1.0;
        for t in 1..=Self::MAX {
            sum += d[t];
            d[t] = if sum > 0.0 { d[t] * t as f32 / sum } else { 1.0 };
        }
        let mut best = 0;
        let mut t = Self::MIN;
        while t < Self::MAX {
            if d[t] < 0.15 {
                while t + 1 < Self::MAX && d[t + 1] < d[t] {
                    t += 1;
                }
                best = t;
                break;
            }
            t += 1;
        }
        if best == 0 {
            best = (Self::MIN..Self::MAX).min_by(|a, b| d[*a].total_cmp(&d[*b])).unwrap_or(Self::MIN);
        }
        let sure = (1.0 - d[best]).clamp(0.0, 1.0);
        let (a, b, c) = (d[best - 1], d[best], d[best + 1]);
        let den = a - 2.0 * b + c;
        let off = if den.abs() > 1e-9 { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 };
        (SR / 3.0 / (best as f32 + off), sure)
    }
}

/// How sure a pitch must be to count as sung or spoken.
pub const SURE: f32 = 0.72;

/// The pitch of a recording every 10 ms, as notes (60 = middle C); 0 where there is none.
pub fn curve(mut read: impl FnMut(i64, &mut [S]), frames: usize) -> Vec<f32> {
    let mut ear = Ear::default();
    let mut raw = Vec::with_capacity(frames / HOP + 1);
    let mut b = vec![[0.0; 2]; 4800];
    let mut at = 0;
    while at < frames + Ear::LATE {
        read(at as i64, &mut b);
        for s in &b {
            if ear.hear((s[0] + s[1]) / 2.0) {
                raw.push(if ear.sure > SURE { midi(ear.hz) } else { 0.0 });
            }
        }
        at += b.len();
    }
    // Each one is about a moment a little before.
    let late = (Ear::LATE as f32 / HOP as f32).round() as usize;
    raw.drain(..late.saturating_sub(1).min(raw.len()));
    raw.truncate(frames / HOP);
    // A single jump, up or down an octave, is a mistake.
    let n = raw.len();
    let mut out = raw.clone();
    for i in 0..n {
        let mut w: Vec<f32> = raw[i.saturating_sub(3)..(i + 4).min(n)].iter().copied().filter(|v| *v > 0.0).collect();
        if raw[i] > 0.0 && w.len() >= 3 {
            w.sort_by(f32::total_cmp);
            let mid = w[w.len() / 2];
            if (raw[i] - mid).abs() > 5.0 {
                out[i] = mid;
            }
        } else if raw[i] > 0.0 {
            out[i] = 0.0;
        }
    }
    out
}

/// The notes of a pitch curve that starts at `from` seconds.
pub fn notes(curve: &[f32], from: f64) -> Vec<Note> {
    const STEP: f64 = HOP as f64 / SR as f64;
    let mid = |v: &[f32]| {
        let mut w = v.to_vec();
        w.sort_by(f32::total_cmp);
        w[w.len() / 2]
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < curve.len() {
        if curve[i] <= 0.0 {
            i += 1;
            continue;
        }
        let start = i;
        let mut j = i + 1;
        while j < curve.len() && curve[j] > 0.0 {
            // Another note once the next 60 ms agree on another pitch.
            if j - start >= 8 && j + 6 <= curve.len() && curve[j..j + 6].iter().all(|v| *v > 0.0) {
                let (now, next) = (mid(&curve[start..j]), mid(&curve[j..j + 6]));
                let close = curve[j..j + 6].iter().all(|v| (v - next).abs() < 0.5);
                if (now - next).abs() > 0.75 && close {
                    break;
                }
            }
            j += 1;
        }
        if j - start >= 7 {
            let p = mid(&curve[start..j]);
            out.push(Note { at: from + start as f64 * STEP, len: (j - start) as f64 * STEP, pitch: p, to: p });
        }
        i = j;
    }
    out
}

/// The key a set of notes is most likely in: (key, scale) as in
/// [`halos_core::sound_fx::KEYS`] and `SCALES` (1 major, 2 minor). Krumhansl's profiles.
pub fn find_key(notes: &[Note]) -> Option<(usize, usize)> {
    let mut h = [0.0f32; 12];
    for n in notes {
        h[(n.pitch.round() as i32).rem_euclid(12) as usize] += n.len as f32;
    }
    key_of(&h)
}

/// The same from how much of each of the twelve notes there is.
pub fn key_of(h: &[f32; 12]) -> Option<(usize, usize)> {
    const MAJOR: [f32; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
    const MINOR: [f32; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
    if h.iter().sum::<f32>() <= 0.0 {
        return None;
    }
    let mean = h.iter().sum::<f32>() / 12.0;
    let fit = |key: usize, p: &[f32; 12]| {
        let pm = p.iter().sum::<f32>() / 12.0;
        let (mut a, mut b, mut c) = (0.0, 0.0, 0.0);
        for i in 0..12 {
            let (x, y) = (h[(i + key) % 12] - mean, p[i] - pm);
            a += x * y;
            b += x * x;
            c += y * y;
        }
        a / (b * c).sqrt().max(1e-9)
    };
    (0..12).flat_map(|k| [(fit(k, &MAJOR), k, 1), (fit(k, &MINOR), k, 2)]).max_by(|a, b| a.0.total_cmp(&b.0)).map(|b| (b.1, b.2))
}

/// Moves the pitch of a voice, and its body (how big the speaker sounds), apart from each
/// other. [`Shifter::LATE`] samples late.
pub struct Shifter {
    stft: Stft,
    /// The phase of each bin in the piece before, and how far each has been turned.
    before: Vec<f32>,
    turned: Vec<f32>,
    next: Vec<f32>,
    out: [Vec<C>; 2],
    mag: Vec<f32>,
    phase: Vec<f32>,
    env: Envelope,
    peaks: Vec<usize>,
}

impl Shifter {
    pub const LATE: usize = 2048;

    pub fn new() -> Shifter {
        let n = Self::LATE;
        let bins = n / 2 + 1;
        Shifter { stft: Stft::new(n, 8), before: vec![0.0; bins], turned: vec![0.0; bins], next: vec![0.0; bins], out: [vec![C::default(); bins], vec![C::default(); bins]], mag: vec![0.0; bins], phase: vec![0.0; bins], env: Envelope::new(n), peaks: Vec::new() }
    }

    /// `how` gives the ratio of the pitch and of the body, asked for every piece.
    pub fn run(&mut self, buf: &mut [S], mut how: impl FnMut() -> (f32, f32)) {
        let Shifter { stft, before, turned, next, out, mag, phase, env, peaks } = self;
        let (n, hop) = (stft.n, stft.hop as f32);
        let bins = n / 2 + 1;
        let per = TAU / n as f32;
        stft.run(buf, |x| {
            let (r, body) = how();
            for k in 0..bins {
                let m = x[0][k] + x[1][k];
                // Sides that cancel out still have peaks.
                let side = if m.norm_sqr() * 16.0 < x[0][k].norm_sqr() { x[0][k] } else { m };
                mag[k] = side.norm();
                phase[k] = side.arg();
            }
            if mag.iter().all(|m| *m < 1e-7) || (r - 1.0).abs() < 1e-4 && (body - 1.0).abs() < 1e-4 && turned.iter().all(|t| *t == 0.0) {
                before.copy_from_slice(phase);
                return;
            }
            env.find(mag);
            peaks.clear();
            for k in 2..bins - 2 {
                let m = mag[k];
                if m > mag[k - 1] && m >= mag[k + 1] && m > mag[k - 2] && m >= mag[k + 2] {
                    peaks.push(k);
                }
            }
            out.iter_mut().for_each(|o| o.fill(C::default()));
            let mut from = 0;
            for (i, &p) in peaks.iter().enumerate() {
                // The peak's part ends at the lowest place before the next one.
                let to = match peaks.get(i + 1) {
                    Some(&q) => (p..q).min_by(|a, b| mag[*a].total_cmp(&mag[*b])).unwrap_or(q) + 1,
                    None => bins,
                };
                // Its exact pitch, from how far its phase moved since the last piece.
                let bin_w = p as f32 * per;
                let mut d = phase[p] - before[p] - bin_w * hop;
                d -= (d / TAU).round() * TAU;
                let w = bin_w + d / hop;
                let by = w * (r - 1.0);
                let shift = (by / per).round();
                let turn = (turned[p] + by * hop) % TAU;
                next[from..to].fill(turn);
                // Right in the middle of the piece, though whole bins aren't exact.
                let spin = C::from_polar(1.0, turn + (by - shift * per) * n as f32 / 2.0);
                for k in from..to {
                    let t = k as f32 + shift;
                    if t < 1.0 || t >= bins as f32 - 1.0 {
                        continue;
                    }
                    let t = t as usize;
                    let gain = env.gain(k as f32, t as f32 / body);
                    out[0][t] += x[0][k] * spin * gain;
                    out[1][t] += x[1][k] * spin * gain;
                }
                from = to;
            }
            before.copy_from_slice(phase);
            turned.copy_from_slice(next);
            x[0].copy_from_slice(&out[0]);
            x[1].copy_from_slice(&out[1]);
        });
    }
}

impl Default for Shifter {
    fn default() -> Self {
        Shifter::new()
    }
}

/// The shape a throat gives a voice: the smooth line over the peaks of its spectrum (the
/// "true envelope": smoothed again and again over what sticks out).
pub struct Envelope {
    n: usize,
    /// In natural logarithms.
    pub line: Vec<f32>,
    log: Vec<f32>,
    spec: Vec<C>,
    time: Vec<f32>,
}

impl Envelope {
    pub fn new(n: usize) -> Envelope {
        let bins = n / 2 + 1;
        Envelope { n, line: vec![0.0; bins], log: vec![0.0; bins], spec: vec![C::default(); bins], time: vec![0.0; n] }
    }

    pub fn find(&mut self, mag: &[f32]) {
        /// Finest detail kept: fine enough for vowels, too coarse for single overtones.
        const KEEP: usize = 88;
        let (fwd, inv) = plan(self.n);
        let top = mag.iter().copied().fold(1e-9, f32::max);
        for (l, m) in self.log.iter_mut().zip(mag) {
            *l = m.max(top * 1e-5).ln();
        }
        self.line.copy_from_slice(&self.log);
        for turn in 0..5 {
            for ((c, l), e) in self.spec.iter_mut().zip(&self.log).zip(&self.line) {
                *c = C::new(if turn == 0 { *l } else { l.max(*e) }, 0.0);
            }
            let _ = inv.process(&mut self.spec, &mut self.time);
            let n = self.n;
            for i in KEEP..=n / 2 {
                self.time[i] = 0.0;
                self.time[n - i] = 0.0;
            }
            for i in 1..KEEP {
                let w = 0.5 + 0.5 * (PI * i as f32 / KEEP as f32).cos();
                // Halfway between a plain cut and a soft one.
                let w = 0.5 + 0.5 * w;
                self.time[i] *= w;
                self.time[n - i] *= w;
            }
            let _ = fwd.process(&mut self.time, &mut self.spec);
            for (e, c) in self.line.iter_mut().zip(&self.spec) {
                *e = c.re / n as f32;
            }
        }
    }

    /// What to multiply bin `from` with so it is as loud as the envelope at `to`.
    #[inline]
    pub fn gain(&self, from: f32, to: f32) -> f32 {
        (self.at(to) - self.at(from)).clamp(-9.0, 5.0).exp()
    }

    #[inline]
    fn at(&self, b: f32) -> f32 {
        let last = self.line.len() - 1;
        let i = (b.max(0.0) as usize).min(last);
        let j = (i + 1).min(last);
        self.line[i] + (self.line[j] - self.line[i]) * (b - i as f32).clamp(0.0, 1.0)
    }
}

/// How far to move the pitch at `t` seconds, in semitones, for a voice with these notes:
/// each to where it was put, and held as steady as asked. `sung` is its pitch then.
pub fn move_at(notes: &[Note], steady: f32, t: f64, sung: f32) -> f32 {
    let Some(i) = notes.iter().position(|n| t < n.at + n.len + 0.03) else { return 0.0 };
    let n = &notes[i];
    if t < n.at - 0.03 {
        return 0.0;
    }
    // Over 30 ms at each end, so one note slides into the next.
    let edge = (((t - n.at + 0.03) / 0.045).min((n.at + n.len + 0.03 - t) / 0.045)).clamp(0.0, 1.0) as f32;
    let sway = if sung > 0.0 { (sung - n.pitch).clamp(-2.5, 2.5) } else { 0.0 };
    (n.to - n.pitch - sway * steady / 100.0) * edge
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::filters::tests::at_hz;

    /// A made voice: a buzz at `f0(t)` through the formants of an "ah".
    pub fn voice(n: usize, f0: impl Fn(f64) -> f64) -> Vec<S> {
        sized(n, 1.0, f0)
    }

    /// The same from a smaller (over 1) or bigger body.
    pub fn sized(n: usize, k: f32, f0: impl Fn(f64) -> f64) -> Vec<S> {
        let mut form = [Biquad::band_pass(700.0 * k, 6.0), Biquad::band_pass(1150.0 * k, 8.0), Biquad::band_pass(2600.0 * k, 10.0)];
        let mut p = 0.0f64;
        (0..n)
            .map(|i| {
                let f = f0(i as f64 / 48000.0);
                p = (p + f / 48000.0).fract();
                // A sum of sines: no false tones.
                let k = (9000.0 / f) as usize;
                let x: f64 = if f > 0.0 { (1..=k).map(|h| (p * h as f64 * std::f64::consts::TAU).sin() / h as f64).sum() } else { 0.0 };
                let x = x as f32 * 0.4;
                let y = form[0].one(0, x) + 0.6 * form[1].one(0, x) + 0.3 * form[2].one(0, x);
                [y; 2]
            })
            .collect()
    }

    fn pitch(x: &[S]) -> f32 {
        let c = curve(|at, b| b.iter_mut().enumerate().for_each(|(i, s)| *s = x.get(at as usize + i).copied().unwrap_or_default()), x.len());
        let mut v: Vec<f32> = c[10..c.len() - 10].iter().copied().filter(|v| *v > 0.0).collect();
        assert!(v.len() > c.len() / 2, "voiced: {} of {}", v.len(), c.len());
        v.sort_by(f32::total_cmp);
        v[v.len() / 2]
    }

    #[test]
    fn pitches_are_heard_to_a_few_cents() {
        for f in [82.0, 110.0, 196.0, 330.0, 622.0] {
            let x = voice(48000, |_| f as f64);
            assert!((pitch(&x) - midi(f)).abs() < 0.06, "{f}: {} for {}", pitch(&x), midi(f));
        }
    }

    #[test]
    fn the_pitch_moves_and_the_body_stays() {
        let x = voice(96000, |_| 140.0);
        // The loudness of each part of the spectrum, a third of an octave wide.
        let shape = |x: &[S]| {
            let p = crate::spectrum::power(&x.iter().map(|s| s[0]).collect::<Vec<_>>(), 2048);
            (0..11)
                .map(|i| {
                    let hz = 400.0 * 2f32.powf(i as f32 / 3.0);
                    let at = |hz: f32| (hz / 23.4375) as usize;
                    crate::filters::db(p[at(hz / 1.3)..at(hz * 1.3)].iter().sum::<f32>().sqrt())
                })
                .collect::<Vec<_>>()
        };
        for (st, bo) in [(-4.0, 0.0), (5.0, 0.0), (0.0, 4.0), (0.0, -4.0), (-3.0, -2.0)] {
            let mut y = x.clone();
            let mut s = Shifter::new();
            for c in y.chunks_mut(700) {
                s.run(c, || (ratio(st), ratio(bo)));
            }
            let y = &y[8000..90000];
            assert!((pitch(y) - midi(140.0) - st).abs() < 0.1, "{st} {bo}: {} semitones", pitch(y) - midi(140.0));
            // Like somebody of that size singing that note.
            let real = shape(&sized(96000, ratio(bo), |_| 140.0 * ratio(st) as f64)[8000..90000]);
            let is = shape(y);
            let mid = is.iter().zip(&real).map(|(a, b)| a - b).sum::<f32>() / 11.0;
            let far: f32 = is.iter().zip(&real).map(|(a, b)| (a - b - mid).abs()).sum::<f32>() / 11.0;
            assert!(far < 2.5, "{st} {bo}: {far} dB off: {is:.0?} for {real:.0?}");
            // As loud as before, give or take.
            let loud = 20.0 * (crate::filters::tests::rms(y) / crate::filters::tests::rms(&x[8000..90000])).log10();
            assert!(loud.abs() < 3.0, "{st} {bo}: {loud} dB");
        }
    }

    #[test]
    fn a_moved_tone_stays_clean() {
        let mut x = crate::filters::tests::tone(1000.0, 0.5, 96000);
        let mut s = Shifter::new();
        s.run(&mut x, || (1.25, 1.25));
        let y = &x[20000..80000];
        let main = at_hz(y, 1250.0);
        let rest = (crate::filters::tests::rms(y).powi(2) - main * main / 2.0).max(0.0).sqrt();
        assert!(main > 0.4 && rest < main * 0.03, "{main} and {rest} of something else");
    }

    #[test]
    fn notes_and_their_key_are_found() {
        // C E G A, with a breath in the middle.
        let tune = [(60.0, 0.5), (64.0, 0.5), (0.0, 0.2), (67.2, 0.6), (69.0, 0.5), (60.0, 0.8)];
        let at = |t: f64| {
            let mut a = 0.0;
            tune.iter().find(|n| {
                a += n.1;
                t < a
            })
        };
        let x = voice(48000 * 31 / 10, |t| at(t).filter(|n| n.0 > 0.0).map_or(0.0, |n| hz_of(n.0) as f64));
        let c = curve(|at, b| b.iter_mut().enumerate().for_each(|(i, s)| *s = x.get(at as usize + i).copied().unwrap_or_default()), x.len());
        let n = notes(&c, 0.0);
        assert_eq!(n.iter().map(|n| n.pitch.round()).collect::<Vec<_>>(), [60.0, 64.0, 67.0, 69.0, 60.0], "{n:?}");
        assert!((n[2].pitch - 67.2).abs() < 0.08 && (n[2].at - 1.2).abs() < 0.05 && (n[1].len - 0.5).abs() < 0.08, "{n:?}");
        assert_eq!(find_key(&n), Some((0, 1)), "C major");
        let mut one = n[2].clone();
        one.to = 67.0;
        assert!((move_at(&[one.clone()], 0.0, one.at + 0.3, 67.6) + 0.2).abs() < 0.09);
        assert!((move_at(&[one.clone()], 100.0, one.at + 0.3, 67.6) + 0.6).abs() < 1e-3, "held steady");
        assert_eq!(move_at(&[one.clone()], 100.0, one.at - 0.1, 67.6), 0.0);
    }
}
