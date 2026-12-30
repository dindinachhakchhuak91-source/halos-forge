//! Sounds Halos makes itself: tones and noise, effects, places and simple music. All of it
//! is worked out here, so it is free to use and nothing is downloaded.

use std::f32::consts::TAU;
use std::path::PathBuf;

use crate::filters::{Biquad, RATE, S, SR, amp, noise};
use crate::fx::{Around, Fx, Limiter, Reverb, make};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shelf {
    Music,
    Effects,
    Ambience,
    Tones,
}

pub struct Item {
    pub shelf: Shelf,
    pub name: &'static str,
    pub about: &'static str,
    /// Other words for it.
    pub words: &'static str,
    pub secs: f32,
}

const fn item(shelf: Shelf, name: &'static str, about: &'static str, words: &'static str, secs: f32) -> Item {
    Item { shelf, name, about, words, secs }
}

use Shelf::*;
pub const ITEMS: [Item; 48] = [
    item(Music, "Morning Light", "Calm, 92 BPM", "calm soft gentle warm piano acoustic peaceful", 62.6),
    item(Music, "City Walk", "Easy, 104 BPM", "easy cool groove funk vlog walking relaxed", 73.8),
    item(Music, "Paper Planes", "Happy, 118 BPM", "happy bright fun upbeat summer playful cheerful", 81.4),
    item(Music, "Slow Water", "Quiet, 68 BPM", "quiet slow sad deep ambient sleep meditation pad", 84.7),
    item(Music, "Final Mile", "Big, 128 BPM", "big epic strong drive energetic sport cinematic trailer", 75.0),
    item(Effects, "Whoosh", "Move", "whoosh swoosh swish fly pass wind transition", 1.2),
    item(Effects, "Fast Whoosh", "Quick move", "swipe quick flick", 0.45),
    item(Effects, "Riser", "Build up", "riser build up tension rise", 3.6),
    item(Effects, "Hit", "Deep", "hit boom impact deep trailer bass drop slam", 3.0),
    item(Effects, "Explosion", "Big and long", "explosion blast bomb explode", 4.0),
    item(Effects, "Thunder", "Far away", "thunder lightning storm rumble", 6.0),
    item(Effects, "Page Turn", "Paper", "page paper turn book", 0.7),
    item(Effects, "Camera", "Shutter", "camera photo shutter snapshot picture", 0.35),
    item(Effects, "Door", "Wood, closing", "door close shut wood slam", 1.2),
    item(Effects, "Knock", "Three on wood", "knock knocking door", 1.1),
    item(Effects, "Click", "Button", "click button tap mouse press", 0.08),
    item(Effects, "Typing", "Keyboard", "typing keyboard keys type computer", 3.0),
    item(Effects, "Pop", "Bubble", "pop bubble plop cork", 0.18),
    item(Effects, "Ding", "Small bell", "ding bell notification chime alert message", 2.0),
    item(Effects, "Success", "Three notes up", "success win correct done achievement level complete yes", 1.6),
    item(Effects, "Error", "Two notes down", "error wrong fail no buzzer mistake", 0.7),
    item(Effects, "Beep", "Censor", "beep censor bleep", 0.8),
    item(Effects, "Glitch", "Digital", "glitch digital broken error static", 0.8),
    item(Effects, "Laser", "Shot", "laser shot blaster space gun zap", 0.5),
    item(Effects, "Power Up", "Game", "power up game coin jump collect", 0.7),
    item(Effects, "Heartbeat", "Four beats", "heart heartbeat pulse", 3.6),
    item(Effects, "Clock", "Ticking", "clock tick ticking time watch timer", 6.0),
    item(Effects, "Drum Roll", "And a crash", "drum roll snare suspense crash", 3.4),
    item(Effects, "Applause", "A small crowd", "applause clapping clap crowd audience", 6.0),
    item(Effects, "Water Drop", "One drop", "water drop drip", 0.6),
    item(Effects, "Splash", "Into water", "splash water jump", 1.6),
    item(Effects, "Footsteps", "On a floor", "footsteps steps walking foot shoes", 3.2),
    item(Effects, "Record Scratch", "Stop", "record scratch vinyl stop rewind", 0.6),
    item(Ambience, "Park", "Birds, day", "park birds forest nature garden trees bird", 40.0),
    item(Ambience, "Street", "Cars, day", "street cars city traffic road car", 40.0),
    item(Ambience, "Rain on Glass", "Indoors", "rain raining window drizzle", 40.0),
    item(Ambience, "Storm", "Rain and thunder", "storm thunderstorm", 40.0),
    item(Ambience, "Coffee Shop", "People", "coffee shop cafe restaurant people talking crowd bar", 40.0),
    item(Ambience, "Empty Room", "Room tone", "room tone empty quiet office silence air", 40.0),
    item(Ambience, "Sea", "Waves", "sea ocean waves beach wave water", 40.0),
    item(Ambience, "Wind", "Through trees", "wind windy breeze blow", 40.0),
    item(Ambience, "Fire", "Crackling", "fire fireplace crackling campfire flames burning", 40.0),
    item(Ambience, "Night", "Crickets", "night crickets insects summer evening", 40.0),
    item(Tones, "Tone", "One pitch", "tone sine hum", 5.0),
    item(Tones, "Sweep", "Low to high", "sweep test chirp", 5.0),
    item(Tones, "White Noise", "Like a hiss", "white noise hiss static", 10.0),
    item(Tones, "Pink Noise", "Softer, like rain", "pink noise", 10.0),
    item(Tones, "Brown Noise", "Deep, to sleep or work", "brown noise sleep focus", 10.0),
];

/// How a sound should be made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wish {
    /// 0 = as long as it usually is.
    pub secs: f32,
    /// Semitones.
    pub pitch: f32,
    /// 0 = near and dry, 1 = far away in a big place.
    pub far: f32,
    /// Another one of its kind.
    pub seed: u32,
    /// For [`Shelf::Tones`].
    pub hz: f32,
}

impl Default for Wish {
    fn default() -> Self {
        Wish { secs: 0.0, pitch: 0.0, far: 0.0, seed: 0, hz: 440.0 }
    }
}

pub fn named(name: &str) -> Option<usize> {
    ITEMS.iter().position(|i| i.name.eq_ignore_ascii_case(name.trim()))
}

/// Finds what somebody describes: "a long deep whoosh, far away", "rain for 20 seconds".
pub fn asked(text: &str) -> Option<(usize, Wish)> {
    let low = text.to_lowercase();
    let words: Vec<&str> = low.split(|c: char| !c.is_alphanumeric() && c != '.').filter(|w| !w.is_empty()).collect();
    let one = |w: &str| w.trim_end_matches('s').to_string();
    let (at, score) = ITEMS
        .iter()
        .enumerate()
        .map(|(i, it)| {
            let name = it.name.to_lowercase();
            let mut n = if format!(" {} ", words.join(" ")).contains(&format!(" {name} ")) { 5.0 + name.len() as f32 * 0.1 } else { 0.0 };
            let known: Vec<String> = it.words.split(' ').map(one).collect();
            for w in &words {
                if let Some(k) = known.iter().position(|k| *k == one(w)) {
                    // The first words say best what it is.
                    n += 2.0 - k as f32 * 0.1;
                }
            }
            (i, n)
        })
        .fold((0, 0.0), |a, b| if b.1 > a.1 { b } else { a });
    if score <= 0.0 {
        return None;
    }
    let mut w = Wish { seed: low.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) % 1000, ..Wish::default() };
    let usual = ITEMS[at].secs;
    for (i, x) in words.iter().enumerate() {
        match *x {
            "long" | "longer" => w.secs = usual * 1.8,
            "short" | "shorter" => w.secs = usual * 0.6,
            "slow" if ITEMS[at].shelf == Effects => w.secs = usual * 1.6,
            "fast" | "quick" if ITEMS[at].shelf == Effects => w.secs = usual * 0.6,
            "deep" | "low" | "big" | "heavy" | "huge" | "giant" => w.pitch = -5.0,
            "high" | "small" | "tiny" | "light" => w.pitch = 5.0,
            "far" | "distant" | "away" | "hall" | "cave" => w.far = 0.7,
            _ => {}
        }
        if let Ok(v) = x.trim_end_matches('.').parse::<f32>() {
            match words.get(i + 1).copied().unwrap_or("") {
                "s" | "sec" | "second" | "seconds" => w.secs = v.clamp(0.05, 600.0),
                "min" | "minute" | "minutes" => w.secs = (v * 60.0).clamp(1.0, 600.0),
                "hz" | "hertz" => w.hz = v.clamp(20.0, 20000.0),
                "khz" => w.hz = (v * 1000.0).clamp(20.0, 20000.0),
                _ => {}
            }
        }
    }
    Some((at, w))
}

/// Where the sounds made here are kept: projects use them, so not among temporary files.
pub fn folder() -> PathBuf {
    if let Some(d) = std::env::var_os("HALOS_SOUNDS") {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    if cfg!(test) { std::env::temp_dir().join("halos-sounds-test") } else { home.join("Music").join("Halos") }
}

/// The file of a sound, made the first time it is asked for.
pub fn file(at: usize, w: &Wish) -> Result<PathBuf, String> {
    let it = &ITEMS[at];
    let dir = folder().join("Made by Halos");
    let plain = *w == Wish::default();
    let name = if plain { it.name.to_string() } else { format!("{} {}", it.name, &crate::pcm::hash(&[format!("{w:?}").as_bytes()])[..6]) };
    let path = dir.join(format!("{name}.wav"));
    if !path.is_file() {
        std::fs::create_dir_all(&dir).map_err(|e| format!("can't make {}: {e}", dir.display()))?;
        // Under another name until it is whole.
        let tmp = dir.join(format!("{name}.{}.part", std::process::id()));
        crate::wav::save(&tmp, &render(at, w), crate::wav::Bits::I24)?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    }
    Ok(path)
}

// ---------------------------------------------------------------------------------
// Tools

/// Pieces of a sound, laid over each other.
struct Tape {
    x: Vec<S>,
    r: u64,
}

struct Rng(u64);

impl Rng {
    /// -1 to 1.
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(1);
        noise(self.0)
    }

    fn between(&mut self, a: f32, b: f32) -> f32 {
        a + (self.next() * 0.5 + 0.5) * (b - a)
    }
}

impl Tape {
    fn new(secs: f32, seed: u32) -> Tape {
        Tape { x: vec![[0.0; 2]; (secs * SR) as usize], r: seed as u64 * 1_000_003 + 17 }
    }

    fn rng(&mut self) -> Rng {
        self.r += 7_777_777;
        Rng(self.r)
    }

    /// Adds what `f` makes (its own seconds and the sample's number) from second `at`.
    fn add(&mut self, at: f32, secs: f32, gain: f32, pan: f32, mut f: impl FnMut(f32, u64) -> f32) {
        let from = (at.max(0.0) * SR) as usize;
        let n = (secs * SR) as usize;
        let p = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
        let (l, r) = (p.cos() * gain * 1.414, p.sin() * gain * 1.414);
        self.r += 1_000_003;
        for i in 0..n {
            let Some(o) = self.x.get_mut(from + i) else { break };
            // No clicks at the ends.
            let e = (i as f32 / 24.0).min((n - i) as f32 / 96.0).min(1.0);
            let v = f(i as f32 / SR, self.r + i as u64) * e;
            *o = [o[0] + v * l, o[1] + v * r];
        }
        self.r += n as u64;
    }

    fn mix(&mut self, other: &Tape, gain: f32) {
        self.x.iter_mut().zip(&other.x).for_each(|(a, b)| *a = [a[0] + b[0] * gain, a[1] + b[1] * gain]);
    }

    fn run(&mut self, fx: &mut dyn Fx) {
        let late = fx.delay();
        let n = self.x.len();
        self.x.resize(n + late, [0.0; 2]);
        for (i, c) in self.x.chunks_mut(512).enumerate() {
            fx.run(i as i64 * 512, c);
        }
        self.x.drain(..late);
    }

    fn filter(&mut self, mut f: Biquad) {
        f.run(&mut self.x);
    }

    /// The same with a filter that moves: its frequency at every moment.
    fn sweep(&mut self, kind: fn(f32, f32) -> Biquad, q: f32, hz: impl Fn(f32) -> f32) {
        let mut f = kind(hz(0.0).clamp(20.0, 20000.0), q);
        for (i, c) in self.x.chunks_mut(32).enumerate() {
            f.retune(kind(hz(i as f32 * 32.0 / SR).clamp(20.0, 20000.0), q));
            f.run(c);
        }
    }

    fn shape(&mut self, g: impl Fn(f32) -> f32) {
        self.x.iter_mut().enumerate().for_each(|(i, s)| { let k = g(i as f32 / SR); *s = [s[0] * k, s[1] * k]; });
    }

    fn room(&mut self, size: f32, length: f32, mix: f32) {
        self.run(&mut Reverb::with([size, length, 8.0, 45.0, 100.0, mix * 100.0]));
    }

    /// As loud as its peak should be.
    fn peak(mut self, db: f32) -> Vec<S> {
        let top = self.x.iter().fold(1e-6f32, |m, s| m.max(s[0].abs()).max(s[1].abs()));
        let g = amp(db) / top;
        self.x.iter_mut().for_each(|s| *s = [s[0] * g, s[1] * g]);
        self.x
    }
}

/// Noise with as much in every octave (Paul Kellet's filter), a side of its own.
struct Pink([f32; 7]);

impl Pink {
    fn next(&mut self, w: f32) -> f32 {
        let b = &mut self.0;
        b[0] = 0.99886 * b[0] + w * 0.0555179;
        b[1] = 0.99332 * b[1] + w * 0.0750759;
        b[2] = 0.96900 * b[2] + w * 0.1538520;
        b[3] = 0.86650 * b[3] + w * 0.3104856;
        b[4] = 0.55000 * b[4] + w * 0.5329522;
        b[5] = -0.7616 * b[5] - w * 0.0168980;
        let out = b.iter().sum::<f32>() + w * 0.5362;
        b[6] = w * 0.115926;
        out * 0.2
    }
}

/// Wide pink noise.
fn air(secs: f32, seed: u32) -> Tape {
    let mut t = Tape::new(secs, seed);
    let (mut l, mut r) = (Pink([0.0; 7]), Pink([0.0; 7]));
    let k = seed as u64 * 91_193_819;
    for (i, s) in t.x.iter_mut().enumerate() {
        *s = [l.next(noise(k + i as u64 * 2)), r.next(noise(k + i as u64 * 2 + 1))];
    }
    t
}

/// A slow wander between 0 and 1, `per` seconds to each new place.
fn wander(t: f32, per: f32, seed: u64) -> f32 {
    let x = t / per;
    let i = x.floor();
    let v = |k: f32| noise(seed.wrapping_mul(7919).wrapping_add(k as u64)) * 0.5 + 0.5;
    let u = x - i;
    let u = u * u * (3.0 - 2.0 * u);
    v(i) * (1.0 - u) + v(i + 1.0) * u
}

fn sine(phase: f32) -> f32 {
    (phase * TAU).sin()
}

/// The turns of a tone gliding from `a` to `b` Hz, half way there after `half` seconds.
fn glide(t: f32, a: f32, b: f32, half: f32) -> f32 {
    let k = std::f32::consts::LN_2 / half;
    b * t + (a - b) * (1.0 - (-k * t).exp()) / k
}

fn die(t: f32, secs: f32) -> f32 {
    // Down by 60 dB after `secs`.
    (-6.908 * t / secs).exp()
}

/// The end goes softly into the start, so it can go on for ever.
fn round(mut t: Tape, secs: f32) -> Tape {
    let n = (secs * SR) as usize;
    let e = t.x.len() - n;
    for i in 0..e {
        let u = (i as f32 / e as f32 * std::f32::consts::FRAC_PI_2).sin();
        let d = (i as f32 / e as f32 * std::f32::consts::FRAC_PI_2).cos();
        let tail = t.x[n + i];
        t.x[i] = [t.x[i][0] * u + tail[0] * d, t.x[i][1] * u + tail[1] * d];
    }
    t.x.truncate(n);
    t
}

/// Seconds a place is made longer to go round.
const ROUND: f32 = 2.0;

pub fn render(at: usize, w: &Wish) -> Vec<S> {
    let it = &ITEMS[at];
    let secs = if w.secs > 0.0 { w.secs } else { it.secs };
    let mut x = match it.shelf {
        Music => return music(at, secs, w),
        Tones => return tones(it.name, secs, w),
        Ambience => place(it.name, secs, w),
        Effects => effect(it.name, secs, w),
    };
    if w.pitch != 0.0 && it.shelf == Effects {
        // Like a bigger or a smaller thing: slower and lower together.
        let k = 2f32.powf(w.pitch / 12.0);
        let n = (x.len() as f32 / k) as usize;
        x = (0..n)
            .map(|i| {
                let p = i as f32 * k;
                let (a, f) = (p as usize, p.fract());
                let g = |j: usize| x.get(j).copied().unwrap_or([0.0; 2]);
                let (a, b) = (g(a), g(a + 1));
                [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]
            })
            .collect();
    }
    if w.far > 0.0 {
        let mut t = Tape { x, r: 0 };
        t.x.extend(vec![[0.0; 2]; (SR * 1.5 * w.far) as usize]);
        t.filter(Biquad::low_pass(16000.0 * (1.0 - w.far * 0.85), 0.7));
        t.room(80.0, 1.0 + 2.5 * w.far, 0.25 + 0.5 * w.far);
        return t.peak(-3.0 - 6.0 * w.far);
    }
    x
}

fn tones(name: &str, secs: f32, w: &Wish) -> Vec<S> {
    let mut t = Tape::new(secs, w.seed);
    match name {
        "Tone" => {
            let hz = w.hz * 2f32.powf(w.pitch / 12.0);
            // In whole numbers, so a long one stays exactly in tune.
            t.x.iter_mut().enumerate().for_each(|(i, s)| *s = [(i as f64 * hz as f64 / RATE as f64 * std::f64::consts::TAU).sin() as f32; 2]);
        }
        "Sweep" => t.x.iter_mut().enumerate().for_each(|(i, s)| {
            let (u, l) = (i as f64 / RATE as f64, 1000f64.ln() / secs as f64);
            *s = [(std::f64::consts::TAU * 20.0 * ((l * u).exp() - 1.0) / l).sin() as f32; 2];
        }),
        "White Noise" => t.x.iter_mut().enumerate().for_each(|(i, s)| *s = [noise(i as u64 * 2), noise(i as u64 * 2 + 1)]),
        "Pink Noise" => t = air(secs, w.seed),
        _ => {
            t = air(secs, w.seed);
            t.filter(Biquad::first(0.02, 0.0, 1.0, -0.98));
            t.filter(Biquad::high_pass(20.0, 0.7));
        }
    }
    t.shape(|x| (x / 0.01).min((secs - x) / 0.01).clamp(0.0, 1.0));
    t.peak(-12.0)
}

// ---------------------------------------------------------------------------------
// Effects

/// A thing that is hit: its tones (Hz, how loud, seconds) all at once.
fn struck(t: &mut Tape, at: f32, gain: f32, pan: f32, tones: &[(f32, f32, f32)]) {
    for (hz, g, secs) in tones {
        t.add(at, *secs, gain * g, pan, |x, _| sine(x * hz) * die(x, *secs));
    }
}

/// A burst of noise in one band.
fn burst(t: &mut Tape, at: f32, secs: f32, gain: f32, pan: f32, band: (f32, f32)) {
    let (mut hp, mut lp) = (Biquad::high_pass(band.0, 0.7), Biquad::low_pass(band.1, 0.7));
    t.add(at, secs, gain, pan, |x, i| lp.one(0, hp.one(0, noise(i))) * die(x, secs));
}

fn effect(name: &str, secs: f32, w: &Wish) -> Vec<S> {
    let mut t = Tape::new(secs, w.seed);
    let mut r = t.rng();
    match name {
        "Whoosh" | "Fast Whoosh" => {
            let mid = secs * 0.55;
            // Air that comes near, passes and goes: a moving band, louder in the middle.
            let bell = move |x: f32, w: f32| (-((x - mid) / (secs * w)).powi(2)).exp();
            let mut a = air(secs, w.seed + 3);
            a.sweep(Biquad::band_pass, 0.9, |x| 250.0 + 2600.0 * bell(x, 0.2));
            a.shape(|x| bell(x, 0.17));
            let mut b = air(secs, w.seed + 4);
            b.sweep(Biquad::band_pass, 2.2, |x| 700.0 + 5200.0 * bell(x, 0.16));
            b.shape(|x| bell(x, 0.13) * 0.7);
            t.mix(&a, 1.0);
            t.mix(&b, 1.0);
            // From left to right.
            t.x.iter_mut().enumerate().for_each(|(i, s)| {
                let p = ((i as f32 / SR - mid) / secs * 2.2).clamp(-0.8, 0.8);
                *s = [s[0] * (1.0 - p).min(1.0), s[1] * (1.0 + p).min(1.0)];
            });
            t.x.extend(vec![[0.0; 2]; 14400]);
            t.room(35.0, 0.8, 0.14);
        }
        "Riser" => {
            let up = move |x: f32| (x / secs).powi(2);
            let mut a = air(secs, w.seed + 1);
            a.sweep(Biquad::band_pass, 1.6, |x| 300.0 * 24f32.powf(up(x)));
            a.shape(|x| 0.05 + up(x));
            t.mix(&a, 1.6);
            for (k, d) in [-0.12f32, 0.0, 0.11, 7.0, 7.09].into_iter().enumerate() {
                let mut ph = 0.0;
                let mut lp = Biquad::low_pass(400.0, 0.9);
                t.add(0.0, secs, 0.09, (k as f32 - 2.0) * 0.35, |x, _| {
                    ph += 110.0 * 2f32.powf((d + 24.0 * up(x)) / 12.0) / SR;
                    ph -= ph.floor();
                    lp.one(0, ph * 2.0 - 1.0) * (0.15 + up(x)) * (0.7 + 0.3 * sine(x * (4.0 + 12.0 * x / secs)))
                });
            }
            t.x.extend(vec![[0.0; 2]; 24000]);
            t.room(70.0, 1.8, 0.25);
        }
        "Hit" | "Explosion" => {
            let big = name == "Explosion";
            t.add(0.0, secs, 1.0, 0.0, |x, _| (sine(glide(x, 130.0, 34.0, 0.05)) * 1.6).tanh() * die(x, secs * 0.9));
            burst(&mut t, 0.0, if big { secs * 0.9 } else { 0.9 }, if big { 1.6 } else { 0.7 }, 0.0, (30.0, if big { 900.0 } else { 420.0 }));
            burst(&mut t, 0.0, 0.12, 0.5, 0.0, (900.0, 7000.0));
            if big {
                let mut a = air(secs, w.seed + 5);
                a.sweep(Biquad::low_pass, 0.7, |x| 200.0 + 5000.0 * (-x * 1.6).exp());
                a.shape(|x| die(x, secs) * (1.0 + 0.8 * noise((x * 40.0) as u64)));
                t.mix(&a, 2.4);
                for _ in 0..14 {
                    let at = r.between(0.2, secs * 0.6);
                    burst(&mut t, at, 0.15, r.between(0.05, 0.25), r.next(), (300.0, 4000.0));
                }
            }
            t.x.iter_mut().for_each(|s| *s = s.map(|v| (v * 1.3).tanh()));
            t.room(85.0, 2.6, 0.22);
        }
        "Thunder" => {
            let mut a = air(secs, w.seed + 8);
            a.sweep(Biquad::low_pass, 0.7, |x| 90.0 + 1500.0 * (-x * 2.2).exp());
            let seed = w.seed as u64 + 40;
            a.shape(|x| (x / 0.05).min(1.0) * die(x, secs * 1.15) * (0.25 + 1.6 * wander(x, 0.16, seed) * wander(x, 0.7, seed + 1)));
            t.mix(&a, 3.0);
            t.filter(Biquad::high_pass(25.0, 0.7));
            t.room(100.0, 4.0, 0.35);
        }
        "Page Turn" => {
            let mut a = air(secs, w.seed + 2);
            let seed = w.seed as u64 + 5;
            a.sweep(Biquad::band_pass, 0.6, |x| 2200.0 + 3500.0 * (x / secs));
            // Paper crackles while it bends.
            a.shape(|x| ((x / secs * std::f32::consts::PI).sin()).powi(2) * (0.35 + 1.5 * wander(x, 0.008, seed).powi(3) + if x > secs * 0.72 { die(x - secs * 0.72, 0.12) } else { 0.0 }));
            a.x.iter_mut().enumerate().for_each(|(i, s)| { let p = i as f32 / SR / secs * 1.2 - 0.6; *s = [s[0] * (1.0 - p).min(1.0), s[1] * (1.0 + p).min(1.0)]; });
            t.mix(&a, 1.0);
            t.filter(Biquad::high_pass(500.0, 0.7));
        }
        "Camera" => {
            for (at, g) in [(0.0, 1.0), (0.09, 0.8)] {
                burst(&mut t, at, 0.025, g, -0.1, (1500.0, 12000.0));
                burst(&mut t, at + 0.006, 0.05, g * 0.6, 0.1, (400.0, 3000.0));
                struck(&mut t, at, g * 0.25, 0.0, &[(2350.0, 1.0, 0.03), (3910.0, 0.7, 0.02), (640.0, 0.8, 0.04)]);
            }
            // The little motor between.
            t.add(0.03, 0.06, 0.05, 0.0, |x, i| (sine(x * 420.0) + noise(i) * 0.6) * 0.6);
            t.room(15.0, 0.3, 0.12);
        }
        "Door" => {
            // The latch, then the wood.
            burst(&mut t, 0.0, 0.02, 0.25, 0.1, (1800.0, 9000.0));
            struck(&mut t, 0.0, 0.08, 0.1, &[(2900.0, 1.0, 0.05), (4300.0, 0.5, 0.03)]);
            struck(&mut t, 0.055, 0.9, 0.0, &[(74.0, 1.0, 0.4), (118.0, 0.7, 0.3), (196.0, 0.4, 0.2), (310.0, 0.22, 0.12), (520.0, 0.1, 0.08)]);
            burst(&mut t, 0.055, 0.09, 0.8, 0.0, (80.0, 1600.0));
            burst(&mut t, 0.09, 0.03, 0.15, 0.1, (1500.0, 8000.0));
            t.room(30.0, 0.9, 0.25);
        }
        "Knock" => {
            for k in 0..3 {
                let at = k as f32 * 0.23 + r.next() * 0.01;
                let g = r.between(0.8, 1.0);
                struck(&mut t, at, g * 0.7, 0.0, &[(182.0, 1.0, 0.12), (331.0, 0.6, 0.08), (540.0, 0.35, 0.06), (905.0, 0.2, 0.04)]);
                burst(&mut t, at, 0.018, g * 0.8, 0.0, (300.0, 4500.0));
            }
            t.room(25.0, 0.6, 0.18);
        }
        "Click" => {
            burst(&mut t, 0.0, 0.008, 1.0, 0.0, (1800.0, 14000.0));
            struck(&mut t, 0.001, 0.4, 0.0, &[(1900.0, 1.0, 0.02), (3300.0, 0.6, 0.012)]);
            burst(&mut t, 0.045, 0.006, 0.4, 0.0, (2500.0, 14000.0));
        }
        "Typing" => {
            let mut at = 0.02;
            while at < secs - 0.15 {
                let (g, p, k) = (r.between(0.45, 1.0), r.next() * 0.35, r.between(0.85, 1.2));
                burst(&mut t, at, 0.012, g * 0.7, p, (1600.0, 9000.0));
                struck(&mut t, at + 0.002, g * 0.5, p, &[(420.0 * k, 1.0, 0.035), (980.0 * k, 0.5, 0.02), (2100.0 * k, 0.3, 0.012)]);
                burst(&mut t, at + r.between(0.06, 0.09), 0.01, g * 0.25, p, (2200.0, 10000.0));
                at += if r.next() > 0.8 { r.between(0.25, 0.5) } else { r.between(0.09, 0.19) };
            }
            t.room(12.0, 0.25, 0.1);
        }
        "Pop" => {
            t.add(0.0, 0.1, 1.0, 0.0, |x, _| sine(glide(x, 280.0, 1150.0, 0.03)) * die(x, 0.09));
            burst(&mut t, 0.0, 0.01, 0.3, 0.0, (1000.0, 8000.0));
        }
        "Ding" => {
            struck(&mut t, 0.0, 0.5, 0.0, &[(1318.5, 1.0, 1.9), (1320.1, 0.6, 1.6), (2637.0, 0.35, 1.1), (3627.0, 0.18, 0.7), (5480.0, 0.1, 0.4), (7250.0, 0.05, 0.2)]);
            burst(&mut t, 0.0, 0.008, 0.12, 0.0, (3000.0, 14000.0));
            t.room(45.0, 1.4, 0.2);
        }
        "Success" => {
            for (k, n) in [72.0, 76.0, 79.0, 84.0].into_iter().enumerate() {
                let hz = crate::pitch::hz_of(n);
                let len = if k == 3 { 1.2 } else { 0.5 };
                struck(&mut t, k as f32 * 0.095, 0.35, (k as f32 - 1.5) * 0.2, &[(hz, 1.0, len), (hz * 2.0, 0.4, len * 0.6), (hz * 3.0, 0.15, len * 0.4), (hz * 1.003, 0.5, len)]);
            }
            t.room(40.0, 1.3, 0.22);
        }
        "Error" => {
            for (k, n) in [57.0, 51.0].into_iter().enumerate() {
                let hz = crate::pitch::hz_of(n);
                let mut lp = Biquad::low_pass(1800.0, 0.8);
                t.add(k as f32 * 0.2, if k == 0 { 0.17 } else { 0.38 }, 0.5, 0.0, |x, _| lp.one(0, (sine(x * hz) * 3.0).tanh() + 0.3 * (sine(x * hz * 1.01) * 3.0).tanh()) * (x / 0.005).min(1.0));
            }
        }
        "Beep" => t.add(0.0, secs, 0.7, 0.0, |x, _| sine(x * 1000.0)),
        "Glitch" => {
            let mut at = 0.0;
            while at < secs - 0.04 {
                let (len, hz, p) = (r.between(0.012, 0.07), r.between(80.0, 4200.0), r.next() * 0.8);
                let kind = r.between(0.0, 3.0) as u32;
                let hold = r.between(2.0, 40.0) as u64;
                t.add(at, len, r.between(0.3, 0.8), p, |x, i| match kind {
                    0 => sine(x * hz).signum() * 0.5,
                    1 => noise(i / hold),
                    _ => sine(x * hz * (1.0 + (sine(x * 90.0) * 3.0).round() * 0.3)),
                });
                at += len + if r.next() > 0.5 { r.between(0.0, 0.06) } else { 0.0 };
            }
        }
        "Laser" => {
            t.add(0.0, secs, 0.8, 0.0, |x, _| (sine(glide(x, 3400.0, 140.0, 0.06)) * 2.0).tanh() * die(x, secs));
            t.add(0.0, secs, 0.3, 0.0, |x, _| sine(glide(x, 5100.0, 90.0, 0.05)) * die(x, secs * 0.7));
            t.room(40.0, 0.9, 0.2);
        }
        "Power Up" => {
            for (k, n) in [60.0, 64.0, 67.0, 72.0, 76.0, 79.0, 84.0].into_iter().enumerate() {
                let hz = crate::pitch::hz_of(n);
                t.add(k as f32 * 0.06, if k == 6 { 0.3 } else { 0.07 }, 0.4, 0.0, |x, _| (sine(x * hz) + sine(x * hz * 3.0) / 3.0 + sine(x * hz * 5.0) / 5.0) * if k == 6 { die(x, 0.3) } else { 1.0 });
            }
        }
        "Heartbeat" => {
            let beat = 0.88;
            for k in 0..(secs / beat).round() as usize {
                for (d, g) in [(0.0, 1.0), (0.27, 0.7)] {
                    t.add(k as f32 * beat + d, 0.24, g, 0.0, |x, _| sine(glide(x, 82.0, 40.0, 0.03)) * die(x, 0.24) * (x / 0.006).min(1.0));
                    burst(&mut t, k as f32 * beat + d, 0.06, g * 0.5, 0.0, (40.0, 260.0));
                }
            }
        }
        "Clock" => {
            for k in 0..(secs * 2.0) as usize {
                let hi = if k % 2 == 0 { 1.0 } else { 0.84 };
                struck(&mut t, k as f32 * 0.5, 0.4, 0.0, &[(2150.0 * hi, 1.0, 0.03), (3380.0 * hi, 0.8, 0.022), (980.0 * hi, 0.6, 0.05), (5700.0 * hi, 0.3, 0.012)]);
                burst(&mut t, k as f32 * 0.5, 0.005, 0.5, 0.0, (2500.0, 14000.0));
            }
            t.room(20.0, 0.5, 0.15);
        }
        "Drum Roll" => {
            let end = secs - 1.6;
            let mut at = 0.0;
            while at < end {
                let g = (0.18 + 0.75 * (at / end).powi(2)) * r.between(0.8, 1.0);
                snare(&mut t, at, g, r.next() * 0.1);
                at += 1.0 / 27.0 + r.next() * 0.002;
            }
            kick(&mut t, end, 1.0);
            crash(&mut t, end, 0.9, 1.6);
            t.room(55.0, 1.4, 0.2);
        }
        "Applause" => {
            // Fifty people, each with their own hands and speed.
            for k in 0..50u32 {
                let (p, gap, hz, g) = (r.next(), r.between(0.19, 0.33), r.between(700.0, 2300.0), r.between(0.05, 0.3));
                let (from, to) = (r.between(0.0, 0.9), secs - r.between(0.1, 2.2));
                let mut at = from;
                while at < to {
                    let l = (hz * r.between(0.9, 1.1) * 0.6, hz * 2.4);
                    burst(&mut t, at, 0.03, g * r.between(0.6, 1.0), p, l);
                    at += gap * r.between(0.88, 1.12);
                }
                if k % 10 == 0 {
                    r = t.rng();
                }
            }
            t.room(75.0, 1.6, 0.35);
        }
        "Water Drop" => {
            t.add(0.0, 0.12, 0.9, 0.0, |x, _| sine(glide(x, 620.0, 1500.0, 0.045)) * die(x, 0.12));
            t.add(0.05, 0.18, 0.35, 0.1, |x, _| sine(glide(x, 1050.0, 2100.0, 0.06)) * die(x, 0.16));
            t.room(65.0, 1.6, 0.3);
        }
        "Splash" => {
            burst(&mut t, 0.0, 0.12, 0.9, 0.0, (100.0, 1200.0));
            let mut a = air(secs, w.seed + 2);
            a.sweep(Biquad::band_pass, 0.5, |x| 900.0 + 3200.0 * (-x * 3.0).exp());
            a.shape(|x| (x / 0.03).min(1.0) * die(x, secs * 0.8));
            t.mix(&a, 1.6);
            drops(&mut t, &mut r, 0.1, secs * 0.8, 40.0, 0.25);
            t.room(40.0, 0.9, 0.15);
        }
        "Footsteps" => {
            for k in 0..(secs / 0.53) as usize {
                let at = 0.03 + k as f32 * 0.53 + r.next() * 0.012;
                let (p, g) = (if k % 2 == 0 { -0.12 } else { 0.12 }, r.between(0.75, 1.0));
                // Heel, then sole.
                struck(&mut t, at, g * 0.7, p, &[(92.0, 1.0, 0.09), (170.0, 0.6, 0.06), (390.0, 0.25, 0.04)]);
                burst(&mut t, at, 0.02, g * 0.45, p, (500.0, 5000.0));
                burst(&mut t, at + 0.085, 0.05, g * 0.2, p, (300.0, 3500.0));
            }
            t.room(28.0, 0.8, 0.2);
        }
        _ => {
            // A record pulled back and forth under the needle.
            let place = move |x: f32| (x / secs * std::f32::consts::TAU * 1.5).sin() * 0.09 * (1.0 - x / secs * 0.5);
            let src = air(0.4, w.seed + 6);
            let mut was = 0.0;
            t.add(0.0, secs, 1.0, 0.0, |x, i| {
                let p = place(x) + 0.12;
                let v = ((p - was) * SR).abs().min(3.0);
                was = p;
                let k = p * SR;
                let s = |j: usize| src.x.get(j).map_or(0.0, |s| s[0]);
                let a = s(k as usize) * (1.0 - k.fract()) + s(k as usize + 1) * k.fract();
                (a * 1.6 + sine(p * 330.0) * 0.5 + sine(p * 415.0) * 0.4 + noise(i) * 0.08) * v.min(1.0)
            });
            t.filter(Biquad::high_pass(180.0, 0.7));
            t.filter(Biquad::low_pass(7500.0, 0.7));
            t.shape(|x| ((secs - x) / 0.03).clamp(0.0, 1.0));
        }
    }
    t.filter(Biquad::high_pass(24.0, 0.7));
    t.filter(Biquad::high_pass(12.0, 0.7));
    let end = t.x.len() as f32 / SR;
    t.shape(|x| ((end - x) / 0.004).clamp(0.0, 1.0));
    t.peak(-3.0)
}

fn drops(t: &mut Tape, r: &mut Rng, from: f32, to: f32, per_sec: f32, gain: f32) {
    let mut at = from;
    while at < to {
        let (hz, g) = (r.between(700.0, 4200.0), r.between(0.1, 1.0).powi(3) * gain);
        let len = r.between(0.01, 0.05);
        t.add(at, len, g, r.next(), |x, _| sine(glide(x, hz, hz * 1.5, 0.02)) * die(x, len));
        at += -r.between(0.001, 1.0).ln() / per_sec;
    }
}

// ---------------------------------------------------------------------------------
// Places

fn place(name: &str, secs: f32, w: &Wish) -> Vec<S> {
    let len = secs + ROUND;
    let seed = w.seed as u64 * 31 + 1;
    let mut t = Tape::new(len, w.seed);
    let mut r = t.rng();
    // How loud it is meant to be under a voice, in dB of its peak.
    let mut top = -14.0;
    let leaves = |t: &mut Tape, gain: f32, low: f32, high: f32| {
        let mut a = air(len, w.seed + 11);
        a.filter(Biquad::high_pass(low, 0.6));
        a.sweep(Biquad::low_pass, 0.6, |x| high * (0.4 + 0.9 * wander(x, 2.7, seed)));
        a.shape(|x| 0.25 + 0.9 * wander(x, 3.3, seed + 1) * (0.5 + 0.5 * wander(x, 0.9, seed + 2)));
        t.mix(&a, gain);
    };
    match name {
        "Park" => {
            leaves(&mut t, 0.35, 150.0, 2600.0);
            // Birds, each with a song of its own that it sings again and again.
            for b in 0..6 {
                let (hz, p, g, far) = (r.between(2300.0, 5200.0), r.next() * 0.9, r.between(0.03, 0.16), r.between(0.0, 1.0));
                let song: Vec<(f32, f32, f32, f32)> = (0..r.between(2.0, 7.0) as usize).map(|_| (r.between(0.05, 0.16), r.between(0.8, 1.35), r.between(0.75, 1.4), r.between(0.03, 0.12))).collect();
                let mut at = r.between(0.0, 5.0) + b as f32 * 0.4;
                while at < len {
                    let mut x0 = at;
                    for (l, a, z, gap) in &song {
                        let (a, z) = (hz * a, hz * z);
                        let trill = if b % 3 == 0 { 28.0 } else { 0.0 };
                        t.add(x0, *l, g * (1.0 - far * 0.5), p, |x, _| {
                            let u = x / l;
                            let ph = a * x + (z - a) * x * u * 0.5;
                            sine(ph + trill * 0.1 * sine(x * 30.0)) * (u * std::f32::consts::PI).sin().powi(2)
                        });
                        x0 += l + gap;
                    }
                    at = x0 + r.between(1.2, 7.0);
                }
            }
            t.room(90.0, 1.6, 0.25);
            top = -16.0;
        }
        "Street" => {
            let mut a = air(len, w.seed + 21);
            a.filter(Biquad::low_pass(500.0, 0.6));
            a.shape(|x| 0.5 + 0.5 * wander(x, 4.0, seed));
            t.mix(&a, 0.7);
            // Cars: tires and engine, coming and going past.
            let mut at = r.between(0.0, 2.0);
            while at < len - 1.0 {
                let (dur, dir, g, hz) = (r.between(4.0, 8.0), r.next().signum(), r.between(0.3, 1.0), r.between(38.0, 75.0));
                let mut c = Tape::new(dur, (at * 100.0) as u32 + w.seed);
                let mut tire = air(dur, (at * 77.0) as u32 + 5);
                let near = move |x: f32| 1.0 / (1.0 + ((x - dur / 2.0) / (dur * 0.11)).powi(2));
                tire.filter(Biquad::high_pass(180.0, 0.6));
                tire.sweep(Biquad::low_pass, 0.6, |x| 700.0 + 2600.0 * near(x));
                c.mix(&tire, 1.0);
                let mut ph = 0.0;
                c.add(0.0, dur, 0.35, 0.0, |x, _| {
                    // Lower once it has passed.
                    ph += hz * (1.0 - 0.06 * ((x - dur / 2.0) / 0.4).tanh()) / SR;
                    (1..6).map(|h| sine(ph * h as f32) / h as f32).sum::<f32>() * 0.4
                });
                c.shape(near);
                c.x.iter_mut().enumerate().for_each(|(i, s)| {
                    let p = dir * ((i as f32 / SR - dur / 2.0) / (dur * 0.12)).tanh() * 0.8;
                    *s = [s[0] * (1.0 - p).min(1.0), s[1] * (1.0 + p).min(1.0)];
                });
                let from = (at * SR) as usize;
                for (i, s) in c.x.iter().enumerate() {
                    if let Some(o) = t.x.get_mut(from + i) {
                        *o = [o[0] + s[0] * g, o[1] + s[1] * g];
                    }
                }
                at += r.between(1.5, 6.0);
            }
            t.room(80.0, 1.2, 0.18);
        }
        "Rain on Glass" | "Storm" => {
            let storm = name == "Storm";
            let mut a = air(len, w.seed + 31);
            a.filter(Biquad::high_pass(if storm { 250.0 } else { 500.0 }, 0.5));
            a.filter(Biquad::high_shelf(5000.0, 3.0));
            a.shape(|x| 0.75 + 0.35 * wander(x, 2.5, seed));
            t.mix(&a, 0.35);
            // Single drops on top, some of them near.
            let mut at = 0.0;
            while at < len {
                let g = r.between(0.0, 1.0).powi(4);
                let (lo, p, l) = (r.between(900.0, 3000.0), r.next(), r.between(0.004, 0.016));
                burst(&mut t, at, l, 0.05 + g * 0.5, p, (lo, lo * 3.5));
                if g > 0.55 && !storm {
                    struck(&mut t, at, g * 0.09, p, &[(r.between(1100.0, 1900.0), 1.0, 0.03), (r.between(2500.0, 3800.0), 0.5, 0.02)]);
                }
                at += -r.between(0.001, 1.0).ln() / 90.0;
            }
            if storm {
                leaves(&mut t, 0.6, 60.0, 700.0);
                let i = named("Thunder").expect("it is there");
                for at in [len * 0.18, len * 0.62] {
                    let th = effect(ITEMS[i].name, r.between(6.0, 9.0), &Wish { seed: (at * 10.0) as u32, ..*w });
                    let from = (at * SR) as usize;
                    for (i, s) in th.iter().enumerate() {
                        if let Some(o) = t.x.get_mut(from + i) {
                            *o = [o[0] + s[0] * 0.9, o[1] + s[1] * 0.9];
                        }
                    }
                }
            } else {
                t.filter(Biquad::low_pass(7000.0, 0.6));
            }
            t.room(40.0, 0.8, 0.15);
        }
        "Coffee Shop" => {
            // People talking all over the room: no words, only how speech moves.
            for k in 0..14u32 {
                let (f0, p, g, size) = (if k % 2 == 0 { r.between(95.0, 135.0) } else { r.between(170.0, 235.0) }, r.next() * 0.9, r.between(0.12, 0.5), if k % 2 == 0 { 1.0 } else { 1.17 });
                let me = seed * 100 + k as u64;
                let mut f = [(600.0, 6.0), (1500.0, 9.0), (2600.0, 10.0)].map(|(hz, q)| Biquad::band_pass(hz * size, q));
                let mut ph = 0.0;
                t.add(0.0, len, g, p, |x, i| {
                    let i = i as usize;
                    if i % 64 == 0 {
                        // A new vowel at every syllable.
                        let v = |lo: f32, hi: f32, n: u64| lo + (hi - lo) * wander(x, 0.13, me * 10 + n);
                        f[0].retune(Biquad::band_pass(v(300.0, 800.0, 1) * size, 5.0));
                        f[1].retune(Biquad::band_pass(v(900.0, 2200.0, 2) * size, 8.0));
                        f[2].retune(Biquad::band_pass(v(2300.0, 3000.0, 3) * size, 9.0));
                    }
                    let hz = f0 * (0.85 + 0.35 * wander(x, 0.45, me + 50)) * (1.0 + 0.1 * wander(x, 2.2, me + 51));
                    ph += hz / SR;
                    ph -= ph.floor();
                    let pulse = if ph < 0.4 { (ph / 0.4 * std::f32::consts::PI).sin() - 0.25 } else { -0.25 };
                    let talks = ((wander(x, 2.4, me + 52) - 0.42) * 8.0).clamp(0.0, 1.0);
                    let syllable = wander(x, 0.14, me + 53).powf(1.5);
                    let src = pulse * 0.8 + noise(i as u64) * 0.12;
                    (f[0].one(0, src) + 0.6 * f[1].one(0, src) + 0.35 * f[2].one(0, src)) * talks * syllable
                });
            }
            t.filter(Biquad::low_pass(4200.0, 0.6));
            // Cups and spoons.
            let mut at = 1.0;
            while at < len - 1.0 {
                let (hz, p, g) = (r.between(2100.0, 4600.0), r.next(), r.between(0.02, 0.09));
                struck(&mut t, at, g, p, &[(hz, 1.0, 0.18), (hz * 1.53, 0.6, 0.12), (hz * 2.31, 0.3, 0.08)]);
                at += if r.next() > 0.4 { 0.12 } else { r.between(1.0, 4.0) };
            }
            let mut a = air(len, w.seed + 41);
            a.filter(Biquad::low_pass(900.0, 0.6));
            t.mix(&a, 0.05);
            t.room(55.0, 0.9, 0.4);
        }
        "Empty Room" => {
            let mut a = air(len, w.seed + 51);
            a.filter(Biquad::low_pass(700.0, 0.5));
            a.filter(Biquad::high_pass(35.0, 0.7));
            t.mix(&a, 0.8);
            let mut b = air(len, w.seed + 52);
            b.filter(Biquad::high_pass(700.0, 0.5));
            t.mix(&b, 0.05);
            top = -48.0;
        }
        "Sea" => {
            for k in 0..3u64 {
                let mut a = air(len, w.seed + 61 + k as u32);
                let per = 7.0 + k as f32 * 2.3;
                // A wave grows, breaks and runs out.
                let wave = move |x: f32| {
                    let u = ((x + k as f32 * 2.9) / per).fract();
                    let g = 0.6 + 0.4 * noise(((x + k as f32 * 2.9) / per) as u64 * 3 + k + seed);
                    g * if u < 0.42 { (u / 0.42).powi(3) } else { (-(u - 0.42) * 4.5).exp() * (1.0 - u) / 0.58 }
                };
                a.sweep(Biquad::low_pass, 0.6, move |x| 250.0 + 5200.0 * wave(x));
                a.shape(move |x| 0.05 + wave(x));
                let p = (k as f32 - 1.0) * 0.45;
                a.x.iter_mut().for_each(|s| *s = [s[0] * (1.0 - p).min(1.0), s[1] * (1.0 + p).min(1.0)]);
                t.mix(&a, 1.0);
            }
            t.filter(Biquad::high_pass(45.0, 0.7));
            top = -12.0;
        }
        "Wind" => {
            leaves(&mut t, 0.8, 50.0, 900.0);
            // It howls a little around a corner.
            let mut a = air(len, w.seed + 71);
            a.sweep(Biquad::band_pass, 7.0, |x| 320.0 + 480.0 * wander(x, 1.9, seed + 5));
            a.shape(|x| wander(x, 2.6, seed + 6).powi(2));
            t.mix(&a, 0.9);
        }
        "Fire" => {
            let mut a = air(len, w.seed + 81);
            a.filter(Biquad::low_pass(420.0, 0.6));
            a.shape(|x| 0.5 + 0.7 * wander(x, 0.3, seed) * wander(x, 1.7, seed + 1));
            t.mix(&a, 0.8);
            let mut at = 0.0;
            while at < len {
                let g = r.between(0.0, 1.0).powi(5);
                let lo = r.between(500.0, 3500.0);
                burst(&mut t, at, r.between(0.002, 0.02), 0.03 + g * 0.9, r.next() * 0.6, (lo, lo * 4.0));
                at += -r.between(0.001, 1.0).ln() / if wander(at, 1.3, seed + 3) > 0.6 { 45.0 } else { 12.0 };
            }
        }
        _ => {
            leaves(&mut t, 0.12, 120.0, 900.0);
            // Crickets: short rows of chirps, never quite together.
            for k in 0..7u32 {
                let (hz, p, g, per) = (r.between(3900.0, 5200.0), r.next(), r.between(0.03, 0.14), r.between(0.45, 0.85));
                let me = seed + k as u64 * 13;
                let from = r.between(0.0, per);
                t.add(0.0, len, g, p, |x, _| {
                    let u = ((x + from) % per) / 0.022;
                    let on = if u < 4.0 { ((u.fract()) * std::f32::consts::PI).sin().powi(2) } else { 0.0 };
                    sine(x * hz) * on * (0.4 + 0.6 * wander(x, 5.0, me))
                });
            }
            t.room(90.0, 1.2, 0.2);
            top = -20.0;
        }
    }
    round(t, secs).peak(top)
}

// ---------------------------------------------------------------------------------
// Music

fn kick(t: &mut Tape, at: f32, g: f32) {
    t.add(at, 0.32, g, 0.0, |x, _| (sine(glide(x, 155.0, 47.0, 0.022)) * 1.4).tanh() * die(x, 0.36));
    burst(t, at, 0.006, g * 0.25, 0.0, (1500.0, 9000.0));
}

fn snare(t: &mut Tape, at: f32, g: f32, pan: f32) {
    t.add(at, 0.14, g * 0.4, pan, |x, _| (sine(glide(x, 260.0, 185.0, 0.02)) + 0.5 * sine(x * 331.0)) * die(x, 0.13));
    burst(t, at, 0.19, g * 0.7, pan, (1100.0, 9500.0));
}

fn hat(t: &mut Tape, at: f32, g: f32, open: bool) {
    let mut hp = Biquad::high_pass(7200.0, 0.8);
    let len = if open { 0.26 } else { 0.055 };
    t.add(at, len, g * 0.35, 0.25, |x, i| hp.one(0, noise(i) * 0.7 + [317.0f32, 421.0, 538.0, 799.0].iter().map(|h| (x * h * 9.7).fract() - 0.5).sum::<f32>() * 0.25) * die(x, len));
}

fn crash(t: &mut Tape, at: f32, g: f32, secs: f32) {
    burst(t, at, secs, g * 0.5, -0.2, (3500.0, 15000.0));
    burst(t, at, secs * 0.5, g * 0.3, 0.2, (1500.0, 7000.0));
}

fn shaker(t: &mut Tape, at: f32, g: f32) {
    let mut bp = Biquad::band_pass(7600.0, 1.2);
    t.add(at, 0.06, g * 0.5, -0.35, |x, i| bp.one(0, noise(i)) * (x / 0.02).min(1.0) * die(x, 0.07));
}

/// An electric piano (two operators, as in the DX7's).
fn keys(t: &mut Tape, at: f32, note: f32, len: f32, g: f32, pan: f32) {
    let hz = crate::pitch::hz_of(note);
    let ring = (len + 0.25).max(0.4);
    t.add(at, ring, g * 0.34, pan, |x, _| {
        let bite = 1.5 * g * (-x * 5.0).exp() + 0.25;
        let tine = sine(x * hz * 14.0) * 0.09 * (-x * 18.0).exp();
        let up = if x > len { (-(x - len) * 14.0).exp() } else { 1.0 };
        (sine(x * hz + bite * sine(x * hz) / TAU) + 0.35 * sine(x * hz * 1.003) + tine) * die(x, 4.2 * (60.0 / note).powi(2)) * up
    });
}

/// A plucked string (Karplus and Strong's).
fn string(t: &mut Tape, at: f32, note: f32, len: f32, g: f32, pan: f32, bright: f32) {
    let hz = crate::pitch::hz_of(note);
    let per = SR / hz - 0.5;
    let n = per as usize;
    let frac = per - n as f32;
    let mut d: Vec<f32> = Vec::with_capacity(n + 2);
    let mut lp = 0.0;
    let seed = (at * 4801.0) as u64 + note as u64 * 977;
    for i in 0..n + 2 {
        lp += (noise(seed + i as u64) - lp) * (0.25 + 0.6 * bright);
        d.push(lp);
    }
    // Plucked a fifth of the way along.
    let comb: Vec<f32> = (0..n + 2).map(|i| d[i] - 0.7 * d[(i + n / 5) % (n + 2)]).collect();
    d = comb;
    let mut w = 0;
    let keep = 0.5f32.powf(1.0 / (hz * (0.5 + 1.4 * (62.0 - note).max(0.0) / 24.0 + 0.4)));
    let mut was = 0.0;
    let (mut b1, mut b2) = (Biquad::peak(210.0, 1.4, 5.0), Biquad::peak(430.0, 2.0, 3.0));
    t.add(at, len + 0.3, g * 0.75, pan, |x, _| {
        let m = d.len();
        let (a, b) = (d[w], d[(w + 1) % m]);
        let out = a + (b - a) * (1.0 - frac);
        let y = (out * (0.5 + 0.35 * bright) + was * (0.5 - 0.35 * bright)) * keep;
        was = out;
        d[w] = y;
        w = (w + 1) % m;
        let v = b2.one(0, b1.one(0, out));
        v * if x > len { (-(x - len) * 18.0).exp() } else { 1.0 }
    });
}

/// Three strings a little apart, filtered: a soft, wide chord.
fn pad(t: &mut Tape, at: f32, note: f32, len: f32, g: f32, open: f32) {
    for (k, cents) in [-9.0f32, 0.0, 8.0].into_iter().enumerate() {
        let hz = crate::pitch::hz_of(note + cents / 100.0);
        let mut lp = Biquad::low_pass(500.0, 0.7);
        let mut ph = 0.31 * k as f32;
        let mut n = 0u32;
        t.add(at, len + 1.2, g * 0.09, (k as f32 - 1.0) * 0.75, |x, _| {
            if n.is_multiple_of(64) {
                lp.retune(Biquad::low_pass((300.0 + open * 1500.0 * (0.6 + 0.4 * sine(x * 0.13 + k as f32 * 0.2))).max(120.0), 0.7));
            }
            n += 1;
            ph += hz / SR;
            ph -= ph.floor();
            // Its corner rounded, so nothing folds back.
            let e = hz / SR;
            let fix = if ph < e { let u = ph / e; u + u - u * u - 1.0 } else if ph > 1.0 - e { let u = (ph - 1.0) / e; u * u + u + u + 1.0 } else { 0.0 };
            let env = (x / 0.5).min(1.0) * if x > len { (-(x - len) * 3.2).exp() } else { 1.0 };
            lp.one(0, 2.0 * ph - 1.0 - fix) * env
        });
    }
}

fn bass(t: &mut Tape, at: f32, note: f32, len: f32, g: f32, bite: f32) {
    let hz = crate::pitch::hz_of(note);
    t.add(at, len + 0.06, g * 0.55, 0.0, |x, _| {
        let h = sine(x * hz) + 0.45 * bite * sine(x * hz * 2.0) * (-x * 5.0).exp() + 0.3 * bite * sine(x * hz * 3.0) * (-x * 9.0).exp() + 0.12 * sine(x * hz * 2.0);
        (h * 1.3).tanh() * (x / 0.004).min(1.0) * die(x, 5.0) * if x > len { (-(x - len) * 60.0).exp() } else { 1.0 }
    });
}

fn bell(t: &mut Tape, at: f32, note: f32, g: f32, pan: f32) {
    let hz = crate::pitch::hz_of(note);
    struck(t, at, g * 0.2, pan, &[(hz, 1.0, 1.8), (hz * 2.0, 0.35, 1.0), (hz * 3.01, 0.2, 0.6), (hz * 4.2, 0.1, 0.35), (hz * 1.002, 0.6, 1.7)]);
}

/// A song in a few numbers.
struct Song {
    tempo: f32,
    /// Its first note (MIDI) and the chords of its two parts: steps of the scale.
    key: f32,
    minor: bool,
    chords: [[u8; 4]; 2],
    /// How late the notes between the beats come.
    swing: f32,
    /// A tune over eight bars: (beat, step of the scale, beats long), for each part.
    tune: [&'static [(f32, i32, f32)]; 2],
}

const SONGS: [Song; 5] = [
    Song {
        tempo: 92.0,
        key: 60.0,
        minor: false,
        chords: [[0, 4, 5, 3], [3, 0, 1, 4]],
        swing: 0.04,
        tune: [&[(0.0, 4, 1.5), (1.5, 2, 0.5), (2.0, 1, 2.0), (4.5, 1, 0.5), (5.0, 2, 1.0), (6.0, 4, 2.0), (8.0, 5, 1.5), (9.5, 4, 0.5), (10.0, 2, 2.0), (12.5, 0, 0.5), (13.0, 1, 1.0), (14.0, 2, 2.0)], &[(0.0, 7, 1.0), (1.0, 5, 1.0), (2.0, 4, 2.0), (4.0, 4, 1.0), (5.0, 2, 1.0), (6.0, 0, 2.0), (8.0, 3, 1.5), (9.5, 4, 0.5), (10.0, 5, 2.0), (12.0, 6, 1.0), (13.0, 5, 1.0), (14.0, 4, 2.0)]],
    },
    Song {
        tempo: 104.0,
        key: 57.0,
        minor: true,
        chords: [[0, 3, 0, 4], [5, 6, 0, 0]],
        swing: 0.09,
        tune: [&[(0.5, 4, 0.5), (1.0, 6, 0.5), (1.5, 7, 1.0), (3.5, 6, 0.5), (4.0, 4, 1.0), (5.5, 3, 0.5), (6.0, 2, 1.5), (8.5, 4, 0.5), (9.0, 6, 0.5), (9.5, 7, 0.5), (10.5, 9, 1.0), (12.0, 7, 1.0), (13.5, 6, 0.5), (14.0, 4, 1.5)], &[(0.0, 9, 1.0), (1.5, 7, 0.5), (2.0, 9, 1.5), (4.0, 10, 1.0), (5.5, 9, 0.5), (6.0, 7, 1.5), (8.0, 7, 0.5), (8.5, 6, 0.5), (9.0, 4, 1.0), (10.5, 6, 0.5), (11.0, 7, 3.0)]],
    },
    Song {
        tempo: 118.0,
        key: 62.0,
        minor: false,
        chords: [[0, 4, 5, 3], [3, 4, 0, 5]],
        swing: 0.0,
        tune: [&[(0.0, 4, 0.5), (0.5, 4, 0.5), (1.0, 5, 0.5), (1.5, 7, 1.0), (3.0, 7, 0.5), (3.5, 5, 0.5), (4.0, 4, 1.0), (5.5, 1, 0.5), (6.0, 2, 1.5), (8.0, 4, 0.5), (8.5, 4, 0.5), (9.0, 5, 0.5), (9.5, 7, 1.0), (11.0, 9, 1.0), (12.0, 7, 1.0), (13.5, 5, 0.5), (14.0, 4, 1.5)], &[(0.0, 7, 1.5), (1.5, 5, 0.5), (2.0, 3, 1.0), (3.0, 5, 1.0), (4.0, 6, 1.5), (5.5, 5, 0.5), (6.0, 4, 2.0), (8.0, 9, 1.5), (9.5, 7, 0.5), (10.0, 4, 1.0), (11.0, 5, 1.0), (12.0, 7, 3.0)]],
    },
    Song {
        tempo: 68.0,
        key: 53.0,
        minor: false,
        chords: [[0, 5, 3, 4], [1, 3, 0, 4]],
        swing: 0.0,
        tune: [&[(0.0, 9, 3.0), (4.0, 7, 3.0), (8.0, 5, 2.0), (10.0, 7, 2.0), (12.0, 8, 4.0)], &[(0.0, 10, 2.0), (2.0, 8, 2.0), (4.0, 7, 4.0), (8.0, 9, 3.0), (12.0, 8, 4.0)]],
    },
    Song {
        tempo: 128.0,
        key: 50.0,
        minor: true,
        chords: [[0, 5, 2, 6], [5, 6, 0, 4]],
        swing: 0.0,
        tune: [&[(0.0, 7, 3.0), (3.0, 8, 1.0), (4.0, 9, 3.0), (7.0, 8, 1.0), (8.0, 11, 3.0), (11.0, 9, 1.0), (12.0, 8, 4.0)], &[(0.0, 12, 2.0), (2.0, 11, 2.0), (4.0, 13, 2.0), (6.0, 11, 2.0), (8.0, 14, 3.0), (11.0, 12, 1.0), (12.0, 11, 4.0)]],
    },
];

/// Bars: a quiet start, the first part, all of it, the second part, all of it, the end.
const PARTS: [(usize, usize, u8); 6] = [(4, 0, 0), (8, 0, 1), (4, 1, 1), (4, 0, 2), (4, 1, 2), (4, 0, 3)];

fn music(at: usize, secs: f32, w: &Wish) -> Vec<S> {
    let s = &SONGS[at.min(4)];
    let beat = 60.0 / s.tempo;
    let bar = beat * 4.0;
    let long = secs + 0.1;
    let mut dry = Tape::new(long + 3.0, 1);
    let mut wet = Tape::new(long + 3.0, 2);
    let mut low = Tape::new(long + 3.0, 3);
    let mut r = Rng(w.seed as u64 * 977 + at as u64);
    let scale: [f32; 7] = if s.minor { [0.0, 2.0, 3.0, 5.0, 7.0, 8.0, 10.0] } else { [0.0, 2.0, 4.0, 5.0, 7.0, 9.0, 11.0] };
    let key = s.key + w.pitch.round();
    let note = |step: i32| key + scale[step.rem_euclid(7) as usize] + 12.0 * step.div_euclid(7) as f32;
    // The parts, again and again until it is long enough; it ends as it should.
    let bars = ((secs / bar).round() as usize).max(4);
    let mut plan: Vec<(usize, usize, u8, usize)> = Vec::new();
    for (n, p, l) in PARTS.iter().take(5) {
        plan.extend((0..*n).map(|b| (b, *p, *l, *n)));
    }
    while plan.len() < bars {
        for (n, p, l) in &PARTS[1..5] {
            plan.extend((0..*n).map(|b| (b, *p, *l, *n)));
        }
    }
    plan.truncate(bars.saturating_sub(4));
    plan.extend((0..bars.min(4)).map(|b| (b, 0, 3, 4)));
    for (k, (b, part, loud, of)) in plan.iter().copied().enumerate() {
        let t0 = k as f32 * bar;
        let last = k + 1 == plan.len();
        let root = s.chords[part][b % 4] as i32;
        // The nearest way from chord to chord: no jumps.
        let chord: Vec<f32> = [0, 2, 4, 6]
            .iter()
            .take(if at == 1 || at == 3 { 4 } else { 3 })
            .map(|i| {
                let n = note(root + i);
                let mid = key + 5.0;
                n - 12.0 * ((n - mid) / 12.0).round()
            })
            .collect();
        let low_note = { let n = note(root); n - 12.0 * ((n - 40.0) / 12.0).round() };
        let time = |x: f32| t0 + (x + if (x * 2.0).round() as i32 % 2 == 1 { s.swing } else { 0.0 }) * beat;
        let human = r.next() * 0.004;
        if last {
            // One chord to end on.
            for (i, n) in chord.iter().enumerate() {
                keys(&mut wet, t0 + i as f32 * 0.02, *n, bar, 0.8, (i as f32 - 1.0) * 0.25);
                pad(&mut wet, t0, *n, bar * 0.6, 0.8, 0.4);
            }
            bass(&mut low, t0, low_note, bar * 0.8, 0.9, 0.4);
            if at == 4 {
                kick(&mut dry, t0, 1.0);
                crash(&mut wet, t0, 0.8, 2.6);
            }
            continue;
        }
        let v = |r: &mut Rng, g: f32| g * r.between(0.86, 1.0);
        match at {
            0 => {
                // Fingers over the strings, and soft keys.
                for i in 0..8 {
                    let n = [0, 2, 1, 2, 0, 2, 1, 2][i];
                    let up = if i == 3 || i == 6 { 12.0 } else { 0.0 };
                    let n = if i == 0 { low_note + 12.0 } else { chord[n] + up };
                    string(&mut wet, time(i as f32 / 2.0) + human, n, beat * 1.4, v(&mut r, 0.62), -0.35, 0.45);
                }
                if loud > 0 {
                    chord.iter().enumerate().for_each(|(i, n)| keys(&mut wet, time(0.0) + i as f32 * 0.012, *n + 12.0, bar * 0.9, v(&mut r, 0.42), 0.35));
                    bass(&mut low, time(0.0), low_note, beat * 2.4, 0.7, 0.3);
                    bass(&mut low, time(2.5), low_note, beat * 1.3, 0.55, 0.3);
                }
                if loud > 1 {
                    chord.iter().for_each(|n| pad(&mut wet, t0, *n, bar * 0.95, 0.75, 0.5));
                    kick(&mut dry, time(0.0), 0.5);
                    kick(&mut dry, time(2.5), 0.4);
                    for i in 0..8 { shaker(&mut dry, time(i as f32 / 2.0), if i % 2 == 1 { 0.45 } else { 0.22 }); }
                    snare(&mut wet, time(1.0), 0.16, 0.0);
                    snare(&mut wet, time(3.0), 0.18, 0.0);
                }
            }
            1 => {
                for (x, l) in [(0.0, 0.7), (1.5, 0.4), (2.75, 0.5)] {
                    chord.iter().for_each(|n| keys(&mut wet, time(x) + human, *n, beat * l, v(&mut r, 0.55), 0.3));
                }
                if loud > 0 {
                    for (x, o, l) in [(0.0, 0.0, 0.6), (0.75, 0.0, 0.2), (1.5, 12.0, 0.4), (2.5, 7.0, 0.4), (3.0, 10.0, 0.4), (3.5, 12.0, 0.3)] {
                        bass(&mut low, time(x), low_note + o, beat * l, v(&mut r, 0.85), 0.9);
                    }
                    kick(&mut dry, time(0.0), 0.9);
                    kick(&mut dry, time(1.75), 0.6);
                    kick(&mut dry, time(2.5), 0.8);
                    snare(&mut dry, time(1.0), 0.62, 0.0);
                    snare(&mut dry, time(3.0), 0.66, 0.0);
                    for i in 0..8 { hat(&mut dry, time(i as f32 / 2.0), if i % 2 == 0 { 0.6 } else { 0.4 } * r.between(0.8, 1.0), i == 7); }
                }
                if loud > 1 {
                    chord.iter().for_each(|n| pad(&mut wet, t0, *n + 12.0, bar * 0.9, 0.5, 0.7));
                    for x in [0.75, 2.25, 3.75] { string(&mut wet, time(x), chord[1] + 12.0, beat * 0.3, 0.4, -0.5, 0.8); }
                }
            }
            2 => {
                for i in 0..8 {
                    let down = i % 2 == 0;
                    // A strummed little guitar.
                    chord.iter().enumerate().for_each(|(j, n)| {
                        let j = if down { j } else { 2 - j };
                        string(&mut wet, time(i as f32 / 2.0) + j as f32 * 0.009, n + 12.0, beat * 0.45, v(&mut r, if down { 0.45 } else { 0.3 }), -0.3, 0.75);
                    });
                }
                if loud > 0 {
                    for x in 0..4 { kick(&mut dry, time(x as f32), 0.75); }
                    for (x, o) in [(0.0, 0.0), (1.0, 7.0), (2.0, 0.0), (3.0, 7.0)] { bass(&mut low, time(x), low_note + o, beat * 0.6, 0.8, 0.6); }
                    for i in 0..8 { shaker(&mut dry, time(i as f32 / 2.0), if i % 2 == 1 { 0.6 } else { 0.3 }); }
                }
                if loud > 1 {
                    // Claps.
                    for x in [1.0, 3.0] { for d in [0.0, 0.011, 0.023] { burst(&mut wet, time(x) + d, if d > 0.02 { 0.14 } else { 0.012 }, 0.42, 0.0, (900.0, 6500.0)); } }
                    chord.iter().for_each(|n| pad(&mut wet, t0, *n, bar * 0.95, 0.6, 0.9));
                }
            }
            3 => {
                chord.iter().for_each(|n| pad(&mut wet, t0, *n, bar, 1.2, 0.35));
                chord.iter().enumerate().for_each(|(i, n)| keys(&mut wet, time(i as f32) + human, *n + 12.0, beat * 3.0, v(&mut r, 0.38), (i as f32 - 1.5) * 0.35));
                if loud > 0 { bass(&mut low, t0, low_note, bar * 0.95, 0.6, 0.1); }
                if loud > 1 { for i in [1.5, 3.5] { bell(&mut wet, time(i), chord[2] + 24.0, 0.3, r.next() * 0.6); } }
            }
            _ => {
                // Strings that drive, low drums and a wide top.
                for i in 0..16 {
                    let g = if i % 4 == 0 { 0.8 } else if i % 2 == 0 { 0.5 } else { 0.38 };
                    let n = low_note + 12.0 + if i % 8 == 6 { 7.0 } else { 0.0 };
                    string(&mut wet, t0 + i as f32 * beat / 4.0, n, beat * 0.2, v(&mut r, g), if i % 2 == 0 { -0.4 } else { 0.4 }, 0.6);
                }
                chord.iter().for_each(|n| pad(&mut wet, t0, *n + if loud > 1 { 12.0 } else { 0.0 }, bar * 0.98, if loud > 1 { 1.1 } else { 0.8 }, if loud > 1 { 1.4 } else { 0.5 }));
                if loud > 0 {
                    bass(&mut low, t0, low_note, bar * 0.95, 0.9, 0.7);
                    for x in [0.0, 1.5, 3.0] { kick(&mut wet, time(x), 0.8); }
                }
                if loud > 1 {
                    for x in 0..4 { kick(&mut dry, time(x as f32), 0.9); }
                    snare(&mut wet, time(1.0), 0.6, 0.0);
                    snare(&mut wet, time(3.0), 0.65, 0.0);
                    for i in 0..8 { hat(&mut dry, time(i as f32 / 2.0), if i % 2 == 1 { 0.7 } else { 0.35 }, i % 2 == 1); }
                    if b == 0 { crash(&mut wet, t0, 0.7, 2.2); }
                }
                // Into the next part.
                if b + 1 == of && loud > 0 {
                    for i in 8..16 { snare(&mut wet, t0 + i as f32 * beat / 4.0, 0.12 + 0.05 * (i - 8) as f32, 0.0); }
                }
            }
        }
        // The tune: over the full parts, and the second half of the first.
        if loud > 1 || loud == 1 && b >= of / 2 {
            for (x, step, l) in s.tune[part].iter().filter(|n| (n.0 / 4.0) as usize == b % 4) {
                let (at_, n, len) = (time(x % 4.0) + human, note(*step), l * beat * 0.92);
                match at {
                    0 => keys(&mut wet, at_, n + 12.0, len, v(&mut r, 0.62), 0.05),
                    1 => bell(&mut wet, at_, n + 12.0, v(&mut r, 0.5), 0.1),
                    2 => {
                        bell(&mut wet, at_, n + 12.0, v(&mut r, 0.55), 0.15);
                        string(&mut wet, at_, n, len, 0.4, 0.2, 0.9);
                    }
                    3 => bell(&mut wet, at_, n + 12.0, v(&mut r, 0.6), 0.0),
                    _ => {
                        pad(&mut wet, at_, n + 12.0, len, 1.6, 2.2);
                        pad(&mut wet, at_, n, len, 1.0, 1.2);
                    }
                }
            }
        }
    }
    wet.filter(Biquad::high_pass(70.0, 0.7));
    let (size, len, mix) = [(45.0, 1.4, 0.2), (30.0, 0.9, 0.13), (35.0, 1.0, 0.15), (85.0, 3.6, 0.38), (75.0, 2.2, 0.24)][at.min(4)];
    wet.room(size, len, mix);
    dry.mix(&wet, 1.0);
    dry.mix(&low, 0.8);
    dry.filter(Biquad::high_pass(28.0, 0.7));
    dry.filter(Biquad::high_shelf(7000.0, 1.5));
    // Held together, then as loud as finished music.
    let mut out = Tape { x: dry.peak(-6.0), r: 0 };
    out.run(&mut *make(1, &[-18.0, 2.0, 20.0, 200.0, 8.0, 2.0], Around::default()));
    out.x.truncate((secs * SR) as usize);
    let fade = (bar * 0.5).min(secs * 0.2);
    out.shape(|x| ((secs - x) / fade).clamp(0.0, 1.0));
    let mut m = crate::measure::Meter::default();
    m.hear(&out.x);
    let g = amp(-15.0 - m.done().lufs);
    out.x.iter_mut().for_each(|s| *s = [s[0] * g, s[1] * g]);
    out.run(&mut Limiter::at(-1.0));
    out.x
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::db;
    use crate::measure::{Meter, beats};

    #[test]
    fn a_description_finds_the_sound() {
        for (text, name) in [("a door slams shut", "Door"), ("rain on a window", "Rain on Glass"), ("birds in a forest", "Park"), ("happy summer music", "Paper Planes"), ("camera shutter", "Camera"), ("people clapping", "Applause"), ("the sea", "Sea")] {
            assert_eq!(ITEMS[asked(text).unwrap().0].name, name, "{text}");
        }
        let (i, w) = asked("a deep whoosh far away for 3 seconds").unwrap();
        assert_eq!((ITEMS[i].name, w.secs), ("Whoosh", 3.0));
        assert!(w.pitch < 0.0 && w.far > 0.0);
        assert_eq!(asked("tone at 1 khz").unwrap().1.hz, 1000.0);
        assert!(asked("qwerty").is_none());
    }

    /// Every sound: as long as it says, heard, never too loud, no clicks at its ends.
    #[test]
    fn every_sound_can_be_made() {
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|sc| {
            for _ in 0..6 {
                sc.spawn(|| {
                    while let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                        && i < ITEMS.len()
                    {
                        let it = &ITEMS[i];
                        let t = std::time::Instant::now();
                        let x = render(i, &Wish::default());
                        let took = t.elapsed();
                        let top = x.iter().fold(0.0f32, |m, s| m.max(s[0].abs()).max(s[1].abs()));
                        let mut m = Meter::default();
                        m.hear(&x);
                        let n = m.done();
                        println!("{:16} {:5.1} s in {took:.0?}: peak {:.1} dB, {:.1} LUFS, sides {:.2}, center {:.3}", it.name, x.len() as f32 / SR, db(top), n.lufs, n.together, n.off_center);
                        assert!(x.iter().flatten().all(|v| v.is_finite()), "{}", it.name);
                        assert!((x.len() as f32 / SR - it.secs).abs() < 0.6, "{}", it.name);
                        assert!((0.003..=1.0).contains(&top) && n.off_center < 0.3, "{}: {n:?}", it.name);
                        let end = x.last().unwrap()[0].abs();
                        assert!(it.shelf == Ambience || end < top * 0.02, "{} ends with {end}", it.name);
                        if it.shelf == Ambience {
                            // It goes round without a step.
                            let step = (x[0][0] - x[x.len() - 1][0]).abs();
                            let usual = x.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max);
                            assert!(step <= usual, "{}: {step} {usual}", it.name);
                        }
                        if it.shelf == Music {
                            let p = crate::pcm::keep(&x);
                            let b = beats(&p, 0.0, 60.0).unwrap();
                            let k = b.tempo / SONGS[i].tempo;
                            println!("{:16} beats at {} (is {})", it.name, b.tempo, SONGS[i].tempo);
                            assert!([0.5, 1.0, 2.0].iter().any(|m| (k - m).abs() < 0.02), "{}: {} for {}", it.name, b.tempo, SONGS[i].tempo);
                        }
                    }
                });
            }
        });
    }
}
