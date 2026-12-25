//! Tempo Erkennung für importierte Audio Dateien, ohne gpui.
//!
//! Das Trait [`TempoDetector`] setzt die app um (Dekodieren und Analyse), `ui` greift nie selbst
//! auf Dateien zu, so wie bei [`crate::song::import::AudioProbe`]. Die Shell ruft es aus einem
//! Hintergrund Task und setzt das Ergebnis als Tempo Edit.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rustdaw_model::ClipId;

use crate::transport::bpm_label;

/// Lage der Schläge einer Audio Datei bei einem Tempo, das Ergebnis von
/// [`TempoDetector::beats`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeatInfo {
    /// Zeit des ersten Taktanfangs in Sekunden ab Dateianfang.
    pub first_downbeat: f64,
    /// Zeit des ersten hörbaren Signals in Sekunden ab Dateianfang.
    pub first_audible: f64,
    /// Länge eines Takts in Sekunden.
    pub bar_seconds: f64,
    /// Wie sicher die Schläge sitzen, in `0..=1`.
    pub confidence: f32,
    /// Wie klar die Zählzeit 1 gewählt ist, in `0..=1`.
    pub downbeat_confidence: f32,
}

/// Erkennt das Tempo einer Audio Datei. Der Aufruf darf lange blockieren, die Oberfläche ruft
/// ihn nur aus einem Hintergrund Task.
pub trait TempoDetector: Send + Sync {
    /// Das Tempo der Datei in BPM, oder der Grund, warum es keins gibt.
    fn detect(&self, path: &Path) -> Result<f64, String>;

    /// Der Grundton eines einzelnen Klangs als MIDI Note mit Nachkommastellen (ADR 0077), oder der
    /// Grund, warum es keinen gibt. Vorgabe: keine Erkennung angeschlossen.
    fn root_note(&self, _path: &Path) -> Result<f32, String> {
        Err("keine Tonhöhen Erkennung angeschlossen".to_string())
    }

    /// Die Schläge der Datei bei `bpm` mit `beats_per_bar` Schlägen im Takt. Vorgabe: keine
    /// Takt Erkennung angeschlossen.
    fn beats(&self, _path: &Path, _bpm: f64, _beats_per_bar: u32) -> Result<BeatInfo, String> {
        Err("keine Takt Erkennung angeschlossen".to_string())
    }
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
        Ok(self.0)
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

/// Tempo, Datei und Schläge der ersten Datei mit Tempo.
#[derive(Clone, Debug, PartialEq)]
pub struct Detected {
    /// Das erkannte Tempo in BPM.
    pub bpm: f64,
    /// Dateiname (mit Endung).
    pub name: String,
    /// Pfad der Datei.
    pub path: PathBuf,
    /// Die Schläge bei diesem Tempo, `None` ohne Takt Erkennung oder bei Stille.
    pub beats: Option<BeatInfo>,
}

/// Wie [`detect_first`], dazu der Pfad der Datei und ihre Schläge bei dem erkannten Tempo.
pub fn detect_with_beats(
    detector: &dyn TempoDetector,
    paths: &[PathBuf],
    beats_per_bar: u32,
) -> Option<Detected> {
    paths.iter().find_map(|path| {
        let bpm = detector.detect(path).ok()?;
        let name = file_names(std::slice::from_ref(path)).pop()?;
        let beats = detector.beats(path, bpm, beats_per_bar).ok();
        Some(Detected {
            bpm,
            name,
            path: path.clone(),
            beats,
        })
    })
}

/// Die Schläge eines Clips für die Ausrichtung, dazu das eigene Tempo seiner Datei.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipBeats {
    /// Der Clip.
    pub clip: ClipId,
    /// Schläge der Datei beim gefragten Tempo, `None` ohne Ergebnis.
    pub beats: Option<BeatInfo>,
    /// Tempo der Datei selbst, `None` ohne Ergebnis.
    pub own_bpm: Option<f64>,
}

/// Fragt für jeden Clip in `targets` (Clip und Datei) die Schläge bei `bpm` und das eigene Tempo
/// der Datei, jede Datei nur einmal. `known` ist eine Datei, die schon ausgewertet ist (Pfad,
/// Tempo, Schläge), sie wird nicht noch einmal gefragt.
pub fn beats_for_clips(
    detector: &dyn TempoDetector,
    targets: &[(ClipId, PathBuf)],
    bpm: f64,
    beats_per_bar: u32,
    known: Option<(&Path, f64, Option<BeatInfo>)>,
) -> Vec<ClipBeats> {
    let mut seen: HashMap<&Path, (Option<BeatInfo>, Option<f64>)> = HashMap::new();
    if let Some((path, own, beats)) = known {
        seen.insert(path, (beats, Some(own)));
    }
    targets
        .iter()
        .map(|(clip, path)| {
            let (beats, own_bpm) = *seen.entry(path.as_path()).or_insert_with(|| {
                (
                    detector.beats(path, bpm, beats_per_bar).ok(),
                    detector.detect(path).ok(),
                )
            });
            ClipBeats {
                clip: *clip,
                beats,
                own_bpm,
            }
        })
        .collect()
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

    /// Wie `Fixed`, dazu Schläge bei einem Tempo (merkt sich Tempo und Takt).
    struct WithBeats {
        asked: std::sync::Mutex<Vec<(String, f64, u32)>>,
    }

    impl TempoDetector for WithBeats {
        fn detect(&self, path: &Path) -> Result<f64, String> {
            Fixed {
                calls: AtomicUsize::new(0),
            }
            .detect(path)
        }

        fn beats(&self, path: &Path, bpm: f64, beats_per_bar: u32) -> Result<BeatInfo, String> {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            self.asked.lock().unwrap().push((name, bpm, beats_per_bar));
            Ok(BeatInfo {
                first_downbeat: 0.4,
                first_audible: 0.4,
                bar_seconds: 2.0,
                confidence: 0.9,
                downbeat_confidence: 0.8,
            })
        }
    }

    #[test]
    fn the_beats_come_from_the_first_file_with_a_tempo_at_that_tempo() {
        let detector = WithBeats {
            asked: Default::default(),
        };
        let found = detect_with_beats(&detector, &paths(&["noise.wav", "kick.wav", "pad.wav"]), 3)
            .expect("found");
        assert_eq!(found.bpm, 128.0);
        assert_eq!(found.name, "kick.wav");
        assert_eq!(found.path, PathBuf::from("/m/kick.wav"));
        assert_eq!(found.beats.map(|b| b.first_downbeat), Some(0.4));
        assert_eq!(
            *detector.asked.lock().unwrap(),
            vec![("kick.wav".to_string(), 128.0, 3)]
        );
    }

    #[test]
    fn a_detector_without_beats_still_gives_the_tempo() {
        let detector = Fixed {
            calls: AtomicUsize::new(0),
        };
        let found = detect_with_beats(&detector, &paths(&["kick.wav"]), 4).expect("found");
        assert_eq!((found.bpm, found.beats), (128.0, None));
        assert_eq!(detect_with_beats(&detector, &paths(&["x.wav"]), 4), None);
    }

    #[test]
    fn beats_are_asked_once_per_file_and_a_known_file_is_reused() {
        let detector = WithBeats {
            asked: Default::default(),
        };
        let known = BeatInfo {
            first_downbeat: 0.1,
            first_audible: 0.1,
            bar_seconds: 2.0,
            confidence: 0.9,
            downbeat_confidence: 0.8,
        };
        let targets = [
            (ClipId(1), PathBuf::from("/m/pad.wav")),
            (ClipId(2), PathBuf::from("/m/pad.wav")),
            (ClipId(3), PathBuf::from("/m/kick.wav")),
            (ClipId(4), PathBuf::from("/m/noise.wav")),
        ];
        let out = beats_for_clips(
            &detector,
            &targets,
            128.0,
            4,
            Some((Path::new("/m/kick.wav"), 128.0, Some(known))),
        );
        assert_eq!(out.len(), 4);
        assert_eq!(out[0].own_bpm, Some(90.5));
        assert_eq!(
            out[1],
            ClipBeats {
                clip: ClipId(2),
                ..out[0]
            }
        );
        assert_eq!(out[2].beats, Some(known));
        assert_eq!(out[2].own_bpm, Some(128.0));
        assert_eq!(out[3].own_bpm, None, "no tempo for the noise file");
        let asked = detector.asked.lock().unwrap();
        let files: Vec<&str> = asked.iter().map(|a| a.0.as_str()).collect();
        assert_eq!(files, ["pad.wav", "noise.wav"]);
        assert!(asked.iter().all(|a| a.1 == 128.0 && a.2 == 4));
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
