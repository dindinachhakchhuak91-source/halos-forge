//! Says one recording as speakers of the model, to choose voices by ear and by numbers:
//! `cargo run -p halos-voice --example survey <16-bit mono 48 kHz wav> <folder> [Hz or -] [who ...]`
//! Who: a speaker (`94`), a mix and where it speaks (`94+96@205`), or `voices` (the finished
//! ones). None: every speaker.
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    halos_voice::survey(a[0].as_ref(), a[1].as_ref(), a.get(2).and_then(|v| v.parse().ok()), &a[3.min(a.len())..]).unwrap();
}
