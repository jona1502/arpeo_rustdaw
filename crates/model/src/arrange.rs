//! Abschnitte verschieben, duplizieren und löschen (ADR 0039): alles, was auf der Zeitleiste
//! liegt, wandert mit (Clips, Take Gruppen, Automation, Akkorde, Tonarten, Marker und
//! Abschnitte darin). Die Tempo Karte und die Schleife bleiben.
//!
//! Neue Zeitleisten Daten müssen hier in [`Project::split_at`], `lift`, `remove_time`,
//! `insert_time` und `place` eingetragen werden, und in [`Timeline`].

use crate::automation::AutoLane;
use crate::chord::{ChordEvent, KeyChange};
use crate::clip::Clip;
use crate::id::{PadId, SectionId, TrackId};
use crate::marker::Markers;
use crate::pad::ScratchPad;
use crate::project::{Project, Section};
use crate::take::TakeGroup;
use crate::time::Tick;

#[cfg(test)]
mod tests;

/// Was am Ziel mit dem Vorhandenen geschieht.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveMode {
    /// Der Inhalt am Ziel wird ersetzt, die Stelle davor bleibt leer.
    Overwrite,
    /// Alles ab dem Ziel rückt weiter, beim Verschieben schließt sich die alte Stelle.
    Insert,
}

/// Die Zeitleisten Daten einer Spur.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackTimeline {
    /// Die Spur.
    pub id: TrackId,
    /// Ihre Clips.
    pub clips: Vec<Clip>,
    /// Ihre Take Gruppen.
    pub take_groups: Vec<TakeGroup>,
    /// Ihre Automation.
    pub lanes: Vec<AutoLane>,
}

/// Die Teile eines Projekts, die eine Abschnitts Bearbeitung ändern kann.
#[derive(Debug, Clone, PartialEq)]
pub struct Timeline {
    /// Nur die geänderten Spuren.
    pub tracks: Vec<TrackTimeline>,
    /// Automation des Masters.
    pub master_lanes: Vec<AutoLane>,
    /// Abschnitte.
    pub sections: Vec<Section>,
    /// Akkorde.
    pub chords: Vec<ChordEvent>,
    /// Tonart Wechsel.
    pub keys: Vec<KeyChange>,
    /// Marker.
    pub markers: Markers,
    /// Scratch Pads.
    pub pads: Vec<ScratchPad>,
    /// Gespieltes Pad.
    pub active_pad: Option<PadId>,
}

impl Timeline {
    #[allow(dead_code)]
    fn of(project: &Project) -> Self {
        Self {
            tracks: Vec::new(),
            master_lanes: project.master_lanes.clone(),
            sections: project.sections.clone(),
            chords: project.chords.clone(),
            keys: project.keys.clone(),
            markers: project.markers.clone(),
            pads: project.pads.clone(),
            active_pad: project.active_pad,
        }
    }

    fn write(&self, _project: &mut Project) {}
}

/// Eine ausgeführte Abschnitts Bearbeitung, für Undo und Redo.
#[derive(Debug, Clone, PartialEq)]
pub struct SectionMove {
    /// Stand davor.
    pub before: Timeline,
    /// Stand danach.
    pub after: Timeline,
}

impl SectionMove {
    /// Führt die Bearbeitung (erneut) aus.
    pub fn apply(&self, project: &mut Project) {
        self.after.write(project);
    }

    /// Nimmt sie zurück. Die Kennungs Zähler bleiben, damit keine Kennung zweimal vergeben wird.
    pub fn revert(&self, project: &mut Project) {
        self.before.write(project);
    }
}

impl Project {
    /// Der Abschnitt an der Stelle `tick`.
    #[must_use]
    pub fn section_at(&self, _tick: Tick) -> Option<&Section> {
        None
    }

    /// Verschiebt den Abschnitt samt Inhalt.
    pub fn move_section(
        &mut self,
        _id: SectionId,
        _to: Tick,
        _mode: MoveMode,
    ) -> Option<SectionMove> {
        None
    }

    /// Kopiert den Abschnitt samt Inhalt.
    pub fn duplicate_section(
        &mut self,
        _id: SectionId,
        _to: Tick,
        _mode: MoveMode,
    ) -> Option<SectionMove> {
        None
    }

    /// Löscht den Abschnitt samt Inhalt.
    pub fn delete_section(&mut self, _id: SectionId, _close_gap: bool) -> Option<SectionMove> {
        None
    }
}
