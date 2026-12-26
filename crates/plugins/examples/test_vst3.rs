//! Test Plugins für VST3, gebaut als `cdylib`. `tests/common/mod.rs` legt die Bibliothek in ein
//! Bündel.
//!
//! * `Test Gain`: Effekt mit Sidechain, Prozessor und Bedienung getrennt. Ausgang = Eingang mal
//!   zweimal [`GAIN`] plus Sidechain, wenn dessen Anschluss an ist. Ein weiterer Ausgang in Mono
//!   gibt, wenn er an ist, die linke Seite halb so laut aus. In der höchsten Stufe von [`MODE`]
//!   lässt es sich damit nicht aktivieren. Mit Gain 0 steht im Ausgang stattdessen ein Tausendstel des
//!   Tempos, beim Rechnen für einen Export plus 1. [`MODE`] hat vier Stufen, jede steht für 100
//!   Frames Latenz. [`METER`] meldet der Prozessor. Die Bedienung stellt beim Öffnen des Fensters
//!   den Gain auf 0.25 und zählt in [`TICKS`], wie oft ihr Zeitgeber kommt. [`PRESET`] stellt dort
//!   den Gain auf 1, ohne es dem Host einzeln zu sagen, und wählt aus der Liste der Programme. [`CC`] nimmt nur den MIDI Regler 1 entgegen.
//!   Die neue Latenz steht erst nach dem Aktivieren fest.
//! * `Test Synth`: Instrument aus einem Stück, hält den Anschlag der letzten Note. Mono, bis der
//!   Host Stereo verlangt. [`BEND`] und [`MODULATION`] hängen am Pitch Rad und am Regler 1.
#![cfg(target_os = "linux")]
#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_char, c_void};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use vst3::Steinberg::Linux::{IRunLoop, IRunLoopTrait, ITimerHandler, ITimerHandlerTrait};
use vst3::Steinberg::Vst::*;
use vst3::Steinberg::*;
use vst3::{Class, ComPtr, ComRef, ComWrapper, uid};

const GAIN: u32 = 1000;
const MODE: u32 = 7;
const METER: u32 = 8;
const TICKS: u32 = 9;
const PRESET: u32 = 10;
const CC: u32 = 11;
/// Pitch und Modulation des Instruments.
const BEND: u32 = 20;
const MODULATION: u32 = 21;

const GAIN_CID: TUID = uid(0x4172_7065, 0x6f54_6573, 0x7447_6169, 0x6e00_0001);
const CONTROLLER_CID: TUID = uid(0x4172_7065, 0x6f54_6573, 0x7447_6169, 0x6e00_0002);
const SYNTH_CID: TUID = uid(0x4172_7065, 0x6f54_6573, 0x7453_796e, 0x7468_0001);

fn put(text: &str, out: &mut [c_char]) {
    for (dst, src) in out.iter_mut().zip(text.bytes().chain([0])) {
        *dst = src as c_char;
    }
}

fn put_wide(text: &str, out: &mut [u16]) {
    for (dst, src) in out.iter_mut().zip(text.encode_utf16().chain([0])) {
        *dst = src;
    }
}

fn load(value: &AtomicU64) -> f64 {
    f64::from_bits(value.load(Ordering::Relaxed))
}

fn store(value: &AtomicU64, new: f64) {
    value.store(new.to_bits(), Ordering::Relaxed);
}

/// Der Zustand beider Teile: Gain und Mode, je acht Bytes.
unsafe fn read_state(stream: *mut IBStream) -> Option<[f64; 2]> {
    let mut bytes = [0u8; 16];
    let mut done = 0;
    // SAFETY: Der Host übergibt einen lebenden Strom.
    unsafe { ComRef::from_raw(stream)?.read(bytes.as_mut_ptr().cast(), 16, &mut done) };
    let part = |i: usize| Some(f64::from_le_bytes(bytes.get(i..i + 8)?.try_into().ok()?));
    (done == 16).then_some([part(0)?, part(8)?])
}

/// Der letzte Wert je Parameter aus einem Block.
unsafe fn each_change(changes: *mut IParameterChanges, mut each: impl FnMut(u32, f64)) {
    // SAFETY: Der Host übergibt gültige Listen für die Dauer des Blocks.
    unsafe {
        let Some(changes) = ComRef::from_raw(changes) else {
            return;
        };
        for i in 0..changes.getParameterCount() {
            let queue = ComRef::from_raw(changes.getParameterData(i)).unwrap();
            let (mut offset, mut value) = (0, 0.0);
            let last = queue.getPointCount() - 1;
            if queue.getPoint(last, &mut offset, &mut value) == kResultOk {
                each(queue.getParameterId(), value);
            }
        }
    }
}

struct Gain {
    gain: AtomicU64,
    mode: AtomicU64,
    latency: AtomicU32,
    offline: AtomicBool,
    active: AtomicBool,
    /// Ob Sidechain und weiterer Ausgang an sind.
    extras: [AtomicBool; 2],
}

impl Class for Gain {
    type Interfaces = (IComponent, IAudioProcessor, IConnectionPoint);
}

impl IPluginBaseTrait for Gain {
    unsafe fn initialize(&self, context: *mut FUnknown) -> tresult {
        // SAFETY: Der Host übergibt sich selbst. Er muss Nachrichten anlegen können.
        unsafe {
            let host = ComRef::from_raw(context).and_then(|c| c.cast::<IHostApplication>());
            let Some(host) = host else {
                return kResultFalse;
            };
            let mut name: String128 = [0; 128];
            host.getName(&mut name);
            let (mut cid, mut iid) = (IMessage_iid, IMessage_iid);
            let mut message = std::ptr::null_mut();
            if name[0] != u16::from(b'A')
                || host.createInstance(&mut cid, &mut iid, &mut message) != kResultOk
            {
                return kResultFalse;
            }
            drop(ComPtr::from_raw(message.cast::<IMessage>()));
        }
        kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

impl IConnectionPointTrait for Gain {
    unsafe fn connect(&self, _: *mut IConnectionPoint) -> tresult {
        kResultOk
    }
    unsafe fn disconnect(&self, _: *mut IConnectionPoint) -> tresult {
        kResultOk
    }
    unsafe fn notify(&self, _: *mut IMessage) -> tresult {
        kResultOk
    }
}

const AUDIO: i32 = MediaTypes_::kAudio as i32;
const INPUT: i32 = BusDirections_::kInput as i32;

impl IComponentTrait for Gain {
    unsafe fn getControllerClassId(&self, cid: *mut TUID) -> tresult {
        // SAFETY: Der Host übergibt Platz für die Kennung.
        unsafe { *cid = CONTROLLER_CID };
        kResultOk
    }
    unsafe fn setIoMode(&self, _: IoMode) -> tresult {
        kNotImplemented
    }
    unsafe fn getBusCount(&self, media: MediaType, dir: BusDirection) -> i32 {
        match (media, dir) {
            (AUDIO, _) => 2,
            _ => 0,
        }
    }
    unsafe fn getBusInfo(&self, _: i32, dir: i32, index: i32, bus: *mut BusInfo) -> tresult {
        // SAFETY: Der Host übergibt Platz für die Beschreibung.
        let bus = unsafe { &mut *bus };
        // Der Sidechain steht absichtlich vor dem Haupt Anschluss.
        let side = dir == INPUT && index == 0;
        let extra = dir != INPUT && index == 1;
        bus.channelCount = if side || extra { 1 } else { 2 };
        bus.busType = if side || extra {
            BusTypes_::kAux
        } else {
            BusTypes_::kMain
        } as i32;
        kResultOk
    }
    unsafe fn getRoutingInfo(&self, _: *mut RoutingInfo, _: *mut RoutingInfo) -> tresult {
        kNotImplemented
    }
    unsafe fn activateBus(&self, _: i32, dir: i32, index: i32, on: TBool) -> tresult {
        if self.active.load(Ordering::Relaxed) {
            return kResultFalse;
        }
        match (dir, index) {
            (INPUT, 0) => self.extras[0].store(on != 0, Ordering::Relaxed),
            (INPUT, _) | (_, 0) => {}
            _ => self.extras[1].store(on != 0, Ordering::Relaxed),
        }
        kResultOk
    }
    unsafe fn setActive(&self, on: TBool) -> tresult {
        if on != 0 && self.extras[1].load(Ordering::Relaxed) && load(&self.mode) == 1.0 {
            return kResultFalse;
        }
        self.active.store(on != 0, Ordering::Relaxed);
        let latency = (load(&self.mode) * 3.0).round() as u32 * 100;
        self.latency.store(latency, Ordering::Relaxed);
        kResultOk
    }
    unsafe fn setState(&self, stream: *mut IBStream) -> tresult {
        // SAFETY: Siehe `read_state`.
        let Some([gain, mode]) = (unsafe { read_state(stream) }) else {
            return kResultFalse;
        };
        store(&self.gain, gain);
        store(&self.mode, mode);
        kResultOk
    }
    unsafe fn getState(&self, stream: *mut IBStream) -> tresult {
        let mut bytes = [load(&self.gain), load(&self.mode)].map(f64::to_le_bytes);
        // SAFETY: Der Host übergibt einen lebenden Strom.
        unsafe {
            let stream = ComRef::from_raw(stream).unwrap();
            stream.write(bytes.as_mut_ptr().cast(), 16, std::ptr::null_mut())
        }
    }
}

impl IAudioProcessorTrait for Gain {
    unsafe fn setBusArrangements(&self, _: *mut u64, _: i32, _: *mut u64, _: i32) -> tresult {
        kResultFalse
    }
    unsafe fn getBusArrangement(&self, _: i32, _: i32, out: *mut u64) -> tresult {
        // SAFETY: Der Host übergibt Platz.
        unsafe { *out = SpeakerArr::kStereo };
        kResultOk
    }
    unsafe fn canProcessSampleSize(&self, size: i32) -> tresult {
        i32::from(size != SymbolicSampleSizes_::kSample32 as i32)
    }
    unsafe fn getLatencySamples(&self) -> u32 {
        self.latency.load(Ordering::Relaxed)
    }
    unsafe fn setupProcessing(&self, setup: *mut ProcessSetup) -> tresult {
        // SAFETY: Der Host übergibt eine gültige Beschreibung.
        let mode = unsafe { (*setup).processMode };
        let offline = mode == ProcessModes_::kOffline as i32;
        self.offline.store(offline, Ordering::Relaxed);
        if self.active.load(Ordering::Relaxed) {
            return kResultFalse;
        }
        kResultOk
    }
    unsafe fn setProcessing(&self, _: TBool) -> tresult {
        kNotImplemented
    }
    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        // SAFETY: Der Host übergibt gültige Puffer nach `getBusInfo`, ohne Frames auch keine.
        unsafe {
            let data = &*data;
            each_change(data.inputParameterChanges, |id, value| match id {
                GAIN => store(&self.gain, value),
                MODE => store(&self.mode, value),
                _ => {}
            });
            if data.numSamples == 0 {
                return kResultOk;
            }
            let gain = load(&self.gain) as f32 * 2.0;
            let inputs = std::slice::from_raw_parts(data.inputs, data.numInputs as usize);
            let side = *inputs[0].__field0.channelBuffers32;
            let outputs = std::slice::from_raw_parts(data.outputs, data.numOutputs as usize);
            let output = outputs[0].__field0.channelBuffers32;
            let [side_on, extra_on] = [0, 1].map(|i| self.extras[i].load(Ordering::Relaxed));
            let side_gain = f32::from(u8::from(side_on));
            let context = &*data.processContext;
            let offline = f32::from(u8::from(self.offline.load(Ordering::Relaxed)));
            let quiet = context.tempo as f32 / 1000.0 + offline;
            let mut peak = 0.0f32;
            for channel in 0..2 {
                let input = *inputs[1].__field0.channelBuffers32.add(channel);
                let output = *output.add(channel);
                for i in 0..data.numSamples as usize {
                    let value = *input.add(i) * gain + *side.add(i) * side_gain;
                    peak = peak.max(value.abs());
                    *output.add(i) = if gain == 0.0 { quiet } else { value };
                }
            }
            if extra_on {
                let extra = *outputs[1].__field0.channelBuffers32;
                for i in 0..data.numSamples as usize {
                    *extra.add(i) = *(*output).add(i) * 0.5;
                }
            }
            if let Some(changes) = ComRef::from_raw(data.outputParameterChanges) {
                let mut index = 0;
                let queue = ComRef::from_raw(changes.addParameterData(&METER, &mut index));
                queue.unwrap().addPoint(0, f64::from(peak), &mut index);
            }
        }
        kResultOk
    }
    unsafe fn getTailSamples(&self) -> u32 {
        0
    }
}

/// Die Bedienung und ihr Fenster in einem Objekt.
#[derive(Default)]
struct Controller {
    values: [AtomicU64; 6],
    handler: RefCell<Option<ComPtr<IComponentHandler>>>,
    connected: Cell<bool>,
}

const IDS: [u32; 6] = [GAIN, MODE, METER, TICKS, PRESET, CC];

impl Controller {
    fn value(&self, id: u32) -> Option<&AtomicU64> {
        self.values.get(IDS.iter().position(|i| *i == id)?)
    }

    /// Setzt den Wert wie eine Maus im Fenster.
    fn edit(&self, id: u32, value: f64) {
        store(self.value(id).unwrap(), value);
        let handler = self.handler.borrow().clone();
        // SAFETY: Der Host hält sein Objekt am Leben.
        unsafe {
            let handler = handler.unwrap();
            handler.beginEdit(id);
            handler.performEdit(id, value);
            handler.endEdit(id);
        }
    }
}

impl Class for Controller {
    type Interfaces = (IEditController, IConnectionPoint, IMidiMapping, IUnitInfo);
}

/// Eine Liste mit zwei Programmen, sie hängt an der einzigen Einheit.
impl IUnitInfoTrait for Controller {
    unsafe fn getUnitCount(&self) -> i32 {
        1
    }
    unsafe fn getUnitInfo(&self, _: i32, info: *mut UnitInfo) -> tresult {
        // SAFETY: Der Host übergibt Platz.
        unsafe {
            (*info).id = 0;
            (*info).programListId = 5;
        }
        kResultOk
    }
    unsafe fn getProgramListCount(&self) -> i32 {
        1
    }
    unsafe fn getProgramListInfo(&self, _: i32, info: *mut ProgramListInfo) -> tresult {
        // SAFETY: Der Host übergibt Platz.
        unsafe {
            (*info).id = 5;
            (*info).programCount = 2;
            put_wide("Werk", &mut (*info).name);
        }
        kResultOk
    }
    unsafe fn getProgramName(&self, list: i32, index: i32, name: *mut String128) -> tresult {
        assert_eq!(list, 5);
        // SAFETY: Der Host übergibt Platz.
        put_wide(["Leise", "Laut"][index as usize], unsafe { &mut *name });
        kResultOk
    }
    unsafe fn getProgramInfo(&self, _: i32, _: i32, _: *const i8, _: *mut String128) -> tresult {
        kResultFalse
    }
    unsafe fn hasProgramPitchNames(&self, _: i32, _: i32) -> tresult {
        kResultFalse
    }
    unsafe fn getProgramPitchName(&self, _: i32, _: i32, _: i16, _: *mut String128) -> tresult {
        kResultFalse
    }
    unsafe fn getSelectedUnit(&self) -> i32 {
        0
    }
    unsafe fn selectUnit(&self, _: i32) -> tresult {
        kResultFalse
    }
    unsafe fn getUnitByBus(&self, _: i32, _: i32, _: i32, _: i32, _: *mut i32) -> tresult {
        kResultFalse
    }
    unsafe fn setUnitProgramData(&self, _: i32, _: i32, _: *mut IBStream) -> tresult {
        kResultFalse
    }
}

impl IMidiMappingTrait for Controller {
    unsafe fn getMidiControllerAssignment(
        &self,
        _: i32,
        _: i16,
        number: i16,
        id: *mut u32,
    ) -> tresult {
        // SAFETY: Der Host übergibt Platz. Regler 7 steuert den Gain, der bleibt sichtbar.
        unsafe {
            match number {
                1 => *id = CC,
                7 => *id = GAIN,
                _ => return kResultFalse,
            }
        }
        kResultOk
    }
}

impl IPluginBaseTrait for Controller {
    unsafe fn initialize(&self, _: *mut FUnknown) -> tresult {
        kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

impl IConnectionPointTrait for Controller {
    unsafe fn connect(&self, _: *mut IConnectionPoint) -> tresult {
        self.connected.set(true);
        kResultOk
    }
    unsafe fn disconnect(&self, _: *mut IConnectionPoint) -> tresult {
        kResultOk
    }
    unsafe fn notify(&self, _: *mut IMessage) -> tresult {
        kResultOk
    }
}

impl IEditControllerTrait for Controller {
    unsafe fn setComponentState(&self, stream: *mut IBStream) -> tresult {
        // SAFETY: Siehe `read_state`.
        if let Some([gain, mode]) = unsafe { read_state(stream) } {
            store(&self.values[0], gain);
            store(&self.values[1], mode);
        }
        kResultOk
    }
    unsafe fn setState(&self, _: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn getState(&self, _: *mut IBStream) -> tresult {
        kNotImplemented
    }
    unsafe fn getParameterCount(&self) -> i32 {
        // Ohne Verbindung zum Prozessor stimmt etwas mit dem Host nicht.
        if self.connected.get() { 6 } else { 0 }
    }
    unsafe fn getParameterInfo(&self, index: i32, info: *mut ParameterInfo) -> tresult {
        // SAFETY: Der Host übergibt Platz für die Beschreibung.
        let info = unsafe { &mut *info };
        let (name, steps, flags) = match index {
            0 => ("Gain", 0, ParameterInfo_::ParameterFlags_::kCanAutomate),
            1 => ("Mode", 3, ParameterInfo_::ParameterFlags_::kCanAutomate),
            2 => ("Meter", 0, ParameterInfo_::ParameterFlags_::kIsReadOnly),
            3 => ("Ticks", 0, 0),
            4 => (
                "Preset",
                1,
                ParameterInfo_::ParameterFlags_::kIsProgramChange,
            ),
            _ => ("MIDI CC 0|1", 0, 0),
        };
        info.id = IDS[index as usize];
        put_wide(name, &mut info.title);
        put_wide(if index == 0 { "x" } else { "" }, &mut info.units);
        info.stepCount = steps;
        info.defaultNormalizedValue = match index {
            0 => 0.5,
            // Auch das kommt vor.
            2 => f64::NAN,
            _ => 0.0,
        };
        info.flags = flags;
        kResultOk
    }
    unsafe fn getParamStringByValue(&self, id: u32, value: f64, out: *mut String128) -> tresult {
        let text = match id {
            GAIN => format!("{:.2}", value * 2.0),
            MODE => format!("Stufe {}", (value * 3.0).round()),
            _ => return kResultFalse,
        };
        // SAFETY: Der Host übergibt ein Feld dieser Größe.
        put_wide(&text, unsafe { &mut *out });
        kResultOk
    }
    unsafe fn getParamValueByString(&self, _: u32, _: *mut u16, _: *mut f64) -> tresult {
        kNotImplemented
    }
    unsafe fn normalizedParamToPlain(&self, _: u32, value: f64) -> f64 {
        value
    }
    unsafe fn plainParamToNormalized(&self, _: u32, value: f64) -> f64 {
        value
    }
    unsafe fn getParamNormalized(&self, id: u32) -> f64 {
        self.value(id).map_or(0.0, load)
    }
    unsafe fn setParamNormalized(&self, id: u32, value: f64) -> tresult {
        let Some(known) = self.value(id) else {
            return kInvalidArgument;
        };
        store(known, value);
        let flags = match id {
            MODE => RestartFlags_::kLatencyChanged,
            PRESET => {
                store(&self.values[0], 1.0);
                RestartFlags_::kParamValuesChanged
            }
            _ => return kResultOk,
        };
        let handler = self.handler.borrow().clone();
        // SAFETY: Der Host hält sein Objekt am Leben.
        unsafe { handler.unwrap().restartComponent(flags) };
        kResultOk
    }
    unsafe fn setComponentHandler(&self, handler: *mut IComponentHandler) -> tresult {
        // SAFETY: Der Host übergibt sein Objekt oder null.
        let handler = unsafe { ComRef::from_raw(handler) };
        *self.handler.borrow_mut() = handler.map(|h| h.to_com_ptr());
        kResultOk
    }
    unsafe fn createView(&self, name: FIDString) -> *mut IPlugView {
        // SAFETY: Der Host übergibt einen Text.
        if unsafe { CStr::from_ptr(name) } != c"editor" {
            return std::ptr::null_mut();
        }
        let view = ComWrapper::new(View {
            // Die Bedienung überlebt ihr Fenster, der Host hält sie.
            controller: self,
            frame: RefCell::new(None),
            ticks: Cell::new(0),
            size: Cell::new((300, 200)),
        });
        view.to_com_ptr::<IPlugView>().unwrap().into_raw()
    }
}

struct View {
    controller: *const Controller,
    frame: RefCell<Option<ComPtr<IPlugFrame>>>,
    ticks: Cell<u32>,
    size: Cell<(i32, i32)>,
}

impl View {
    fn controller(&self) -> &Controller {
        // SAFETY: Siehe `createView`.
        unsafe { &*self.controller }
    }

    /// Ruft die Schleife des Hosts mit dem Zeitgeber dieses Fensters.
    fn timer(&self, call: impl Fn(&ComPtr<IRunLoop>, *mut ITimerHandler) -> tresult) -> tresult {
        let frame = self.frame.borrow().clone();
        let run_loop = frame.and_then(|f| f.cast::<IRunLoop>());
        TIMER.with_borrow(|timer| match (run_loop, timer) {
            (Some(run_loop), Some(timer)) => call(&run_loop, timer.as_ptr()),
            _ => kResultFalse,
        })
    }
}

thread_local! {
    /// Der Zeitgeber des offenen Fensters, ein eigenes Objekt wie bei den meisten Plugins.
    static TIMER: RefCell<Option<ComPtr<ITimerHandler>>> = const { RefCell::new(None) };
}

struct Timer(*const View);

impl Class for Timer {
    type Interfaces = (ITimerHandler,);
}

impl ITimerHandlerTrait for Timer {
    unsafe fn onTimer(&self) {
        // SAFETY: `removed` meldet den Zeitgeber ab, bevor das Fenster geht.
        let view = unsafe { &*self.0 };
        view.ticks.set(view.ticks.get() + 1);
        let ticks = f64::from(view.ticks.get()) / 1000.0;
        view.controller().edit(TICKS, ticks.min(1.0));
    }
}

impl Class for View {
    type Interfaces = (IPlugView,);
}

impl IPlugViewTrait for View {
    unsafe fn isPlatformTypeSupported(&self, kind: FIDString) -> tresult {
        // SAFETY: Der Host übergibt einen Text.
        i32::from(unsafe { CStr::from_ptr(kind) } != c"X11EmbedWindowID")
    }
    unsafe fn attached(&self, parent: *mut c_void, _: FIDString) -> tresult {
        if parent.is_null() {
            return kResultFalse;
        }
        let timer = ComWrapper::new(Timer(self)).to_com_ptr::<ITimerHandler>();
        TIMER.set(timer);
        // SAFETY: Der Host hält seinen Rahmen, bis `setFrame` ihn zurücknimmt.
        let started = self.timer(|run_loop, timer| unsafe { run_loop.registerTimer(timer, 5) });
        self.controller().edit(GAIN, 0.25);
        started
    }
    unsafe fn removed(&self) -> tresult {
        TIMER.set(None);
        kResultOk
    }
    unsafe fn onWheel(&self, _: f32) -> tresult {
        kNotImplemented
    }
    unsafe fn onKeyDown(&self, _: u16, _: i16, _: i16) -> tresult {
        kNotImplemented
    }
    unsafe fn onKeyUp(&self, _: u16, _: i16, _: i16) -> tresult {
        kNotImplemented
    }
    unsafe fn getSize(&self, size: *mut ViewRect) -> tresult {
        let (right, bottom) = self.size.get();
        // SAFETY: Der Host übergibt Platz.
        unsafe {
            *size = ViewRect {
                left: 0,
                top: 0,
                right,
                bottom,
            }
        };
        kResultOk
    }
    unsafe fn onSize(&self, size: *mut ViewRect) -> tresult {
        // SAFETY: Der Host übergibt eine gültige Größe.
        let size = unsafe { &*size };
        self.size.set((size.right, size.bottom));
        kResultOk
    }
    unsafe fn onFocus(&self, _: TBool) -> tresult {
        kResultOk
    }
    unsafe fn setFrame(&self, frame: *mut IPlugFrame) -> tresult {
        // SAFETY: Der Host übergibt sein Objekt oder null.
        let frame = unsafe { ComRef::from_raw(frame) };
        if frame.is_none() {
            // SAFETY: Wie bei `attached`.
            self.timer(|run_loop, timer| unsafe { run_loop.unregisterTimer(timer) });
        }
        *self.frame.borrow_mut() = frame.map(|f| f.to_com_ptr());
        kResultOk
    }
    unsafe fn canResize(&self) -> tresult {
        kResultTrue
    }
    unsafe fn checkSizeConstraint(&self, _: *mut ViewRect) -> tresult {
        kResultTrue
    }
}

/// Ein Instrument aus einem Stück.
struct Synth {
    level: AtomicU64,
    /// Pitch und Modulation im Prozessor, dahinter wie die Bedienung sie kennt.
    wheels: [AtomicU64; 4],
    channels: AtomicU32,
}

impl Class for Synth {
    type Interfaces = (IComponent, IAudioProcessor, IEditController, IMidiMapping);
}

impl IMidiMappingTrait for Synth {
    unsafe fn getMidiControllerAssignment(
        &self,
        _: i32,
        channel: i16,
        number: i16,
        id: *mut u32,
    ) -> tresult {
        // Je Kanal eigene Parameter, wie JUCE.
        // SAFETY: Der Host übergibt Platz.
        let id = unsafe { &mut *id };
        match number {
            129 => *id = BEND + 100 * channel as u32,
            1 => *id = MODULATION + 100 * channel as u32,
            _ => return kResultFalse,
        }
        kResultOk
    }
}

impl IPluginBaseTrait for Synth {
    unsafe fn initialize(&self, _: *mut FUnknown) -> tresult {
        kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

impl IComponentTrait for Synth {
    unsafe fn getControllerClassId(&self, _: *mut TUID) -> tresult {
        kNotImplemented
    }
    unsafe fn setIoMode(&self, _: IoMode) -> tresult {
        kNotImplemented
    }
    unsafe fn getBusCount(&self, media: MediaType, dir: BusDirection) -> i32 {
        i32::from((media == AUDIO) != (dir == INPUT))
    }
    unsafe fn getBusInfo(&self, _: i32, _: i32, _: i32, bus: *mut BusInfo) -> tresult {
        // SAFETY: Der Host übergibt Platz für die Beschreibung.
        unsafe { (*bus).channelCount = self.channels.load(Ordering::Relaxed) as i32 };
        kResultOk
    }
    unsafe fn getRoutingInfo(&self, _: *mut RoutingInfo, _: *mut RoutingInfo) -> tresult {
        kNotImplemented
    }
    unsafe fn activateBus(&self, _: i32, _: i32, _: i32, _: TBool) -> tresult {
        kResultOk
    }
    unsafe fn setActive(&self, _: TBool) -> tresult {
        kResultOk
    }
    unsafe fn setState(&self, _: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn getState(&self, _: *mut IBStream) -> tresult {
        kResultOk
    }
}

impl IAudioProcessorTrait for Synth {
    unsafe fn setBusArrangements(&self, _: *mut u64, _: i32, out: *mut u64, count: i32) -> tresult {
        // SAFETY: Der Host übergibt `count` Anordnungen.
        if count != 1 || unsafe { *out } != SpeakerArr::kStereo {
            return kResultFalse;
        }
        self.channels.store(2, Ordering::Relaxed);
        kResultOk
    }
    unsafe fn getBusArrangement(&self, _: i32, _: i32, _: *mut u64) -> tresult {
        kNotImplemented
    }
    unsafe fn canProcessSampleSize(&self, _: i32) -> tresult {
        kResultTrue
    }
    unsafe fn getLatencySamples(&self) -> u32 {
        0
    }
    unsafe fn setupProcessing(&self, _: *mut ProcessSetup) -> tresult {
        kResultOk
    }
    unsafe fn setProcessing(&self, _: TBool) -> tresult {
        kResultOk
    }
    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        // SAFETY: Der Host übergibt gültige Puffer und Ereignisse.
        unsafe {
            let data = &*data;
            let frames = data.numSamples as usize;
            let events = ComRef::from_raw(data.inputEvents).unwrap();
            let mut level = load(&self.level) as f32;
            each_change(data.inputParameterChanges, |id, value| match id {
                BEND => store(&self.wheels[0], value),
                MODULATION => store(&self.wheels[1], value),
                _ => {}
            });
            let bend = load(&self.wheels[0]) as f32 * 2.0;
            let modulation = load(&self.wheels[1]) as f32;
            let mut next = 0;
            let count = events.getEventCount();
            for i in 0..frames {
                while next < count {
                    let mut event: Event = std::mem::zeroed();
                    events.getEvent(next, &mut event);
                    if event.sampleOffset as usize > i {
                        break;
                    }
                    level = if u32::from(event.r#type) == Event_::EventTypes_::kNoteOnEvent {
                        event.__field0.noteOn.velocity
                    } else {
                        0.0
                    };
                    next += 1;
                }
                let bus = &*data.outputs;
                for channel in 0..bus.numChannels as usize {
                    // Rechts halb so laut, damit Mono auffällt.
                    let part = if channel == 0 { 1.0 } else { 0.5 };
                    *(*bus.__field0.channelBuffers32.add(channel)).add(i) =
                        (level * bend + modulation) * part;
                }
            }
            store(&self.level, f64::from(level));
        }
        kResultOk
    }
    unsafe fn getTailSamples(&self) -> u32 {
        0
    }
}

impl IEditControllerTrait for Synth {
    unsafe fn setComponentState(&self, _: *mut IBStream) -> tresult {
        kResultOk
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
    unsafe fn getParameterInfo(&self, index: i32, info: *mut ParameterInfo) -> tresult {
        // SAFETY: Der Host übergibt Platz für die Beschreibung.
        let info = unsafe { &mut *info };
        info.id = BEND + index as u32;
        put_wide("Rad", &mut info.title);
        kResultOk
    }
    unsafe fn getParamStringByValue(&self, _: u32, _: f64, _: *mut String128) -> tresult {
        kInvalidArgument
    }
    unsafe fn getParamValueByString(&self, _: u32, _: *mut u16, _: *mut f64) -> tresult {
        kInvalidArgument
    }
    unsafe fn normalizedParamToPlain(&self, _: u32, value: f64) -> f64 {
        value
    }
    unsafe fn plainParamToNormalized(&self, _: u32, value: f64) -> f64 {
        value
    }
    unsafe fn getParamNormalized(&self, id: u32) -> f64 {
        load(&self.wheels[(id - BEND + 2) as usize])
    }
    unsafe fn setParamNormalized(&self, id: u32, value: f64) -> tresult {
        store(&self.wheels[(id - BEND + 2) as usize], value);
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
    type Interfaces = (IPluginFactory, IPluginFactory2);
}

const CLASSES: [(TUID, &str, &str, &str); 3] = [
    (GAIN_CID, "Audio Module Class", "Test Gain", "Fx|Dynamics"),
    (
        CONTROLLER_CID,
        "Component Controller Class",
        "Test Gain",
        "",
    ),
    (
        SYNTH_CID,
        "Audio Module Class",
        "Test Synth",
        "Instrument|Synth",
    ),
];

impl IPluginFactoryTrait for Factory {
    unsafe fn getFactoryInfo(&self, info: *mut PFactoryInfo) -> tresult {
        // SAFETY: Der Host übergibt Platz.
        unsafe { put("Arpeo", &mut (*info).vendor) };
        kResultOk
    }
    unsafe fn countClasses(&self) -> i32 {
        3
    }
    unsafe fn getClassInfo(&self, index: i32, info: *mut PClassInfo) -> tresult {
        let (cid, category, name, _) = CLASSES[index as usize];
        // SAFETY: Der Host übergibt Platz.
        unsafe {
            (*info).cid = cid;
            put(category, &mut (*info).category);
            put(name, &mut (*info).name);
        }
        kResultOk
    }
    unsafe fn createInstance(
        &self,
        cid: FIDString,
        iid: FIDString,
        out: *mut *mut c_void,
    ) -> tresult {
        // SAFETY: Der Host übergibt zwei Kennungen und Platz für das Objekt.
        unsafe {
            let object = match *cid.cast::<TUID>() {
                GAIN_CID => ComWrapper::new(Gain {
                    gain: AtomicU64::new(0.5f64.to_bits()),
                    mode: AtomicU64::default(),
                    latency: AtomicU32::default(),
                    offline: AtomicBool::default(),
                    active: AtomicBool::default(),
                    extras: Default::default(),
                })
                .to_com_ptr::<FUnknown>(),
                CONTROLLER_CID => ComWrapper::new(Controller::default()).to_com_ptr::<FUnknown>(),
                SYNTH_CID => ComWrapper::new(Synth {
                    level: AtomicU64::default(),
                    wheels: [0.5f64, 0.0, 0.5, 0.0].map(|v| AtomicU64::new(v.to_bits())),
                    channels: AtomicU32::new(1),
                })
                .to_com_ptr::<FUnknown>(),
                _ => None,
            };
            let Some(object) = object else {
                return kInvalidArgument;
            };
            let raw = object.as_ptr();
            ((*(*raw).vtbl).queryInterface)(raw, iid.cast(), out)
        }
    }
}

impl IPluginFactory2Trait for Factory {
    unsafe fn getClassInfo2(&self, index: i32, info: *mut PClassInfo2) -> tresult {
        // SAFETY: Der Host übergibt Platz.
        unsafe {
            put("1.2.3", &mut (*info).version);
            put(CLASSES[index as usize].3, &mut (*info).subCategories);
        }
        kResultOk
    }
}

static ENTERED: AtomicBool = AtomicBool::new(false);

#[unsafe(no_mangle)]
pub extern "C" fn ModuleEntry(library: *mut c_void) -> bool {
    ENTERED.store(!library.is_null(), Ordering::Relaxed);
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn ModuleExit() -> bool {
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn GetPluginFactory() -> *mut IPluginFactory {
    if !ENTERED.load(Ordering::Relaxed) {
        return std::ptr::null_mut();
    }
    let factory = ComWrapper::new(Factory).to_com_ptr::<IPluginFactory>();
    factory.unwrap().into_raw()
}
