//! Effects made by others: VST3 and CLAP plug-ins, run inside Halos and moved with its own
//! controls. New files are first looked at by a second Halos (see [`check`]), so one that
//! crashes doesn't take the project with it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use clap_sys::audio_buffer::clap_audio_buffer;
use clap_sys::entry::clap_plugin_entry;
use clap_sys::events::*;
use clap_sys::ext::latency::{CLAP_EXT_LATENCY, clap_plugin_latency};
use clap_sys::ext::params::*;
use clap_sys::ext::tail::{CLAP_EXT_TAIL, clap_plugin_tail};
use clap_sys::factory::plugin_factory::{CLAP_PLUGIN_FACTORY_ID, clap_plugin_factory};
use clap_sys::host::clap_host;
use clap_sys::plugin::clap_plugin;
use clap_sys::process::clap_process;
use clap_sys::version::CLAP_VERSION;
use halos_core::sound::Plugin;
use vst3::Steinberg::Vst::*;
use vst3::Steinberg::*;
use vst3::{Class, ComPtr, ComWrapper};

use crate::filters::{RATE, S};
use crate::fx::Fx;

/// Samples given to a plug-in at once.
const BLOCK: usize = 512;
/// More controls than this nobody can use from a list.
const MOST: usize = 128;

/// Where plug-ins are usually installed.
pub fn folders() -> Vec<PathBuf> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let mut out = Vec::new();
    if cfg!(windows) {
        for (k, sub) in [("CommonProgramFiles", ""), ("LOCALAPPDATA", "Programs/Common")] {
            if let Some(d) = env(k) {
                out.push(d.join(sub).join("VST3"));
                out.push(d.join(sub).join("CLAP"));
            }
        }
    } else if cfg!(target_os = "macos") {
        out.extend(["/Library/Audio/Plug-Ins/VST3", "/Library/Audio/Plug-Ins/CLAP"].map(PathBuf::from));
    } else {
        out.extend(["/usr/lib/vst3", "/usr/lib/clap"].map(PathBuf::from));
        if let Some(h) = env("HOME") {
            out.extend([h.join(".vst3"), h.join(".clap")]);
        }
    }
    out
}

/// The plug-in files in some folders and what is in them.
pub fn look(dirs: &[PathBuf]) -> Vec<PathBuf> {
    fn go(d: &Path, deep: usize, out: &mut Vec<PathBuf>) {
        let Ok(all) = std::fs::read_dir(d) else { return };
        for e in all.flatten() {
            let p = e.path();
            let ours = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("vst3") || x.eq_ignore_ascii_case("clap"));
            if p.is_dir() {
                // A VST3 can be a folder with the real file inside.
                let inner = ["x86_64-win", "arm64-win", "x86_64-linux", "MacOS"].iter().map(|a| p.join("Contents").join(a)).find(|a| a.is_dir());
                match inner.filter(|_| ours) {
                    Some(a) => out.extend(std::fs::read_dir(a).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).take(1)),
                    None if deep > 0 => go(&p, deep - 1, out),
                    None => {}
                }
            } else if ours {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    dirs.iter().for_each(|d| go(d, 4, &mut out));
    out.sort();
    out.dedup();
    out
}

/// Looks through folders: the plug-ins found, and what couldn't be opened. Each is looked
/// at by this program once more (see [`CHECK`]): one that crashes takes nothing with it.
pub fn look_all(dirs: &[PathBuf], work: &crate::measure::Work) -> Result<(Vec<Plugin>, Vec<String>), String> {
    let files = look(dirs);
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let (mut found, mut bad) = (Vec::new(), Vec::new());
    for (i, f) in files.iter().enumerate() {
        work.at(i as f64 / files.len() as f64)?;
        match check(&me, f) {
            Ok(p) => found.extend(p),
            Err(e) => bad.push(e),
        }
    }
    Ok((found, bad))
}

/// The argument that makes Halos only look at one plug-in, write down what it is and end.
pub const CHECK: &str = "--check-plugin";

/// What is in a plug-in file, looked at by a program of its own.
pub fn check(program: &Path, file: &Path) -> Result<Vec<Plugin>, String> {
    let name = file.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
    let mut c = std::process::Command::new(program);
    c.arg(CHECK).arg(file).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let mut child = c.spawn().map_err(|e| e.to_string())?;
    let mut out = child.stdout.take().ok_or("no answer")?;
    let said = std::thread::spawn(move || {
        let mut t = String::new();
        let _ = std::io::Read::read_to_string(&mut out, &mut t);
        t
    });
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed().as_secs() > 30 => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{name} doesn't answer"));
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(15)),
            Err(e) => return Err(e.to_string()),
        }
    }
    let t = said.join().unwrap_or_default();
    // Plug-ins may write things of their own before it.
    let line = t.lines().rev().find_map(|l| l.strip_prefix("halos-plugin ")).ok_or_else(|| format!("{name} crashed"))?;
    match line.strip_prefix("failed ") {
        Some(e) => Err(e.into()),
        None => serde_json::from_str(line).map_err(|_| format!("{name} can't be read")),
    }
}

/// The other side of [`check`].
pub fn answer(file: &Path) {
    use std::io::Write;
    match read(file) {
        Ok(p) => println!("halos-plugin {}", serde_json::to_string(&p).unwrap_or_default()),
        Err(e) => println!("halos-plugin failed {}", e.replace('\n', " ")),
    }
    let _ = std::io::stdout().flush();
}

/// The effects in a plug-in file, with their controls.
pub fn read(file: &Path) -> Result<Vec<Plugin>, String> {
    let lib = library(file)?;
    let mut out = Vec::new();
    match lib {
        Lib::Clap(l) => {
            for (id, name) in l.list() {
                if let Ok(c) = Clap::new(l, &id) {
                    out.push(Plugin { path: file.to_string_lossy().into(), id, name, controls: c.controls() });
                }
            }
        }
        Lib::Vst(f) => {
            for (id, name) in f.list() {
                if let Ok(v) = Vst::new(f, &id) {
                    out.push(Plugin { path: file.to_string_lossy().into(), id: hex(&id), name, controls: v.controls.iter().map(|c| c.0.clone()).collect() });
                }
            }
        }
    }
    if out.is_empty() { Err(format!("{} has no effects", file.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()))) } else { Ok(out) }
}

/// Starts one. `values` are those of its controls, in their order.
pub fn open(p: &Plugin, values: &[f32]) -> Result<Box<dyn Fx>, String> {
    let lib = library(Path::new(&p.path)).map_err(|_| format!("{} isn't installed", p.name))?;
    let mut fx: Box<dyn Fx> = match lib {
        Lib::Clap(l) => {
            let mut c = Clap::new(l, &p.id).map_err(|e| format!("{}: {e}", p.name))?;
            c.start(p)?;
            Box::new(c)
        }
        Lib::Vst(f) => {
            let mut v = Vst::new(f, &unhex(&p.id).ok_or("This plug-in has a broken name")?).map_err(|e| format!("{}: {e}", p.name))?;
            v.start(p)?;
            Box::new(v)
        }
    };
    fx.set(values);
    Ok(fx)
}

fn hex(id: &TUID) -> String {
    id.iter().map(|b| format!("{:02x}", *b as u8)).collect()
}

fn unhex(s: &str) -> Option<TUID> {
    let mut out = [0; 16];
    if s.len() != 32 {
        return None;
    }
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()? as c_char;
    }
    Some(out)
}

#[derive(Clone, Copy)]
enum Lib {
    Clap(&'static ClapLib),
    Vst(&'static VstLib),
}

/// Opened files. They stay open: plug-ins don't like to be closed.
fn library(file: &Path) -> Result<Lib, String> {
    static OPEN: OnceLock<Mutex<HashMap<PathBuf, Lib>>> = OnceLock::new();
    let mut open = OPEN.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(l) = open.get(file) {
        return Ok(*l);
    }
    let bad = |e: &dyn std::fmt::Display| format!("{} can't be opened: {e}", file.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()));
    // SAFETY: that is what a plug-in is; the file was picked by the user.
    let lib = unsafe { libloading::Library::new(file) }.map_err(|e| bad(&e))?;
    let lib: &'static libloading::Library = Box::leak(Box::new(lib));
    let l = if file.extension().is_some_and(|x| x.eq_ignore_ascii_case("clap")) { Lib::Clap(Box::leak(Box::new(ClapLib::new(lib, file).map_err(|e| bad(&e))?))) } else { Lib::Vst(Box::leak(Box::new(VstLib::new(lib).map_err(|e| bad(&e))?))) };
    open.insert(file.to_path_buf(), l);
    Ok(l)
}

/// Samples side by side, as plug-ins want them.
struct Lanes {
    /// Channels of each input and output.
    ins: Vec<Vec<Vec<f32>>>,
    outs: Vec<Vec<Vec<f32>>>,
    in_ptr: Vec<Vec<*mut f32>>,
    out_ptr: Vec<Vec<*mut f32>>,
}

impl Lanes {
    fn new(ins: &[usize], outs: &[usize]) -> Lanes {
        let make = |n: &[usize]| n.iter().map(|c| vec![vec![0.0f32; BLOCK]; *c]).collect::<Vec<_>>();
        let mut l = Lanes { ins: make(ins), outs: make(outs), in_ptr: Vec::new(), out_ptr: Vec::new() };
        let ptr = |b: &mut Vec<Vec<Vec<f32>>>| b.iter_mut().map(|b| b.iter_mut().map(|c| c.as_mut_ptr()).collect()).collect();
        l.in_ptr = ptr(&mut l.ins);
        l.out_ptr = ptr(&mut l.outs);
        l
    }

    fn put(&mut self, x: &[S]) {
        if let Some(b) = self.ins.first_mut() {
            let one = b.len() == 1;
            for (k, c) in b.iter_mut().enumerate() {
                for (o, s) in c.iter_mut().zip(x) {
                    *o = if one { (s[0] + s[1]) / 2.0 } else { s.get(k).copied().unwrap_or(0.0) };
                }
            }
        }
        self.outs.iter_mut().flatten().for_each(|c| c.fill(0.0));
    }

    fn take(&self, x: &mut [S]) {
        let Some(b) = self.outs.first().filter(|b| !b.is_empty()) else { return };
        let (l, r) = (&b[0], b.get(1).unwrap_or(&b[0]));
        for (i, s) in x.iter_mut().enumerate() {
            // Something broken must not be heard.
            let ok = |v: f32| if v.is_finite() { v.clamp(-8.0, 8.0) } else { 0.0 };
            *s = [ok(l[i]), ok(r[i])];
        }
    }
}

// ---------------------------------------------------------------------------------
// CLAP

struct ClapLib {
    factory: *const clap_plugin_factory,
}

unsafe impl Send for ClapLib {}
unsafe impl Sync for ClapLib {}

fn text(p: *const c_char) -> String {
    if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
}

impl ClapLib {
    fn new(lib: &'static libloading::Library, file: &Path) -> Result<ClapLib, String> {
        unsafe {
            let e = lib.get::<*const clap_plugin_entry>(b"clap_entry\0").map_err(|_| "it isn't a plug-in")?;
            let e = &**e;
            let path = CString::new(file.to_string_lossy().as_bytes()).map_err(|_| "a strange path")?;
            if !e.init.is_some_and(|f| f(path.as_ptr())) {
                return Err("it didn't start".into());
            }
            let f = e.get_factory.map_or(std::ptr::null(), |f| f(CLAP_PLUGIN_FACTORY_ID.as_ptr())) as *const clap_plugin_factory;
            if f.is_null() { Err("there is nothing in it".into()) } else { Ok(ClapLib { factory: f }) }
        }
    }

    /// Effects only: no instruments.
    fn list(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        unsafe {
            let f = &*self.factory;
            for i in 0..f.get_plugin_count.map_or(0, |n| n(self.factory)) {
                let d = f.get_plugin_descriptor.map_or(std::ptr::null(), |g| g(self.factory, i));
                if d.is_null() {
                    continue;
                }
                let d = &*d;
                let mut is = Vec::new();
                let mut k = d.features;
                while !k.is_null() && !(*k).is_null() {
                    is.push(text(*k));
                    k = k.add(1);
                }
                if !is.iter().any(|f| f == "instrument" || f == "note-effect") {
                    out.push((text(d.id), text(d.name)));
                }
            }
        }
        out
    }
}

unsafe extern "C" fn no_extension(_: *const clap_host, _: *const c_char) -> *const c_void {
    std::ptr::null()
}

unsafe extern "C" fn ask_later(_: *const clap_host) {}

fn host() -> *const clap_host {
    static HOST: OnceLock<clap_host> = OnceLock::new();
    HOST.get_or_init(|| clap_host { clap_version: CLAP_VERSION, host_data: std::ptr::null_mut(), name: c"Halos".as_ptr(), vendor: c"Halos".as_ptr(), url: c"".as_ptr(), version: c"1".as_ptr(), get_extension: Some(no_extension), request_restart: Some(ask_later), request_process: Some(ask_later), request_callback: Some(ask_later) })
}

struct Clap {
    p: *const clap_plugin,
    ids: Vec<u32>,
    values: Vec<f32>,
    events: Vec<clap_event_param_value>,
    lanes: Lanes,
    late: usize,
    rings: f32,
    running: bool,
}

unsafe impl Send for Clap {}

unsafe extern "C" fn how_many(l: *const clap_input_events) -> u32 {
    unsafe { (*((*l).ctx as *const Vec<clap_event_param_value>)).len() as u32 }
}

unsafe extern "C" fn which(l: *const clap_input_events, i: u32) -> *const clap_event_header {
    unsafe { (&*((*l).ctx as *const Vec<clap_event_param_value>)).get(i as usize).map_or(std::ptr::null(), |e| &e.header) }
}

unsafe extern "C" fn thanks(_: *const clap_output_events, _: *const clap_event_header) -> bool {
    true
}

impl Clap {
    fn new(l: &ClapLib, id: &str) -> Result<Clap, String> {
        unsafe {
            let id = CString::new(id).map_err(|_| "a strange name")?;
            let p = (*l.factory).create_plugin.map_or(std::ptr::null(), |f| f(l.factory, host(), id.as_ptr()));
            if p.is_null() {
                return Err("it isn't in its file".into());
            }
            let c = Clap { p, ids: Vec::new(), values: Vec::new(), events: Vec::new(), lanes: Lanes::new(&[], &[]), late: 0, rings: 0.0, running: false };
            if !(*p).init.is_some_and(|f| f(p)) {
                return Err("it didn't start".into());
            }
            Ok(c)
        }
    }

    fn part<T>(&self, id: &CStr) -> Option<&T> {
        unsafe { ((*self.p).get_extension?(self.p, id.as_ptr()) as *const T).as_ref() }
    }

    fn controls(&self) -> Vec<(u32, String, f32, f32, f32)> {
        let Some(x) = self.part::<clap_plugin_params>(CLAP_EXT_PARAMS) else { return Vec::new() };
        let mut out = Vec::new();
        unsafe {
            for i in 0..x.count.map_or(0, |f| f(self.p)) {
                let mut info: clap_param_info = std::mem::zeroed();
                if !x.get_info.is_some_and(|f| f(self.p, i, &mut info)) || info.flags & (CLAP_PARAM_IS_HIDDEN | CLAP_PARAM_IS_READONLY | CLAP_PARAM_IS_BYPASS) != 0 || info.max_value <= info.min_value {
                    continue;
                }
                out.push((info.id, text(info.name.as_ptr()), info.min_value as f32, info.max_value as f32, info.default_value as f32));
            }
        }
        out.truncate(MOST);
        out
    }

    fn start(&mut self, p: &Plugin) -> Result<(), String> {
        use clap_sys::ext::audio_ports::{CLAP_EXT_AUDIO_PORTS, clap_audio_port_info, clap_plugin_audio_ports};
        self.ids = p.controls.iter().map(|c| c.0).collect();
        let ports = |out: bool| -> Vec<usize> {
            let Some(x) = self.part::<clap_plugin_audio_ports>(CLAP_EXT_AUDIO_PORTS) else { return vec![2] };
            unsafe {
                let n = x.count.map_or(0, |f| f(self.p, !out));
                (0..n)
                    .map(|i| {
                        let mut a: clap_audio_port_info = std::mem::zeroed();
                        let _ = x.get.is_some_and(|f| f(self.p, i, !out, &mut a));
                        a.channel_count as usize
                    })
                    .collect()
            }
        };
        let (a, b) = (ports(false), ports(true));
        self.lanes = Lanes::new(&a, &b);
        unsafe {
            if !(*self.p).activate.is_some_and(|f| f(self.p, RATE as f64, 1, BLOCK as u32)) || !(*self.p).start_processing.is_some_and(|f| f(self.p)) {
                return Err(format!("{} doesn't start", p.name));
            }
        }
        self.running = true;
        self.late = self.part::<clap_plugin_latency>(CLAP_EXT_LATENCY).and_then(|x| x.get).map_or(0, |f| unsafe { f(self.p) as usize });
        self.rings = self.part::<clap_plugin_tail>(CLAP_EXT_TAIL).and_then(|x| x.get).map_or(0.0, |f| unsafe { (f(self.p) as f32 / RATE as f32).min(20.0) });
        Ok(())
    }
}

impl Fx for Clap {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        for (k, x) in buf.chunks_mut(BLOCK).enumerate() {
            self.lanes.put(x);
            unsafe {
                let bus = |p: &mut Vec<Vec<*mut f32>>| p.iter_mut().map(|c| clap_audio_buffer { data32: c.as_mut_ptr(), data64: std::ptr::null_mut(), channel_count: c.len() as u32, latency: 0, constant_mask: 0 }).collect::<Vec<_>>();
                let ins = bus(&mut self.lanes.in_ptr);
                let mut outs = bus(&mut self.lanes.out_ptr);
                let come = clap_input_events { ctx: &mut self.events as *mut _ as *mut c_void, size: Some(how_many), get: Some(which) };
                let go = clap_output_events { ctx: std::ptr::null_mut(), try_push: Some(thanks) };
                let d = clap_process { steady_time: (pos + (k * BLOCK) as i64).max(0), frames_count: x.len() as u32, transport: std::ptr::null(), audio_inputs: ins.as_ptr(), audio_outputs: outs.as_mut_ptr(), audio_inputs_count: ins.len() as u32, audio_outputs_count: outs.len() as u32, in_events: &come, out_events: &go };
                if (*self.p).process.map_or(0, |f| f(self.p, &d)) != 0 {
                    self.lanes.take(x);
                }
            }
            self.events.clear();
        }
    }

    fn set(&mut self, v: &[f32]) {
        for (i, id) in self.ids.iter().enumerate() {
            let Some(&new) = v.get(i) else { break };
            if self.values.get(i) != Some(&new) {
                let header = clap_event_header { size: size_of::<clap_event_param_value>() as u32, time: 0, space_id: CLAP_CORE_EVENT_SPACE_ID, type_: CLAP_EVENT_PARAM_VALUE, flags: 0 };
                self.events.push(clap_event_param_value { header, param_id: *id, cookie: std::ptr::null_mut(), note_id: -1, port_index: -1, channel: -1, key: -1, value: new as f64 });
            }
        }
        self.values = v.to_vec();
    }

    fn delay(&self) -> usize {
        self.late
    }

    fn tail(&self) -> f32 {
        self.rings
    }
}

impl Drop for Clap {
    fn drop(&mut self) {
        unsafe {
            let p = &*self.p;
            if self.running {
                p.stop_processing.map(|f| f(self.p));
                p.deactivate.map(|f| f(self.p));
            }
            p.destroy.map(|f| f(self.p));
        }
    }
}

// ---------------------------------------------------------------------------------
// VST3

struct VstLib {
    factory: ComPtr<IPluginFactory>,
}

unsafe impl Send for VstLib {}
unsafe impl Sync for VstLib {}

/// What plug-ins may ask about us.
struct Us;

impl Class for Us {
    type Interfaces = (IHostApplication,);
}

#[allow(non_snake_case)]
impl IHostApplicationTrait for Us {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        unsafe {
            (*name).fill(0);
            "Halos".encode_utf16().enumerate().for_each(|(i, c)| (*name)[i] = c as TChar);
        }
        kResultOk
    }

    unsafe fn createInstance(&self, _: *mut TUID, _: *mut TUID, obj: *mut *mut c_void) -> tresult {
        unsafe { *obj = std::ptr::null_mut() };
        kNotImplemented
    }
}

/// Bytes in memory, for one half of a plug-in to tell the other how it is set.
#[derive(Default)]
struct Bytes(RefCell<(Vec<u8>, usize)>);

impl Class for Bytes {
    type Interfaces = (IBStream,);
}

impl IBStreamTrait for Bytes {
    unsafe fn read(&self, b: *mut c_void, n: int32, got: *mut int32) -> tresult {
        let mut s = self.0.borrow_mut();
        let k = (n.max(0) as usize).min(s.0.len().saturating_sub(s.1));
        unsafe {
            std::ptr::copy_nonoverlapping(s.0.as_ptr().add(s.1.min(s.0.len())), b as *mut u8, k);
            if !got.is_null() {
                *got = k as int32;
            }
        }
        s.1 += k;
        kResultOk
    }

    unsafe fn write(&self, b: *mut c_void, n: int32, did: *mut int32) -> tresult {
        let mut s = self.0.borrow_mut();
        let (at, n) = (s.1, n.max(0) as usize);
        if s.0.len() < at + n {
            s.0.resize(at + n, 0);
        }
        unsafe {
            std::ptr::copy_nonoverlapping(b as *const u8, s.0.as_mut_ptr().add(at), n);
            if !did.is_null() {
                *did = n as int32;
            }
        }
        s.1 += n;
        kResultOk
    }

    unsafe fn seek(&self, pos: int64, mode: int32, out: *mut int64) -> tresult {
        let mut s = self.0.borrow_mut();
        let from = match mode {
            1 => s.1 as i64,
            2 => s.0.len() as i64,
            _ => 0,
        };
        s.1 = (from + pos).max(0) as usize;
        if !out.is_null() {
            unsafe { *out = s.1 as i64 };
        }
        kResultOk
    }

    unsafe fn tell(&self, out: *mut int64) -> tresult {
        unsafe { *out = self.0.borrow().1 as i64 };
        kResultOk
    }
}

/// One control that moved: its new value at the start of a block.
struct Moved(ParamID, Cell<f64>);

impl Class for Moved {
    type Interfaces = (IParamValueQueue,);
}

#[allow(non_snake_case)]
impl IParamValueQueueTrait for Moved {
    unsafe fn getParameterId(&self) -> ParamID {
        self.0
    }

    unsafe fn getPointCount(&self) -> int32 {
        1
    }

    unsafe fn getPoint(&self, i: int32, at: *mut int32, v: *mut ParamValue) -> tresult {
        if i != 0 {
            return kInvalidArgument;
        }
        unsafe {
            *at = 0;
            *v = self.1.get();
        }
        kResultOk
    }

    unsafe fn addPoint(&self, _: int32, v: ParamValue, i: *mut int32) -> tresult {
        self.1.set(v);
        if !i.is_null() {
            unsafe { *i = 0 };
        }
        kResultOk
    }
}

#[derive(Default)]
struct Moves(RefCell<Vec<ComPtr<IParamValueQueue>>>);

impl Class for Moves {
    type Interfaces = (IParameterChanges,);
}

#[allow(non_snake_case)]
impl IParameterChangesTrait for Moves {
    unsafe fn getParameterCount(&self) -> int32 {
        self.0.borrow().len() as int32
    }

    unsafe fn getParameterData(&self, i: int32) -> *mut IParamValueQueue {
        self.0.borrow().get(i as usize).map_or(std::ptr::null_mut(), |q| q.as_ptr())
    }

    unsafe fn addParameterData(&self, id: *const ParamID, i: *mut int32) -> *mut IParamValueQueue {
        let Some(q) = ComWrapper::new(Moved(unsafe { *id }, Cell::new(0.0))).to_com_ptr::<IParamValueQueue>() else { return std::ptr::null_mut() };
        let p = q.as_ptr();
        let mut all = self.0.borrow_mut();
        all.push(q);
        if !i.is_null() {
            unsafe { *i = all.len() as int32 - 1 };
        }
        p
    }
}

fn wide(s: &[TChar]) -> String {
    String::from_utf16_lossy(&s.iter().take_while(|c| **c != 0).map(|c| *c as u16).collect::<Vec<_>>())
}

impl VstLib {
    fn new(lib: &'static libloading::Library) -> Result<VstLib, String> {
        unsafe {
            if let Ok(f) = lib.get::<unsafe extern "system" fn() -> bool>(b"InitDll\0") {
                f();
            }
            let f = lib.get::<unsafe extern "system" fn() -> *mut IPluginFactory>(b"GetPluginFactory\0").map_err(|_| "it isn't a plug-in")?;
            let factory = ComPtr::from_raw(f()).ok_or("there is nothing in it")?;
            if let Some(f) = factory.cast::<IPluginFactory3>() {
                f.setHostContext(us().upcast().into_raw());
            }
            Ok(VstLib { factory })
        }
    }

    fn list(&self) -> Vec<(TUID, String)> {
        let mut out = Vec::new();
        unsafe {
            let more = self.factory.cast::<IPluginFactory2>();
            for i in 0..self.factory.countClasses() {
                let mut c: PClassInfo = std::mem::zeroed();
                if self.factory.getClassInfo(i, &mut c) != kResultOk || text(c.category.as_ptr()) != "Audio Module Class" {
                    continue;
                }
                let mut d: PClassInfo2 = std::mem::zeroed();
                if let Some(m) = &more
                    && m.getClassInfo2(i, &mut d) == kResultOk
                    && text(d.subCategories.as_ptr()).split('|').any(|s| s == "Instrument")
                {
                    continue;
                }
                out.push((c.cid, text(c.name.as_ptr())));
            }
        }
        out
    }

    fn make<I: vst3::Interface>(&self, cid: &TUID, iid: &TUID) -> Option<ComPtr<I>> {
        let mut o = std::ptr::null_mut();
        unsafe {
            if self.factory.createInstance(cid.as_ptr(), iid.as_ptr(), &mut o) != kResultOk {
                return None;
            }
            ComPtr::from_raw(o as *mut I)
        }
    }
}

fn us() -> ComPtr<IHostApplication> {
    ComWrapper::new(Us).to_com_ptr::<IHostApplication>().expect("it is one")
}

/// A control as we show it, and how it counts from 0 to 1.
type Control = ((u32, String, f32, f32, f32), Vec<f32>);

struct Vst {
    c: ComPtr<IComponent>,
    p: ComPtr<IAudioProcessor>,
    edit: Option<ComPtr<IEditController>>,
    /// The two halves are one object.
    one: bool,
    controls: Vec<Control>,
    order: Vec<usize>,
    values: Vec<f32>,
    next: Vec<(u32, f64)>,
    lanes: Lanes,
    late: usize,
    rings: f32,
    running: bool,
}

unsafe impl Send for Vst {}

impl Vst {
    fn new(l: &VstLib, id: &TUID) -> Result<Vst, String> {
        unsafe {
            let c = l.make::<IComponent>(id, &IComponent_iid).ok_or("it isn't in its file")?;
            let ctx = us();
            if c.initialize(ctx.as_ptr() as *mut FUnknown) != kResultOk {
                return Err("it didn't start".into());
            }
            let p = c.cast::<IAudioProcessor>().ok_or("it doesn't work on sound")?;
            let mut edit = c.cast::<IEditController>();
            let one = edit.is_some();
            if edit.is_none() {
                let mut cid: TUID = [0; 16];
                if c.getControllerClassId(&mut cid) == kResultOk {
                    edit = l.make::<IEditController>(&cid, &IEditController_iid).filter(|e| e.initialize(ctx.as_ptr() as *mut FUnknown) == kResultOk);
                }
                if let Some(e) = &edit {
                    if let (Some(a), Some(b)) = (c.cast::<IConnectionPoint>(), e.cast::<IConnectionPoint>()) {
                        a.connect(b.as_ptr());
                        b.connect(a.as_ptr());
                    }
                    // Both start from the same settings.
                    let w = ComWrapper::new(Bytes::default());
                    if let Some(s) = w.to_com_ptr::<IBStream>()
                        && c.getState(s.as_ptr()) == kResultOk
                    {
                        w.0.borrow_mut().1 = 0;
                        e.setComponentState(s.as_ptr());
                    }
                }
            }
            let mut v = Vst { c, p, edit, one, controls: Vec::new(), order: Vec::new(), values: Vec::new(), next: Vec::new(), lanes: Lanes::new(&[], &[]), late: 0, rings: 0.0, running: false };
            v.controls = v.find();
            Ok(v)
        }
    }

    fn find(&self) -> Vec<Control> {
        let Some(e) = &self.edit else { return Vec::new() };
        let mut out = Vec::new();
        unsafe {
            for i in 0..e.getParameterCount() {
                let mut p: ParameterInfo = std::mem::zeroed();
                if e.getParameterInfo(i, &mut p) != kResultOk || p.flags & (2 | 16 | 32768 | 65536) != 0 {
                    continue;
                }
                let at = |v: f64| e.normalizedParamToPlain(p.id, v) as f32;
                let (mut lo, mut hi) = (at(0.0), at(1.0));
                if !(lo.is_finite() && hi.is_finite()) || lo >= hi {
                    (lo, hi) = (0.0, 1.0);
                }
                // Some count in curves: kept as a table, to go back exactly.
                let line = (0..=64).map(|k| at(k as f64 / 64.0)).collect::<Vec<f32>>();
                let start = at(p.defaultNormalizedValue).clamp(lo, hi);
                let unit = wide(&p.units);
                let name = wide(&p.title);
                out.push(((p.id, if unit.is_empty() { name } else { format!("{name}, {unit}") }, lo, hi, start), line));
                if out.len() == MOST {
                    break;
                }
            }
        }
        out
    }

    fn start(&mut self, p: &Plugin) -> Result<(), String> {
        self.order = p.controls.iter().map(|c| self.controls.iter().position(|m| m.0.0 == c.0).unwrap_or(usize::MAX)).collect();
        unsafe {
            let count = |d: BusDirection| self.c.getBusCount(MediaTypes_::kAudio as MediaType, d).max(0);
            let (i, o) = (BusDirections_::kInput as BusDirection, BusDirections_::kOutput as BusDirection);
            let (ni, no) = (count(i), count(o));
            if no == 0 || ni == 0 {
                return Err(format!("{} doesn't work on sound", p.name));
            }
            // Two sides everywhere, if it can.
            let mut a = vec![3u64; ni as usize];
            let mut b = vec![3u64; no as usize];
            self.p.setBusArrangements(a.as_mut_ptr(), ni, b.as_mut_ptr(), no);
            let channels = |d: BusDirection, n: int32| -> Vec<usize> {
                (0..n)
                    .map(|k| {
                        let mut s = 0u64;
                        if self.p.getBusArrangement(d, k, &mut s) == kResultOk {
                            return s.count_ones() as usize;
                        }
                        let mut b: BusInfo = std::mem::zeroed();
                        self.c.getBusInfo(MediaTypes_::kAudio as MediaType, d, k, &mut b);
                        b.channelCount.max(0) as usize
                    })
                    .collect()
            };
            let (a, b) = (channels(i, ni), channels(o, no));
            self.lanes = Lanes::new(&a, &b);
            let mut s = ProcessSetup { processMode: ProcessModes_::kRealtime as int32, symbolicSampleSize: SymbolicSampleSizes_::kSample32 as int32, maxSamplesPerBlock: BLOCK as int32, sampleRate: RATE as f64 };
            self.p.setupProcessing(&mut s);
            self.c.activateBus(MediaTypes_::kAudio as MediaType, i, 0, 1);
            self.c.activateBus(MediaTypes_::kAudio as MediaType, o, 0, 1);
            if self.c.setActive(1) != kResultOk {
                return Err(format!("{} doesn't start", p.name));
            }
            self.p.setProcessing(1);
            self.running = true;
            self.late = self.p.getLatencySamples() as usize;
            self.rings = (self.p.getTailSamples() as f32 / RATE as f32).min(20.0);
        }
        Ok(())
    }
}

/// Back from what is shown to 0..1.
fn normal(line: &[f32], v: f32) -> f64 {
    let n = line.len() - 1;
    if line[n] == line[0] {
        return v.clamp(0.0, 1.0) as f64;
    }
    let up = line[n] > line[0];
    let k = line.windows(2).position(|w| if up { v <= w[1] } else { v >= w[1] }).unwrap_or(n - 1);
    let (a, b) = (line[k], line[k + 1]);
    ((k as f32 + if a == b { 0.0 } else { ((v - a) / (b - a)).clamp(0.0, 1.0) }) / n as f32) as f64
}

impl Fx for Vst {
    fn run(&mut self, pos: i64, buf: &mut [S]) {
        for (k, x) in buf.chunks_mut(BLOCK).enumerate() {
            self.lanes.put(x);
            let moves = ComWrapper::new(Moves(RefCell::new(self.next.drain(..).filter_map(|(id, v)| ComWrapper::new(Moved(id, Cell::new(v))).to_com_ptr::<IParamValueQueue>()).collect())));
            let back = ComWrapper::new(Moves::default());
            unsafe {
                let bus = |p: &mut Vec<Vec<*mut f32>>| {
                    p.iter_mut()
                        .map(|c| {
                            let mut b: AudioBusBuffers = std::mem::zeroed();
                            b.numChannels = c.len() as int32;
                            b.__field0.channelBuffers32 = c.as_mut_ptr();
                            b
                        })
                        .collect::<Vec<_>>()
                };
                let mut ins = bus(&mut self.lanes.in_ptr);
                let mut outs = bus(&mut self.lanes.out_ptr);
                let mut ctx: ProcessContext = std::mem::zeroed();
                ctx.sampleRate = RATE as f64;
                ctx.projectTimeSamples = pos + (k * BLOCK) as i64;
                // Playing, with a tempo and a time signature.
                ctx.state = 1 << 1 | 1 << 10 | 1 << 13;
                (ctx.tempo, ctx.timeSigNumerator, ctx.timeSigDenominator) = (120.0, 4, 4);
                let mut d: ProcessData = std::mem::zeroed();
                d.processMode = ProcessModes_::kRealtime as int32;
                d.symbolicSampleSize = SymbolicSampleSizes_::kSample32 as int32;
                d.numSamples = x.len() as int32;
                (d.numInputs, d.numOutputs) = (ins.len() as int32, outs.len() as int32);
                (d.inputs, d.outputs) = (ins.as_mut_ptr(), outs.as_mut_ptr());
                let (a, b) = (moves.to_com_ptr::<IParameterChanges>(), back.to_com_ptr::<IParameterChanges>());
                d.inputParameterChanges = a.as_ref().map_or(std::ptr::null_mut(), |p| p.as_ptr());
                d.outputParameterChanges = b.as_ref().map_or(std::ptr::null_mut(), |p| p.as_ptr());
                d.processContext = &mut ctx;
                if self.p.process(&mut d) == kResultOk {
                    self.lanes.take(x);
                }
            }
        }
    }

    fn set(&mut self, v: &[f32]) {
        for (i, at) in self.order.iter().enumerate() {
            let (Some(&new), Some(c)) = (v.get(i), self.controls.get(*at)) else { continue };
            if self.values.get(i) != Some(&new) {
                let n = normal(&c.1, new);
                self.next.push((c.0.0, n));
                if let Some(e) = &self.edit {
                    unsafe { e.setParamNormalized(c.0.0, n) };
                }
            }
        }
        self.values = v.to_vec();
    }

    fn delay(&self) -> usize {
        self.late
    }

    fn tail(&self) -> f32 {
        self.rings
    }
}

impl Drop for Vst {
    fn drop(&mut self) {
        unsafe {
            if self.running {
                self.p.setProcessing(0);
                self.c.setActive(0);
            }
            if let Some(e) = self.edit.as_ref().filter(|_| !self.one) {
                if let (Some(a), Some(b)) = (self.c.cast::<IConnectionPoint>(), e.cast::<IConnectionPoint>()) {
                    a.disconnect(b.as_ptr());
                    b.disconnect(a.as_ptr());
                }
                e.terminate();
            }
            self.c.terminate();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::amp;

    /// Our own test plug-in (`examples/test_plugin.rs`), once as each kind. Made on demand.
    fn ours() -> &'static [PathBuf; 2] {
        static MADE: OnceLock<[PathBuf; 2]> = OnceLock::new();
        MADE.get_or_init(|| {
            // `cargo test` makes it along with the tests. Where it didn't (`--lib`), it is
            // made now, in the same build folder.
            let built = std::env::current_exe().unwrap().ancestors().nth(2).unwrap().to_path_buf();
            let dll = built.join("examples").join(if cfg!(windows) { "test_plugin.dll" } else { "libtest_plugin.so" });
            let here = Path::new(env!("CARGO_MANIFEST_DIR"));
            let when = |p: &Path| p.metadata().and_then(|m| m.modified()).ok();
            if when(&dll) < when(&here.join("examples/test_plugin.rs")) {
                let mut c = std::process::Command::new(env!("CARGO"));
                c.args(["build", "--offline", "-q", "--example", "test_plugin", "--target-dir"]).arg(built.parent().unwrap()).current_dir(here);
                if built.ends_with("release") {
                    c.arg("--release");
                }
                assert!(c.status().unwrap().success());
            }
            let dir = halos_scratch::dir().join(format!("halos-plugins-{}", std::process::id()));
            std::fs::create_dir_all(dir.join("Two.vst3/Contents/x86_64-win")).unwrap();
            [dir.join("One.clap"), dir.join("Two.vst3/Contents/x86_64-win/Two.vst3")].map(|p| {
                std::fs::copy(&dll, &p).unwrap();
                p
            })
        })
    }

    #[test]
    fn plugins_of_both_kinds_are_found_and_run() {
        let files = ours();
        let dir = files[0].parent().unwrap().to_path_buf();
        assert_eq!(look(&[dir]), files.to_vec());
        for f in files {
            let p = &read(f).unwrap()[0];
            println!("{p:?}");
            assert_eq!((p.name.as_str(), p.controls.len()), ("Test Gain", 1), "the hidden control isn't shown, nor the instrument");
            let c = &p.controls[0];
            assert!(c.2 == -24.0 && c.3 == 24.0 && c.4.abs() < 1e-3);
            let mut fx = open(p, &[-6.0]).unwrap();
            assert_eq!(fx.delay(), 100);
            let x: Vec<S> = (0..4000).map(|i| { let v = (i as f32 * 0.05).sin(); [v, v * 0.5] }).collect();
            let mut y = x.clone();
            y.chunks_mut(700).for_each(|b| fx.run(0, b));
            for i in 100..4000 {
                assert!((y[i][0] - x[i - 100][0] * amp(-6.0)).abs() < 1e-4 && (y[i][1] - x[i - 100][1] * amp(-6.0)).abs() < 1e-4, "{i}");
            }
            // Moved while it plays.
            fx.set(&[6.0]);
            let mut z = x.clone();
            fx.run(0, &mut z);
            assert!((z[2000][0] - x[1900][0] * amp(6.0)).abs() < 1e-4);
        }
    }

    #[test]
    fn what_isnt_a_plugin_says_so() {
        let p = halos_scratch::dir().join(format!("halos-not-{}.vst3", std::process::id()));
        std::fs::write(&p, b"no").unwrap();
        assert!(read(&p).unwrap_err().contains("can't be opened"));
        let gone = Plugin { path: "C:/nowhere/Nice.clap".into(), id: "x".into(), name: "Nice".into(), controls: Vec::new() };
        assert_eq!(open(&gone, &[]).err().unwrap(), "Nice isn't installed");
        assert!(check(Path::new("C:/nowhere/halos.exe"), &p).is_err());
    }
}
