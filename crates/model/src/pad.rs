//! Scratch Pad (ADR 0039): eine Reihenfolge von Abschnitten des Hauptarrangements, ohne Kopie
//! von Clips oder Dateien.

use serde::{Deserialize, Serialize};

use crate::id::{PadId, SectionId};
use crate::project::Project;

fn once() -> u16 {
    1
}

/// Ein Eintrag eines Pads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PadItem {
    /// Der Abschnitt im Hauptarrangement.
    pub section: SectionId,
    /// Wie oft hintereinander, mindestens 1.
    #[serde(default = "once")]
    pub repeat: u16,
}

/// Eine alternative Reihenfolge der Abschnitte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScratchPad {
    /// Kennung, im Projekt eindeutig.
    pub id: PadId,
    /// Anzeigename.
    #[serde(default)]
    pub name: String,
    /// Die Abschnitte in Spielreihenfolge.
    #[serde(default)]
    pub items: Vec<PadItem>,
}

impl Project {
    /// Das Pad mit dieser Kennung.
    #[must_use]
    pub fn pad(&self, id: PadId) -> Option<&ScratchPad> {
        self.pads.iter().find(|p| p.id == id)
    }
}
