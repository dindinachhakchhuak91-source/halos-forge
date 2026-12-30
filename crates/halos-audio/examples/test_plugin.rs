//! A small plug-in to test the host with: a gain that comes out 100 samples late, as CLAP
//! and as VST3 in one file.
#![allow(non_snake_case, non_upper_case_globals)]

use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_char, c_void};
use std::ptr::null;

use clap_sys::entry::clap_plugin_entry;
use clap_sys::events::*;
use clap_sys::ext::latency::{CLAP_EXT_LATENCY, clap_plugin_latency};
use clap_sys::ext::params::*;
use clap_sys::factory::plugin_factory::{CLAP_PLUGIN_FACTORY_ID, clap_plugin_factory};
use clap_sys::host::clap_host;
use clap_sys::plugin::*;
use clap_sys::process::*;
use clap_sys::version::CLAP_VERSION;
use vst3::Steinberg::Vst::*;
use vst3::Steinberg::*;
use vst3::{Class, ComRef, ComWrapper, uid};

const LATE: usize = 100;

#[derive(Default)]
struct Gain {
    db: Cell<f32>,
    held: RefCell<[Vec<f32>; 2]>,
}

impl Gain {
    unsafe fn run(&self, ins: *const *mut f32, outs: *const *mut f32, n: usize) {
        let g = 10f32.powf(self.db.get() / 20.0);
        for (ch, held) in self.held.borrow_mut().iter_mut().enumerate() {
            held.resize(LATE.max(held.len()), 0.0);
            let (i, o) = unsafe { (std::slice::from_raw_parts(*ins.add(ch), n), std::slice::from_raw_parts_mut(*outs.add(ch), n)) };
            held.extend_from_slice(i);
            held.drain(..n).zip(o).for_each(|(v, o)| *o = v * g);
        }
    }
}

// CLAP

struct Ptrs<T>(T);
unsafe impl<T> Sync for Ptrs<T> {}

static EFFECT: Ptrs<[*const c_char; 2]> = Ptrs([c"audio-effect".as_ptr(), null()]);
static SYNTH: Ptrs<[*const c_char; 2]> = Ptrs([c"instrument".as_ptr(), null()]);
const fn desc(id: &'static CStr, name: &'static CStr, f: &'static Ptrs<[*const c_char; 2]>) -> clap_plugin_descriptor {
    let e = c"".as_ptr();
    clap_plugin_descriptor { clap_version: CLAP_VERSION, id: id.as_ptr(), name: name.as_ptr(), vendor: e, url: e, manual_url: e, support_url: e, version: e, description: e, features: f.0.as_ptr() }
}
static LIST: [clap_plugin_descriptor; 2] = [desc(c"halos.synth", c"Test Synth", &SYNTH), desc(c"halos.gain", c"Test Gain", &EFFECT)];

unsafe fn me<'a>(p: *const clap_plugin) -> &'a Gain {
    unsafe { &*((*p).plugin_data as *const Gain) }
}

unsafe extern "C" fn yes(_: *const clap_plugin) -> bool {
    true
}
unsafe extern "C" fn nothing(_: *const clap_plugin) {}
unsafe extern "C" fn destroy(p: *const clap_plugin) {
    unsafe {
        drop(Box::from_raw((*p).plugin_data as *mut Gain));
        drop(Box::from_raw(p as *mut clap_plugin));
    }
}
unsafe extern "C" fn activate(_: *const clap_plugin, rate: f64, _: u32, _: u32) -> bool {
    rate == 48000.0
}
unsafe extern "C" fn process(p: *const clap_plugin, d: *const clap_process) -> clap_process_status {
    unsafe {
        let d = &*d;
        let e = d.in_events;
        for i in 0..(*e).size.unwrap()(e) {
            let h = (*e).get.unwrap()(e, i);
            if (*h).type_ == CLAP_EVENT_PARAM_VALUE && (*(h as *const clap_event_param_value)).param_id == 7 {
                me(p).db.set((*(h as *const clap_event_param_value)).value as f32);
            }
        }
        me(p).run((*d.audio_inputs).data32 as _, (*d.audio_outputs).data32 as _, d.frames_count as usize);
    }
    CLAP_PROCESS_CONTINUE
}
unsafe extern "C" fn count(_: *const clap_plugin) -> u32 {
    2
}
unsafe extern "C" fn info(_: *const clap_plugin, i: u32, o: *mut clap_param_info) -> bool {
    let o = unsafe { &mut *o };
    (o.id, o.min_value, o.max_value, o.default_value) = (7 + i, -24.0, 24.0, 0.0);
    o.flags = if i == 1 { CLAP_PARAM_IS_HIDDEN } else { CLAP_PARAM_IS_AUTOMATABLE };
    b"Gain\0".iter().enumerate().for_each(|(k, c)| o.name[k] = *c as c_char);
    true
}
unsafe extern "C" fn late(_: *const clap_plugin) -> u32 {
    LATE as u32
}
static PARAMS: clap_plugin_params = clap_plugin_params { count: Some(count), get_info: Some(info), get_value: None, value_to_text: None, text_to_value: None, flush: None };
static LATENCY: clap_plugin_latency = clap_plugin_latency { get: Some(late) };
unsafe extern "C" fn extension(_: *const clap_plugin, id: *const c_char) -> *const c_void {
    let id = unsafe { CStr::from_ptr(id) };
    if id == CLAP_EXT_PARAMS { &PARAMS as *const _ as _ } else if id == CLAP_EXT_LATENCY { &LATENCY as *const _ as _ } else { null() }
}

unsafe extern "C" fn how_many(_: *const clap_plugin_factory) -> u32 {
    2
}
unsafe extern "C" fn descriptor(_: *const clap_plugin_factory, i: u32) -> *const clap_plugin_descriptor {
    &LIST[i as usize]
}
unsafe extern "C" fn create(_: *const clap_plugin_factory, _: *const clap_host, _: *const c_char) -> *const clap_plugin {
    let g = Box::into_raw(Box::new(Gain::default())) as *mut c_void;
    Box::into_raw(Box::new(clap_plugin { desc: &LIST[1], plugin_data: g, init: Some(yes), destroy: Some(destroy), activate: Some(activate), deactivate: Some(nothing), start_processing: Some(yes), stop_processing: Some(nothing), reset: Some(nothing), process: Some(process), get_extension: Some(extension), on_main_thread: Some(nothing) }))
}
static FACTORY: clap_plugin_factory = clap_plugin_factory { get_plugin_count: Some(how_many), get_plugin_descriptor: Some(descriptor), create_plugin: Some(create) };
unsafe extern "C" fn init(_: *const c_char) -> bool {
    true
}
unsafe extern "C" fn deinit() {}
unsafe extern "C" fn factory(id: *const c_char) -> *const c_void {
    if unsafe { CStr::from_ptr(id) } == CLAP_PLUGIN_FACTORY_ID { &FACTORY as *const _ as _ } else { null() }
}
#[unsafe(no_mangle)]
pub static clap_entry: clap_plugin_entry = clap_plugin_entry { clap_version: CLAP_VERSION, init: Some(init), deinit: Some(deinit), get_factory: Some(factory) };

// VST3: the sound and the controls are two objects, as in most of them.

fn put(s: &str, o: &mut [c_char]) {
    s.bytes().chain([0]).zip(o).for_each(|(a, b)| *b = a as c_char);
}

struct Sound(Gain);
impl Class for Sound {
    type Interfaces = (IComponent, IAudioProcessor);
}
const SOUND: TUID = uid(0x4C1E7A10, 0x54224A00, 0xAA69301A, 0xF3187901);
const EDIT: TUID = uid(0x4C1E7A10, 0xEE0A4A2D, 0x80F50D14, 0x13D2EA02);

impl IPluginBaseTrait for Sound {
    unsafe fn initialize(&self, _: *mut FUnknown) -> tresult {
        kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}
impl IComponentTrait for Sound {
    unsafe fn getControllerClassId(&self, id: *mut TUID) -> tresult {
        unsafe { *id = EDIT };
        kResultOk
    }
    unsafe fn setIoMode(&self, _: IoMode) -> tresult {
        kResultOk
    }
    unsafe fn getBusCount(&self, m: MediaType, _: BusDirection) -> i32 {
        (m == MediaTypes_::kAudio as MediaType) as i32
    }
    unsafe fn getBusInfo(&self, _: MediaType, _: BusDirection, _: i32, b: *mut BusInfo) -> tresult {
        unsafe { (*b).channelCount = 2 };
        kResultOk
    }
    unsafe fn getRoutingInfo(&self, _: *mut RoutingInfo, _: *mut RoutingInfo) -> tresult {
        kNotImplemented
    }
    unsafe fn activateBus(&self, _: MediaType, _: BusDirection, _: i32, _: TBool) -> tresult {
        kResultOk
    }
    unsafe fn setActive(&self, _: TBool) -> tresult {
        kResultOk
    }
    unsafe fn setState(&self, _: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn getState(&self, s: *mut IBStream) -> tresult {
        let mut v = 0.5f64;
        unsafe { ComRef::from_raw(s).unwrap().write(&mut v as *mut f64 as *mut c_void, 8, std::ptr::null_mut()) }
    }
}
impl IAudioProcessorTrait for Sound {
    unsafe fn setBusArrangements(&self, _: *mut SpeakerArrangement, _: i32, _: *mut SpeakerArrangement, _: i32) -> tresult {
        kResultTrue
    }
    unsafe fn getBusArrangement(&self, _: BusDirection, _: i32, a: *mut SpeakerArrangement) -> tresult {
        unsafe { *a = 3 };
        kResultOk
    }
    unsafe fn canProcessSampleSize(&self, _: i32) -> tresult {
        kResultOk
    }
    unsafe fn getLatencySamples(&self) -> u32 {
        LATE as u32
    }
    unsafe fn setupProcessing(&self, _: *mut ProcessSetup) -> tresult {
        kResultOk
    }
    unsafe fn setProcessing(&self, _: TBool) -> tresult {
        kResultOk
    }
    unsafe fn process(&self, d: *mut ProcessData) -> tresult {
        unsafe {
            let d = &*d;
            if let Some(c) = ComRef::from_raw(d.inputParameterChanges) {
                for i in 0..c.getParameterCount() {
                    let q = ComRef::from_raw(c.getParameterData(i)).unwrap();
                    let (mut at, mut v) = (0, 0.0);
                    if q.getParameterId() == 7 && q.getPoint(q.getPointCount() - 1, &mut at, &mut v) == kResultOk {
                        self.0.db.set(v as f32 * 48.0 - 24.0);
                    }
                }
            }
            self.0.run((*d.inputs).__field0.channelBuffers32 as _, (*d.outputs).__field0.channelBuffers32 as _, d.numSamples as usize);
        }
        kResultOk
    }
    unsafe fn getTailSamples(&self) -> u32 {
        0
    }
}

struct Edit(Cell<f64>);
impl Class for Edit {
    type Interfaces = (IEditController,);
}
impl IPluginBaseTrait for Edit {
    unsafe fn initialize(&self, _: *mut FUnknown) -> tresult {
        kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}
impl IEditControllerTrait for Edit {
    unsafe fn setComponentState(&self, s: *mut IBStream) -> tresult {
        let mut v = 0.0f64;
        let r = unsafe { ComRef::from_raw(s).unwrap().read(&mut v as *mut f64 as *mut c_void, 8, std::ptr::null_mut()) };
        self.0.set(v);
        r
    }
    unsafe fn setState(&self, _: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn getState(&self, _: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn getParameterCount(&self) -> i32 {
        2
    }
    unsafe fn getParameterInfo(&self, i: i32, o: *mut ParameterInfo) -> tresult {
        let o = unsafe { &mut *o };
        // Its start comes from the other half: the test sees whether they talked.
        (o.id, o.defaultNormalizedValue) = (7 + i as u32, self.0.get());
        "Gain".encode_utf16().enumerate().for_each(|(k, c)| o.title[k] = c as TChar);
        o.flags = if i == 1 { 16 } else { 1 };
        kResultOk
    }
    unsafe fn getParamStringByValue(&self, _: u32, _: f64, _: *mut String128) -> tresult {
        kNotImplemented
    }
    unsafe fn getParamValueByString(&self, _: u32, _: *mut TChar, _: *mut f64) -> tresult {
        kNotImplemented
    }
    unsafe fn normalizedParamToPlain(&self, _: u32, v: f64) -> f64 {
        v * 48.0 - 24.0
    }
    unsafe fn plainParamToNormalized(&self, _: u32, v: f64) -> f64 {
        (v + 24.0) / 48.0
    }
    unsafe fn getParamNormalized(&self, _: u32) -> f64 {
        self.0.get()
    }
    unsafe fn setParamNormalized(&self, _: u32, v: f64) -> tresult {
        self.0.set(v);
        kResultOk
    }
    unsafe fn setComponentHandler(&self, _: *mut IComponentHandler) -> tresult {
        kResultOk
    }
    unsafe fn createView(&self, _: FIDString) -> *mut IPlugView {
        std::ptr::null_mut()
    }
}

struct Factory;
impl Class for Factory {
    type Interfaces = (IPluginFactory,);
}
impl IPluginFactoryTrait for Factory {
    unsafe fn getFactoryInfo(&self, _: *mut PFactoryInfo) -> tresult {
        kResultOk
    }
    unsafe fn countClasses(&self) -> i32 {
        2
    }
    unsafe fn getClassInfo(&self, i: i32, o: *mut PClassInfo) -> tresult {
        let o = unsafe { &mut *o };
        o.cid = if i == 0 { SOUND } else { EDIT };
        put(if i == 0 { "Audio Module Class" } else { "Component Controller Class" }, &mut o.category);
        put("Test Gain", &mut o.name);
        kResultOk
    }
    unsafe fn createInstance(&self, cid: FIDString, iid: FIDString, obj: *mut *mut c_void) -> tresult {
        unsafe {
            let p = match *(cid as *const TUID) {
                SOUND => ComWrapper::new(Sound(Gain::default())).to_com_ptr::<FUnknown>(),
                EDIT => ComWrapper::new(Edit(Cell::new(0.0))).to_com_ptr::<FUnknown>(),
                _ => None,
            };
            let Some(p) = p else { return kInvalidArgument };
            ((*(*p.as_ptr()).vtbl).queryInterface)(p.as_ptr(), iid as *mut TUID, obj)
        }
    }
}

#[unsafe(no_mangle)]
extern "system" fn GetPluginFactory() -> *mut IPluginFactory {
    ComWrapper::new(Factory).to_com_ptr::<IPluginFactory>().unwrap().into_raw()
}
