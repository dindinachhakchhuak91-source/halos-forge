//! Scores smooth slow motion on real video: leaves out every other frame, makes it again
//! from its neighbors and compares. `cargo run --release -p halos-media --example smooth --
//! <video> <start s> <frames> [width] [folder for pictures]`

use halos_media::smooth::{Motion, blend};
use halos_media::{Decoder, RgbaFrame, SharedCache, probe};
use std::time::Instant;

fn psnr(a: &RgbaFrame, b: &RgbaFrame) -> f64 {
    let e = a.data.iter().zip(&b.data).map(|(a, b)| (*a as f64 - *b as f64).powi(2)).sum::<f64>() / (a.data.len() as f64 * 0.75);
    10.0 * (255.0f64 * 255.0 / e.max(1e-6)).log10()
}

fn main() {
    let arg: Vec<String> = std::env::args().collect();
    let p = probe(&arg[1]).expect("a video");
    let (start, n): (f64, i64) = (arg[2].parse().unwrap(), arg[3].parse().unwrap());
    let w: u32 = arg.get(4).map_or(p.width, |v| v.parse().unwrap()) & !1;
    let h = (w as f64 * p.height as f64 / p.width as f64) as u32 & !1;
    let rate = ((p.fps * 1000.0).round() as i64, 1000);
    let d = Decoder::new(&SharedCache::new(256 << 20));
    let first = (start * p.fps) as i64;
    let get = |i: i64| d.video_frame(&arg[1], rate, first + i, w, h).expect("a frame");
    let (mut sums, mut times, mut count) = ([0.0; 3], [0.0; 2], 0.0);
    for i in (0..n).step_by(2) {
        let (a, real, b) = (get(i), get(i + 1), get(i + 2));
        let t = Instant::now();
        let m = Motion::between(&a, &b, || (first + i > 0).then(|| get(i - 1)));
        times[0] += t.elapsed().as_secs_f64() * 1000.0;
        let t = Instant::now();
        let made = m.frame(&a, &b, 0.5);
        times[1] += t.elapsed().as_secs_f64() * 1000.0;
        let v = [psnr(&a, &real), psnr(&blend(&a, &b, 0.5), &real), psnr(&made, &real)];
        println!("{:4} repeat {:5.2}  fade {:5.2}  motion {:5.2} dB  lost {:.2}{}", first + i + 1, v[0], v[1], v[2], m.lost, if m.cut { "  cut" } else { "" });
        (0..3).for_each(|k| sums[k] += v[k]);
        count += 1.0;
        if let Some(dir) = arg.get(5) {
            for (name, f) in [("real", &*real), ("made", &made), ("fade", &blend(&a, &b, 0.5))] {
                image::save_buffer(format!("{dir}/{:04}-{name}.png", first + i + 1), &f.data, w, h, image::ColorType::Rgba8).unwrap();
            }
        }
    }
    println!("{w}x{h}: repeat {:.2}  fade {:.2}  motion {:.2} dB;  {:.1} ms per pair + {:.1} ms per picture", sums[0] / count, sums[1] / count, sums[2] / count, times[0] / count, times[1] / count);
}
