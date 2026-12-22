//! Original Tempo eines Audio Clips (ADR 0041): was das Material ist und ob es folgt.

use serde::{Deserialize, Serialize};

use crate::time::{MAX_BPM, MIN_BPM};

/// Verfahren, mit dem ein folgender Clip gedehnt wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WarpQuality {
    /// Für Schlagzeug und Rhythmisches (WSOLA, ADR 0025).
    #[default]
    Beats,
    /// Für Töne und Flächen (Phase Vocoder, ADR 0033).
    Tonal,
}

/// Tempo Bezug eines Audio Clips. Ein Clip ohne (`None`) verhält sich wie bisher.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Warp {
    /// Tempo des Materials, zwischen [`MIN_BPM`] und [`MAX_BPM`].
    pub source_bpm: f64,
    /// Ob der Clip dem Projekt Tempo folgt (gedehnt wird), sonst nur Angabe.
    #[serde(default)]
    pub follow: bool,
    /// Verfahren beim Dehnen.
    #[serde(default)]
    pub quality: WarpQuality,
}

impl Warp {
    /// Tempo Bezug mit auf den erlaubten Bereich begrenztem `source_bpm`; `None`, wenn das
    /// Tempo keine endliche Zahl ist.
    #[must_use]
    pub fn new(source_bpm: f64, follow: bool, quality: WarpQuality) -> Option<Self> {
        source_bpm.is_finite().then(|| Self {
            source_bpm: source_bpm.clamp(MIN_BPM, MAX_BPM),
            follow,
            quality,
        })
    }
}
