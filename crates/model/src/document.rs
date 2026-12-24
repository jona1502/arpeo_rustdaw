//! Der Inhalt einer Projektdatei (ADR 0056): das [`Project`] und alles, was außerhalb davon zum
//! Song gehört und heute in der Oberfläche lebt (Datei Tabelle, Reglerwerte der Inserts,
//! Master Lautstärke). Reine Daten, Lesen und Schreiben macht `app`.

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::base64;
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

/// Der Zustand eines Plugins, undurchsichtige Bytes im Format des Plugins.
///
/// Kopien teilen sich den Speicher: die Oberfläche baut den Inhalt der Projektdatei oft, um
/// Änderungen zu erkennen, und ein Sampler kann viele Megabyte sichern. In der Datei steht er als
/// Base64 Text.
#[derive(Clone, Default, Eq)]
pub struct StateBlob(Arc<[u8]>);

impl StateBlob {
    /// Die Bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl From<Vec<u8>> for StateBlob {
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes.into())
    }
}

impl PartialEq for StateBlob {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl std::fmt::Debug for StateBlob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "StateBlob({} Bytes)", self.0.len())
    }
}

impl Serialize for StateBlob {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&base64::encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for StateBlob {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        base64::decode(&text)
            .map(Self::from)
            .ok_or_else(|| serde::de::Error::custom("kein gültiges Base64"))
    }
}

/// Der gesicherte Zustand einer Plugin Instanz.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginState {
    /// Kennung der Instanz, wie in [`crate::PluginRef::instance`].
    pub instance: u64,
    /// Der Zustand.
    pub state: StateBlob,
}

/// Die Steps einer Zeile der Beat Seite: die eine Schleife der Engine, solange es noch keine
/// Patterns gibt (ADR 0016).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BeatRow {
    /// Zeile im Step Grid. Kein [`crate::Track`] des Projekts, die Zeilen gehören der Engine.
    pub row: TrackId,
    /// Ein Eintrag je Sechzehntel, `true` klingt.
    #[serde(default)]
    pub steps: Vec<bool>,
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
    /// Zustände der Plugins, nur für Instanzen im Projekt.
    pub plugins: Vec<PluginState>,
    /// Das Pattern der Beat Seite, nur Zeilen mit einem Step. Alle anderen sind leer.
    pub beat: Vec<BeatRow>,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_without_a_beat_pattern_has_an_empty_one() {
        let old: ProjectDocument = serde_json::from_str("{}").expect("lesen");
        assert!(old.beat.is_empty());
        let doc = ProjectDocument {
            beat: vec![BeatRow {
                row: TrackId(2),
                steps: vec![true, false],
            }],
            ..old
        };
        let text = serde_json::to_string(&doc).expect("schreiben");
        assert!(
            text.contains(r#""beat":[{"row":2,"steps":[true,false]}]"#),
            "{text}"
        );
        assert_eq!(
            serde_json::from_str::<ProjectDocument>(&text).expect("lesen"),
            doc
        );
    }

    #[test]
    fn a_plugin_state_survives_the_file_as_base64() {
        let state = PluginState {
            instance: u64::MAX,
            state: vec![0, 255, 7, 8].into(),
        };
        let text = serde_json::to_string(&state).expect("schreiben");
        assert!(text.contains("\"AP8HCA==\""), "{text}");
        assert_eq!(
            serde_json::from_str::<PluginState>(&text).expect("lesen"),
            state
        );
        assert!(serde_json::from_str::<PluginState>("{\"instance\":1,\"state\":\"?\"}").is_err());
    }
}
