//! Follows something and draws the outlines over the pictures:
//! `try <job json> <folder for pngs> [every nth picture]`. The model is found as in the app.
use halos_core::roto::{Roto, line};
use halos_roto::*;
use std::sync::Arc;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a[0] == FOLLOW {
        return answer(&a[1]);
    }
    let job: Job = serde_json::from_str(&a[0]).unwrap();
    let t = std::time::Instant::now();
    let mut r = Roto::default();
    let mut first = None;
    follow(&std::env::current_exe().unwrap(), &job, &mut |o| {
        if let Some((f, o)) = o {
            first.get_or_insert(t.elapsed());
            r.frames.insert(f, Arc::new(o));
        }
        Ok(())
    })
    .unwrap();
    let took = t.elapsed();
    println!("first {:?}, all {took:?} for {} pictures ({:.0} ms each), {} bytes", first.unwrap(), job.pictures(), (took - first.unwrap()).as_secs_f64() * 1e3 / (job.pictures() - 1).max(1) as f64, serde_json::to_string(&r).unwrap().len());
    println!("circles {:?}", r.frames.values().map(|o| o.dots()).collect::<Vec<_>>());
    let ids: Vec<_> = r.frames.values().map(|o| o.rings.iter().flatten().map(|d| d.id).collect::<std::collections::HashSet<_>>()).collect();
    println!("new circles a picture {:?}", ids.windows(2).map(|w| w[1].difference(&w[0]).count()).collect::<Vec<_>>());
    std::fs::write(format!("{}/roto.json", a[1]), serde_json::to_string(&r).unwrap()).unwrap();
    let every: i64 = a.get(2).map_or(1, |v| v.parse().unwrap());
    for f in (job.from..job.to).filter(|f| f % every == 0) {
        let tmp = format!("{}/p.png", a[1]);
        let s = format!("{:.5}", f as f64 * job.rate.1 as f64 / job.rate.0 as f64);
        std::process::Command::new("ffmpeg").args(["-v", "error", "-y", "-ss", &s, "-i", &job.source, "-frames:v", "1", &tmp]).status().unwrap();
        let mut img = image::open(&tmp).unwrap().to_rgb8();
        let (w, h) = img.dimensions();
        let o = r.at(f as f64).unwrap();
        let lines: Vec<Vec<[f32; 2]>> = o.rings.iter().map(|r| line(r, 3.0).iter().map(|(p, _)| [(p[0] / job.size[0] + 0.5) * w as f32, (p[1] / job.size[1] + 0.5) * h as f32]).collect()).collect();
        // Outside is dimmed.
        for y in 0..h {
            let mut xs: Vec<f32> = Vec::new();
            for l in &lines {
                for i in 0..l.len() {
                    let (a, b, yc) = (l[i], l[(i + 1) % l.len()], y as f32 + 0.5);
                    if (a[1] <= yc) != (b[1] <= yc) { xs.push(a[0] + (yc - a[1]) * (b[0] - a[0]) / (b[1] - a[1])) }
                }
            }
            for x in 0..w {
                if xs.iter().filter(|v| **v < x as f32 + 0.5).count() % 2 == 0 {
                    let p = img.get_pixel_mut(x, y);
                    p.0 = [40 + p.0[0] / 4, p.0[1] / 4, 60 + p.0[2] / 4];
                }
            }
        }
        for d in o.rings.iter().flatten() {
            let c = [(d.pos[0] / job.size[0] + 0.5) * w as f32, (d.pos[1] / job.size[1] + 0.5) * h as f32];
            let color = [255, (d.id * 97 % 256) as u8, (d.id * 57 % 256) as u8];
            for a in 0..60 {
                for rad in [4.0, 5.0] {
                    let q = [c[0] + rad * (a as f32 * 0.105).cos(), c[1] + rad * (a as f32 * 0.105).sin()];
                    if q[0] >= 0.0 && q[1] >= 0.0 && q[0] < w as f32 && q[1] < h as f32 { img.put_pixel(q[0] as u32, q[1] as u32, image::Rgb(color)) }
                }
            }
        }
        img.save(format!("{}/{f:04}.png", a[1])).unwrap();
    }
}
