//! Feste Beispielgeräte für die Mock Engine, ohne Audio System.

use super::devices::{AudioDevices, AudioEvent, AudioSelection};

/// Geräte für die Oberfläche ohne Audio System. Die Liste ist fest, Anwenden gelingt immer,
/// außer beim Gerät [`MockDevices::FAILING`], damit sich der Fehlerfall von Hand prüfen lässt.
#[derive(Debug, Default)]
pub struct MockDevices;

impl MockDevices {
    /// Name des Beispielgeräts, dessen Anwenden immer scheitert.
    pub const FAILING: &'static str = "Mock HDMI";

    /// Neue Beispielgeräte, die Ausgabe steht auf dem Standardgerät.
    pub fn new() -> Self {
        Self
    }
}

impl AudioDevices for MockDevices {
    fn request_devices(&self) {}

    fn apply(&self, _selection: &AudioSelection) {}

    fn poll(&self, _sink: &mut dyn FnMut(AudioEvent)) {}

    fn current(&self) -> AudioSelection {
        AudioSelection::default()
    }

    fn dropouts(&self) -> Option<u32> {
        None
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn apply_reports_the_new_state_and_current_follows() {
        let devices = MockDevices::new();
        let wanted = AudioSelection {
            output: Some("Mock Kopfhörer".into()),
            input: Some("Mock Line In".into()),
            sample_rate: Some(44_100),
            buffer: Some(256),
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
