//! Getting the files of a model and the library that runs them. Only ever called because
//! somebody said so.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sha2::{Digest, Sha256};

/// How far it is, 0 to 1. An error ends the work.
pub type Progress<'a> = &'a dyn Fn(f64) -> Result<(), String>;

/// A file to download once. What arrives must be exactly the file that was tested.
pub struct Download {
    pub file: &'static str,
    pub url: &'static str,
    /// For a library: which bytes of its package it is (packed), so that the other 190 MB
    /// don't have to be fetched.
    pub range: Option<(u64, u64)>,
    /// Bytes to download.
    pub size: u64,
    pub sha256: &'static str,
}

/// Lets [`RUNTIME`] use the graphics card.
pub const DIRECTML: Download = Download {
    file: "DirectML.dll",
    url: "https://api.nuget.org/v3-flatcontainer/microsoft.ai.directml/1.15.4/microsoft.ai.directml.1.15.4.nupkg",
    range: Some((142_873_434, 152_206_174)),
    size: 9_332_741,
    sha256: "9c9e6d822561c6c41b90e6994b3e8857cf1d66dbfb1e0c4c799c7c89b4e92da1",
};
/// What runs the models. Enough by itself for those that run on the processor.
pub const RUNTIME: Download = Download {
    file: "onnxruntime.dll",
    url: "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime.directml/1.24.4/microsoft.ml.onnxruntime.directml.1.24.4.nupkg",
    range: Some((6_342_542, 12_381_652)),
    size: 6_039_111,
    sha256: "e7eedec6a6f26dc39dc948276a75ef6d2bee3fff944d874ceed0bbd3b97bff40",
};

/// Downloads those of the files that aren't there yet, each into its folder. One call at a time, in all the Halos that run:
/// the models share files, and two that write the same one would spoil it.
pub fn fetch_all(files: &[(PathBuf, &Download)], at: Progress) -> Result<(), String> {
    let held = crate::turn::held("get")?;
    while held.try_lock().is_err() {
        at(0.0)?;
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    // Only now: another download may have brought some of them.
    let files: Vec<_> = files.iter().filter(|(dir, p)| !dir.join(p.file).is_file()).collect();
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

fn fetch(p: &Download, dir: &Path, at: &dyn Fn(u64) -> Result<(), String>) -> Result<(), String> {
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
        // Ends with Halos: what it left would go on writing the file that the next try goes on with.
        let mut run = crate::Held::new(quiet(&mut c).spawn().map_err(|e| format!("Can't download: {e}"))?);
        let ok = loop {
            if let Some(s) = run.child.try_wait().map_err(|e| e.to_string())? {
                break s.success();
            }
            at(have())?;
            std::thread::sleep(std::time::Duration::from_millis(200));
        };
        if ok {
            break;
        }
        why.clear();
        let _ = run.child.stderr.take().map(|mut e| e.read_to_string(&mut why));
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

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}
