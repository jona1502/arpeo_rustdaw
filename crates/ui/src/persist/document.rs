//! Das [`ProjectDocument`] aus dem Stand der Oberfläche bauen und zurück.

use std::collections::BTreeSet;

use rustdaw_model::{
    AssetEntry, InsertValues, Project, ProjectDocument, Slot, Tick, TrackId,
};

use crate::fx_params::FxKind;
use crate::fx_values::{FxValues, defaults};
use crate::popup::effect_logic::{InsertOwner, Key};
use crate::song::import::{AssetTable, project_assets};

/// Alle Plätze mit einem eingebauten Effekt, zuerst der Master, dann die Spuren.
pub fn effect_slots(project: &Project) -> Vec<(Key, FxKind)> {
    let _ = project;
    Vec::new()
}

/// Die Reglerwerte, die vom Standard abweichen, in fester Reihenfolge.
pub fn insert_values(project: &Project, values: &FxValues) -> Vec<InsertValues> {
    let _ = (project, values);
    Vec::new()
}

/// Die Reglerwerte aus der Datei als Zustand der Oberfläche. Werte, deren Effekt nicht mehr im
/// Platz liegt, fallen weg.
pub fn fx_values(project: &Project, inserts: &[InsertValues]) -> FxValues {
    let _ = (project, inserts);
    FxValues::default()
}

/// Was außerhalb des Projekts lebt und in die Datei gehört.
pub struct Parts<'a> {
    /// Das Projekt der Song Seite.
    pub project: &'a Project,
    /// Die Datei Tabelle.
    pub assets: &'a AssetTable,
    /// Reglerwerte der Inserts.
    pub values: &'a FxValues,
    /// Master Lautstärke in dB.
    pub master_volume_db: f32,
    /// Tempo der Transportleiste.
    pub bpm: f32,
    /// Schleifenbereich der Zeitleiste.
    pub loop_range: Option<(Tick, Tick)>,
}

/// Baut den Inhalt der Projektdatei.
pub fn build(parts: &Parts<'_>) -> ProjectDocument {
    let _ = parts;
    ProjectDocument::default()
}

/// Ob sich seit `saved` etwas geändert hat. Der Name zählt nicht, er folgt der Datei.
pub fn changed(saved: &ProjectDocument, now: &ProjectDocument) -> bool {
    let _ = (saved, now);
    false
}

#[cfg(test)]
mod tests;
