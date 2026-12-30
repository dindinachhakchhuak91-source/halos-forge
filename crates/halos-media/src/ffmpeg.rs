//! Finding and launching the FFmpeg command-line tools.
//!
//! Halos runs `ffmpeg` / `ffprobe` as separate programs and talks to them through pipes,
//! which keeps FFmpeg's (GPL) encoders out of the Halos binary and avoids a C build.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{OnceLock, RwLock};

static OVERRIDE: RwLock<Option<PathBuf>> = RwLock::new(None);
static FOUND: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Uses `dir` (the folder holding ffmpeg.exe) instead of searching. `None` searches again.
pub fn set_dir(dir: Option<PathBuf>) {
    *OVERRIDE.write().unwrap() = dir;
}

fn exe(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_string() }
}

fn search() -> Option<PathBuf> {
    let want = exe("ffmpeg");
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    // A fresh winget install adds itself to PATH only for new shells; look where it puts things.
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        dirs.push(local.join("Microsoft").join("WinGet").join("Links"));
        if let Ok(rd) = std::fs::read_dir(local.join("Microsoft").join("WinGet").join("Packages")) {
            for e in rd.flatten().filter(|e| e.file_name().to_string_lossy().to_lowercase().contains("ffmpeg")) {
                if let Ok(inner) = std::fs::read_dir(e.path()) {
                    for i in inner.flatten() {
                        dirs.push(i.path().join("bin"));
                    }
                }
            }
        }
    }
    for d in ["C:\\ffmpeg\\bin", "C:\\Program Files\\ffmpeg\\bin", "/usr/bin", "/usr/local/bin", "/opt/homebrew/bin"] {
        dirs.push(PathBuf::from(d));
    }
    if let Ok(me) = std::env::current_exe() {
        if let Some(d) = me.parent() {
            dirs.insert(0, d.to_path_buf());
        }
    }
    dirs.into_iter().find(|d| d.join(&want).is_file())
}

/// Folder holding the FFmpeg tools, if found.
pub fn dir() -> Option<PathBuf> {
    if let Some(d) = OVERRIDE.read().unwrap().clone() {
        return Some(d);
    }
    FOUND.get_or_init(search).clone()
}

pub fn available() -> bool {
    dir().is_some_and(|d| d.join(exe("ffmpeg")).is_file())
}

/// A `Command` for `ffmpeg` or `ffprobe` that doesn't flash a console window.
pub fn command(tool: &str) -> Command {
    let path = dir().map(|d| d.join(exe(tool))).unwrap_or_else(|| PathBuf::from(exe(tool)));
    let mut c = Command::new(path);
    c.stdin(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// FFmpeg's version line, e.g. "ffmpeg version 7.1 ...".
pub fn version() -> Option<String> {
    let out = command("ffmpeg").arg("-version").stdout(Stdio::piped()).output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines().next().map(str::to_string)
}

pub fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}
