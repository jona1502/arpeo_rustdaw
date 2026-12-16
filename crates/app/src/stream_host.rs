//! Der Thread, dem die cpal Streams gehören.
//!
//! Ein `cpal::Stream` ist nicht `Send`: wer ihn erzeugt, muss ihn auch wieder fallen lassen.
//! Damit die Oberfläche beim Neustart der Ausgabe nicht blockiert (ein Gerät zu öffnen kann
//! hunderte Millisekunden dauern), erzeugt und hält ein eigener Thread alle Streams.
//! Die Oberfläche schickt ihm Aufträge ([`StreamHost::run`]) und liest die Antwort später
//! aus einem Kanal. Mit dem Drop des Hosts endet der Thread und mit ihm der Ton.
//!
//! Dieser Thread ist kein Audio Thread: er darf allokieren und sperren. Die Audio Callbacks
//! laufen in Threads von cpal und unterliegen den Regeln aus dem Audio Thread.

/// Ein Bereich unterstützter Stream Konfigurationen eines Geräts, ohne cpal Typen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfigRange {
    /// Kanalzahl.
    pub channels: u16,
    /// Kleinste Rate in Hz.
    pub min_rate: u32,
    /// Größte Rate in Hz.
    pub max_rate: u32,
    /// Ob das Sample Format f32 ist. Nur das spielt die Bridge.
    pub f32: bool,
    /// Bereich der festen Puffergrößen, `None` wenn der Host ihn nicht nennt.
    pub buffer: Option<(u32, u32)>,
}

/// Was geöffnet werden soll. `None` heißt Standard.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StreamPlan {
    /// Name des Ausgabegeräts, `None` für das Standardgerät.
    pub output: Option<String>,
    /// Sample Rate in Hz, `None` für die des Geräts.
    pub sample_rate: Option<u32>,
    /// Feste Puffergröße in Samples, `None` für die des Treibers.
    pub buffer: Option<u32>,
}

/// Kanalzahl und Rate, mit denen der Stream geöffnet wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    /// Kanalzahl.
    pub channels: u16,
    /// Sample Rate in Hz.
    pub sample_rate: u32,
}

/// Wählt Kanalzahl und Rate für `plan` aus den Bereichen eines Geräts. `default` ist die
/// Kanalzahl und Rate der Voreinstellung des Geräts, falls sie f32 ist.
///
/// Ohne Wunsch gilt die Voreinstellung. Mit Wunsch muss ein f32 Bereich die Rate und den
/// Puffer enthalten, bevorzugt mit der Kanalzahl der Voreinstellung, dann Stereo, dann der
/// kleinsten. Ein Puffer ohne bekannten Bereich wird nicht abgelehnt, das entscheidet cpal.
pub fn pick_format(
    ranges: &[ConfigRange],
    default: Option<(u16, u32)>,
    plan: &StreamPlan,
) -> Result<Format, String> {
    let _ = (ranges, default, plan);
    Err(String::new())
}

/// Der Thread und sein Auftragskanal.
#[derive(Debug)]
pub struct StreamHost;

impl StreamHost {
    /// Startet den Thread.
    pub fn spawn() -> Self {
        Self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(channels: u16, min: u32, max: u32) -> ConfigRange {
        ConfigRange {
            channels,
            min_rate: min,
            max_rate: max,
            f32: true,
            buffer: Some((64, 4096)),
        }
    }

    fn plan(rate: Option<u32>, buffer: Option<u32>) -> StreamPlan {
        StreamPlan {
            output: None,
            sample_rate: rate,
            buffer,
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn no_wish_takes_the_device_default() {
        let ranges = [range(2, 44_100, 96_000)];
        let f = pick_format(&ranges, Some((2, 48_000)), &plan(None, None)).unwrap();
        assert_eq!(
            f,
            Format {
                channels: 2,
                sample_rate: 48_000
            }
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn no_wish_and_no_f32_default_is_an_error_that_says_why() {
        let err = pick_format(&[], None, &plan(None, None)).unwrap_err();
        assert!(err.contains("f32"), "{err}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_wished_rate_inside_a_range_is_taken() {
        let ranges = [range(2, 44_100, 96_000)];
        let f = pick_format(&ranges, Some((2, 48_000)), &plan(Some(96_000), None)).unwrap();
        assert_eq!(f.sample_rate, 96_000);
        assert_eq!(f.channels, 2);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_rate_no_range_contains_is_an_error_naming_the_rate() {
        let ranges = [range(2, 44_100, 48_000)];
        let err = pick_format(&ranges, Some((2, 48_000)), &plan(Some(192_000), None)).unwrap_err();
        assert!(err.contains("192000"), "{err}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn channels_prefer_the_default_then_stereo_then_the_smallest() {
        let ranges = [
            range(8, 48_000, 48_000),
            range(2, 48_000, 48_000),
            range(6, 48_000, 48_000),
        ];
        let rate = plan(Some(48_000), None);
        assert_eq!(
            pick_format(&ranges, Some((6, 48_000)), &rate)
                .unwrap()
                .channels,
            6
        );
        assert_eq!(
            pick_format(&ranges, Some((4, 48_000)), &rate)
                .unwrap()
                .channels,
            2
        );
        assert_eq!(pick_format(&ranges, None, &rate).unwrap().channels, 2);
        let no_stereo = [range(8, 48_000, 48_000), range(6, 48_000, 48_000)];
        assert_eq!(pick_format(&no_stereo, None, &rate).unwrap().channels, 6);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn ranges_without_f32_are_ignored() {
        let mut other = range(2, 44_100, 96_000);
        other.f32 = false;
        let err = pick_format(&[other], None, &plan(Some(48_000), None)).unwrap_err();
        assert!(err.contains("48000"), "{err}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_buffer_outside_the_range_is_an_error_naming_the_range() {
        let mut r = range(2, 48_000, 48_000);
        r.buffer = Some((128, 512));
        let err = pick_format(&[r], Some((2, 48_000)), &plan(None, Some(64))).unwrap_err();
        assert!(
            err.contains("64") && err.contains("128") && err.contains("512"),
            "{err}"
        );
        assert!(pick_format(&[r], Some((2, 48_000)), &plan(None, Some(256))).is_ok());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn an_unknown_buffer_range_is_not_rejected_here() {
        let mut r = range(2, 48_000, 48_000);
        r.buffer = None;
        assert!(pick_format(&[r], Some((2, 48_000)), &plan(None, Some(77))).is_ok());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_first_range_that_fits_the_buffer_wins() {
        let mut small = range(2, 48_000, 48_000);
        small.buffer = Some((16, 32));
        let mut big = range(6, 48_000, 48_000);
        big.buffer = Some((64, 512));
        let f = pick_format(&[small, big], Some((2, 48_000)), &plan(None, Some(128))).unwrap();
        assert_eq!(f.channels, 6);
    }
}
