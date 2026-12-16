//! Clips auf einer Spur: Audio Ausschnitte und MIDI Noten (nur zur Anzeige).

use crate::id::{AssetId, ClipId};
use crate::time::Tick;
use crate::track::Rgb;

/// Eine Note in einem MIDI Clip. Nur zur Anzeige, die Piano Roll gehört nicht zu v1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Note {
    /// Beginn relativ zum Anfang des Clips.
    pub start: Tick,
    /// Länge der Note.
    pub length: Tick,
    /// MIDI Tonhöhe, 0 bis 127 (60 ist c').
    pub pitch: u8,
    /// Anschlagstärke, 0 bis 127.
    pub velocity: u8,
}

/// Was ein Clip enthält.
#[derive(Debug, Clone, PartialEq)]
pub enum ClipContent {
    /// Ein Ausschnitt einer Audio Datei.
    Audio {
        /// Die Datei.
        asset: AssetId,
        /// Verstärkung des Clips in Dezibel.
        gain_db: f32,
    },
    /// Noten, nur zur Anzeige.
    Midi {
        /// Die Noten, Beginn relativ zum Clip.
        notes: Vec<Note>,
    },
}

/// Ein Clip auf der Zeitleiste einer Spur.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    /// Kennung, im ganzen Projekt eindeutig.
    pub id: ClipId,
    /// Beginn auf der Zeitleiste.
    pub start: Tick,
    /// Länge auf der Zeitleiste.
    pub length: Tick,
    /// Wie weit der Clip in sein Material hineinreicht, zum Beispiel nach einem Schnitt
    /// am Anfang.
    pub offset: Tick,
    /// Anzeigename.
    pub name: String,
    /// Eigene Farbe, sonst gilt die der Spur.
    pub color: Option<Rgb>,
    /// Audio oder Noten.
    pub content: ClipContent,
}

impl Clip {
    /// Das Ende auf der Zeitleiste (exklusiv), sättigt bei `u64::MAX`.
    #[must_use]
    pub fn end(&self) -> Tick {
        todo!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audio_clip(start: u64, length: u64) -> Clip {
        Clip {
            id: ClipId(1),
            start: Tick(start),
            length: Tick(length),
            offset: Tick::ZERO,
            name: "Take".to_string(),
            color: None,
            content: ClipContent::Audio {
                asset: AssetId(1),
                gain_db: 0.0,
            },
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn clip_end_is_start_plus_length() {
        assert_eq!(audio_clip(3840, 7680).end(), Tick(11_520));
        assert_eq!(audio_clip(0, 0).end(), Tick::ZERO);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn clip_end_saturates() {
        assert_eq!(audio_clip(u64::MAX - 1, 10).end(), Tick(u64::MAX));
    }
}
