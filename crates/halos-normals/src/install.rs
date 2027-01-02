//! Getting the AI model and the library that runs it. Only ever called because somebody
//! said so.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use halos_effects::light::{self, Quality};
use sha2::{Digest, Sha256};

/// How far it is, 0 to 1. An error ends the work.
pub type Progress<'a> = &'a dyn Fn(f64) -> Result<(), String>;

/// A file to download once. What arrives must be exactly the file that was tested.
pub struct Part {
    pub file: &'static str,
    pub url: &'static str,
    /// For a library: which bytes of its package it is (packed), so that the other 190 MB
    /// don't have to be fetched.
    pub range: Option<(u64, u64)>,
    /// Bytes to download.
    pub size: u64,
    pub sha256: &'static str,
}

const DIRECTML: Part = Part {
    file: light::LIBRARIES[0],
    url: "https://api.nuget.org/v3-flatcontainer/microsoft.ai.directml/1.15.4/microsoft.ai.directml.1.15.4.nupkg",
    range: Some((142_873_434, 152_206_174)),
    size: 9_332_741,
    sha256: "9c9e6d822561c6c41b90e6994b3e8857cf1d66dbfb1e0c4c799c7c89b4e92da1",
};
/// What runs the models. Enough by itself for those that run on the processor.
pub const RUNTIME: Part = Part {
    file: light::LIBRARIES[1],
    url: "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime.directml/1.24.4/microsoft.ml.onnxruntime.directml.1.24.4.nupkg",
    range: Some((6_342_542, 12_381_652)),
    size: 6_039_111,
    sha256: "e7eedec6a6f26dc39dc948276a75ef6d2bee3fff944d874ceed0bbd3b97bff40",
};
/// Metric3D v2 (github.com/YvanYin/Metric3D), in half precision.
const SMALL: Part = Part {
    file: "metric3d-small.onnx",
    url: "https://huggingface.co/onnx-community/metric3d-vit-small/resolve/ee63b95d92d2f629b3e019e88f57eea7c1e97d4b/onnx/model_fp16.onnx",
    range: None,
    size: 75_778_144,
    sha256: "4afcc0893dbb3c0c63e270f8bb24bfa63ccf2dc68ab9c0c3601fdae4f0aafd9b",
};
const LARGE: Part = Part {
    file: "metric3d-large.onnx",
    url: "https://huggingface.co/onnx-community/metric3d-vit-large/resolve/7d679e55ebc155d3f7c919371f0784080fb5f5bd/onnx/model_fp16.onnx",
    range: None,
    size: 825_204_259,
    sha256: "bede661725a7e1808f2cd69d07f3d2a6e5b011a1bde4128e5df9d21232224d8e",
};

fn parts(q: Quality) -> Vec<&'static Part> {
    match q {
        Quality::Standard => vec![],
        Quality::High => vec![&DIRECTML, &RUNTIME, &SMALL],
        Quality::Detailed => vec![&DIRECTML, &RUNTIME, &LARGE],
    }
}

fn missing(q: Quality) -> Vec<&'static Part> {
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

/// Downloads files, each into its folder.
pub fn fetch_all(files: &[(std::path::PathBuf, &Part)], at: Progress) -> Result<(), String> {
    let all = files.iter().map(|(_, p)| p.size).sum::<u64>().max(1) as f64;
    let mut done = 0u64;
    for (dir, p) in files {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        fetch(p, dir, &|have| at((done + have.min(p.size)) as f64 / all))?;
        done += p.size;
    }
    Ok(())
}

fn quiet(c: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window.
        c.creation_flags(0x0800_0000);
    }
    c
}

/// Ends the download when it goes out of use before it is done.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn fetch(p: &Part, dir: &Path, at: &dyn Fn(u64) -> Result<(), String>) -> Result<(), String> {
    let tmp = dir.join(format!("{}.part", p.file));
    let have = || std::fs::metadata(&tmp).map_or(0, |m| m.len());
    // Long downloads break off now and then: each try goes on from there.
    let mut why = String::new();
    for _ in 0..8 {
        if have() >= p.size {
            break;
        }
        let mut c = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
        c.args(["-L", "-f", "-s", "-S", "--proto", "=https", "--connect-timeout", "20", "--speed-limit", "1000", "--speed-time", "30"]);
        match p.range {
            Some((a, b)) => c.args(["-r", &format!("{a}-{b}")]),
            None => c.args(["-C", "-"]),
        };
        c.arg("-o").arg(&tmp).arg(p.url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut run = Running(quiet(&mut c).spawn().map_err(|e| format!("Can't download: {e}"))?);
        let ok = loop {
            if let Some(s) = run.0.try_wait().map_err(|e| e.to_string())? {
                break s.success();
            }
            at(have())?;
            std::thread::sleep(std::time::Duration::from_millis(200));
        };
        if ok {
            break;
        }
        why.clear();
        let _ = run.0.stderr.take().map(|mut e| e.read_to_string(&mut why));
        at(have())?;
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    if have() < p.size {
        return Err(format!("{} couldn't be downloaded. {}", p.file, why.trim()));
    }
    let bad = |e: std::io::Error| format!("{}: {e}", p.file);
    let mut file = std::fs::File::open(&tmp).map_err(bad)?;
    let whole = if p.range.is_some() {
        // Packed as in any zip file.
        let mut raw = Vec::new();
        let ok = flate2::read::DeflateDecoder::new(file).read_to_end(&mut raw).is_ok() && hex(&Sha256::digest(&raw)) == p.sha256;
        if ok {
            std::fs::write(&tmp, raw).map_err(bad)?;
        }
        ok
    } else {
        let mut h = Sha256::new();
        std::io::copy(&mut file, &mut h).map_err(bad)?;
        drop(file);
        hex(&h.finalize()) == p.sha256
    };
    if !whole {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{} didn't arrive whole. Try again", p.file));
    }
    std::fs::rename(&tmp, dir.join(p.file)).map_err(bad)
}

pub(crate) fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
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
