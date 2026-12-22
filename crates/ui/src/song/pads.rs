//! Scratch Pads in der Song Seite (ADR 0039, Schritt 5), ohne gpui.

use rustdaw_model::{PadId, Project, SectionId, Tick};

use crate::history::{Commands, Edit};

/// Stelle der Zeitleiste zur Stelle `engine` der Wiedergabe.
pub fn shown_tick(_project: &Project, engine: Tick) -> Tick {
    engine
}

/// Stelle der Wiedergabe zur Stelle `source` der Zeitleiste.
pub fn engine_tick(_project: &Project, _source: Tick) -> Option<Tick> {
    None
}

/// Eine Absicht aus der Pad Ansicht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PadRequest {
    /// Neues leeres Pad.
    Create,
    /// Pad umbenennen.
    Rename {
        /// Das Pad.
        pad: PadId,
        /// Neuer Name.
        name: String,
    },
    /// Pad löschen.
    Delete {
        /// Das Pad.
        pad: PadId,
    },
    /// Abschnitt hinten anhängen.
    Add {
        /// Das Pad.
        pad: PadId,
        /// Der Abschnitt.
        section: SectionId,
    },
    /// Eintrag entfernen.
    Remove {
        /// Das Pad.
        pad: PadId,
        /// Stelle des Eintrags.
        index: usize,
    },
    /// Eintrag um eine Stelle verschieben.
    Move {
        /// Das Pad.
        pad: PadId,
        /// Stelle des Eintrags.
        index: usize,
        /// Nach vorn statt nach hinten.
        up: bool,
    },
    /// Eine Wiederholung mehr oder weniger.
    Repeat {
        /// Das Pad.
        pad: PadId,
        /// Stelle des Eintrags.
        index: usize,
        /// Mehr statt weniger.
        more: bool,
    },
    /// Wählt, was spielt: ein Pad oder mit `None` das Arrangement.
    Activate(Option<PadId>),
    /// "Übernehmen": die Reihenfolge des Pads ins Arrangement schreiben.
    Apply {
        /// Das Pad.
        pad: PadId,
    },
}

impl PadRequest {
    /// Macht aus der Absicht einen Edit.
    pub fn into_edit(self, _project: &mut Project) -> Result<Option<PadEdit>, &'static str> {
        Ok(None)
    }
}

/// Grund, warum `request` jetzt nicht geht.
pub fn refusal(
    _request: &PadRequest,
    _active: Option<PadId>,
    _recording: bool,
) -> Option<&'static str> {
    None
}

/// Eine Änderung an den Pads als ein Undo Schritt.
#[derive(Clone, Debug, PartialEq)]
pub struct PadEdit;

impl Edit for PadEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn label(&self) -> String {
        String::new()
    }
}

#[cfg(test)]
mod tests;
