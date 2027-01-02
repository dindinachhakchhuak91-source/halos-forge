//! Getting the model. Only ever called because somebody said so.

use std::path::{Path, PathBuf};

use halos_effects::light;
use halos_encore::{DIRECTML, Download, Progress, RUNTIME, fetch_all};

macro_rules! rvc {
    ($path:literal, $file:literal, $size:literal, $sha:literal) => {
        Download { file: $file, url: concat!("https://huggingface.co/lj1995/VoiceConversionWebUI/resolve/e6d0c1a17da07c33557852f9dfa2bd44cc75737d/", $path), range: None, size: $size, sha256: $sha }
    };
}

/// RVC v2 (MIT, github.com/RVC-Project) and ContentVec (MIT, github.com/auspicious3000).
const MODEL: [Download; 2] = [
    rvc!("pretrained_v2/f0G48k.pth", "f0G48k.pth", 75_465_569, "b5d51f589cc3632d4eae36a315b4179397695042edc01d15312e1bddc2b764a4"),
    rvc!("hubert_base/pytorch_model.bin", "contentvec.bin", 189_206_711, "cc8c20f4b90a520757260197a3ff2505705a7adbd20ad9eeaa4e1a9b38442ef5"),
];

/// The graphs, which take their weights out of the files above, and the small pitch model
/// (SwiftF0, MIT, github.com/lars76/swift-f0), whole.
const GRAPHS: [(&str, &[u8]); 3] = [("ears.onnx", include_bytes!("../models/ears.onnx")), ("voice.onnx", include_bytes!("../models/voice.onnx")), ("pitch.onnx", include_bytes!("../models/pitch.onnx"))];

/// Where the model is kept. `HALOS_VOICE` names another place.
pub fn folder() -> PathBuf {
    std::env::var_os("HALOS_VOICE").map(PathBuf::from).unwrap_or_else(|| light::folder().with_file_name("Voice"))
}

fn missing() -> Vec<(PathBuf, &'static Download)> {
    let all = MODEL.iter().map(|p| (folder(), p)).chain([(light::folder(), &RUNTIME), (light::folder(), &DIRECTML)]);
    all.filter(|(dir, p)| !dir.join(p.file).is_file()).collect()
}

/// Bytes still to download.
pub fn to_download() -> u64 {
    missing().iter().map(|(_, p)| p.size).sum()
}

pub fn installed() -> bool {
    missing().is_empty()
}

/// Downloads what is missing. A download that was stopped goes on where it was.
pub fn install(at: Progress) -> Result<(), String> {
    fetch_all(&missing(), at)
}

/// Puts the graphs beside the weights they point to, where they aren't or are older ones.
pub(crate) fn graphs(dir: &Path) -> Result<(), String> {
    for (name, bytes) in GRAPHS {
        let p = dir.join(name);
        if std::fs::read(&p).is_ok_and(|b| b == bytes) {
            continue;
        }
        std::fs::write(&p, bytes).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_graphs_hold_no_weights_and_name_the_files_that_do() {
        for (i, file) in [(0, "contentvec.bin"), (1, "f0G48k.pth")] {
            let has = |what: &str| GRAPHS[i].1.windows(what.len()).any(|w| w == what.as_bytes());
            assert!(has(file) && MODEL.iter().any(|m| m.file == file) && GRAPHS[i].1.len() < 1_000_000);
        }
        assert!(MODEL.iter().all(|m| m.url.starts_with("https://") && m.sha256.len() == 64));
    }
}
