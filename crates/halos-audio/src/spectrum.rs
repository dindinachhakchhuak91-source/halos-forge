//! Changing a sound by its spectrum: short overlapping pieces are turned into their
//! frequencies, changed, and put together again.

use std::sync::{Arc, Mutex, OnceLock};

use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

use crate::filters::{S, SR};
use crate::pcm::Pcm;

pub type C = Complex32;

/// The two directions of one size, planned once.
pub fn plan(n: usize) -> (Arc<dyn RealToComplex<f32>>, Arc<dyn ComplexToReal<f32>>) {
    static P: OnceLock<Mutex<RealFftPlanner<f32>>> = OnceLock::new();
    let mut p = P.get_or_init(|| Mutex::new(RealFftPlanner::new())).lock().unwrap();
    (p.plan_fft_forward(n), p.plan_fft_inverse(n))
}

pub fn hann(n: usize) -> Vec<f32> {
    (0..n).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()).collect()
}

/// Runs sound through its spectrum, `N` samples at a time, a new piece every `hop`.
/// What comes out is `N` samples late.
pub struct Stft {
    pub n: usize,
    pub hop: usize,
    win: Vec<f32>,
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
    /// The last `n` samples in, and what is added up to come out.
    input: [Vec<f32>; 2],
    out: [Vec<f32>; 2],
    fill: usize,
    time: Vec<f32>,
    scratch: Vec<C>,
    pub bins: [Vec<C>; 2],
    scale: f32,
    /// Both sides are the same: one is worked out for both.
    mono: bool,
}

impl Stft {
    pub fn new(n: usize, overlap: usize) -> Stft {
        let hop = n / overlap;
        let (fwd, inv) = plan(n);
        let win: Vec<f32> = hann(n).iter().map(|w| w.sqrt()).collect();
        let scratch = vec![C::default(); fwd.get_scratch_len().max(inv.get_scratch_len())];
        Stft { n, hop, win, input: [vec![0.0; n], vec![0.0; n]], out: [vec![0.0; n], vec![0.0; n]], fill: 0, time: vec![0.0; n], scratch, bins: [fwd.make_output_vec(), fwd.make_output_vec()], scale: 2.0 / (n as f32 * overlap as f32), fwd, inv, mono: true }
    }

    pub fn hz(&self, bin: usize) -> f32 {
        bin as f32 * crate::filters::SR / self.n as f32
    }

    /// Changes `buf` in place; `f` gets the spectrum of both sides for every piece.
    pub fn run(&mut self, buf: &mut [S], mut f: impl FnMut(&mut [Vec<C>; 2])) {
        let (n, hop) = (self.n, self.hop);
        let mut i = 0;
        while i < buf.len() {
            let k = (hop - self.fill).min(buf.len() - i);
            let at = n - hop + self.fill;
            for (j, s) in buf[i..i + k].iter_mut().enumerate() {
                self.mono &= s[0] == s[1];
                for ch in 0..2 {
                    self.input[ch][at + j] = s[ch];
                    s[ch] = self.out[ch][self.fill + j];
                }
            }
            self.fill += k;
            i += k;
            if self.fill == hop {
                self.fill = 0;
                self.piece(&mut f);
            }
        }
    }

    fn piece(&mut self, f: &mut impl FnMut(&mut [Vec<C>; 2])) {
        let (n, hop) = (self.n, self.hop);
        for ch in 0..2 {
            if ch == 1 && self.mono {
                let (a, b) = self.bins.split_at_mut(1);
                b[0].copy_from_slice(&a[0]);
            } else {
                for ((t, x), w) in self.time.iter_mut().zip(&self.input[ch]).zip(&self.win) {
                    *t = x * w;
                }
                self.fwd.process_with_scratch(&mut self.time, &mut self.bins[ch], &mut self.scratch).expect("sizes match");
            }
        }
        f(&mut self.bins);
        for ch in 0..2 {
            let b = &mut self.bins[ch];
            b[0].im = 0.0;
            b[n / 2].im = 0.0;
            self.inv.process_with_scratch(b, &mut self.time, &mut self.scratch).expect("sizes match");
            let o = &mut self.out[ch];
            o.copy_within(hop.., 0);
            o[n - hop..].fill(0.0);
            for ((o, t), w) in o.iter_mut().zip(&self.time).zip(&self.win) {
                *o += t * w * self.scale;
            }
            self.input[ch].copy_within(hop.., 0);
        }
        // Looks again each time: the last piece may have had the only difference.
        self.mono = self.input[0][..n - hop] == self.input[1][..n - hop];
    }
}

/// How strong each frequency is on average: the power of every bin of pieces of `n`
/// samples of one side or of both together.
pub fn power(x: &[f32], n: usize) -> Vec<f32> {
    let (fwd, _) = plan(n);
    let win = hann(n);
    let mut out = vec![0.0f32; n / 2 + 1];
    let (mut t, mut b) = (vec![0.0; n], fwd.make_output_vec());
    let mut count = 0;
    let mut at = 0;
    while at + n <= x.len() || count == 0 {
        for (i, v) in t.iter_mut().enumerate() {
            *v = x.get(at + i).copied().unwrap_or(0.0) * win[i];
        }
        let _ = fwd.process(&mut t, &mut b);
        out.iter_mut().zip(&b).for_each(|(o, c)| *o += c.norm_sqr());
        count += 1;
        at += n / 2;
    }
    // A full tone reads 1 at its peak (Hann windows halve it).
    let k = 16.0 / (n as f32 * n as f32) / count as f32;
    out.iter_mut().for_each(|o| *o *= k);
    out
}

/// The lowest and highest pitch in a [`picture`].
pub const LOW: f32 = 40.0;
pub const HIGH: f32 = 20000.0;

/// Where a pitch is in a picture (0 at the bottom, 1 at the top), and back.
pub fn place(hz: f32) -> f32 {
    (hz / LOW).ln() / (HIGH / LOW).ln()
}

pub fn hz_at(place: f32) -> f32 {
    LOW * (HIGH / LOW).powf(place)
}

/// Seconds `a` to `b` of a file by pitch: `w` across, `h` rows from the highest pitch down;
/// 0 is silent and 255 loud.
pub fn picture(p: &Pcm, a: f64, b: f64, w: usize, h: usize) -> Vec<u8> {
    let step = (b - a) / w as f64;
    // Wide enough to tell low notes apart, narrow enough to see when things start.
    let n = if step < 0.004 { 1024 } else { 2048 };
    // Where each row reads, a little of each bin it covers.
    let bin = |hz: f32| hz / SR * n as f32;
    let rows: Vec<(f32, f32)> = (0..h).map(|r| { let u = 1.0 - (r as f32 + 0.5) / h as f32; let half = 0.5 / h as f32; (bin(hz_at(u - half)), bin(hz_at(u + half))) }).collect();
    let mut out = vec![0u8; w * h];
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 6);
    let each = w.div_ceil(threads);
    let parts: Vec<Vec<u8>> = std::thread::scope(|sc| {
        let all: Vec<_> = (0..w)
            .step_by(each)
            .map(|from| {
                let rows = &rows;
                sc.spawn(move || {
                    let (fwd, _) = plan(n);
                    let win = hann(n);
                    let mut spec = fwd.make_output_vec();
                    let (mut buf, mut x) = (vec![[0.0; 2]; n], vec![0.0; n]);
                    let cols = each.min(w - from);
                    let mut out = vec![0u8; cols * h];
                    let looks = ((step * SR as f64 / n as f64).ceil() as usize).clamp(1, 3);
                    let mut mag = vec![0.0f32; n / 2 + 1];
                    for c in 0..cols {
                        mag.fill(0.0);
                        for k in 0..looks {
                            let t = a + ((from + c) as f64 + (k as f64 + 0.5) / looks as f64) * step;
                            p.read((t * SR as f64) as i64 - n as i64 / 2, &mut buf);
                            x.iter_mut().zip(&buf).zip(&win).for_each(|((x, s), w)| *x = (s[0] + s[1]) / 2.0 * w);
                            let _ = fwd.process(&mut x, &mut spec);
                            mag.iter_mut().zip(&spec).for_each(|(m, c)| *m = m.max(c.norm_sqr()));
                        }
                        for (r, (lo, hi)) in rows.iter().enumerate() {
                            let v = if hi - lo < 1.0 {
                                // Between two bins, slid over.
                                let at = (lo + hi) / 2.0;
                                let i = (at as usize).min(n / 2 - 1);
                                mag[i] + (mag[i + 1] - mag[i]) * (at - i as f32).clamp(0.0, 1.0)
                            } else {
                                mag[*lo as usize..=(*hi as usize).min(n / 2)].iter().copied().fold(0.0, f32::max)
                            };
                            // A full sine is n/4 high.
                            let db = 10.0 * (v / (n as f32 / 4.0).powi(2) + 1e-12).log10();
                            // Higher sounds are softer: lifted, so both show.
                            let lift = place(HIGH * (1.0 - r as f32 / h as f32).max(0.002)).clamp(0.0, 1.0) * 6.0;
                            out[r * cols + c] = ((db + lift + 92.0) / 76.0 * 255.0).clamp(0.0, 255.0) as u8;
                        }
                    }
                    out
                })
            })
            .collect();
        all.into_iter().map(|t| t.join().unwrap_or_default()).collect()
    });
    let mut from = 0;
    for part in parts {
        let cols = part.len() / h;
        for r in 0..h {
            out[r * w + from..r * w + from + cols].copy_from_slice(&part[r * cols..(r + 1) * cols]);
        }
        from += cols;
    }
    out
}

/// A noise somebody clicked on, at second `t` and `hz`, and every other one like it between
/// `a` and `b`: (from, to, lowest, highest) each, the clicked one first.
pub fn alike(p: &Pcm, t: f64, hz: f32, a: f64, b: f64) -> Vec<(f64, f64, f32, f32)> {
    const N: usize = 1024;
    const HOP: usize = 256;
    const BANDS: usize = 48;
    let b = b.min(a + 900.0).min(p.secs());
    let n = ((b - a) * SR as f64 / HOP as f64) as usize;
    if n < 8 {
        return Vec::new();
    }
    let (fwd, _) = plan(N);
    let win = hann(N);
    let mut spec = fwd.make_output_vec();
    let (mut buf, mut x) = (vec![[0.0; 2]; N], vec![0.0; N]);
    let edge = |k: usize| ((hz_at(k as f32 / BANDS as f32) / SR * N as f32) as usize).min(N / 2);
    let mut db = vec![[0.0f32; BANDS]; n];
    for (i, row) in db.iter_mut().enumerate() {
        p.read((a * SR as f64) as i64 + (i * HOP) as i64 - N as i64 / 2, &mut buf);
        x.iter_mut().zip(&buf).zip(&win).for_each(|((x, s), w)| *x = (s[0] + s[1]) / 2.0 * w);
        let _ = fwd.process(&mut x, &mut spec);
        for (k, v) in row.iter_mut().enumerate() {
            let (lo, hi) = (edge(k), edge(k + 1).max(edge(k) + 1));
            *v = 10.0 * (spec[lo..hi].iter().map(|c| c.norm_sqr()).sum::<f32>() / (hi - lo) as f32 + 1e-9).log10();
        }
    }
    let (ci, ck) = ((((t - a) * SR as f64 / HOP as f64).round().max(0.0) as usize).min(n - 1), ((place(hz.clamp(LOW, HIGH)) * BANDS as f32) as usize).min(BANDS - 1));
    // The loudest place close by, and from there as far as it stays within 14 dB.
    let reach = |i: usize, d: usize, n: usize| i.saturating_sub(d)..(i + d + 1).min(n);
    let (ti, tk) = reach(ci, 6, n).flat_map(|i| reach(ck, 2, BANDS).map(move |k| (i, k))).max_by(|x, y| db[x.0][x.1].total_cmp(&db[y.0][y.1])).unwrap_or((ci, ck));
    // Against what is usual in that band, so a hum under it isn't followed for ever.
    let mut usual: Vec<f32> = db.iter().map(|r| r[tk]).collect();
    usual.sort_by(f32::total_cmp);
    let floor = (db[ti][tk] - 14.0).max((usual[n / 2] + db[ti][tk]) / 2.0);
    let (mut i0, mut i1, mut k0, mut k1) = (ti, ti, tk, tk);
    while i0 > 0 && ti - i0 < 180 && db[i0 - 1][tk] > floor { i0 -= 1; }
    while i1 + 1 < n && i1 - ti < 180 && db[i1 + 1][tk] > floor { i1 += 1; }
    while k0 > 0 && (i0..=i1).any(|i| db[i][k0 - 1] > floor) && tk - k0 < 20 { k0 -= 1; }
    while k1 + 1 < BANDS && (i0..=i1).any(|i| db[i][k1 + 1] > floor) && k1 - tk < 20 { k1 += 1; }
    // Compared with a little silence around it: that is part of what it is.
    let pad = 4;
    let (f0, f1) = (i0.saturating_sub(pad), (i1 + pad).min(n - 1));
    let (g0, g1) = (k0.saturating_sub(2), (k1 + 2).min(BANDS - 1));
    let len = f1 - f0 + 1;
    // Only what is near its own loudest place counts: what is far under it is whatever else
    // is heard there, and that is another thing every time.
    let patch = |from: usize| -> (Vec<f32>, f32) {
        let cells = || db[from..from + len].iter().flat_map(|r| r[g0..=g1].iter().copied());
        // Around where it is loudest itself: a voice beside it doesn't hide it.
        let top = db[from + i0 - f0..=from + i1 - f0].iter().flat_map(|r| r[k0..=k1].iter().copied()).fold(f32::MIN, f32::max);
        let mut v: Vec<f32> = cells().map(|x| x.clamp(top - 18.0, top)).collect();
        let m = v.iter().sum::<f32>() / v.len() as f32;
        v.iter_mut().for_each(|x| *x -= m);
        let e = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
        (v.into_iter().map(|x| x / e).collect(), top)
    };
    let (mine, loud) = patch(f0);
    let mut found: Vec<(f32, usize)> = (0..=n - len).map(|i| { let (v, m) = patch(i); (if (m - loud).abs() < 9.0 { v.iter().zip(&mine).map(|(a, b)| a * b).sum() } else { 0.0 }, i) }).filter(|f| f.0 > 0.8).collect();
    found.sort_by(|x, y| y.0.total_cmp(&x.0));
    let mut out: Vec<usize> = vec![f0];
    for (_, i) in found {
        if out.iter().all(|o| o.abs_diff(i) >= len * 2 / 3) {
            out.push(i);
        }
    }
    let at = |i: usize| a + (i as f64 * HOP as f64) / SR as f64;
    let (lo, hi) = (hz_at(k0 as f32 / BANDS as f32), hz_at((k1 + 1) as f32 / BANDS as f32));
    out.into_iter().map(|i| (at(i + i0 - f0) - 0.004, at(i + i1 - f0) + 0.004, lo, hi)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::tests::tone;

    #[test]
    fn untouched_sound_comes_out_the_same_just_later() {
        for overlap in [2, 4, 8] {
            let mut s = Stft::new(1024, overlap);
            let mut x = tone(440.0, 0.5, 9000);
            x.iter_mut().enumerate().for_each(|(i, s)| s[1] *= if i > 4000 { 0.5 } else { 1.0 });
            let mut y = x.clone();
            for c in y.chunks_mut(333) {
                s.run(c, |_| {});
            }
            for i in 2048..7000 {
                for ch in 0..2 {
                    assert!((y[i][ch] - x[i - 1024][ch]).abs() < 1e-3, "{overlap} {i}");
                }
            }
        }
    }

    #[test]
    fn a_tone_reads_its_loudness() {
        let x: Vec<f32> = tone(3000.0, 0.5, 48000).iter().map(|s| s[0]).collect();
        let p = power(&x, 2048);
        let top = (0..p.len()).max_by(|a, b| p[*a].total_cmp(&p[*b])).unwrap();
        assert_eq!(top, 128);
        assert!((p[top].sqrt() - 0.5).abs() < 0.01, "{}", p[top].sqrt());
    }

    #[test]
    fn a_picture_shows_a_tone_where_it_is() {
        let x = crate::filters::tests::tone(1000.0, 0.5, 96000);
        let p = crate::pcm::keep(&[x, vec![[0.0; 2]; 48000]].concat());
        let (w, h) = (300, 100);
        let v = picture(&p, 0.0, 3.0, w, h);
        let col = |c: usize| (0..h).map(|r| v[r * w + c]).collect::<Vec<u8>>();
        let mid = col(100);
        let top = (0..h).max_by_key(|r| mid[*r]).unwrap();
        assert!((hz_at(1.0 - (top as f32 + 0.5) / h as f32) / 1000.0).log2().abs() < 0.12, "{top}");
        assert!(mid[top] > 200 && mid[10] < 60 && col(260).iter().all(|v| *v < 10));
    }

    #[test]
    fn every_noise_like_the_clicked_one_is_found() {
        // Chirps at 3 kHz in a voice, and one much lower.
        let mut x = crate::repair::tests::talking();
        let at = [1.1, 2.45, 4.9, 7.3];
        for (t, hz) in at.iter().map(|t| (*t, 3000.0)).chain([(6.1, 700.0)]) {
            for i in 0..3800 {
                let v = (i as f32 * hz / SR * std::f32::consts::TAU).sin() * (i as f32 / 3800.0 * std::f32::consts::PI).sin() * 0.25;
                let s = &mut x[(t * 48000.0) as usize + i];
                *s = [s[0] + v, s[1] + v];
            }
        }
        let p = crate::pcm::keep(&x);
        let mut f = alike(&p, 2.48, 3000.0, 0.0, 10.0);
        assert!((f[0].0 - 2.45).abs() < 0.05 && f[0].2 < 3000.0 && f[0].3 > 3000.0, "{f:?}");
        f.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(f.len(), 4, "{f:?}");
        assert!(f.iter().zip(at).all(|(f, t)| (f.0 - t).abs() < 0.05 && f.1 - f.0 < 0.14), "{f:?}");
    }
}
