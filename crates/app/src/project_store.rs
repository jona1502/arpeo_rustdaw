//! [`ProjectStore`] der Oberfläche über Dateien: Projekt Ordner nach ADR 0051, Projektdatei nach
//! ADR 0056. Läuft in Hintergrund Tasks der Oberfläche, nie im Audio Thread.
//!
//! Beim Speichern kommen zuerst die Audiodateien in den neuen Ordner ([`crate::project_move`]),
//! dann wird die Projektdatei atomar geschrieben. Scheitert etwas, werden die neuen Ziele wieder
//! entfernt, die Quellen und die alte Projektdatei sind unberührt.

use std::path::{Path, PathBuf};

use rustdaw_model::ProjectDocument;
use rustdaw_ui::persist::{Moved, Opened, ProjectStore, Release, SaveRequest, Saved, Target};

use crate::project_dirs::CurrentProject;

/// Speichern und Öffnen über das Dateisystem.
#[derive(Clone, Debug)]
pub struct FileStore {
    current: CurrentProject,
}

impl FileStore {
    /// Store, der den Ordner `current` des laufenden Projekts führt.
    pub fn new(current: CurrentProject) -> Self {
        Self { current }
    }
}

impl ProjectStore for FileStore {
    fn folder(&self) -> PathBuf {
        PathBuf::from(".")
    }

    fn target(&self, chosen: &Path, current: Option<&Path>) -> Result<Target, String> {
        let _ = (chosen, current);
        Err("noch nicht gebaut".to_owned())
    }

    fn save(&self, request: &SaveRequest) -> Result<Saved, String> {
        let _ = request;
        Err("noch nicht gebaut".to_owned())
    }

    fn release(&self, release: &Release) {
        let _ = release;
    }

    fn load(&self, chosen: &Path) -> Result<Opened, String> {
        let _ = chosen;
        Err("noch nicht gebaut".to_owned())
    }

    fn adopt(&self, file: &Path) {
        let _ = file;
    }

    fn start_new(&self) {}
}

#[cfg(test)]
mod tests;
