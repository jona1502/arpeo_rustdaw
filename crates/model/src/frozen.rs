//! Eingefrorene Spur (ADR 0043): die gerenderte Datei und der Inhalt, aus dem sie entstand.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Zustand einer eingefrorenen Spur.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrozenTrack {
    /// Die gerenderte WAV Datei (32 Bit Float, Stereo, ab Tick 0 der Zeitleiste). In der
    /// Projektdatei relativ zum Projekt Ordner, wenn sie darin liegt.
    pub path: PathBuf,
    /// Hash des Inhalts beim Einfrieren. Passt er nicht mehr, läuft die Spur live.
    #[serde(default)]
    pub hash: u64,
    /// Tempo der Transportleiste beim Einfrieren. Die Datei hat feste Sekunden, bei einem
    /// anderen Tempo lägen die Clips der anderen Spuren woanders.
    #[serde(default)]
    pub bpm: f32,
    /// Länge der Datei in Frames.
    #[serde(default)]
    pub frames: u64,
    /// Abtastrate der Datei.
    #[serde(default)]
    pub sample_rate: u32,
}

impl FrozenTrack {
    /// Dauer der Datei in Sekunden.
    #[must_use]
    pub fn duration_seconds(&self) -> f64 {
        self.frames as f64 / f64::from(self.sample_rate.max(1))
    }
}
