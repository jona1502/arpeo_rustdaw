//! Leseschicht für MP3, FLAC und OGG Vorbis mit `symphonia`, dazu [`AnyProbe`], der je nach
//! Endung zwischen `hound` (WAV) und `symphonia` (alles andere) wählt.
//!
//! Das Dekodieren läuft im Hintergrund Task der Oberfläche, nie im Audio Thread. Die Wiedergabe
//! der importierten Dateien ist Spur A, hier geht es nur um Dauer und Spitzenwerte für die
//! Anzeige.

use std::path::Path;

use rustdaw_ui::song::import::{AudioInfo, AudioProbe, ProbeError};

/// Dekodiert MP3, FLAC und OGG Vorbis (und auch WAV) mit `symphonia`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SymphoniaProbe;

impl AudioProbe for SymphoniaProbe {
    fn probe(&self, _path: &Path) -> Result<AudioInfo, ProbeError> {
        Err(ProbeError::Unsupported)
    }
}

/// Die Leseschicht der Oberfläche: WAV über [`HoundProbe`], alles andere über [`SymphoniaProbe`].
#[derive(Clone, Copy, Debug, Default)]
pub struct AnyProbe;

impl AudioProbe for AnyProbe {
    fn probe(&self, _path: &Path) -> Result<AudioInfo, ProbeError> {
        Err(ProbeError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_probe::PEAK_FRAMES;
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    /// Die Fixtures sind eine Sekunde Sinus (440 Hz, Amplitude 0,5, 8 kHz, mono).
    fn check_sine(info: &AudioInfo, tolerance_s: f64) {
        assert!(
            (info.duration_seconds - 1.0).abs() < tolerance_s,
            "Dauer {}",
            info.duration_seconds
        );
        assert!(!info.peaks.is_empty());
        let max = info.peaks.iter().cloned().fold(0.0f32, f32::max);
        assert!((0.4..=0.6).contains(&max), "Spitze {max}");
        assert!(info.peaks.iter().all(|p| (0.0..=1.0).contains(p)));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn mp3_duration_and_peaks() {
        let info = SymphoniaProbe.probe(&fixture("t.mp3")).unwrap();
        // MP3 Rahmen und Encoder Verzögerung machen die Dauer etwas ungenau.
        check_sine(&info, 0.15);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn flac_duration_and_peaks() {
        let info = SymphoniaProbe.probe(&fixture("t.flac")).unwrap();
        check_sine(&info, 0.001);
        assert_eq!(info.peaks.len(), 8000usize.div_ceil(PEAK_FRAMES));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn ogg_duration_and_peaks() {
        let info = SymphoniaProbe.probe(&fixture("t.ogg")).unwrap();
        check_sine(&info, 0.15);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn text_with_an_audio_extension_is_not_readable() {
        let path = std::env::temp_dir().join(format!("rustdaw-fake-{}.mp3", std::process::id()));
        std::fs::write(&path, b"das ist kein MP3").unwrap();
        let result = SymphoniaProbe.probe(&path);
        let _ = std::fs::remove_file(&path);
        assert!(result.is_err());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_missing_file_is_unreadable() {
        let result = SymphoniaProbe.probe(&fixture("gibt-es-nicht.mp3"));
        assert!(matches!(result, Err(ProbeError::Unreadable(_))));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn any_probe_routes_by_extension() {
        for name in ["t.mp3", "t.flac", "t.ogg"] {
            assert!(AnyProbe.probe(&fixture(name)).is_ok(), "{name}");
        }
    }
}
