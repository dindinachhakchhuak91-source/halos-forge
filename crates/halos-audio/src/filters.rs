//! Small building blocks for the effects: filters, level followers, delay lines and slow
//! waves. Everything runs on stereo samples at [`RATE`].

use std::f64::consts::{PI, TAU};

/// Samples a second everywhere in the sound editor.
pub const RATE: u32 = 48000;
pub const SR: f32 = RATE as f32;

/// One moment of sound: left and right.
pub type S = [f32; 2];

pub fn amp(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

pub fn db(amp: f32) -> f32 {
    if amp <= 1e-7 { -140.0 } else { 20.0 * amp.log10() }
}

/// How much is left of the old value after one sample, to follow in `ms`.
pub fn coef(ms: f32) -> f32 {
    if ms <= 0.0 { 0.0 } else { (-1.0 / (ms * 0.001 * SR)).exp() }
}

pub fn mix(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

/// A second-order filter (Robert Bristow-Johnson's formulas).
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [[f64; 2]; 2],
}

impl Default for Biquad {
    fn default() -> Self {
        Biquad { b: [1.0, 0.0, 0.0], a: [0.0; 2], z: [[0.0; 2]; 2] }
    }
}

impl Biquad {
    fn from(b: [f64; 3], a: [f64; 3]) -> Biquad {
        Biquad { b: b.map(|v| v / a[0]), a: [a[1] / a[0], a[2] / a[0]], z: [[0.0; 2]; 2] }
    }

    fn w(hz: f32, q: f32) -> (f64, f64) {
        let w = TAU * (hz as f64).clamp(5.0, RATE as f64 * 0.49) / RATE as f64;
        (w.cos(), w.sin() / (2.0 * q.max(0.05) as f64))
    }

    pub fn low_pass(hz: f32, q: f32) -> Biquad {
        let (c, al) = Self::w(hz, q);
        Self::from([(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0], [1.0 + al, -2.0 * c, 1.0 - al])
    }

    pub fn high_pass(hz: f32, q: f32) -> Biquad {
        let (c, al) = Self::w(hz, q);
        Self::from([(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0], [1.0 + al, -2.0 * c, 1.0 - al])
    }

    /// 0 dB at its middle.
    pub fn band_pass(hz: f32, q: f32) -> Biquad {
        let (c, al) = Self::w(hz, q);
        Self::from([al, 0.0, -al], [1.0 + al, -2.0 * c, 1.0 - al])
    }

    pub fn notch(hz: f32, q: f32) -> Biquad {
        let (c, al) = Self::w(hz, q);
        Self::from([1.0, -2.0 * c, 1.0], [1.0 + al, -2.0 * c, 1.0 - al])
    }

    pub fn all_pass(hz: f32, q: f32) -> Biquad {
        let (c, al) = Self::w(hz, q);
        Self::from([1.0 - al, -2.0 * c, 1.0 + al], [1.0 + al, -2.0 * c, 1.0 - al])
    }

    pub fn peak(hz: f32, q: f32, gain: f32) -> Biquad {
        let (c, al) = Self::w(hz, q);
        let g = 10f64.powf(gain as f64 / 40.0);
        Self::from([1.0 + al * g, -2.0 * c, 1.0 - al * g], [1.0 + al / g, -2.0 * c, 1.0 - al / g])
    }

    pub fn low_shelf(hz: f32, gain: f32) -> Biquad {
        let (c, al) = Self::w(hz, 0.707);
        let g = 10f64.powf(gain as f64 / 40.0);
        let s = 2.0 * g.sqrt() * al;
        Self::from([g * ((g + 1.0) - (g - 1.0) * c + s), 2.0 * g * ((g - 1.0) - (g + 1.0) * c), g * ((g + 1.0) - (g - 1.0) * c - s)], [(g + 1.0) + (g - 1.0) * c + s, -2.0 * ((g - 1.0) + (g + 1.0) * c), (g + 1.0) + (g - 1.0) * c - s])
    }

    pub fn high_shelf(hz: f32, gain: f32) -> Biquad {
        let (c, al) = Self::w(hz, 0.707);
        let g = 10f64.powf(gain as f64 / 40.0);
        let s = 2.0 * g.sqrt() * al;
        Self::from([g * ((g + 1.0) + (g - 1.0) * c + s), -2.0 * g * ((g - 1.0) + (g + 1.0) * c), g * ((g + 1.0) + (g - 1.0) * c - s)], [(g + 1.0) - (g - 1.0) * c + s, 2.0 * ((g - 1.0) - (g + 1.0) * c), (g + 1.0) - (g - 1.0) * c - s])
    }

    /// A first-order filter: (b0 + b1 z) / (a0 + a1 z).
    pub fn first(b0: f32, b1: f32, a0: f32, a1: f32) -> Biquad {
        Self::from([b0 as f64, b1 as f64, 0.0], [a0 as f64, a1 as f64, 0.0])
    }

    /// Other settings, without a jump: what it remembers stays.
    pub fn retune(&mut self, to: Biquad) {
        (self.b, self.a) = (to.b, to.a);
    }

    #[inline]
    pub fn one(&mut self, ch: usize, x: f32) -> f32 {
        let z = &mut self.z[ch];
        let x = x as f64;
        let y = self.b[0] * x + z[0];
        z[0] = self.b[1] * x - self.a[0] * y + z[1];
        z[1] = self.b[2] * x - self.a[1] * y;
        // Numbers this small only slow the processor down.
        if z[0].abs() < 1e-20 {
            z[0] = 0.0;
        }
        y as f32
    }

    #[inline]
    pub fn both(&mut self, x: S) -> S {
        [self.one(0, x[0]), self.one(1, x[1])]
    }

    pub fn run(&mut self, buf: &mut [S]) {
        buf.iter_mut().for_each(|s| *s = self.both(*s));
    }

    /// Its gain in decibels at a frequency.
    pub fn response(&self, hz: f32) -> f32 {
        let w = TAU * hz as f64 / RATE as f64;
        let at = |c: [f64; 3]| {
            let (re, im) = (c[0] + c[1] * w.cos() + c[2] * (2.0 * w).cos(), c[1] * w.sin() + c[2] * (2.0 * w).sin());
            re * re + im * im
        };
        (10.0 * (at(self.b) / at([1.0, self.a[0], self.a[1]]).max(1e-30)).max(1e-14).log10()) as f32
    }
}

/// Splits in two at a frequency (Linkwitz-Riley, 24 dB an octave): the halves add up to
/// the whole again.
#[derive(Clone, Copy)]
pub struct Split {
    low: [Biquad; 2],
    high: [Biquad; 2],
}

impl Split {
    pub fn new(hz: f32) -> Split {
        let q = std::f32::consts::FRAC_1_SQRT_2;
        Split { low: [Biquad::low_pass(hz, q); 2], high: [Biquad::high_pass(hz, q); 2] }
    }

    pub fn retune(&mut self, hz: f32) {
        let n = Split::new(hz);
        self.low.iter_mut().zip(n.low).for_each(|(a, b)| a.retune(b));
        self.high.iter_mut().zip(n.high).for_each(|(a, b)| a.retune(b));
    }

    #[inline]
    pub fn run(&mut self, x: S) -> (S, S) {
        let l = self.low[0].both(x);
        let h = self.high[0].both(x);
        (self.low[1].both(l), self.high[1].both(h))
    }
}

/// Follows how loud a sound is: quickly up, slowly down.
#[derive(Clone, Copy, Default)]
pub struct Follow {
    pub v: f32,
    up: f32,
    down: f32,
}

impl Follow {
    pub fn new(up_ms: f32, down_ms: f32) -> Follow {
        Follow { v: 0.0, up: coef(up_ms), down: coef(down_ms) }
    }

    pub fn times(&mut self, up_ms: f32, down_ms: f32) {
        (self.up, self.down) = (coef(up_ms), coef(down_ms));
    }

    #[inline]
    pub fn to(&mut self, x: f32) -> f32 {
        let k = if x > self.v { self.up } else { self.down };
        self.v = x + (self.v - x) * k;
        self.v
    }
}

/// The last few moments, to hear them again later.
#[derive(Clone)]
pub struct Delay {
    buf: Vec<S>,
    at: usize,
}

impl Delay {
    pub fn new(max: usize) -> Delay {
        Delay { buf: vec![[0.0; 2]; (max + 4).next_power_of_two()], at: 0 }
    }

    #[inline]
    pub fn push(&mut self, x: S) {
        self.at = (self.at + 1) & (self.buf.len() - 1);
        self.buf[self.at] = x;
    }

    /// `back` samples ago (0 = the newest).
    #[inline]
    pub fn get(&self, back: usize) -> S {
        self.buf[(self.at + self.buf.len() - back.min(self.buf.len() - 1)) & (self.buf.len() - 1)]
    }

    /// Between two samples (a smooth curve through four).
    #[inline]
    pub fn at(&self, back: f32) -> S {
        let back = back.max(1.0);
        let i = back.floor();
        let t = back - i;
        let i = i as usize;
        let (a, b, c, d) = (self.get(i - 1), self.get(i), self.get(i + 1), self.get(i + 2));
        [0, 1].map(|k| {
            let c1 = 0.5 * (c[k] - a[k]);
            let c2 = a[k] - 2.5 * b[k] + 2.0 * c[k] - 0.5 * d[k];
            let c3 = 0.5 * (d[k] - a[k]) + 1.5 * (b[k] - c[k]);
            ((c3 * t + c2) * t + c1) * t + b[k]
        })
    }
}

/// A slow sine at `hz`, that is the same at a moment wherever playing started.
#[inline]
pub fn slow(pos: i64, hz: f32, turn: f32) -> f32 {
    let t = (pos as f64 * hz as f64 / RATE as f64 + turn as f64).fract();
    (t * TAU).sin() as f32
}

/// Even noise, -1 to 1, that always follows from its number.
#[inline]
pub fn noise(i: u64) -> f32 {
    let mut h = i.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((h ^ (h >> 31)) >> 40) as f32 / 8_388_607.5 - 1.0
}

/// Runs a bent curve at twice the rate, so it adds no false tones.
#[derive(Clone)]
pub struct Double {
    up: [[f32; Self::N]; 2],
    down: [[f32; Self::N]; 2],
    taps: [f32; Self::N],
    i: usize,
}

impl Double {
    const N: usize = 32;
    /// Samples it comes out late.
    pub const DELAY: usize = 15;

    pub fn new() -> Double {
        let mut taps = [0.0; Self::N];
        for (i, t) in taps.iter_mut().enumerate().take(31) {
            let x = i as f64 - 15.0;
            let sinc = if x == 0.0 { 1.0 } else { (PI * x / 2.0).sin() / (PI * x / 2.0) };
            let w = 0.42 + 0.5 * (PI * x / 16.0).cos() + 0.08 * (TAU * x / 16.0).cos();
            *t = (sinc * w * 0.5) as f32;
        }
        let sum: f32 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= sum);
        Double { up: [[0.0; Self::N]; 2], down: [[0.0; Self::N]; 2], taps, i: 0 }
    }

    #[inline]
    pub fn run(&mut self, x: S, f: impl Fn(f32) -> f32) -> S {
        let mut out = [0.0; 2];
        let i0 = self.i;
        for ch in 0..2 {
            let mut i = i0;
            for k in 0..2 {
                self.up[ch][i] = if k == 0 { x[ch] * 2.0 } else { 0.0 };
                let mut a = 0.0;
                for (n, t) in self.taps.iter().enumerate() {
                    a += self.up[ch][(i + Self::N - n) % Self::N] * t;
                }
                self.down[ch][i] = f(a);
                if k == 0 {
                    let mut b = 0.0;
                    for (n, t) in self.taps.iter().enumerate() {
                        b += self.down[ch][(i + Self::N - n) % Self::N] * t;
                    }
                    out[ch] = b;
                }
                i = (i + 1) % Self::N;
            }
        }
        self.i = (i0 + 2) % Self::N;
        out
    }
}

impl Default for Double {
    fn default() -> Self {
        Double::new()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn tone(hz: f32, amp: f32, n: usize) -> Vec<S> {
        (0..n).map(|i| [(i as f64 * hz as f64 / RATE as f64 * TAU).sin() as f32 * amp; 2]).collect()
    }

    pub fn rms(b: &[S]) -> f32 {
        (b.iter().map(|s| (s[0] * s[0] + s[1] * s[1]) / 2.0).sum::<f32>() / b.len().max(1) as f32).sqrt()
    }

    /// How loud one tone is in a sound (amplitude).
    pub fn at_hz(b: &[S], hz: f32) -> f32 {
        let (mut re, mut im, mut w) = (0.0f64, 0.0, 0.0);
        for (i, s) in b.iter().enumerate() {
            let win = 0.5 - 0.5 * (TAU * i as f64 / b.len() as f64).cos();
            let p = i as f64 * hz as f64 / RATE as f64 * TAU;
            let x = (s[0] + s[1]) as f64 / 2.0 * win;
            re += x * p.cos();
            im += x * p.sin();
            w += win;
        }
        (2.0 * (re * re + im * im).sqrt() / w) as f32
    }

    #[test]
    fn filters_do_what_their_curve_says() {
        for f in [Biquad::low_pass(1000.0, 0.7), Biquad::high_pass(300.0, 0.7), Biquad::peak(2000.0, 1.0, 6.0), Biquad::low_shelf(200.0, -9.0), Biquad::high_shelf(5000.0, 4.0), Biquad::notch(1000.0, 5.0)] {
            for hz in [100.0, 700.0, 2000.0, 9000.0] {
                let mut b = tone(hz, 0.5, 48000);
                { f }.run(&mut b);
                let got = db(at_hz(&b[24000..], hz) / 0.5);
                assert!((got - f.response(hz)).abs() < 0.1, "{hz}: {got} for {}", f.response(hz));
            }
        }
    }

    #[test]
    fn a_split_adds_up_again() {
        let mut s = Split::new(800.0);
        for hz in [100.0, 800.0, 5000.0] {
            let b: Vec<S> = tone(hz, 0.5, 48000).into_iter().map(|x| s.run(x)).map(|(l, h)| [l[0] + h[0], l[1] + h[1]]).collect();
            assert!((at_hz(&b[24000..], hz) - 0.5).abs() < 0.005, "{hz}");
        }
    }

    #[test]
    fn double_rate_is_late_by_what_it_says_and_adds_no_false_tones() {
        let mut d = Double::new();
        let x = tone(1000.0, 0.5, 4800);
        let y: Vec<S> = x.iter().map(|s| d.run(*s, |v| v)).collect();
        assert!((2000..2100).all(|i| (y[i][0] - x[i - Double::DELAY][0]).abs() < 0.01));
        // 15 kHz pushed hard makes 45 kHz, which would fold back to 3 kHz.
        let x = tone(15000.0, 0.9, 48000);
        let plain: Vec<S> = x.iter().map(|s| s.map(|v| (v * 3.0).tanh())).collect();
        let clean: Vec<S> = x.iter().map(|s| d.run(*s, |v| (v * 3.0).tanh())).collect();
        let (a, b) = (at_hz(&plain[1000..], 3000.0), at_hz(&clean[1000..], 3000.0));
        assert!(b < a * 0.12, "{a} {b}");
    }
}
