//! Zustand des Fensters Audio Einstellungen ohne gpui: Entwurf der Auswahl, was gerade läuft,
//! Listen für die Auswahlfelder und Meldungen.

use super::devices::{AudioSelection, DeviceList};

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

/// Was das Fenster weiß und anzeigt.
#[allow(dead_code)] // Rumpf, die Umsetzung folgt im nächsten Commit
#[derive(Clone, Debug)]
pub struct SettingsModel {
    list: Option<DeviceList>,
    draft: AudioSelection,
    applied: AudioSelection,
    busy: bool,
    message: Option<Message>,
    dropouts: Option<u32>,
}

impl SettingsModel {
    /// Neues Modell, `current` ist, was gerade läuft. Die Liste fehlt noch.
    pub fn new(current: AudioSelection) -> Self {
        Self {
            list: None,
            draft: current.clone(),
            applied: current,
            busy: false,
            message: None,
            dropouts: None,
        }
    }

    /// Nimmt die Antwort auf die Geräteabfrage an.
    pub fn set_devices(&mut self, result: Result<DeviceList, String>) {
        let _ = result;
    }

    /// Ob die Liste noch aussteht.
    pub fn is_loading(&self) -> bool {
        false
    }

    /// Einträge des Feldes Ausgabegerät.
    pub fn output_items(&self) -> Vec<String> {
        Vec::new()
    }

    /// Gewählter Eintrag des Feldes Ausgabegerät.
    pub fn output_selected(&self) -> Option<usize> {
        None
    }

    /// Einträge des Feldes Eingabegerät.
    pub fn input_items(&self) -> Vec<String> {
        Vec::new()
    }

    /// Gewählter Eintrag des Feldes Eingabegerät.
    pub fn input_selected(&self) -> Option<usize> {
        None
    }

    /// Einträge des Feldes Sample Rate, nur die des gewählten Ausgabegeräts.
    pub fn rate_items(&self) -> Vec<String> {
        Vec::new()
    }

    /// Gewählter Eintrag des Feldes Sample Rate.
    pub fn rate_selected(&self) -> Option<usize> {
        None
    }

    /// Einträge des Feldes Puffergröße: "Treiber Standard", dann die unterstützten Größen.
    pub fn buffer_items(&self) -> Vec<String> {
        Vec::new()
    }

    /// Gewählter Eintrag des Feldes Puffergröße.
    pub fn buffer_selected(&self) -> Option<usize> {
        None
    }

    /// Wählt das Ausgabegerät `index`. Rate und Puffer fallen auf den Standard zurück, wenn das
    /// neue Gerät sie nicht kann. Liefert, ob sich etwas geändert hat.
    pub fn choose_output(&mut self, index: usize) -> bool {
        let _ = index;
        false
    }

    /// Wählt das Eingabegerät `index`.
    pub fn choose_input(&mut self, index: usize) -> bool {
        let _ = index;
        false
    }

    /// Wählt die Rate `index` aus [`Self::rate_items`].
    pub fn choose_rate(&mut self, index: usize) -> bool {
        let _ = index;
        false
    }

    /// Wählt die Puffergröße `index` aus [`Self::buffer_items`].
    pub fn choose_buffer(&mut self, index: usize) -> bool {
        let _ = index;
        false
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
        String::new()
    }

    /// Aussetzer als Text.
    pub fn dropout_text(&self) -> String {
        String::new()
    }

    /// Setzt den Zähler der Aussetzer. Liefert `true`, wenn er sich geändert hat.
    pub fn set_dropouts(&mut self, dropouts: Option<u32>) -> bool {
        let _ = dropouts;
        false
    }

    /// Ob "Anwenden" etwas tun würde.
    pub fn can_apply(&self) -> bool {
        false
    }

    /// Ob gerade eine Anwendung läuft.
    pub fn is_busy(&self) -> bool {
        false
    }

    /// Beginnt das Anwenden: liefert die Auswahl, die an die app geht, und merkt sich, dass es
    /// läuft. `None`, wenn es nichts zu tun gibt oder schon etwas läuft.
    pub fn begin_apply(&mut self) -> Option<AudioSelection> {
        None
    }

    /// Die app meldet: es läuft jetzt so. Entwurf und Stand werden gleich.
    pub fn applied_ok(&mut self, selection: AudioSelection) {
        let _ = selection;
    }

    /// Die app meldet einen Fehler. Der Stand bleibt wie er war, der Entwurf auch.
    pub fn apply_failed(&mut self, text: String) {
        let _ = text;
    }

    /// Die Zeile unter den Feldern.
    pub fn message(&self) -> Option<&Message> {
        self.message.as_ref()
    }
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
        }
    }

    fn running() -> AudioSelection {
        AudioSelection {
            output: Some("Intern".into()),
            input: Some("Mikro".into()),
            sample_rate: Some(48_000),
            buffer: Some(128),
        }
    }

    fn loaded() -> SettingsModel {
        let mut m = SettingsModel::new(running());
        m.set_devices(Ok(list()));
        m
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn without_a_list_the_model_is_loading_and_cannot_apply() {
        let m = SettingsModel::new(running());
        assert!(m.is_loading());
        assert!(!m.can_apply());
        assert!(m.output_items().is_empty());
        assert_eq!(m.output_selected(), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
                "64 samples",
                "128 samples",
                "256 samples",
                "512 samples",
                "1024 samples"
            ]
        );
        assert_eq!(m.buffer_selected(), Some(2));
        assert!(m.message().is_none());
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn nothing_changed_means_nothing_to_apply() {
        let mut m = loaded();
        assert!(!m.can_apply());
        assert_eq!(m.begin_apply(), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn choosing_rate_and_buffer_changes_the_draft_only() {
        let mut m = loaded();
        assert!(m.choose_rate(0));
        assert!(m.choose_buffer(0));
        assert_eq!(m.draft().sample_rate, Some(44_100));
        assert_eq!(m.draft().buffer, None);
        assert_eq!(m.applied(), &running());
        assert!(m.can_apply());
        assert!(m.choose_buffer(4));
        assert_eq!(m.draft().buffer, Some(512));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn choosing_the_same_value_or_a_bad_index_is_no_change() {
        let mut m = loaded();
        assert!(!m.choose_rate(1));
        assert!(!m.choose_rate(9));
        assert!(!m.choose_buffer(2));
        assert!(!m.choose_buffer(99));
        assert!(!m.choose_output(0));
        assert!(!m.choose_output(5));
        assert!(!m.choose_input(7));
        assert!(!m.can_apply());
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
                "128 samples",
                "256 samples",
                "512 samples"
            ]
        );
        let msg = m.message().expect("Hinweis");
        assert_eq!(msg.kind, MessageKind::Info);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_input_is_remembered_but_does_not_touch_rate_or_buffer() {
        let mut m = loaded();
        assert!(m.choose_input(1));
        assert_eq!(m.draft().input.as_deref(), Some("Line"));
        assert_eq!(m.draft().sample_rate, Some(48_000));
        assert_eq!(m.draft().buffer, Some(128));
        assert!(m.can_apply());
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn latency_follows_the_draft() {
        let mut m = loaded();
        assert_eq!(m.latency_text(), "128 samples \u{b7} 2,7 ms");
        m.choose_buffer(1);
        assert_eq!(m.latency_text(), "64 samples \u{b7} 1,3 ms");
        m.choose_buffer(0);
        assert_eq!(m.latency_text(), "Standard des Treibers");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn applying_runs_once_and_success_makes_draft_and_state_equal() {
        let mut m = loaded();
        m.choose_buffer(3);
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn the_next_choice_clears_an_old_error() {
        let mut m = loaded();
        m.choose_output(1);
        assert!(m.begin_apply().is_some());
        m.apply_failed("kaputt".into());
        assert!(m.choose_buffer(0));
        assert!(m.message().is_none());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn dropouts_report_a_change_only_once() {
        let mut m = loaded();
        assert_eq!(m.dropout_text(), "\u{2013}");
        assert!(m.set_dropouts(Some(0)));
        assert!(!m.set_dropouts(Some(0)));
        assert!(m.set_dropouts(Some(3)));
        assert_eq!(m.dropout_text(), "3");
    }
}
