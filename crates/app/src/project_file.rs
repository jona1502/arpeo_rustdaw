//! Projektdatei lesen und schreiben (ADR 0051 Schritt 2, ADR 0056).
//!
//! Eine Projektdatei ist JSON mit `format`, `version` und den Feldern von [`ProjectDocument`].
//! Pfade von Dateien im Projekt Ordner stehen relativ darin, andere absolut. Läuft nie im
//! Audio Thread.

use std::fmt;
use std::io;
use std::path::Path;

use rustdaw_model::{ProjectDocument, ProjectError, Repair};
use serde_json::Value;

/// Kennzeichen im Feld `format`.
pub const FORMAT: &str = "arpeo-project";
/// Version, die dieses Programm schreibt.
pub const VERSION: u32 = 1;
/// Endung der Projektdatei.
pub const EXTENSION: &str = "rustdaw";
/// Größte Projektdatei, die gelesen wird.
pub const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// Ein Schritt, der einen Stand der Version `i + 1` in die Version `i + 2` überführt.
pub type Migration = fn(&mut Value) -> Result<(), String>;

/// Die Schritte bis [`VERSION`], in Version 1 noch keiner.
#[allow(dead_code)]
const MIGRATIONS: &[Migration] = &[];

/// Warum eine Projektdatei nicht gelesen oder geschrieben werden konnte.
#[derive(Debug)]
pub enum ProjectFileError {
    /// Lesen oder Schreiben ging nicht.
    Io(io::Error),
    /// Die Datei ist größer als [`MAX_BYTES`].
    TooLarge,
    /// Die Datei ist keine Projektdatei.
    NotAProject,
    /// Die Datei stammt aus einer neueren Version des Programms.
    Newer {
        /// Version der Datei.
        found: u64,
        /// Neueste lesbare Version.
        supported: u32,
    },
    /// Die Datei ist beschädigt.
    Damaged(String),
    /// Der Inhalt widerspricht sich.
    Invalid(ProjectError),
}

impl fmt::Display for ProjectFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "Projektdatei: {e}"),
            Self::TooLarge => f.write_str("Die Projektdatei ist zu groß"),
            Self::NotAProject => f.write_str("Das ist keine Projektdatei von Arpeo"),
            Self::Newer { found, supported } => write!(
                f,
                "Das Projekt stammt aus einer neueren Version von Arpeo (Format {found}, \
                 lesbar bis {supported}). Bitte Arpeo aktualisieren."
            ),
            Self::Damaged(why) => write!(f, "Die Projektdatei ist beschädigt: {why}"),
            Self::Invalid(e) => write!(f, "Die Projektdatei ist ungültig: {e}"),
        }
    }
}

impl std::error::Error for ProjectFileError {}

impl From<io::Error> for ProjectFileError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// Ein gelesenes Projekt.
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    /// Der Inhalt, Pfade absolut.
    pub document: ProjectDocument,
    /// Was beim Lesen aufgeräumt werden musste, für eine Meldung an den Nutzer.
    pub repairs: Vec<Repair>,
}

/// Der Text der Projektdatei für den Projekt Ordner `root`.
pub fn encode(_document: &ProjectDocument, _root: &Path) -> Result<String, ProjectFileError> {
    Err(ProjectFileError::NotAProject)
}

/// Liest den Inhalt einer Projektdatei aus dem Ordner `root`.
pub fn decode(_bytes: &[u8], _root: &Path) -> Result<Loaded, ProjectFileError> {
    Err(ProjectFileError::NotAProject)
}

/// Schreibt das Projekt atomar nach `path`, sein Ordner ist der Projekt Ordner.
pub fn save(_path: &Path, _document: &ProjectDocument) -> Result<(), ProjectFileError> {
    Err(ProjectFileError::NotAProject)
}

/// Liest die Projektdatei `path`.
pub fn load(_path: &Path) -> Result<Loaded, ProjectFileError> {
    Err(ProjectFileError::NotAProject)
}

/// Hebt `value` von `version` mit den `steps` auf die neueste Version.
fn migrate(
    _value: &mut Value,
    _version: u64,
    _steps: &[Migration],
) -> Result<(), ProjectFileError> {
    Err(ProjectFileError::NotAProject)
}

#[cfg(test)]
mod tests;
