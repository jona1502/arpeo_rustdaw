//! Die Anbindung an die Oberfläche: lädt alle Dateien des Songs in den Speicher, rendert Mix und
//! Stems in eigenen Engines und schreibt sie (ADR 0054).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use rustdaw_model::{ClipContent, Project, Slot};
use rustdaw_ui::song::export::{
    ExportDepth, ExportProgress, ExportRange, ExportRequest, ExportSettings, Exporter, SAMPLE_RATES,
};

use super::files::sanitize_name;
use super::render::{ExportJob, Length, render};
use crate::clip_loader::{ClipLoader, DEFAULT_WORKERS, LoadState};
use crate::plan_build::AssetTiming;
use crate::project_dirs::{session_bounced_dir, timestamp_name};
use crate::stretch_file::engine_rate;

/// So lange wartet der Export höchstens auf das Laden der Dateien.
const LOAD_TIMEOUT: Duration = Duration::from_secs(600);
/// So oft schaut das Warten nach einem Abbruch.
const LOAD_POLL: Duration = Duration::from_millis(50);
/// Längster Grundname in Bytes.
const NAME_BYTES: usize = 120;

/// Export der Oberfläche.
#[derive(Clone, Debug)]
pub struct FileExporter {
    /// Vorschlag für den Zielordner.
    dir: Option<PathBuf>,
}

impl FileExporter {
    /// Export mit dem Zielordner `dir` als Vorschlag.
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self { dir }
    }

    /// `Bounced Files` der Sitzung (ADR 0051), ohne Sitzung `~/.local/share/arpeo/bounced`.
    pub fn for_user() -> Self {
        let fallback = || {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|h| h.is_absolute())
                .map(|h| h.join(".local/share/arpeo/bounced"))
        };
        Self::new(session_bounced_dir().or_else(fallback))
    }
}

impl Exporter for FileExporter {
    fn default_dir(&self) -> Option<PathBuf> {
        self.dir.clone()
    }

    fn default_rate(&self) -> u32 {
        engine_rate()
            .filter(|r| SAMPLE_RATES.contains(r))
            .unwrap_or(SAMPLE_RATES[1])
    }

    fn default_name(&self, project: &str) -> String {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        // Nur das Datum, die Uhrzeit braucht es nicht: gleiche Namen bekommen eine Nummer.
        let date = timestamp_name(secs);
        let date = date.split('_').next().unwrap_or_default();
        format!("{} {date}", sanitize_name(project, NAME_BYTES))
    }

    fn export(
        &self,
        request: &ExportRequest,
        progress: &ExportProgress,
    ) -> Result<Vec<PathBuf>, String> {
        let _ = (request, progress);
        Err("noch nicht umgesetzt".to_owned())
    }
}

/// Alle Dateien der Audio Clips ganz im Speicher, auf die Rate des Exports. Ein Strom braucht
/// den Lese Thread und hat beim schnellen Rendern Lücken.
fn load(request: &ExportRequest, progress: &ExportProgress) -> Result<ClipLoader, String> {
    let mut loader = ClipLoader::new(request.settings.sample_rate, DEFAULT_WORKERS)
        .map_err(|e| e.to_string())?;
    loader.set_stream_threshold(f64::INFINITY);
    for asset in used_assets(&request.project) {
        // Ohne Datei bleibt der Clip still, wie live.
        if let Some(source) = request.assets.iter().find(|a| a.id == asset) {
            loader.request(asset, &source.path);
        }
    }
    let begin = Instant::now();
    loop {
        if progress.is_cancelled() {
            return Err("Abgebrochen".to_owned());
        }
        loader.wait_idle(LOAD_POLL);
        let mut waiting = false;
        for (asset, state) in loader.states() {
            match state {
                LoadState::Failed(why) => {
                    let path = request
                        .assets
                        .iter()
                        .find(|a| a.id == asset)
                        .map(|a| a.path.display().to_string())
                        .unwrap_or_default();
                    return Err(format!("Datei {path} nicht lesbar: {why}"));
                }
                s if !s.is_ready() => waiting = true,
                _ => {}
            }
        }
        if !waiting {
            return Ok(loader);
        }
        if begin.elapsed() > LOAD_TIMEOUT {
            return Err("Dateien laden zu lange".to_owned());
        }
    }
}

fn used_assets(project: &Project) -> std::collections::BTreeSet<rustdaw_model::AssetId> {
    project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .filter_map(|c| match c.content {
            ClipContent::Audio { asset, .. } => Some(asset),
            ClipContent::Midi { .. } => None,
        })
        .collect()
}

#[cfg(test)]
#[path = "port_tests.rs"]
mod tests;
