//! Quick decoder timing: `cargo run -p halos-media --example bench -- video.mp4 [audio.wav]`

fn main() {
    let path = std::env::args().nth(1).expect("video path");
    println!("ffmpeg dir: {:?}", halos_media::ffmpeg::dir());
    println!("{:?}", halos_media::probe(&path));
    let cache = halos_media::SharedCache::new(512 << 20);
    let d = halos_media::Decoder::new(&cache);
    let t = std::time::Instant::now();
    let f = d.video_frame(&path, (30, 1), 90, 960, 540).unwrap();
    println!("seek frame: {:?} {}x{}", t.elapsed(), f.width, f.height);
    let t = std::time::Instant::now();
    for i in 91..151 {
        d.video_frame(&path, (30, 1), i, 960, 540).unwrap();
    }
    println!("60 sequential: {:?}", t.elapsed());
    let t = std::time::Instant::now();
    for i in (60..90).rev() {
        d.video_frame(&path, (30, 1), i, 960, 540).unwrap();
    }
    println!("30 reverse: {:?}", t.elapsed());
    let t = std::time::Instant::now();
    let f = d.video_frame(&path, (30, 1), 100_000, 960, 540);
    println!("past end: {:?} {:?}", f.is_some(), t.elapsed());
    if let Some(audio) = std::env::args().nth(2) {
        let t = std::time::Instant::now();
        let w = halos_media::decode::waveform(&audio, 100).unwrap();
        println!("waveform {} peaks {:?}", w.len(), t.elapsed());
    }
    let f = halos_media::decode::thumbnail(&path, true, 1.0, 160, 90).unwrap();
    println!("thumb {}", f.data.len());
}
