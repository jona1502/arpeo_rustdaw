//! Zustand des Fensters Audio Einstellungen ohne gpui: Entwurf der Auswahl, was gerade läuft,
//! Listen für die Auswahlfelder und Meldungen.

use super::devices::{AudioSelection, DeviceCaps, DeviceList, StreamTiming};
use super::logic::{
    buffer_label, channel_choices, channels_text, default_channel_key, display_name, dropout_text,
    input_count, latency_text, offered_buffers, offered_rates, rate_text, resolve_selection,
    timing_text,
};

/// Art einer Meldung im Fenster.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageKind {
    /// Hinweis, etwa ein Rückfall auf den Standard.
    Info,
    /// Fehler, etwa ein Gerät, das sich nicht öffnen ließ.
    Error,
}

/// Eine Zeile unter den Feldern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// Art.
    pub kind: MessageKind,
    /// Text.
    pub text: String,
}

/// Längste Anzeige eines Gerätenamens in den Auswahlfeldern, in Zeichen.
const NAME_MAX: usize = 60;

/// Was das Fenster weiß und anzeigt.
#[derive(Clone, Debug)]
pub struct SettingsModel {
    list: Option<DeviceList>,
    loading: bool,
    draft: AudioSelection,
    applied: AudioSelection,
    busy: bool,
    message: Option<Message>,
    dropouts: Option<u32>,
    timing: Option<StreamTiming>,
    show_advanced: bool,
}

impl SettingsModel {
    /// Neues Modell, `current` ist, was gerade läuft. Die Liste fehlt noch.
    pub fn new(current: AudioSelection) -> Self {
        Self {
            list: None,
            loading: true,
            draft: current.clone(),
            applied: current,
            busy: false,
            message: None,
            dropouts: None,
            timing: None,
            show_advanced: false,
        }
    }

    fn info(&mut self, text: String) {
        self.message = Some(Message {
            kind: MessageKind::Info,
            text,
        });
    }

    fn output_caps(&self) -> Option<&DeviceCaps> {
        let list = self.list.as_ref()?;
        list.output(self.draft.output.as_deref()?)
    }

    /// Nimmt die Antwort auf die Geräteabfrage an. Der Entwurf wird an die Liste angepasst:
    /// fehlt ein gemerktes Gerät, gilt das Standardgerät, mit einem Hinweis.
    pub fn set_devices(&mut self, result: Result<DeviceList, String>) {
        match result {
            Ok(list) => {
                let resolved = resolve_selection(&list, &self.draft);
                self.draft = resolved.selection;
                let mut notes = resolved.notes;
                notes.extend(list.notice.clone());
                self.list = Some(list);
                self.message = (!notes.is_empty()).then(|| Message {
                    kind: MessageKind::Info,
                    text: notes.join(". "),
                });
            }
            Err(reason) => {
                self.list = None;
                self.message = Some(Message {
                    kind: MessageKind::Error,
                    text: format!("Geräte nicht abrufbar: {reason}"),
                });
            }
        }
        self.loading = false;
    }

    /// Ob die Liste noch aussteht.
    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// Die Ausgabegeräte, die das Feld zeigt (siehe [`visible`]).
    fn visible_outputs(&self) -> Vec<&DeviceCaps> {
        self.list.as_ref().map_or_else(Vec::new, |l| {
            visible(&l.outputs, self.draft.output.as_deref(), self.show_advanced)
        })
    }

    /// Die Eingabegeräte, die das Feld zeigt (siehe [`visible`]).
    fn visible_inputs(&self) -> Vec<&DeviceCaps> {
        self.list.as_ref().map_or_else(Vec::new, |l| {
            visible(&l.inputs, self.draft.input.as_deref(), self.show_advanced)
        })
    }

    /// Einträge des Feldes Ausgabegerät.
    pub fn output_items(&self) -> Vec<String> {
        names(&self.visible_outputs())
    }

    /// Gewählter Eintrag des Feldes Ausgabegerät.
    pub fn output_selected(&self) -> Option<usize> {
        let name = self.draft.output.as_deref()?;
        self.visible_outputs().iter().position(|d| d.name == name)
    }

    /// Einträge des Feldes Eingabegerät.
    pub fn input_items(&self) -> Vec<String> {
        names(&self.visible_inputs())
    }

    /// Gewählter Eintrag des Feldes Eingabegerät.
    pub fn input_selected(&self) -> Option<usize> {
        let name = self.draft.input.as_deref()?;
        self.visible_inputs().iter().position(|d| d.name == name)
    }

    /// Einträge des Feldes Sample Rate, nur die des gewählten Ausgabegeräts.
    pub fn rate_items(&self) -> Vec<String> {
        self.output_caps().map_or_else(Vec::new, |c| {
            offered_rates(c).into_iter().map(rate_text).collect()
        })
    }

    /// Gewählter Eintrag des Feldes Sample Rate.
    pub fn rate_selected(&self) -> Option<usize> {
        let rate = self.draft.sample_rate?;
        offered_rates(self.output_caps()?)
            .iter()
            .position(|&r| r == rate)
    }

    /// Einträge des Feldes Puffergröße: "Treiber Standard", dann die unterstützten Größen.
    pub fn buffer_items(&self) -> Vec<String> {
        let mut items = vec!["Treiber Standard".to_owned()];
        if let Some(caps) = self.output_caps() {
            items.extend(offered_buffers(caps).into_iter().map(buffer_label));
        }
        items
    }

    /// Gewählter Eintrag des Feldes Puffergröße.
    pub fn buffer_selected(&self) -> Option<usize> {
        let Some(n) = self.draft.buffer else {
            return Some(0);
        };
        let at = offered_buffers(self.output_caps()?)
            .iter()
            .position(|&b| b == n)?;
        Some(at + 1)
    }

    /// Wählt das Ausgabegerät `index`. Rate und Puffer fallen auf den Standard zurück, wenn das
    /// neue Gerät sie nicht kann. Liefert, ob sich etwas geändert hat.
    pub fn choose_output(&mut self, index: usize) -> bool {
        let Some(name) = self.visible_outputs().get(index).map(|d| d.name.clone()) else {
            return false;
        };
        let Some(list) = &self.list else {
            return false;
        };
        if self.draft.output.as_deref() == Some(name.as_str()) {
            return false;
        }
        let resolved = resolve_selection(
            list,
            &AudioSelection {
                output: Some(name),
                input: None,
                ..self.draft.clone()
            },
        );
        self.draft.output = resolved.selection.output;
        self.draft.sample_rate = resolved.selection.sample_rate;
        self.draft.buffer = resolved.selection.buffer;
        self.message = None;
        if !resolved.notes.is_empty() {
            self.info(resolved.notes.join(". "));
        }
        true
    }

    /// Wählt das Eingabegerät `index`.
    pub fn choose_input(&mut self, index: usize) -> bool {
        let Some(name) = self.visible_inputs().get(index).map(|d| d.name.clone()) else {
            return false;
        };
        if self.draft.input.as_deref() == Some(name.as_str()) {
            return false;
        }
        self.draft.input = Some(name);
        // Eingänge und ihre Zahl gehören zum Gerät.
        self.draft.input_channels = None;
        self.message = None;
        true
    }

    /// Wählt die Rate `index` aus [`Self::rate_items`].
    pub fn choose_rate(&mut self, index: usize) -> bool {
        let Some(rate) = self
            .output_caps()
            .and_then(|c| offered_rates(c).get(index).copied())
        else {
            return false;
        };
        if self.draft.sample_rate == Some(rate) {
            return false;
        }
        self.draft.sample_rate = Some(rate);
        self.message = None;
        true
    }

    /// Wählt die Puffergröße `index` aus [`Self::buffer_items`].
    pub fn choose_buffer(&mut self, index: usize) -> bool {
        let buffer = if index == 0 {
            None
        } else {
            let Some(n) = self
                .output_caps()
                .and_then(|c| offered_buffers(c).get(index - 1).copied())
            else {
                return false;
            };
            Some(n)
        };
        if self.draft.buffer == buffer {
            return false;
        }
        self.draft.buffer = buffer;
        self.message = None;
        true
    }

    /// Die Auswahl, die im Fenster steht, noch nicht angewendet.
    pub fn draft(&self) -> &AudioSelection {
        &self.draft
    }

    /// Die Auswahl, die läuft.
    pub fn applied(&self) -> &AudioSelection {
        &self.applied
    }

    /// Latenz der Auswahl im Fenster als Text.
    pub fn latency_text(&self) -> String {
        latency_text(self.draft.buffer, self.draft.sample_rate)
    }

    /// Aussetzer als Text.
    pub fn dropout_text(&self) -> String {
        dropout_text(self.dropouts)
    }

    /// Setzt den Zähler der Aussetzer. Liefert `true`, wenn er sich geändert hat.
    pub fn set_dropouts(&mut self, dropouts: Option<u32>) -> bool {
        std::mem::replace(&mut self.dropouts, dropouts) != dropouts
    }

    /// Messung des laufenden Streams als Text.
    pub fn timing_text(&self) -> String {
        timing_text(self.timing)
    }

    /// Setzt die Messung des laufenden Streams. Liefert `true`, wenn sie sich geändert hat.
    pub fn set_timing(&mut self, timing: Option<StreamTiming>) -> bool {
        std::mem::replace(&mut self.timing, timing) != timing
    }

    /// Ob "Anwenden" etwas tun würde.
    pub fn can_apply(&self) -> bool {
        self.list.is_some()
            && !self.busy
            && self.draft.output.is_some()
            && self.draft != self.applied
    }

    /// Ob gerade eine Anwendung läuft.
    pub fn is_busy(&self) -> bool {
        self.busy
    }

    /// Beginnt das Anwenden: liefert die Auswahl, die an die app geht, und merkt sich, dass es
    /// läuft. `None`, wenn es nichts zu tun gibt oder schon etwas läuft.
    pub fn begin_apply(&mut self) -> Option<AudioSelection> {
        if !self.can_apply() {
            return None;
        }
        self.busy = true;
        self.message = None;
        Some(self.draft.clone())
    }

    /// Die app meldet: es läuft jetzt so. Entwurf und Stand werden gleich.
    pub fn applied_ok(&mut self, selection: AudioSelection) {
        self.busy = false;
        self.draft = selection.clone();
        self.applied = selection;
        self.info("Angewendet".to_owned());
    }

    /// Die app meldet einen Fehler. Der Stand bleibt wie er war, der Entwurf auch.
    pub fn apply_failed(&mut self, text: String) {
        self.busy = false;
        self.message = Some(Message {
            kind: MessageKind::Error,
            text,
        });
    }

    /// Die Zeile unter den Feldern.
    pub fn message(&self) -> Option<&Message> {
        self.message.as_ref()
    }

    /// Ob die Liste technische Geräte für "Erweitert" enthält.
    pub fn has_advanced(&self) -> bool {
        self.list
            .as_ref()
            .is_some_and(|l| l.outputs.iter().chain(&l.inputs).any(|d| d.advanced))
    }

    /// Ob die technischen Geräte gerade eingeblendet sind.
    pub fn shows_advanced(&self) -> bool {
        self.show_advanced
    }

    /// Blendet die technischen Geräte ein oder aus. Liefert, ob sich etwas geändert hat.
    pub fn set_show_advanced(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.show_advanced, on) != on
    }

    /// Die Zeile unter dem Ausgabegerät: auf welchem Gerät die laufende Ausgabe spielt.
    pub fn playing_text(&self) -> Option<String> {
        let list = self.list.as_ref()?;
        let device = match self.applied.output.as_deref() {
            Some(name) => list
                .output(name)
                .map_or_else(|| name.to_owned(), |d| d.hardware_name().to_owned()),
            None => list.default_output()?.hardware_name().to_owned(),
        };
        Some(format!("Spielt auf: {device}"))
    }

    /// Die Zeile unter dem Eingabegerät: welches Gerät die Auswahl meint.
    pub fn input_device_text(&self) -> Option<String> {
        let list = self.list.as_ref()?;
        let device = match self.draft.input.as_deref() {
            Some(name) => list.input(name)?,
            None => list.default_input()?,
        };
        Some(format!("Gerät: {}", device.hardware_name()))
    }

    /// Wie viele Eingänge das gewählte Eingabegerät hat (die größte Kanalzahl), 0 unbekannt.
    pub fn input_channel_count(&self) -> u16 {
        self.input_caps().map_or(0, input_count)
    }

    /// Das gewählte Eingabegerät, ohne Wahl das Standardgerät.
    fn input_caps(&self) -> Option<&DeviceCaps> {
        let list = self.list.as_ref()?;
        match self.draft.input.as_deref() {
            Some(name) => list.input(name),
            None => list.default_input(),
        }
    }

    /// Einträge des Feldes Eingangskanäle.
    pub fn channel_items(&self) -> Vec<String> {
        channel_choices(self.input_channel_count())
            .into_iter()
            .map(|(_, label)| label)
            .collect()
    }

    /// Gewählter Eintrag des Feldes Eingangskanäle, ohne Wahl die Voreinstellung.
    pub fn channel_selected(&self) -> Option<usize> {
        let count = self.input_channel_count();
        let key = self
            .draft
            .input_channels
            .clone()
            .unwrap_or_else(|| default_channel_key(count));
        channel_choices(count).iter().position(|(k, _)| *k == key)
    }

    /// Wählt die Eingangskanäle `index` aus [`Self::channel_items`]. Liefert, ob sich etwas
    /// geändert hat.
    pub fn choose_channels(&mut self, index: usize) -> bool {
        let count = self.input_channel_count();
        let Some((key, _)) = channel_choices(count).into_iter().nth(index) else {
            return false;
        };
        // Die Voreinstellung wird als "keine Wahl" gemerkt, so bleibt die Datei leer.
        let choice = (key != default_channel_key(count)).then_some(key);
        if self.draft.input_channels == choice {
            return false;
        }
        self.draft.input_channels = choice;
        self.message = None;
        true
    }

    /// Die Zeile unter dem Feld Eingangskanäle: wie viele Eingänge das Gerät hat.
    pub fn input_channels_text(&self) -> Option<String> {
        self.input_caps().map(|d| channels_text(input_count(d)))
    }

    /// Einträge des Feldes MIDI Eingang: "Kein MIDI Eingang", die Ports der Liste und ein
    /// gewählter, aber nicht angeschlossener Port.
    pub fn midi_items(&self) -> Vec<String> {
        let mut items = vec![NO_MIDI.to_owned()];
        if let Some(list) = &self.list {
            items.extend(list.midi_inputs.iter().cloned());
        }
        if let Some(gone) = self.missing_midi() {
            items.push(format!("{gone} (nicht angeschlossen)"));
        }
        items
    }

    /// Der gewählte Port, wenn die Liste ihn nicht (mehr) kennt.
    fn missing_midi(&self) -> Option<&str> {
        let list = self.list.as_ref()?;
        self.draft
            .midi_input
            .as_deref()
            .filter(|name| !list.midi_inputs.iter().any(|p| p == name))
    }

    /// Gewählter Eintrag des Feldes MIDI Eingang.
    pub fn midi_selected(&self) -> Option<usize> {
        let Some(name) = self.draft.midi_input.as_deref() else {
            return Some(0);
        };
        let ports = self.list.as_ref().map_or(&[][..], |l| &l.midi_inputs[..]);
        match ports.iter().position(|p| p == name) {
            Some(i) => Some(i + 1),
            // Noch ohne Liste oder nicht angeschlossen: der letzte Eintrag.
            None => Some(ports.len() + 1),
        }
    }

    /// Wählt den MIDI Eingang `index` aus [`Self::midi_items`]. Liefert, ob sich etwas geändert
    /// hat.
    pub fn choose_midi(&mut self, index: usize) -> bool {
        let choice = match index {
            0 => None,
            i => {
                let Some(name) = self.midi_items().get(i).cloned() else {
                    return false;
                };
                // Der Eintrag eines fehlenden Ports ist schon die Wahl.
                let name = name
                    .strip_suffix(" (nicht angeschlossen)")
                    .map_or(name.clone(), str::to_owned);
                Some(name)
            }
        };
        if self.draft.midi_input == choice {
            return false;
        }
        self.draft.midi_input = choice;
        self.message = None;
        true
    }

    /// Die Zeile unter dem Feld MIDI Eingang.
    pub fn midi_text(&self) -> Option<String> {
        let list = self.list.as_ref()?;
        if self.missing_midi().is_some() {
            return Some(
                "Nicht angeschlossen, der Eingang verbindet sich wieder, sobald das Gerät da ist"
                    .to_owned(),
            );
        }
        list.midi_inputs
            .is_empty()
            .then(|| "Kein MIDI Gerät gefunden".to_owned())
    }

    /// Beginnt eine neue Geräteabfrage. Liefert `false`, wenn schon eine läuft.
    pub fn begin_refresh(&mut self) -> bool {
        !std::mem::replace(&mut self.loading, true)
    }
}

/// Eintrag für "kein MIDI Eingang".
const NO_MIDI: &str = "Kein MIDI Eingang";

/// Die Geräte, die ein Feld zeigt: alle für Menschen, die technischen (ALSA) nur mit
/// "Erweitert", oder wenn eines gewählt ist, oder wenn es keine anderen gibt.
fn visible<'a>(
    devices: &'a [DeviceCaps],
    chosen: Option<&str>,
    show_advanced: bool,
) -> Vec<&'a DeviceCaps> {
    let only_advanced = devices.iter().all(|d| d.advanced);
    devices
        .iter()
        .filter(|d| {
            !d.advanced || show_advanced || only_advanced || chosen == Some(d.name.as_str())
        })
        .collect()
}

/// Anzeigenamen einer Geräteliste: das Label, technische Geräte mit "ALSA: " davor. Ein
/// Gerät ohne Label zeigt seinen Namen, als Standardgerät mit Zusatz.
fn names(devices: &[&DeviceCaps]) -> Vec<String> {
    devices
        .iter()
        .map(|d| {
            let shown = if d.advanced {
                format!("ALSA: {}", d.shown_name())
            } else {
                d.shown_name().to_owned()
            };
            display_name(&shown, d.is_default && d.label.is_empty(), NAME_MAX)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_settings::devices::DeviceCaps;

    fn caps(name: &str, is_default: bool, rates: &[u32], buffer: Option<(u32, u32)>) -> DeviceCaps {
        DeviceCaps {
            name: name.to_owned(),
            is_default,
            channels: vec![2],
            sample_rates: rates.to_vec(),
            default_rate: rates.first().copied(),
            buffer,
            ..DeviceCaps::default()
        }
    }

    fn list() -> DeviceList {
        DeviceList {
            host: "ALSA".into(),
            outputs: vec![
                caps("Intern", true, &[44_100, 48_000, 96_000], Some((64, 4096))),
                caps("USB", false, &[48_000], Some((128, 512))),
            ],
            inputs: vec![
                caps("Mikro", true, &[48_000], None),
                caps("Line", false, &[48_000], None),
            ],
            midi_inputs: Vec::new(),
            notice: None,
        }
    }

    fn running() -> AudioSelection {
        AudioSelection {
            output: Some("Intern".into()),
            input: Some("Mikro".into()),
            sample_rate: Some(48_000),
            buffer: Some(128),
            input_channels: None,
            midi_input: None,
        }
    }

    fn system(name: &str, label: &str, hardware: Option<&str>, is_default: bool) -> DeviceCaps {
        DeviceCaps {
            label: label.to_owned(),
            hardware: hardware.map(str::to_owned),
            ..caps(name, is_default, &[44_100, 48_000], Some((64, 4096)))
        }
    }

    fn alsa(name: &str) -> DeviceCaps {
        DeviceCaps {
            advanced: true,
            ..caps(name, false, &[48_000], Some((64, 4096)))
        }
    }

    /// Eine Liste wie auf einem Rechner mit PipeWire: Systemstandard, echte Geräte, ALSA.
    fn friendly_list() -> DeviceList {
        DeviceList {
            host: "ALSA".into(),
            outputs: vec![
                system(
                    "default",
                    "Systemstandard (Volt 1 Analoges Stereo)",
                    Some("Volt 1 Analoges Stereo"),
                    true,
                ),
                system("pw-node:volt", "Volt 1 Analoges Stereo", None, false),
                system("pw-node:hdmi", "HDMI Digitales Stereo", None, false),
                alsa("hw:0,0"),
                alsa("sysdefault:CARD=Generic"),
            ],
            inputs: vec![
                system(
                    "default",
                    "Systemstandard (Volt 1 Analoges Stereo)",
                    Some("Volt 1 Analoges Stereo"),
                    true,
                ),
                system("pw-node:volt-in", "Volt 1 Analoges Stereo", None, false),
                alsa("front:CARD=C960,DEV=0"),
            ],
            midi_inputs: Vec::new(),
            notice: None,
        }
    }

    fn friendly(output: &str) -> SettingsModel {
        let mut m = SettingsModel::new(AudioSelection {
            output: Some(output.into()),
            input: Some("default".into()),
            sample_rate: Some(48_000),
            buffer: Some(128),
            input_channels: None,
            midi_input: None,
        });
        m.set_devices(Ok(friendly_list()));
        m
    }

    /// Liste mit einem Interface (4 Eingänge) und einem Mikro mit einem Eingang.
    fn interface_list() -> DeviceList {
        let mut l = list();
        l.inputs[0].channels = vec![1, 2, 4];
        l.inputs[0].name = "Interface".into();
        l.inputs[1].channels = vec![1];
        l.inputs[1].name = "Mikro".into();
        l
    }

    fn with_interface() -> SettingsModel {
        let mut m = SettingsModel::new(AudioSelection {
            input: Some("Interface".into()),
            ..running()
        });
        m.set_devices(Ok(interface_list()));
        m
    }

    #[test]
    fn the_channel_field_lists_the_choices_of_the_input_device() {
        let m = with_interface();
        assert_eq!(m.input_channel_count(), 4);
        let items = m.channel_items();
        assert_eq!(items.len(), 6);
        assert_eq!(items[0], "Mono Eingang 1");
        assert_eq!(items[5], "Stereo 3+4");
        assert_eq!(m.channel_selected(), Some(4), "Voreinstellung Stereo 1+2");
        assert_eq!(
            m.input_channels_text().as_deref(),
            Some("Das Gerät hat 4 Eingänge")
        );
    }

    #[test]
    fn a_one_input_device_defaults_to_mono_1() {
        let mut m = SettingsModel::new(AudioSelection {
            input: Some("Mikro".into()),
            ..running()
        });
        m.set_devices(Ok(interface_list()));
        assert_eq!(m.channel_items(), ["Mono Eingang 1"]);
        assert_eq!(m.channel_selected(), Some(0));
    }

    #[test]
    fn choosing_channels_changes_the_draft_and_allows_apply() {
        let mut m = with_interface();
        assert!(!m.can_apply());
        assert!(m.choose_channels(1));
        assert_eq!(m.draft().input_channels.as_deref(), Some("mono2"));
        assert_eq!(m.channel_selected(), Some(1));
        assert!(m.can_apply());
        assert!(!m.choose_channels(1), "gleiche Wahl ändert nichts");
        assert!(!m.choose_channels(99), "unbekannter Eintrag");
        // Die Voreinstellung wird als "keine Wahl" gemerkt.
        assert!(m.choose_channels(4));
        assert_eq!(m.draft().input_channels, None);
        assert!(!m.can_apply());
    }

    #[test]
    fn a_new_input_device_resets_the_channel_choice() {
        let mut m = with_interface();
        m.choose_channels(3);
        assert_eq!(m.draft().input_channels.as_deref(), Some("mono4"));
        let at = m.input_items().iter().position(|n| n == "Mikro").unwrap();
        assert!(m.choose_input(at));
        assert_eq!(m.draft().input_channels, None);
        assert_eq!(m.input_channel_count(), 1);
    }

    #[test]
    fn applied_channels_come_back_into_the_model() {
        let mut m = with_interface();
        m.choose_channels(0);
        let sent = m.begin_apply().unwrap();
        assert_eq!(sent.input_channels.as_deref(), Some("mono1"));
        m.applied_ok(sent);
        assert_eq!(m.channel_selected(), Some(0));
        assert!(!m.can_apply());
    }

    fn with_midi(ports: &[&str], chosen: Option<&str>) -> SettingsModel {
        let mut m = SettingsModel::new(AudioSelection {
            midi_input: chosen.map(str::to_owned),
            ..running()
        });
        m.set_devices(Ok(DeviceList {
            midi_inputs: ports.iter().map(|p| (*p).to_owned()).collect(),
            ..list()
        }));
        m
    }

    #[test]
    fn the_midi_field_offers_none_and_every_port() {
        let m = with_midi(&["Keys", "Pad"], None);
        assert_eq!(m.midi_items(), ["Kein MIDI Eingang", "Keys", "Pad"]);
        assert_eq!(m.midi_selected(), Some(0));
        assert_eq!(m.midi_text(), None);
    }

    #[test]
    fn choosing_a_midi_port_changes_the_draft_and_allows_apply() {
        let mut m = with_midi(&["Keys", "Pad"], None);
        assert!(!m.can_apply());
        assert!(m.choose_midi(2));
        assert_eq!(m.draft().midi_input.as_deref(), Some("Pad"));
        assert_eq!(m.midi_selected(), Some(2));
        assert!(m.can_apply());
        assert!(!m.choose_midi(2), "gleiche Wahl ändert nichts");
        assert!(!m.choose_midi(9), "unbekannter Eintrag");
        assert!(m.choose_midi(0));
        assert_eq!(m.draft().midi_input, None);
        assert!(!m.can_apply());
        assert_eq!(m.begin_apply(), None);
    }

    #[test]
    fn a_chosen_port_that_is_gone_stays_visible_and_selected() {
        let mut m = with_midi(&["Pad"], Some("Keys"));
        assert_eq!(
            m.midi_items(),
            ["Kein MIDI Eingang", "Pad", "Keys (nicht angeschlossen)"]
        );
        assert_eq!(m.midi_selected(), Some(2));
        assert_eq!(
            m.draft().midi_input.as_deref(),
            Some("Keys"),
            "bleibt gewählt"
        );
        assert!(m.midi_text().unwrap().starts_with("Nicht angeschlossen"));
        // Wieder abwählen: der Eintrag verschwindet.
        assert!(m.choose_midi(0));
        assert_eq!(m.midi_items(), ["Kein MIDI Eingang", "Pad"]);
    }

    #[test]
    fn without_any_port_the_field_says_so() {
        let m = with_midi(&[], None);
        assert_eq!(m.midi_items(), ["Kein MIDI Eingang"]);
        assert_eq!(m.midi_text().as_deref(), Some("Kein MIDI Gerät gefunden"));
        // Ohne Liste (noch unterwegs) kein Text.
        let loading = SettingsModel::new(running());
        assert_eq!(loading.midi_text(), None);
    }

    #[test]
    fn an_applied_midi_input_comes_back_into_the_model() {
        let mut m = with_midi(&["Keys"], None);
        m.choose_midi(1);
        let sent = m.begin_apply().unwrap();
        assert_eq!(sent.midi_input.as_deref(), Some("Keys"));
        m.applied_ok(sent);
        assert_eq!(m.midi_selected(), Some(1));
        assert!(!m.can_apply());
    }

    fn loaded() -> SettingsModel {
        let mut m = SettingsModel::new(running());
        m.set_devices(Ok(list()));
        m
    }

    #[test]
    fn without_a_list_the_model_is_loading_and_cannot_apply() {
        let m = SettingsModel::new(running());
        assert!(m.is_loading());
        assert!(!m.can_apply());
        assert!(m.output_items().is_empty());
        assert_eq!(m.output_selected(), None);
    }

    #[test]
    fn the_lists_show_the_running_selection() {
        let m = loaded();
        assert!(!m.is_loading());
        assert_eq!(m.output_items(), ["Intern (Standard)", "USB"]);
        assert_eq!(m.output_selected(), Some(0));
        assert_eq!(m.input_items(), ["Mikro (Standard)", "Line"]);
        assert_eq!(m.input_selected(), Some(0));
        assert_eq!(m.rate_items(), ["44.1 kHz", "48 kHz", "96 kHz"]);
        assert_eq!(m.rate_selected(), Some(1));
        assert_eq!(
            m.buffer_items(),
            [
                "Treiber Standard",
                "16 samples (experimentell)",
                "32 samples (experimentell)",
                "64 samples",
                "128 samples",
                "256 samples",
                "512 samples",
                "1024 samples",
                "2048 samples"
            ]
        );
        assert_eq!(m.buffer_selected(), Some(4));
        assert!(m.message().is_none());
    }

    #[test]
    fn a_failed_query_shows_the_reason_and_stops_loading() {
        let mut m = SettingsModel::new(running());
        m.set_devices(Err("kein Host".into()));
        assert!(!m.is_loading());
        assert!(!m.can_apply());
        let msg = m.message().expect("Meldung");
        assert_eq!(msg.kind, MessageKind::Error);
        assert!(msg.text.contains("kein Host"));
    }

    #[test]
    fn nothing_changed_means_nothing_to_apply() {
        let mut m = loaded();
        assert!(!m.can_apply());
        assert_eq!(m.begin_apply(), None);
    }

    #[test]
    fn choosing_rate_and_buffer_changes_the_draft_only() {
        let mut m = loaded();
        assert!(m.choose_rate(0));
        assert!(m.choose_buffer(0));
        assert_eq!(m.draft().sample_rate, Some(44_100));
        assert_eq!(m.draft().buffer, None);
        assert_eq!(m.applied(), &running());
        assert!(m.can_apply());
        assert!(m.choose_buffer(6));
        assert_eq!(m.draft().buffer, Some(512));
    }

    #[test]
    fn choosing_the_same_value_or_a_bad_index_is_no_change() {
        let mut m = loaded();
        assert!(!m.choose_rate(1));
        assert!(!m.choose_rate(9));
        assert!(!m.choose_buffer(4));
        assert!(!m.choose_buffer(99));
        assert!(!m.choose_output(0));
        assert!(!m.choose_output(5));
        assert!(!m.choose_input(7));
        assert!(!m.can_apply());
    }

    #[test]
    fn switching_to_a_device_without_the_rate_falls_back_and_says_so() {
        let mut m = SettingsModel::new(AudioSelection {
            sample_rate: Some(96_000),
            buffer: Some(1024),
            ..running()
        });
        m.set_devices(Ok(list()));
        assert!(m.choose_output(1));
        assert_eq!(m.draft().output.as_deref(), Some("USB"));
        assert_eq!(m.draft().sample_rate, Some(48_000));
        assert_eq!(m.draft().buffer, None);
        assert_eq!(m.rate_items(), ["48 kHz"]);
        assert_eq!(
            m.buffer_items(),
            [
                "Treiber Standard",
                "16 samples (experimentell)",
                "32 samples (experimentell)",
                "64 samples",
                "128 samples",
                "256 samples",
                "512 samples"
            ]
        );
        let msg = m.message().expect("Hinweis");
        assert_eq!(msg.kind, MessageKind::Info);
    }

    #[test]
    fn the_input_is_remembered_but_does_not_touch_rate_or_buffer() {
        let mut m = loaded();
        assert!(m.choose_input(1));
        assert_eq!(m.draft().input.as_deref(), Some("Line"));
        assert_eq!(m.draft().sample_rate, Some(48_000));
        assert_eq!(m.draft().buffer, Some(128));
        assert!(m.can_apply());
    }

    #[test]
    fn a_saved_device_that_is_gone_falls_back_to_the_default_with_a_note() {
        let mut m = SettingsModel::new(AudioSelection {
            output: Some("Weg".into()),
            ..running()
        });
        m.set_devices(Ok(list()));
        assert_eq!(m.draft().output.as_deref(), Some("Intern"));
        assert_eq!(m.output_selected(), Some(0));
        assert!(m.message().is_some_and(|x| x.text.contains("Weg")));
        // Was läuft, ändert die Liste nicht. Das Fenster bietet an, auf Intern zu wechseln.
        assert_eq!(m.applied().output.as_deref(), Some("Weg"));
        assert!(m.can_apply());
    }

    #[test]
    fn latency_follows_the_draft() {
        let mut m = loaded();
        assert_eq!(m.latency_text(), "128 samples \u{b7} 2,7 ms");
        m.choose_buffer(3);
        assert_eq!(m.latency_text(), "64 samples \u{b7} 1,3 ms");
        m.choose_buffer(0);
        assert_eq!(m.latency_text(), "Standard des Treibers");
    }

    #[test]
    fn applying_runs_once_and_success_makes_draft_and_state_equal() {
        let mut m = loaded();
        m.choose_buffer(5);
        let sent = m.begin_apply().expect("Auswahl");
        assert_eq!(sent.buffer, Some(256));
        assert!(m.is_busy());
        assert!(!m.can_apply());
        assert_eq!(m.begin_apply(), None);
        m.applied_ok(sent.clone());
        assert!(!m.is_busy());
        assert_eq!(m.applied(), &sent);
        assert_eq!(m.draft(), &sent);
        assert!(!m.can_apply());
        assert!(m.message().is_some_and(|x| x.kind == MessageKind::Info));
    }

    #[test]
    fn a_failed_apply_leaves_the_old_state_and_the_draft() {
        let mut m = loaded();
        m.choose_output(1);
        let draft = m.draft().clone();
        assert!(m.begin_apply().is_some());
        m.apply_failed("Gerät nicht verfügbar".into());
        assert!(!m.is_busy());
        assert_eq!(m.applied(), &running());
        assert_eq!(m.draft(), &draft);
        let msg = m.message().expect("Fehler");
        assert_eq!(msg.kind, MessageKind::Error);
        assert!(msg.text.contains("nicht verfügbar"));
        // Man kann es noch einmal versuchen oder etwas anderes wählen.
        assert!(m.can_apply());
    }

    #[test]
    fn the_next_choice_clears_an_old_error() {
        let mut m = loaded();
        m.choose_output(1);
        assert!(m.begin_apply().is_some());
        m.apply_failed("kaputt".into());
        assert!(m.choose_buffer(0));
        assert!(m.message().is_none());
    }

    #[test]
    fn dropouts_report_a_change_only_once() {
        let mut m = loaded();
        assert_eq!(m.dropout_text(), "\u{2013}");
        assert!(m.set_dropouts(Some(0)));
        assert!(!m.set_dropouts(Some(0)));
        assert!(m.set_dropouts(Some(3)));
        assert_eq!(m.dropout_text(), "3");
    }

    #[test]
    fn timing_reports_a_change_only_once() {
        let mut m = loaded();
        assert_eq!(m.timing_text(), "\u{2013}");
        let t = StreamTiming {
            block: Some(128),
            output_delay: None,
        };
        assert!(m.set_timing(Some(t)));
        assert!(!m.set_timing(Some(t)));
        assert_eq!(m.timing_text(), "Block 128");
        assert!(m.set_timing(None));
    }

    // Namen für Menschen und "Erweitert"

    #[test]
    fn the_lists_show_friendly_names_and_hide_alsa_devices() {
        let m = friendly("default");
        assert_eq!(
            m.output_items(),
            [
                "Systemstandard (Volt 1 Analoges Stereo)",
                "Volt 1 Analoges Stereo",
                "HDMI Digitales Stereo"
            ]
        );
        assert_eq!(m.output_selected(), Some(0));
        assert_eq!(
            m.input_items(),
            [
                "Systemstandard (Volt 1 Analoges Stereo)",
                "Volt 1 Analoges Stereo"
            ]
        );
        assert!(m.has_advanced());
        assert!(!m.shows_advanced());
    }

    #[test]
    fn advanced_shows_alsa_devices_marked_and_indices_follow_the_visible_list() {
        let mut m = friendly("default");
        assert!(m.set_show_advanced(true));
        assert!(!m.set_show_advanced(true));
        assert_eq!(
            m.output_items()[3..],
            ["ALSA: hw:0,0", "ALSA: sysdefault:CARD=Generic"]
        );
        assert!(m.choose_output(3));
        assert_eq!(m.draft().output.as_deref(), Some("hw:0,0"));
        // Ausgeblendet bleibt die gewählte ALSA Ausgabe sichtbar und gewählt.
        assert!(m.set_show_advanced(false));
        assert_eq!(m.output_items().len(), 4);
        assert_eq!(m.output_items()[3], "ALSA: hw:0,0");
        assert_eq!(m.output_selected(), Some(3));
        assert!(m.choose_output(2));
        assert_eq!(m.draft().output.as_deref(), Some("pw-node:hdmi"));
    }

    #[test]
    fn a_running_alsa_device_stays_visible_while_advanced_is_hidden() {
        let m = friendly("sysdefault:CARD=Generic");
        assert_eq!(m.output_items().len(), 4);
        assert_eq!(m.output_selected(), Some(3));
        assert_eq!(m.output_items()[3], "ALSA: sysdefault:CARD=Generic");
    }

    #[test]
    fn a_list_with_only_alsa_devices_shows_them_all() {
        let mut list = friendly_list();
        list.outputs.retain(|d| d.advanced);
        list.inputs.retain(|d| d.advanced);
        let mut m = SettingsModel::new(AudioSelection::default());
        m.set_devices(Ok(list));
        assert_eq!(
            m.output_items(),
            ["ALSA: hw:0,0", "ALSA: sysdefault:CARD=Generic"]
        );
        assert_eq!(m.input_items(), ["ALSA: front:CARD=C960,DEV=0"]);
    }

    #[test]
    fn the_playing_line_names_the_device_behind_the_running_output() {
        let mut m = friendly("default");
        assert_eq!(
            m.playing_text().as_deref(),
            Some("Spielt auf: Volt 1 Analoges Stereo")
        );
        assert!(m.choose_output(2));
        // Erst nach dem Anwenden spielt etwas anderes.
        assert_eq!(
            m.playing_text().as_deref(),
            Some("Spielt auf: Volt 1 Analoges Stereo")
        );
        let selection = m.begin_apply().expect("Auswahl");
        m.applied_ok(selection);
        assert_eq!(
            m.playing_text().as_deref(),
            Some("Spielt auf: HDMI Digitales Stereo")
        );
        assert_eq!(
            m.input_device_text().as_deref(),
            Some("Gerät: Volt 1 Analoges Stereo")
        );
    }

    #[test]
    fn without_a_list_there_is_no_playing_line() {
        let m = SettingsModel::new(running());
        assert_eq!(m.playing_text(), None);
        assert_eq!(m.input_device_text(), None);
    }

    #[test]
    fn the_notice_of_the_list_is_shown() {
        let mut list = friendly_list();
        list.notice = Some("PipeWire nicht erreichbar".into());
        let mut m = SettingsModel::new(AudioSelection::default());
        m.set_devices(Ok(list));
        let msg = m.message().expect("Hinweis");
        assert_eq!(msg.kind, MessageKind::Info);
        assert!(
            msg.text.contains("PipeWire nicht erreichbar"),
            "{}",
            msg.text
        );
    }

    #[test]
    fn refresh_loads_again_and_keeps_a_draft_that_still_exists() {
        let mut m = friendly("default");
        assert!(m.choose_output(1));
        assert!(m.begin_refresh());
        assert!(m.is_loading());
        assert!(!m.begin_refresh(), "eine Abfrage läuft schon");
        m.set_devices(Ok(friendly_list()));
        assert!(!m.is_loading());
        assert_eq!(m.draft().output.as_deref(), Some("pw-node:volt"));
    }
}
