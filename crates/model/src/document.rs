//! Der Inhalt einer Projektdatei (ADR 0056): das [`Project`] und alles, was außerhalb davon zum
//! Song gehört und heute in der Oberfläche lebt (Datei Tabelle, Reglerwerte der Inserts,
//! Master Lautstärke). Reine Daten, Lesen und Schreiben macht `app`.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::clip::ClipContent;
use crate::id::{AssetId, TrackId};
use crate::project::Project;
use crate::serde_util::db;

/// Eine Audio Datei des Projekts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetEntry {
    /// Kennung, auf die die Clips zeigen.
    pub id: AssetId,
    /// Pfad der Datei, im Speicher immer absolut. In der Projektdatei steht er relativ zum
    /// Projekt Ordner, wenn die Datei darin liegt (ADR 0051).
    pub path: PathBuf,
}

/// Die Reglerwerte eines Insert Platzes (ADR 0017).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InsertValues {
    /// Spur mit dem Insert, `None` für den Master.
    #[serde(default)]
    pub track: Option<TrackId>,
    /// Insert Platz, 0 ist A.
    pub slot: u8,
    /// Name des Effekts, wie in `Slot::Plugin`. Passt er nicht mehr zum Platz, gelten die
    /// Werte nicht.
    #[serde(default)]
    pub effect: String,
    /// Werte in der Reihenfolge der Engine Parameter.
    #[serde(default)]
    pub values: Vec<f32>,
}

/// Alles, was eine Projektdatei enthält.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectDocument {
    /// Der Song.
    pub project: Project,
    /// Die Audio Dateien. Ein Clip darf auf eine Kennung ohne Eintrag zeigen (Demo Projekt,
    /// verlorene Datei), er bleibt dann stumm.
    pub assets: Vec<AssetEntry>,
    /// Reglerwerte der Inserts, nur Plätze mit eigenen Werten.
    pub inserts: Vec<InsertValues>,
    /// Master Lautstärke in dB, `f32::NEG_INFINITY` für stumm.
    #[serde(with = "db")]
    pub master_volume_db: f32,
}

impl ProjectDocument {
    /// Die erste freie [`AssetId`]: über allen Einträgen der Tabelle, allen Clips und Takes.
    #[must_use]
    pub fn next_asset_id(&self) -> AssetId {
        let clips = self
            .project
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .filter_map(|c| match c.content {
                ClipContent::Audio { asset, .. } => Some(asset),
                ClipContent::Midi { .. } => None,
            });
        let takes = self
            .project
            .tracks
            .iter()
            .flat_map(|t| &t.take_groups)
            .flat_map(|g| &g.takes)
            .map(|t| t.asset);
        let highest = clips
            .chain(takes)
            .chain(self.assets.iter().map(|a| a.id))
            .max();
        AssetId(highest.map_or(0, |a| a.0.saturating_add(1)))
    }
}
