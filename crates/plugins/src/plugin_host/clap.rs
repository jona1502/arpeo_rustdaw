//! CLAP im Host Prozess, über clack.

use std::ffi::CString;
use std::rc::Rc;
use std::sync::atomic::Ordering;

use clack_extensions::audio_ports::{AudioPortFlags, AudioPortInfoBuffer, PluginAudioPorts};
use clack_extensions::gui::{GuiApiType, GuiConfiguration, PluginGui, Window};
use clack_extensions::latency::PluginLatency;
use clack_extensions::note_ports::{NoteDialect, NotePortInfoBuffer, PluginNotePorts};
use clack_extensions::params::{ParamInfoBuffer, ParamInfoFlags, PluginParams};
use clack_extensions::posix_fd::PluginPosixFd;
use clack_extensions::preset_discovery::PluginPresetLoad;
use clack_extensions::render::{PluginRender, RenderMode};
use clack_extensions::state::PluginState;
use clack_extensions::timer::PluginTimer;
use clack_host::events::event_types::{
    MidiEvent, NoteChokeEvent, NoteOffEvent, NoteOnEvent, ParamValueEvent, TransportEvent,
    TransportFlags,
};
use clack_host::events::{EventFlags, EventHeader, Match};
use clack_host::prelude::*;
use clack_host::utils::{BeatTime, SecondsTime};

use super::*;
use crate::clap_presets::{Preset, find};
use crate::host_callbacks::{Host, HostAudio, HostMain, HostShared};

/// Wie das Plugin Noten versteht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Notes {
    Clap,
    Midi,
}

/// Das offene Fenster des Plugins.
struct Gui {
    ext: PluginGui,
    resizable: bool,
}

/// Eine geladene, aktivierte Instanz.
struct Loaded {
    core: Core,
    instance: PluginInstance<Host>,
    config: PluginAudioConfiguration,
    processor: Option<StoppedPluginAudioProcessor<Host>>,
    audio: Option<AudioThread<ClapProcessor>>,
    ports: Ports,
    notes: Option<Notes>,
    /// Ob das Plugin MIDI Nachrichten nimmt, auch neben eigenen Noten.
    midi: bool,
    params_ext: Option<PluginParams>,
    latency_ext: Option<PluginLatency>,
    state_ext: Option<PluginState>,
    gui_ext: Option<PluginGui>,
    timer_ext: Option<PluginTimer>,
    fd_ext: Option<PluginPosixFd>,
    gui: Option<Gui>,
    /// Die geladene Datei, ihre ID des Plugins und die Presets, erst gesucht, wenn jemand fragt.
    entry: PluginEntry,
    id: String,
    presets: Vec<Preset>,
}

impl Instance for Loaded {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn caps(&mut self) -> Caps {
        let handle = self.instance.plugin_handle();
        let gui = self
            .gui_ext
            .is_some_and(|ext| gui_configs().any(|c| ext.is_api_supported(&handle, c)));
        Caps {
            gui,
            notes: self.notes.is_some(),
            state: self.state_ext.is_some(),
            sidechain: self.ports.side().is_some(),
            outputs: self.ports.extra().count() as u8,
        }
    }

    fn latency(&mut self) -> u32 {
        // `clap.latency` darf nur im aktiven Zustand gefragt werden.
        if !self.instance.is_active() {
            return 0;
        }
        let Some(ext) = self.latency_ext else {
            return 0;
        };
        ext.get(&self.instance.plugin_handle())
            .min(crate::control::MAX_LATENCY)
    }

    fn params(&mut self) -> Vec<ParamInfo> {
        let Some(ext) = self.params_ext else {
            return Vec::new();
        };
        let handle = self.instance.plugin_handle();
        let count = ext.count(&handle).min(MAX_PARAMS as u32);
        let mut out = Vec::new();
        let mut buffer = ParamInfoBuffer::new();
        let mut text = [0u8; 256];
        for index in 0..count {
            let Some(info) = ext.get_info(&handle, index, &mut buffer) else {
                continue;
            };
            let finite = [info.min_value, info.max_value, info.default_value]
                .iter()
                .all(|v| v.is_finite());
            if !finite || info.min_value > info.max_value {
                continue;
            }
            let value = ext
                .get_value(&handle, info.id)
                .filter(|v| v.is_finite())
                .unwrap_or(info.default_value);
            let shown = ext
                .value_to_text(&handle, info.id, value, &mut text)
                .map(|t| String::from_utf8_lossy(t).into_owned())
                .unwrap_or_default();
            out.push(ParamInfo {
                id: info.id.get(),
                name: String::from_utf8_lossy(info.name).into_owned(),
                min: info.min_value,
                max: info.max_value,
                default: info.default_value,
                value,
                stepped: info.flags.contains(ParamInfoFlags::IS_STEPPED),
                hidden: info
                    .flags
                    .intersects(ParamInfoFlags::IS_HIDDEN | ParamInfoFlags::IS_READONLY),
                automatable: info.flags.contains(ParamInfoFlags::IS_AUTOMATABLE),
                text: shown,
            });
        }
        out
    }

    fn save_state(&mut self) -> Result<Vec<u8>, String> {
        let ext = self.state_ext.ok_or("Plugin sichert keinen Zustand")?;
        let mut out = Capped(Vec::new());
        ext.save(&self.instance.plugin_handle(), &mut out)
            .map_err(|e| e.to_string())?;
        Ok(out.0)
    }

    fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        let ext = self.state_ext.ok_or("Plugin lädt keinen Zustand")?;
        ext.load(&self.instance.plugin_handle(), &mut &data[..])
            .map_err(|e| e.to_string())
    }

    fn presets(&mut self) -> Vec<String> {
        let handle = self.instance.plugin_handle();
        let loads = handle.get_extension::<PluginPresetLoad>().is_some();
        self.presets = match host_info().ok().filter(|_| loads) {
            Some(host) => find(&self.entry, &self.id, &host),
            None => Vec::new(),
        };
        self.presets.iter().map(|p| p.name.clone()).collect()
    }

    fn load_preset(&mut self, index: usize) -> Result<(), String> {
        let preset = self.presets.get(index).ok_or("Preset gibt es nicht")?;
        let handle = self.instance.plugin_handle();
        let ext = handle.get_extension::<PluginPresetLoad>();
        ext.ok_or("Plugin lädt keine Presets")?
            .load_from_location(&handle, preset.location(), preset.key())
            .map_err(|_| "Plugin lehnt das Preset ab".to_owned())
    }

    fn start_audio(&mut self, link: &Link) -> Result<(), String> {
        let stopped = self.processor.take().ok_or("Plugin ist nicht aktiv")?;
        let processor = ClapProcessor::new(
            stopped,
            &self.ports,
            (self.notes, self.midi),
            self.params_ext,
        );
        let ranges = ranges(&self.params());
        let audio = spawn_audio(link, &self.core, self.ports.clone(), ranges, processor)?;
        self.audio = Some(audio);
        Ok(())
    }

    fn stop_audio(&mut self, link: &Link) {
        let stopped = self.audio.take().and_then(|a| a.stop(&link.shm));
        if let Some(stopped) = stopped.and_then(ClapProcessor::into_stopped) {
            self.instance.deactivate(stopped);
        }
    }

    fn serve(&mut self, link: &Link) {
        if self.core.signals.callback.swap(false, Ordering::AcqRel) {
            self.instance.call_on_main_thread_callback();
        }
        if self.core.signals.restart.swap(false, Ordering::AcqRel) {
            self.stop_audio(link);
            let restarted = self
                .instance
                .activate(|_, _| HostAudio, self.config)
                .map_err(|e| e.to_string())
                .and_then(|p| {
                    self.processor = Some(p);
                    self.start_audio(link)
                });
            exit_unless_restarted(restarted);
        }
    }

    fn resizable(&self) -> bool {
        self.gui.as_ref().is_some_and(|g| g.resizable)
    }

    fn resized(&mut self, wanted: GuiSize) {
        if let Some(gui) = &self.gui {
            let handle = self.instance.plugin_handle();
            let size = gui.ext.adjust_size(&handle, wanted).unwrap_or(wanted);
            let _ = gui.ext.set_size(&handle, size);
        }
    }

    fn gui_open(&self) -> bool {
        self.gui.is_some()
    }

    /// Zeitgeber und Deskriptoren des Plugins.
    fn serve_watches(&mut self, ready: &[(RawFd, FdFlags)]) {
        if let Some(ext) = self.fd_ext {
            for &(fd, flags) in ready {
                if self.core.watches.has_fd(fd) {
                    ext.on_fd(&self.instance.plugin_handle(), fd, flags);
                }
            }
        }
        if let Some(ext) = self.timer_ext {
            for id in self.core.watches.due(Instant::now()) {
                if self.core.watches.has_timer(id) {
                    ext.on_timer(&self.instance.plugin_handle(), id);
                }
            }
        }
    }

    /// Öffnet die Oberfläche: eingebettet in ein eigenes X11 Fenster, sonst als freies Fenster
    /// des Plugins. Ist sie schon offen, kommt das Fenster nach vorn.
    fn open_gui(&mut self, title: &str) -> Result<(), String> {
        let ext = self.gui_ext.ok_or("Plugin hat kein Fenster")?;
        if self.gui.is_some() {
            if let Some(window) = &mut self.core.window {
                window.show().map_err(|e| e.to_string())?;
            } else {
                let _ = ext.show(&self.instance.plugin_handle());
            }
            return Ok(());
        }
        let handle = self.instance.plugin_handle();
        let config = gui_configs()
            .find(|c| ext.is_api_supported(&handle, *c))
            .ok_or("Plugin Fenster brauchen X11 oder XWayland")?;
        ext.create(&handle, config).map_err(|e| e.to_string())?;
        let opened = if config.is_floating {
            if let Ok(title) = CString::new(title) {
                ext.suggest_title(&handle, &title);
            }
            // Manche Plugins melden hier einen Fehler, obwohl ihr Fenster offen ist.
            let _ = ext.show(&handle);
            Ok((None, false))
        } else {
            embed(&ext, &handle, title).map(|(w, resizable)| (Some(w), resizable))
        };
        match opened {
            Ok((window, resizable)) => {
                self.core.window = window;
                self.gui = Some(Gui { ext, resizable });
                Ok(())
            }
            Err(e) => {
                ext.destroy(&handle);
                Err(e)
            }
        }
    }

    /// Schließt die Oberfläche. Das Plugin gibt sie frei, bevor das Fenster verschwindet.
    fn close_gui(&mut self) {
        if let Some(gui) = self.gui.take() {
            let handle = self.instance.plugin_handle();
            let _ = gui.ext.hide(&handle);
            gui.ext.destroy(&handle);
            // Wer das Fenster schließt, hat meist etwas verstellt. Nicht jedes Plugin meldet es.
            self.core.signals.changed.store(true, Ordering::Release);
        }
        self.core.window = None;
    }
}

/// Fenster Arten in der Reihenfolge, in der sie versucht werden.
fn gui_configs() -> impl Iterator<Item = GuiConfiguration<'static>> {
    let x11 = HostWindow::available();
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    [
        (x11, GuiApiType::X11, false),
        (x11, GuiApiType::X11, true),
        (wayland, GuiApiType::WAYLAND, true),
    ]
    .into_iter()
    .filter(|(available, ..)| *available)
    .map(|(_, api_type, is_floating)| GuiConfiguration {
        api_type,
        is_floating,
    })
}

/// Legt ein Fenster in der Größe des Plugins an und bettet die Oberfläche ein.
fn embed(
    ext: &PluginGui,
    handle: &PluginMainThreadHandle,
    title: &str,
) -> Result<(HostWindow, bool), String> {
    let size = ext.get_size(handle).unwrap_or(DEFAULT_GUI);
    let resizable = ext.can_resize(handle);
    let mut window = HostWindow::create(title, (size.width, size.height), resizable)
        .map_err(|e| format!("Fenster nicht anlegbar: {e}"))?;
    window.show().map_err(|e| e.to_string())?;
    let parent = Window::from_x11_handle(window.id().into());
    // SAFETY: Das Fenster lebt, bis `close_gui` die Oberfläche zerstört hat, erst danach schließt
    // der Drop von `HostWindow` die Verbindung. Im Fehlerfall zerstört `open_gui` die Oberfläche
    // gleich, das Plugin bekommt die Kennung dann nicht mehr zu sehen.
    unsafe { ext.set_parent(handle, parent) }.map_err(|e| e.to_string())?;
    let _ = ext.show(handle);
    Ok((window, resizable))
}

/// Lädt die Datei, legt die Instanz an, prüft die Anschlüsse und aktiviert sie.
///
/// # Safety
///
/// Wie [`run`]: fremder Code, nur im eigenen Host Prozess.
pub(super) unsafe fn start(args: &HostArgs, max_frames: u32) -> Result<Box<dyn Instance>, Reply> {
    let error = |text: String| Reply::Error(text);
    // SAFETY: Vertrag von `start`. Der Eintrag wird nie freigegeben (der Prozess endet mit
    // `exit`), er lebt also länger als die Instanz.
    let entry = unsafe { PluginEntry::load(&args.plugin) }.map_err(|e| {
        error(format!(
            "{} ist kein ladbares CLAP: {e}",
            args.plugin.display()
        ))
    })?;
    let id = CString::new(args.id.as_str()).map_err(|_| error("ID mit NUL".into()))?;
    let factory = entry
        .get_plugin_factory()
        .ok_or_else(|| error("keine Plugin Fabrik".into()))?;
    let known = factory
        .plugin_descriptors()
        .any(|d| d.id() == Some(id.as_c_str()));
    if !known {
        return Err(error(format!("Plugin {} nicht in der Datei", args.id)));
    }
    let host_info = host_info().map_err(error)?;
    let signals = Signals::new().map_err(error)?;
    let watches: Rc<Watches> = Rc::default();
    let main = HostMain {
        signals: signals.clone(),
        watches: watches.clone(),
    };
    let shared = HostShared(signals.clone());
    let mut instance =
        PluginInstance::<Host>::new(|_| shared, |_| main, &entry, id.as_c_str(), &host_info)
            .map_err(|e| error(format!("Instanz nicht anlegbar: {e}")))?;
    std::mem::forget(entry.clone());

    let handle = instance.plugin_handle();
    let ports = read_ports(&handle)?;
    let (notes, midi) = read_notes(&handle);
    if args.offline
        && let Some(render) = handle.get_extension::<PluginRender>()
    {
        let _ = render.set(&handle, RenderMode::Offline);
    }
    let params_ext = handle.get_extension();
    let latency_ext = handle.get_extension();
    let state_ext = handle.get_extension();
    let gui_ext = handle.get_extension();
    let timer_ext = handle.get_extension();
    let fd_ext = handle.get_extension();
    let config = PluginAudioConfiguration {
        sample_rate: args.sample_rate,
        min_frames_count: 1,
        max_frames_count: max_frames,
    };
    let processor = instance
        .activate(|_, _| HostAudio, config)
        .map_err(|e| error(format!("Aktivieren fehlgeschlagen: {e}")))?;
    let mut loaded = Loaded {
        core: Core::new(signals, watches),
        instance,
        config,
        processor: Some(processor),
        audio: None,
        ports,
        notes,
        midi,
        params_ext,
        latency_ext,
        state_ext,
        gui_ext,
        timer_ext,
        fd_ext,
        gui: None,
        entry,
        id: args.id.clone(),
        presets: Vec::new(),
    };
    loaded.core.param_ids = loaded.params().iter().map(|p| p.id).collect();
    Ok(Box::new(loaded))
}

fn host_info() -> Result<HostInfo, String> {
    let url = "https://github.com/jona1502/rustdaw";
    HostInfo::new("Arpeo", "Arpeo", url, "0.1.0").map_err(|e| e.to_string())
}

/// Liest die Audio Anschlüsse. Ohne einen Ausgang ist das Plugin hier nicht zu gebrauchen.
fn read_ports(handle: &PluginMainThreadHandle) -> Result<Ports, Reply> {
    let unsupported = |text: String| Reply::Unsupported(text);
    let ext = handle
        .get_extension::<PluginAudioPorts>()
        .ok_or_else(|| unsupported("keine Audio Anschlüsse".into()))?;
    let mut buffer = AudioPortInfoBuffer::new();
    let mut read = |is_input: bool| -> Result<Vec<Port>, Reply> {
        let count = ext.count(handle, is_input);
        if count > MAX_PORTS {
            return Err(unsupported(format!("{count} Audio Anschlüsse")));
        }
        let mut ports = Vec::new();
        for index in 0..count {
            let info = ext
                .get(handle, index, is_input, &mut buffer)
                .ok_or_else(|| unsupported("Audio Anschluss nicht lesbar".into()))?;
            if info.channel_count > MAX_PORT_CHANNELS {
                return Err(unsupported(format!("{} Kanäle", info.channel_count)));
            }
            ports.push(Port {
                channels: info.channel_count as usize,
                main: info.flags.contains(AudioPortFlags::IS_MAIN),
            });
        }
        // Genau ein Haupt Anschluss: der erste so markierte, sonst der erste.
        let main = ports.iter().position(|p| p.main).unwrap_or(0);
        for (i, port) in ports.iter_mut().enumerate() {
            port.main = i == main;
        }
        Ok(ports)
    };
    let ports = Ports {
        inputs: read(true)?,
        outputs: read(false)?,
    };
    if !ports.outputs.iter().any(|p| p.main && p.channels > 0) {
        return Err(unsupported("kein Audio Ausgang".into()));
    }
    Ok(ports)
}

/// Ob und wie das Plugin Noten annimmt, und ob es daneben MIDI Nachrichten versteht.
fn read_notes(handle: &PluginMainThreadHandle) -> (Option<Notes>, bool) {
    let mut buffer = NotePortInfoBuffer::new();
    let info = handle
        .get_extension::<PluginNotePorts>()
        .filter(|ext| ext.count(handle, true) > 0)
        .and_then(|ext| ext.get(handle, 0, true, &mut buffer));
    let Some(info) = info else {
        return (None, false);
    };
    let midi = info.supported_dialects.supports(NoteDialect::Midi);
    let notes = if info.supported_dialects.supports(NoteDialect::Clap) {
        Some(Notes::Clap)
    } else {
        midi.then_some(Notes::Midi)
    };
    (notes, midi)
}

/// Legt eine Note als Ereignis in der Sprache des Plugins ab.
fn push_note(events: &mut EventBuffer, notes: Notes, note: PackedNote, time: u32) {
    let pckn = Pckn::new(0u16, 0u16, u16::from(note.key), Match::All);
    let velocity = f64::from(note.velocity);
    match (notes, note.on) {
        (Notes::Clap, true) => events.push(&NoteOnEvent::new(time, pckn, velocity)),
        (Notes::Clap, false) => events.push(&NoteOffEvent::new(time, pckn, 0.0)),
        (Notes::Midi, on) => {
            // Anschlag 0 hieße in MIDI Loslassen.
            let value = ((velocity * 127.0).round() as u8).clamp(1, 127);
            let data = if on {
                [0x90, note.key, value]
            } else {
                [0x80, note.key, 0]
            };
            events.push(&MidiEvent::new(time, 0, data));
        }
    }
}

/// Lässt alle Noten los.
fn push_panic(events: &mut EventBuffer, notes: Notes) {
    match notes {
        Notes::Clap => events.push(&NoteChokeEvent::new(0, Pckn::match_all())),
        Notes::Midi => {
            // Alle Noten aus, alle Klänge aus.
            for controller in [123, 120] {
                events.push(&MidiEvent::new(0, 0, [0xb0, controller, 0]));
            }
        }
    }
}

/// Der Transport in der Sprache von CLAP.
fn transport(at: &Position) -> TransportEvent {
    let tempo = at.tempo;
    let mut flags = TransportFlags::HAS_SECONDS_TIMELINE;
    flags.set(
        TransportFlags::HAS_TEMPO | TransportFlags::HAS_BEATS_TIMELINE,
        tempo > 0.0,
    );
    flags.set(TransportFlags::IS_PLAYING, at.playing);
    let beats = at.beats;
    let bar = (beats / 4.0).floor();
    TransportEvent {
        header: EventHeader::new_core(0, EventFlags::empty()),
        flags: flags | TransportFlags::HAS_TIME_SIGNATURE,
        song_pos_beats: BeatTime::from_float(beats),
        song_pos_seconds: SecondsTime::from_float(at.seconds),
        tempo,
        tempo_inc: 0.0,
        loop_start_beats: BeatTime::from_int(0),
        loop_end_beats: BeatTime::from_int(0),
        loop_start_seconds: SecondsTime::from_int(0),
        loop_end_seconds: SecondsTime::from_int(0),
        bar_start: BeatTime::from_float(bar * 4.0),
        bar_number: bar as i32,
        time_signature_numerator: 4,
        time_signature_denominator: 4,
    }
}

/// Was clack im Audio Thread braucht.
struct ClapProcessor {
    stopped: Option<StoppedPluginAudioProcessor<Host>>,
    started: Option<StartedPluginAudioProcessor<Host>>,
    notes: Option<Notes>,
    /// Ob das Plugin MIDI Nachrichten nimmt, auch neben eigenen Noten.
    midi: bool,
    params_ext: Option<PluginParams>,
    in_ports: AudioPorts,
    out_ports: AudioPorts,
    events: EventBuffer,
    reported: EventBuffer,
    steady: u64,
}

impl ClapProcessor {
    fn new(
        stopped: StoppedPluginAudioProcessor<Host>,
        ports: &Ports,
        (notes, midi): (Option<Notes>, bool),
        params_ext: Option<PluginParams>,
    ) -> Self {
        let room = |ports: &[Port]| {
            let channels = ports.iter().map(|p| p.channels).sum();
            AudioPorts::with_capacity(channels, ports.len())
        };
        Self {
            stopped: Some(stopped),
            started: None,
            notes,
            midi,
            params_ext,
            in_ports: room(&ports.inputs),
            out_ports: room(&ports.outputs),
            events: EventBuffer::with_capacity(NOTE_RING + PARAM_RING + EVENTS_PER_BLOCK),
            reported: EventBuffer::with_capacity(1024),
            steady: 0,
        }
    }

    fn into_stopped(self) -> Option<StoppedPluginAudioProcessor<Host>> {
        self.stopped
    }

    /// Meldet das Plugin geänderte Parameter (jemand dreht in seinem Fenster), hat sich der
    /// Zustand geändert.
    fn reported_change(&self) -> bool {
        self.reported
            .iter()
            .any(|e| e.as_event::<ParamValueEvent>().is_some())
    }
}

impl Processor for ClapProcessor {
    fn begin(&mut self) -> bool {
        self.started = self.stopped.take().and_then(|p| p.start_processing().ok());
        self.started.is_some()
    }

    fn end(&mut self) {
        self.stopped = self.started.take().map(|p| p.stop_processing());
    }

    fn param(&mut self, id: u32, value: f64) {
        self.events.push(&ParamValueEvent::new(
            0,
            ClapId::new(id),
            Pckn::match_all(),
            value,
        ));
    }

    fn note(&mut self, note: PackedNote, time: u32) {
        if let Some(notes) = self.notes {
            push_note(&mut self.events, notes, note, time);
        }
    }

    fn control(&mut self, control: PackedControl, time: u32) {
        if self.midi {
            self.events.push(&MidiEvent::new(time, 0, control.midi().0));
        }
    }

    fn panic(&mut self) {
        if let Some(notes) = self.notes {
            push_panic(&mut self.events, notes);
        }
    }

    fn process(
        &mut self,
        inputs: &mut PortBuffers,
        outputs: &mut PortBuffers,
        frames: usize,
        at: &Position,
    ) -> Outcome {
        let input_audio = self
            .in_ports
            .with_input_buffers(inputs.iter_mut().map(|port| {
                AudioPortBuffer {
                    latency: 0,
                    channels: AudioPortBufferType::f32_input_only(
                        port.iter_mut()
                            .map(|b| InputChannel::variable(&mut b[..frames])),
                    ),
                }
            }));
        let mut output_audio = self
            .out_ports
            .with_output_buffers(outputs.iter_mut().map(|port| AudioPortBuffer {
                latency: 0,
                channels: AudioPortBufferType::f32_output_only(
                    port.iter_mut().map(|b| &mut b[..frames]),
                ),
            }));
        self.reported.clear();
        let ok = self.started.as_mut().is_some_and(|p| {
            p.process(
                &input_audio,
                &mut output_audio,
                &self.events.as_input(),
                &mut self.reported.as_output(),
                Some(self.steady),
                Some(&transport(at)),
            )
            .is_ok()
        });
        self.events.clear();
        self.steady = self.steady.wrapping_add(frames as u64);
        Outcome {
            ok,
            changed: self.reported_change(),
        }
    }

    fn flush(&mut self, asked: bool) -> bool {
        let (Some(ext), Some(started)) = (self.params_ext, self.started.as_mut()) else {
            return false;
        };
        if self.events.is_empty() && !asked {
            return false;
        }
        self.reported.clear();
        ext.flush_active(
            &mut started.plugin_handle(),
            &self.events.as_input(),
            &mut self.reported.as_output(),
        );
        self.events.clear();
        self.reported_change()
    }
}
