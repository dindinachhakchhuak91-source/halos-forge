//! Taking away what shouldn't be there: noise, echo, hum, clicks, cut-off peaks, breaths,
//! pops, wind, sharp S and other microphones. The ideas are the well-known good ones:
//! - steady noise: Ephraim and Malah's log-spectral estimator with a print of the noise
//!   (as in Audacity's and Audition's noise reduction, without their "musical" rests);
//! - noise that changes: RNNoise, a small neural network (Jean-Marc Valin);
//! - missing samples: least-squares autoregressive interpolation (Janssen and others), as
//!   in Audacity's Repair and ReWave-like declippers;
//! - echo: late reverberation estimated from how the room dies away (Lebart, Habets).

use nnnoiseless::DenoiseState;

use crate::filters::{Biquad, Delay, Follow, RATE, S, SR, Split, amp, db, mix};
use crate::fx::Fx;
use crate::pitch::Ear;
use crate::spectrum::{C, Stft};

// ---------------------------------------------------------------------------------
// Steady noise

/// Turns down whatever is as loud as the noise print.
pub struct Denoise {
    stft: Stft,
    /// The noise in every bin of the sound, as power.
    print: Vec<f32>,
    /// How much louder the noise is now than in the print.
    drift: f32,
    was: Vec<f32>,
    gain: Vec<f32>,
    raw: Vec<f32>,
    sum: Vec<f64>,
    /// Decibels it is turned down, and how much counts as noise (0 to 1).
    pub less: f32,
    pub reach: f32,
}

impl Denoise {
    pub fn new(print: &[f32], less: f32, reach: f32) -> Denoise {
        let stft = Stft::new(2048, 4);
        // The print reads amplitudes of tones; the pieces here are windowed otherwise.
        let k = noise_scale(&stft);
        let print = (0..stft.n / 2 + 1).map(|i| print.get(i).copied().unwrap_or(0.0) * k + 1e-12).collect();
        let bins = stft.n / 2 + 1;
        Denoise { stft, print, drift: 1.0, was: vec![1.0; bins], gain: vec![1.0; bins], raw: vec![1.0; bins], sum: vec![0.0; bins + 1], less, reach }
    }
}

/// From the power in a print ([`crate::spectrum::power`], Hann window) to the power in the
/// pieces of `s` (square root of Hann), for noise.
fn noise_scale(s: &Stft) -> f32 {
    let n = s.n as f32;
    // Hann: 16/N² · N·3/8 per sample power; root Hann: N/2 per sample power.
    (n / 2.0) / (16.0 / (n * n) * n * 0.375)
}

/// ∫ e^-t / t from x: what the log-spectral estimator needs.
fn e1(x: f32) -> f32 {
    if x <= 0.0 {
        return 10.0;
    }
    if x < 1.0 {
        -x.ln() - 0.577_215_66 + x * (0.999_991_93 + x * (-0.249_910_55 + x * (0.055_199_68 + x * (-0.009_760_04 + x * 0.001_078_57))))
    } else {
        let a = x * (x * (x * (x + 8.573_329) + 18.059_017) + 8.634_76) + 0.267_773_74;
        let b = x * (x * (x * (x + 9.573_322) + 25.632_956) + 21.099_653) + 3.958_496_9;
        (-x).exp() / x * a / b
    }
}

impl Fx for Denoise {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let Denoise { stft, print, drift, was, gain, raw, sum, less, reach } = self;
        let floor = amp(-less.max(0.0));
        // More of what is a little louder than the print counts, the further it reaches.
        let over = 1.0 + 2.0 * *reach;
        stft.run(buf, |x| {
            let bins = print.len();
            let mut quiet = 0.0;
            let mut n = 0;
            for k in 4..bins {
                let p = (x[0][k].norm_sqr() + x[1][k].norm_sqr()) / 2.0;
                quiet += (p / print[k]).min(16.0);
                n += 1;
            }
            // While nobody speaks, follow a noise that gets louder or quieter.
            let level = quiet / n as f32;
            let near = level / *drift;
            if near < 2.0 {
                *drift = (*drift * (1.0 + 0.02 * (near - 1.0))).clamp(0.25, 6.0);
            }
            for k in 0..bins {
                let p = (x[0][k].norm_sqr() + x[1][k].norm_sqr()) / 2.0;
                let noise = print[k] * *drift * over;
                let after = (p / noise).min(1000.0);
                let before = 0.96 * was[k] + 0.04 * (after - 1.0).max(0.0);
                let before = before.max(0.001);
                let v = before / (1.0 + before) * after;
                let g = (before / (1.0 + before) * (0.5 * e1(v)).exp()).min(1.0);
                was[k] = g * g * after;
                raw[k] = g;
            }
            // Where a whole neighborhood is no louder than the noise, nobody speaks: that goes
            // further down (as in Cohen's OM-LSA), which also hides what is left twinkling.
            let deep = less.min(24.0) * 0.7;
            // Added up along the way, so every neighborhood is one subtraction.
            sum[0] = 0.0;
            for k in 0..bins {
                sum[k + 1] = sum[k] + ((x[0][k].norm_sqr() + x[1][k].norm_sqr()) / 2.0 / (print[k] * *drift)) as f64;
            }
            for k in 0..bins {
                let w = 6 + k / 24;
                let (a, b) = (k.saturating_sub(w), (k + w + 1).min(bins));
                let near = ((sum[b] - sum[a]) / (b - a) as f64) as f32;
                let talk = ((near - 1.25) / 1.5).clamp(0.0, 1.0);
                raw[k] *= amp(-deep * (1.0 - talk));
            }
            for k in 0..bins {
                sum[k + 1] = sum[k] + raw[k] as f64;
            }
            // Smoothed over neighbors, so single bins don't twinkle; quick up, slower down.
            for k in 0..bins {
                let w = 1 + k / 96;
                let (a, b) = (k.saturating_sub(w), (k + w + 1).min(bins));
                let g = ((sum[b] - sum[a]) / (b - a) as f64) as f32;
                let g = g.max(raw[k] * 0.7).max(floor);
                gain[k] = if g > gain[k] { mix(gain[k], g, 0.85) } else { mix(gain[k], g, 0.45) };
                x[0][k] *= gain[k];
                x[1][k] *= gain[k];
            }
        });
    }

    fn set(&mut self, v: &[f32]) {
        (self.less, self.reach) = (v[0], v[1] / 100.0);
    }

    fn delay(&self) -> usize {
        self.stft.n
    }
}

// ---------------------------------------------------------------------------------
// Noise that changes

/// RNNoise: keeps voices, takes the rest. `amount` 0 to 1; past `gate` it also closes when
/// nobody speaks.
pub struct VoiceOnly {
    nets: [Box<DenoiseState<'static>>; 2],
    fill: usize,
    input: [Vec<f32>; 2],
    out: [Vec<f32>; 2],
    dry: Delay,
    pub amount: f32,
    pub gate: f32,
    /// How likely somebody speaks, and the gate that follows it.
    talk: f32,
    open: f32,
    same: bool,
}

impl VoiceOnly {
    const N: usize = DenoiseState::FRAME_SIZE;

    pub fn new(amount: f32, gate: f32) -> VoiceOnly {
        VoiceOnly { nets: [DenoiseState::new(), DenoiseState::new()], fill: 0, input: [vec![0.0; Self::N], vec![0.0; Self::N]], out: [vec![0.0; Self::N], vec![0.0; Self::N]], dry: Delay::new(Self::N * 4), amount, gate, talk: 0.0, open: 1.0, same: true }
    }
}

impl Fx for VoiceOnly {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let n = Self::N;
        // It hands back a piece at a time, each a piece late.
        let late = self.delay();
        for s in buf {
            self.dry.push(*s);
            let i = self.fill;
            self.same &= s[0] == s[1];
            self.input[0][i] = s[0] * 32768.0;
            self.input[1][i] = s[1] * 32768.0;
            let want = 1.0 - self.gate * (1.0 - self.talk);
            self.open += (want - self.open) * if want > self.open { 0.01 } else { 0.0004 };
            let dry = self.dry.get(late);
            for ch in 0..2 {
                s[ch] = mix(dry[ch], self.out[ch][i] / 32768.0, self.amount) * self.open;
            }
            self.fill += 1;
            if self.fill == n {
                self.fill = 0;
                let a = self.nets[0].process_frame(&mut self.out[0], &self.input[0]);
                self.talk = if self.same {
                    let (l, r) = self.out.split_at_mut(1);
                    r[0].copy_from_slice(&l[0]);
                    a
                } else {
                    a.max(self.nets[1].process_frame(&mut self.out[1], &self.input[1]))
                };
                self.same = true;
            }
        }
    }

    fn delay(&self) -> usize {
        // One piece to fill, one the network looks ahead.
        Self::N * 2
    }
}

// ---------------------------------------------------------------------------------
// Hum

/// Notches at the hum and its overtones.
pub struct Hum {
    notches: Vec<Biquad>,
    less: f32,
}

impl Hum {
    pub fn new(hz: f32, less: f32) -> Hum {
        let mut h = Hum { notches: Vec::new(), less };
        h.tune(hz, less);
        h
    }

    fn tune(&mut self, hz: f32, less: f32) {
        self.less = less;
        // Only 3 to 6 Hz wide each, however deep, so the voice between them stays; the
        // first ten overtones.
        let list: Vec<Biquad> = (1..=10)
            .map(|h| {
                let (less, wide) = (less * if h > 6 { 0.7 } else { 1.0 }, 3.0 + 0.3 * h as f32);
                Biquad::peak(hz * h as f32, hz * h as f32 / wide * 10f32.powf(less / 40.0), -less)
            })
            .collect();
        if self.notches.len() == list.len() {
            self.notches.iter_mut().zip(list).for_each(|(a, b)| a.retune(b));
        } else {
            self.notches = list;
        }
    }
}

impl Fx for Hum {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        self.notches.iter_mut().for_each(|n| n.run(buf));
    }

    fn set(&mut self, v: &[f32]) {
        self.tune(v[0], v[1]);
    }
}

// ---------------------------------------------------------------------------------
// Echo of the room

pub struct Dereverb {
    stft: Stft,
    /// The smoothed power of the last pieces, for each bin.
    past: Vec<Vec<f32>>,
    at: usize,
    smooth: Vec<f32>,
    gain: Vec<f32>,
    amount: f32,
    /// How much of the power is left after the pieces in `past`.
    left: f32,
}

impl Dereverb {
    const PAST: usize = 5;

    /// `decay`: seconds the room takes to die away by 60 dB; `tail` 0 to 1 looks for longer
    /// ones.
    pub fn new(decay: f32, amount: f32, tail: f32) -> Dereverb {
        let stft = Stft::new(2048, 4);
        let bins = stft.n / 2 + 1;
        let mut d = Dereverb { stft, past: vec![vec![0.0; bins]; Self::PAST], at: 0, smooth: vec![0.0; bins], gain: vec![1.0; bins], amount, left: 0.0 };
        d.room(decay, tail);
        d
    }

    fn room(&mut self, decay: f32, tail: f32) {
        let t = decay.clamp(0.15, 3.0) * (0.6 + 1.2 * tail);
        self.left = 10f32.powf(-6.0 * (Self::PAST * self.stft.hop) as f32 / SR / t);
    }
}

impl Fx for Dereverb {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let Dereverb { stft, past, at, smooth, gain, amount, left } = self;
        let floor = amp(-22.0 * *amount);
        stft.run(buf, |x| {
            let old = &mut past[*at];
            for k in 0..smooth.len() {
                let p = (x[0][k].norm_sqr() + x[1][k].norm_sqr()) / 2.0;
                let late = old[k] * *left * (1.0 + 0.6 * *amount);
                smooth[k] = mix(p, smooth[k], 0.35);
                old[k] = smooth[k];
                let g = (1.0 - *amount * (late / p.max(1e-15)).min(1.0)).max(0.0).sqrt().max(floor);
                gain[k] = if g > gain[k] { mix(gain[k], g, 0.8) } else { mix(gain[k], g, 0.4) };
                x[0][k] *= gain[k];
                x[1][k] *= gain[k];
            }
            *at = (*at + 1) % Self::PAST;
        });
    }

    fn set(&mut self, v: &[f32]) {
        self.amount = v[0] / 100.0;
        self.room(0.5, v[1] / 100.0);
    }

    fn delay(&self) -> usize {
        self.stft.n
    }
}

// ---------------------------------------------------------------------------------
// Missing samples

/// Fills the samples numbered in `miss` (in order) so they fit what is around them: `x`
/// predicts itself from the `order` samples before each, as well as it can.
pub fn fill(x: &mut [f32], miss: &[usize], order: usize) {
    let n = x.len();
    if miss.is_empty() || n < order * 3 {
        return;
    }
    // A straight line first.
    let mut i = 0;
    while i < miss.len() {
        let mut j = i;
        while j + 1 < miss.len() && miss[j + 1] == miss[j] + 1 {
            j += 1;
        }
        let (a, b) = (miss[i], miss[j]);
        let l = a.checked_sub(1).map_or(0.0, |k| x[k]);
        let r = x.get(b + 1).copied().unwrap_or(0.0);
        for (k, v) in x[a..=b].iter_mut().enumerate() {
            *v = l + (r - l) * (k + 1) as f32 / (b - a + 2) as f32;
        }
        i = j + 1;
    }
    let m = miss.len();
    let p = order;
    let is_miss = {
        let mut v = vec![false; n];
        miss.iter().for_each(|i| v[*i] = true);
        v
    };
    for _ in 0..3 {
        let a = predict(x, p);
        // How two samples pull on each other.
        let pull: Vec<f64> = (0..=p).map(|d| (0..=p - d).map(|k| a[k] * a[k + d]).sum()).collect();
        // Few unknowns pull on far ones: a band beside the middle line.
        let mut band = vec![0.0f64; m * (p + 1)];
        let mut rhs = vec![0.0f64; m];
        for i in 0..m {
            for (d, j) in (0..=p.min(i)).map(|d| (d, i - d)) {
                let far = miss[i] - miss[j];
                if far > p {
                    break;
                }
                band[i * (p + 1) + d] = pull[far];
            }
            band[i * (p + 1)] += 1e-9 * pull[0];
            let mut s = 0.0;
            for k in miss[i].saturating_sub(p)..(miss[i] + p + 1).min(n) {
                if !is_miss[k] {
                    s -= pull[k.abs_diff(miss[i])] * x[k] as f64;
                }
            }
            rhs[i] = s;
        }
        // Cholesky inside the band.
        for i in 0..m {
            for d in (0..=p.min(i)).rev() {
                let j = i - d;
                let mut s = band[i * (p + 1) + d];
                for k in i.saturating_sub(p)..j {
                    if j - k <= p {
                        s -= band[i * (p + 1) + (i - k)] * band[j * (p + 1) + (j - k)];
                    }
                }
                band[i * (p + 1) + d] = if d == 0 { s.max(1e-30).sqrt() } else { s / band[j * (p + 1)] };
            }
        }
        for i in 0..m {
            let mut s = rhs[i];
            for d in 1..=p.min(i) {
                s -= band[i * (p + 1) + d] * rhs[i - d];
            }
            rhs[i] = s / band[i * (p + 1)];
        }
        for i in (0..m).rev() {
            let mut s = rhs[i];
            for d in 1..=p.min(m - 1 - i) {
                s -= band[(i + d) * (p + 1) + d] * rhs[i + d];
            }
            rhs[i] = s / band[i * (p + 1)];
        }
        let top = x.iter().map(|v| v.abs()).fold(0.0, f32::max) as f64 * 4.0 + 1e-6;
        for (i, v) in miss.iter().zip(&rhs) {
            x[*i] = v.clamp(-top, top) as f32;
        }
    }
}

/// How each sample follows from the `p` before it: 1, a1, a2... (Levinson and Durbin).
fn predict(x: &[f32], p: usize) -> Vec<f64> {
    let n = x.len();
    let w: Vec<f64> = x.iter().enumerate().map(|(i, v)| *v as f64 * (0.5 - 0.5 * (std::f64::consts::TAU * (i as f64 + 0.5) / n as f64).cos())).collect();
    let r: Vec<f64> = (0..=p).map(|d| w[..n - d].iter().zip(&w[d..]).map(|(a, b)| a * b).sum()).collect();
    let mut a = vec![0.0; p + 1];
    a[0] = 1.0;
    let mut e = r[0] * (1.0 + 1e-9) + 1e-12;
    for i in 1..=p {
        let k = -(0..i).map(|j| a[j] * r[i - j]).sum::<f64>() / e;
        let b = a.clone();
        for j in 1..=i {
            a[j] += k * b[i - j];
        }
        e *= 1.0 - k * k;
        if e <= 0.0 {
            break;
        }
    }
    a
}

/// Works on pieces with some sound around them, for what must look ahead.
struct Pieces {
    /// Samples in the middle that are changed, and beside it on both sides.
    b: usize,
    c: usize,
    buf: Vec<S>,
    out: Vec<S>,
    fill: usize,
}

impl Pieces {
    fn new(b: usize, c: usize) -> Pieces {
        Pieces { b, c, buf: vec![[0.0; 2]; b + 2 * c], out: vec![[0.0; 2]; b], fill: 0 }
    }

    fn late(&self) -> usize {
        self.b + self.c
    }

    /// `f` may change the middle (`c..c + b`), and what it changes is seen by the next piece.
    fn run(&mut self, x: &mut [S], mut f: impl FnMut(&mut [S])) {
        let Pieces { b, c, buf, out, fill } = self;
        for s in x {
            let i = *fill;
            buf[2 * *c + i] = *s;
            *s = out[i];
            *fill += 1;
            if *fill == *b {
                *fill = 0;
                f(buf);
                out.copy_from_slice(&buf[*c..*c + *b]);
                buf.copy_within(*b.., 0);
            }
        }
    }
}

/// Clicks, mouth noises and the crackle of records.
pub struct Declick {
    p: Pieces,
    /// How far a sample may stick out, in times the usual.
    k: f32,
    longest: usize,
    /// A longer one has to be so many times as loud as what is around it: the T and K of a
    /// voice start with small clicks that belong there.
    clear: f32,
    /// Crackle: many small ones, close together.
    fine: bool,
}

impl Declick {
    pub fn clicks(sensitivity: f32, longest_ms: f32) -> Declick {
        let mut d = Declick { p: Pieces::new(2048, 1024), k: 0.0, longest: 0, clear: 0.0, fine: false };
        d.set(&[sensitivity, longest_ms]);
        d
    }

    pub fn crackle(amount: f32, quality: f32) -> Declick {
        let mut d = Declick { p: Pieces::new(2048, 1024), k: 0.0, longest: 48, clear: 0.0, fine: true };
        d.set(&[amount, quality]);
        d
    }
}

impl Fx for Declick {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let (k, longest, clear, fine) = (self.k, self.longest, self.clear, self.fine);
        let (b, c) = (self.p.b, self.p.c);
        self.p.run(buf, |x| {
            for ch in 0..2 {
                let mut y: Vec<f32> = x.iter().map(|s| s[ch]).collect();
                let miss = sticking_out(&y, k, longest, fine, c..c + b);
                if miss.is_empty() {
                    continue;
                }
                fill(&mut y, &miss, 32);
                for one in miss.chunk_by(|a, b| b - a == 1) {
                    if one.len() > 14 && clear > 0.0 {
                        let off = one.iter().map(|i| (x[*i][ch] - y[*i]).abs()).fold(0.0, f32::max);
                        let near = &x[one[0].saturating_sub(480)..(one[0] + one.len() + 480).min(x.len())];
                        if off < clear * (near.iter().map(|s| s[ch] * s[ch]).sum::<f32>() / near.len() as f32).sqrt() {
                            continue;
                        }
                    }
                    for i in one {
                        x[*i][ch] = y[*i];
                    }
                }
            }
        });
    }

    fn set(&mut self, v: &[f32]) {
        if self.fine {
            // Quality looks for smaller ones.
            self.k = 11.0 - 6.0 * v[0] / 100.0 - 0.25 * v.get(1).copied().unwrap_or(5.0);
        } else {
            self.k = 22.0 * (6.0f32 / 22.0).powf(v[0] / 100.0);
            self.longest = (v[1] * SR / 1000.0) as usize;
            self.clear = 2.5 * (1.0 - v[0] / 100.0);
        }
    }

    fn delay(&self) -> usize {
        self.p.late()
    }
}

/// The samples that can't be predicted from the ones before: clicks.
fn sticking_out(y: &[f32], k: f32, longest: usize, fine: bool, middle: std::ops::Range<usize>) -> Vec<usize> {
    const P: usize = 24;
    let loud = y.iter().map(|v| v.abs()).fold(0.0, f32::max);
    if loud < 1e-5 {
        return Vec::new();
    }
    let a = predict(y, P);
    let e: Vec<f32> = (0..y.len()).map(|i| if i < P { 0.0 } else { (0..=P).map(|j| a[j] as f32 * y[i - j]).sum::<f32>().abs() }).collect();
    let mut s = e[P..].to_vec();
    let mid = s.len() / 2;
    let usual = (*s.select_nth_unstable_by(mid, f32::total_cmp).1 / 0.6745).max(loud * 1e-5);
    let mut out = Vec::new();
    let mut i = P;
    while i < y.len() {
        if e[i] < k * usual {
            i += 1;
            continue;
        }
        // To where it is quiet again.
        let (mut end, mut j) = (i, i + 1);
        while j < y.len() && j - end <= P.min(12) {
            if e[j] > usual * (k * 0.35).max(2.5) {
                end = j;
            }
            j += 1;
        }
        let top = e[i..=end].iter().copied().fold(0.0, f32::max);
        let near = |r: std::ops::Range<usize>| e[r].iter().copied().fold(0.0, f32::max);
        // A voice sticks out at every turn of the vocal cords, all alike; a click is alone.
        let beside = near(i.saturating_sub(900).max(P)..i.saturating_sub(6).max(P)).max(near((end + 7).min(y.len())..(end + 900).min(y.len())));
        let alone = if fine {
            // Crackle is never alone: it must stand out of what is usual right here, where
            // a voice has its many turns too, and be only a few samples long.
            let mut r = e[i.saturating_sub(500).max(P)..(end + 500).min(y.len())].to_vec();
            let at = r.len() * 93 / 100;
            end - i < 16 && top > *r.select_nth_unstable_by(at, f32::total_cmp).1 * k * 0.75
        } else {
            top > beside * (1.8 + k / 5.5)
        };
        if end - i < longest && alone {
            for m in i.saturating_sub(3)..(end + 4).min(y.len()) {
                if middle.contains(&m) && out.last().is_none_or(|l| *l < m) {
                    out.push(m);
                }
            }
        }
        i = end + 1;
    }
    out
}

/// Draws the tops back on peaks that were cut off.
pub struct Declip {
    p: Pieces,
    from: f32,
    amount: f32,
}

impl Declip {
    pub fn new(threshold: f32, amount: f32) -> Declip {
        Declip { p: Pieces::new(2048, 2048), from: amp(threshold), amount }
    }
}

/// The level a sound was cut off at: several samples in a row at nearly its highest.
pub fn cut_level(y: &[f32], from: f32) -> Option<f32> {
    let top = y.iter().map(|v| v.abs()).fold(0.0, f32::max);
    if top < from {
        return None;
    }
    let near = top * 0.985;
    let (mut run, mut flat) = (0, 0);
    for v in y {
        if v.abs() >= near {
            run += 1;
            // Three in a row at the very top: real peaks are rounder.
            flat += (run == 3) as usize;
        } else {
            run = 0;
        }
    }
    (flat >= 2).then_some(near)
}

impl Fx for Declip {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let (from, amount) = (self.from, self.amount);
        let (b, c) = (self.p.b, self.p.c);
        self.p.run(buf, |x| {
            for ch in 0..2 {
                let y: Vec<f32> = x.iter().map(|s| s[ch]).collect();
                // What was already mended is over the level: look only at what is new.
                let Some(level) = cut_level(&y[c..], from) else { continue };
                let miss: Vec<usize> = (c..c + b).filter(|i| y[*i].abs() >= level).collect();
                if miss.is_empty() || miss.len() > b / 2 {
                    continue;
                }
                let mut z = y.clone();
                fill(&mut z, &miss, 40);
                for i in miss {
                    // Never under where it was cut off.
                    let v = if y[i] > 0.0 { z[i].max(y[i]) } else { z[i].min(y[i]) };
                    x[i][ch] = mix(y[i], v.clamp(-4.0 * level, 4.0 * level), amount);
                }
            }
        });
    }

    fn set(&mut self, v: &[f32]) {
        (self.from, self.amount) = (amp(v[0]), v[1] / 100.0);
    }

    fn delay(&self) -> usize {
        self.p.late()
    }
}

/// Fills short holes from the sound before and after them.
pub struct Gaps {
    p: Pieces,
    longest: usize,
}

impl Gaps {
    pub fn new(longest_ms: f32) -> Gaps {
        // Sees a hole of half a second whole, with enough beside it.
        Gaps { p: Pieces::new(24000, 26000), longest: (longest_ms * SR / 1000.0) as usize }
    }
}

impl Fx for Gaps {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let (b, c, longest) = (self.p.b, self.p.c, self.longest);
        self.p.run(buf, |x| {
            let mut i = c;
            while i < c + b {
                if x[i] != [0.0; 2] {
                    i += 1;
                    continue;
                }
                let j = i + x[i..].iter().take_while(|s| **s == [0.0; 2]).count();
                let n = j - i;
                // Three zeros can be sound; a hole has sound at both ends.
                if n > 8 && n <= longest && j < x.len() && i > 0 && x[i - 1] != [0.0; 2] {
                    bridge(x, i, j);
                }
                i = j;
            }
        });
    }

    fn set(&mut self, v: &[f32]) {
        self.longest = (v[0] * SR / 1000.0) as usize;
    }

    fn delay(&self) -> usize {
        self.p.late()
    }
}

/// Makes up `i..j` from both sides: short holes are predicted; longer ones go on with the
/// wave from before, blending into the one after.
pub fn bridge(x: &mut [S], i: usize, j: usize) {
    let n = j - i;
    if n <= 720 {
        let (a, z) = (i.saturating_sub(2048), (j + 2048).min(x.len()));
        for ch in 0..2 {
            let mut y: Vec<f32> = x[a..z].iter().map(|s| s[ch]).collect();
            let miss: Vec<usize> = (i - a..j - a).collect();
            fill(&mut y, &miss, 64);
            miss.iter().for_each(|m| x[a + m][ch] = y[*m]);
        }
        return;
    }
    // The length after which the sound before is most like itself.
    let period = |s: &[S]| {
        let m = |i: usize| s[i][0] + s[i][1];
        let w = 960.min(s.len() / 3);
        let e = s.len();
        (120..(e - w).min(3600)).max_by(|a, b| {
            let like = |d: usize| {
                let (mut ab, mut bb) = (0.0, 1e-9);
                for k in (e - w..e).step_by(2) {
                    ab += m(k) * m(k - d);
                    bb += m(k - d) * m(k - d);
                }
                ab / bb.sqrt()
            };
            like(*a).total_cmp(&like(*b))
        })
    };
    let room = 6000;
    let before: Vec<S> = x[i.saturating_sub(room)..i].to_vec();
    let mut after: Vec<S> = x[j..(j + room).min(x.len())].to_vec();
    after.reverse();
    if before.len() < 1200 || after.len() < 1200 {
        return;
    }
    let (Some(p), Some(q)) = (period(&before), period(&after)) else { return };
    for k in 0..n {
        let u = (k as f32 + 0.5) / n as f32;
        let (gl, gr) = ((u * std::f32::consts::FRAC_PI_2).cos(), (u * std::f32::consts::FRAC_PI_2).sin());
        let l = before[before.len() - p + k % p];
        let r = after[after.len() - q + (n - 1 - k) % q];
        x[i + k] = [l[0] * gl + r[0] * gr, l[1] * gl + r[1] * gr];
    }
}

// ---------------------------------------------------------------------------------
// The mouth and the microphone

/// Turns sharp S sounds down, and nothing else.
pub struct Deess {
    split: Split,
    high: Follow,
    all: Follow,
    gain: f32,
    less: f32,
}

impl Deess {
    pub fn new(less: f32, hz: f32) -> Deess {
        Deess { split: Split::new(hz * 0.72), high: Follow::new(0.5, 25.0), all: Follow::new(5.0, 60.0), gain: 1.0, less }
    }
}

impl Fx for Deess {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        for s in buf {
            let (l, h) = self.split.run(*s);
            let e = |x: S| x[0].abs().max(x[1].abs());
            let (hi, all) = (self.high.to(e(h)), self.all.to(e(l) + e(h)));
            // An S is mostly high; a vowel hardly at all.
            let over = db(hi / all.max(1e-5)) + 7.0;
            let want = if hi > 0.004 { amp(-(over * 1.6).clamp(0.0, self.less)) } else { 1.0 };
            self.gain += (want - self.gain) * if want < self.gain { 0.04 } else { 0.0012 };
            *s = [l[0] + h[0] * self.gain, l[1] + h[1] * self.gain];
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.less = v[0];
        self.split.retune(v[1] * 0.72);
    }
}

/// What the ear of [`Breaths`] and [`Wind`] tells every 10 ms.
#[derive(Clone, Copy, Default)]
struct Moment {
    level: f32,
    voiced: bool,
    /// Zero crossings a sample: a hiss has many, a hum few.
    rough: f32,
}

struct Watch {
    ear: Ear,
    sum: f32,
    n: usize,
    cross: usize,
    last: f32,
    lift: Biquad,
}

impl Watch {
    fn new() -> Watch {
        Watch { ear: Ear::default(), sum: 0.0, n: 0, cross: 0, last: 0.0, lift: Biquad::high_pass(150.0, 0.707) }
    }

    fn hear(&mut self, s: S) -> Option<Moment> {
        let m = self.lift.one(0, (s[0] + s[1]) / 2.0);
        self.sum += m * m;
        self.n += 1;
        self.cross += ((m > 0.0) != (self.last > 0.0)) as usize;
        self.last = m;
        if !self.ear.hear((s[0] + s[1]) / 2.0) {
            return None;
        }
        let n = self.n as f32;
        let out = Moment { level: db((self.sum / n).sqrt()), voiced: self.ear.sure > 0.6, rough: self.cross as f32 / n };
        (self.sum, self.n, self.cross) = (0.0, 0, 0);
        Some(out)
    }
}

/// Turns down breaths between words: long, soft, without a pitch, and not an S.
pub struct Breaths {
    watch: Watch,
    late: Delay,
    /// The last moments, newest last, and the gain worked out for each.
    past: Vec<(Moment, f32)>,
    speech: f32,
    gain: f32,
    tick: usize,
    less: f32,
    reach: f32,
}

impl Breaths {
    /// Moments (10 ms) it looks ahead.
    const AHEAD: usize = 24;

    pub fn new(sensitivity: f32, less: f32) -> Breaths {
        Breaths { watch: Watch::new(), late: Delay::new((Self::AHEAD + 6) * 480), past: vec![(Moment { level: -140.0, ..Default::default() }, 0.0); Self::AHEAD + 4], speech: -30.0, gain: 1.0, tick: 0, less, reach: sensitivity / 100.0 }
    }
}

impl Fx for Breaths {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let late = self.delay();
        for s in buf {
            self.late.push(*s);
            if let Some(m) = self.watch.hear(*s) {
                self.tick = 0;
                if m.voiced && m.level > -50.0 {
                    self.speech += (m.level - self.speech) * if m.level > self.speech { 0.06 } else { 0.008 };
                }
                self.past.remove(0);
                self.past.push((m, 0.0));
                // How many moments up to now could be one breath.
                let (sp, reach) = (self.speech, self.reach);
                let breath = |m: &Moment| !m.voiced && m.level < sp - 14.0 + 8.0 * reach && m.level > sp - 42.0 - 10.0 * reach && (0.02..0.24 + 0.08 * reach).contains(&m.rough);
                let run = self.past.iter().rev().take_while(|p| breath(&p.0)).count();
                if run >= 10 {
                    let n = self.past.len();
                    self.past[n - run..].iter_mut().for_each(|p| p.1 = 1.0);
                }
            }
            self.tick += 1;
            // The gain of the moment being let out, a touch early.
            let i = self.past.len() - 1 - Self::AHEAD.min(self.past.len() - 1);
            let want = if self.past[(i + 1).min(self.past.len() - 1)].1 > 0.5 { amp(-self.less) } else { 1.0 };
            self.gain += (want - self.gain) * 0.0025;
            let x = self.late.get(late);
            *s = [x[0] * self.gain, x[1] * self.gain];
        }
    }

    fn set(&mut self, v: &[f32]) {
        (self.reach, self.less) = (v[0] / 100.0, v[1]);
    }

    fn delay(&self) -> usize {
        Self::AHEAD * 480
    }
}

/// The burst of air of a P or B on the microphone: cuts the lows only while it lasts.
pub struct Pops {
    split: Split,
    /// Under what a voice has: the lowest ones start at 80 Hz, a burst of air goes down to 0.
    deep: Split,
    low: [Follow; 2],
    voice: Follow,
    rest: Follow,
    late: Delay,
    high_wait: Delay,
    gain: f32,
    hold: usize,
    k: f32,
}

impl Pops {
    const AHEAD: usize = 720;

    pub fn new(sensitivity: f32, below: f32) -> Pops {
        Pops { split: Split::new(below), deep: Split::new(75.0), voice: Follow::new(2.0, 30.0), low: [Follow::new(2.0, 30.0), Follow::new(120.0, 250.0)], rest: Follow::new(3.0, 60.0), late: Delay::new(Self::AHEAD * 2), high_wait: Delay::new(Self::AHEAD * 2), gain: 1.0, hold: 0, k: 6.0 * (2.0f32 / 6.0).powf(sensitivity / 100.0) }
    }
}

impl Pops {
    /// Whether a burst of air is going by.
    pub fn caught(&self) -> bool {
        self.hold > 0
    }
}

impl Fx for Pops {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        // Lows and the rest wait together; only the lows are turned down.
        for s in buf {
            let (l, h) = self.split.run(*s);
            let (d, v) = self.deep.run(l);
            let e = |x: S| x[0].abs().max(x[1].abs());
            let (fast, slow, rest) = (self.low[0].to(e(d)), self.low[1].to(e(d)), self.rest.to(e(h)));
            let voice = self.voice.to(e(v));
            if fast > 0.02 && fast > slow * self.k * 0.92 && fast > rest * self.k * 0.15 && fast > voice * self.k * 0.18 {
                self.hold = 48 * 45 + Self::AHEAD;
            }
            self.hold = self.hold.saturating_sub(1);
            let want = if self.hold > 0 { 0.06 } else { 1.0 };
            self.gain += (want - self.gain) * if want < self.gain { 0.008 } else { 0.0009 };
            self.late.push(l);
            self.high_wait.push(h);
            let (low, high) = (self.late.get(Self::AHEAD), self.high_wait.get(Self::AHEAD));
            *s = [high[0] + low[0] * self.gain, high[1] + low[1] * self.gain];
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.k = 6.0 * (2.0f32 / 6.0).powf(v[0] / 100.0);
        self.split.retune(v[1]);
    }

    fn delay(&self) -> usize {
        Self::AHEAD
    }
}

/// Wind and handling: lows that come and go without a voice.
pub struct Wind {
    cut: [Biquad; 2],
    split: Split,
    watch: Watch,
    voiced: f32,
    gain: f32,
    late: Delay,
    amount: f32,
}

impl Wind {
    pub fn new(amount: f32) -> Wind {
        let mut w = Wind { cut: [Biquad::default(); 2], split: Split::new(260.0), watch: Watch::new(), voiced: 0.0, gain: 1.0, late: Delay::new(4096), amount };
        w.set(&[amount * 100.0]);
        w
    }
}

impl Fx for Wind {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        for s in buf {
            if let Some(m) = self.watch.hear(*s) {
                self.voiced = if m.voiced { 1.0 } else { (self.voiced - 0.12).max(0.0) };
            }
            self.late.push(*s);
            let mut x = self.late.get(Ear::LATE);
            x = self.cut[0].both(x);
            x = self.cut[1].both(x);
            let (l, h) = self.split.run(x);
            let want = 1.0 - self.amount * 0.97 * (1.0 - self.voiced.min(1.0));
            self.gain += (want - self.gain) * 0.0015;
            *s = [l[0] * self.gain + h[0], l[1] * self.gain + h[1]];
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.amount = v[0] / 100.0;
        let hz = 40.0 + 65.0 * self.amount;
        self.cut[0].retune(Biquad::high_pass(hz, 0.54));
        self.cut[1].retune(Biquad::high_pass(hz, 1.31));
    }

    fn delay(&self) -> usize {
        Ear::LATE
    }
}

/// What other microphones pick up of the same: turned down where another track has it louder.
pub struct Bleed<F: FnMut(i64, &mut [S]) + Send> {
    stft: Stft,
    other: Stft,
    /// Reads the other tracks.
    read: F,
    room: Vec<S>,
    spec: Vec<f32>,
    /// How much of the others is heard here, for each bin.
    leak: Vec<f32>,
    gain: Vec<f32>,
    amount: f32,
}

impl<F: FnMut(i64, &mut [S]) + Send> Bleed<F> {
    pub fn new(amount: f32, read: F) -> Self {
        let stft = Stft::new(2048, 4);
        let bins = stft.n / 2 + 1;
        Bleed { stft, other: Stft::new(2048, 4), read, room: Vec::new(), spec: vec![0.0; bins], leak: vec![0.05; bins], gain: vec![1.0; bins], amount }
    }
}

impl<F: FnMut(i64, &mut [S]) + Send> Fx for Bleed<F> {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        let hop = self.stft.hop;
        let mut at = 0;
        // Both spectra must be of the same piece.
        while at < buf.len() {
            let n = (hop - ((pos + at as i64).rem_euclid(hop as i64)) as usize).min(buf.len() - at);
            self.room.resize(n, [0.0; 2]);
            (self.read)(pos + at as i64, &mut self.room);
            let spec = &mut self.spec;
            self.other.run(&mut self.room, |o| {
                for (k, s) in spec.iter_mut().enumerate() {
                    *s = mix(*s, (o[0][k].norm_sqr() + o[1][k].norm_sqr()) / 2.0, 0.6);
                }
            });
            let (spec, leak, gain, amount) = (&self.spec, &mut self.leak, &mut self.gain, self.amount);
            self.stft.run(&mut buf[at..at + n], |x| {
                for k in 0..spec.len() {
                    let me = (x[0][k].norm_sqr() + x[1][k].norm_sqr()) / 2.0;
                    if spec[k] > 1e-4 {
                        // The least there ever is of it here while the other one plays.
                        let r = (me / spec[k]).min(1.0);
                        leak[k] = if r < leak[k] { mix(leak[k], r, 0.05) } else { leak[k] * 1.0015 + 1e-6 }.min(0.7);
                    }
                    let other = spec[k] * leak[k] * 5.0;
                    let g = (1.0 - amount * other / (me + other + 1e-12)).max(amp(-30.0 * amount));
                    gain[k] = mix(gain[k], g, if g > gain[k] { 0.7 } else { 0.4 });
                    x[0][k] *= gain[k];
                    x[1][k] *= gain[k];
                }
            });
            at += n;
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.amount = v[0] / 100.0;
    }

    fn delay(&self) -> usize {
        self.stft.n
    }
}

/// Changes to areas of the spectrum ([`halos_core::sound::Mend`]), for a whole file read
/// from its start. `read` gives the sound, `write` takes it, `frames` long.
pub fn mend(mends: &[halos_core::sound::Mend], frames: u64, from: i64, mut read: impl FnMut(i64, &mut [S]), mut write: impl FnMut(&[S]) -> Result<(), String>) -> Result<(), String> {
    use halos_core::sound::MendKind;
    let mut st = Stft::new(2048, 8);
    let (n, hop) = (st.n, st.hop);
    let bins = n / 2 + 1;
    let hz: Vec<f32> = (0..bins).map(|k| st.hz(k)).collect();
    // What healing fills with: the loudness of the last pieces that weren't touched.
    let mut clean = vec![0.0f32; bins];
    // And the pieces that come after, kept waiting.
    let ahead = Vec::from_iter(mends.iter().filter(|m| m.kind == MendKind::Heal).map(|m| {
        let end = m.shape.iter().map(|p| p.0).fold(0.0, f64::max) + m.brush.0;
        let mut b = vec![[0.0; 2]; n + 4 * hop];
        read((end * RATE as f64) as i64 + 480, &mut b);
        let x: Vec<f32> = b.iter().map(|s| (s[0] + s[1]) / 2.0).collect();
        let k = noise_scale(&st);
        crate::spectrum::power(&x, n).into_iter().map(|p| (p * k).sqrt()).collect::<Vec<f32>>()
    }));
    let total = frames as i64 + n as i64;
    let mut buf = vec![[0.0; 2]; hop];
    let mut at = 0i64;
    let mut seed = 1u64;
    while at < total {
        read(from + at, &mut buf);
        // The piece in work covers the `n` samples up to the end of this block.
        let now = (from + at + hop as i64 - n as i64 / 2) as f64 / RATE as f64;
        st.run(&mut buf, |x| {
            let mut touched = false;
            let mut heal = 0;
            for m in mends {
                let hi = m.kind == MendKind::Heal;
                let mine = heal;
                heal += hi as usize;
                let (a, b) = m.shape.iter().fold((f64::MAX, f64::MIN), |r, p| (r.0.min(p.0), r.1.max(p.0)));
                let near = m.brush.0 + 0.02;
                if now < a - near || now > b + near {
                    continue;
                }
                for k in 1..bins {
                    let w = inside(m, now, hz[k]);
                    if w <= 0.0 {
                        continue;
                    }
                    touched = true;
                    match m.kind {
                        MendKind::Quieter => {
                            let g = amp(m.db * w);
                            x[0][k] *= g;
                            x[1][k] *= g;
                        }
                        MendKind::Heal => {
                            // From before to after, with a phase of its own so it doesn't ring.
                            let u = if b > a { ((now - a) / (b - a)).clamp(0.0, 1.0) as f32 } else { 0.5 };
                            let want = mix(clean[k], ahead[mine][k], u);
                            for x in x.iter_mut() {
                                let is = x[k].norm();
                                if is > want {
                                    seed += 1;
                                    let turn = crate::filters::noise(seed) * std::f32::consts::PI;
                                    let made = C::from_polar(want, x[k].arg() + turn * w);
                                    x[k] = x[k] * (1.0 - w) + made * w;
                                }
                            }
                        }
                        MendKind::Only => {}
                    }
                }
            }
            if mends.iter().any(|m| m.kind == MendKind::Only) {
                for k in 0..bins {
                    let w = mends.iter().filter(|m| m.kind == MendKind::Only).map(|m| inside(m, now, hz[k])).fold(0.0, f32::max);
                    x[0][k] *= w;
                    x[1][k] *= w;
                }
            }
            if !touched {
                for k in 0..bins {
                    clean[k] = mix(clean[k], (x[0][k].norm() + x[1][k].norm()) / 2.0, 0.2);
                }
            }
        });
        // The first `n` are what came before the start.
        let skip = (n as i64 - at).clamp(0, hop as i64) as usize;
        if skip < hop {
            let left = (total - at).min(hop as i64) as usize;
            write(&buf[skip..left.max(skip)])?;
        }
        at += hop as i64;
    }
    Ok(())
}

/// How far inside a mend's area a moment and a pitch are, 0 to 1 (soft at the edge).
pub fn inside(m: &halos_core::sound::Mend, t: f64, hz: f32) -> f32 {
    let oct = |hz: f32| hz.max(10.0).log2() as f64;
    if m.brush.0 > 0.0 {
        // Near the brush's path, measured in brushes.
        let p = |q: &(f64, f32)| ((q.0 - t) / m.brush.0, (oct(q.1) - oct(hz)) / m.brush.1.max(0.01) as f64);
        let mut d = m.shape.first().map(p).map_or(f64::MAX, |p| p.0.hypot(p.1));
        for w in m.shape.windows(2) {
            let (a, b) = (p(&w[0]), p(&w[1]));
            let (x, y) = (b.0 - a.0, b.1 - a.1);
            let u = (-(a.0 * x + a.1 * y) / (x * x + y * y).max(1e-12)).clamp(0.0, 1.0);
            d = d.min((a.0 + x * u).hypot(a.1 + y * u));
        }
        return ((1.15 - d) / 0.3).clamp(0.0, 1.0) as f32;
    }
    // Inside the closed shape, and how far from its nearest side (5 ms, a tenth of an octave).
    let y = oct(hz);
    let q: Vec<(f64, f64)> = m.shape.iter().map(|p| ((p.0 - t) / 0.005, (oct(p.1) - y) / 0.05)).collect();
    let mut within = false;
    let mut d = f64::MAX;
    for i in 0..q.len() {
        let (a, b) = (q[i], q[(i + 1) % q.len()]);
        if (a.1 > 0.0) != (b.1 > 0.0) && a.0 + (b.0 - a.0) * (-a.1 / (b.1 - a.1)) > 0.0 {
            within = !within;
        }
        let (x, z) = (b.0 - a.0, b.1 - a.1);
        let u = (-(a.0 * x + a.1 * z) / (x * x + z * z).max(1e-12)).clamp(0.0, 1.0);
        d = d.min((a.0 + x * u).hypot(a.1 + z * u));
    }
    (0.5 + if within { d } else { -d } / 2.0).clamp(0.0, 1.0) as f32
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::filters::noise;
    use crate::filters::tests::{at_hz, rms, tone};
    use crate::pitch::tests::voice;

    /// Real talking to measure with (`HALOS_SPEECH`), or a made voice.
    pub fn talking() -> Vec<S> {
        if let Ok(p) = std::env::var("HALOS_SPEECH") {
            let p = crate::pcm::store().media_now(&p).unwrap();
            let mut x = vec![[0.0; 2]; (p.frames as usize).min(48000 * 18)];
            p.read(0, &mut x);
            return x;
        }
        let mut x = voice(48000 * 10, |t| if t % 1.3 < 0.8 { 120.0 + 25.0 * (t * 2.0).sin() } else { 0.0 });
        x.iter_mut().for_each(|s| *s = [s[0] * 1.5, s[1] * 1.5]);
        x
    }

    pub fn run(f: &mut dyn Fx, x: &[S]) -> Vec<S> {
        // Out as long as it went in, in its place.
        let late = f.delay();
        let mut y = x.to_vec();
        y.resize(x.len() + late, [0.0; 2]);
        for (i, c) in y.chunks_mut(480).enumerate() {
            f.run(i as i64 * 480, c);
        }
        y.split_off(late)
    }

    pub fn add(x: &[S], n: impl Fn(usize) -> f32) -> Vec<S> {
        x.iter().enumerate().map(|(i, s)| [s[0] + n(i), s[1] + n(i)]).collect()
    }

    /// (noise left while nobody talks, how far the talking is from the clean one) in dB.
    pub fn score(clean: &[S], y: &[S]) -> (f32, f32) {
        let (mut still, mut n) = (0.0f32, 0);
        let (mut far, mut m) = (0.0f32, 0);
        let (a, b) = (clean.chunks(2048), y.chunks(2048));
        for (a, b) in a.zip(b) {
            if a.len() < 2048 {
                break;
            }
            if db(rms(a)) < -70.0 {
                still += rms(b).powi(2);
                n += 1;
            } else if db(rms(a)) > -35.0 {
                let p = |x: &[S]| crate::spectrum::power(&x.iter().map(|s| s[0]).collect::<Vec<_>>(), 2048);
                let (p, q) = (p(a), p(b));
                // In bands, as an ear hears them.
                let mut k = 4;
                while k < 700 {
                    let to = (k as f32 * 1.25) as usize + 1;
                    let l = |p: &[f32]| 10.0 * (p[k..to].iter().sum::<f32>() + 1e-9).log10();
                    far += (l(&p) - l(&q)).abs();
                    m += 1;
                    k = to;
                }
            }
        }
        (db((still / n.max(1) as f32).sqrt()), far / m.max(1) as f32)
    }

    fn hiss(i: usize) -> f32 {
        0.01 * noise(i as u64)
    }

    #[test]
    fn steady_noise_goes_and_the_voice_stays() {
        let x = talking();
        let y = add(&x, hiss);
        let p = crate::pcm::keep(&y);
        let before = score(&x, &y);
        for (less, reach) in [(12.0, 0.5), (24.0, 0.5), (24.0, 0.0), (36.0, 1.0)] {
            let z = run(&mut Denoise::new(&p.heard.noise, less, reach), &y);
            let after = score(&x, &z);
            println!("noise {less} {reach}: still {:.1} -> {:.1} dB, voice off {:.2} -> {:.2} dB", before.0, after.0, before.1, after.1);
            assert!(after.0 < before.0 - (less * if reach > 0.0 { 0.75 } else { 0.65 }).min(20.0), "{less}: {before:?} {after:?}");
            assert!(after.1 < before.1, "{less}: {before:?} {after:?}");
        }
    }

    #[test]
    fn a_voice_is_kept_out_of_any_noise() {
        let x = talking();
        // Comes and goes, so no print of it helps: a street.
        let mut low = Biquad::low_pass(600.0, 0.7);
        let street: Vec<f32> = (0..x.len()).map(|i| low.one(0, noise(i as u64)) * 0.12 * (0.6 + 0.4 * (i as f32 / 30000.0).sin())).collect();
        let y = add(&x, |i| street[i]);
        let (before, z) = (score(&x, &y), run(&mut VoiceOnly::new(1.0, 1.0), &y));
        let after = score(&x[48000..], &z[48000..]);
        println!("street: still {:.1} -> {:.1} dB, voice off {:.2} -> {:.2} dB", before.0, after.0, before.1, after.1);
        let clean = score(&x, &run(&mut VoiceOnly::new(1.0, 0.0), &x));
        println!("nothing to take: voice off {:.2} dB", clean.1);
        if std::env::var("HALOS_SPEECH").is_ok() {
            assert!(after.0 < before.0 - 25.0);
            // It comes out when it says.
            let z = run(&mut VoiceOnly::new(1.0, 0.0), &x);
            let like = |d: isize| (60000..90000).map(|i| x[i][0] * z[(i as isize + d) as usize][0]).sum::<f32>();
            let best = (-500..500).max_by(|a, b| like(*a).total_cmp(&like(*b))).unwrap();
            assert!(best.abs() < 6, "{best} samples off");
        }
    }

    #[test]
    fn hum_goes() {
        let x = talking();
        let y = add(&x, |i| (1..8).map(|h| 0.02 / h as f32 * (i as f32 / SR * 50.0 * h as f32 % 1.0 * std::f32::consts::TAU).sin()).sum());
        let (before, after) = (score(&x, &y), score(&x, &run(&mut Hum::new(50.0, 30.0), &y)));
        println!("hum: still {:.1} -> {:.1} dB, voice off {:.2} -> {:.2} dB", before.0, after.0, before.1, after.1);
        assert!(after.0 < before.0 - 14.0 && after.1 < before.1 + 0.4);
    }

    #[test]
    fn echo_is_less() {
        let x = talking();
        let y = run(&mut crate::fx::Reverb::with([40.0, 1.0, 5.0, 20.0, 100.0, 35.0]), &x);
        let p = crate::pcm::keep(&y);
        println!("room: {:.2} s heard of 1.0", p.decay());
        let gone = |y: &[S]| score(&x, y);
        let (before, after) = (gone(&y), gone(&run(&mut Dereverb::new(p.decay(), 1.0, 0.4), &y)));
        println!("echo: still {:.1} -> {:.1} dB, voice off {:.2} -> {:.2} dB", before.0, after.0, before.1, after.1);
        // (A made voice holds its notes, and those lose a little.)
        assert!(after.0 < before.0 - 5.0 && (after.1 < before.1 || std::env::var("HALOS_SPEECH").is_err()));
        let dry = gone(&run(&mut Dereverb::new(0.2, 1.0, 0.4), &x));
        println!("no echo: voice off {:.2}", dry.1);
    }

    fn off(a: &[S], b: &[S]) -> f32 {
        let e: Vec<S> = a.iter().zip(b).map(|(a, b)| [a[0] - b[0], a[1] - b[1]]).collect();
        db(rms(&e) / rms(a))
    }

    #[test]
    fn clicks_go_and_nothing_else() {
        let x = talking();
        let mut y = x.clone();
        for k in 0..60 {
            let i = 5000 + k * 7177;
            for j in 0..4 + k % 20 {
                y[i + j][0] += 0.25 * noise((k * 100 + j) as u64);
                y[i + j][1] += 0.25 * noise((k * 100 + j) as u64);
            }
        }
        let z = run(&mut Declick::clicks(60.0, 3.0), &y);
        // Around each click, for those that aren't lost under the talking. (Computer voices
        // have clicks of their own, where their pieces are joined: those go too.)
        let mut better: Vec<f32> = (0..60)
            .map(|k| 5000 + k * 7177 - 20..5000 + k * 7177 + 50)
            .filter(|r| off(&x[r.start - 400..r.end + 400], &y[r.start - 400..r.end + 400]) > -20.0)
            .map(|r| off(&x[r.clone()], &z[r.clone()]) - off(&x[r.clone()], &y[r]))
            .collect();
        better.sort_by(f32::total_cmp);
        println!("clicks: {} of 60 heard, dB better: {better:.0?}", better.len());
        assert!(better[better.len() / 2] < -12.0);
        let mut y = x.clone();
        (0..x.len()).filter(|i| noise(*i as u64 ^ 5) > 0.997).for_each(|i| y[i] = [y[i][0] + 0.06 * noise(i as u64), y[i][1] + 0.06 * noise(i as u64)]);
        let z = run(&mut Declick::crackle(60.0, 6.0), &y);
        let clean = off(&x, &run(&mut Declick::crackle(60.0, 6.0), &x));
        let (before, after) = (score(&x, &y), score(&x, &z));
        println!("crackle: still {:.1} -> {:.1}, voice off {:.2} -> {:.2} dB, on clean {clean:.1}", before.0, after.0, before.1, after.1);
        assert!(after.0 < before.0 - 5.0 && after.1 < before.1);
    }

    #[test]
    fn tops_that_were_cut_off_come_back() {
        let x = talking();
        let top = x.iter().map(|s| s[0].abs()).fold(0.0, f32::max);
        let y: Vec<S> = x.iter().map(|s| s.map(|v| v.clamp(-top * 0.45, top * 0.45) / (top * 0.45) * 0.98)).collect();
        let was: Vec<S> = x.iter().map(|s| s.map(|v| v / (top * 0.45) * 0.98)).collect();
        let z = run(&mut Declip::new(-1.0, 1.0), &y);
        println!("cut off: {:.1} -> {:.1} dB off", off(&was, &y), off(&was, &z));
        assert!(off(&was, &z) < off(&was, &y) - 6.0);
        let x: Vec<S> = x.iter().map(|s| s.map(|v| v / top * 0.8)).collect();
        assert!(off(&x, &run(&mut Declip::new(-1.0, 1.0), &x)) < -60.0, "a clean one stays");
    }

    #[test]
    fn holes_are_filled() {
        let x = tone(440.0, 0.4, 150000);
        for n in [240, 2400, 9600] {
            let mut y = x.clone();
            y[60000..60000 + n].fill([0.0; 2]);
            let z = run(&mut Gaps::new(500.0), &y);
            let loud = db(rms(&z[60000 + n / 4..60000 + n * 3 / 4]) / rms(&x));
            println!("hole {n}: {loud:.1} dB of the tone, {:.1} dB off", off(&x[60000..60000 + n], &z[60000..60000 + n]));
            assert!(loud.abs() < 3.5);
            let jump = z[59000..70000].windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max);
            assert!(jump < 0.06, "{jump}");
        }
    }

    #[test]
    fn a_sharp_s_is_softer_and_a_vowel_is_not() {
        let mut x = voice(96000, |t| if t < 1.0 { 130.0 } else { 0.0 });
        let mut hp = Biquad::high_pass(5000.0, 0.7);
        (60000..72000).for_each(|i| x[i] = [hp.one(0, noise(i as u64)) * 0.3; 2]);
        let y = run(&mut Deess::new(10.0, 6500.0), &x);
        let less = |a: usize, b: usize| db(rms(&y[a..b]) / rms(&x[a..b]));
        println!("S {:.1} dB, vowel {:.1} dB", less(62000, 72000), less(5000, 45000));
        assert!(less(62000, 72000) < -6.0 && less(5000, 45000) > -0.5);
    }

    #[test]
    fn breaths_pops_and_wind_go() {
        let base = voice(48000 * 6, |t| if t % 2.0 < 1.2 { 140.0 } else { 0.0 });
        let mut bp = Biquad::band_pass(1800.0, 0.6);
        let breath = |i: usize| (72000 + 7000..72000 + 19000).contains(&(i % 96000)) as i32 as f32;
        let v = rms(&base);
        let x: Vec<S> = base.iter().enumerate().map(|(i, s)| { let b = bp.one(0, noise(i as u64)) * v * 0.18 * breath(i); [s[0] + b, s[1] + b] }).collect();
        let y = run(&mut Breaths::new(50.0, 18.0), &x);
        let less = |a: usize, b: usize| db(rms(&y[a..b]) / rms(&x[a..b]).max(1e-9));
        println!("breath {:.1} dB, voice {:.1} dB", less(96000 + 82000, 96000 + 90000), less(100000, 150000));
        assert!(less(96000 + 82000, 96000 + 90000) < -12.0 && less(100000, 150000) > -0.5);

        let mut x = base.clone();
        (0..3).for_each(|k| (0..2400).for_each(|j| {
            let g = (j as f32 / 2400.0 * std::f32::consts::PI).sin() * 0.5 * (j as f32 / SR * 45.0 * std::f32::consts::TAU).sin();
            x[k * 96000 + 60000 + j] = [g; 2];
        }));
        let y = run(&mut Pops::new(60.0, 180.0), &x);
        println!("pop {:.1} dB, voice off {:.1} dB", db(rms(&y[156000..158400]) / rms(&x[156000..158400])), db(rms(&y[100000..150000]) / rms(&x[100000..150000])));
        assert!(rms(&y[156000..158400]) < rms(&x[156000..158400]) * 0.3 && (rms(&y[100000..150000]) / rms(&x[100000..150000]) - 1.0).abs() < 0.03);

        let mut lp = [Biquad::low_pass(120.0, 0.7); 2];
        let wind: Vec<f32> = (0..base.len()).map(|i| { let a = lp[0].one(0, noise(i as u64)); lp[1].one(0, a) * 1.2 * (0.5 + 0.5 * (i as f32 / 20000.0).sin()) }).collect();
        let x = add(&base, |i| wind[i]);
        let y = run(&mut Wind::new(1.0), &x);
        let quiet = 96000 + 68000..96000 + 94000;
        println!("wind {:.1} dB while quiet; voice at 420 Hz {:.1} dB", db(rms(&y[quiet.clone()]) / rms(&x[quiet])), db(at_hz(&y[100000..150000], 700.0) / at_hz(&base[100000..150000], 700.0)));
        assert!(rms(&y[96000 + 68000..96000 + 94000]) < rms(&x[96000 + 68000..96000 + 94000]) * 0.12);
    }

    #[test]
    fn another_microphone_is_heard_less() {
        let me = voice(48000 * 8, |t| if t % 2.0 < 0.9 { 120.0 } else { 0.0 });
        let other = voice(48000 * 8, |t| if t % 2.0 > 1.0 { 210.0 } else { 0.0 });
        let x: Vec<S> = me.iter().zip(&other).map(|(a, b)| [a[0] + 0.15 * b[0]; 2]).collect();
        let y = run(&mut Bleed::new(1.0, |at, b: &mut [S]| b.iter_mut().enumerate().for_each(|(i, s)| *s = other.get((at + i as i64) as usize).copied().unwrap_or_default())), &x);
        let less = |t: f32| { let a = (t * SR) as usize; db(rms(&y[a..a + 24000]) / rms(&x[a..a + 24000])) };
        println!("bleed {:.1} dB, own voice {:.1} dB", less(5.3), less(6.2));
        assert!(less(5.3) < -12.0 && less(6.2) > -1.0);
    }

    #[test]
    fn a_painted_area_is_healed_and_the_rest_is_not_touched() {
        use halos_core::sound::{Mend, MendKind};
        // A phone rings at 3 kHz over noise and a low note.
        let low = tone(300.0, 0.2, 96000);
        let x: Vec<S> = low.iter().enumerate().map(|(i, s)| { let r = if (40000..52000).contains(&i) { 0.2 * (i as f32 / 16.0 * std::f32::consts::TAU).sin() } else { 0.0 }; [s[0] + r + 0.004 * noise(i as u64); 2] }).collect();
        let shape = vec![(0.8, 2500.0), (1.12, 2500.0), (1.12, 3600.0), (0.8, 3600.0)];
        let go = |kind, db| {
            let mut y = Vec::new();
            mend(&[Mend { kind, shape: shape.clone(), brush: (0.0, 0.0), db }], 96000, 0, |at, b| b.iter_mut().enumerate().for_each(|(i, s)| *s = x.get((at + i as i64).max(0) as usize).copied().unwrap_or_default()), |b| { y.extend_from_slice(b); Ok(()) }).unwrap();
            y
        };
        let y = go(MendKind::Heal, 0.0);
        assert_eq!(y.len(), 96000);
        let at = |y: &[S], hz| db(at_hz(&y[42000..50000], hz));
        println!("ring {:.1} -> {:.1} dB, note {:.2} -> {:.2}", at(&x, 3000.0), at(&y, 3000.0), at(&x, 300.0), at(&y, 300.0));
        assert!(at(&y, 3000.0) < -50.0 && (at(&y, 300.0) - at(&x, 300.0)).abs() < 0.1);
        assert!(off(&x[60000..], &y[60000..]) < -50.0, "{}", off(&x[60000..], &y[60000..]));
        assert!((at(&go(MendKind::Quieter, -20.0), 3000.0) - at(&x, 3000.0) + 20.0).abs() < 1.5);
        let only = go(MendKind::Only, 0.0);
        assert!((at(&only, 3000.0) - at(&x, 3000.0)).abs() < 0.5 && at(&only, 300.0) < -60.0);
    }
}
