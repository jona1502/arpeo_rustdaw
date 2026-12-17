//! Transienten Erkennung für Audio Dateien, ohne gpui.
//!
//! Wie bei [`crate::tempo_detect`] setzt die app das Trait [`TransientDetector`] um (Dekodieren
//! und Analyse), `ui` greift nie selbst auf Dateien zu. Die Song Seite ruft es aus einem
//! Hintergrund Task und legt das Ergebnis im [`TransientCache`] ab, je Dateipfad und
//! Empfindlichkeitsstufe einmal.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Zahl der Stufen des Empfindlichkeitsreglers (0 bis einschließlich dieser Zahl).
pub const SENSITIVITY_STEPS: u8 = 20;
/// Stufe beim Einschalten: mittlere Empfindlichkeit.
pub const DEFAULT_STEP: u8 = 10;

/// Stufe der Empfindlichkeit `sensitivity` (0 bis 1, NaN gilt als Mitte), gerundet.
pub fn step_of(sensitivity: f32) -> u8 {
    if sensitivity.is_nan() {
        return DEFAULT_STEP;
    }
    (sensitivity.clamp(0.0, 1.0) * f32::from(SENSITIVITY_STEPS)).round() as u8
}

/// Empfindlichkeit (0 bis 1) der Stufe `step`, größere Stufen werden auf die letzte begrenzt.
pub fn sensitivity_of(step: u8) -> f32 {
    f32::from(step.min(SENSITIVITY_STEPS)) / f32::from(SENSITIVITY_STEPS)
}

/// Schlüssel im Cache: Datei und Empfindlichkeitsstufe. Ungefähr gleiche Empfindlichkeiten
/// teilen sich so ein Ergebnis.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TransientKey {
    /// Pfad der Audio Datei.
    pub path: PathBuf,
    /// Empfindlichkeitsstufe, siehe [`step_of`].
    pub step: u8,
}

impl TransientKey {
    /// Schlüssel für `path` bei `sensitivity`.
    pub fn new(path: &Path, sensitivity: f32) -> Self {
        Self {
            path: path.to_path_buf(),
            step: step_of(sensitivity),
        }
    }
}

/// Erkannte Einsätze einer Datei.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct TransientSet {
    /// Abtastrate der Datei, die Frames beziehen sich darauf.
    pub sample_rate: u32,
    /// Positionen der Einsätze in Frames ab Dateianfang, aufsteigend.
    pub frames: Vec<u64>,
}

/// Erkennt die Einsätze einer Audio Datei. Der Aufruf darf lange blockieren, die Oberfläche
/// ruft ihn nur aus einem Hintergrund Task.
pub trait TransientDetector: Send + Sync {
    /// Die Einsätze der Datei bei `sensitivity` (0 bis 1), oder der Grund, warum es keine gibt.
    fn detect(&self, path: &Path, sensitivity: f32) -> Result<TransientSet, String>;
}

/// Erkennung, die nichts erkennt. Vorgabe, bis die app eine echte einspeist.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoTransientDetector;

impl TransientDetector for NoTransientDetector {
    fn detect(&self, _path: &Path, _sensitivity: f32) -> Result<TransientSet, String> {
        Err("keine Transienten Erkennung angeschlossen".to_string())
    }
}

/// Zustand eines Eintrags im Cache.
#[derive(Clone, Debug)]
enum Entry {
    Pending,
    Ready(Arc<TransientSet>),
    Failed,
}

/// Ergebnisse der Erkennung je [`TransientKey`], dazu die laufenden und gescheiterten Aufträge,
/// damit nichts doppelt gerechnet wird.
#[derive(Debug, Default)]
pub struct TransientCache {
    entries: HashMap<TransientKey, Entry>,
}

impl TransientCache {
    /// Meldet einen Auftrag an. `true`, wenn der Aufrufer die Erkennung starten soll (der
    /// Schlüssel war unbekannt, er gilt danach als laufend), `false`, wenn es ihn schon gibt.
    pub fn request(&mut self, key: &TransientKey) -> bool {
        if self.entries.contains_key(key) {
            return false;
        }
        self.entries.insert(key.clone(), Entry::Pending);
        true
    }

    /// Legt das Ergebnis eines Auftrags ab. Ein Fehler merkt sich den Schlüssel als gescheitert
    /// (kein erneuter Versuch).
    pub fn finish(&mut self, key: &TransientKey, result: Result<TransientSet, String>) {
        let entry = match result {
            Ok(set) => Entry::Ready(Arc::new(set)),
            Err(_) => Entry::Failed,
        };
        self.entries.insert(key.clone(), entry);
    }

    /// Das fertige Ergebnis zu `key`.
    pub fn get(&self, key: &TransientKey) -> Option<Arc<TransientSet>> {
        match self.entries.get(key) {
            Some(Entry::Ready(set)) => Some(set.clone()),
            _ => None,
        }
    }

    /// Ob für `key` noch gerechnet wird.
    pub fn is_pending(&self, key: &TransientKey) -> bool {
        matches!(self.entries.get(key), Some(Entry::Pending))
    }
}

#[cfg(test)]
mod tests;
