//! Makes one map by hand, e.g. to try another model or card:
//!
//!     cargo run --example map -- <picture or video> <width> <height> <quality 1|2> [start seconds fps]
//!
//! HALOS_LIGHTING names the folder with the models.
use halos_normals::{Job, MAKE, Part, answer, install, make, to_download};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a[0] == MAKE {
        return answer(&a[1]);
    }
    let n = |i: usize| a[i].parse::<f64>().expect("a number");
    let part = (a.len() > 6).then(|| Part { start: n(4), seconds: n(5), rate: (n(6) as i64, 1) });
    let job = Job { source: a[0].clone(), width: n(1) as u32, height: n(2) as u32, quality: n(3) as usize, part };
    let q = halos_effects::light::Quality::from_value(job.quality as f32);
    println!("{} bytes to download", to_download(q));
    install(q, &|v| { eprint!("\rdownloading {:.0}% ", v * 100.0); Ok(()) }).expect("downloaded");
    let t = std::time::Instant::now();
    println!("{:?} in {:?}", make(&std::env::current_exe().unwrap(), &job, &|v| { eprint!("\r{:.0}% {:.0?} ", v * 100.0, t.elapsed()); Ok(()) }), t.elapsed());
}
