//! Tempo Erkennung für importierte Audio Dateien, ohne gpui.
//!
//! Das Trait [`TempoDetector`] setzt die app um (Dekodieren und Analyse), `ui` greift nie selbst
//! auf Dateien zu, so wie bei [`crate::song::import::AudioProbe`]. Die Shell ruft es aus einem
//! Hintergrund Task und setzt das Ergebnis als Tempo Edit.

use std::path::{Path, PathBuf};

use crate::transport::bpm_label;

/// Erkennt das Tempo einer Audio Datei. Der Aufruf darf lange blockieren, die Oberfläche ruft
/// ihn nur aus einem Hintergrund Task.
pub trait TempoDetector: Send + Sync {
    /// Das Tempo der Datei in BPM, oder der Grund, warum es keins gibt.
    fn detect(&self, path: &Path) -> Result<f64, String>;
}

/// Erkennung, die nichts erkennt. Vorgabe, bis die app eine echte einspeist.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoDetector;

impl TempoDetector for NoDetector {
    fn detect(&self, _path: &Path) -> Result<f64, String> {
        Err("keine Tempo Erkennung angeschlossen".to_string())
    }
}

/// Erkennung mit festem Ergebnis für die Mock Engine: jede Datei hat dasselbe Tempo, ohne dass
/// eine Datei gelesen wird.
#[derive(Clone, Copy, Debug)]
pub struct FixedDetector(pub f64);

impl TempoDetector for FixedDetector {
    fn detect(&self, _path: &Path) -> Result<f64, String> {
        Err("noch nicht umgesetzt".to_string())
    }
}

/// Dateiname (mit Endung) jedes Pfads, für Meldungen und das Fenster der Frage.
pub fn file_names(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|p| {
            p.file_name()
                .map_or_else(|| p.to_string_lossy(), |f| f.to_string_lossy())
                .into_owned()
        })
        .collect()
}

/// Fragt der Reihe nach, bis eine Datei ein Tempo liefert. Gibt Tempo und Dateiname dieser Datei
/// zurück, `None` wenn keine eins hat.
pub fn detect_first(detector: &dyn TempoDetector, paths: &[PathBuf]) -> Option<(f64, String)> {
    paths.iter().find_map(|path| {
        let bpm = detector.detect(path).ok()?;
        let name = file_names(std::slice::from_ref(path)).pop()?;
        Some((bpm, name))
    })
}

/// Meldung der Titelleiste nach erfolgreicher Erkennung, etwa "Tempo erkannt: 128 BPM (kick.wav)".
pub fn detected_message(bpm: f64, name: &str) -> String {
    format!("Tempo erkannt: {} BPM ({name})", bpm_label(bpm as f32))
}

/// Meldung der Titelleiste, wenn keine Datei ein Tempo lieferte.
pub fn missing_message(names: &[String]) -> String {
    format!("Kein Tempo erkannt: {}", names.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Liefert je Dateiname ein festes Ergebnis und zählt die Aufrufe.
    struct Fixed {
        calls: AtomicUsize,
    }

    impl TempoDetector for Fixed {
        fn detect(&self, path: &Path) -> Result<f64, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            match path.file_name().and_then(|n| n.to_str()) {
                Some("kick.wav") => Ok(128.0),
                Some("pad.wav") => Ok(90.5),
                _ => Err("kein Tempo".to_string()),
            }
        }
    }

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(|n| PathBuf::from("/m").join(n)).collect()
    }

    #[test]
    fn file_names_keep_the_extension() {
        assert_eq!(
            file_names(&paths(&["kick.wav", "pad.mp3"])),
            vec!["kick.wav", "pad.mp3"]
        );
    }

    #[test]
    fn the_first_file_with_a_tempo_wins() {
        let detector = Fixed {
            calls: AtomicUsize::new(0),
        };
        let found = detect_first(&detector, &paths(&["noise.wav", "kick.wav", "pad.wav"]));
        assert_eq!(found, Some((128.0, "kick.wav".to_string())));
        assert_eq!(detector.calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn no_file_with_a_tempo_gives_none() {
        let detector = Fixed {
            calls: AtomicUsize::new(0),
        };
        assert_eq!(detect_first(&detector, &paths(&["a.wav", "b.wav"])), None);
        assert_eq!(detect_first(&detector, &[]), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_fixed_detector_gives_its_tempo_for_every_file() {
        let found = detect_first(&FixedDetector(128.0), &paths(&["a.wav", "b.wav"]));
        assert_eq!(found, Some((128.0, "a.wav".to_string())));
    }

    #[test]
    fn the_default_detector_finds_nothing() {
        assert_eq!(detect_first(&NoDetector, &paths(&["kick.wav"])), None);
    }

    #[test]
    fn messages_name_tempo_and_files() {
        assert_eq!(
            detected_message(128.0, "kick.wav"),
            "Tempo erkannt: 128 BPM (kick.wav)"
        );
        assert_eq!(
            detected_message(90.5, "pad.wav"),
            "Tempo erkannt: 90.5 BPM (pad.wav)"
        );
        assert_eq!(
            missing_message(&["kick.wav".to_string()]),
            "Kein Tempo erkannt: kick.wav"
        );
        assert_eq!(
            missing_message(&["a.wav".to_string(), "b.wav".to_string()]),
            "Kein Tempo erkannt: a.wav, b.wav"
        );
    }
}
