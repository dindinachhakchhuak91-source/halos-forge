//! A model at work: always a program of its own, so that a graphics driver that gives up, or
//! a card that runs out of memory, never takes the editor with it, and everything it used is
//! free again afterwards.

use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use crate::{Part, turn};

/// The program the models work in, when it isn't the one that runs (for tests).
pub static PROGRAM: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Halos itself, started once more.
pub fn program() -> Result<PathBuf, String> {
    PROGRAM.get().cloned().map_or_else(std::env::current_exe, Ok).map_err(|e| e.to_string())
}

/// A program that ends when this is dropped, with all that it started, and when Halos ends.
pub struct Held {
    pub child: Child,
    #[cfg(windows)]
    _group: Option<group::Group>,
}

impl Held {
    pub fn new(child: Child) -> Held {
        Held {
            #[cfg(windows)]
            _group: group::Group::of(&child),
            child,
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(windows)]
mod group {
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject};

    /// A Windows job: closing it (Windows does when Halos ends, in any way) ends what is in it.
    pub struct Group(HANDLE);

    // SAFETY: a handle is only a number to Windows; any thread may close it.
    unsafe impl Send for Group {}

    impl Group {
        pub fn of(child: &Child) -> Option<Group> {
            // SAFETY: plain calls with a live process handle and a struct of the size named;
            // the job's handle is owned by the Group from here on.
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if job.is_null() {
                    return None;
                }
                let job = Group(job);
                let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32) != 0 && AssignProcessToJobObject(job.0, child.as_raw_handle()) != 0;
                ok.then_some(job)
            }
        }
    }

    impl Drop for Group {
        fn drop(&mut self) {
            // SAFETY: made by CreateJobObjectW and closed once.
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// Has `program` (Halos itself) do a job of `part` in a process of its own, once it is its
/// turn, and hears its lines, those that start with `mark`, until it says "done" or
/// "failed ...". `each` also gets to say stop a few times a second when there is no line.
/// `why` is what may be wrong if it just ends.
#[allow(clippy::too_many_arguments)]
pub fn talk(part: Part, program: &Path, flag: &str, job: &str, mark: &'static str, why: &str, each: &mut dyn FnMut(Option<&str>) -> Result<(), String>) -> Result<(), String> {
    let _turn = turn(part, &mut || each(None))?;
    let mut c = Command::new(program);
    c.arg(flag);
    // A job can be longer than a command line may be.
    let long = job.len() > 8000;
    c.arg(if long { "-" } else { job }).stdin(if long { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window. Not below normal priority: on a busy computer that took five times as long.
        c.creation_flags(0x0800_0000);
    }
    let mut run = Held::new(c.spawn().map_err(|e| format!("{} can't start: {e}", crate::NAME))?);
    if let Some(mut to) = run.child.stdin.take() {
        let job = job.to_string();
        std::thread::spawn(move || to.write_all(job.as_bytes()));
    }
    let lines = run.child.stdout.take().ok_or("no answer")?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for l in std::io::BufReader::new(lines).split(b'\n').map_while(Result::ok) {
            if let Some(l) = String::from_utf8_lossy(&l).trim().strip_prefix(mark)
                && tx.send(l.to_string()).is_err()
            {
                break;
            }
        }
    });
    loop {
        let line = match rx.recv_timeout(Duration::from_millis(150)) {
            Ok(l) if l == "done" => return Ok(()),
            Ok(l) => match l.strip_prefix("failed ") {
                Some(e) => return Err(e.to_string()),
                None => Some(l),
            },
            Err(RecvTimeoutError::Timeout) => None,
            Err(_) => return Err(format!("{} stopped. {why}", crate::NAME)),
        };
        each(line.as_deref())?;
    }
}

/// The job somebody started this program with through [`talk`].
pub fn hear(job: &str) -> String {
    if job != "-" {
        return job.to_string();
    }
    let mut all = String::new();
    let _ = std::io::stdin().read_to_string(&mut all);
    all
}

/// Says a line to whoever started this program.
pub fn say(mark: &str, what: &str) {
    let mut o = std::io::stdout();
    // Nobody listens any more: the editor was closed, or the work isn't wanted.
    if writeln!(o, "{mark}{what}").and_then(|_| o.flush()).is_err() {
        std::process::exit(1);
    }
}
