//! Test Plugins für den Host Prozess, gebaut als echte CLAP Bibliothek (`cdylib`).
//!
//! Die Tests in `tests/host_proc.rs` laden diese Datei über `rustdaw-plugin-host`, so laufen sie
//! ohne installierte Plugins. Zwei Plugins in einer Fabrik:
//!
//! * `org.rustdaw.test.gain`: Stereo Effekt, Ausgang = Gain mal Eingang. Parameter 1 `Gain`
//!   (0 bis 4, Standard 1) und 2 `Sleep` (0 bis 1000 ms, Standard 0), der jeden Block so lange
//!   schlafen lässt, für Tests mit verpasster Frist. Meldet eine Latenz von [`LATENCY`] Frames.
//! * `org.rustdaw.test.mono`: dasselbe mit Mono Ports, für die Meldung "nicht unterstützt".
//!
//! Kein Teil der DAW, nur ein Beispiel Ziel von Cargo, damit `cargo test` es mitbaut.

use std::ffi::CStr;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};

use clack_extensions::audio_ports::{
    AudioPortFlags, AudioPortInfo, AudioPortInfoWriter, AudioPortType, PluginAudioPorts,
    PluginAudioPortsImpl,
};
use clack_extensions::latency::{PluginLatency, PluginLatencyImpl};
use clack_extensions::params::{
    ParamDisplayWriter, ParamInfo, ParamInfoFlags, ParamInfoWriter, PluginAudioProcessorParams,
    PluginMainThreadParams, PluginParams,
};
use clack_plugin::entry::prelude::*;
use clack_plugin::events::event_types::ParamValueEvent;
use clack_plugin::prelude::*;
use clack_plugin::utils::Cookie;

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

pub struct TestEntry {
    factory: PluginFactoryWrapper<TestFactory>,
}

impl Entry for TestEntry {
    fn new(_bundle_path: Option<&CStr>) -> Result<Self, EntryLoadError> {
        Ok(Self {
            factory: PluginFactoryWrapper::new(TestFactory {
                gain: descriptor("org.rustdaw.test.gain", "Test Gain"),
                mono: descriptor("org.rustdaw.test.mono", "Test Mono"),
            }),
        })
    }

    fn declare_factories<'a>(&'a self, builder: &mut EntryFactories<'a>) {
        builder.register_factory(&self.factory);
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
}

impl PluginFactoryImpl for TestFactory {
    fn plugin_count(&self) -> u32 {
        2
    }

    fn plugin_descriptor(&self, index: u32) -> Option<&PluginDescriptor> {
        match index {
            0 => Some(&self.gain),
            1 => Some(&self.mono),
            _ => None,
        }
    }

    fn create_plugin<'a>(
        &'a self,
        host_info: HostInfo<'a>,
        plugin_id: &CStr,
    ) -> Option<PluginInstance<'a>> {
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
