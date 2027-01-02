//! Where tests keep their files. Each test program has a folder of its own among the
//! temporary files, which is removed when it ends. After a test failed it may stay, to be
//! looked at; that, and what a stopped one left, is removed by the next test program.
//!
//! For tests only: a `[dev-dependencies]` of the other crates, in no program of Halos.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

extern "C" {
    fn atexit(f: extern "C" fn()) -> i32;
}

static MINE: OnceLock<PathBuf> = OnceLock::new();
/// Locked for as long as this program runs: how others know that its folder is in use.
static SIGN: Mutex<Option<File>> = Mutex::new(None);

/// This test program's folder.
pub fn dir() -> PathBuf {
    MINE.get_or_init(|| {
        let all = std::env::temp_dir().join("halos-tests");
        let (dir, sign) = make(&all);
        *SIGN.lock().unwrap() = Some(sign);
        // SAFETY: a function of every C runtime; `tidy` doesn't unwind.
        unsafe { atexit(tidy) };
        dir
    })
    .clone()
}

/// A new folder in `all`, and the file that says it is in use, after removing those left.
fn make(all: &Path) -> (PathBuf, File) {
    fs::create_dir_all(all).unwrap();
    // One at a time, or one would take another's new folder for a left one.
    let turn = File::create(all.join("turn")).unwrap();
    turn.lock().unwrap();
    for e in fs::read_dir(all).unwrap().flatten() {
        let sign = e.path();
        if sign.extension().is_some_and(|x| x == "sign") && File::open(&sign).is_ok_and(|f| f.try_lock().is_ok()) {
            // Without its folder the sign says nothing; with it, the next one tries again.
            let dir = sign.with_extension("");
            if fs::remove_dir_all(&dir).is_ok() || !dir.exists() {
                let _ = fs::remove_file(&sign);
            }
        }
    }
    let dir = (0..).map(|n| all.join(format!("{}-{n}", std::process::id()))).find(|d| !d.with_extension("sign").exists()).unwrap();
    let sign = File::create(dir.with_extension("sign")).unwrap();
    sign.lock().unwrap();
    fs::create_dir_all(&dir).unwrap();
    (dir, sign)
}

extern "C" fn tidy() {
    if let (Some(dir), Ok(mut sign)) = (MINE.get(), SIGN.lock()) {
        // A file that is still open stays: the next test program removes it.
        if fs::remove_dir_all(dir).is_ok() {
            *sign = None;
            let _ = fs::remove_file(dir.with_extension("sign"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_left_goes_and_what_is_in_use_stays() {
        let all = dir().join("all");
        let (left, sign) = make(&all);
        fs::create_dir_all(left.join("deep")).unwrap();
        fs::write(left.join("deep/big.wav"), b"x").unwrap();
        let (used, _still) = make(&all);
        assert!(left.exists() && used.exists() && left != used);
        // Its program ended without tidying up.
        drop(sign);
        let (new, _) = make(&all);
        assert!(!left.join("deep").exists() && used.exists() && new.exists());
    }

    /// Run by the next test, as a program of its own.
    #[test]
    #[ignore = "only for a_program_removes_its_folder_when_it_ends"]
    fn another_program() {
        fs::write(dir().join("a.txt"), b"x").unwrap();
        println!("it was {}", dir().display());
        assert!(std::env::var_os("HALOS_SCRATCH_FAIL").is_none(), "on purpose");
    }

    #[test]
    fn a_program_removes_its_folder_when_it_ends() {
        let run = |fail: bool| {
            let mut c = std::process::Command::new(std::env::current_exe().unwrap());
            if fail {
                c.env("HALOS_SCRATCH_FAIL", "1");
            }
            let out = c.args(["another_program", "--ignored", "--nocapture"]).output().unwrap();
            assert_eq!(out.status.success(), !fail);
            let said = String::from_utf8_lossy(&out.stdout);
            PathBuf::from(said.lines().find_map(|l| l.split_once("it was ")).unwrap().1.trim())
        };
        let failed = run(true);
        let fine = run(false);
        for was in [failed, fine] {
            assert!(!was.exists() && !was.with_extension("sign").exists(), "{}", was.display());
        }
    }
}
