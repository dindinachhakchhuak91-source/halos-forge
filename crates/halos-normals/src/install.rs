//! Getting the model and the library that runs it. Only ever called because somebody
//! said so.

use halos_effects::light::{self, Quality};
use halos_encore::{DIRECTML, Download, Progress, RUNTIME, fetch_all};

/// Metric3D v2 (github.com/YvanYin/Metric3D), in half precision.
const SMALL: Download = Download {
    file: "metric3d-small.onnx",
    url: "https://huggingface.co/onnx-community/metric3d-vit-small/resolve/ee63b95d92d2f629b3e019e88f57eea7c1e97d4b/onnx/model_fp16.onnx",
    range: None,
    size: 75_778_144,
    sha256: "4afcc0893dbb3c0c63e270f8bb24bfa63ccf2dc68ab9c0c3601fdae4f0aafd9b",
};
const LARGE: Download = Download {
    file: "metric3d-large.onnx",
    url: "https://huggingface.co/onnx-community/metric3d-vit-large/resolve/7d679e55ebc155d3f7c919371f0784080fb5f5bd/onnx/model_fp16.onnx",
    range: None,
    size: 825_204_259,
    sha256: "bede661725a7e1808f2cd69d07f3d2a6e5b011a1bde4128e5df9d21232224d8e",
};

fn parts(q: Quality) -> Vec<&'static Download> {
    match q {
        Quality::Standard => vec![],
        Quality::High => vec![&DIRECTML, &RUNTIME, &SMALL],
        Quality::Detailed => vec![&DIRECTML, &RUNTIME, &LARGE],
    }
}

fn missing(q: Quality) -> Vec<&'static Download> {
    let dir = light::folder();
    parts(q).into_iter().filter(|p| !dir.join(p.file).is_file()).collect()
}

/// Bytes still to download for quality `q`.
pub fn to_download(q: Quality) -> u64 {
    missing(q).iter().map(|p| p.size).sum()
}

/// Downloads what quality `q` still needs. A download that was stopped goes on where it was.
pub fn install(q: Quality, at: Progress) -> Result<(), String> {
    fetch_all(&missing(q).into_iter().map(|p| (light::folder(), p)).collect::<Vec<_>>(), at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_quality_gets_the_files_it_looks_for() {
        for q in [Quality::High, Quality::Detailed] {
            let files: Vec<_> = parts(q).iter().map(|p| p.file).collect();
            assert!(files.contains(&light::model_file(q).unwrap()) && light::LIBRARIES.iter().all(|l| files.contains(l)), "{files:?}");
            for p in parts(q) {
                assert!(p.url.starts_with("https://") && p.sha256.len() == 64);
                assert!(p.range.is_none_or(|(a, b)| b - a + 1 == p.size), "{}", p.file);
            }
        }
        assert!(parts(Quality::Standard).is_empty());
    }
}
