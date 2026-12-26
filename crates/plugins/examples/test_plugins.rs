//! Test Plugins für den Host Prozess, gebaut als echte CLAP Bibliothek (`cdylib`).
//!
//! Die Tests in `tests/host_proc.rs` laden diese Datei über `rustdaw-plugin-host`, so laufen sie
//! ohne installierte Plugins. Drei Plugins in einer Fabrik:
//!
//! * `org.rustdaw.test.gain`: Stereo Effekt, Ausgang = Gain mal Eingang. Parameter 1 `Gain`
//!   (0 bis 4, Standard 1) und 2 `Sleep` (0 bis 1000 ms, Standard 0), der jeden Block so lange
//!   schlafen lässt, für Tests mit verpasster Frist. Meldet eine Latenz von [`LATENCY`] Frames.
//! * `org.rustdaw.test.mono`: dasselbe mit Mono Anschlüssen.
//! * `org.rustdaw.test.synth`: Instrument ohne Eingang, siehe [`Synth`]. Mit Noten, Zustand,
//!   Fenster, Zeitgeber und einer Latenz, die sich zur Laufzeit ändert.
//!
//! Der Gain hat Presets ([`Presets`]).
//!
//! Kein Teil der DAW, nur ein Beispiel Ziel von Cargo, damit `cargo test` es mitbaut.
#![cfg(target_os = "linux")]

use std::ffi::CStr;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};

use clack_extensions::audio_ports::{
    AudioPortFlags, AudioPortInfo, AudioPortInfoWriter, AudioPortType, PluginAudioPorts,
    PluginAudioPortsImpl,
};
use clack_extensions::gui::{
    GuiApiType, GuiConfiguration, GuiSize, HostGui, PluginGui, PluginGuiImpl, Window,
};
use clack_extensions::latency::{PluginLatency, PluginLatencyImpl};
use clack_extensions::note_ports::{
    NoteDialect, NoteDialects, NotePortInfo, NotePortInfoWriter, PluginNotePorts,
    PluginNotePortsImpl,
};
use clack_extensions::params::{
    ParamDisplayWriter, ParamInfo, ParamInfoFlags, ParamInfoWriter, PluginAudioProcessorParams,
    PluginMainThreadParams, PluginParams,
};
use clack_extensions::preset_discovery::factory::{
    PresetDiscoveryFactoryImpl, PresetDiscoveryFactoryWrapper,
};
use clack_extensions::preset_discovery::indexer::IndexerInfo;
use clack_extensions::preset_discovery::metadata_receiver::MetadataReceiver;
use clack_extensions::preset_discovery::preset_data::{FileType, Flags, Location, LocationInfo};
use clack_extensions::preset_discovery::provider::{
    ProviderDescriptor, ProviderImpl, ProviderInstance,
};
use clack_extensions::preset_discovery::{PluginPresetLoad, PluginPresetLoadImpl};
use clack_extensions::state::{HostState, PluginState, PluginStateImpl};
use clack_extensions::timer::{HostTimer, PluginTimer, PluginTimerImpl, TimerId};
use clack_plugin::entry::prelude::*;
use clack_plugin::events::event_types::{
    MidiEvent, NoteChokeEvent, NoteOffEvent, NoteOnEvent, ParamValueEvent, TransportFlags,
};
use clack_plugin::prelude::*;
use clack_plugin::stream::{InputStream, OutputStream};
use clack_plugin::utils::{Cookie, UniversalPluginId};

/// Gemeldete Latenz in Frames.
const LATENCY: u32 = 64;
const GAIN: u32 = 1;
const SLEEP: u32 = 2;

pub struct Gain;

/// Parameter Werte als Bits eines `f64`, damit Haupt Thread und Audio Thread sie teilen.
pub struct GainShared {
    mono: bool,
    gain: AtomicU64,
    sleep_ms: AtomicU64,
}

impl GainShared {
    fn new(mono: bool) -> Self {
        Self {
            mono,
            gain: AtomicU64::new(1.0f64.to_bits()),
            sleep_ms: AtomicU64::new(0.0f64.to_bits()),
        }
    }

    fn get(&self, id: u32) -> Option<f64> {
        let cell = match id {
            GAIN => &self.gain,
            SLEEP => &self.sleep_ms,
            _ => return None,
        };
        Some(f64::from_bits(cell.load(Ordering::Relaxed)))
    }

    fn set(&self, id: u32, value: f64) {
        let (cell, max) = match id {
            GAIN => (&self.gain, 4.0),
            SLEEP => (&self.sleep_ms, 1000.0),
            _ => return,
        };
        cell.store(value.clamp(0.0, max).to_bits(), Ordering::Relaxed);
    }

    fn apply(&self, events: &InputEvents) {
        for event in events {
            if let Some(change) = event.as_event::<ParamValueEvent>()
                && let Some(id) = change.param_id()
            {
                self.set(id.get(), change.value());
            }
        }
    }
}

impl PluginShared<'_> for GainShared {}

pub struct GainMainThread<'a> {
    shared: &'a GainShared,
}

impl<'a> PluginMainThread<'a, GainShared> for GainMainThread<'a> {}

pub struct GainProcessor<'a> {
    shared: &'a GainShared,
}

impl Plugin for Gain {
    type AudioProcessor<'a> = GainProcessor<'a>;
    type Shared<'a> = GainShared;
    type MainThread<'a> = GainMainThread<'a>;

    fn declare_extensions(builder: &mut PluginExtensions<Self>, _shared: Option<&GainShared>) {
        builder
            .register::<PluginAudioPorts>()
            .register::<PluginParams>()
            .register::<PluginPresetLoad>()
            .register::<PluginLatency>();
    }
}

impl<'a> PluginAudioProcessor<'a, GainShared, GainMainThread<'a>> for GainProcessor<'a> {
    fn activate(
        _host: HostAudioProcessorHandle<'a>,
        _main_thread: &GainMainThread<'a>,
        shared: &'a GainShared,
        _audio_config: PluginAudioConfiguration,
    ) -> Result<Self, PluginError> {
        Ok(Self { shared })
    }

    fn process(
        &mut self,
        _process: Process,
        mut audio: Audio,
        events: Events,
    ) -> Result<ProcessStatus, PluginError> {
        self.shared.apply(events.input);
        let sleep_ms = self.shared.get(SLEEP).unwrap_or(0.0);
        if sleep_ms > 0.0 {
            // Absichtlich gegen die Regeln für den Audio Thread: simuliert ein zu langsames Plugin.
            std::thread::sleep(std::time::Duration::from_secs_f64(sleep_ms / 1000.0));
        }
        let gain = self.shared.get(GAIN).unwrap_or(1.0) as f32;
        for mut port in &mut audio {
            let Some(channels) = port.channels()?.into_f32() else {
                continue;
            };
            for pair in channels {
                match pair {
                    ChannelPair::InputOnly(_) => {}
                    ChannelPair::OutputOnly(out) => out.fill(0.0),
                    ChannelPair::InputOutput(input, out) => {
                        for (o, i) in out.iter_mut().zip(input) {
                            *o = i * gain;
                        }
                    }
                    ChannelPair::InPlace(buf) => buf.iter_mut().for_each(|s| *s *= gain),
                }
            }
        }
        Ok(ProcessStatus::Continue)
    }
}

impl PluginAudioPortsImpl for GainMainThread<'_> {
    fn count(&self, _is_input: bool) -> u32 {
        1
    }

    fn get(&self, index: u32, _is_input: bool, writer: &mut AudioPortInfoWriter) {
        if index != 0 {
            return;
        }
        let (channel_count, port_type) = if self.shared.mono {
            (1, AudioPortType::MONO)
        } else {
            (2, AudioPortType::STEREO)
        };
        writer.set(&AudioPortInfo {
            id: ClapId::new(0),
            name: b"main",
            channel_count,
            flags: AudioPortFlags::IS_MAIN,
            port_type: Some(port_type),
            in_place_pair: None,
        });
    }
}

impl PluginMainThreadParams for GainMainThread<'_> {
    fn count(&self) -> u32 {
        2
    }

    fn get_info(&self, param_index: u32, info: &mut ParamInfoWriter) {
        let (id, name, max, default): (u32, &[u8], f64, f64) = match param_index {
            0 => (GAIN, b"Gain", 4.0, 1.0),
            1 => (SLEEP, b"Sleep", 1000.0, 0.0),
            _ => return,
        };
        info.set(&ParamInfo {
            id: ClapId::new(id),
            flags: ParamInfoFlags::IS_AUTOMATABLE,
            cookie: Cookie::empty(),
            name,
            module: b"",
            min_value: 0.0,
            max_value: max,
            default_value: default,
        });
    }

    fn get_value(&self, param_id: ClapId) -> Option<f64> {
        self.shared.get(param_id.get())
    }

    fn value_to_text(
        &self,
        _param_id: ClapId,
        value: f64,
        writer: &mut ParamDisplayWriter,
    ) -> std::fmt::Result {
        write!(writer, "{value}")
    }

    fn text_to_value(&self, _param_id: ClapId, text: &CStr) -> Option<f64> {
        text.to_str().ok()?.parse().ok()
    }

    fn flush(&self, input: &InputEvents, _output: &mut OutputEvents) {
        self.shared.apply(input);
    }
}

impl PluginAudioProcessorParams for GainProcessor<'_> {
    fn flush(&mut self, input: &InputEvents, _output: &mut OutputEvents) {
        self.shared.apply(input);
    }
}

impl PluginLatencyImpl for GainMainThread<'_> {
    fn get(&self) -> u32 {
        LATENCY
    }
}

/// Der Schlüssel ist der Gain, eine Datei enthält ihn als Text.
impl PluginPresetLoadImpl for GainMainThread<'_> {
    fn load_from_location(
        &self,
        location: Location,
        load_key: Option<&CStr>,
    ) -> Result<(), PluginError> {
        let text = match location {
            Location::Plugin => load_key.and_then(|k| k.to_str().ok()).map(str::to_owned),
            Location::File { path } => path
                .to_str()
                .ok()
                .and_then(|path| std::fs::read_to_string(path).ok()),
        };
        let gain = text.and_then(|t| t.trim().parse().ok());
        self.shared
            .set(GAIN, gain.ok_or(PluginError::Message("kein Preset"))?);
        Ok(())
    }
}

/// Nennt die Presets: zwei im Plugin selbst, davon eines für ein anderes Plugin, und Dateien mit
/// der Endung `test.gain` im Ordner `clap presets` neben dieser Bibliothek.
pub struct Presets;

impl ProviderImpl<'_> for Presets {
    fn get_metadata(
        &mut self,
        location: Location,
        receiver: &mut MetadataReceiver,
    ) -> Result<(), PluginError> {
        let gain = UniversalPluginId::clap(c"org.rustdaw.test.gain");
        if location == Location::Plugin {
            receiver
                .begin_preset(Some(c"Halb"), Some(c"0.5"))?
                .add_plugin_id(gain);
            receiver
                .begin_preset(Some(c"Fremd"), Some(c"0.1"))?
                .add_plugin_id(UniversalPluginId::clap(c"org.rustdaw.test.synth"));
        } else {
            // Ohne Namen gilt der Name der Datei.
            receiver.begin_preset(None, None)?.add_plugin_id(gain);
        }
        Ok(())
    }
}

pub struct PresetFactory {
    provider: ProviderDescriptor,
    dir: Option<std::ffi::CString>,
}

impl PresetDiscoveryFactoryImpl for PresetFactory {
    fn provider_count(&self) -> u32 {
        1
    }

    fn provider_descriptor(&self, index: u32) -> Option<&ProviderDescriptor> {
        (index == 0).then_some(&self.provider)
    }

    fn create_provider<'a>(
        &'a self,
        indexer: IndexerInfo<'a>,
        _provider_id: &CStr,
    ) -> Option<ProviderInstance<'a>> {
        let create = |mut indexer: clack_extensions::preset_discovery::indexer::Indexer<'a>| {
            indexer.declare_filetype(FileType {
                name: c"Gain",
                description: None,
                file_extension: Some(c"test.gain"),
            })?;
            let dir = self.dir.as_deref().map(|path| Location::File { path });
            for location in [Some(Location::Plugin), dir].into_iter().flatten() {
                indexer.declare_location(LocationInfo {
                    name: c"Test",
                    flags: Flags::IS_FACTORY_CONTENT,
                    location,
                })?;
            }
            Ok(Presets)
        };
        Some(ProviderInstance::new(indexer, &self.provider, create))
    }
}

/// Tonhöhen und Pegel des Synthesizers.
const LEVEL: u32 = 1;
const TICKS: u32 = 2;
const DELAY: u32 = 3;

/// Ein Instrument, dessen Ausgang man nachrechnen kann.
///
/// Links liegt ab dem Frame der Note die Summe der Anschläge aller klingenden Noten mal `Level`,
/// rechts die Songposition in Schlägen, solange der Transport läuft. Parameter: 1 `Level` (0 bis
/// 1), 2 `Ticks`, nur zum Lesen, so oft kam der Zeitgeber, den das Fenster anmeldet, und 3
/// `Delay`, dessen Wert nach einem Neustart als Latenz gilt. Der Zustand ist `Level` als 8 Bytes.
pub struct Synth;

pub struct SynthShared<'a> {
    host: HostSharedHandle<'a>,
    level: AtomicU64,
    ticks: AtomicU64,
    delay: AtomicU64,
    active_delay: AtomicU64,
}

impl<'a> PluginShared<'a> for SynthShared<'a> {}

impl SynthShared<'_> {
    fn cell(&self, id: u32) -> Option<&AtomicU64> {
        match id {
            LEVEL => Some(&self.level),
            TICKS => Some(&self.ticks),
            DELAY => Some(&self.delay),
            _ => None,
        }
    }

    fn apply(&self, event: &ParamValueEvent) {
        let Some(id) = event.param_id().map(ClapId::get) else {
            return;
        };
        if let Some(cell) = self.cell(id) {
            cell.store(event.value().to_bits(), Ordering::Relaxed);
        }
        if id == DELAY {
            self.host.request_restart();
        }
    }
}

pub struct SynthMain<'a> {
    host: HostMainThreadHandle<'a>,
    shared: &'a SynthShared<'a>,
    timer: std::cell::Cell<Option<TimerId>>,
}

impl<'a> PluginMainThread<'a, SynthShared<'a>> for SynthMain<'a> {}

pub struct SynthProcessor<'a> {
    shared: &'a SynthShared<'a>,
    held: [f32; 128],
    bend: f32,
    modulation: f32,
}

impl Plugin for Synth {
    type AudioProcessor<'a> = SynthProcessor<'a>;
    type Shared<'a> = SynthShared<'a>;
    type MainThread<'a> = SynthMain<'a>;

    fn declare_extensions(builder: &mut PluginExtensions<Self>, _shared: Option<&SynthShared>) {
        builder
            .register::<PluginAudioPorts>()
            .register::<PluginNotePorts>()
            .register::<PluginParams>()
            .register::<PluginState>()
            .register::<PluginGui>()
            .register::<PluginTimer>()
            .register::<PluginLatency>();
    }
}

impl<'a> PluginAudioProcessor<'a, SynthShared<'a>, SynthMain<'a>> for SynthProcessor<'a> {
    fn activate(
        _host: HostAudioProcessorHandle<'a>,
        _main_thread: &SynthMain<'a>,
        shared: &'a SynthShared<'a>,
        _audio_config: PluginAudioConfiguration,
    ) -> Result<Self, PluginError> {
        let delay = shared.delay.load(Ordering::Relaxed);
        shared.active_delay.store(delay, Ordering::Relaxed);
        Ok(Self {
            shared,
            held: [0.0; 128],
            bend: 1.0,
            modulation: 0.0,
        })
    }

    fn process(
        &mut self,
        process: Process,
        mut audio: Audio,
        events: Events,
    ) -> Result<ProcessStatus, PluginError> {
        let beats = process
            .transport
            .filter(|t| t.flags.contains(TransportFlags::IS_PLAYING))
            .map_or(0.0, |t| t.song_pos_beats.to_float());
        let mut port = audio
            .output_port(0)
            .ok_or(PluginError::Message("kein Ausgang"))?;
        let mut channels = port
            .channels()?
            .into_f32()
            .ok_or(PluginError::Message("kein f32"))?;
        for batch in events.input.batch() {
            for event in batch.events() {
                if let Some(on) = event.as_event::<NoteOnEvent>() {
                    self.set(on.pckn(), on.velocity() as f32);
                } else if let Some(off) = event.as_event::<NoteOffEvent>() {
                    self.set(off.pckn(), 0.0);
                } else if let Some(choke) = event.as_event::<NoteChokeEvent>() {
                    self.set(choke.pckn(), 0.0);
                } else if let Some(change) = event.as_event::<ParamValueEvent>() {
                    self.shared.apply(change);
                } else if let Some(midi) = event.as_event::<MidiEvent>() {
                    match midi.data() {
                        [0xe0, low, high] => {
                            self.bend = f32::from(u16::from(high) << 7 | u16::from(low)) / 8192.0;
                        }
                        [0xb0, 1, value] => self.modulation = f32::from(value) / 127.0,
                        _ => {}
                    }
                }
            }
            let level = f64::from_bits(self.shared.level.load(Ordering::Relaxed)) as f32;
            let sum: f32 = self.held.iter().sum();
            if let Some(left) = channels.channel_mut(0) {
                left[batch.sample_bounds()].fill(sum * level * self.bend + self.modulation);
            }
        }
        if let Some(right) = channels.channel_mut(1) {
            right.fill(beats as f32);
        }
        // Der zweite Ausgang steht fest.
        let mut extra = audio
            .output_port(1)
            .ok_or(PluginError::Message("kein zweiter Ausgang"))?;
        if let Some(mut channels) = extra.channels()?.into_f32() {
            for (channel, value) in [(0, 0.125), (1, -0.125)] {
                if let Some(buffer) = channels.channel_mut(channel) {
                    buffer.fill(value);
                }
            }
        }
        Ok(ProcessStatus::Continue)
    }
}

impl SynthProcessor<'_> {
    fn set(&mut self, pckn: Pckn, value: f32) {
        for (key, held) in self.held.iter_mut().enumerate() {
            if pckn.matches(&Pckn::new(0u16, 0u16, key as u16, 0u32)) {
                *held = value;
            }
        }
    }
}

impl PluginAudioPortsImpl for SynthMain<'_> {
    fn count(&self, is_input: bool) -> u32 {
        if is_input { 0 } else { 2 }
    }

    fn get(&self, index: u32, is_input: bool, writer: &mut AudioPortInfoWriter) {
        if is_input || index > 1 {
            return;
        }
        writer.set(&AudioPortInfo {
            id: ClapId::new(index),
            name: b"out",
            channel_count: 2,
            flags: if index == 0 {
                AudioPortFlags::IS_MAIN
            } else {
                AudioPortFlags::empty()
            },
            port_type: Some(AudioPortType::STEREO),
            in_place_pair: None,
        });
    }
}

impl PluginNotePortsImpl for SynthMain<'_> {
    fn count(&self, is_input: bool) -> u32 {
        u32::from(is_input)
    }

    fn get(&self, _index: u32, _is_input: bool, writer: &mut NotePortInfoWriter) {
        writer.set(&NotePortInfo {
            id: ClapId::new(0),
            name: b"notes",
            supported_dialects: NoteDialects::CLAP | NoteDialects::MIDI,
            preferred_dialect: Some(NoteDialect::Clap),
        });
    }
}

impl PluginMainThreadParams for SynthMain<'_> {
    fn count(&self) -> u32 {
        3
    }

    fn get_info(&self, param_index: u32, info: &mut ParamInfoWriter) {
        let (id, name, max_value, flags): (u32, &[u8], f64, _) = match param_index {
            0 => (LEVEL, b"Level", 1.0, ParamInfoFlags::IS_AUTOMATABLE),
            1 => (TICKS, b"Ticks", 1e9, ParamInfoFlags::IS_READONLY),
            2 => (DELAY, b"Delay", 1024.0, ParamInfoFlags::IS_STEPPED),
            _ => return,
        };
        info.set(&ParamInfo {
            id: ClapId::new(id),
            flags,
            cookie: Cookie::empty(),
            name,
            module: b"",
            min_value: 0.0,
            max_value,
            default_value: if id == LEVEL { 1.0 } else { 0.0 },
        });
    }

    fn get_value(&self, param_id: ClapId) -> Option<f64> {
        let cell = self.shared.cell(param_id.get())?;
        Some(f64::from_bits(cell.load(Ordering::Relaxed)))
    }

    fn value_to_text(
        &self,
        param_id: ClapId,
        value: f64,
        writer: &mut ParamDisplayWriter,
    ) -> std::fmt::Result {
        match param_id.get() {
            LEVEL => write!(writer, "{:.0} %", value * 100.0),
            _ => write!(writer, "{value}"),
        }
    }

    fn text_to_value(&self, _param_id: ClapId, text: &CStr) -> Option<f64> {
        text.to_str().ok()?.parse().ok()
    }

    fn flush(&self, input: &InputEvents, _output: &mut OutputEvents) {
        input
            .iter()
            .filter_map(|e| e.as_event::<ParamValueEvent>())
            .for_each(|e| self.shared.apply(e));
    }
}

impl PluginAudioProcessorParams for SynthProcessor<'_> {
    fn flush(&mut self, input: &InputEvents, _output: &mut OutputEvents) {
        input
            .iter()
            .filter_map(|e| e.as_event::<ParamValueEvent>())
            .for_each(|e| self.shared.apply(e));
    }
}

impl PluginStateImpl for SynthMain<'_> {
    fn save(&self, output: &mut OutputStream) -> Result<(), PluginError> {
        use std::io::Write as _;
        output.write_all(&self.shared.level.load(Ordering::Relaxed).to_le_bytes())?;
        Ok(())
    }

    fn load(&self, input: &mut InputStream) -> Result<(), PluginError> {
        use std::io::Read as _;
        let mut bytes = [0u8; 8];
        input.read_exact(&mut bytes)?;
        self.shared
            .level
            .store(u64::from_le_bytes(bytes), Ordering::Relaxed);
        Ok(())
    }
}

impl PluginLatencyImpl for SynthMain<'_> {
    fn get(&self) -> u32 {
        f64::from_bits(self.shared.active_delay.load(Ordering::Relaxed)) as u32
    }
}

impl PluginTimerImpl for SynthMain<'_> {
    fn on_timer(&self, _timer_id: TimerId) {
        let ticks = f64::from_bits(self.shared.ticks.load(Ordering::Relaxed)) + 1.0;
        self.shared.ticks.store(ticks.to_bits(), Ordering::Relaxed);
    }
}

impl PluginGuiImpl for SynthMain<'_> {
    fn is_api_supported(&self, configuration: GuiConfiguration) -> bool {
        configuration.api_type == GuiApiType::X11 && !configuration.is_floating
    }

    fn get_preferred_api(&self) -> Option<GuiConfiguration<'_>> {
        Some(GuiConfiguration {
            api_type: GuiApiType::X11,
            is_floating: false,
        })
    }

    fn create(&self, _configuration: GuiConfiguration) -> Result<(), PluginError> {
        if let Some(timers) = self.host.get_extension::<HostTimer>() {
            self.timer.set(Some(timers.register_timer(&self.host, 10)?));
        }
        if let Some(state) = self.host.get_extension::<HostState>() {
            state.mark_dirty(&self.host);
        }
        Ok(())
    }

    fn destroy(&self) {
        if let (Some(timers), Some(id)) =
            (self.host.get_extension::<HostTimer>(), self.timer.take())
        {
            let _ = timers.unregister_timer(&self.host, id);
        }
    }

    fn set_scale(&self, _scale: f64) -> Result<(), PluginError> {
        Ok(())
    }

    fn get_size(&self) -> Option<GuiSize> {
        Some(GuiSize {
            width: 320,
            height: 200,
        })
    }

    fn set_size(&self, _size: GuiSize) -> Result<(), PluginError> {
        Ok(())
    }

    fn set_parent(&self, window: Window) -> Result<(), PluginError> {
        window
            .as_x11_handle()
            .filter(|&id| id != 0)
            .ok_or(PluginError::Message("kein Fenster"))?;
        if let Some(gui) = self.shared.host.get_extension::<HostGui>() {
            gui.request_resize(&self.shared.host, 333, 222)?;
        }
        Ok(())
    }

    fn set_transient(&self, _window: Window) -> Result<(), PluginError> {
        Ok(())
    }

    fn show(&self) -> Result<(), PluginError> {
        Ok(())
    }

    fn hide(&self) -> Result<(), PluginError> {
        Ok(())
    }
}

pub struct TestEntry {
    factory: PluginFactoryWrapper<TestFactory>,
    presets: PresetDiscoveryFactoryWrapper<PresetFactory>,
}

impl Entry for TestEntry {
    fn new(bundle_path: Option<&CStr>) -> Result<Self, EntryLoadError> {
        let dir = bundle_path.and_then(|p| {
            let dir = std::path::Path::new(p.to_str().ok()?).with_file_name("clap presets");
            std::ffi::CString::new(dir.to_str()?).ok()
        });
        Ok(Self {
            presets: PresetDiscoveryFactoryWrapper::new(PresetFactory {
                provider: ProviderDescriptor::new("org.rustdaw.test.presets", "Test Presets"),
                dir,
            }),
            factory: PluginFactoryWrapper::new(TestFactory {
                gain: descriptor("org.rustdaw.test.gain", "Test Gain"),
                mono: descriptor("org.rustdaw.test.mono", "Test Mono"),
                synth: descriptor("org.rustdaw.test.synth", "Test Synth")
                    .with_features([clack_plugin::plugin::features::INSTRUMENT]),
            }),
        })
    }

    fn declare_factories<'a>(&'a self, builder: &mut EntryFactories<'a>) {
        builder
            .register_factory(&self.factory)
            .register_factory(&self.presets);
    }
}

fn descriptor(id: &str, name: &str) -> PluginDescriptor {
    use clack_plugin::plugin::features::AUDIO_EFFECT;
    PluginDescriptor::new(id, name)
        .with_vendor("rustdaw")
        .with_version("0.1.0")
        .with_features([AUDIO_EFFECT])
}

pub struct TestFactory {
    gain: PluginDescriptor,
    mono: PluginDescriptor,
    synth: PluginDescriptor,
}

impl PluginFactoryImpl for TestFactory {
    fn plugin_count(&self) -> u32 {
        3
    }

    fn plugin_descriptor(&self, index: u32) -> Option<&PluginDescriptor> {
        match index {
            0 => Some(&self.gain),
            1 => Some(&self.mono),
            2 => Some(&self.synth),
            _ => None,
        }
    }

    fn create_plugin<'a>(
        &'a self,
        host_info: HostInfo<'a>,
        plugin_id: &CStr,
    ) -> Option<PluginInstance<'a>> {
        if Some(plugin_id) == self.synth.id() {
            return Some(PluginInstance::new::<Synth>(
                host_info,
                &self.synth,
                |host| {
                    Ok(SynthShared {
                        host,
                        level: AtomicU64::new(1.0f64.to_bits()),
                        ticks: AtomicU64::new(0),
                        delay: AtomicU64::new(0),
                        active_delay: AtomicU64::new(0),
                    })
                },
                |host, shared| {
                    Ok(SynthMain {
                        host,
                        shared,
                        timer: std::cell::Cell::new(None),
                    })
                },
            ));
        }
        let (descriptor, mono) = if Some(plugin_id) == self.gain.id() {
            (&self.gain, false)
        } else if Some(plugin_id) == self.mono.id() {
            (&self.mono, true)
        } else {
            return None;
        };
        Some(PluginInstance::new::<Gain>(
            host_info,
            descriptor,
            move |_host| Ok(GainShared::new(mono)),
            |_host, shared| Ok(GainMainThread { shared }),
        ))
    }
}

clack_export_entry!(TestEntry);
