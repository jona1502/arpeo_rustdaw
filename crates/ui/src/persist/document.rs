//! Das [`ProjectDocument`] aus dem Stand der Oberfläche bauen und zurück.

use std::collections::BTreeSet;

use rustdaw_model::{
    AssetEntry, InsertValues, PluginState, Project, ProjectDocument, Slot, Tick, TrackId,
};

use crate::fx_params::FxKind;
use crate::fx_values::{FxValues, defaults};
use crate::popup::effect_logic::{InsertOwner, Key};
use crate::song::freeze::FrozenTracks;
use crate::song::import::{AssetInfo, AssetTable, Probed, length_in_ticks, project_assets};
use crate::tune_melody::Leads;

/// Die Plätze einer Kette mit einem eingebauten Effekt.
fn chain_effects(slots: &[Slot]) -> impl Iterator<Item = (usize, &str, FxKind)> {
    slots.iter().enumerate().filter_map(|(slot, s)| match s {
        Slot::Plugin { name, .. } => FxKind::from_name(name).map(|k| (slot, name.as_str(), k)),
        _ => None,
    })
}

/// Alle Plätze mit einem eingebauten Effekt, zuerst der Master, dann die Spuren.
pub fn effect_slots(project: &Project) -> Vec<(Key, FxKind)> {
    let master = chain_effects(&project.master_inserts)
        .map(|(slot, _, kind)| ((InsertOwner::Master, slot), kind));
    let tracks = project.tracks.iter().flat_map(|t| {
        chain_effects(&t.inserts)
            .map(move |(slot, _, kind)| ((InsertOwner::Track(t.id), slot), kind))
    });
    master.chain(tracks).collect()
}

/// Die Reglerwerte, die vom Standard abweichen, in fester Reihenfolge.
pub fn insert_values(project: &Project, values: &FxValues) -> Vec<InsertValues> {
    let chain = |track: Option<TrackId>, slots: &[Slot], out: &mut Vec<InsertValues>| {
        let owner = track.map_or(InsertOwner::Master, InsertOwner::Track);
        for (slot, name, kind) in chain_effects(slots) {
            let current = values.values((owner, slot), kind);
            if current != defaults(kind) {
                out.push(InsertValues {
                    track,
                    slot: slot as u8,
                    effect: name.to_owned(),
                    values: current,
                });
            }
        }
    };
    let mut out = Vec::new();
    chain(None, &project.master_inserts, &mut out);
    for t in &project.tracks {
        chain(Some(t.id), &t.inserts, &mut out);
    }
    out
}

/// Die Reglerwerte aus der Datei als Zustand der Oberfläche. Werte, deren Effekt nicht mehr im
/// Platz liegt, fallen weg.
pub fn fx_values(project: &Project, inserts: &[InsertValues]) -> FxValues {
    let slots = effect_slots(project);
    let mut out = FxValues::default();
    for stored in inserts {
        let owner = stored.track.map_or(InsertOwner::Master, InsertOwner::Track);
        let key = (owner, usize::from(stored.slot));
        let kind = FxKind::from_name(&stored.effect);
        let Some((_, kind)) = slots
            .iter()
            .find(|(k, found)| *k == key && Some(*found) == kind)
        else {
            continue;
        };
        for (index, value) in stored.values.iter().enumerate() {
            out.set(key, *kind, index, *value);
        }
    }
    out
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
    /// Zustände der Plugins, auch solcher, die nur noch Rückgängig kennt.
    pub plugins: Vec<PluginState>,
    /// Eingefrorene Spuren.
    pub frozen: &'a FrozenTracks,
    /// Schleifenbereich der Zeitleiste.
    pub loop_range: Option<(Tick, Tick)>,
}

/// Baut den Inhalt der Projektdatei.
pub fn build(parts: &Parts<'_>) -> ProjectDocument {
    let mut project = parts.project.clone();
    // Nur bei Abweichung: das gelesene Tempo ist genauer als das der Transportleiste.
    if project.tempo_map.tempo_at(Tick::ZERO) as f32 != parts.bpm {
        project
            .tempo_map
            .set_tempo(Tick::ZERO, f64::from(parts.bpm));
    }
    project.loop_range = parts.loop_range;
    let mut frozen = parts.frozen.clone();
    frozen.set_leads(Leads::read(&project, parts.values));
    frozen.write_to(&mut project, parts.bpm);
    let mut used = BTreeSet::new();
    project_assets(&project, &mut used);
    let assets = used
        .into_iter()
        .filter_map(|id| {
            let path = parts.assets.get(id)?.path.clone();
            Some(AssetEntry { id, path })
        })
        .collect();
    ProjectDocument {
        inserts: insert_values(&project, parts.values),
        master_volume_db: parts.master_volume_db,
        assets,
        beat: Vec::new(),
        plugins: plugin_states(&project, &parts.plugins),
        project,
    }
}

/// Die Zustände der Plugins, die im Projekt stecken, in fester Reihenfolge.
fn plugin_states(project: &Project, known: &[PluginState]) -> Vec<PluginState> {
    let tracks = project.tracks.iter().flat_map(|t| &t.inserts);
    let used: BTreeSet<u64> = tracks
        .chain(&project.master_inserts)
        .filter_map(|s| s.external().map(|p| p.instance))
        .collect();
    let mut states: Vec<PluginState> = known
        .iter()
        .filter(|s| used.contains(&s.instance))
        .cloned()
        .collect();
    states.sort_by_key(|s| s.instance);
    states
}

/// Die Tabelle der Dateien zu einem gelesenen Inhalt. `probed` sind die Angaben der Leseschicht.
/// Eine Datei, die fehlt oder sich nicht lesen lässt, behält ihren Eintrag ohne Länge: ihre
/// Clips bleiben stumm im Projekt, der Pfad geht beim Speichern nicht verloren.
pub fn asset_table(document: &ProjectDocument, probed: Vec<Probed>) -> AssetTable {
    let entries = document.assets.iter().map(|entry| {
        let info = probed
            .iter()
            .find(|p| p.path == entry.path)
            .and_then(|p| p.result.as_ref().ok());
        let seconds = info.map_or(0.0, |i| i.duration_seconds);
        let asset = AssetInfo {
            path: entry.path.clone(),
            duration_seconds: seconds,
            nominal_ticks: length_in_ticks(&document.project, Tick::ZERO, seconds),
            peaks: info.map_or_else(Vec::new, |i| i.peaks.clone()),
            detail: info.and_then(|i| i.detail.clone()),
        };
        (entry.id, asset)
    });
    AssetTable::restore(entries, document.next_asset_id())
}

/// Ob sich seit `saved` etwas geändert hat. Der Name zählt nicht, er folgt der Datei.
pub fn changed(saved: &ProjectDocument, now: &ProjectDocument) -> bool {
    if saved.assets != now.assets
        || saved.inserts != now.inserts
        || saved.plugins != now.plugins
        || saved.beat != now.beat
        || saved.master_volume_db != now.master_volume_db
    {
        return true;
    }
    if saved.project.name == now.project.name {
        return saved.project != now.project;
    }
    let mut renamed = saved.project.clone();
    renamed.name.clone_from(&now.project.name);
    renamed != now.project
}

#[cfg(test)]
mod tests;
