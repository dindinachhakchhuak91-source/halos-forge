//! The easy voice controls ([`halos_core::sound_fx::Voice`]) and the quick fixes, put
//! together from the effects and repairs by what the recording needs: its own noise print,
//! its hum, how long its room rings and how it sounds.

use halos_core::sound_fx::{QUALITIES, Voice};

use crate::filters::{Biquad, Follow, S, SR, amp, coef, db, mix, noise};
use crate::fx::{Air, Around, Chain, Changer, Compressor, Curve, Fx, Limiter, Partly, Phone, Reverb, Warmth, make, tone_curve};
use crate::pcm::PRINT;
use crate::repair;
use crate::spectrum::{C, Stft};

/// What the voice controls and the quick fixes ask for together. The stronger one counts.
pub fn asked(v: &Voice, fixes: &[(bool, f32); 4]) -> Voice {
    let mut out = if v.after { v.clone() } else { Voice { remove: v.remove, ..Voice::default() } };
    let k = |i: usize| if fixes[i].0 { fixes[i].1 / 100.0 } else { 0.0 };
    out.noise = out.noise.max(k(0) * 100.0);
    let clear = QUALITIES[1].2;
    out.clarity = out.clarity.max(clear[0] * k(1) * 1.4);
    out.warmth = out.warmth.max(clear[1] * k(1));
    out.close = out.close.max(clear[2] * k(1) * 1.4);
    out.even = out.even.max(k(2) * 100.0);
    out
}

/// A whole voice, ready to run.
pub struct Voiced {
    before: Chain,
    clear: Clarity,
    after: Chain,
}

impl Voiced {
    /// `v` as from [`asked`]. `talks`: it is a voice, not music. None if there is nothing
    /// to do.
    pub fn new(v: &Voice, talks: bool, a: &Around, moves: bool) -> Option<Voiced> {
        if !v.changed() && !moves {
            return None;
        }
        let mut before = Chain::default();
        clean(&mut before, v, talks, a);
        let clear = Clarity::new(v.clarity);
        let mut after = Chain::default();
        better(&mut before, &mut after, v, a);
        style(&mut after, v);
        Some(Voiced { before, clear, after })
    }
}

impl Fx for Voiced {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        self.before.run(pos, buf);
        self.clear.run(pos, buf);
        self.after.run(pos - self.before.delay() as i64, buf);
    }

    /// Only its clarity moves while it plays.
    fn set(&mut self, v: &[f32]) {
        self.clear.set(v);
    }

    fn delay(&self) -> usize {
        self.before.delay() + self.after.delay()
    }

    fn tail(&self) -> f32 {
        self.after.tail()
    }
}

/// Takes away the ticked noises, as far as asked.
fn clean(c: &mut Chain, v: &Voice, talks: bool, a: &Around) {
    let n = v.noise / 100.0;
    if n <= 0.0 {
        return;
    }
    let [hiss, hum, echo, wind, fan, traffic, typing, crowd, clicks, pops, s, breaths] = v.remove;
    if wind {
        c.add(repair::Wind::new((n * 1.2).min(1.0)));
    }
    if clicks || typing {
        c.add(repair::Declick::clicks(35.0 + 45.0 * n, 4.0));
    }
    if pops {
        c.add(repair::Pops::new(35.0 + 50.0 * n, 180.0));
    }
    if hum && a.hum.1 > 0.0 {
        c.add(repair::Hum::new(a.hum.0, (a.hum.1 * 1.2 + 8.0).min(16.0 + 24.0 * n)));
    }
    // What changes all the time needs the network; steady noise the print.
    let hard = talks && (fan || traffic || typing || crowd || (hiss && n > 0.5));
    if hiss || fan || traffic {
        c.add(repair::Denoise::new(&a.print, if hard { 6.0 + 8.0 * n } else { 8.0 + 22.0 * n }, 0.3 + 0.3 * n));
    }
    if echo {
        // As much as the room rings: a dry recording is left alone.
        let k = ((a.decay - 0.22) / 0.3).clamp(0.0, 1.0) * n;
        if k > 0.05 {
            c.add(repair::Dereverb::new(a.decay, k, 0.4));
        }
    }
    if hard {
        c.add(repair::VoiceOnly::new(((n - 0.1) / 0.6).clamp(0.3, 1.0), ((n - 0.75) / 0.25).max(0.0)));
    }
    if breaths {
        c.add(repair::Breaths::new(40.0 + 30.0 * n, 6.0 + 16.0 * n));
    }
    if s {
        c.add(repair::Deess::new(3.0 + 9.0 * n, 6500.0));
    }
}

/// The long-term average of many voices (Byrne and others, 1994), in dB per third of an
/// octave: what speech recorded well sounds like, whoever speaks.
const SPEECH: [(f32, f32); 25] = [
    (63.0, 38.6),
    (80.0, 43.5),
    (100.0, 54.4),
    (125.0, 57.7),
    (160.0, 56.8),
    (200.0, 60.2),
    (250.0, 60.3),
    (315.0, 59.0),
    (400.0, 62.1),
    (500.0, 62.1),
    (630.0, 60.5),
    (800.0, 56.8),
    (1000.0, 53.7),
    (1250.0, 53.0),
    (1600.0, 52.0),
    (2000.0, 48.7),
    (2500.0, 48.1),
    (3150.0, 46.8),
    (4000.0, 45.6),
    (5000.0, 44.5),
    (6300.0, 44.3),
    (8000.0, 43.7),
    (10000.0, 43.4),
    (12500.0, 41.3),
    (16000.0, 40.7),
];

fn speech() -> Vec<f32> {
    (0..=PRINT / 2)
        .map(|k| {
            let hz = (k as f32 * SR / PRINT as f32).max(20.0);
            let i = SPEECH.iter().position(|p| p.0 > hz).unwrap_or(SPEECH.len());
            let d = match (i.checked_sub(1).map(|i| SPEECH[i]), SPEECH.get(i)) {
                (Some(a), Some(b)) => a.1 + (b.1 - a.1) * (hz / a.0).log2() / (b.0 / a.0).log2(),
                (Some(a), None) => a.1 - 12.0 * (hz / a.0).log2(),
                (None, b) => b.map_or(0.0, |b| b.1) - 18.0 * (63.0 / hz).log2(),
            };
            // From a third of an octave to one bin.
            10f32.powf(d / 10.0) / hz
        })
        .collect()
}

/// The curve that brings a voice near a well recorded one, `k` of the way (0 to 1), without
/// lifting what is only noise.
pub fn studio_curve(a: &Around, k: f32) -> Vec<f32> {
    if a.tone.len() != PRINT / 2 + 1 {
        return Vec::new();
    }
    let d = tone_curve(&a.tone, &speech(), 0.9);
    // Its middle stays where it is, so it only changes the tone.
    let mid = d[10..200].iter().sum::<f32>() / 190.0;
    d.iter()
        .enumerate()
        .map(|(i, d)| {
            let clear = 10.0 * ((a.tone[i] + 1e-12) / (a.print.get(i).copied().unwrap_or(0.0) + 1e-12)).log10();
            let up = ((clear - 6.0) / 12.0).clamp(0.0, 1.0);
            let d = (d - mid).clamp(-9.0, 7.0) * k;
            amp(if d > 0.0 { d * up } else { d })
        })
        .collect()
}

/// Better microphone, warmer, closer, more even.
fn better(before: &mut Chain, after: &mut Chain, v: &Voice, a: &Around) {
    let [c, w, n, e] = [v.clarity, v.warmth, v.close, v.even].map(|x| x / 100.0);
    let all = c.max(n).max(w * 0.6);
    if all > 0.0 {
        let g = studio_curve(a, (all * 0.95).min(0.75));
        if !g.is_empty() {
            before.add(Curve::new(g));
        }
        before.add(Filter(vec![Biquad::high_pass(55.0 + 25.0 * c, 0.54), Biquad::high_pass(55.0 + 25.0 * c, 1.31)]));
    }
    if n > 0.0 {
        // Close to the microphone: fuller lows, no room between the words, small details up.
        let mut dry = make(9, &[db(rms_of(&a.tone)) - 34.0 + 8.0 * n, 1.0 + 0.9 * n, 180.0], Around::default());
        dry.set(&[(floor(a) + 9.0).clamp(-70.0, -30.0), 1.0 + 0.9 * n, 180.0]);
        after.0.push(dry);
        after.add(Filter(vec![Biquad::peak(130.0, 0.7, 3.5 * n), Biquad::peak(5200.0, 0.8, 1.5 * n)]));
        let mut squeezed = Compressor::default();
        let t = level(a) - 6.0;
        squeezed.set(&[t, 4.0, 3.0, 90.0, 8.0, 6.0]);
        after.add(Partly::new(squeezed, 0.45 * n));
    }
    if w > 0.0 {
        after.add(Filter(vec![Biquad::low_shelf(190.0, 3.5 * w), Biquad::high_shelf(9000.0, -1.0 * w)]));
        let mut t = Warmth::default();
        t.set(&[12.0 + 26.0 * w, -10.0 * w, 70.0 * w]);
        after.add(t);
    }
    if c > 0.0 {
        let mut air = Air::default();
        air.set(&[22.0 * c, 8500.0]);
        after.add(air);
        after.add(repair::Deess::new(4.0 * c, 6500.0));
    }
    if e > 0.0 {
        after.add(Leveler::new(e, floor(a), level(a)));
        let mut k = Compressor::default();
        k.set(&[Leveler::TARGET + 3.0, 1.0 + 2.2 * e, 6.0, 140.0, 10.0, 4.5 * e]);
        after.add(k);
        after.add(Limiter::at(-1.5));
    }
}

fn rms_of(power: &[f32]) -> f32 {
    // Hann windows and overlapping bins count power 1.5 times; a sine's is half its top.
    (power.iter().skip(2).sum::<f32>() / 3.0).sqrt()
}

/// How loud the recording is while it is loud, and its noise, in dB.
fn level(a: &Around) -> f32 {
    db(rms_of(&a.tone)).max(-60.0)
}

fn floor(a: &Around) -> f32 {
    db(rms_of(&a.print))
}

/// Filters in a row that never change.
pub struct Filter(pub Vec<Biquad>);

impl Fx for Filter {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        self.0.iter_mut().for_each(|f| f.run(buf));
    }
}

/// Easier to understand: more of what makes consonants, less of what covers them.
struct Clarity([Biquad; 3], f32);

impl Clarity {
    fn new(v: f32) -> Clarity {
        let mut c = Clarity(Default::default(), -1.0);
        c.set(&[v]);
        c
    }
}

impl Fx for Clarity {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        if self.1 > 0.0 {
            self.0.iter_mut().for_each(|f| f.run(buf));
        }
    }

    fn set(&mut self, v: &[f32]) {
        if v[0] != self.1 {
            self.1 = v[0];
            let k = v[0] / 100.0;
            self.0[0].retune(Biquad::peak(320.0, 0.9, -2.5 * k));
            self.0[1].retune(Biquad::peak(3300.0, 0.8, 4.0 * k));
            self.0[2].retune(Biquad::high_shelf(9000.0, 2.5 * k));
        }
    }
}

/// Rides the fader: brings every sentence to one level, slowly, and lets go while nobody
/// speaks so the noise isn't lifted.
pub struct Leveler {
    weigh: [Biquad; 2],
    fast: Follow,
    slow: f32,
    line: crate::filters::Delay,
    gain: f32,
    now: f32,
    k: f32,
    floor: f32,
    seen: bool,
}

impl Leveler {
    /// Where it brings a voice, in dB (about -18 LUFS).
    pub const TARGET: f32 = -18.0;
    const AHEAD: usize = 4800;

    /// `k` 0 to 1: how much of the difference goes. `floor`: the noise, `level`: how loud
    /// the voice usually is, in dB.
    pub fn new(k: f32, floor: f32, level: f32) -> Leveler {
        // As loud as an ear hears it (ITU-R BS.1770's weighting).
        Leveler { weigh: [Biquad::high_shelf(1500.0, 4.0), Biquad::high_pass(38.0, 0.5)], fast: Follow::new(60.0, 60.0), slow: level, line: crate::filters::Delay::new(Self::AHEAD + 1), gain: ((Self::TARGET - level) * k).clamp(-18.0, 18.0), now: ((Self::TARGET - level) * k).clamp(-18.0, 18.0), k, floor, seen: false }
    }
}

impl Fx for Leveler {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let (up, down, glide) = (coef(900.0), coef(260.0), coef(45.0));
        for s in buf {
            self.line.push(*s);
            let w = crate::fx::row(&mut self.weigh, *s);
            let l = db(self.fast.to((w[0] * w[0] + w[1] * w[1]) / 2.0).sqrt());
            // Only what is clearly somebody talking counts.
            if l > (self.floor + 10.0).max(-50.0) && l > self.slow - 22.0 {
                if !self.seen {
                    (self.slow, self.seen) = (l, true);
                }
                self.slow = l + (self.slow - l) * if l > self.slow { down } else { up };
                self.gain = ((Self::TARGET - self.slow) * self.k).clamp(-18.0, 18.0);
            } else if self.seen && l < self.slow - 22.0 {
                self.slow += (l - self.slow) * 3e-6;
            }
            self.now = self.gain + (self.now - self.gain) * glide;
            let g = amp(self.now);
            let x = self.line.get(Self::AHEAD);
            *s = [x[0] * g, x[1] * g];
        }
    }

    fn delay(&self) -> usize {
        Self::AHEAD
    }
}

/// Breath instead of a tone: every wave starts anywhere.
struct Whisper {
    stft: Stft,
    seed: u64,
    env: crate::pitch::Envelope,
    mag: Vec<f32>,
}

impl Whisper {
    fn new() -> Whisper {
        Whisper { stft: Stft::new(1024, 4), seed: 0, env: crate::pitch::Envelope::new(1024), mag: vec![0.0; 513] }
    }
}

impl Fx for Whisper {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        let Whisper { stft, seed, env, mag } = self;
        stft.run(buf, |x| {
            for (k, m) in mag.iter_mut().enumerate() {
                *m = ((x[0][k].norm_sqr() + x[1][k].norm_sqr()) / 2.0).sqrt();
            }
            if mag.iter().all(|m| *m < 1e-6) {
                return;
            }
            env.find(mag);
            for k in 1..mag.len() {
                *seed += 1;
                // A whisper has hardly any lows.
                let low = (k as f32 / 12.0).min(1.0);
                let c = C::from_polar(env.line[k].exp() * 0.75 * low, noise(*seed) * std::f32::consts::PI);
                x[0][k] = c;
                x[1][k] = c;
            }
        });
    }

    fn delay(&self) -> usize {
        1024
    }
}

/// Who it sounds like: pitch and body first, then what makes that kind of voice.
fn style(c: &mut Chain, v: &Voice) {
    let k = v.amount / 100.0;
    let fx = |name: &str, values: &[f32]| make(halos_core::sound_fx::effect_named(name).expect("one of ours"), values, Around::default());
    let robot = if v.style == 12 { 100.0 * k } else { 0.0 };
    if v.pitch != 0.0 || v.body != 0.0 || robot > 0.0 {
        let k = if v.style == 0 { 1.0 } else { k };
        c.add(Changer::with(v.pitch * k, v.body * k, robot));
    }
    if k <= 0.0 {
        return;
    }
    let room = |size, secs, mix: f32| Reverb::with([size, secs, 15.0, 45.0, 100.0, mix * k]);
    match v.style {
        1 => c.add(Filter(vec![Biquad::low_shelf(160.0, 2.5 * k)])),
        2 => c.add(Filter(vec![Biquad::low_shelf(180.0, -2.0 * k), Biquad::high_shelf(6000.0, 1.5 * k)])),
        3 => {
            c.0.push(fx("Compressor", &[-30.0, 1.0 + 1.5 * k, 20.0, 250.0, 14.0, 2.0 * k]));
            c.add(Filter(vec![Biquad::peak(2800.0, 0.7, -3.5 * k), Biquad::high_shelf(7000.0, 1.5 * k), Biquad::low_shelf(200.0, 1.5 * k)]));
        }
        4 => {
            c.add(Filter(vec![Biquad::low_shelf(180.0, 3.5 * k), Biquad::peak(400.0, 1.0, -1.5 * k), Biquad::high_shelf(8000.0, -1.5 * k)]));
            c.0.push(fx("Compressor", &[-26.0, 1.0 + 2.0 * k, 12.0, 220.0, 10.0, 3.0 * k]));
        }
        5 => {
            c.add(Filter(vec![Biquad::low_shelf(150.0, 3.0 * k), Biquad::peak(3200.0, 0.8, 3.0 * k)]));
            c.0.push(fx("Multiband", &[0.0, 0.0, 0.0, 60.0 * k]));
            c.0.push(fx("Warmth", &[22.0, 0.0, 60.0 * k]));
        }
        6 => {
            c.add(Filter(vec![Biquad::low_shelf(140.0, 6.0 * k), Biquad::peak(3000.0, 0.9, 2.0 * k)]));
            c.0.push(fx("Compressor", &[-30.0, 1.0 + 4.0 * k, 3.0, 120.0, 6.0, 7.0 * k]));
            c.0.push(fx("Warmth", &[38.0, -10.0, 70.0 * k]));
            c.add(room(70.0, 2.4, 14.0));
        }
        7 => {
            c.0.push(fx("Filter", &[20.0 + 260.0 * k, 20000.0 - 14500.0 * k, 25.0]));
            c.0.push(fx("Warmth", &[55.0, 0.0, 80.0 * k]));
            c.0.push(fx("Echo", &[140.0, 28.0, -30.0, 16.0 * k]));
            c.add(room(80.0, 2.0, 16.0));
        }
        8 => c.add(phone(100.0 * k, 4.0 * k)),
        9 => {
            c.add(phone(85.0 * k, 55.0 * k));
            c.0.push(fx("Lo-fi", &[9.0, 11000.0, 35.0 * k]));
        }
        10 => c.add(room(80.0, 2.8, 30.0)),
        11 => {
            c.0.push(fx("Filter", &[20.0, 20000.0 * 0.03f32.powf(k).max(0.05), 55.0]));
            c.0.push(fx("Chorus", &[0.6, 80.0, 70.0 * k]));
            c.add(room(50.0, 1.6, 22.0));
        }
        12 => c.0.push(fx("Chorus", &[0.3, 30.0, 25.0 * k])),
        13 => {
            c.add(Filter(vec![Biquad::low_shelf(130.0, 5.0 * k)]));
            c.add(room(90.0, 2.6, 12.0));
        }
        14 => c.add(Filter(vec![Biquad::high_pass(180.0, 0.7)])),
        15 => {
            c.add(Partly::new(Whisper::new(), 0.85 * k));
            c.add(room(100.0, 5.0, 38.0));
        }
        _ => {}
    }
    // Each comes out about as loud as the voice went in.
    let up = match v.style {
        3 => 8.5,
        4 | 6 | 12 => 7.0,
        15 => 6.5,
        11 => 4.0,
        8 | 9 => -1.5,
        _ => return,
    };
    c.add(Gain(amp(up * k)));
    c.add(Limiter::at(-1.0));
}

struct Gain(f32);

impl Fx for Gain {
    fn run(&mut self, _: i64, buf: &mut [S]) {
        buf.iter_mut().for_each(|s| *s = [s[0] * self.0, s[1] * self.0]);
    }
}

fn phone(amount: f32, air: f32) -> Phone {
    let mut p = Phone::new();
    p.set(&[amount, air]);
    p
}

/// Lowers a track while others talk: how much, in dB, for each moment. Reads the talking
/// itself, a little ahead, so it is already down when the first word comes.
pub struct Duck {
    /// Talking louder than this counts, in dB.
    pub from: f32,
    pub less: f32,
    now: f32,
    held: usize,
}

impl Duck {
    /// Samples the voices must be read ahead, and samples in a step.
    pub const AHEAD: i64 = 9600;
    pub const STEP: usize = 240;

    /// `amount` percent; `floor`: the noise under the voices, in dB.
    pub fn new(amount: f32, floor: f32) -> Duck {
        Duck { from: (floor + 14.0).clamp(-48.0, -28.0), less: amount * 0.2, now: 0.0, held: 0 }
    }

    /// `voices` starts [`Duck::AHEAD`] samples after `buf`.
    pub fn run(&mut self, voices: &[S], buf: &mut [S]) {
        for (v, b) in voices.chunks(Self::STEP).zip(buf.chunks_mut(Self::STEP)) {
            let e = v.iter().map(|s| (s[0] * s[0] + s[1] * s[1]) / 2.0).sum::<f32>() / v.len() as f32;
            if db(e.sqrt()) > self.from {
                // Stays down over the pauses inside a sentence.
                self.held = (SR as usize * 7 / 10 + Self::AHEAD as usize) / Self::STEP;
            }
            self.held = self.held.saturating_sub(1);
            let want = if self.held > 0 { -self.less } else { 0.0 };
            let k = coef(if want < self.now { 70.0 } else { 350.0 }).powi(Self::STEP as i32);
            let was = self.now;
            self.now = want + (self.now - want) * k;
            let n = b.len() as f32;
            for (i, s) in b.iter_mut().enumerate() {
                let g = amp(mix(was, self.now, i as f32 / n));
                *s = [s[0] * g, s[1] * g];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::tests::rms;
    use crate::pcm::keep;
    use crate::repair::tests::{add, run, score, talking};

    fn around(x: &[S]) -> (Around, f32) {
        let p = keep(x);
        (Around { print: p.heard.noise.clone(), hum: p.heard.hum, decay: p.decay(), tone: p.heard.tone.clone(), ..Default::default() }, p.heard.lufs)
    }

    #[test]
    fn one_button_cleans_and_keeps_the_voice() {
        let x = talking();
        // A bad recording: a room, a fan, hum.
        let mut fan = Biquad::low_pass(900.0, 0.6);
        let bad: Vec<f32> = (0..x.len()).map(|i| 0.02 * fan.one(0, noise(i as u64)) + 0.004 * noise(i as u64 ^ 9) + (1..6).map(|h| 0.006 / h as f32 * (i as f32 / SR * 60.0 * h as f32 % 1.0 * std::f32::consts::TAU).sin()).sum::<f32>()).collect();
        let y = add(&x, |i| bad[i]);
        let (a, _) = around(&y);
        println!("recording: decay {:.2}, dry one {:.2}, hum {:?}, floor {:.0}, level {:.0}", a.decay, keep(&x).decay(), a.hum, floor(&a), level(&a));
        let was = score(&x, &y);
        for n in [35.0, 70.0, 100.0] {
            let v = Voice { noise: n, ..Voice::default() };
            let z = run(&mut Voiced::new(&v, true, &a, false).unwrap(), &y);
            let is = score(&x, &z);
            println!("noise {n}: still {:.1} -> {:.1} dB, voice off {:.2} -> {:.2} dB", was.0, is.0, was.1, is.1);
            assert!(is.0 < was.0 - 0.15 * n);
            if std::env::var("HALOS_SPEECH").is_ok() {
                assert!(is.1 < was.1);
            }
        }
        // A good recording is left nearly alone.
        let (a, _) = around(&x);
        let v = Voice { noise: 70.0, ..Voice::default() };
        println!("clean one: voice off {:.2} dB", score(&x, &run(&mut Voiced::new(&v, true, &a, false).unwrap(), &x)).1);
    }

    #[test]
    fn a_dull_voice_gets_clear() {
        let mut x = talking();
        let good = keep(&x);
        // Far from a cheap microphone.
        [Biquad::high_shelf(2500.0, -12.0), Biquad::peak(450.0, 0.8, 7.0), Biquad::low_shelf(150.0, -6.0)].iter_mut().for_each(|f| f.run(&mut x));
        let (a, was) = around(&x);
        let far = |t: &[f32]| tone_curve(t, &speech(), 0.6)[6..340].iter().map(|d| d.abs()).sum::<f32>() / 334.0;
        for q in 1..4 {
            let mut v = Voice::default();
            v.set_quality(q);
            let y = run(&mut Voiced::new(&v, true, &a, false).unwrap(), &x);
            let p = keep(&y);
            println!("{}: {:.1} dB from a good voice (was {:.1}, the clean one {:.1}); {:.1} LUFS from {was:.1}, peak {:.1}", QUALITIES[q].0, far(&p.heard.tone), far(&a.tone), far(&good.heard.tone), p.heard.lufs, p.heard.peak);
            assert!(far(&p.heard.tone) < far(&a.tone) * 0.85);
            assert!(p.heard.peak < 1.0);
        }
    }

    #[test]
    fn quiet_and_loud_parts_come_to_one_level() {
        let mut x = talking();
        let n = x.len();
        x.iter_mut().enumerate().for_each(|(i, s)| { let g = if i * 3 / n == 1 { 0.12 } else { 0.8 }; *s = [s[0] * g, s[1] * g] });
        let (a, _) = around(&x);
        let mut v = Voice { even: 100.0, ..Voice::default() };
        v.quality = 0;
        let y = run(&mut Voiced::new(&v, true, &a, false).unwrap(), &x);
        let part = |x: &[S], k: usize| keep(&x[k * n / 3 + n / 12..(k + 1) * n / 3]).heard.lufs;
        let (was, is): (Vec<f32>, Vec<f32>) = (0..3).map(|k| (part(&x, k), part(&y, k))).unzip();
        println!("level: {was:.1?} -> {is:.1?}");
        let real = std::env::var("HALOS_SPEECH").is_ok();
        assert!((is[0] - is[1]).abs() < if real { 4.0 } else { 13.0 } && (was[0] - was[1]).abs() > 14.0);
        assert!((is[0] + 17.5).abs() < 3.0);
    }

    #[test]
    fn every_style_sounds_and_none_is_too_loud() {
        let x = talking()[..48000 * 5].to_vec();
        let (a, lufs) = around(&x);
        std::thread::scope(|sc| {
            for s in 1..16 {
                let (x, print, tone) = (&x, a.print.clone(), a.tone.clone());
                sc.spawn(move || {
                    let mut v = Voice::default();
                    v.set_style(s);
                    let a = Around { print, tone, ..Default::default() };
                    let y = run(&mut Voiced::new(&v, true, &a, false).unwrap(), x);
                    let p = keep(&y);
                    println!("{}: {:.1} LUFS from {lufs:.1}, peak {:.1}", halos_core::sound_fx::STYLES[s].0, p.heard.lufs, p.heard.peak);
                    assert!((p.heard.lufs - lufs).abs() < 7.0 && p.heard.peak < 6.0, "{}", halos_core::sound_fx::STYLES[s].0);
                });
            }
        });
    }

    #[test]
    fn music_is_down_before_the_first_word() {
        let talk = |i: i64| if (48000..96000).contains(&i) || (105000..150000).contains(&i) { 0.2 } else { 0.0002 };
        let mut d = Duck::new(60.0, -70.0);
        let mut out = Vec::new();
        for b in 0..1000 {
            let at = b * 240;
            let v: Vec<S> = (0..240).map(|i| [talk(at + i + Duck::AHEAD); 2]).collect();
            let mut m = vec![[1.0f32; 2]; 240];
            d.run(&v, &mut m);
            out.extend(m);
        }
        let at = |i: usize| db(out[i][0]);
        println!("duck {:.1} {:.1} {:.1} {:.1}", at(30000), at(48000), at(100000), at(230000));
        assert!(at(30000) > -0.1 && at(48000) < -10.0 && at(100000) < -11.0 && at(230000) > -1.0);
        assert!(rms(&out[..30000]) > 0.99);
    }
}
