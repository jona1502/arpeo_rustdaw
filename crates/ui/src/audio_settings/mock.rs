//! Feste Beispielgeräte für die Mock Engine, ohne Audio System.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::Duration;

use super::devices::{
    AudioDevices, AudioEvent, AudioSelection, DeviceCaps, DeviceList, StreamTiming,
};
use crate::chrome::AudioInfo;

/// Geräte für die Oberfläche ohne Audio System. Die Liste ist fest, Anwenden gelingt immer,
/// außer beim Gerät [`MockDevices::FAILING`], damit sich der Fehlerfall von Hand prüfen lässt.
#[derive(Debug)]
pub struct MockDevices {
    state: RefCell<State>,
}

#[derive(Debug)]
struct State {
    current: AudioSelection,
    queue: VecDeque<AudioEvent>,
}

/// Ein Beispielgerät.
fn caps(name: &str, is_default: bool, rates: &[u32], buffer: Option<(u32, u32)>) -> DeviceCaps {
    DeviceCaps {
        name: name.to_owned(),
        is_default,
        channels: vec![2],
        sample_rates: rates.to_vec(),
        default_rate: rates
            .contains(&48_000)
            .then_some(48_000)
            .or(rates.first().copied()),
        buffer,
        ..DeviceCaps::default()
    }
}

/// Ein Beispielgerät mit Namen für Menschen, der Schlüssel ist der Name selbst.
fn named(name: &str, rates: &[u32], buffer: Option<(u32, u32)>) -> DeviceCaps {
    DeviceCaps {
        label: name.to_owned(),
        ..caps(name, false, rates, buffer)
    }
}

/// Der Systemstandard, der gerade auf `hardware` zeigt.
fn system_default(hardware: &str, rates: &[u32], buffer: Option<(u32, u32)>) -> DeviceCaps {
    DeviceCaps {
        label: format!("Systemstandard ({hardware})"),
        hardware: Some(hardware.to_owned()),
        ..caps(MockDevices::SYSTEM, true, rates, buffer)
    }
}

/// Ein technisches Gerät für "Erweitert".
fn alsa(name: &str, rates: &[u32], buffer: Option<(u32, u32)>) -> DeviceCaps {
    DeviceCaps {
        advanced: true,
        ..caps(name, false, rates, buffer)
    }
}

/// Die feste Liste der Beispielgeräte, aufgebaut wie die echte über PipeWire: Systemstandard,
/// Geräte mit Namen, dahinter ein ALSA Gerät für "Erweitert".
pub fn example_list() -> DeviceList {
    let speaker_rates = [44_100, 48_000, 96_000];
    DeviceList {
        host: "Mock".to_owned(),
        outputs: vec![
            system_default("Mock Lautsprecher", &speaker_rates, Some((32, 4096))),
            named("Mock Lautsprecher", &speaker_rates, Some((32, 4096))),
            named("Mock Kopfhörer", &[44_100, 48_000], Some((64, 1024))),
            // Kennt weder Puffer Bereich noch mehr als eine Rate und lässt sich nie öffnen.
            named(MockDevices::FAILING, &[48_000], None),
            alsa("hw:CARD=Mock,DEV=0", &[44_100, 48_000], Some((64, 4096))),
        ],
        inputs: vec![
            system_default("Mock Mikrofon", &[44_100, 48_000], None),
            named("Mock Mikrofon", &[44_100, 48_000], None),
            named("Mock Line In", &[48_000, 96_000], None),
            alsa("front:CARD=Mock,DEV=0", &[48_000], None),
        ],
        midi_inputs: Vec::new(),
        notice: None,
    }
}

impl MockDevices {
    /// Name des Beispielgeräts, dessen Anwenden immer scheitert.
    pub const FAILING: &'static str = "Mock HDMI";

    /// Schlüssel des Systemstandards, wie bei der echten app.
    pub const SYSTEM: &'static str = "default";

    /// Neue Beispielgeräte, die Ausgabe steht auf dem Standardgerät.
    pub fn new() -> Self {
        Self {
            state: RefCell::new(State {
                current: AudioSelection {
                    output: Some(Self::SYSTEM.to_owned()),
                    input: Some(Self::SYSTEM.to_owned()),
                    sample_rate: Some(48_000),
                    buffer: Some(128),
                    input_channels: None,
                    midi_input: None,
                },
                queue: VecDeque::new(),
            }),
        }
    }
}

impl Default for MockDevices {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioDevices for MockDevices {
    fn request_devices(&self) {
        self.state
            .borrow_mut()
            .queue
            .push_back(AudioEvent::Devices(Ok(example_list())));
    }

    fn apply(&self, selection: &AudioSelection) {
        let mut state = self.state.borrow_mut();
        if selection.output.as_deref() == Some(Self::FAILING) {
            state.queue.push_back(AudioEvent::Failed(format!(
                "\"{}\" ist nicht verfügbar (Mock)",
                Self::FAILING
            )));
            return;
        }
        state.current = selection.clone();
        let info = AudioInfo {
            host: "Mock".to_owned(),
            sample_rate: selection.sample_rate.unwrap_or(0),
            buffer: selection.buffer,
        };
        state.queue.push_back(AudioEvent::Applied {
            selection: selection.clone(),
            info,
        });
    }

    fn poll(&self, sink: &mut dyn FnMut(AudioEvent)) {
        // Erst herausnehmen, damit `sink` die Geräte wieder aufrufen darf.
        let events: Vec<AudioEvent> = self.state.borrow_mut().queue.drain(..).collect();
        for event in events {
            sink(event);
        }
    }

    fn current(&self) -> AudioSelection {
        self.state.borrow().current.clone()
    }

    fn dropouts(&self) -> Option<u32> {
        None
    }

    /// Eine vorgeführte Messung: der gewählte Puffer, beim Treiber Standard 1024, und als
    /// Latenz zwei Blöcke bei der gewählten Rate.
    fn timing(&self) -> Option<StreamTiming> {
        let current = &self.state.borrow().current;
        let block = current.buffer.unwrap_or(1024);
        let output_delay = current
            .sample_rate
            .filter(|&rate| rate > 0)
            .map(|rate| Duration::from_secs_f64(2.0 * f64::from(block) / f64::from(rate)));
        Some(StreamTiming {
            block: Some(block),
            output_delay,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drain(devices: &impl AudioDevices) -> Vec<AudioEvent> {
        let mut got = Vec::new();
        devices.poll(&mut |e| got.push(e));
        got
    }

    #[test]
    fn the_list_shows_friendly_names_a_system_default_and_an_alsa_device() {
        let list = example_list();
        let default = list.default_output().expect("Standard");
        assert!(
            default.label.starts_with("Systemstandard"),
            "{}",
            default.label
        );
        assert!(default.hardware.is_some());
        assert!(list.outputs.iter().any(|d| d.advanced));
        assert!(
            list.outputs
                .iter()
                .filter(|d| !d.advanced)
                .all(|d| !d.label.is_empty())
        );
        assert!(
            list.inputs
                .iter()
                .filter(|d| !d.advanced)
                .all(|d| !d.label.is_empty())
        );
    }

    #[test]
    fn the_list_has_defaults_and_differing_capabilities() {
        let devices = MockDevices::new();
        devices.request_devices();
        let Some(AudioEvent::Devices(Ok(list))) = drain(&devices).pop() else {
            panic!("keine Liste");
        };
        assert_eq!(list.host, "Mock");
        assert!(list.outputs.len() >= 3 && list.inputs.len() >= 2);
        assert_eq!(list.outputs.iter().filter(|d| d.is_default).count(), 1);
        assert_eq!(list.inputs.iter().filter(|d| d.is_default).count(), 1);
        // Nicht jedes Gerät kann jede Rate und jeden Puffer.
        assert!(list.outputs.iter().any(|d| d.sample_rates.len() == 1));
        assert!(list.outputs.iter().any(|d| d.buffer.is_none()));
        assert!(list.outputs.iter().any(|d| d.buffer.is_some()));
        assert!(list.output(MockDevices::FAILING).is_some());
    }

    #[test]
    fn the_current_selection_is_a_device_of_the_list() {
        let devices = MockDevices::new();
        devices.request_devices();
        let Some(AudioEvent::Devices(Ok(list))) = drain(&devices).pop() else {
            panic!("keine Liste");
        };
        let current = devices.current();
        let out = current.output.expect("Ausgabegerät");
        let caps = list.output(&out).expect("in der Liste");
        assert!(caps.is_default);
        assert!(
            caps.sample_rates
                .contains(&current.sample_rate.expect("Rate"))
        );
    }

    #[test]
    fn apply_reports_the_new_state_and_current_follows() {
        let devices = MockDevices::new();
        let wanted = AudioSelection {
            output: Some("Mock Kopfhörer".into()),
            input: Some("Mock Line In".into()),
            sample_rate: Some(44_100),
            buffer: Some(256),
            input_channels: None,
            midi_input: None,
        };
        devices.apply(&wanted);
        let events = drain(&devices);
        let [AudioEvent::Applied { selection, info }] = events.as_slice() else {
            panic!("{events:?}");
        };
        assert_eq!(*selection, wanted);
        assert_eq!(info.sample_rate, 44_100);
        assert_eq!(info.buffer, Some(256));
        assert_eq!(devices.current(), wanted);
    }

    #[test]
    fn the_failing_device_keeps_the_old_state() {
        let devices = MockDevices::new();
        let before = devices.current();
        devices.apply(&AudioSelection {
            output: Some(MockDevices::FAILING.into()),
            ..before.clone()
        });
        let events = drain(&devices);
        assert!(matches!(events.as_slice(), [AudioEvent::Failed(m)] if !m.is_empty()));
        assert_eq!(devices.current(), before);
    }

    #[test]
    fn the_mock_measures_its_buffer_and_twice_its_length_as_delay() {
        let devices = MockDevices::new();
        let t = devices.timing().expect("Messung");
        assert_eq!(t.block, Some(128));
        let delay = t.output_delay.expect("Latenz");
        // 2 * 128 / 48000 s
        assert_eq!(delay.as_micros(), 5_333);
        devices.apply(&AudioSelection {
            buffer: None,
            ..devices.current()
        });
        assert_eq!(devices.timing().and_then(|t| t.block), Some(1024));
        assert!(crate::audio_settings::NoDevices::new().timing().is_none());
    }

    #[test]
    fn no_devices_answers_with_an_error_instead_of_waiting() {
        let none = crate::audio_settings::devices::NoDevices::new();
        none.request_devices();
        let events = drain(&none);
        assert!(matches!(events.as_slice(), [AudioEvent::Devices(Err(_))]));
        none.apply(&AudioSelection::default());
        let events = drain(&none);
        assert!(matches!(events.as_slice(), [AudioEvent::Failed(_)]));
    }
}
