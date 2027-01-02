//! Whose turn it is. One model works at a time on this computer, whichever Halos asked (the
//! app, a second window, `halos-mcp`): a file that only one of them can hold says which.
//! Windows lets go of it when its holder ends, however that happens.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use crate::Part;

/// `HALOS_ENCORE` names another place, for tests.
fn folder() -> PathBuf {
    if let Some(d) = std::env::var_os("HALOS_ENCORE") {
        return d.into();
    }
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Halos").join("Encore")
}

fn open() -> Result<File, String> {
    held("turn")
}

/// A file that one of all the Halos that run can lock.
pub(crate) fn held(name: &str) -> Result<File, String> {
    let dir = folder();
    std::fs::create_dir_all(&dir).and_then(|()| OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(name))).map_err(|e| format!("{}: {e}", dir.display()))
}

/// Who has the turn; beside the held file, which nobody else can read.
fn sign() -> PathBuf {
    folder().join("active")
}

/// What waits for its turn in this program, and for whom.
static WAITING: Mutex<Option<(Part, Option<Part>)>> = Mutex::new(None);

fn wait_for(w: Option<(Part, Option<Part>)>) {
    *WAITING.lock().unwrap_or_else(|e| e.into_inner()) = w;
}

/// The right to work, until it is dropped.
pub struct Turn {
    _held: File,
}

impl Drop for Turn {
    fn drop(&mut self) {
        // Before the file is let go: then it may already be somebody else's sign.
        let _ = std::fs::remove_file(sign());
    }
}

/// Waits until no other model works, and has the turn then. `go_on` is asked a few times a
/// second in the meantime; an error from it gives up.
pub fn turn(part: Part, go_on: &mut dyn FnMut() -> Result<(), String>) -> Result<Turn, String> {
    let file = open()?;
    let r = loop {
        match file.try_lock() {
            Ok(()) => break Ok(()),
            Err(TryLockError::WouldBlock) => {
                wait_for(Some((part, signed())));
                if let Err(e) = go_on() {
                    break Err(e);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(TryLockError::Error(e)) => break Err(format!("{}: {e}", crate::NAME)),
        }
    };
    wait_for(None);
    r?;
    let _ = std::fs::write(sign(), part.id());
    Ok(Turn { _held: file })
}

fn signed() -> Option<Part> {
    Part::named(std::fs::read_to_string(sign()).ok()?.trim())
}

/// The model that works now, in any Halos on this computer. None: all of them are closed.
pub fn active() -> Option<Part> {
    // A sign may be left behind by a Halos that was ended; the held file never is.
    let part = signed()?;
    match open().ok()?.try_lock() {
        Err(TryLockError::WouldBlock) => Some(part),
        _ => None,
    }
}

/// What to say while a model of this program waits for another one to be done.
pub fn waiting() -> Option<String> {
    let w = *WAITING.lock().unwrap_or_else(|e| e.into_inner());
    w.map(|(_, by)| format!("Waiting for {}", by.map_or("another AI model", Part::name)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn only_one_model_is_awake_and_the_others_wait_for_it() {
        // SAFETY: the only test here that reads it.
        unsafe { std::env::set_var("HALOS_ENCORE", halos_scratch::dir().join(format!("halos-encore-{}", std::process::id()))) };
        assert_eq!(active(), None);
        let t = turn(Part::Rotoscope, &mut || Ok(())).unwrap();
        assert_eq!(active(), Some(Part::Rotoscope));
        // Another one waits, says for whom, and can be given up.
        let mut said = None;
        let e = turn(Part::Voice, &mut || {
            said = waiting();
            Err("Stopped".into())
        });
        assert_eq!((e.err().as_deref(), said.as_deref()), (Some("Stopped"), Some("Waiting for Rotoscope")));
        assert_eq!((waiting(), active()), (None, Some(Part::Rotoscope)));
        drop(t);
        assert_eq!(active(), None, "nothing is awake once the work is done");
        // Many at once: never two.
        let (now, most, done) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
        std::thread::scope(|s| {
            for p in Part::ALL {
                let (now, most, done) = (&now, &most, &done);
                s.spawn(move || {
                    let _t = turn(p, &mut || Ok(())).unwrap();
                    most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(15));
                    now.fetch_sub(1, Ordering::SeqCst);
                    done.fetch_add(1, Ordering::SeqCst);
                });
            }
        });
        assert_eq!((most.into_inner(), done.into_inner()), (1, 6));
        // A sign left behind by a Halos that was ended means nothing.
        std::fs::write(sign(), "rotoscope").unwrap();
        assert_eq!(active(), None);
        // Downloads wait for each other too, and don't get again what another one brought.
        let dir = folder().join("model");
        std::fs::create_dir_all(&dir).unwrap();
        let p = crate::get::Download { file: "a.bin", url: "https://127.0.0.1:9/a.bin", range: None, size: 3, sha256: "" };
        let first = held("get").unwrap();
        first.try_lock().unwrap();
        let asked = AtomicUsize::new(0);
        let get = |stop: bool| {
            crate::get::fetch_all(&[(dir.clone(), &p)], &|_| {
                asked.fetch_add(1, Ordering::SeqCst);
                if stop { Err("Stopped".into()) } else { Ok(()) }
            })
        };
        assert_eq!(get(true), Err("Stopped".into()));
        std::thread::scope(|s| {
            let second = s.spawn(|| get(false));
            while asked.load(Ordering::SeqCst) < 2 {
                std::thread::sleep(Duration::from_millis(5));
            }
            std::fs::write(dir.join("a.bin"), "abc").unwrap();
            drop(first);
            assert_eq!(second.join().unwrap(), Ok(()));
        });
        let _ = std::fs::remove_dir_all(folder());
    }

    #[test]
    fn every_part_has_a_word_of_its_own() {
        for p in Part::ALL {
            assert_eq!((Part::named(p.id()), Part::named(p.name())), (Some(p), Some(p)));
        }
        assert_eq!(Part::named("toaster"), None);
    }
}
