//! The plain sound work around the model. All sound is one channel.

/// What the edit works in, and what comes out.
pub const RATE: usize = 48000;
/// What the model hears.
pub const LOW: usize = 16000;
/// Samples of 48 kHz in one step of the model (10 ms).
pub const STEP: usize = RATE / 100;

/// 48 kHz to 16 kHz.
pub fn third(x: &[f32]) -> Vec<f32> {
    const N: isize = 96;
    // A low pass at 7.6 kHz (Blackman).
    let cut = 7600.0 / RATE as f64;
    let mut k: Vec<f64> = (-N..=N)
        .map(|i| {
            let t = (i + N) as f64 / (2 * N) as f64 * std::f64::consts::TAU;
            let s = if i == 0 { 2.0 * cut } else { (std::f64::consts::TAU * cut * i as f64).sin() / (std::f64::consts::PI * i as f64) };
            s * (0.42 - 0.5 * t.cos() + 0.08 * (2.0 * t).cos())
        })
        .collect();
    let all: f64 = k.iter().sum();
    k.iter_mut().for_each(|v| *v /= all);
    let k: Vec<f32> = k.into_iter().map(|v| v as f32).collect();
    (0..x.len() / 3)
        .map(|i| {
            let from = i as isize * 3 - N;
            k.iter().enumerate().map(|(j, k)| usize::try_from(from + j as isize).ok().and_then(|p| x.get(p)).map_or(0.0, |v| v * k)).sum()
        })
        .collect()
}

/// How loud it is every `hop` samples: over `2 * hop` of them around the middle of each.
pub fn loudness(x: &[f32], hop: usize) -> Vec<f32> {
    let half: Vec<f32> = x.chunks(hop / 2).map(|c| c.iter().map(|v| v * v).sum::<f32>()).collect();
    (0..x.len() / hop)
        .map(|i| {
            let (a, b) = ((i * 2).saturating_sub(1), (i * 2 + 3).min(half.len()));
            (half[a..b].iter().sum::<f32>() / ((b - a) * (hop / 2)) as f32).sqrt()
        })
        .collect()
}

/// Gives `y` the loudness of `x` from moment to moment.
pub fn same_loudness(x: &[f32], y: &mut [f32]) {
    const LEAST: f32 = 1e-4;
    let g: Vec<f32> = loudness(x, STEP).iter().zip(loudness(y, STEP)).map(|(a, b)| ((a + LEAST * 0.1) / (b + LEAST)).min(8.0)).collect();
    if g.is_empty() {
        return;
    }
    for (i, v) in y.iter_mut().enumerate() {
        let t = (i as f32 / STEP as f32 - 0.5).clamp(0.0, (g.len() - 1) as f32);
        let (k, f) = (t as usize, t.fract());
        *v *= g[k] + (g[(k + 1).min(g.len() - 1)] - g[k]) * f;
    }
}

/// Where to cut a recording so that no word is cut: pieces of at most `most` seconds, cut in
/// their quietest place, as first and last step of 10 ms. Long silence is left out.
pub fn pieces(loud: &[f32], most: f64) -> Vec<(usize, usize)> {
    let top = loud.iter().copied().fold(0.0, f32::max);
    // Below this there is nothing but the room.
    let quiet = (top * 0.006).max(2e-4);
    let (most, edge) = ((most * 100.0) as usize, 25);
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(first) = loud[at..].iter().position(|v| *v > quiet).map(|i| i + at) {
        // Up to the next second of silence.
        let mut last = first;
        for (i, v) in loud.iter().enumerate().skip(first) {
            if *v > quiet {
                last = i;
            } else if i - last > 100 {
                break;
            }
        }
        let (mut a, b) = (first.saturating_sub(edge).max(at), (last + edge).min(loud.len()));
        while b - a > most {
            let cut = (a + most * 6 / 10..a + most).min_by(|i, j| loud[*i].total_cmp(&loud[*j])).unwrap_or(a + most);
            out.push((a, cut));
            a = cut;
        }
        out.push((a, b));
        at = b;
    }
    out
}

/// Evenly random numbers, and always the same ones: the same work gives the same sound.
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Dice {
        Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u32 << 24) as f32
    }

    /// Around 0, mostly within 1 (Box and Muller).
    pub fn bell(&mut self) -> f32 {
        let (a, b) = (self.next().max(1e-7), self.next());
        (-2.0 * a.ln()).sqrt() * (std::f32::consts::TAU * b).cos()
    }
}

/// The middle one of the voiced pitches, in Hz. None if nobody speaks.
pub fn middle(f0: impl Iterator<Item = f32>) -> Option<f32> {
    let mut v: Vec<f32> = f0.filter(|f| *f > 0.0).collect();
    if v.len() < 10 {
        return None;
    }
    let k = v.len() / 2;
    Some(*v.select_nth_unstable_by(k, f32::total_cmp).1)
}

/// Takes out single wrong notes: a jump of most of an octave that is back at once.
pub fn steady(f0: &mut [f32]) {
    const LONG: usize = 4;
    let far = |a: f32, b: f32| (a / b).log2().abs() > 0.6;
    let mut i = 1;
    while i + 1 < f0.len() {
        let was = f0[i - 1];
        if was > 0.0 && f0[i] > 0.0 && far(f0[i], was) {
            // Where it comes back, soon.
            if let Some(n) = (1..=LONG).find(|n| f0.get(i + n).is_some_and(|f| *f > 0.0 && !far(*f, was))) {
                let to = f0[i + n];
                for k in 0..n {
                    f0[i + k] = was * (to / was).powf((k + 1) as f32 / (n + 1) as f32);
                }
                i += n;
            }
        }
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, rate: usize, n: usize) -> Vec<f32> {
        (0..n).map(|i| (i as f32 * hz / rate as f32 * std::f32::consts::TAU).sin() * 0.5).collect()
    }

    #[test]
    fn a_third_of_the_samples_keeps_low_tones_and_drops_high_ones() {
        let (low, high) = (third(&tone(1000.0, RATE, 9600)), third(&tone(11000.0, RATE, 9600)));
        let want = tone(1000.0, LOW, 3200);
        assert_eq!(low.len(), 3200);
        assert!((200..3000).all(|i| (low[i] - want[i]).abs() < 0.01), "in time and as loud");
        assert!(high[200..3000].iter().all(|v| v.abs() < 0.003));
    }

    #[test]
    fn the_loudness_of_the_acting_comes_back() {
        // Quiet, a shout, then nothing.
        let mut x = tone(200.0, RATE, RATE * 3);
        for (i, v) in x.iter_mut().enumerate() {
            *v *= [0.05, 1.0, 0.0][i / RATE];
        }
        let mut y = tone(300.0, RATE, RATE * 3);
        same_loudness(&x, &mut y);
        let l = |s: &[f32], a: f32| loudness(s, STEP)[(a * 100.0) as usize];
        for at in [0.5, 1.5] {
            assert!((l(&x, at) / l(&y, at)).log2().abs() < 0.1, "{at}: {} {}", l(&x, at), l(&y, at));
        }
        assert!(l(&y, 2.5) < 1e-3, "a pause stays a pause");
    }

    #[test]
    fn it_is_cut_in_pauses_and_silence_is_left_out() {
        let mut loud = vec![0.1f32; 3000];
        loud[900..910].fill(0.01);
        loud[1500..2000].fill(0.0);
        let p = pieces(&loud, 12.0);
        assert!(p.iter().all(|(a, b)| a < b && b - a <= 1200), "{p:?}");
        assert!((900..910).contains(&p[0].1) && p[0].1 == p[1].0, "in the pause: {p:?}");
        assert!(!p.iter().any(|(a, b)| *a < 1900 && *b > 1600), "nothing to do where nobody talks: {p:?}");
        assert!(p.windows(2).all(|w| w[0].1 <= w[1].0) && p.last().unwrap().1 == 3000);
        assert_eq!(pieces(&[0.0; 500], 12.0), []);
        assert_eq!(pieces(&[], 12.0), []);
    }

    #[test]
    fn wrong_notes_go_and_leaps_stay() {
        let mut f = vec![200.0; 30];
        f[10..12].fill(400.0);
        f[20..].fill(390.0);
        steady(&mut f);
        assert!(f[10..12].iter().all(|f| (*f - 200.0).abs() < 1.0) && f[25] == 390.0);
        assert_eq!(middle(f.into_iter()), Some(200.0));
        assert_eq!(middle([0.0; 50].into_iter()), None);
    }
}
