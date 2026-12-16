//! Angaben zum Audio Gerät für die Titelleiste, ohne gpui.

/// Was die Titelleiste über das Audio Gerät zeigt. Die App füllt es beim Start, die
/// Oberfläche liest nur.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioInfo {
    /// Name des Audio Hosts, etwa "ALSA" oder "Mock".
    pub host: String,
    /// Abtastrate in Hz, 0 wenn kein Gerät läuft (Mock Engine).
    pub sample_rate: u32,
    /// Puffergröße in Samples, `None` wenn sie nicht feststeht.
    pub buffer: Option<u32>,
}

impl AudioInfo {
    /// Angaben für die Mock Engine: kein Gerät, kein Takt.
    pub fn mock() -> Self {
        Self {
            host: "Mock".to_owned(),
            sample_rate: 0,
            buffer: None,
        }
    }

    /// Ob ein echtes Gerät läuft. Steuert die Farbe des Statuspunkts.
    pub fn is_running(&self) -> bool {
        self.sample_rate > 0
    }

    /// Abtastrate als Text, etwa "48 kHz" oder "44.1 kHz". `None` bei Rate 0.
    pub fn sample_rate_text(&self) -> Option<String> {
        if self.sample_rate == 0 {
            return None;
        }
        // Auf Zehntel kHz gerundet in Ganzzahlen, damit 44100 sauber "44.1" ergibt.
        let tenths = (u64::from(self.sample_rate) + 50) / 100;
        let (whole, frac) = (tenths / 10, tenths % 10);
        Some(if frac == 0 {
            format!("{whole} kHz")
        } else {
            format!("{whole}.{frac} kHz")
        })
    }

    /// Puffergröße als Text, etwa "128 samples". `None`, wenn sie nicht feststeht oder 0 ist.
    pub fn buffer_text(&self) -> Option<String> {
        self.buffer
            .filter(|&n| n > 0)
            .map(|n| format!("{n} samples"))
    }

    /// Die Texte der Statuszeile in Anzeigereihenfolge: Host, Rate, Puffer. Fehlende Angaben
    /// entfallen.
    pub fn parts(&self) -> Vec<String> {
        std::iter::once(self.host.clone())
            .chain(self.sample_rate_text())
            .chain(self.buffer_text())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(host: &str, sample_rate: u32, buffer: Option<u32>) -> AudioInfo {
        AudioInfo {
            host: host.to_owned(),
            sample_rate,
            buffer,
        }
    }

    #[test]
    fn sample_rate_is_shown_in_khz() {
        assert_eq!(
            info("ALSA", 48_000, None).sample_rate_text().as_deref(),
            Some("48 kHz")
        );
        assert_eq!(
            info("ALSA", 96_000, None).sample_rate_text().as_deref(),
            Some("96 kHz")
        );
    }

    #[test]
    fn fractional_khz_keep_one_decimal() {
        assert_eq!(
            info("ALSA", 44_100, None).sample_rate_text().as_deref(),
            Some("44.1 kHz")
        );
        assert_eq!(
            info("ALSA", 88_200, None).sample_rate_text().as_deref(),
            Some("88.2 kHz")
        );
    }

    #[test]
    fn rate_zero_has_no_text() {
        assert_eq!(info("Mock", 0, None).sample_rate_text(), None);
    }

    #[test]
    fn buffer_is_shown_in_samples() {
        assert_eq!(
            info("ALSA", 48_000, Some(128)).buffer_text().as_deref(),
            Some("128 samples")
        );
    }

    #[test]
    fn unknown_or_zero_buffer_has_no_text() {
        assert_eq!(info("ALSA", 48_000, None).buffer_text(), None);
        assert_eq!(info("ALSA", 48_000, Some(0)).buffer_text(), None);
    }

    #[test]
    fn parts_follow_the_design_order() {
        assert_eq!(
            info("PipeWire", 48_000, Some(128)).parts(),
            ["PipeWire", "48 kHz", "128 samples"]
        );
    }

    #[test]
    fn mock_shows_only_its_name_and_is_not_running() {
        let mock = AudioInfo::mock();
        assert_eq!(mock.parts(), ["Mock"]);
        assert!(!mock.is_running());
        assert!(info("ALSA", 48_000, None).is_running());
    }
}
