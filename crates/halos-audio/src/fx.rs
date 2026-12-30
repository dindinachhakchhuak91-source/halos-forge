//! The effects of the sound editor: one struct for each of
//! [`halos_core::sound_fx::EFFECTS`], made by [`make`]. Everything that sways follows the
//! position in the edit, so it sounds the same wherever playing starts, and in the saved
//! file. The repairs are in [`crate::repair`], the easy voice controls in [`crate::voice`].

use std::collections::VecDeque;
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;

use halos_core::sound_fx::{BANDS, EFFECTS, nearest_note};

use crate::filters::{Biquad, Delay, Double, Follow, RATE, S, SR, Split, amp, coef, db, mix, noise, slow};
use crate::pcm::Pcm;
use crate::pitch::{Ear, SURE, Shifter, midi, ratio};
use crate::repair;
use crate::spectrum::{C, Stft, plan};

/// Something sound runs through.
pub trait Fx: Send {
    /// Changes `buf`, which starts at sample `pos` of the edit.
    fn run(&mut self, pos: i64, buf: &mut [S]);
    /// Other control values, without starting again.
    fn set(&mut self, _values: &[f32]) {}
    /// Samples it comes out late.
    fn delay(&self) -> usize {
        0
    }
    /// Seconds it still rings after the sound ends.
    fn tail(&self) -> f32 {
        0.0
    }
}

/// What an effect may need to know besides its controls.
#[derive(Default)]
pub struct Around {
    /// The noise under the recording, its hum and how long its room rings.
    pub print: Vec<f32>,
    pub hum: (f32, f32),
    pub decay: f32,
    /// How the recording sounds: the power of each bin while it is loud.
    pub tone: Vec<f32>,
    /// The recording to be like.
    pub like: Option<Arc<Pcm>>,
    pub key: usize,
    pub scale: usize,
    /// Reads what the other microphones recorded.
    pub others: Option<Box<dyn FnMut(i64, &mut [S]) + Send>>,
}

/// Several, one after the other.
#[derive(Default)]
pub struct Chain(pub Vec<Box<dyn Fx>>);

impl Chain {
    pub fn add(&mut self, fx: impl Fx + 'static) {
        self.0.push(Box::new(fx));
    }
}

impl Fx for Chain {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        let mut pos = pos;
        for f in &mut self.0 {
            f.run(pos, buf);
            pos -= f.delay() as i64;
        }
    }

    fn delay(&self) -> usize {
        self.0.iter().map(|f| f.delay()).sum()
    }

    fn tail(&self) -> f32 {
        self.0.iter().map(|f| f.tail()).sum()
    }
}

/// Some of the sound with an effect, the rest without (kept in step with it).
pub struct Partly<F: Fx> {
    pub fx: F,
    dry: Delay,
    pub mix: f32,
    room: Vec<S>,
}

impl<F: Fx> Partly<F> {
    pub fn new(fx: F, mix: f32) -> Self {
        Partly { dry: Delay::new(fx.delay() + 1), fx, mix, room: Vec::new() }
    }
}

impl<F: Fx> Fx for Partly<F> {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        self.room.clear();
        self.room.extend_from_slice(buf);
        self.fx.run(pos, buf);
        let late = self.fx.delay();
        for (o, d) in buf.iter_mut().zip(&self.room) {
            self.dry.push(*d);
            let d = self.dry.get(late);
            *o = [mix(d[0], o[0], self.mix), mix(d[1], o[1], self.mix)];
        }
    }

    fn delay(&self) -> usize {
        self.fx.delay()
    }

    fn tail(&self) -> f32 {
        self.fx.tail()
    }
}

/// Lets everything through.
struct Nothing;

impl Fx for Nothing {
    fn run(&mut self, _: i64, _: &mut [S]) {}
}

/// Makes an effect of [`EFFECTS`]. Missing values start where they start in the app.
pub fn make(kind: usize, values: &[f32], a: Around) -> Box<dyn Fx> {
    let v: Vec<f32> = EFFECTS[kind].controls.iter().enumerate().map(|(i, c)| values.get(i).copied().filter(|x| x.is_finite()).unwrap_or(c.3).clamp(c.1, c.2)).collect();
    let mut f: Box<dyn Fx> = match kind {
        0 => Box::new(Filters::equalizer()),
        1 => Box::new(Compressor::default()),
        2 => Box::new(Limiter::new()),
        3 => Box::new(Gate::new(false)),
        4 => Box::new(Multiband::new()),
        5 => Box::new(Filters(vec![Biquad::default(); 4], cuts)),
        6 => Box::new(Warmth::default()),
        7 => Box::new(Filters(vec![Biquad::default(); 7], graphic)),
        8 => Box::new(Moving::default()),
        9 => Box::new(Gate::new(true)),
        10 => Box::new(Punch::new()),
        11 => Box::new(Air::default()),
        12 => match &a.like {
            Some(l) => Box::new(MatchTone::new(&a.tone, &l.heard.tone)),
            None => Box::new(Nothing),
        },
        13 => Box::new(Reverb::new()),
        14 => Box::new(Echo::new()),
        15 => Box::new(Width { split: Split::new(120.0), width: 1.0, bass: true }),
        16 => Box::new(Around3d::new()),
        17 => Box::new(Room::new(a.like.as_deref(), v[0] / 100.0)),
        18 => match &a.like {
            Some(l) => Box::new(MatchRoom::new(&a, l)),
            None => Box::new(Nothing),
        },
        19 => Box::new(Chorus::new()),
        20 => Box::new(Flanger { line: Delay::new(1024), v: [0.0; 3] }),
        21 => Box::new(Phaser { stages: [[[0.0; 2]; 2]; 6], v: [0.0; 3] }),
        22 => Box::new(Tremolo([0.0; 2])),
        23 => Box::new(AutoPan([0.0; 2])),
        24 => Box::new(Vibrato { line: Delay::new(2048), v: [0.0; 2] }),
        25 => Box::new(Ring([0.0; 2])),
        26 => Box::new(Changer::new()),
        27 => Box::new(Doubler { line: Delay::new(8192), v: [1.0, 0.0, 0.0] }),
        28 => Box::new(Harmony::new(a.key, a.scale)),
        29 => Box::new(Vocoder::new(v[0] as usize)),
        30 => Box::new(Tune::new(a.key, a.scale)),
        31 => Box::new(Phone::new()),
        32 => Box::new(Lofi { held: [0.0; 2], since: 1.0, v: [16.0, SR, 0.0] }),
        33 => Box::new(repair::Denoise::new(&a.print, v[0], v[1] / 100.0)),
        34 => Box::new(repair::Hum::new(v[0], v[1])),
        35 => Box::new(repair::Dereverb::new(a.decay, v[0] / 100.0, v[1] / 100.0)),
        36 => Box::new(repair::Deess::new(v[0], v[1])),
        37 => Box::new(repair::Declick::clicks(v[0], v[1])),
        38 => Box::new(repair::Wind::new(v[0] / 100.0)),
        39 => Box::new(repair::Declip::new(v[0], v[1] / 100.0)),
        40 => Box::new(repair::Breaths::new(v[0], v[1])),
        41 => Box::new(repair::Pops::new(v[0], v[1])),
        42 => match a.others {
            Some(o) => Box::new(repair::Bleed::new(v[0] / 100.0, o)),
            None => Box::new(Nothing),
        },
        43 => Box::new(repair::Declick::crackle(v[0], v[1])),
        44 => Box::new(repair::Gaps::new(v[0])),
        _ => Box::new(Nothing),
    };
    f.set(&v);
    f
}

/// Whether other values need the effect made anew (its length or its number of parts).
pub fn needs_new(kind: usize, was: &[f32], now: &[f32]) -> bool {
    matches!(kind, 17 | 29) && was.first() != now.first()
}

/// Through several filters.
#[inline]
pub fn row(f: &mut [Biquad], x: S) -> S {
    f.iter_mut().fold(x, |x, f| f.both(x))
}

fn loud(s: S) -> f32 {
    s[0].abs().max(s[1].abs())
}

// ---------------------------------------------------------------------------------
// Tone

/// A row of filters, set by the controls.
struct Filters(Vec<Biquad>, fn(&[f32]) -> Vec<Biquad>);

impl Filters {
    fn equalizer() -> Filters {
        Filters(vec![Biquad::default(); 5], bands)
    }
}

impl Fx for Filters {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        self.0.iter_mut().for_each(|f| f.run(buf));
    }

    fn set(&mut self, v: &[f32]) {
        self.0.iter_mut().zip((self.1)(v)).for_each(|(a, b)| a.retune(b));
    }
}

/// The equalizer's filters: shelves at the ends, bells between.
pub fn bands(v: &[f32]) -> Vec<Biquad> {
    (0..5)
        .map(|i| {
            let (hz, gain) = (v.get(i * 2).copied().unwrap_or(BANDS[i]), v.get(i * 2 + 1).copied().unwrap_or(0.0));
            match i {
                0 => Biquad::low_shelf(hz, gain),
                4 => Biquad::high_shelf(hz, gain),
                _ => Biquad::peak(hz, 1.0, gain),
            }
        })
        .collect()
}

pub const GRAPHIC: [f32; 7] = [60.0, 150.0, 400.0, 1000.0, 2400.0, 6000.0, 15000.0];

fn graphic(v: &[f32]) -> Vec<Biquad> {
    GRAPHIC.iter().zip(v).map(|(hz, g)| Biquad::peak(*hz, 1.1, *g)).collect()
}

/// Cuts below and above, 24 dB an octave.
fn cuts(v: &[f32]) -> Vec<Biquad> {
    let q = 1.31 * 6f32.powf(v[2] / 100.0) / 6f32.powf(0.2);
    // All the way open is no filter at all.
    let hp = |q| if v[0] <= 20.5 { Biquad::default() } else { Biquad::high_pass(v[0], q) };
    let lp = |q| if v[1] >= 19900.0 { Biquad::default() } else { Biquad::low_pass(v[1], q) };
    vec![hp(0.54), hp(q), lp(0.54), lp(q)]
}

/// Tape and tubes: soft on the peaks, with the overtones they add.
#[derive(Default)]
pub struct Warmth {
    over: Double,
    tilt: [Biquad; 2],
    dc: Biquad,
    push: f32,
    gain: f32,
    mix: f32,
    dry: Option<Delay>,
}

impl Fx for Warmth {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let dry = self.dry.get_or_insert_with(|| Delay::new(64));
        let (push, gain) = (self.push, self.gain);
        const LEAN: f32 = 0.18;
        let zero = LEAN.tanh();
        for s in buf {
            dry.push(*s);
            let y = self.over.run(*s, |x| ((x * push + LEAN).tanh() - zero) * gain);
            let y = row(&mut self.tilt, self.dc.both(y));
            let d = dry.get(Double::DELAY);
            *s = [mix(d[0], y[0], self.mix), mix(d[1], y[1], self.mix)];
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.push = amp(v[0] * 0.24);
        // A sound at a usual level comes out as loud as it went in.
        let r = 0.18;
        self.gain = r / ((r * self.push + 0.18).tanh() - 0.18f32.tanh()).abs().max(1e-4);
        self.dc.retune(Biquad::high_pass(12.0, 0.7));
        self.tilt[0].retune(Biquad::low_shelf(300.0, -v[1] * 0.06));
        self.tilt[1].retune(Biquad::high_shelf(3000.0, v[1] * 0.06));
        self.mix = v[2] / 100.0;
    }

    fn delay(&self) -> usize {
        Double::DELAY
    }
}

/// Sparkle: overtones made of the highs themselves, and a little lift.
#[derive(Default)]
pub struct Air {
    high: [Biquad; 2],
    keep: Biquad,
    lift: Biquad,
    over: Double,
    wait: Option<Delay>,
    amount: f32,
}

impl Fx for Air {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let wait = self.wait.get_or_insert_with(|| Delay::new(64));
        for s in buf {
            wait.push(*s);
            let h = row(&mut self.high, *s);
            let made = self.over.run(h, |x| (x * 6.0).tanh() * 0.22 + (x * 8.0).abs().min(1.0) * 0.12);
            let made = self.keep.both(made);
            let d = self.lift.both(wait.get(Double::DELAY));
            *s = [d[0] + made[0] * self.amount, d[1] + made[1] * self.amount];
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.amount = v[0] / 100.0 * 0.7;
        self.high.iter_mut().for_each(|h| h.retune(Biquad::high_pass(v[1] * 0.55, 0.707)));
        self.keep.retune(Biquad::high_pass(v[1], 0.707));
        self.lift.retune(Biquad::high_shelf(v[1], v[0] * 0.06));
    }

    fn delay(&self) -> usize {
        Double::DELAY
    }
}

/// One band that moves only while it is too loud (or loud enough, to lift it).
#[derive(Default)]
struct Moving {
    hear: Biquad,
    bell: Biquad,
    level: Follow,
    v: [f32; 3],
    now: f32,
}

impl Fx for Moving {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let [hz, from, most] = self.v;
        for c in buf.chunks_mut(32) {
            for s in c.iter() {
                self.level.to(loud(self.hear.both(*s)));
            }
            let over = ((db(self.level.v) - from) * 0.75).clamp(0.0, most.abs());
            self.now += (over * most.signum() - self.now) * 0.25;
            self.bell.retune(Biquad::peak(hz, 1.4, self.now));
            self.bell.run(c);
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.v = [v[0], v[1], v[2]];
        self.level.times(3.0, 120.0);
        self.hear.retune(Biquad::band_pass(v[0], 1.4));
    }
}

/// The curve that makes a sound with one tone sound like another, in decibels per bin.
pub fn tone_curve(from: &[f32], to: &[f32], smooth: f32) -> Vec<f32> {
    let n = from.len().min(to.len());
    let level = |t: &[f32]| t.iter().take(n).skip(n / 128).take(n / 3).sum::<f32>().max(1e-20);
    let (la, lb) = (level(from), level(to));
    let wide = 0.08 + 0.7 * smooth;
    (0..n)
        .map(|k| {
            // Averaged over a part of an octave on both sides.
            let (a, b) = ((k as f32 * (-wide * 0.7).exp()) as usize, ((k as f32 * (wide * 0.7).exp()) as usize + 1).min(n));
            let avg = |t: &[f32]| t[a..b].iter().sum::<f32>() / (b - a) as f32;
            (10.0 * ((avg(to) / lb + 1e-9) / (avg(from) / la + 1e-9)).log10()).clamp(-15.0, 15.0)
        })
        .collect()
}

/// A curve over the whole spectrum.
pub struct Curve {
    stft: Stft,
    pub gain: Vec<f32>,
}

impl Curve {
    pub fn new(gain: Vec<f32>) -> Curve {
        Curve { stft: Stft::new(2048, 4), gain }
    }
}

impl Fx for Curve {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let g = &self.gain;
        self.stft.run(buf, |x| {
            for x in x {
                x.iter_mut().zip(g).for_each(|(c, g)| *c *= g);
            }
        });
    }

    fn delay(&self) -> usize {
        self.stft.n
    }
}

struct MatchTone {
    curve: Curve,
    from: Vec<f32>,
    to: Vec<f32>,
}

impl MatchTone {
    fn new(from: &[f32], to: &[f32]) -> MatchTone {
        MatchTone { curve: Curve::new(Vec::new()), from: from.to_vec(), to: to.to_vec() }
    }
}

impl Fx for MatchTone {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        self.curve.run(pos, buf);
    }

    fn set(&mut self, v: &[f32]) {
        self.curve.gain = tone_curve(&self.from, &self.to, v[1] / 100.0).iter().map(|d| amp(d * v[0] / 100.0)).collect();
    }

    fn delay(&self) -> usize {
        self.curve.delay()
    }
}

// ---------------------------------------------------------------------------------
// Level

/// How far a compressor turns down a level, in decibels (0 or less).
pub fn squeeze(level: f32, threshold: f32, ratio: f32, knee: f32) -> f32 {
    let over = level - threshold;
    let k = 1.0 / ratio.max(1.0) - 1.0;
    if over <= -knee / 2.0 {
        0.0
    } else if over < knee / 2.0 {
        k * (over + knee / 2.0).powi(2) / (2.0 * knee)
    } else {
        k * over
    }
}

/// Feed-forward, both sides together, smooth in decibels.
#[derive(Default)]
pub struct Compressor {
    v: [f32; 6],
    up: f32,
    down: f32,
    peak: Follow,
    held: f32,
    now: f32,
}

impl Fx for Compressor {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let [threshold, ratio, _, _, knee, gain] = self.v;
        for s in buf {
            // Between the peak and the average, over a few waves.
            let l = db(self.peak.to(loud(*s)));
            let want = squeeze(l, threshold, ratio, knee);
            // Release first, then attack: no jumps when they cross (Giannoulis and others).
            self.held = want.min(want + (self.held - want) * self.down);
            self.now = self.held + (self.now - self.held) * self.up;
            let g = amp(self.now + gain);
            *s = [s[0] * g, s[1] * g];
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.v.copy_from_slice(&v[..6]);
        (self.up, self.down) = (coef(v[2]), coef(v[3]));
        self.peak.times(0.05, 12.0);
    }
}

/// Never louder than its ceiling, not even between the samples.
pub struct Limiter {
    line: Delay,
    /// The tops still ahead, falling: (when, gain).
    ahead: VecDeque<(u64, f32)>,
    soft: Vec<f32>,
    sum: f64,
    at: u64,
    env: f32,
    down: f32,
    gain: f32,
    pub ceiling: f32,
    taps: [[f32; 8]; 3],
}

impl Limiter {
    const L: usize = 192;

    pub fn new() -> Limiter {
        let mut taps = [[0.0; 8]; 3];
        for (p, t) in taps.iter_mut().enumerate() {
            for (i, t) in t.iter_mut().enumerate() {
                let x = i as f32 - 3.0 - (p + 1) as f32 / 4.0;
                *t = (PI * x).sin() / (PI * x) * (0.5 + 0.5 * (PI * x / 4.6).cos());
            }
        }
        Limiter { line: Delay::new(Self::L * 2), ahead: VecDeque::new(), soft: vec![1.0; Self::L], sum: Self::L as f64, at: 0, env: 1.0, down: 0.999, gain: 1.0, ceiling: 1.0, taps }
    }

    /// Just a ceiling in decibels.
    pub fn at(ceiling: f32) -> Limiter {
        let mut l = Limiter::new();
        l.set(&[ceiling, 0.0, 80.0]);
        l
    }
}

impl Default for Limiter {
    fn default() -> Self {
        Self::new()
    }
}

impl Fx for Limiter {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let l = Self::L;
        for s in buf {
            self.line.push([s[0] * self.gain, s[1] * self.gain]);
            // The loudest between the samples four and five ago.
            let mut top = loud(self.line.get(4));
            if top > self.ceiling * 0.6 {
                for t in &self.taps {
                    let mut a = [0.0; 2];
                    for (i, t) in t.iter().enumerate() {
                        let x = self.line.get(7 - i);
                        a[0] += x[0] * t;
                        a[1] += x[1] * t;
                    }
                    top = top.max(loud(a));
                }
            }
            let need = (self.ceiling / top.max(1e-9)).min(1.0);
            self.env = need.min(1.0 + (self.env - 1.0) * self.down);
            while self.ahead.back().is_some_and(|b| b.1 >= self.env) {
                self.ahead.pop_back();
            }
            self.ahead.push_back((self.at, self.env));
            while self.ahead.front().is_some_and(|f| f.0 + (l as u64) <= self.at) {
                self.ahead.pop_front();
            }
            let low = self.ahead.front().map_or(1.0, |f| f.1);
            let i = (self.at % l as u64) as usize;
            self.sum += low as f64 - self.soft[i] as f64;
            self.soft[i] = low;
            self.at += 1;
            let g = (self.sum / l as f64) as f32;
            let x = self.line.get(self.delay());
            *s = [(x[0] * g).clamp(-self.ceiling, self.ceiling), (x[1] * g).clamp(-self.ceiling, self.ceiling)];
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.ceiling = amp(v[0]);
        self.gain = amp(v[1]);
        self.down = coef(v[2]);
    }

    fn delay(&self) -> usize {
        Self::L - 1 + 4
    }
}

/// Silences (gate) or turns down (expander) what is under a level.
struct Gate {
    soft: bool,
    level: Follow,
    line: Delay,
    held: usize,
    open: bool,
    now: f32,
    threshold: f32,
    /// Hold in samples (gate), or the ratio (expander).
    how: f32,
    down: f32,
}

impl Gate {
    const AHEAD: usize = 144;

    fn new(soft: bool) -> Gate {
        Gate { soft, level: Follow::new(0.2, 15.0), line: Delay::new(512), held: 0, open: false, now: 0.0, threshold: -45.0, how: 0.0, down: 0.0 }
    }
}

impl Fx for Gate {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let up = coef(0.8);
        for s in buf {
            self.line.push(*s);
            let l = db(self.level.to(loud(*s)));
            let want = if self.soft {
                ((l - self.threshold).min(0.0) * (self.how - 1.0)).max(-90.0)
            } else {
                // Closes only a little lower than it opens, so it doesn't flutter.
                if l > self.threshold {
                    (self.open, self.held) = (true, self.how as usize);
                } else if l < self.threshold - 4.0 {
                    self.held = self.held.saturating_sub(1);
                    self.open &= self.held > 0;
                }
                if self.open { 0.0 } else { -90.0 }
            };
            self.now = want + (self.now - want) * if want > self.now { up } else { self.down };
            let g = if self.now < -89.0 { 0.0 } else { amp(self.now) };
            let x = self.line.get(Self::AHEAD);
            *s = [x[0] * g, x[1] * g];
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.threshold = v[0];
        self.how = if self.soft { v[1] } else { (v[1] * SR / 1000.0).max(1.0) };
        self.down = coef(v[2]);
    }

    fn delay(&self) -> usize {
        Self::AHEAD
    }
}

/// Lows, mids and highs, each with its own level and compressor.
pub struct Multiband {
    low: Split,
    high: Split,
    line: Biquad,
    bands: [Compressor; 3],
    room: [Vec<S>; 3],
}

impl Multiband {
    pub fn new() -> Multiband {
        Multiband { low: Split::new(220.0), high: Split::new(3200.0), line: Biquad::all_pass(3200.0, std::f32::consts::FRAC_1_SQRT_2), bands: Default::default(), room: Default::default() }
    }
}

impl Default for Multiband {
    fn default() -> Self {
        Self::new()
    }
}

impl Fx for Multiband {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        self.room.iter_mut().for_each(|r| r.clear());
        for s in buf.iter() {
            let (l, r) = self.low.run(*s);
            let (m, h) = self.high.run(r);
            // The lows get the same turn of phase the other split gives, so all add up.
            self.room[0].push(self.line.both(l));
            self.room[1].push(m);
            self.room[2].push(h);
        }
        for (c, r) in self.bands.iter_mut().zip(&mut self.room) {
            c.run(pos, r);
        }
        for (i, s) in buf.iter_mut().enumerate() {
            for ch in 0..2 {
                s[ch] = self.room[0][i][ch] + self.room[1][i][ch] + self.room[2][i][ch];
            }
        }
    }

    fn set(&mut self, v: &[f32]) {
        let k = v[3] / 100.0;
        for (i, (threshold, attack, release)) in [(-26.0, 25.0, 220.0), (-28.0, 12.0, 150.0), (-34.0, 5.0, 90.0)].into_iter().enumerate() {
            let ratio = 1.0 + 3.0 * k;
            // Turned up by what a usual level loses.
            let makeup = -squeeze(threshold + 9.0, threshold, ratio, 10.0);
            self.bands[i].set(&[threshold, ratio, attack, release, 10.0, makeup + v[i]]);
        }
    }
}

/// Harder or softer beginnings, longer or shorter ends.
struct Punch {
    start: [Follow; 2],
    end: [Follow; 2],
    now: f32,
    v: [f32; 2],
}

impl Punch {
    fn new() -> Punch {
        Punch { start: [Follow::new(0.6, 80.0), Follow::new(25.0, 80.0)], end: [Follow::new(0.6, 60.0), Follow::new(0.6, 700.0)], now: 0.0, v: [0.0; 2] }
    }
}

impl Fx for Punch {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let k = coef(0.7);
        for s in buf {
            let x = loud(*s) + 1e-5;
            let (a, b) = (self.start[0].to(x), self.start[1].to(x));
            let (c, d) = (self.end[0].to(x), self.end[1].to(x));
            let begin = db(a / b).clamp(0.0, 12.0) / 12.0;
            let ring = db(d / c).clamp(0.0, 18.0) / 18.0;
            let want = begin * self.v[0] * 15.0 + ring * self.v[1] * 18.0;
            self.now = want + (self.now - want) * k;
            let g = amp(self.now);
            *s = [s[0] * g, s[1] * g];
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.v = [v[0] / 100.0, v[1] / 100.0];
    }
}

// ---------------------------------------------------------------------------------
// Space

/// A room: sixteen echoes that feed each other (a feedback delay network, Jot), smeared
/// first by all-pass filters, each dying away faster in the highs.
pub struct Reverb {
    lines: Vec<Vec<f32>>,
    at: [usize; 16],
    len: [f32; 16],
    left: [f32; 16],
    dull: [f32; 16],
    low: [f32; 16],
    smear: [[(Vec<f32>, usize); 4]; 2],
    first: Delay,
    cut: Biquad,
    size: f32,
    pre: usize,
    length: f32,
    damp: f32,
    width: f32,
    mix: f32,
}

const LINES: [f32; 16] = [1153.0, 1321.0, 1481.0, 1597.0, 1777.0, 1913.0, 2089.0, 2251.0, 2411.0, 2593.0, 2749.0, 2909.0, 3109.0, 3301.0, 3469.0, 3631.0];

impl Reverb {
    pub fn new() -> Reverb {
        let smear = |k: usize| [113, 162, 241, 399].map(|n| (vec![0.0; n + k * 23], 0));
        Reverb { lines: vec![vec![0.0; 16384]; 16], at: [0; 16], len: LINES, left: [0.0; 16], dull: [0.0; 16], low: [0.0; 16], smear: [smear(0), smear(1)], first: Delay::new(9700 + 4096), cut: Biquad::high_pass(120.0, 0.6), size: -1.0, pre: 0, length: -1.0, damp: -1.0, width: 1.0, mix: 0.2 }
    }

    /// Size, length, delay, damping, width and mix, as in the effect.
    pub fn with(v: [f32; 6]) -> Reverb {
        let mut r = Reverb::new();
        r.set(&v);
        r
    }
}

impl Default for Reverb {
    fn default() -> Self {
        Self::new()
    }
}

impl Fx for Reverb {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        const EARLY: [(f32, f32, f32); 7] = [(0.11, 0.62, 0.2), (0.17, 0.25, 0.55), (0.24, 0.4, 0.38), (0.31, 0.18, 0.42), (0.43, 0.34, 0.16), (0.59, 0.14, 0.28), (0.78, 0.2, 0.13)];
        let reach = 700.0 + self.size * 3300.0;
        for (n, s) in buf.iter_mut().enumerate() {
            self.first.push(self.cut.both(*s));
            let x = self.first.get(self.pre);
            let mut early = [0.0; 2];
            for (t, l, r) in EARLY {
                let e = self.first.get(self.pre + (t * reach) as usize);
                early[0] += e[0] * l + e[1] * r * 0.4;
                early[1] += e[1] * l + e[0] * r * 0.4;
            }
            let mut inn = [x[0] + early[0] * 0.3, x[1] + early[1] * 0.3];
            for ch in 0..2 {
                for (line, at) in &mut self.smear[ch] {
                    let z = line[*at];
                    let v = inn[ch] - 0.62 * z;
                    line[*at] = v;
                    inn[ch] = z + 0.62 * v;
                    *at = (*at + 1) % line.len();
                }
            }
            let mut o = [0.0f32; 16];
            for i in 0..16 {
                // Every line is a hair longer and shorter in turn, so nothing rings.
                let sway = if i % 4 == 0 { slow(pos + n as i64, 0.31 + 0.07 * i as f32, i as f32 * 0.17) * 5.0 } else { 0.0 };
                let back = self.len[i] + sway;
                let whole = back as usize;
                let t = back - whole as f32;
                let line = &self.lines[i];
                let a = line[(self.at[i] + 16384 - whole) & 16383];
                let b = line[(self.at[i] + 16383 - whole) & 16383];
                let v = a + (b - a) * t;
                self.low[i] = v + (self.low[i] - v) * self.dull[i];
                o[i] = self.low[i] * self.left[i];
            }
            let mut out = [0.0; 2];
            for i in 0..16 {
                out[i & 1] += o[i] * if i & 2 == 0 { 1.0 } else { -1.0 };
            }
            // Hadamard: everything into everything, nothing lost.
            let mut m = o;
            let mut h = 8;
            while h > 0 {
                for i in (0..16).step_by(h * 2) {
                    for j in i..i + h {
                        (m[j], m[j + h]) = (m[j] + m[j + h], m[j] - m[j + h]);
                    }
                }
                h /= 2;
            }
            for i in 0..16 {
                self.at[i] = (self.at[i] + 1) & 16383;
                let v = m[i] * 0.25 + inn[i & 1] * 0.35;
                self.lines[i][self.at[i]] = if v.abs() < 1e-15 { 0.0 } else { v };
            }
            let wet = [early[0] * 0.35 + out[0] * 0.55, early[1] * 0.35 + out[1] * 0.55];
            let (mid, side) = ((wet[0] + wet[1]) / 2.0, (wet[0] - wet[1]) / 2.0 * self.width);
            let (dry, m) = ((1.0 - self.mix).min(0.5) * 2.0, (self.mix * 2.0).min(1.0));
            *s = [s[0] * dry + (mid + side) * m, s[1] * dry + (mid - side) * m];
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.pre = (v[2] * SR / 1000.0) as usize;
        self.width = v[4] / 100.0;
        self.mix = v[5] / 100.0;
        if (self.size, self.length, self.damp) != (v[0] / 100.0, v[1], v[3] / 100.0) {
            (self.size, self.length, self.damp) = (v[0] / 100.0, v[1], v[3] / 100.0);
            for i in 0..16 {
                self.len[i] = LINES[i] * (0.35 + 1.75 * self.size);
                self.left[i] = 10f32.powf(-3.0 * self.len[i] / (self.length * SR));
                // Highs last a part of the length: the filter in each line takes the rest.
                let high = 10f32.powf(-3.0 * self.len[i] / (self.length * (1.0 - 0.85 * self.damp).max(0.1) * SR));
                let r = (high / self.left[i]).clamp(0.05, 1.0);
                // One pole, `r` at 6 kHz.
                let c = (TAU * 6000.0 / SR).cos();
                let (a, b, d) = (1.0 - r * r, -2.0 * (1.0 - r * r * c), 1.0 - r * r);
                self.dull[i] = if a < 1e-5 { 0.0 } else { ((-b - (b * b - 4.0 * a * d).max(0.0).sqrt()) / (2.0 * a)).clamp(0.0, 0.98) };
            }
        }
    }

    fn tail(&self) -> f32 {
        self.length + 0.3
    }
}

struct Echo {
    line: Delay,
    tone: [Biquad; 2],
    clean: Biquad,
    time: f32,
    want: f32,
    again: f32,
    mix: f32,
}

impl Echo {
    fn new() -> Echo {
        Echo { line: Delay::new(97000), tone: Default::default(), clean: Biquad::high_pass(40.0, 0.7), time: 0.0, want: 0.0, again: 0.0, mix: 0.0 }
    }
}

impl Fx for Echo {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        for s in buf {
            // Slides to another time like a tape does.
            self.time += (self.want - self.time) * 0.0004;
            let e = self.line.at(self.time);
            let f = row(&mut self.tone, self.clean.both(e));
            self.line.push([(s[0] + f[0] * self.again).clamp(-4.0, 4.0), (s[1] + f[1] * self.again).clamp(-4.0, 4.0)]);
            let (dry, m) = ((1.0 - self.mix).min(0.5) * 2.0, (self.mix * 2.0).min(1.0));
            *s = [s[0] * dry + e[0] * m, s[1] * dry + e[1] * m];
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.want = (v[0] * SR / 1000.0).max(2.0) - 1.0;
        if self.time == 0.0 {
            self.time = self.want;
        }
        self.again = v[1] / 100.0;
        let t = v[2] / 100.0;
        self.tone[0].retune(if t < 0.0 { Biquad::low_pass(14000.0 * 0.07f32.powf(-t), 0.6) } else { Biquad::low_pass(14000.0, 0.6) });
        self.tone[1].retune(if t > 0.0 { Biquad::high_pass(60.0 * 20f32.powf(t), 0.6) } else { Biquad::default() });
        self.mix = v[3] / 100.0;
    }

    fn tail(&self) -> f32 {
        let turns = if self.again > 0.01 { (-60.0 / db(self.again)).clamp(1.0, 60.0) } else { 1.0 };
        (self.want / SR * (turns + 1.0)).min(30.0)
    }
}

struct Width {
    split: Split,
    width: f32,
    bass: bool,
}

impl Fx for Width {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        for s in buf {
            let (m, d) = ((s[0] + s[1]) / 2.0, (s[0] - s[1]) / 2.0);
            // The lows stay in the middle: only the sides go through the split.
            let (lo, hi) = self.split.run([m, d]);
            let d = if self.bass { hi[1] } else { lo[1] + hi[1] } * self.width;
            let m = lo[0] + hi[0];
            *s = [m + d, m - d];
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.width = v[0] / 100.0;
        self.bass = v[1] > 15.0;
        self.split.retune(v[1].max(15.0));
    }
}

/// Places a sound around a listener with headphones: the time and the shadow of the head
/// and the echoes of the outer ear (Brown and Duda's model), nearer or farther in a room.
pub struct Around3d {
    line: Delay,
    shadow: [Biquad; 2],
    front: Biquad,
    after: [Delay; 2],
    late: [f32; 2],
    late_to: [f32; 2],
    ear: [f32; 5],
    gain: f32,
    far: Biquad,
    room: Reverb,
    wet: f32,
    v: [f32; 3],
    buf: Vec<S>,
}

impl Around3d {
    pub fn new() -> Around3d {
        Around3d { line: Delay::new(256), shadow: Default::default(), front: Biquad::default(), after: [Delay::new(64), Delay::new(64)], late: [-1.0; 2], late_to: [0.0; 2], ear: [0.0; 5], gain: 1.0, far: Biquad::default(), room: Reverb::with([30.0, 0.7, 6.0, 45.0, 100.0, 100.0]), wet: 0.0, v: [f32::NAN; 3], buf: Vec::new() }
    }

    /// One pole and one zero: `high` is the gain far above the head's own frequency.
    fn head(high: f32) -> Biquad {
        // 1 at 0 Hz, `high` at the top, around c / (2 pi r) of a head 8.75 cm wide.
        let w = 2.0 * 343.0 / 0.0875;
        let k = 2.0 * SR;
        Biquad::first(w + high * k, w - high * k, w + k, w - k)
    }
}

impl Default for Around3d {
    fn default() -> Self {
        Self::new()
    }
}

impl Fx for Around3d {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        self.buf.clear();
        for s in buf.iter_mut() {
            let x = self.front.one(0, self.far.one(0, (s[0] + s[1]) / 2.0));
            self.line.push([x, x]);
            self.buf.push([x * 0.6; 2]);
            for ch in 0..2 {
                self.late[ch] += (self.late_to[ch] - self.late[ch]) * 0.002;
                let y = self.shadow[ch].one(ch, self.line.at(self.late[ch] + 2.0)[ch]);
                self.after[ch].push([y; 2]);
                let mut o = y;
                for (t, g) in self.ear.iter().zip([0.5, -1.0, 0.5, -0.25, 0.25]) {
                    o += self.after[ch].at(*t + 1.0)[0] * g * 0.4;
                }
                s[ch] = o * self.gain;
            }
        }
        if self.wet > 0.0 {
            self.room.run(pos, &mut self.buf);
            for (s, w) in buf.iter_mut().zip(&self.buf) {
                *s = [s[0] + w[0] * self.wet, s[1] + w[1] * self.wet];
            }
        }
    }

    fn set(&mut self, v: &[f32]) {
        if self.v[..] == v[..3] {
            return;
        }
        self.v.copy_from_slice(&v[..3]);
        let (a, h, d) = (v[0].to_radians(), v[1].to_radians(), v[2] / 100.0);
        // How far to the right it is, -1 to 1.
        let side = a.sin() * h.cos();
        for (ch, ear) in [-1.0f32, 1.0].into_iter().enumerate() {
            // The angle between the sound and this ear.
            let t = (side * ear).clamp(-1.0, 1.0).acos();
            let r = 0.0875 / 343.0 * SR;
            let time = if t < FRAC_PI_2 { -r * t.cos() } else { r * (t - FRAC_PI_2) };
            self.late_to[ch] = time + r;
            let high = 1.05 + 0.95 * (t / 150f32.to_radians() * PI).cos();
            self.shadow[ch].retune(Self::head(high));
        }
        if self.late[0] < 0.0 {
            self.late = self.late_to;
        }
        // The outer ear: its echoes move as the sound goes up.
        for (i, (g, b, c)) in [(1.0, 2.0, 1.0), (5.0, 4.0, 1.0), (5.0, 7.0, 1.0), (5.0, 11.0, 1.0), (5.0, 13.0, 1.0)].into_iter().enumerate() {
            let e: f32 = g * (a / 2.0).cos().abs() * (c * (90.0 - v[1]).to_radians()).sin() + b;
            self.ear[i] = e.max(0.5) * SR / 44100.0;
        }
        // Behind sounds duller.
        let back = (-a.cos() * h.cos()).max(0.0);
        self.front.retune(Biquad::high_shelf(5000.0, -7.0 * back + 2.0 * h.sin()));
        self.far.retune(Biquad::high_shelf(6000.0, -14.0 * d * d));
        self.gain = 1.0 / (1.0 + 5.0 * d * d) * 0.8;
        self.wet = d * 0.75;
    }

    fn tail(&self) -> f32 {
        if self.wet > 0.0 { 0.8 } else { 0.0 }
    }
}

/// Plays sound through the echo of a real place (partitioned fast convolution).
pub struct Room {
    /// The spectrum of each part of the echo, for both sides.
    parts: Vec<[Vec<C>; 2]>,
    /// The spectra of the last blocks of sound, newest at `at`.
    past: Vec<[Vec<C>; 2]>,
    at: usize,
    fill: usize,
    input: [Vec<f32>; 2],
    out: [Vec<f32>; 2],
    line: Delay,
    pre: usize,
    mix: f32,
    secs: f32,
}

impl Room {
    const N: usize = 1024;

    pub fn new(ir: Option<&Pcm>, length: f32) -> Room {
        let mut x: Vec<S>;
        match ir {
            Some(p) => {
                x = vec![[0.0; 2]; (p.frames as usize).min(RATE as usize * 8)];
                p.read(0, &mut x);
                // From just before its loudest moment: the clap or shot itself.
                let top = x.iter().map(|s| loud(*s)).fold(0.0, f32::max);
                let first = x.iter().position(|s| loud(*s) > top * 0.3).unwrap_or(0);
                x.drain(..first.saturating_sub(24));
            }
            None => {
                // A room of its own: a few walls, then what is left dying away.
                x = (0..33600)
                    .map(|i| {
                        let t = i as f32 / SR;
                        let g = (-t * 6.9 / 0.65).exp() * 0.16 * (i as f32 / 900.0).min(1.0);
                        [noise(i * 2) * g, noise(i * 2 + 1) * g]
                    })
                    .collect();
                for (k, (ms, g)) in [(0.0, 1.0), (7.3, 0.5), (11.9, 0.42), (17.1, 0.35), (23.7, 0.3), (31.0, 0.22)].into_iter().enumerate() {
                    let i = (ms * SR / 1000.0) as usize;
                    x[i][k & 1] += g;
                    x[i + 13 * k][1 - (k & 1)] += g * 0.8;
                }
            }
        }
        let keep = ((x.len() as f32 * length) as usize).max(64).min(x.len().max(1));
        x.truncate(keep);
        let fade = (keep / 4).min(9600);
        for i in 0..fade {
            let g = i as f32 / fade as f32;
            let s = &mut x[keep - 1 - i];
            *s = [s[0] * g, s[1] * g];
        }
        // Through it, a sound stays about as loud.
        let e = x.iter().map(|s| (s[0] * s[0] + s[1] * s[1]) / 2.0).sum::<f32>().sqrt().max(1e-6);
        let n = Self::N;
        let (fwd, _) = plan(2 * n);
        let spec = |v: &mut Vec<f32>| {
            let mut o = fwd.make_output_vec();
            let _ = fwd.process(v, &mut o);
            o
        };
        let parts: Vec<[Vec<C>; 2]> = x
            .chunks(n)
            .map(|c| {
                [0, 1].map(|ch| {
                    let mut t = vec![0.0; 2 * n];
                    c.iter().zip(&mut t).for_each(|(s, t)| *t = s[ch] / e / (2 * n) as f32);
                    spec(&mut t)
                })
            })
            .collect();
        let past = parts.iter().map(|_| [vec![C::default(); n + 1], vec![C::default(); n + 1]]).collect();
        Room { parts, past, at: 0, fill: 0, input: [vec![0.0; 2 * n], vec![0.0; 2 * n]], out: [vec![0.0; n], vec![0.0; n]], line: Delay::new(9700 + n), pre: 0, mix: 0.25, secs: keep as f32 / SR }
    }

    fn block(&mut self) {
        let n = Self::N;
        let (fwd, inv) = plan(2 * n);
        self.at = (self.at + self.past.len() - 1) % self.past.len();
        for ch in 0..2 {
            let mut t = self.input[ch].clone();
            let _ = fwd.process(&mut t, &mut self.past[self.at][ch]);
            let mut sum = vec![C::default(); n + 1];
            for (i, p) in self.parts.iter().enumerate() {
                let x = &self.past[(self.at + i) % self.past.len()][ch];
                for ((s, a), b) in sum.iter_mut().zip(x).zip(&p[ch]) {
                    *s += a * b;
                }
            }
            (sum[0].im, sum[n].im) = (0.0, 0.0);
            let _ = inv.process(&mut sum, &mut t);
            self.out[ch].copy_from_slice(&t[n..]);
            self.input[ch].copy_within(n.., 0);
        }
    }
}

impl Fx for Room {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let n = Self::N;
        for s in buf {
            self.line.push(*s);
            let x = self.line.get(self.pre);
            let wet = [self.out[0][self.fill], self.out[1][self.fill]];
            self.input[0][n + self.fill] = x[0];
            self.input[1][n + self.fill] = x[1];
            self.fill += 1;
            if self.fill == n {
                self.fill = 0;
                self.block();
            }
            let d = self.line.get(n);
            let (dry, m) = ((1.0 - self.mix).min(0.5) * 2.0, (self.mix * 2.0).min(1.0));
            *s = [d[0] * dry + wet[0] * m, d[1] * dry + wet[1] * m];
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.pre = (v[1] * SR / 1000.0) as usize;
        self.mix = v[2] / 100.0;
    }

    fn delay(&self) -> usize {
        Self::N
    }

    fn tail(&self) -> f32 {
        self.secs
    }
}

/// Puts a dry recording in the room another was made in: its echo, its tone, its air.
struct MatchRoom {
    curve: Vec<f32>,
    tone: Curve,
    room: Reverb,
    air: Stft,
    print: Vec<f32>,
    decay: (f32, f32),
    noise: f32,
    buf: Vec<S>,
}

impl MatchRoom {
    fn new(a: &Around, like: &Pcm) -> MatchRoom {
        MatchRoom { curve: tone_curve(&a.tone, &like.heard.tone, 0.8), tone: Curve::new(Vec::new()), room: Reverb::new(), air: Stft::new(2048, 4), print: like.heard.noise.clone(), decay: (a.decay, like.decay()), noise: 0.0, buf: Vec::new() }
    }
}

impl Fx for MatchRoom {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        self.tone.run(pos, buf);
        self.room.run(pos, buf);
        if self.noise > 0.0 {
            self.buf.clear();
            self.buf.extend((0..buf.len()).map(|i| {
                let k = (pos + i as i64) as u64;
                [noise(k.wrapping_mul(2)), noise(k.wrapping_mul(2).wrapping_add(1))]
            }));
            // Even noise is 0.577 loud, the same in every bin.
            let per = 0.577 * (3.0f32 / 2048.0).sqrt() / std::f32::consts::SQRT_2;
            let (p, k) = (&self.print, self.noise / per);
            self.air.run(&mut self.buf, |x| {
                for x in x {
                    x.iter_mut().zip(p).for_each(|(c, p)| *c *= p.sqrt() * k);
                }
            });
            for (s, a) in buf.iter_mut().zip(&self.buf) {
                *s = [s[0] + a[0], s[1] + a[1]];
            }
        }
    }

    fn set(&mut self, v: &[f32]) {
        let k = v[0] / 100.0;
        self.tone.gain = self.curve.iter().map(|d| amp(d * k * 0.7)).collect();
        let more = (self.decay.1 - self.decay.0 * 0.6).max(0.0);
        let size = (self.decay.1 / 2.5).sqrt().clamp(0.05, 1.0) * 100.0;
        self.room.set(&[size, self.decay.1.clamp(0.1, 8.0), 4.0 + size * 0.2, 40.0, 100.0, (k * (more * 40.0).min(45.0)).max(0.0)]);
        self.noise = v[1] / 100.0;
    }

    fn delay(&self) -> usize {
        self.tone.delay()
    }

    fn tail(&self) -> f32 {
        self.room.tail()
    }
}

// ---------------------------------------------------------------------------------
// Movement

struct Chorus {
    line: Delay,
    v: [f32; 3],
}

impl Chorus {
    fn new() -> Chorus {
        Chorus { line: Delay::new(4096), v: [0.0; 3] }
    }
}

impl Fx for Chorus {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        let [rate, depth, m] = self.v;
        for (i, s) in buf.iter_mut().enumerate() {
            self.line.push(*s);
            let mut w = [0.0; 2];
            for k in 0..3 {
                for (ch, w) in w.iter_mut().enumerate() {
                    let t = slow(pos + i as i64, rate * (1.0 + 0.13 * k as f32), k as f32 / 3.0 + ch as f32 * 0.25);
                    *w += self.line.at((11.0 + 4.5 * k as f32 + t * 4.0 * depth) * SR / 1000.0)[ch] / 1.9;
                }
            }
            *s = [mix(s[0], w[0], m), mix(s[1], w[1], m)];
        }
    }

    fn set(&mut self, v: &[f32]) {
        // Faster sways less, or it would go out of tune.
        self.v = [v[0], v[1] / 100.0 / (v[0] / 0.8).max(1.0), v[2] / 100.0 * 0.75];
    }
}

struct Flanger {
    line: Delay,
    v: [f32; 3],
}

impl Fx for Flanger {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        let [rate, depth, again] = self.v;
        for (i, s) in buf.iter_mut().enumerate() {
            let mut w = [0.0; 2];
            for (ch, w) in w.iter_mut().enumerate() {
                let t = 0.5 + 0.5 * slow(pos + i as i64, rate, ch as f32 * 0.2);
                *w = self.line.at((0.3 + t * 6.0 * depth) * SR / 1000.0)[ch];
            }
            self.line.push([s[0] + w[0] * again, s[1] + w[1] * again]);
            let k = 1.0 / (1.0 + 0.5 * again);
            *s = [(s[0] + w[0]) * 0.7 * k, (s[1] + w[1]) * 0.7 * k];
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.v = [v[0], v[1] / 100.0, v[2] / 100.0];
    }
}

struct Phaser {
    stages: [[[f32; 2]; 2]; 6],
    v: [f32; 3],
}

impl Fx for Phaser {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        let [rate, depth, m] = self.v;
        let mut k = [0.0; 2];
        for (i, s) in buf.iter_mut().enumerate() {
            if i % 16 == 0 {
                for (ch, k) in k.iter_mut().enumerate() {
                    let t = slow(pos + i as i64, rate, ch as f32 * 0.15);
                    let hz = 700.0 * 2f32.powf(t * 2.2 * depth);
                    let w = (PI * hz / SR).tan();
                    *k = (w - 1.0) / (w + 1.0);
                }
            }
            for ch in 0..2 {
                let mut x = s[ch];
                for st in &mut self.stages {
                    let y = k[ch] * x + st[ch][0] - k[ch] * st[ch][1];
                    st[ch] = [x, y];
                    x = y;
                }
                s[ch] = s[ch] * (1.0 - m * 0.5) + x * m * 0.5;
            }
        }
    }

    fn set(&mut self, v: &[f32]) {
        // At 50 % the notches are deepest: both halves are as loud.
        self.v = [v[0], v[1] / 100.0, (v[2] / 50.0).min(1.0)];
    }
}

struct Tremolo([f32; 2]);

impl Fx for Tremolo {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        for (i, s) in buf.iter_mut().enumerate() {
            let g = 1.0 - self.0[1] * (0.5 + 0.5 * slow(pos + i as i64, self.0[0], 0.25));
            *s = [s[0] * g, s[1] * g];
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.0 = [v[0], v[1] / 100.0];
    }
}

struct AutoPan([f32; 2]);

impl Fx for AutoPan {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        for (i, s) in buf.iter_mut().enumerate() {
            *s = pan(*s, slow(pos + i as i64, self.0[0], 0.0) * self.0[1]);
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.0 = [v[0], v[1] / 100.0];
    }
}

/// Moves a stereo sound left (-1) or right (1): the side it leaves folds into the other,
/// and it stays as loud.
#[inline]
pub fn pan(s: S, p: f32) -> S {
    if p == 0.0 {
        return s;
    }
    let (sin, cos) = (p.abs().min(1.0) * FRAC_PI_2).sin_cos();
    if p > 0.0 { [s[0] * cos, s[1] + s[0] * sin * 0.5 - s[1] * 0.2 * sin * cos] } else { [s[0] + s[1] * sin * 0.5 - s[0] * 0.2 * sin * cos, s[1] * cos] }
}

struct Vibrato {
    line: Delay,
    v: [f32; 2],
}

impl Fx for Vibrato {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        // All the way is a semitone up and down.
        let deep = (ratio(1.0) - 1.0) * self.v[1] / (TAU * self.v[0]) * SR;
        let mid = Self::MID as f32;
        for (i, s) in buf.iter_mut().enumerate() {
            self.line.push(*s);
            *s = self.line.at(mid + slow(pos + i as i64, self.v[0], 0.0) * deep.min(mid - 2.0));
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.v = [v[0], v[1] / 100.0];
    }

    fn delay(&self) -> usize {
        Self::MID
    }
}

impl Vibrato {
    const MID: usize = 1000;
}

struct Ring([f32; 2]);

impl Fx for Ring {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        for (i, s) in buf.iter_mut().enumerate() {
            let w = slow(pos + i as i64, self.0[0], 0.0) * 1.3;
            *s = [mix(s[0], s[0] * w, self.0[1]), mix(s[1], s[1] * w, self.0[1])];
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.0 = [v[0], v[1] / 100.0];
    }
}

// ---------------------------------------------------------------------------------
// Voice

/// Pitch, body and machine.
pub struct Changer {
    shift: Shifter,
    by: (f32, f32),
    robot: Robot,
    amount: f32,
    line: Delay,
    buf: Vec<S>,
}

impl Changer {
    pub fn new() -> Changer {
        Changer { shift: Shifter::new(), by: (1.0, 1.0), robot: Robot(Stft::new(2048, 4)), amount: 0.0, line: Delay::new(4096), buf: Vec::new() }
    }

    pub fn with(pitch: f32, body: f32, robot: f32) -> Changer {
        let mut c = Changer::new();
        c.set(&[pitch, body, robot]);
        c
    }
}

impl Default for Changer {
    fn default() -> Self {
        Self::new()
    }
}

/// A voice held on one note: every piece starts its waves together.
struct Robot(Stft);

impl Fx for Changer {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let by = self.by;
        self.shift.run(buf, || by);
        self.buf.clear();
        self.buf.extend_from_slice(buf);
        if self.amount > 0.0 {
            self.robot.0.run(&mut self.buf, |x| {
                for x in x {
                    for (k, c) in x.iter_mut().enumerate() {
                        // The pulse in the middle of the piece.
                        let m = c.norm() * 0.75;
                        *c = C::new(if k % 2 == 0 { m } else { -m }, 0.0);
                    }
                }
            });
        }
        for (s, r) in buf.iter_mut().zip(&self.buf) {
            self.line.push(*s);
            let d = self.line.get(2048);
            *s = if self.amount > 0.0 { [mix(d[0], r[0], self.amount), mix(d[1], r[1], self.amount)] } else { d };
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.by = (ratio(v[0]), ratio(v[1]));
        self.amount = v[2] / 100.0;
    }

    fn delay(&self) -> usize {
        Shifter::LATE + 2048
    }
}

/// More people saying the same, a little apart in time, pitch and place.
struct Doubler {
    line: Delay,
    v: [f32; 3],
}

impl Fx for Doubler {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        let [voices, spread, m] = self.v;
        let n = voices.round().max(1.0) as usize;
        let g = 1.0 / (n as f32).sqrt();
        for (i, s) in buf.iter_mut().enumerate() {
            self.line.push(*s);
            let mut w = [0.0; 2];
            for k in 0..n {
                let own = |j: u64| noise(k as u64 * 7 + j + 31);
                // Slow, uneven sway: about ten cents of pitch.
                let p = pos + i as i64;
                let sway = slow(p, 0.37 + 0.21 * own(1).abs(), own(2)) * 0.7 + slow(p, 0.83 + 0.3 * own(3).abs(), own(4)) * 0.3;
                let ms = 14.0 + 9.0 * k as f32 + 5.0 * own(5) + sway * 1.6;
                let x = self.line.at(ms * SR / 1000.0);
                let at = if n == 1 { 0.6 } else { k as f32 / (n - 1) as f32 * 2.0 - 1.0 } * spread;
                let x = pan(x, at);
                w[0] += x[0] * g;
                w[1] += x[1] * g;
            }
            *s = [s[0] * (1.0 - m * 0.3) + w[0] * m, s[1] * (1.0 - m * 0.3) + w[1] * m];
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.v = [v[0], v[1] / 100.0, v[2] / 100.0];
    }
}

/// Two more voices singing other notes: always as far apart, or staying in the key.
struct Harmony {
    ear: Ear,
    note: f32,
    shift: [Shifter; 2],
    line: Delay,
    key: usize,
    scale: usize,
    v: [f32; 3],
    buf: [Vec<S>; 2],
}

impl Harmony {
    fn new(key: usize, scale: usize) -> Harmony {
        Harmony { ear: Ear::default(), note: 0.0, shift: [Shifter::new(), Shifter::new()], line: Delay::new(4096), key, scale, v: [0.0; 3], buf: Default::default() }
    }
}

impl Fx for Harmony {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let (key, scale) = (self.key, self.scale);
        for c in buf.chunks_mut(256) {
            for s in c.iter() {
                if self.ear.hear((s[0] + s[1]) / 2.0) && self.ear.sure > SURE {
                    self.note = midi(self.ear.hz);
                }
            }
            for (k, sh) in self.shift.iter_mut().enumerate() {
                let mut st = self.v[k];
                if scale > 0 && self.note > 0.0 && st != 0.0 {
                    let is = nearest_note(self.note, key, scale);
                    st = nearest_note(is + st, key, scale) - is;
                }
                self.buf[k].clear();
                self.buf[k].extend_from_slice(c);
                sh.run(&mut self.buf[k], || (ratio(st), 1.0));
            }
            let m = self.v[2];
            let on = [self.v[0] != 0.0, self.v[1] != 0.0];
            for (i, s) in c.iter_mut().enumerate() {
                self.line.push(*s);
                let d = self.line.get(Shifter::LATE);
                let (a, b) = (self.buf[0][i], self.buf[1][i]);
                let (ga, gb) = (if on[0] { m } else { 0.0 }, if on[1] { m } else { 0.0 });
                // One a little to the left, one to the right.
                *s = [d[0] + a[0] * ga + b[0] * gb * 0.6, d[1] + a[1] * ga * 0.6 + b[1] * gb];
            }
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.v = [v[0], v[1], v[2] / 100.0];
    }

    fn delay(&self) -> usize {
        Shifter::LATE
    }
}

/// A machine that talks: the voice opens and closes the bands of a buzz.
struct Vocoder {
    bands: Vec<([Biquad; 2], [Biquad; 2], Follow)>,
    hiss: Biquad,
    high: Follow,
    v: [f32; 2],
}

impl Vocoder {
    fn new(n: usize) -> Vocoder {
        let n = n.clamp(4, 40);
        let (lo, hi) = (110f32, 8000f32);
        let step = (hi / lo).powf(1.0 / (n - 1) as f32);
        let q = (1.0 / (step.sqrt() - 1.0 / step.sqrt())).clamp(0.8, 14.0);
        let bands = (0..n)
            .map(|i| {
                let f = Biquad::band_pass(lo * step.powi(i as i32), q);
                ([f; 2], [f; 2], Follow::new(4.0, 18.0))
            })
            .collect();
        Vocoder { bands, hiss: Biquad::high_pass(5000.0, 0.7), high: Follow::new(1.0, 15.0), v: [110.0, 1.0] }
    }
}

impl Fx for Vocoder {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        let [hz, m] = self.v;
        let step = hz as f64 / RATE as f64;
        let deep = 10.0;
        for (i, s) in buf.iter_mut().enumerate() {
            let p = pos + i as i64;
            // Two saws a hair apart, smoothed where they jump.
            let saw = |step: f64| {
                let t = (p as f64 * step).rem_euclid(1.0);
                let mut y = 2.0 * t - 1.0;
                if t < step {
                    let u = t / step;
                    y -= 2.0 * u - u * u - 1.0;
                } else if t > 1.0 - step {
                    let u = (t - 1.0) / step;
                    y -= u * u + 2.0 * u + 1.0;
                }
                y as f32
            };
            let x = (s[0] + s[1]) / 2.0;
            let high = self.high.to(self.hiss.one(0, x).abs());
            let car = [saw(step) + 0.1 * noise(p as u64), saw(step * 1.004) + 0.1 * noise(p as u64 ^ 0x5555)];
            let mut o = [0.0; 2];
            for (hear, make, f) in &mut self.bands {
                let e = row(hear, [x, 0.0])[0];
                let e = f.to(e.abs());
                let c = row(make, car);
                o[0] += c[0] * e * deep;
                o[1] += c[1] * e * deep;
            }
            // S and T have no pitch: let them through as noise.
            let h = self.hiss.one(1, noise(p as u64 ^ 0xabcd)) * high * 1.2;
            *s = [mix(s[0], o[0] + h, m), mix(s[1], o[1] + h, m)];
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.v = [v[1], v[2] / 100.0];
    }
}

/// Pulls a voice to the nearest note of the key while it sings.
pub struct Tune {
    ear: Ear,
    shift: Shifter,
    key: usize,
    scale: usize,
    /// Semitones it moves now, and where to.
    now: f32,
    want: f32,
    amount: f32,
    speed: f32,
}

impl Tune {
    pub fn new(key: usize, scale: usize) -> Tune {
        Tune { ear: Ear::default(), shift: Shifter::new(), key, scale, now: 0.0, want: 0.0, amount: 1.0, speed: 0.0 }
    }
}

impl Fx for Tune {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        for c in buf.chunks_mut(120) {
            for s in c.iter() {
                if self.ear.hear((s[0] + s[1]) / 2.0) {
                    self.want = if self.ear.sure > SURE {
                        let p = midi(self.ear.hz);
                        (nearest_note(p, self.key, self.scale) - p) * self.amount
                    } else {
                        0.0
                    };
                    self.now = self.want + (self.now - self.want) * coef(self.speed.max(5.0)).powi(480);
                }
            }
            let by = ratio(self.now);
            self.shift.run(c, || (by, 1.0));
        }
    }

    fn set(&mut self, v: &[f32]) {
        (self.amount, self.speed) = (v[0] / 100.0, v[1]);
    }

    fn delay(&self) -> usize {
        Shifter::LATE
    }
}

/// A call, or an old radio.
pub struct Phone {
    cut: [Biquad; 4],
    mid: Biquad,
    over: Double,
    hiss: Biquad,
    v: [f32; 2],
}

impl Phone {
    pub fn new() -> Phone {
        Phone { cut: Default::default(), mid: Biquad::default(), over: Double::new(), hiss: Biquad::band_pass(1700.0, 0.6), v: [0.0; 2] }
    }
}

impl Default for Phone {
    fn default() -> Self {
        Self::new()
    }
}

impl Fx for Phone {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        let [k, air] = self.v;
        let push = 1.0 + 5.0 * k;
        for (i, s) in buf.iter_mut().enumerate() {
            let m = (s[0] + s[1]) / 2.0;
            let mut x = [mix(s[0], m, k), mix(s[1], m, k)];
            for c in &mut self.cut[..2] {
                x = c.both(x);
            }
            x = self.over.run(self.mid.both(x), |x| (x * push).tanh() / push.powf(0.6));
            for c in &mut self.cut[2..] {
                x = c.both(x);
            }
            if air > 0.0 {
                let p = (pos + i as i64) as u64;
                let n = self.hiss.one(0, noise(p)) * 0.05;
                // A crackle now and then: one sample in some thousands.
                let r = noise(p ^ 0x7777_1234);
                let pop = if r.abs() > 0.99985 { r.signum() * 0.3 * noise(p ^ 99).abs() } else { 0.0 };
                let n = (n + self.hiss.one(1, pop)) * air;
                x = [x[0] + n, x[1] + n];
            }
            *s = x;
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.v = [v[0] / 100.0, v[1] / 100.0];
        let k = self.v[0];
        let (lo, hi) = (40.0 * 9.0f32.powf(k), 16000.0 * 0.19f32.powf(k));
        self.cut[0].retune(Biquad::high_pass(lo, 0.54));
        self.cut[1].retune(Biquad::high_pass(lo, 1.31));
        self.cut[2].retune(Biquad::low_pass(hi, 0.54));
        self.cut[3].retune(Biquad::low_pass(hi, 1.31));
        self.mid.retune(Biquad::peak(1800.0, 0.9, 5.0 * k));
    }

    fn delay(&self) -> usize {
        Double::DELAY
    }
}

/// Few bits, few samples.
struct Lofi {
    held: S,
    since: f32,
    v: [f32; 3],
}

impl Fx for Lofi {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let [bits, rate, m] = self.v;
        let steps = 2f32.powf(bits - 1.0);
        for s in buf {
            self.since += rate / SR;
            if self.since >= 1.0 {
                self.since -= self.since.floor();
                self.held = s.map(|x| (x * steps).round() / steps);
            }
            *s = [mix(s[0], self.held[0], m), mix(s[1], self.held[1], m)];
        }
    }

    fn set(&mut self, v: &[f32]) {
        self.v = [v[0], v[1], v[2] / 100.0];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::tests::{at_hz, rms, tone};
    use crate::pitch::tests::voice;
    use halos_core::sound_fx::{effect_named, presets};

    fn named(name: &str, v: &[f32]) -> Box<dyn Fx> {
        make(effect_named(name).unwrap(), v, Around::default())
    }

    fn run(f: &mut dyn Fx, x: &[S]) -> Vec<S> {
        let mut y = x.to_vec();
        let mut at = 0;
        for c in y.chunks_mut(512) {
            f.run(at, c);
            at += c.len() as i64;
        }
        y
    }

    fn kept() -> Arc<Pcm> {
        // Talking in a room, over a hiss.
        let mut x = voice(48000 * 4, |t| if t % 1.0 < 0.6 { 130.0 } else { 0.0 });
        let mut r = Reverb::with([40.0, 1.2, 5.0, 30.0, 100.0, 40.0]);
        r.run(0, &mut x);
        x.iter_mut().enumerate().for_each(|(i, s)| *s = [s[0] + 0.003 * noise(i as u64), s[1] + 0.003 * noise(i as u64 ^ 77)]);
        crate::pcm::keep(&x)
    }

    fn around(p: &Arc<Pcm>) -> Around {
        Around { print: p.heard.noise.clone(), hum: p.heard.hum, decay: p.decay(), tone: p.heard.tone.clone(), like: Some(p.clone()), others: Some(Box::new(|_, b: &mut [S]| b.fill([0.0; 2]))), ..Default::default() }
    }

    /// Every effect, at every ready-made setting: it sounds, stays sane, and gives the
    /// same however the sound is cut into pieces.
    #[test]
    fn every_effect_runs_and_never_depends_on_the_pieces() {
        let like = kept();
        let whole: Vec<S> = voice(100000, |t| 120.0 + 40.0 * t).iter().enumerate().map(|(i, s)| [s[0], s[1] * 0.8 + 0.001 * noise(i as u64)]).collect();
        let level = rms(&whole);
        std::thread::scope(|sc| {
            for kind in 0..45 {
                let (whole, like) = (&whole, &like);
                sc.spawn(move || {
                    let name = EFFECTS[kind].name;
                    let x = &whole[..if name == "Fill Gaps" { 100000 } else { 30000 }];
                    let mut all: Vec<Vec<f32>> = presets(kind).into_iter().map(|p| p.1).collect();
                    all.push(EFFECTS[kind].controls.iter().map(|c| c.1).collect());
                    all.push(EFFECTS[kind].controls.iter().map(|c| c.2).collect());
                    for (i, v) in all.iter().enumerate() {
                        let a = run(&mut *make(kind, v, around(like)), x);
                        assert!(a.iter().flatten().all(|v| v.is_finite() && v.abs() < 30.0), "{name} {v:?}");
                        if i > 0 {
                            continue;
                        }
                        assert!(rms(&a) > level * 0.05, "{name} is silent: {} of {level}", rms(&a));
                        let mut f = make(kind, v, around(like));
                        let mut b = x.to_vec();
                        let (mut at, mut n) = (0, 1);
                        while at < b.len() {
                            let to = (at + n).min(b.len());
                            f.run(at as i64, &mut b[at..to]);
                            at = to;
                            n = n * 7 % 1777 + 32;
                        }
                        let off = a.iter().zip(&b).map(|(a, b)| (a[0] - b[0]).abs().max((a[1] - b[1]).abs())).fold(0.0, f32::max);
                        // These look at their level every few samples.
                        let fine = if matches!(name, "Moving Equalizer" | "Phaser" | "Harmony" | "Pitch Correct") { 0.2 } else { 1e-4 };
                        assert!(off < fine, "{name} changes with the pieces: {off}");
                    }
                });
            }
        });
    }

    /// Turned down to nothing, an effect lets the sound through, late by what it says.
    #[test]
    fn nothing_asked_is_nothing_changed() {
        let x = voice(48000, |t| 120.0 + 40.0 * t);
        for (name, v) in [
            ("Equalizer", &[80.0, 0.0, 250.0, 0.0, 1000.0, 0.0, 3500.0, 0.0, 10000.0, 0.0][..]),
            ("Compressor", &[0.0, 1.0, 10.0, 100.0, 0.0, 0.0]),
            ("Limiter", &[0.0, 0.0, 80.0]),
            ("Gate", &[-80.0, 500.0, 1000.0]),
            ("Filter", &[20.0, 20000.0, 0.0]),
            ("Warmth", &[50.0, 0.0, 0.0]),
            ("Graphic Equalizer", &[0.0; 7]),
            ("Moving Equalizer", &[3000.0, 0.0, -6.0]),
            ("Expander", &[-80.0, 1.0, 100.0]),
            ("Punch", &[0.0, 0.0]),
            ("Air", &[0.0, 8000.0]),
            ("Match Tone", &[0.0, 40.0]),
            ("Reverb", &[45.0, 1.8, 20.0, 40.0, 100.0, 0.0]),
            ("Echo", &[350.0, 35.0, 0.0, 0.0]),
            ("Stereo Width", &[100.0, 120.0]),
            ("Real Room", &[100.0, 0.0, 0.0]),
            ("Chorus", &[1.2, 40.0, 0.0]),
            ("Phaser", &[0.6, 50.0, 0.0]),
            ("Tremolo", &[5.0, 0.0]),
            ("Auto Pan", &[0.5, 0.0]),
            ("Vibrato", &[5.0, 0.0]),
            ("Ring", &[440.0, 0.0]),
            ("Voice Changer", &[0.0, 0.0, 0.0]),
            ("Doubler", &[2.0, 60.0, 0.0]),
            ("Harmony", &[4.0, 7.0, 0.0]),
            ("Vocoder", &[16.0, 110.0, 0.0]),
            ("Lo-fi", &[10.0, 16000.0, 0.0]),
            ("Pitch Correct", &[0.0, 40.0]),
            ("Reduce Noise", &[0.0, 50.0]),
            ("Remove Hum", &[50.0, 0.0]),
            ("Remove Echo", &[0.0, 40.0]),
            ("Remove Clicks", &[0.0, 3.0]),
            ("Soften S", &[0.0, 6500.0]),
            ("Remove Breaths", &[50.0, 0.0]),
            ("Fix Distortion", &[-1.0, 0.0]),
            ("Remove Bleed", &[0.0]),
            ("Fill Gaps", &[60.0]),
        ] {
            let mut f = named(name, v);
            let late = f.delay();
            let y = run(&mut *f, &x);
            // Splits and shelves turn the phase; the loudness of each tone must stay.
            let same = |hz: f32| db(at_hz(&y[late + 9000..48000], hz) / at_hz(&x[9000..48000 - late], hz).max(1e-9));
            let turned = matches!(name, "Stereo Width" | "Soften S");
            if turned {
                assert!((rms(&y[late + 9000..]) / rms(&x[9000..48000 - late]) - 1.0).abs() < 0.02, "{name}: {}", same(150.0));
                continue;
            }
            let off = (9000 + late..48000).map(|i| (y[i][0] - x[i - late][0]).abs()).fold(0.0, f32::max);
            assert!(off < 0.012, "{name}: {off} off, {late} late");
        }
    }

    #[test]
    fn a_compressor_follows_its_ratio_and_a_limiter_its_ceiling() {
        let level = |f: &mut dyn Fx, a: f32| {
            let y = run(f, &tone(1000.0, a, 48000));
            db(y[30000..].iter().map(|s| s[0].abs()).fold(0.0, f32::max))
        };
        for (inn, out) in [(-30.0, -30.0), (-8.0, -16.0), (0.0, -13.33)] {
            let is = level(&mut *named("Compressor", &[-20.0, 3.0, 10.0, 150.0, 0.0, 0.0]), amp(inn));
            assert!((is - out).abs() < 0.6, "{inn} came out at {is}, not {out}");
        }
        // Peaks between the samples count: this tone's samples miss its tops by 3 dB.
        let mut l = Limiter::at(-1.0);
        let x: Vec<S> = (0..48000).map(|i| [((i as f32 / 4.0 + 0.125) * TAU).sin() * if i % 24000 < 3000 { 1.8 } else { 0.4 }; 2]).collect();
        let y = run(&mut l, &x);
        let mut m = ebur128::EbuR128::new(2, RATE, ebur128::Mode::TRUE_PEAK).unwrap();
        m.add_frames_f32(y.as_flattened()).unwrap();
        let top = db(m.true_peak(0).unwrap() as f32);
        assert!(top < -0.8 && top > -2.0, "{top}");
        assert!((db(rms(&y[19000..23000])) - db(rms(&x[19000..23000]))).abs() < 0.3, "quiet parts stay");
    }

    #[test]
    fn a_gate_closes_and_an_expander_turns_down() {
        let mut x = tone(500.0, 0.3, 96000);
        x[30000..].iter_mut().for_each(|s| *s = [s[0] * 0.01; 2]);
        let y = run(&mut *named("Gate", &[-40.0, 60.0, 100.0]), &x);
        assert!(rms(&y[80000..]) < 1e-5 && (rms(&y[5000..29000]) / rms(&x[5000..29000]) - 1.0).abs() < 0.01);
        let y = run(&mut *named("Expander", &[-40.0, 2.0, 100.0]), &x);
        // 10.5 dB under: another 10.5 lower.
        let less = db(rms(&y[80000..]) / rms(&x[80000..]));
        assert!((less + 10.5).abs() < 1.5, "{less}");
    }

    #[test]
    fn rooms_ring_as_long_as_asked() {
        for (size, secs) in [(20.0, 0.6), (45.0, 1.8), (100.0, 5.0)] {
            let mut x = vec![[0.0; 2]; (48000.0 * secs * 1.2) as usize];
            x[0] = [1.0, 1.0];
            let y = run(&mut Reverb::with([size, secs, 0.0, 0.0, 100.0, 100.0]), &x);
            // Fitted between -5 and -35 dB of what is still to come (Schroeder).
            let mut left = 0.0f64;
            let mut e: Vec<f64> = y
                .iter()
                .rev()
                .map(|s| {
                    left += (s[0] * s[0] + s[1] * s[1]) as f64;
                    left
                })
                .collect();
            e.reverse();
            let when = |d: f64| e.iter().position(|v| 10.0 * (v / e[0]).log10() < d).unwrap() as f32 / SR;
            let t60 = (when(-35.0) - when(-5.0)) * 2.0;
            assert!((t60 / secs - 1.0).abs() < 0.15, "{t60} s for {secs}");
            // Different on both sides, and just as loud.
            let (l, r): (Vec<S>, Vec<S>) = y.iter().map(|s| ([s[0]; 2], [s[1]; 2])).unzip();
            assert!(db(rms(&l) / rms(&r)).abs() < 1.5);
        }
    }

    #[test]
    fn a_real_room_is_its_echo() {
        let mut ir = vec![[0.0; 2]; 30000];
        ir[100] = [1.0, 1.0];
        ir[100 + 9000] = [0.5, 0.0];
        let p = crate::pcm::keep(&ir);
        let mut f = make(17, &[100.0, 0.0, 100.0], Around { like: Some(p), ..Default::default() });
        let mut x = vec![[0.0; 2]; 20000];
        x[1000] = [1.0, 1.0];
        let late = f.delay();
        let y = run(&mut *f, &x);
        let first = y[1000 + late..1100 + late].iter().map(|s| s[0]).fold(0.0, f32::max);
        let second = y[1000 + late + 9024].map(|v| v / first);
        assert!((second[0] - 0.5).abs() < 0.01 && second[1].abs() < 0.01, "{second:?}");
    }

    #[test]
    fn sound_from_the_right_reaches_the_right_ear_first_and_louder() {
        let x = voice(48000, |_| 150.0);
        let y = run(&mut *named("3D Position", &[90.0, 0.0, 0.0]), &x);
        let (l, r): (Vec<S>, Vec<S>) = y[8000..].iter().map(|s| ([s[0]; 2], [s[1]; 2])).unzip();
        assert!(db(rms(&r) / rms(&l)) > 3.0, "{}", db(rms(&r) / rms(&l)));
        // The far ear hears it about 0.65 ms later.
        let like = |d: usize| (0..20000).map(|i| l[i + d][0] * r[i][0]).sum::<f32>();
        let late = (0..80).max_by(|a, b| like(*a).total_cmp(&like(*b))).unwrap();
        assert!((18..=42).contains(&late), "{late} samples");
        let far = run(&mut *named("3D Position", &[90.0, 0.0, 100.0]), &x);
        assert!(rms(&far) < rms(&y) * 0.6);
    }

    #[test]
    fn tones_are_matched() {
        let x = kept();
        let mut dull: Vec<S> = vec![[0.0; 2]; x.frames as usize];
        x.read(0, &mut dull);
        [Biquad::high_shelf(2000.0, -10.0), Biquad::peak(400.0, 0.8, 6.0)].iter_mut().for_each(|f| f.run(&mut dull));
        let p = crate::pcm::keep(&dull);
        let mut f = make(12, &[100.0, 0.0], Around { tone: p.heard.tone.clone(), like: Some(x.clone()), ..Default::default() });
        let y = run(&mut *f, &dull);
        let got = crate::pcm::keep(&y[2048..]);
        let far = |a: &Pcm| tone_curve(&a.heard.tone, &x.heard.tone, 0.3)[10..200].iter().map(|d| d.abs()).sum::<f32>() / 190.0;
        assert!(far(&got) < far(&p) * 0.35, "{} from {}", far(&got), far(&p));
    }

    #[test]
    fn singing_is_pulled_to_the_key() {
        let x = voice(96000, |t| crate::pitch::hz_of(60.4 + 0.1 * (t * 3.0).sin() as f32) as f64);
        let mut f = make(30, &[100.0, 0.0], Around { key: 0, scale: 1, ..Default::default() });
        let y = run(&mut *f, &x);
        let c = crate::pitch::curve(|at, b| b.iter_mut().enumerate().for_each(|(i, s)| *s = y.get(at as usize + i).copied().unwrap_or_default()), y.len());
        let good = c[50..180].iter().filter(|p| (*p - 60.0).abs() < 0.12).count();
        assert!(good > 115, "{good} of 130 on the note: {:?}", &c[60..70]);
    }
}
