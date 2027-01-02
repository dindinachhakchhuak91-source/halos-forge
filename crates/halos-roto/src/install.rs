//! Getting the model. Only ever called because somebody said so.

use std::path::PathBuf;

use halos_effects::light;
use halos_normals::{Download, Progress, RUNTIME, fetch_all};

macro_rules! part {
    ($file:literal, $size:literal, $sha:literal) => {
        // EfficientTAM-Ti (github.com/yformer/EfficientTAM, Apache 2.0), in five parts.
        Download { file: $file, url: concat!("https://huggingface.co/egordm/efficienttam-ti-512/resolve/ef8a773fc653fc46a2e87dd182cac0f8ef980cc1/fp32/", $file), range: None, size: $size, sha256: $sha }
    };
}

const MODEL: [Download; 6] = [
    part!("image_encoder.onnx", 25_099_699, "174545be260d1946e1a547216e6cd5174431ae8a6c34c33cb53f84e5902af1f7"),
    part!("mask_decoder.onnx", 18_692_770, "70fb9990d612161efeacbc6bd834d5ec2cee7a98f4f000dc1a2d4620ac95c1a2"),
    part!("memory_attention.onnx", 27_183_097, "e94c24ee72ed05ec97bf6c26f250d91f5a56cc49ffd51e5fed5ee4119d242308"),
    part!("memory_encoder.onnx", 5_582_372, "7f635bbfffcffbc0862a2fb4ef30edcbd2d717ebf93362388211d6b18c9e8420"),
    part!("prompt_encoder.onnx", 57_375, "6391ae753283ec36c73904dff41eea0c35d57f142dcb73e512a785b8994d6517"),
    part!("maskmem_tpos_enc.npy", 1_920, "eb408427700661f19dca81119ad71b19d088dacdb27c824cf3a407365579be57"),
];

/// Where the model is kept. `HALOS_ROTOSCOPE` names another place.
pub fn folder() -> PathBuf {
    std::env::var_os("HALOS_ROTOSCOPE").map(PathBuf::from).unwrap_or_else(|| light::folder().with_file_name("Rotoscope"))
}

/// The library that runs it, shared with Advance Lighting.
pub(crate) fn runtime() -> PathBuf {
    light::folder().join(RUNTIME.file)
}

fn missing() -> Vec<(PathBuf, &'static Download)> {
    let all = MODEL.iter().map(|p| (folder(), p)).chain([(light::folder(), &RUNTIME)]);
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
