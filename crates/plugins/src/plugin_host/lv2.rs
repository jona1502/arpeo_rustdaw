//! LV2 im Host Prozess, über `livi` und `lilv` (ADR 0058).
//!
//! **Regler.** Ein Parameter ist ein Control Eingang, seine Kennung der Index des Anschlusses. Die
//! aktuellen Werte liegen als Atomics in [`Shared`], so lesen Haupt Thread und Fenster sie, ohne
//! den Audio Thread zu stören.
//!
//! **Instanz.** LV2 trennt Instanz und Prozessor nicht. Beide Threads teilen sie sich hinter einer
//! Sperre: der Audio Thread hält sie während eines Blocks, der Haupt Thread nur beim Sichern und
//! Laden des Zustands. Ein Block, der darauf wartet, verpasst höchstens seine Frist und bleibt
//! trocken, die DAW wartet nie.

use std::sync::MutexGuard;
use std::sync::atomic::AtomicU32;

use livi::event::{LV2AtomEventBuilder, LV2AtomSequence};
use livi::{EmptyPortConnections, Features, FeaturesBuilder, PortIndex, PortType, World};

use super::*;
use crate::discover::default_search_paths;
use crate::gtk_thread::{GtkThread, Opened};
use crate::lv2::{has_property, has_sound_ports, midi_inputs, open_bundle, supports};
use crate::lv2_presets::{Presets, restore};
use crate::lv2_ui::{Link as UiLink, Pipe, Ui};

/// So groß ist die Folge der Ereignisse eines Anschlusses mindestens, in Bytes.
const SEQUENCE: usize = 64 << 10;
/// Und höchstens, falls ein Plugin Unsinn verlangt.
const MAX_SEQUENCE: usize = 16 << 20;
/// Größtes Ereignis aus dem Fenster des Plugins.
pub(crate) const MAX_UI_EVENT: usize = 32 << 10;
/// So oft wird das Fenster des Plugins bedient.
const UI_PERIOD: Duration = Duration::from_millis(33);
/// Kennung, unter der ein Zustand in seinem Text steht.
const STATE_URI: &str = "urn:arpeo:state";
const TIME_POSITION: &str = "http://lv2plug.in/ns/ext/time#Position";

/// Ein Anschluss mit einem Wert je Block, in beide Richtungen.
pub(crate) struct Control {
    pub(crate) index: u32,
    /// Der aktuelle Wert als Bits.
    value: AtomicU32,
}

impl Control {
    pub(crate) fn get(&self) -> f32 {
        f32::from_bits(self.value.load(Ordering::Relaxed))
    }

    pub(crate) fn set(&self, value: f32) {
        self.value.store(value.to_bits(), Ordering::Relaxed);
    }
}

/// Was sich Haupt Thread, Audio Thread und Fenster teilen.
pub(crate) struct Shared {
    /// Eingänge und Ausgänge, nach Index sortiert.
    pub(crate) controls: Vec<Control>,
    /// Name und Index aller Anschlüsse.
    pub(crate) symbols: Vec<(String, u32)>,
    latency: AtomicU32,
    /// Ereignisse vom Fenster an das Plugin und zurück.
    pub(crate) to_plugin: Pipe,
    pub(crate) to_ui: Pipe,
}

impl Shared {
    fn control(&self, index: u32) -> Option<&Control> {
        self.controls.get(self.position(index)?)
    }

    /// Der Platz des Anschlusses in [`Shared::controls`].
    pub(crate) fn position(&self, index: u32) -> Option<usize> {
        self.controls.binary_search_by_key(&index, |c| c.index).ok()
    }
}

/// Die Beschreibung eines Reglers, ohne seinen Wert.
struct Knob {
    info: ParamInfo,
    /// Benannte Werte.
    points: Vec<(f32, String)>,
    toggled: bool,
    unit: &'static str,
}

impl Knob {
    fn at(&self, value: f32) -> ParamInfo {
        let near = |p: &&(f32, String)| (p.0 - value).abs() < 1e-4;
        let text = if let Some((_, label)) = self.points.iter().find(near) {
            label.clone()
        } else if self.toggled {
            if value > 0.0 { "An" } else { "Aus" }.to_owned()
        } else if self.info.stepped {
            format!("{value:.0}{}", self.unit)
        } else {
            format!("{value:.2}{}", self.unit)
        };
        ParamInfo {
            value: f64::from(value),
            text,
            ..self.info.clone()
        }
    }
}

struct Lv2 {
    core: Core,
    bundle: PathBuf,
    /// Erst gesucht, wenn jemand nach ihnen fragt.
    presets: Option<Presets>,
    world: World,
    plugin: livi::Plugin,
    features: Arc<Features>,
    instance: Arc<Mutex<livi::Instance>>,
    shared: Arc<Shared>,
    knobs: Vec<Knob>,
    /// Regler, die der Host führt: Bypass und Offline.
    fixed: Vec<(PortIndex, f32)>,
    layout: Layout,
    sample_rate: f64,
    audio: Option<AudioThread<Lv2Processor>>,
    mailbox: Option<Arc<Mailbox>>,
    ui: Option<OpenUi>,
    /// Läuft ab dem ersten Fenster aus GTK.
    gtk: Option<GtkThread>,
    /// Ein geschlossenes Fenster, dessen Oberfläche noch in einem Dialog steckt. Verschwände es,
    /// zerstörte GTK sie unter den Füßen des Plugins.
    parked: Option<HostWindow>,
}

/// Die Anschlüsse ohne Regler, je Art nach Index sortiert.
#[derive(Clone, Default)]
struct Layout {
    ports: Ports,
    /// Audio Eingänge: welcher Anschluss des Hosts, welcher Kanal darin.
    inputs: Vec<(usize, usize)>,
    atom_inputs: Vec<AtomPort>,
    atom_outputs: Vec<AtomPort>,
    cv_inputs: usize,
    cv_outputs: usize,
    latency: Option<usize>,
}

#[derive(Clone, Copy)]
struct AtomPort {
    index: u32,
    bytes: usize,
    midi: bool,
    time: bool,
}

/// Lädt das Bündel, legt die Instanz an und aktiviert sie.
///
/// # Safety
///
/// Wie [`run`]: fremder Code, nur im eigenen Host Prozess.
pub(super) unsafe fn start(args: &HostArgs, max_frames: u32) -> Result<Box<dyn Instance>, Reply> {
    let world = open_bundle(&args.plugin).map_err(Reply::Error)?;
    let plugin = world
        .plugin_by_uri(&args.id)
        .ok_or_else(|| Reply::Error(format!("Plugin {} nicht im Bündel", args.id)))?;
    if !has_sound_ports(&world, &plugin) {
        return Err(Reply::Unsupported("Grenzen der Regler".into()));
    }
    let layout = read_layout(&world, &plugin)?;
    let features = FeaturesBuilder {
        min_block_length: 1,
        max_block_length: max_frames as usize,
    };
    let features = features
        .try_build(&world)
        .map_err(|e| Reply::Error(format!("{e:?}")))?;
    // SAFETY: Vertrag von `start`: das Plugin darf nur diesen Prozess treffen. Die Rate ist nach
    // `parse_args` endlich und positiv.
    let mut instance = unsafe { plugin.instantiate(features.clone(), args.sample_rate) }
        .map_err(|e| Reply::Error(format!("Instanz nicht anlegbar: {e:?}")))?;
    let fixed: Vec<(PortIndex, f32)> = [("freeWheeling", args.offline), ("enabled", true)]
        .into_iter()
        .filter_map(|(name, on)| {
            let port = designated(&plugin, &world, name)?;
            Some((PortIndex(port), f32::from(u8::from(on))))
        })
        .collect();
    for &(port, value) in &fixed {
        instance.set_control_input(port, value);
    }
    let mut controls: Vec<Control> = plugin
        .ports()
        .filter_map(|p| {
            let value = match p.port_type {
                PortType::ControlInput => instance.control_input(p.index),
                PortType::ControlOutput => instance.control_output(p.index),
                _ => return None,
            }?;
            Some(Control {
                index: u32::try_from(p.index.0).ok()?,
                value: AtomicU32::new(value.to_bits()),
            })
        })
        .collect();
    controls.sort_by_key(|c| c.index);
    let symbols = plugin.ports().map(|p| (p.symbol, p.index.0 as u32));
    let shared = Arc::new(Shared {
        controls,
        symbols: symbols.collect(),
        latency: AtomicU32::new(0),
        to_plugin: Pipe::new(),
        to_ui: Pipe::new(),
    });
    let knobs = read_knobs(&world, &plugin);
    let signals = Signals::new().map_err(Reply::Error)?;
    let mut core = Core::new(signals, Rc::default());
    core.param_ids = knobs.iter().map(|k| k.info.id).collect();
    let mut loaded = Lv2 {
        core,
        bundle: args.plugin.clone(),
        presets: None,
        world,
        plugin,
        features,
        instance: Arc::new(Mutex::new(instance)),
        shared,
        knobs,
        fixed,
        layout,
        sample_rate: args.sample_rate,
        audio: None,
        mailbox: None,
        ui: None,
        gtk: None,
        parked: None,
    };
    loaded.warm_up(max_frames as usize);
    Ok(Box::new(loaded))
}

/// Der Anschluss mit einer Bestimmung aus dem Kern von LV2.
fn designated(plugin: &livi::Plugin, world: &World, name: &str) -> Option<usize> {
    let uri = |s: &str| world.raw().new_uri(&format!("{CORE}{s}"));
    let port = plugin
        .raw()
        .port_by_designation(Some(&uri("InputPort")), &uri(name))?;
    Some(port.index())
}

/// Ob ein Audio Eingang für den Sidechain ist. Das sagt eine Eigenschaft, seine Gruppe (LSP) oder
/// nur der Name (Calf).
fn is_side(world: &World, plugin: &livi::lilv::plugin::Plugin, index: usize) -> bool {
    if has_property(world, plugin, index, "isSideChain") {
        return true;
    }
    let Some(port) = plugin.port_by_index(index) else {
        return false;
    };
    let uri = |name: &str| world.raw().new_uri(&format!("{PORT_GROUPS}{name}"));
    let group = port.get(&uri("group"));
    let of_other =
        group.is_some_and(|g| world.raw().ask(Some(&g), Some(&uri("sideChainOf")), None));
    let name = port.name().and_then(|n| n.as_str().map(str::to_lowercase));
    let named = |n: String| {
        ["sidechain", "side-chain", "side chain"]
            .iter()
            .any(|s| n.contains(s))
    };
    of_other || name.is_some_and(named)
}

const PORT_GROUPS: &str = "http://lv2plug.in/ns/ext/port-groups#";
const CORE: &str = "http://lv2plug.in/ns/lv2core#";

fn read_layout(world: &World, plugin: &livi::Plugin) -> Result<Layout, Reply> {
    let of = |kind: PortType| {
        let mut list: Vec<usize> = plugin.ports_with_type(kind).map(|p| p.index.0).collect();
        list.sort_unstable();
        list
    };
    let raw = plugin.raw();
    let midi = midi_inputs(world, plugin);
    let size = world
        .raw()
        .new_uri("http://lv2plug.in/ns/ext/resize-port#minimumSize");
    let atom = |index: usize| {
        let wanted = raw
            .port_by_index(index)
            .and_then(|p| p.get(&size)?.as_int())
            .and_then(|n| usize::try_from(n).ok());
        AtomPort {
            index: index as u32,
            bytes: wanted.unwrap_or(0).clamp(SEQUENCE, MAX_SEQUENCE),
            midi: midi.contains(&index),
            time: supports(world, raw, index, TIME_POSITION),
        }
    };
    // Sidechain Eingänge bekommen einen eigenen Anschluss.
    let mut inputs = Vec::new();
    let mut channels = [0usize; 2];
    let audio = of(PortType::AudioInput);
    let mut side: Vec<bool> = audio.iter().map(|&i| is_side(world, raw, i)).collect();
    // Ein Haupt Eingang muss bleiben, etwa bei einem Plugin, das nur den Sidechain bearbeitet.
    if side.iter().all(|s| *s) {
        side.fill(false);
    }
    for (index, side) in audio.into_iter().zip(side) {
        let port = usize::from(side);
        inputs.push((port, channels[port]));
        channels[port] += 1;
    }
    let outputs = of(PortType::AudioOutput).len();
    if outputs == 0 {
        return Err(Reply::Unsupported("kein Audio Ausgang".into()));
    }
    if outputs > MAX_PORT_CHANNELS as usize || inputs.len() > MAX_PORT_CHANNELS as usize {
        return Err(Reply::Unsupported("zu viele Kanäle".into()));
    }
    let port = |channels, main| Port { channels, main };
    Ok(Layout {
        ports: Ports {
            inputs: vec![port(channels[0], true), port(channels[1], false)],
            // LV2 kennt keine Anschlüsse aus mehreren Kanälen: je zwei Ausgänge sind einer.
            outputs: (0..outputs)
                .step_by(2)
                .map(|i| port((outputs - i).min(2), i == 0))
                .collect(),
        },
        inputs,
        atom_inputs: of(PortType::AtomSequenceInput)
            .into_iter()
            .map(atom)
            .collect(),
        atom_outputs: of(PortType::AtomSequenceOutput)
            .into_iter()
            .map(atom)
            .collect(),
        cv_inputs: of(PortType::CVInput).len(),
        cv_outputs: of(PortType::CVOutput).len(),
        latency: raw
            .has_latency()
            .then(|| raw.latency_port_index())
            .flatten(),
    })
}

/// Die Regler des Plugins. Was der Host selbst führt (Bypass, Offline) oder was keinen
/// brauchbaren Bereich hat, bleibt verborgen.
fn read_knobs(world: &World, plugin: &livi::Plugin) -> Vec<Knob> {
    let raw = plugin.raw();
    let own: Vec<usize> = ["enabled", "freeWheeling"]
        .iter()
        .filter_map(|name| designated(plugin, world, name))
        .collect();
    let unit_uri = world
        .raw()
        .new_uri("http://lv2plug.in/ns/extensions/units#unit");
    let port_props = "http://lv2plug.in/ns/ext/port-props#";
    let mut out = Vec::new();
    for port in plugin.ports_with_type(PortType::ControlInput) {
        let index = port.index.0;
        let Some(node) = raw.port_by_index(index) else {
            continue;
        };
        let has = |name: &str| has_property(world, raw, index, name);
        let extra =
            |name: &str| node.has_property(&world.raw().new_uri(&format!("{port_props}{name}")));
        let toggled = has("toggled");
        let points: Vec<(f32, String)> = node
            .scale_points()
            .iter()
            .filter_map(|p| {
                let value = p.value();
                // Turtle unterscheidet `0` und `0.0`.
                let value = value.as_float().or(value.as_int().map(|i| i as f32))?;
                Some((value, p.label().as_str()?.to_owned()))
            })
            .collect();
        let min = port.min_value.unwrap_or(0.0);
        let max = port.max_value.unwrap_or(1.0);
        if !(min.is_finite() && max.is_finite() && min <= max && port.default_value.is_finite()) {
            continue;
        }
        let unit = node.get(&unit_uri);
        let unit = unit.as_ref().and_then(|n| n.as_uri()).unwrap_or_default();
        out.push(Knob {
            info: ParamInfo {
                id: index as u32,
                name: port.name,
                min: f64::from(min),
                max: f64::from(max),
                default: f64::from(port.default_value),
                value: 0.0,
                stepped: toggled || has("integer") || has("enumeration"),
                hidden: own.contains(&index) || extra("notOnGUI"),
                automatable: !own.contains(&index) && !extra("expensive") && !extra("trigger"),
                text: String::new(),
            },
            points,
            toggled,
            unit: unit_text(unit.rsplit('#').next().unwrap_or_default()),
        });
    }
    out.truncate(MAX_PARAMS);
    out
}

/// Das Zeichen einer Einheit aus der Erweiterung `units`.
fn unit_text(name: &str) -> &'static str {
    match name {
        "db" => " dB",
        "hz" => " Hz",
        "khz" => " kHz",
        "ms" => " ms",
        "s" => " s",
        "pc" => " %",
        "bpm" => " BPM",
        "degree" => "°",
        "cent" => " ct",
        "semitone12TET" => " HT",
        _ => "",
    }
}

fn lock(instance: &Mutex<livi::Instance>) -> MutexGuard<'_, livi::Instance> {
    instance.lock().unwrap_or_else(|e| e.into_inner())
}

impl Lv2 {
    /// Ein stiller Block vor dem ersten echten: erst danach nennt ein LV2 Plugin seine Latenz.
    fn warm_up(&mut self, frames: usize) {
        let mut processor = self.processor(frames);
        let zero = |ports: &[Port]| buffers(ports, frames);
        let mut inputs = zero(&self.layout.ports.inputs);
        let mut outputs = zero(&self.layout.ports.outputs);
        processor.process(&mut inputs, &mut outputs, frames, &Position::default());
    }

    fn processor(&self, max_frames: usize) -> Lv2Processor {
        let sequence = |p: &AtomPort| LV2AtomSequence::new(&self.features, p.bytes);
        let cv = |count: usize| vec![vec![0.0f32; max_frames]; count];
        Lv2Processor {
            instance: self.instance.clone(),
            shared: self.shared.clone(),
            layout: self.layout.clone(),
            atoms_in: self.layout.atom_inputs.iter().map(sequence).collect(),
            atoms_out: self.layout.atom_outputs.iter().map(sequence).collect(),
            cv_in: cv(self.layout.cv_inputs),
            cv_out: cv(self.layout.cv_outputs),
            values: Vec::with_capacity(PARAM_RING + EVENTS_PER_BLOCK),
            held: [false; 128],
            urids: Urids::new(&self.features),
            clock: Clock::new(self.sample_rate),
        }
    }

    /// Nach dem Laden eines Zustands stehen die Regler woanders.
    fn settle(&self, instance: &mut livi::Instance) {
        // Im Zustand steht auch, ob er beim Export entstand.
        for &(port, value) in &self.fixed {
            instance.set_control_input(port, value);
        }
        for port in instance.iter_control_inputs() {
            if let Some(control) = self.shared.control(port.port_index.0 as u32) {
                control.set(port.value);
            }
        }
    }
}

impl Instance for Lv2 {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn caps(&mut self) -> Caps {
        Caps {
            gui: HostWindow::available() && Ui::find(&self.world, &self.plugin).is_some(),
            notes: self.layout.atom_inputs.iter().any(|p| p.midi),
            state: true,
            sidechain: self.layout.ports.side().is_some(),
            outputs: self.layout.ports.extra().count() as u8,
        }
    }

    fn latency(&mut self) -> u32 {
        let latency = self.shared.latency.load(Ordering::Relaxed);
        latency.min(crate::control::MAX_LATENCY)
    }

    fn params(&mut self) -> Vec<ParamInfo> {
        let value = |k: &Knob| self.shared.control(k.info.id).map_or(0.0, Control::get);
        self.knobs.iter().map(|k| k.at(value(k))).collect()
    }

    fn save_state(&mut self) -> Result<Vec<u8>, String> {
        let state = lock(&self.instance).state();
        let text = state
            .and_then(|s| s.to_string(STATE_URI))
            .map_err(|e| format!("Zustand nicht lesbar: {e:?}"))?;
        if text.len() > MAX_STATE {
            return Err("Zustand zu groß".into());
        }
        Ok(text.into_bytes())
    }

    fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        let text = std::str::from_utf8(data).map_err(|_| "Zustand ist kein Text")?;
        let failed = |e| format!("Zustand nicht ladbar: {e:?}");
        let state = self
            .world
            .state_from_string(&self.features, text)
            .map_err(failed)?;
        let mut instance = lock(&self.instance);
        instance.restore_state(&state).map_err(failed)?;
        self.settle(&mut instance);
        Ok(())
    }

    fn presets(&mut self) -> Vec<String> {
        let found = || Presets::find(&self.plugin.uri(), &self.bundle, &default_search_paths());
        self.presets.get_or_insert_with(found).names()
    }

    fn load_preset(&mut self, index: usize) -> Result<(), String> {
        let presets = self.presets.as_ref().ok_or("Presets sind nicht gelesen")?;
        let state = presets.read(index, &self.features)?;
        // Erst jetzt wartet der Audio Thread.
        let mut instance = lock(&self.instance);
        let values = restore(&state, &self.features, instance.raw().instance());
        for (symbol, value) in values {
            let port = self.shared.symbols.iter().find(|(s, _)| *s == symbol);
            if let Some(&(_, port)) = port {
                // Andere Anschlüsse als Regler lehnt `livi` ab.
                instance.set_control_input(PortIndex(port as usize), value);
            }
        }
        self.settle(&mut instance);
        Ok(())
    }

    fn start_audio(&mut self, link: &Link) -> Result<(), String> {
        self.mailbox = Some(link.mailbox.clone());
        let processor = self.processor(link.shm.layout().max_frames as usize);
        let ranges = ranges(&self.params());
        let ports = self.layout.ports.clone();
        self.audio = Some(spawn_audio(link, &self.core, ports, ranges, processor)?);
        Ok(())
    }

    fn stop_audio(&mut self, link: &Link) {
        if let Some(audio) = self.audio.take() {
            audio.stop(&link.shm);
        }
    }

    // LV2 Plugins verlangen vom Host nichts außer im Fenster.
    fn serve(&mut self, _link: &Link) {}

    fn serve_watches(&mut self, _ready: &[(RawFd, FdFlags)]) {
        if self.core.watches.due(Instant::now()).is_empty() {
            return;
        }
        if let Some(OpenUi::X11(ui)) = &mut self.ui
            && !ui.idle()
        {
            self.close_gui();
        }
    }

    fn open_gui(&mut self, title: &str) -> Result<(), String> {
        if self.ui.is_some() {
            if let Some(window) = &mut self.core.window {
                window.show().map_err(|e| e.to_string())?;
            }
            return Ok(());
        }
        let found = Ui::find(&self.world, &self.plugin).ok_or("Plugin hat kein Fenster")?;
        let mailbox = self.mailbox.clone().ok_or("Plugin läuft nicht")?;
        let size = (DEFAULT_GUI.width, DEFAULT_GUI.height);
        let mut window = HostWindow::create(title, size, true)
            .map_err(|e| format!("Fenster nicht anlegbar: {e}"))?;
        window.show().map_err(|e| e.to_string())?;
        let link = UiLink {
            shared: self.shared.clone(),
            signals: self.core.signals.clone(),
            features: self.features.clone(),
            mailbox,
            sample_rate: self.sample_rate as f32,
            extension_data: lock(&self.instance)
                .raw()
                .instance()
                .descriptor()
                .and_then(|d| d.extension_data),
        };
        // Was das Plugin ohne Fenster meldete, ist alt.
        self.shared.to_ui.clear();
        let handle = lock(&self.instance).raw().instance().handle();
        // SAFETY: Eigener Host Prozess (Vertrag von `run`). Das Fenster lebt, bis die Oberfläche
        // zerstört ist: `close_gui` und der Fehlerweg hier heben es so lange in `parked` auf. Die
        // Instanz lebt bis zum Ende des Prozesses.
        unsafe {
            if found.needs_gtk() {
                let gtk = match &mut self.gtk {
                    Some(gtk) => gtk,
                    None => self
                        .gtk
                        .insert(GtkThread::start(self.core.signals.clone())?),
                };
                if !gtk.closed() {
                    return Err("Im Plugin ist noch ein Dialog offen".into());
                }
                self.parked = None;
                self.core.signals.gui_closed.store(false, Ordering::Release);
                let opened = gtk.open(found, link, window.id(), handle);
                let embedded = opened.and_then(|opened| {
                    window.embed(opened.window).map_err(|e| e.to_string())?;
                    Ok(opened)
                });
                match embedded {
                    Ok(opened) => self.ui = Some(OpenUi::Gtk(opened)),
                    Err(e) => {
                        gtk.close();
                        self.park(window);
                        return Err(e);
                    }
                }
            } else {
                let ui = Ui::open(found, link, window.id(), handle)?;
                self.ui = Some(OpenUi::X11(ui));
                self.core.watches.add_timer(UI_PERIOD);
            }
        }
        self.core.window = Some(window);
        Ok(())
    }

    fn close_gui(&mut self) {
        if let Some(ui) = self.ui.take() {
            if let (OpenUi::Gtk(_), Some(gtk)) = (ui, &mut self.gtk) {
                gtk.close();
            }
            self.core.signals.changed.store(true, Ordering::Release);
        }
        self.core.watches.clear_timers();
        if let Some(window) = self.core.window.take() {
            self.park(window);
        }
    }

    fn gui_open(&self) -> bool {
        self.ui.is_some()
    }

    fn resizable(&self) -> bool {
        match &self.ui {
            Some(OpenUi::X11(ui)) => ui.resizable(),
            Some(OpenUi::Gtk(opened)) => opened.resizable,
            None => false,
        }
    }

    fn resized(&mut self, size: GuiSize) {
        match (&mut self.ui, &self.gtk) {
            (Some(OpenUi::X11(ui)), _) => ui.resized(size),
            (Some(OpenUi::Gtk(_)), Some(gtk)) => gtk.resize(size),
            _ => {}
        }
    }
}

impl Lv2 {
    /// Gibt das Fenster frei oder versteckt es, solange seine Oberfläche noch lebt.
    fn park(&mut self, mut window: HostWindow) {
        if self.gtk.as_ref().is_some_and(GtkThread::is_closing) {
            let _ = window.hide();
            self.parked = Some(window);
        }
    }
}

/// Eine offene Oberfläche, die aus GTK lebt in ihrem eigenen Thread.
enum OpenUi {
    X11(Ui),
    Gtk(Opened),
}

/// Kennungen der Ereignisse, vorab geholt: das Nachschlagen nimmt eine Sperre.
struct Urids {
    midi: u32,
    object: u32,
    float: u32,
    double: u32,
    long: u32,
    position: u32,
    frame: u32,
    speed: u32,
    bar: u32,
    bar_beat: u32,
    beat: u32,
    beat_unit: u32,
    beats_per_bar: u32,
    bpm: u32,
    int: u32,
    state_changed: u32,
}

impl Urids {
    fn new(features: &Features) -> Self {
        Self {
            midi: features.midi_urid(),
            object: features.urid(c"http://lv2plug.in/ns/ext/atom#Object"),
            float: features.urid(c"http://lv2plug.in/ns/ext/atom#Float"),
            double: features.urid(c"http://lv2plug.in/ns/ext/atom#Double"),
            long: features.urid(c"http://lv2plug.in/ns/ext/atom#Long"),
            int: features.urid(c"http://lv2plug.in/ns/ext/atom#Int"),
            position: features.urid(c"http://lv2plug.in/ns/ext/time#Position"),
            frame: features.urid(c"http://lv2plug.in/ns/ext/time#frame"),
            speed: features.urid(c"http://lv2plug.in/ns/ext/time#speed"),
            bar: features.urid(c"http://lv2plug.in/ns/ext/time#bar"),
            bar_beat: features.urid(c"http://lv2plug.in/ns/ext/time#barBeat"),
            beat: features.urid(c"http://lv2plug.in/ns/ext/time#beat"),
            beat_unit: features.urid(c"http://lv2plug.in/ns/ext/time#beatUnit"),
            beats_per_bar: features.urid(c"http://lv2plug.in/ns/ext/time#beatsPerBar"),
            bpm: features.urid(c"http://lv2plug.in/ns/ext/time#beatsPerMinute"),
            state_changed: features.urid(c"http://lv2plug.in/ns/ext/state#StateChanged"),
        }
    }
}

/// Größe eines `time:Position` Objekts: Kopf und acht Einträge zu 24 Bytes.
const POSITION_BYTES: usize = 8 + 8 * 24;

/// Merkt sich, was das Plugin über die Wiedergabe weiß. Es rechnet selbst weiter, der Host meldet
/// nur Sprünge und Wechsel.
struct Clock {
    sample_rate: f64,
    told: Option<Position>,
}

impl Clock {
    fn new(sample_rate: f64) -> Self {
        Self {
            sample_rate,
            told: None,
        }
    }

    /// Ob `at` neu für das Plugin ist. Merkt sich zugleich, wo es nach `frames` stehen wird.
    fn news(&mut self, at: &Position, frames: usize) -> bool {
        let known = self.told.is_some_and(|told| {
            told.playing == at.playing
                && told.tempo == at.tempo
                && (told.seconds - at.seconds).abs() * self.sample_rate < 1.5
        });
        let step = if at.playing {
            frames as f64 / self.sample_rate
        } else {
            0.0
        };
        self.told = Some(Position {
            seconds: at.seconds + step,
            ..*at
        });
        !known
    }
}

/// Baut ein `time:Position` Objekt, immer im Viervierteltakt.
fn position_atom(urids: &Urids, at: &Position, sample_rate: f64) -> [u8; POSITION_BYTES] {
    let mut out = [0u8; POSITION_BYTES];
    let mut end = 0;
    let mut put = |bytes: &[u8]| {
        if let Some(dst) = out.get_mut(end..end + bytes.len()) {
            dst.copy_from_slice(bytes);
        }
        end += bytes.len();
    };
    put(&0u32.to_ne_bytes());
    put(&urids.position.to_ne_bytes());
    let bar = (at.beats / 4.0).floor();
    let float = |v: f64| {
        let mut b = [0u8; 8];
        b[..4].copy_from_slice(&(v as f32).to_ne_bytes());
        b
    };
    let int = |v: i32| {
        let mut b = [0u8; 8];
        b[..4].copy_from_slice(&v.to_ne_bytes());
        b
    };
    let frame = (at.seconds * sample_rate).round() as i64;
    let entries = [
        (urids.frame, 8, urids.long, frame.to_ne_bytes()),
        (
            urids.speed,
            4,
            urids.float,
            float(f64::from(u8::from(at.playing))),
        ),
        (urids.bar, 8, urids.long, (bar as i64).to_ne_bytes()),
        (urids.bar_beat, 4, urids.float, float(at.beats - bar * 4.0)),
        (urids.beat_unit, 4, urids.int, int(4)),
        (urids.beats_per_bar, 4, urids.float, float(4.0)),
        (urids.bpm, 4, urids.float, float(at.tempo)),
    ];
    for (key, size, kind, value) in entries {
        for word in [key, 0, size, kind] {
            put(&word.to_ne_bytes());
        }
        put(&value);
    }
    // Ältere Plugins lesen den Schlag nur aus `time:beat`, als Gleitkomma in doppelter Breite.
    for word in [urids.beat, 0, 8, urids.double] {
        put(&word.to_ne_bytes());
    }
    put(&at.beats.to_ne_bytes());
    out
}

/// Das Plugin im Audio Thread.
struct Lv2Processor {
    instance: Arc<Mutex<livi::Instance>>,
    shared: Arc<Shared>,
    layout: Layout,
    atoms_in: Vec<LV2AtomSequence>,
    atoms_out: Vec<LV2AtomSequence>,
    cv_in: Vec<Vec<f32>>,
    cv_out: Vec<Vec<f32>>,
    /// Gesetzte Regler, bis der nächste Block sie übergibt.
    values: Vec<(u32, f32)>,
    held: [bool; 128],
    urids: Urids,
    clock: Clock,
}

impl Lv2Processor {
    fn midi<const N: usize>(&mut self, time: u32, data: [u8; N]) {
        for (seq, port) in self.atoms_in.iter_mut().zip(&self.layout.atom_inputs) {
            if port.midi {
                // Eine volle Folge verwirft das Ereignis, sie fasst Tausende.
                let _ = seq.push_midi_event::<N>(i64::from(time), self.urids.midi, &data);
            }
        }
    }

    /// Übergibt gesetzte Regler an die Instanz.
    fn apply(&mut self) {
        if self.values.is_empty() {
            return;
        }
        let mut instance = lock(&self.instance);
        for (id, value) in self.values.drain(..) {
            if let Some(set) = instance.set_control_input(PortIndex(id as usize), value)
                && let Some(control) = self.shared.control(id)
            {
                control.set(set);
            }
        }
    }
}

/// Reicht `buffers` durch und weiß, wie viele noch kommen. livi verlangt das.
struct Counted<I> {
    buffers: I,
    left: usize,
}

impl<I: Iterator> Iterator for Counted<I> {
    type Item = I::Item;

    fn next(&mut self) -> Option<I::Item> {
        self.left = self.left.saturating_sub(1);
        self.buffers.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.left, Some(self.left))
    }
}

impl<I: Iterator> ExactSizeIterator for Counted<I> {}

impl Processor for Lv2Processor {
    fn begin(&mut self) -> bool {
        true
    }

    fn end(&mut self) {}

    /// Position und Ereignisse des Fensters gelten ab dem Anfang des Blocks, also vor den Noten:
    /// die Zeiten einer Folge dürfen nicht fallen.
    fn prepare(&mut self, frames: usize, at: &Position) {
        if self.clock.news(at, frames) {
            let atom = position_atom(&self.urids, at, self.clock.sample_rate);
            let event = LV2AtomEventBuilder::new_full(0, self.urids.object, atom);
            for (seq, port) in self.atoms_in.iter_mut().zip(&self.layout.atom_inputs) {
                if port.time {
                    let _ = seq.push_event(&event);
                }
            }
        }
        let (atoms_in, ports) = (&mut self.atoms_in, &self.layout.atom_inputs);
        self.shared.to_plugin.take(|index, kind, bytes| {
            let event = LV2AtomEventBuilder::<MAX_UI_EVENT>::new(0, kind, bytes);
            let at = ports.iter().position(|p| p.index == index);
            if let (Ok(event), Some(seq)) = (event, at.and_then(|i| atoms_in.get_mut(i))) {
                let _ = seq.push_event(&event);
            }
        });
    }

    fn param(&mut self, id: u32, value: f64) {
        // Der Platz reicht für alles, was zwischen zwei Blöcken kommen kann.
        if value.is_finite() && self.values.len() < self.values.capacity() {
            self.values.push((id, value as f32));
        }
    }

    fn note(&mut self, note: PackedNote, time: u32) {
        let key = note.key & 0x7f;
        if let Some(held) = self.held.get_mut(usize::from(key)) {
            *held = note.on;
        }
        // Anschlag 0 hieße in MIDI Loslassen.
        let velocity = ((note.velocity * 127.0).round() as u8).clamp(1, 127);
        let data = if note.on {
            [0x90, key, velocity]
        } else {
            [0x80, key, 0]
        };
        self.midi(time, data);
    }

    fn control(&mut self, control: PackedControl, time: u32) {
        match control.midi() {
            ([status, value, _], 2) => self.midi(time, [status, value]),
            (data, _) => self.midi(time, data),
        }
    }

    fn panic(&mut self) {
        // Nicht jedes Plugin kennt die Controller, einzelne Noten versteht jedes.
        for key in 0..128u8 {
            if std::mem::take(&mut self.held[usize::from(key)]) {
                self.midi(0, [0x80, key, 0]);
            }
        }
        for controller in [123, 120] {
            self.midi(0, [0xb0, controller, 0]);
        }
    }

    fn process(
        &mut self,
        inputs: &mut PortBuffers,
        outputs: &mut PortBuffers,
        frames: usize,
        _at: &Position,
    ) -> Outcome {
        self.apply();
        let input = self.layout.inputs.iter().map(|&(port, channel)| {
            let buffer = inputs.get(port).and_then(|p| p.get(channel));
            buffer.and_then(|b| b.get(..frames)).unwrap_or(&[])
        });
        let left = outputs.iter().map(Vec::len).sum();
        let buffers = outputs.iter_mut().flatten().map(|b| &mut b[..frames]);
        let output = Counted { buffers, left };
        let connections = EmptyPortConnections::new()
            .with_audio_inputs(input)
            .with_audio_outputs(output)
            .with_atom_sequence_inputs(self.atoms_in.iter())
            .with_atom_sequence_outputs(self.atoms_out.iter_mut())
            .with_cv_inputs(self.cv_in.iter().map(|b| &b[..frames]))
            .with_cv_outputs(self.cv_out.iter_mut().map(|b| &mut b[..frames]));
        let mut instance = lock(&self.instance);
        // SAFETY: Eigener Host Prozess (Vertrag von `run`), das Plugin gilt als regelkonform. Die
        // Puffer stehen je Art in der Reihenfolge der Anschlüsse und fassen `frames`, die Folgen
        // entstanden mit den Kennungen dieser Instanz, und die Sperre hält alle anderen fern.
        let ok = unsafe { instance.run(frames, connections) }.is_ok();
        for port in instance.iter_control_outputs() {
            let index = port.port_index.0;
            if let Some(control) = self.shared.control(index as u32) {
                control.set(port.value);
            }
            if self.layout.latency == Some(index) {
                let latency = port.value.max(0.0).round() as u32;
                self.shared.latency.store(latency, Ordering::Relaxed);
            }
        }
        drop(instance);
        let mut changed = false;
        for (seq, port) in self.atoms_out.iter().zip(&self.layout.atom_outputs) {
            if !ok {
                break;
            }
            for event in seq.iter() {
                let kind = event.event.body.type_;
                changed |= kind == self.urids.object
                    && event.data.get(4..8) == Some(&self.urids.state_changed.to_ne_bytes());
                self.shared.to_ui.put(port.index, kind, event.data);
            }
        }
        for seq in &mut self.atoms_in {
            seq.clear();
        }
        Outcome { ok, changed }
    }

    fn flush(&mut self, _asked: bool) -> bool {
        self.apply();
        false
    }
}
