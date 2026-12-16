//! Tempo Erkennung für die Oberfläche: dekodiert eine Datei zu Mono und fragt `analysis`.
//!
//! WAV liest `hound` (auch 24 und 32 Bit), alles andere `symphonia`. Es zählen nur die ersten
//! [`MAX_SECONDS`], das genügt für das Tempo und hält Zeit und Speicher klein. Der Aufruf läuft
//! im Hintergrund Task der Oberfläche, nie im Audio Thread.

use std::path::Path;

use rustdaw_ui::tempo_detect::TempoDetector;

/// So viele Sekunden vom Anfang der Datei gehen in die Analyse.
pub const MAX_SECONDS: f64 = 60.0;

/// Dekodiert die ersten `max_seconds` der Datei zu Mono (Mittel der Kanäle) und gibt die Samples
/// mit der Abtastrate zurück.
pub fn decode_mono(path: &Path, max_seconds: f64) -> Result<(Vec<f32>, u32), String> {
    let _ = (path, max_seconds);
    Err("noch nicht umgesetzt".to_string())
}

/// Die Tempo Erkennung der Oberfläche: [`decode_mono`], dann [`rustdaw_analysis::detect_tempo`].
#[derive(Clone, Copy, Debug, Default)]
pub struct AnalysisDetector;

impl TempoDetector for AnalysisDetector {
    fn detect(&self, path: &Path) -> Result<f64, String> {
        let (samples, rate) = decode_mono(path, MAX_SECONDS)?;
        rustdaw_analysis::detect_tempo(&samples, rate).ok_or_else(|| "kein Tempo".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hound::{SampleFormat, WavSpec, WavWriter};
    use std::path::PathBuf;

    /// Temporäre WAV Datei, die beim Verwerfen gelöscht wird.
    struct TempWav(PathBuf);

    impl TempWav {
        fn new(name: &str) -> Self {
            Self(
                std::env::temp_dir()
                    .join(format!("rustdaw-tempo-{}-{name}.wav", std::process::id())),
            )
        }
    }

    impl Drop for TempWav {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    /// Schreibt eine Klick Spur (Rauschstöße im Schlagabstand) als 16 Bit WAV mit `channels`
    /// gleichen Kanälen.
    fn write_clicks(file: &TempWav, bpm: f64, rate: u32, seconds: f64, channels: u16) {
        let spec = WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        };
        let mut w = WavWriter::create(&file.0, spec).unwrap();
        let len = (seconds * f64::from(rate)) as usize;
        let beat = 60.0 / bpm * f64::from(rate);
        let burst = (0.03 * f64::from(rate)) as usize;
        let mut seed = 99u32;
        for frame in 0..len {
            let since = (frame as f64 % beat) as usize;
            let value = if since < burst {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (seed >> 8) as f32 / (1 << 24) as f32 - 0.5;
                let decay = (-(since as f32) / (burst as f32 / 4.0)).exp();
                (noise * decay * 24_000.0) as i16
            } else {
                0
            };
            for _ in 0..channels {
                w.write_sample(value).unwrap();
            }
        }
        w.finalize().unwrap();
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_stereo_wav_becomes_mono_at_its_rate() {
        let file = TempWav::new("stereo");
        write_clicks(&file, 120.0, 22_050, 2.0, 2);
        let (samples, rate) = decode_mono(&file.0, 60.0).unwrap();
        assert_eq!(rate, 22_050);
        assert_eq!(samples.len(), 44_100);
        assert!(samples.iter().any(|s| s.abs() > 0.1));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn only_the_first_seconds_are_decoded() {
        let file = TempWav::new("cap");
        write_clicks(&file, 120.0, 8_000, 5.0, 1);
        let (samples, rate) = decode_mono(&file.0, 2.0).unwrap();
        assert_eq!(rate, 8_000);
        assert_eq!(samples.len(), 16_000);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn other_formats_decode_with_symphonia() {
        let (samples, rate) = decode_mono(&fixture("t.flac"), 60.0).unwrap();
        assert_eq!(rate, 8_000);
        assert!(
            (7_900..=8_100).contains(&samples.len()),
            "{}",
            samples.len()
        );
    }

    #[test]
    fn missing_files_are_an_error() {
        assert!(decode_mono(&fixture("gibt-es-nicht.wav"), 60.0).is_err());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_detector_finds_the_tempo_of_a_wav_file() {
        let file = TempWav::new("detect");
        write_clicks(&file, 128.0, 44_100, 9.0, 2);
        let bpm = AnalysisDetector.detect(&file.0).unwrap();
        assert!((bpm - 128.0).abs() <= 1.0, "{bpm}");
    }

    #[test]
    fn the_detector_reports_short_files_as_without_tempo() {
        assert!(AnalysisDetector.detect(&fixture("t.flac")).is_err());
    }
}
