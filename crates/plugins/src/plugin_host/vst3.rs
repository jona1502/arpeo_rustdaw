//! VST3 im Host Prozess, über die Bindungen aus der Crate `vst3` (ADR 0059).
//!
//! VST3 trennt ein Plugin in Prozessor und Bedienung. Der Host trägt jeden Wert zur anderen Seite:
//! Gesetztes und Automation gehen im Block an den Prozessor und danach, im Haupt Thread, an die
//! Bedienung ([`Params`]). Dreht jemand im Fenster, kommt der Wert über den Briefkasten in den
//! nächsten Block.

use std::collections::BTreeSet;
use std::fs::File;
use std::mem::zeroed;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicPtr, AtomicU32};

use ::vst3::Steinberg::Vst::{
    AudioBusBuffers, BusDirection, BusDirections_, BusInfo, BusTypes_, ControllerNumbers_, Event,
    Event_::EventTypes_, IAudioProcessor, IAudioProcessorTrait, IComponent, IComponentHandler,
    IComponentTrait, IConnectionPoint, IConnectionPointTrait, IEditController,
    IEditControllerTrait, IEventList, IMidiMapping, IMidiMappingTrait, IParameterChanges,
    IUnitInfo, IUnitInfoTrait, MediaType, MediaTypes_, NoteOffEvent, NoteOnEvent, ParameterInfo,
    ParameterInfo_::ParameterFlags_, ProcessContext, ProcessContext_::StatesAndFlags_, ProcessData,
    ProcessModes_, ProcessSetup, ProgramListInfo, SpeakerArr, String128, SymbolicSampleSizes_,
    UnitInfo, ViewType,
};
use ::vst3::Steinberg::{
    FUnknown, IPlugFrame, IPlugView, IPlugViewTrait, IPluginBaseTrait, IPluginFactory,
    IPluginFactory3, IPluginFactory3Trait, IPluginFactoryTrait, TUID, ViewRect, kNotImplemented,
    kPlatformTypeX11EmbedWindowID, kResultOk, kResultTrue,
};
use ::vst3::{ComPtr, ComWrapper, Interface};
use clack_extensions::timer::TimerId;

use super::*;
use crate::discover::default_search_paths;
use crate::preset_files::{stem, vst_presets, vst_states};
use crate::vst3::{classes, id_text, load_factory, wide_text};
use crate::vst3_com::{Changes, Context, Events, Handler, Params, Stream, rect_size, stream_ptr};

/// So oft bekommt ein offenes Fenster die Werte des Prozessors.
const SYNC_PERIOD: Duration = Duration::from_millis(33);
/// Platz für Parameter, die ein Plugin je Block meldet.
const REPORTED: usize = 1024;

/// Das offene Fenster.
struct View {
    view: ComPtr<IPlugView>,
    resizable: bool,
    timer: Option<TimerId>,
}

/// Woher ein Preset kommt.
#[derive(Clone)]
enum Preset {
    /// Ein Programm: Parameter und sein Wert von 0 bis 1.
    Program(u32, f64),
    File(PathBuf),
}

struct Vst3 {
    core: Core,
    /// Was hinter jedem Namen aus [`Instance::presets`] steht.
    presets: Vec<Preset>,
    /// Kennung und Bündel des Plugins.
    id: String,
    bundle: PathBuf,
    component: ComPtr<IComponent>,
    audio_side: ComPtr<IAudioProcessor>,
    controller: ComPtr<IEditController>,
    /// Hält die Objekte, die das Plugin geliehen hat.
    context: ComWrapper<Context>,
    handler: ComWrapper<Handler>,
    params: Arc<Params>,
    /// Parameter, die nur MIDI Regler entgegennehmen, nach Kennung sortiert.
    midi: Vec<u32>,
    /// Welcher Parameter an welchem Regler der Tastatur hängt.
    wheels: Arc<Wheels>,
    ports: Ports,
    /// Ob Sidechain und weitere Ausgänge eingeschaltet sind.
    connected: (bool, bool),
    notes: bool,
    has_view: bool,
    setup: ProcessSetup,
    active: bool,
    latency: u32,
    audio: Option<AudioThread<Vst3Processor>>,
    view: Option<View>,
}

/// Der geliehene Zeiger auf eine Schnittstelle eines eigenen Objekts, null wenn es sie nicht hat.
fn lent<C: ::vst3::Class, I: Interface>(object: &ComWrapper<C>) -> *mut I {
    let pointer = object.as_com_ref::<I>();
    pointer.map_or(std::ptr::null_mut(), |p| p.as_ptr())
}

/// Legt ein Objekt der Fabrik an.
///
/// # Safety
///
/// Fremder Code, nur im Host Prozess.
unsafe fn create<I: Interface>(factory: &ComPtr<IPluginFactory>, cid: &TUID) -> Option<ComPtr<I>> {
    let mut object = std::ptr::null_mut();
    // SAFETY: Beide Kennungen sind 16 Bytes, `object` nimmt eine Referenz auf genau `I` auf.
    unsafe {
        let made = factory.createInstance(cid.as_ptr(), I::IID.as_ptr().cast(), &mut object);
        if made != kResultOk {
            return None;
        }
        ComPtr::from_raw(object.cast::<I>())
    }
}

/// Lädt das Bündel, legt Prozessor und Bedienung an, verbindet und aktiviert sie.
///
/// # Safety
///
/// Wie [`run`]: fremder Code, nur im eigenen Host Prozess.
pub(super) unsafe fn start(args: &HostArgs, max_frames: u32) -> Result<Box<dyn Instance>, Reply> {
    let error = |text: &str| Reply::Error(text.to_owned());
    let signals = Signals::new().map_err(Reply::Error)?;
    let watches: Rc<Watches> = Rc::default();
    let context = ComWrapper::new(Context::new(signals.clone(), watches.clone()));
    let handler = ComWrapper::new(Handler {
        signals: signals.clone(),
        params: OnceLock::new(),
        mailbox: OnceLock::new(),
        reread: AtomicBool::new(false),
        reactivate: AtomicBool::new(false),
        remap: AtomicBool::new(false),
    });
    let host: *mut FUnknown = lent(&context);
    // SAFETY: Vertrag von `start`. Alle Zeiger, die das Plugin bekommt, gehören Objekten, die bis
    // zum Ende des Prozesses leben (`Vst3` wird nie freigegeben), oder lokalen Werten für die Dauer
    // des Aufrufs. Alles läuft im Haupt Thread, die Reihenfolge folgt der Beschreibung von VST3.
    unsafe {
        let factory = load_factory(&args.plugin).map_err(Reply::Error)?;
        if let Some(factory) = factory.cast::<IPluginFactory3>() {
            factory.setHostContext(host);
        }
        let class = classes(&factory)
            .into_iter()
            .find(|c| id_text(&c.cid) == args.id)
            .ok_or_else(|| Reply::Error(format!("Plugin {} nicht im Bündel", args.id)))?;
        let component = create::<IComponent>(&factory, &class.cid)
            .ok_or_else(|| error("Plugin nicht anlegbar"))?;
        if component.initialize(host) != kResultOk {
            return Err(error("Plugin startet nicht"));
        }
        let audio_side = component
            .cast::<IAudioProcessor>()
            .ok_or_else(|| Reply::Unsupported("kein Audio".into()))?;
        let controller = match component.cast::<IEditController>() {
            Some(both) => both,
            None => separate_controller(&factory, &component, host)
                .ok_or_else(|| error("Plugin ohne Bedienung"))?,
        };
        // Vor dem ersten Rückruf müssen die Parameter stehen, der Rest folgt gleich.
        controller.setComponentHandler(lent::<_, IComponentHandler>(&handler));
        let state = Stream::new(&[]);
        if component.getState(stream_ptr(&state)) == kResultOk {
            controller.setComponentState(stream_ptr(&Stream::new(&state.bytes())));
        }
        let params = Arc::new(read_params(&controller));
        let _ = handler.params.set(params.clone());

        let midi = midi_params(&controller);
        let wheels = Arc::new(Wheels::default());
        wheels.read(&controller);

        let ports = read_ports(&component, &audio_side)?;
        let single = SymbolicSampleSizes_::kSample32 as i32;
        if audio_side.canProcessSampleSize(single) != kResultTrue {
            return Err(Reply::Unsupported("rechnet nicht mit 32 Bit".into()));
        }
        let mode = if args.offline {
            ProcessModes_::kOffline
        } else {
            ProcessModes_::kRealtime
        };
        let notes = bus_count(&component, MediaTypes_::kEvent, BusDirections_::kInput) > 0;
        let mut loaded = Vst3 {
            core: Core::new(signals, watches),
            component,
            audio_side,
            controller,
            context,
            handler,
            params,
            midi,
            presets: Vec::new(),
            id: args.id.clone(),
            bundle: args.plugin.clone(),
            wheels,
            ports,
            connected: (false, false),
            notes,
            has_view: false,
            setup: ProcessSetup {
                processMode: mode as i32,
                symbolicSampleSize: single,
                maxSamplesPerBlock: max_frames as i32,
                sampleRate: args.sample_rate,
            },
            active: false,
            latency: 0,
            audio: None,
            view: None,
        };
        loaded.core.param_ids = loaded.params.iter().map(|p| p.id).collect();
        loaded.activate().map_err(Reply::Error)?;
        loaded.has_view = HostWindow::available() && loaded.create_view().is_some();
        // Die Fabrik bleibt am Leben, manche Plugins hängen an ihr.
        std::mem::forget(factory);
        Ok(Box::new(loaded))
    }
}

/// Eine Bedienung als eigenes Objekt, mit dem Prozessor verbunden.
///
/// # Safety
///
/// Wie [`start`], `host` lebt bis zum Ende des Prozesses.
unsafe fn separate_controller(
    factory: &ComPtr<IPluginFactory>,
    component: &ComPtr<IComponent>,
    host: *mut FUnknown,
) -> Option<ComPtr<IEditController>> {
    // SAFETY: Vertrag der Funktion, `cid` nimmt die Kennung auf.
    unsafe {
        let mut cid: TUID = zeroed();
        if component.getControllerClassId(&mut cid) != kResultOk {
            return None;
        }
        let controller = create::<IEditController>(factory, &cid)?;
        if controller.initialize(host) != kResultOk {
            return None;
        }
        let ends = (
            component.cast::<IConnectionPoint>(),
            controller.cast::<IConnectionPoint>(),
        );
        if let (Some(a), Some(b)) = ends {
            a.connect(b.as_ptr());
            b.connect(a.as_ptr());
        }
        Some(controller)
    }
}

/// Liest die Beschreibung aller Parameter.
///
/// # Safety
///
/// Haupt Thread, die Bedienung ist angelegt.
unsafe fn param_infos(controller: &ComPtr<IEditController>) -> Vec<ParameterInfo> {
    // SAFETY: Vertrag der Funktion. `ParameterInfo` besteht aus Zahlen, null ist gültig.
    unsafe {
        let count = controller.getParameterCount().clamp(0, MAX_PARAMS as i32);
        let read = |index| {
            let mut info: ParameterInfo = zeroed();
            (controller.getParameterInfo(index, &mut info) == kResultOk).then_some(info)
        };
        (0..count).filter_map(read).collect()
    }
}

/// Die Parameter hinter den Reglern der Tastatur auf Kanal 1. Der Audio Thread liest sie, während
/// der Haupt Thread sie neu füllt.
struct Wheels([AtomicU32; ControllerNumbers_::kCountCtrlNumber as usize]);

/// Kein Parameter. Kennungen mit dem obersten Bit gehören nach VST3 dem Host.
const NO_PARAM: u32 = u32::MAX;

impl Default for Wheels {
    fn default() -> Self {
        Self(std::array::from_fn(|_| AtomicU32::new(NO_PARAM)))
    }
}

impl Wheels {
    /// # Safety
    ///
    /// Wie [`param_infos`].
    unsafe fn read(&self, controller: &ComPtr<IEditController>) {
        let mapping = controller.cast::<IMidiMapping>();
        for (number, slot) in (0..).zip(&self.0) {
            let mut id = 0;
            let found = mapping.as_ref().is_some_and(|m| {
                // SAFETY: Vertrag der Funktion.
                unsafe { m.getMidiControllerAssignment(0, 0, number, &mut id) == kResultOk }
            });
            slot.store(if found { id } else { NO_PARAM }, Ordering::Relaxed);
        }
    }
}

/// Parameter, die für das Plugin nur MIDI Regler sind. VST3 kennt keine Regler als Ereignis, manche
/// Baukästen legen dafür je Kanal 130 Parameter an. Was sich automatisieren lässt, ist ein echter
/// Parameter.
///
/// # Safety
///
/// Wie [`param_infos`].
unsafe fn midi_params(controller: &ComPtr<IEditController>) -> Vec<u32> {
    let Some(mapping) = controller.cast::<IMidiMapping>() else {
        return Vec::new();
    };
    let mut mapped = BTreeSet::new();
    for channel in 0..16 {
        for number in 0..ControllerNumbers_::kCountCtrlNumber as i16 {
            let mut id = 0;
            // SAFETY: Vertrag der Funktion.
            let found = unsafe { mapping.getMidiControllerAssignment(0, channel, number, &mut id) };
            if found == kResultOk {
                mapped.insert(id);
            }
        }
    }
    // SAFETY: Vertrag der Funktion.
    let infos = unsafe { param_infos(controller) };
    for info in infos {
        if has(&info, ParameterFlags_::kCanAutomate) {
            mapped.remove(&info.id);
        }
    }
    mapped.into_iter().collect()
}

/// Eine Liste von Programmen und der Parameter, der eines daraus wählt.
struct Bank {
    name: String,
    param: u32,
    steps: i32,
    names: Vec<String>,
}

/// Die Programme des Plugins. Ein Parameter mit `kIsProgramChange` wählt aus der Liste, die an
/// seiner Einheit hängt.
///
/// # Safety
///
/// Wie [`param_infos`].
unsafe fn programs(controller: &ComPtr<IEditController>) -> Vec<Bank> {
    let units = controller.cast::<IUnitInfo>();
    // SAFETY: Vertrag der Funktion. Die Strukturen bestehen aus Zahlen, null ist gültig.
    unsafe {
        let list_of = |unit: i32| {
            let units = units.as_ref()?;
            let count = units.getUnitCount().clamp(0, MAX_PRESETS as i32);
            (0..count).find_map(|i| {
                let mut info: UnitInfo = zeroed();
                let found = units.getUnitInfo(i, &mut info) == kResultOk && info.id == unit;
                found.then_some(info.programListId)
            })
        };
        let list_name = |list: i32| {
            let units = units.as_ref()?;
            let count = units.getProgramListCount().clamp(0, MAX_PRESETS as i32);
            (0..count).find_map(|i| {
                let mut info: ProgramListInfo = zeroed();
                let found = units.getProgramListInfo(i, &mut info) == kResultOk && info.id == list;
                found.then(|| wide_text(&info.name))
            })
        };
        let mut left = MAX_PRESETS;
        let mut banks = Vec::new();
        for info in param_infos(controller) {
            if !has(&info, ParameterFlags_::kIsProgramChange) || info.stepCount < 1 {
                continue;
            }
            let list = list_of(info.unitId);
            let name = |at: u32| {
                let mut text: String128 = zeroed();
                let listed = units.as_ref().zip(list).is_some_and(|(units, list)| {
                    units.getProgramName(list, at as i32, &mut text) == kResultOk
                });
                if !listed || wide_text(&text).is_empty() {
                    text = zeroed();
                    let value = f64::from(at) / f64::from(info.stepCount);
                    controller.getParamStringByValue(info.id, value, &mut text);
                }
                let text = wide_text(&text);
                if text.is_empty() {
                    format!("Programm {}", at + 1)
                } else {
                    text
                }
            };
            let count = (info.stepCount as usize).saturating_add(1).min(left);
            left -= count;
            banks.push(Bank {
                name: list
                    .and_then(list_name)
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| wide_text(&info.title)),
                param: info.id,
                steps: info.stepCount,
                names: (0..count as u32).map(name).collect(),
            });
        }
        banks
    }
}

/// Wo `.vstpreset` Dateien liegen: die Ordner aus der Beschreibung von VST3, dazu neben den Plugins.
fn preset_dirs(bundle: &Path) -> Vec<PathBuf> {
    let beside = default_search_paths();
    let beside = beside.iter().map(PathBuf::as_path).chain(bundle.parent());
    let mut dirs: Vec<PathBuf> = beside.map(|dir| dir.join("presets")).collect();
    dirs.extend(["/usr/share/vst3/presets", "/usr/local/share/vst3/presets"].map(PathBuf::from));
    dirs
}

fn finite(value: f64) -> f64 {
    if value.is_finite() { value } else { 0.0 }
}

fn has(info: &ParameterInfo, flags: i32) -> bool {
    info.flags & flags != 0
}

/// # Safety
///
/// Wie [`param_infos`].
unsafe fn read_params(controller: &ComPtr<IEditController>) -> Params {
    // SAFETY: Vertrag der Funktion.
    let infos = unsafe { param_infos(controller) };
    Params::new(infos.into_iter().map(|info| {
        // SAFETY: Vertrag der Funktion.
        let value = unsafe { controller.getParamNormalized(info.id) };
        let max = f64::from(info.stepCount.max(1));
        (
            info.id,
            max,
            has(&info, ParameterFlags_::kIsReadOnly),
            value,
        )
    }))
}

/// # Safety
///
/// Das Plugin ist angelegt, Haupt Thread.
unsafe fn bus_count(component: &ComPtr<IComponent>, media: u32, direction: u32) -> u32 {
    // SAFETY: Vertrag der Funktion.
    let count = unsafe { component.getBusCount(media as MediaType, direction as BusDirection) };
    u32::try_from(count).unwrap_or(0)
}

/// Bittet um Stereo, wo der Haupt Anschluss es nicht hat, liest die Anschlüsse und schaltet die
/// Haupt Anschlüsse ein. Die übrigen bleiben aus, bis [`Instance::connect`] sie braucht: manches
/// Plugin verhält sich mit eingeschaltetem Sidechain anders.
///
/// # Safety
///
/// Das Plugin ist angelegt und noch nicht aktiv, Haupt Thread.
unsafe fn read_ports(
    component: &ComPtr<IComponent>,
    audio_side: &ComPtr<IAudioProcessor>,
) -> Result<Ports, Reply> {
    let unsupported = |text: String| Reply::Unsupported(text);
    let audio = MediaTypes_::kAudio;
    let read = |direction: u32| -> Result<Vec<Port>, Reply> {
        // SAFETY: Vertrag der Funktion, `BusInfo` besteht aus Zahlen.
        unsafe {
            let count = bus_count(component, audio, direction);
            if count > MAX_PORTS {
                return Err(unsupported(format!("{count} Audio Anschlüsse")));
            }
            let mut ports = Vec::new();
            for index in 0..count as i32 {
                let mut info: BusInfo = zeroed();
                let dir = direction as BusDirection;
                if component.getBusInfo(audio as MediaType, dir, index, &mut info) != kResultOk {
                    return Err(unsupported("Audio Anschluss nicht lesbar".into()));
                }
                let channels = u32::try_from(info.channelCount).unwrap_or(0);
                if channels > MAX_PORT_CHANNELS {
                    return Err(unsupported(format!("{channels} Kanäle")));
                }
                ports.push(Port {
                    channels: channels as usize,
                    main: info.busType == BusTypes_::kMain as i32,
                });
            }
            // Genau ein Haupt Anschluss: der erste so markierte, sonst der erste.
            let main = ports.iter().position(|p| p.main).unwrap_or(0);
            for (i, port) in ports.iter_mut().enumerate() {
                port.main = i == main;
            }
            Ok(ports)
        }
    };
    let arrangements = |ports: &[Port], direction: u32| {
        let one = |(index, port): (usize, &Port)| {
            let mut arrangement = SpeakerArr::kStereo;
            if !port.main {
                let dir = direction as BusDirection;
                // SAFETY: Vertrag der Funktion, `arrangement` nimmt das Ergebnis auf.
                unsafe { audio_side.getBusArrangement(dir, index as i32, &mut arrangement) };
            }
            arrangement
        };
        ports.iter().enumerate().map(one).collect::<Vec<_>>()
    };
    let (inputs, outputs) = (
        read(BusDirections_::kInput)?,
        read(BusDirections_::kOutput)?,
    );
    let odd = |ports: &[Port]| ports.iter().any(|p| p.main && p.channels != 2);
    if odd(&inputs) || odd(&outputs) {
        let mut ins = arrangements(&inputs, BusDirections_::kInput);
        let mut outs = arrangements(&outputs, BusDirections_::kOutput);
        // SAFETY: Vertrag der Funktion, beide Listen haben die genannte Länge. Lehnt das Plugin
        // ab, gilt seine eigene Anordnung, die gleich gelesen wird.
        unsafe {
            audio_side.setBusArrangements(
                ins.as_mut_ptr(),
                ins.len() as i32,
                outs.as_mut_ptr(),
                outs.len() as i32,
            );
        }
    }
    let ports = Ports {
        inputs: read(BusDirections_::kInput)?,
        outputs: read(BusDirections_::kOutput)?,
    };
    if !ports.outputs.iter().any(|p| p.main && p.channels > 0) {
        return Err(unsupported("kein Audio Ausgang".into()));
    }
    // SAFETY: Vertrag der Funktion.
    unsafe {
        switch_ports(component, &ports, false, false);
        if bus_count(component, MediaTypes_::kEvent, BusDirections_::kInput) > 0 {
            let (media, input) = (MediaTypes_::kEvent, BusDirections_::kInput);
            component.activateBus(media as MediaType, input as BusDirection, 0, 1);
        }
    }
    Ok(ports)
}

/// Schaltet die Haupt Anschlüsse ein, Sidechain und weitere Ausgänge nach Wunsch, alles andere aus.
///
/// # Safety
///
/// Das Plugin ist angelegt und nicht aktiv, Haupt Thread. `ports` sind seine Anschlüsse.
unsafe fn switch_ports(component: &ComPtr<IComponent>, ports: &Ports, side: bool, outputs: bool) {
    let activate = |direction: u32, index: usize, on: bool| {
        let (media, direction) = (MediaTypes_::kAudio as MediaType, direction as BusDirection);
        // SAFETY: Vertrag der Funktion, der Anschluss existiert.
        unsafe { component.activateBus(media, direction, index as i32, u8::from(on)) };
    };
    for (i, port) in ports.inputs.iter().enumerate() {
        let on = port.main || (side && ports.side() == Some(i));
        activate(BusDirections_::kInput, i, on);
    }
    for (i, port) in ports.outputs.iter().enumerate() {
        let on = port.main || (outputs && ports.extra().any(|extra| extra == i));
        activate(BusDirections_::kOutput, i, on);
    }
}

// Alle `unsafe` Blöcke in dieser Implementierung rufen das Plugin im Haupt Thread des Host
// Prozesses auf (Vertrag von `run`), mit Zeigern auf lebende Werte oder Objekte aus `self`.
impl Vst3 {
    fn activate(&mut self) -> Result<(), String> {
        // SAFETY: Siehe oben, das Plugin ist inaktiv.
        unsafe {
            if self.audio_side.setupProcessing(&mut self.setup) != kResultOk {
                return Err("Plugin lehnt Rate oder Blockgröße ab".into());
            }
            if self.component.setActive(1) != kResultOk {
                return Err("Plugin nicht aktivierbar".into());
            }
            self.active = true;
            let latency = self.audio_side.getLatencySamples();
            self.latency = latency.min(crate::control::MAX_LATENCY);
        }
        Ok(())
    }

    /// Aktiviert das angehaltene Plugin wieder.
    fn restart(&mut self, link: &Link) {
        exit_unless_restarted(self.activate());
        self.resume(link);
    }

    /// Lässt das gerade aktivierte Plugin rechnen.
    fn resume(&mut self, link: &Link) {
        // Manche melden bei jedem Aktivieren eine neue Latenz, das liefe sonst im Kreis.
        self.handler.reactivate.store(false, Ordering::Release);
        exit_unless_restarted(self.start_audio(link));
    }

    fn deactivate(&mut self) {
        if std::mem::take(&mut self.active) {
            // SAFETY: Siehe oben, der Audio Thread steht.
            unsafe { self.component.setActive(0) };
        }
    }

    /// Reicht der Bedienung Werte aus dem Audio Thread nach.
    fn sync(&self) {
        self.params.sync(|id, value| {
            // SAFETY: Siehe oben.
            unsafe { self.controller.setParamNormalized(id, value) };
        });
    }

    /// Die Bedienung hat Werte geändert, etwa für ein Preset. Der Prozessor erfährt davon nur über
    /// den Host.
    fn reread(&self) {
        let Some(mailbox) = self.handler.mailbox.get() else {
            return;
        };
        for param in self.params.iter().filter(|p| !p.read_only) {
            // SAFETY: Siehe oben.
            let value = unsafe { self.controller.getParamNormalized(param.id) };
            let differs = value.is_finite() && (value - param.known()).abs() > 1e-9;
            // Erst nach dem Lesen fragen: kam gerade Automation, ist der Wert nur veraltet.
            if differs && param.settled() {
                param.settle(value);
                set(mailbox, param.id, value * param.max);
            }
        }
    }

    /// Gibt Prozessor und Bedienung ihren Zustand. `false`, wenn der Prozessor ablehnt und `strict`
    /// gilt, dann bleibt die Bedienung, wie sie war.
    fn restore(&self, sound: &[u8], view: &[u8], strict: bool) -> bool {
        // SAFETY: Haupt Thread, die Ströme leben während der Aufrufe. VST3 erlaubt das Laden auch
        // während der Prozessor rechnet.
        unsafe {
            // Die Antwort sagt nichts Verlässliches: manche lehnen einen leeren Zustand ab, den
            // sie selbst geschrieben haben.
            let taken = self.component.setState(stream_ptr(&Stream::new(sound)));
            if strict && taken != kResultOk {
                return false;
            }
            self.controller
                .setComponentState(stream_ptr(&Stream::new(sound)));
            if !view.is_empty() {
                self.controller.setState(stream_ptr(&Stream::new(view)));
            }
            // Beide Seiten kennen den Zustand jetzt, nichts davon geht noch einmal hinüber.
            for param in self.params.iter() {
                param.settle(self.controller.getParamNormalized(param.id));
            }
        }
        true
    }

    fn load_file(&mut self, path: &Path) -> Result<(), String> {
        let mut file = Vec::new();
        let limit = MAX_STATE as u64 + 1;
        File::open(path)
            .and_then(|f| f.take(limit).read_to_end(&mut file))
            .map_err(|e| format!("Preset nicht lesbar: {e}"))?;
        if file.len() > MAX_STATE {
            return Err("Preset zu groß".into());
        }
        let (sound, view) = vst_states(&file, &self.id)?;
        let taken = self.restore(sound, view, true);
        taken
            .then_some(())
            .ok_or("Plugin lehnt das Preset ab".into())
    }

    fn create_view(&self) -> Option<ComPtr<IPlugView>> {
        // SAFETY: Siehe oben, die Referenz gehört dem Aufrufer.
        unsafe {
            let view = ComPtr::from_raw(self.controller.createView(ViewType::kEditor))?;
            let fits = view.isPlatformTypeSupported(kPlatformTypeX11EmbedWindowID);
            (fits == kResultTrue).then_some(view)
        }
    }

    /// Die Größe, die das Fenster des Plugins gerade will.
    fn view_size(&self, view: &ComPtr<IPlugView>) -> Option<GuiSize> {
        // SAFETY: Siehe oben, das Rechteck besteht aus Zahlen.
        unsafe {
            let mut rect: ViewRect = zeroed();
            (view.getSize(&mut rect) == kResultOk).then(|| rect_size(&rect))?
        }
    }
}

impl Instance for Vst3 {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn caps(&mut self) -> Caps {
        Caps {
            gui: self.has_view,
            notes: self.notes,
            state: true,
            sidechain: self.ports.side().is_some(),
            outputs: self.ports.extra().count() as u8,
        }
    }

    fn latency(&mut self) -> u32 {
        self.latency
    }

    fn params(&mut self) -> Vec<ParamInfo> {
        self.sync();
        // SAFETY: Haupt Thread, die Bedienung lebt.
        let infos = unsafe { param_infos(&self.controller) };
        let mut out = Vec::new();
        for info in infos {
            // Kommt ein Parameter erst zur Laufzeit dazu, kennt ihn der Prozessor hier nicht.
            let Some(param) = self.params.get(info.id) else {
                continue;
            };
            // SAFETY: Haupt Thread, `text` nimmt den Text samt NUL auf.
            let (value, mut text) = unsafe {
                let value = finite(self.controller.getParamNormalized(info.id));
                let mut text: String128 = zeroed();
                let shown = self
                    .controller
                    .getParamStringByValue(info.id, value, &mut text);
                let shown = (shown == kResultOk).then(|| wide_text(&text));
                (value, shown.unwrap_or_default())
            };
            let unit = wide_text(&info.units);
            if !unit.is_empty() && !text.is_empty() && !text.ends_with(&unit) {
                text = format!("{text} {unit}");
            }
            let hidden = ParameterFlags_::kIsReadOnly
                | ParameterFlags_::kIsHidden
                | ParameterFlags_::kIsBypass;
            out.push(ParamInfo {
                id: info.id,
                name: wide_text(&info.title),
                min: 0.0,
                max: param.max,
                default: finite(info.defaultNormalizedValue).clamp(0.0, 1.0) * param.max,
                value: value.clamp(0.0, 1.0) * param.max,
                stepped: info.stepCount > 0,
                hidden: has(&info, hidden) || self.midi.binary_search(&info.id).is_ok(),
                automatable: has(&info, ParameterFlags_::kCanAutomate) && !param.read_only,
                text,
            });
        }
        out
    }

    /// Zustand von Prozessor und Bedienung: Länge des ersten in vier Bytes, dann beide.
    fn save_state(&mut self) -> Result<Vec<u8>, String> {
        self.sync();
        let (sound, view) = (Stream::new(&[]), Stream::new(&[]));
        // SAFETY: Haupt Thread, die Ströme leben während der Aufrufe.
        unsafe {
            if self.component.getState(stream_ptr(&sound)) != kResultOk {
                return Err("Zustand nicht lesbar".into());
            }
            // Die Bedienung hat oft keinen eigenen.
            self.controller.getState(stream_ptr(&view));
        }
        let (sound, view) = (sound.bytes(), view.bytes());
        if 4 + sound.len() + view.len() > MAX_STATE {
            return Err("Zustand zu groß".into());
        }
        let mut out = (sound.len() as u32).to_le_bytes().to_vec();
        out.extend(sound);
        out.extend(view);
        Ok(out)
    }

    fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        let parts = data.split_first_chunk::<4>().and_then(|(len, rest)| {
            let len = usize::try_from(u32::from_le_bytes(*len)).ok()?;
            rest.split_at_checked(len)
        });
        let (sound, view) = parts.ok_or("Zustand ist beschädigt")?;
        self.restore(sound, view, false);
        Ok(())
    }

    fn presets(&mut self) -> Vec<String> {
        // SAFETY: Haupt Thread, die Bedienung lebt.
        let banks = unsafe { programs(&self.controller) };
        let many = banks.len() > 1;
        self.presets.clear();
        let mut names = Vec::new();
        for bank in banks {
            for (at, name) in (0u32..).zip(bank.names) {
                let value = f64::from(at) / f64::from(bank.steps);
                self.presets.push(Preset::Program(bank.param, value));
                names.push(if many {
                    format!("{}: {name}", bank.name)
                } else {
                    name
                });
            }
        }
        for file in vst_presets(&preset_dirs(&self.bundle), &self.id) {
            names.push(stem(&file));
            self.presets.push(Preset::File(file));
        }
        names
    }

    /// Ein Programm wählt VST3 über einen Parameter, der Rest geht den Weg jedes Reglers. Eine Datei
    /// enthält den ganzen Zustand.
    fn load_preset(&mut self, index: usize) -> Result<(), String> {
        let preset = self.presets.get(index).ok_or("Preset gibt es nicht")?;
        let (id, value) = match preset.clone() {
            Preset::Program(id, value) => (id, value),
            Preset::File(path) => return self.load_file(&path),
        };
        let param = self.params.get(id).filter(|p| !p.read_only);
        let (param, mailbox) = param
            .zip(self.handler.mailbox.get())
            .ok_or("Programm nicht wählbar")?;
        // Wie viele Stufen es gibt, kann sich seit dem Start geändert haben.
        set(mailbox, id, value * param.max);
        Ok(())
    }

    /// Anschlüsse lassen sich nur ohne Betrieb schalten, das Plugin startet dafür neu.
    fn connect(&mut self, side: bool, outputs: bool, link: &Link) -> Result<(), String> {
        let wanted = (
            side && self.ports.side().is_some(),
            outputs && self.ports.extra().next().is_some(),
        );
        if self.connected == wanted {
            return Ok(());
        }
        self.stop_audio(link);
        // SAFETY: Haupt Thread, das Plugin ist nicht mehr aktiv.
        let switch = |s: &Self, (side, outputs): (bool, bool)| unsafe {
            switch_ports(&s.component, &s.ports, side, outputs);
        };
        switch(self, wanted);
        let activated = self.activate();
        if activated.is_ok() {
            self.connected = wanted;
            self.resume(link);
        } else {
            // Mit den alten Anschlüssen lief es noch.
            switch(self, self.connected);
            self.restart(link);
        }
        activated
    }

    fn start_audio(&mut self, link: &Link) -> Result<(), String> {
        let _ = self.handler.mailbox.set(link.mailbox.clone());
        let processor = Vst3Processor::new(self);
        let ranges = ranges(&self.params());
        let ports = self.ports.clone();
        self.audio = Some(spawn_audio(link, &self.core, ports, ranges, processor)?);
        Ok(())
    }

    fn stop_audio(&mut self, link: &Link) {
        if let Some(audio) = self.audio.take() {
            audio.stop(&link.shm);
        }
        self.deactivate();
    }

    fn serve(&mut self, link: &Link) {
        // Die DAW fragt laufend den Stand ab, so erfährt die Bedienung auch ohne Fenster bald von
        // der Automation.
        self.sync();
        if self.handler.reread.swap(false, Ordering::AcqRel) {
            self.reread();
        }
        if self.handler.remap.swap(false, Ordering::AcqRel) {
            // SAFETY: Haupt Thread, die Bedienung lebt.
            unsafe { self.wheels.read(&self.controller) };
        }
        if !self.handler.reactivate.swap(false, Ordering::AcqRel) {
            return;
        }
        // Die neue Latenz steht erst nach dem Aktivieren fest, also immer neu starten.
        self.stop_audio(link);
        self.restart(link);
    }

    fn serve_watches(&mut self, ready: &[(RawFd, FdFlags)]) {
        for &(fd, _) in ready {
            if self.core.watches.has_fd(fd) {
                self.context.ready(fd);
            }
        }
        let own = self.view.as_ref().and_then(|v| v.timer);
        for id in self.core.watches.due(Instant::now()) {
            if own == Some(id) {
                self.sync();
            } else if self.core.watches.has_timer(id) {
                self.context.tick(id);
            }
        }
    }

    fn open_gui(&mut self, title: &str) -> Result<(), String> {
        if self.view.is_some() {
            if let Some(window) = &mut self.core.window {
                window.show().map_err(|e| e.to_string())?;
            }
            return Ok(());
        }
        self.sync();
        let view = self.create_view().ok_or("Plugin hat kein Fenster")?;
        // SAFETY: Haupt Thread, das Fenster lebt.
        let resizable = unsafe { view.canResize() } == kResultTrue;
        let size = self.view_size(&view).unwrap_or(DEFAULT_GUI);
        let mut window = HostWindow::create(title, (size.width, size.height), resizable)
            .map_err(|e| format!("Fenster nicht anlegbar: {e}"))?;
        window.show().map_err(|e| e.to_string())?;
        self.context.size.set(Some((size.width, size.height)));
        let parent = std::ptr::without_provenance_mut(window.id() as usize);
        // SAFETY: Haupt Thread. Rahmen und Fenster leben, bis `close_gui` die Oberfläche gelöst
        // hat, im Fehlerfall löst sie gleich der Zweig hier.
        let attached = unsafe {
            view.setFrame(lent::<_, IPlugFrame>(&self.context));
            let attached = view.attached(parent, kPlatformTypeX11EmbedWindowID) == kResultOk;
            if !attached {
                view.setFrame(std::ptr::null_mut());
            }
            attached
        };
        if !attached {
            return Err("Plugin öffnet sein Fenster nicht".into());
        }
        // Manche kennen ihre Größe erst jetzt.
        if let Some(now) = self.view_size(&view).filter(|now| *now != size) {
            self.context.size.set(Some((now.width, now.height)));
            self.core.signals.wish_size(now);
        }
        self.core.window = Some(window);
        self.view = Some(View {
            view,
            resizable,
            timer: self.core.watches.add_timer(SYNC_PERIOD),
        });
        Ok(())
    }

    fn close_gui(&mut self) {
        if let Some(open) = self.view.take() {
            if let Some(timer) = open.timer {
                self.core.watches.remove_timer(timer);
            }
            // SAFETY: Haupt Thread, das Fenster lebt bis nach dem Lösen.
            unsafe {
                open.view.setFrame(std::ptr::null_mut());
                open.view.removed();
            }
            self.params.release_all();
            self.core.signals.changed.store(true, Ordering::Release);
        }
        self.core.window = None;
    }

    fn gui_open(&self) -> bool {
        self.view.is_some()
    }

    fn resizable(&self) -> bool {
        self.view.as_ref().is_some_and(|v| v.resizable)
    }

    fn resized(&mut self, size: GuiSize) {
        let Some(open) = &self.view else {
            return;
        };
        if self.context.size.get() == Some((size.width, size.height)) {
            return;
        }
        let mut rect = ViewRect {
            left: 0,
            top: 0,
            right: size.width as i32,
            bottom: size.height as i32,
        };
        // SAFETY: Haupt Thread, das Rechteck lebt während der Aufrufe.
        unsafe {
            open.view.checkSizeConstraint(&mut rect);
            let size = rect_size(&rect).unwrap_or(size);
            self.context.size.set(Some((size.width, size.height)));
            open.view.onSize(&mut rect);
        }
    }
}

/// Ein Audio Anschluss, wie der Prozessor ihn sieht: Zeiger auf die Puffer seiner Kanäle, je Block
/// neu gesetzt. `AtomicPtr`, damit der Prozessor in den Audio Thread wandern darf.
type Bus = Vec<AtomicPtr<f32>>;

/// Das Plugin im Audio Thread.
struct Vst3Processor {
    audio_side: ComPtr<IAudioProcessor>,
    params: Arc<Params>,
    wheels: Arc<Wheels>,
    ins: Vec<Bus>,
    outs: Vec<Bus>,
    in_buses: Vec<AudioBusBuffers>,
    out_buses: Vec<AudioBusBuffers>,
    changes: ComWrapper<Changes>,
    reported: ComWrapper<Changes>,
    events: ComWrapper<Events>,
    /// Für die Noten, die ein Plugin selbst spielt.
    played: ComWrapper<Events>,
    held: [bool; 128],
    setup: ProcessSetup,
    context: ProcessContext,
}

impl Vst3Processor {
    fn new(plugin: &Vst3) -> Self {
        let pointers = |ports: &[Port]| -> Vec<Bus> {
            let bus = |p: &Port| (0..p.channels).map(|_| AtomicPtr::default()).collect();
            ports.iter().map(bus).collect()
        };
        // SAFETY: Beide Strukturen bestehen aus Zahlen und Zeigern, null ist gültig.
        let (bus, mut context) =
            unsafe { (zeroed::<AudioBusBuffers>(), zeroed::<ProcessContext>()) };
        context.sampleRate = plugin.setup.sampleRate;
        context.timeSigNumerator = 4;
        context.timeSigDenominator = 4;
        Self {
            audio_side: plugin.audio_side.clone(),
            params: plugin.params.clone(),
            wheels: plugin.wheels.clone(),
            ins: pointers(&plugin.ports.inputs),
            outs: pointers(&plugin.ports.outputs),
            in_buses: vec![bus; plugin.ports.inputs.len()],
            out_buses: vec![bus; plugin.ports.outputs.len()],
            changes: Changes::new(PARAM_RING + EVENTS_PER_BLOCK),
            reported: Changes::new(REPORTED),
            events: Events::new(NOTE_RING + 128),
            played: Events::new(0),
            held: [false; 128],
            setup: plugin.setup,
            context,
        }
    }

    fn locate(&mut self, at: &Position, frames: usize) {
        use StatesAndFlags_::*;
        let context = &mut self.context;
        let mut state = kTimeSigValid | kContTimeValid;
        if at.tempo > 0.0 {
            state |= kTempoValid | kProjectTimeMusicValid | kBarPositionValid;
        }
        if at.playing {
            state |= kPlaying;
        }
        context.state = state;
        context.projectTimeSamples = (at.seconds * context.sampleRate).round() as i64;
        context.projectTimeMusic = at.beats;
        context.barPositionMusic = (at.beats / 4.0).floor() * 4.0;
        context.tempo = at.tempo;
        context.continousTimeSamples = context.continousTimeSamples.wrapping_add(frames as i64);
    }

    /// Ruft den Prozessor. Ohne Frames nur, um Parameter zu übergeben, dann auch ohne Anschlüsse.
    fn call(&mut self, frames: usize) -> bool {
        self.reported.clear();
        let buses = |list: &mut Vec<AudioBusBuffers>| match frames {
            0 => (0, std::ptr::null_mut()),
            _ => (list.len() as i32, list.as_mut_ptr()),
        };
        let (inputs, outputs) = (buses(&mut self.in_buses), buses(&mut self.out_buses));
        let mut data = ProcessData {
            processMode: self.setup.processMode,
            symbolicSampleSize: self.setup.symbolicSampleSize,
            numSamples: frames as i32,
            numInputs: inputs.0,
            numOutputs: outputs.0,
            inputs: inputs.1,
            outputs: outputs.1,
            inputParameterChanges: lent::<_, IParameterChanges>(&self.changes),
            outputParameterChanges: lent::<_, IParameterChanges>(&self.reported),
            inputEvents: lent::<_, IEventList>(&self.events),
            outputEvents: lent::<_, IEventList>(&self.played),
            processContext: &mut self.context,
        };
        // SAFETY: Eigener Host Prozess (Vertrag von `run`). Alles in `data` gehört `self` und lebt
        // während des Aufrufs, die Puffer der Anschlüsse hat `process` für diesen Block gesetzt.
        let ok = unsafe { self.audio_side.process(&mut data) } == kResultOk;
        self.changes.clear();
        self.events.clear();
        for (id, value) in self.reported.values() {
            if let Some(param) = self.params.get(id).filter(|_| value.is_finite()) {
                self.params.processed(param, value.clamp(0.0, 1.0));
            }
        }
        ok
    }

    fn release(&mut self, key: u8, time: u32) {
        let mut event = event(time, EventTypes_::kNoteOffEvent);
        event.__field0.noteOff = NoteOffEvent {
            channel: 0,
            pitch: i16::from(key),
            velocity: 0.0,
            noteId: i32::from(key),
            tuning: 0.0,
        };
        self.events.put(event);
    }
}

fn event(time: u32, kind: u32) -> Event {
    // SAFETY: Ein Ereignis besteht aus Zahlen und Zeigern, null ist gültig.
    let mut event: Event = unsafe { zeroed() };
    event.sampleOffset = time as i32;
    event.r#type = kind as u16;
    event
}

/// Zeigt die Anschlüsse des Prozessors auf die Puffer dieses Blocks.
fn point(buses: &mut [AudioBusBuffers], pointers: &mut [Bus], buffers: &mut PortBuffers) {
    for ((bus, pointers), port) in buses.iter_mut().zip(pointers).zip(buffers) {
        for (pointer, buffer) in pointers.iter_mut().zip(port) {
            *pointer.get_mut() = buffer.as_mut_ptr();
        }
        bus.numChannels = pointers.len() as i32;
        bus.silenceFlags = 0;
        // `AtomicPtr<f32>` hat dieselbe Darstellung wie `*mut f32`.
        bus.__field0.channelBuffers32 = pointers.as_mut_ptr().cast();
    }
}

impl Processor for Vst3Processor {
    fn begin(&mut self) -> bool {
        // SAFETY: Das Plugin ist aktiv. Viele sagen nur, dass sie es nicht brauchen.
        let started = unsafe { self.audio_side.setProcessing(1) };
        started == kResultOk || started == kNotImplemented
    }

    fn end(&mut self) {
        // SAFETY: Wie bei `begin`.
        unsafe { self.audio_side.setProcessing(0) };
    }

    fn param(&mut self, id: u32, value: f64) {
        let Some(param) = self.params.get(id) else {
            return;
        };
        if value.is_finite() {
            let value = (value / param.max).clamp(0.0, 1.0);
            self.changes.put(id, value);
            self.params.processed(param, value);
        }
    }

    fn note(&mut self, note: PackedNote, time: u32) {
        let key = note.key & 0x7f;
        self.held[usize::from(key)] = note.on;
        if !note.on {
            return self.release(key, time);
        }
        let mut event = event(time, EventTypes_::kNoteOnEvent);
        event.__field0.noteOn = NoteOnEvent {
            channel: 0,
            pitch: i16::from(key),
            tuning: 0.0,
            velocity: note.velocity.clamp(0.0, 1.0),
            length: 0,
            noteId: i32::from(key),
        };
        self.events.put(event);
    }

    fn control(&mut self, control: PackedControl, _time: u32) {
        let id = self.wheels.0.get(usize::from(control.number));
        let id = id.map_or(NO_PARAM, |id| id.load(Ordering::Relaxed));
        if let Some(param) = self.params.get(id) {
            // Je Block zählt der letzte Wert, ein Block hat höchstens 256 Frames.
            let value = control.normalized();
            self.changes.put(id, value);
            self.params.processed(param, value);
        }
    }

    fn panic(&mut self) {
        for key in 0..128u8 {
            if std::mem::take(&mut self.held[usize::from(key)]) {
                self.release(key, 0);
            }
        }
    }

    fn process(
        &mut self,
        inputs: &mut PortBuffers,
        outputs: &mut PortBuffers,
        frames: usize,
        at: &Position,
    ) -> Outcome {
        point(&mut self.in_buses, &mut self.ins, inputs);
        point(&mut self.out_buses, &mut self.outs, outputs);
        self.locate(at, frames);
        Outcome {
            ok: self.call(frames),
            changed: false,
        }
    }

    fn flush(&mut self, _asked: bool) -> bool {
        if !self.changes.is_empty() {
            self.call(0);
        }
        false
    }
}
