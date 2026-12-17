//! Verbindet Projekt, Dateitabelle und Transienten Cache, ohne gpui: welche Dateien erkannt
//! werden müssen und wo die Einsätze der Clips auf der Zeitleiste liegen.

use rustdaw_model::{ClipContent, Project};

use crate::song::import::AssetTable;
use crate::timeline::transients::{AssetClock, TransientMap};
use crate::transients::{TransientCache, TransientKey};

/// Die Schlüssel aller Audio Dateien der Clips bei `sensitivity`, je Datei einer, in der
/// Reihenfolge des ersten Clips. Clips ohne Eintrag in `assets` (etwa im Demo Projekt) fehlen.
pub fn wanted_keys(project: &Project, assets: &AssetTable, sensitivity: f32) -> Vec<TransientKey> {
    let _ = (project, assets, sensitivity);
    todo!()
}

/// Einsätze aller Audio Clips auf der Zeitleiste aus den fertigen Ergebnissen in `cache`. Clips,
/// deren Ergebnis noch fehlt oder gescheitert ist, haben keine Einsätze.
pub fn build_map(
    project: &Project,
    assets: &AssetTable,
    cache: &TransientCache,
    sensitivity: f32,
) -> TransientMap {
    let _ = (project, assets, cache, sensitivity);
    todo!()
}

/// Angaben zur Datei für die Abbildung der Einsätze.
pub fn clock_of(duration_seconds: f64, nominal_ticks: rustdaw_model::Tick) -> AssetClock {
    AssetClock {
        duration_seconds,
        nominal_ticks,
    }
}

#[allow(dead_code)]
fn is_audio(content: &ClipContent) -> bool {
    matches!(content, ClipContent::Audio { .. })
}

#[cfg(test)]
mod tests;
