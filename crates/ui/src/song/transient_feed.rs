//! Verbindet Projekt, Dateitabelle und Transienten Cache, ohne gpui: welche Dateien erkannt
//! werden müssen und wo die Einsätze der Clips auf der Zeitleiste liegen.

use std::collections::HashMap;

use rustdaw_model::{ClipContent, Project};

use crate::song::import::AssetTable;
use crate::timeline::transients::{AssetClock, TransientMap, clip_transient_ticks};
use crate::transients::{TransientCache, TransientKey};

/// Die Schlüssel aller Audio Dateien der Clips bei `sensitivity`, je Datei einer, in der
/// Reihenfolge des ersten Clips. Clips ohne Eintrag in `assets` (etwa im Demo Projekt) fehlen.
pub fn wanted_keys(project: &Project, assets: &AssetTable, sensitivity: f32) -> Vec<TransientKey> {
    let mut keys: Vec<TransientKey> = Vec::new();
    for clip in project.tracks.iter().flat_map(|t| &t.clips) {
        let ClipContent::Audio { asset, .. } = &clip.content else {
            continue;
        };
        let Some(info) = assets.get(*asset) else {
            continue;
        };
        let key = TransientKey::new(&info.path, sensitivity);
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

/// Einsätze aller Audio Clips auf der Zeitleiste aus den fertigen Ergebnissen in `cache`. Clips,
/// deren Ergebnis noch fehlt oder gescheitert ist, haben keine Einsätze.
pub fn build_map(
    project: &Project,
    assets: &AssetTable,
    cache: &TransientCache,
    sensitivity: f32,
) -> TransientMap {
    let mut by_clip = HashMap::new();
    for clip in project.tracks.iter().flat_map(|t| &t.clips) {
        let ClipContent::Audio { asset, .. } = &clip.content else {
            continue;
        };
        let Some(info) = assets.get(*asset) else {
            continue;
        };
        let Some(set) = cache.get(&TransientKey::new(&info.path, sensitivity)) else {
            continue;
        };
        let clock = AssetClock {
            duration_seconds: info.duration_seconds,
            nominal_ticks: info.nominal_ticks,
        };
        let ticks = clip_transient_ticks(project, clip, Some(clock), set.sample_rate, &set.frames);
        if !ticks.is_empty() {
            by_clip.insert(clip.id, ticks);
        }
    }
    TransientMap::from_clips(by_clip)
}

#[cfg(test)]
mod tests;
