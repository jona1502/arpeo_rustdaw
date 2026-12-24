//! Eingebautes Instrument einer MIDI Spur (ADR 0077).

use serde::{Deserialize, Deserializer, Serialize, de::IgnoredAny};

/// Art des eingebauten Instruments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstrumentKind {
    /// Subtraktiver Synth.
    #[default]
    Synth,
    /// Eine Art aus einer neueren Fassung. [`crate::ProjectDocument::repair`] entfernt sie, die
    /// Spur klingt dann mit der Vorgabe.
    Unknown,
}

impl<'de> Deserialize<'de> for InstrumentKind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Name(String),
            Other(IgnoredAny),
        }
        Ok(match Raw::deserialize(deserializer)? {
            Raw::Name(name) if name == "synth" => Self::Synth,
            Raw::Name(_) | Raw::Other(_) => Self::Unknown,
        })
    }
}

/// Art und Reglerwerte des eingebauten Instruments einer Spur.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Instrument {
    /// Welches Instrument spielt.
    #[serde(default)]
    pub kind: InstrumentKind,
    /// Werte in der Reihenfolge seiner Reglertabelle. Fehlen hinten welche, gilt ihre Vorgabe.
    #[serde(default)]
    pub values: Vec<f32>,
}

#[cfg(test)]
mod tests;
