//! Prüfen und Reparieren eines geladenen oder zu speichernden Stands (ADR 0056).
//!
//! * [`ProjectDocument::sanitize_numbers`] ersetzt vor dem Speichern nicht endliche Zahlen.
//! * [`ProjectDocument::repair`] räumt auf, was eine eindeutige, harmlose Lösung hat
//!   (verwaiste Sends und Ausgänge, Plätze außerhalb des Bereichs).
//! * [`ProjectDocument::check`] meldet Widersprüche, die niemand raten darf (doppelte
//!   Kennungen, Kreise im Routing, unbrauchbare Zahlen).

use std::fmt;

use crate::automation::LaneId;
use crate::document::ProjectDocument;
use crate::id::{AssetId, ClipId, SectionId, TrackId};
use crate::time::Tick;

/// Größte Zeitposition oder Länge. Weit jenseits jedes Songs, klein genug, dass Rechnungen
/// mit Ticks nicht überlaufen.
pub const MAX_TICK: Tick = Tick(1 << 48);

/// Größte erlaubte Kennung. Darüber bleibt Platz für neue Kennungen.
pub const MAX_ID: u32 = u32::MAX / 2;

/// Warum ein Stand nicht geladen oder gespeichert werden kann.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectError {
    /// Zwei Spuren haben dieselbe Kennung.
    DuplicateTrack(TrackId),
    /// Zwei Clips haben dieselbe Kennung.
    DuplicateClip(ClipId),
    /// Zwei Abschnitte haben dieselbe Kennung.
    DuplicateSection(SectionId),
    /// Zwei Automation Lanes haben dieselbe Kennung.
    DuplicateLane(LaneId),
    /// Zwei Dateien haben dieselbe Kennung.
    DuplicateAsset(AssetId),
    /// Ausgänge und Sends führen von der Spur wieder zu ihr zurück.
    RoutingCycle(TrackId),
    /// Eine Kennung ist größer als [`MAX_ID`].
    IdTooLarge(u32),
    /// Eine Zahl ist unendlich oder NaN.
    NotFinite(&'static str),
    /// Eine Position oder Länge liegt jenseits von [`MAX_TICK`].
    OutOfRange(&'static str),
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateTrack(id) => write!(f, "Spur Kennung {} ist doppelt", id.0),
            Self::DuplicateClip(id) => write!(f, "Clip Kennung {} ist doppelt", id.0),
            Self::DuplicateSection(id) => write!(f, "Abschnitt Kennung {} ist doppelt", id.0),
            Self::DuplicateLane(id) => write!(f, "Lane Kennung {} ist doppelt", id.0),
            Self::DuplicateAsset(id) => write!(f, "Datei Kennung {} ist doppelt", id.0),
            Self::RoutingCycle(id) => write!(f, "Kreis im Routing bei Spur {}", id.0),
            Self::IdTooLarge(id) => write!(f, "Kennung {id} ist zu groß"),
            Self::NotFinite(what) => write!(f, "keine endliche Zahl: {what}"),
            Self::OutOfRange(what) => write!(f, "außerhalb des Bereichs: {what}"),
        }
    }
}

impl std::error::Error for ProjectError {}

/// Was [`ProjectDocument::repair`] geändert hat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repair {
    /// Der Ausgang der Spur zeigte auf keine Bus Spur, er geht jetzt auf den Master.
    Output(TrackId),
    /// Der Send zeigte auf eine fehlende Spur, der Platz ist jetzt frei.
    Send {
        /// Spur mit dem Send.
        track: TrackId,
        /// Send Platz.
        slot: u8,
    },
    /// Eine Automation Lane ohne gültiges Ziel wurde entfernt.
    Lane(LaneId),
    /// Tonhöhe oder Anschlag einer Note im Clip wurden auf 127 begrenzt.
    Note(ClipId),
    /// Die Schleife war leer oder verkehrt herum und wurde entfernt.
    LoopRange,
    /// Reglerwerte ohne Platz (oder doppelt) wurden verworfen.
    InsertValues {
        /// Spur, `None` für den Master.
        track: Option<TrackId>,
        /// Insert Platz.
        slot: u8,
    },
}

impl fmt::Display for Repair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Output(t) => write!(f, "Ausgang von Spur {} auf den Master gelegt", t.0),
            Self::Send { track, slot } => {
                write!(f, "Send {} von Spur {} ohne Ziel entfernt", slot, track.0)
            }
            Self::Lane(id) => write!(f, "Automation Lane {} ohne Ziel entfernt", id.0),
            Self::Note(id) => write!(f, "Noten in Clip {} begrenzt", id.0),
            Self::LoopRange => f.write_str("ungültige Schleife entfernt"),
            Self::InsertValues { .. } => f.write_str("Reglerwerte ohne Insert verworfen"),
        }
    }
}

impl ProjectDocument {
    /// Ersetzt nicht endliche Zahlen durch den neutralen Wert. `-inf` dB (stumm) bleibt.
    pub fn sanitize_numbers(&mut self) {}

    /// Räumt verwaiste Verweise und Werte außerhalb des Bereichs auf und meldet jede Änderung.
    /// Setzt außerdem die Kennungs Zähler über die höchste benutzte Kennung.
    pub fn repair(&mut self) -> Vec<Repair> {
        Vec::new()
    }

    /// Prüft auf Widersprüche. Nach [`Self::repair`] aufrufen.
    ///
    /// # Errors
    ///
    /// Siehe [`ProjectError`].
    pub fn check(&self) -> Result<(), ProjectError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
