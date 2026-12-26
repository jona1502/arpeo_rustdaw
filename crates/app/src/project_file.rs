//! Projektdatei lesen und schreiben (ADR 0051 Schritt 2, ADR 0056).
//!
//! Eine Projektdatei ist JSON mit `format`, `version` und den Feldern von [`ProjectDocument`].
//! Pfade von Dateien im Projekt Ordner stehen relativ darin, andere absolut. Läuft nie im
//! Audio Thread.

use std::fmt;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use rustdaw_model::{ProjectDocument, ProjectError, Repair};
use rustdaw_plugins::private_fs::write_atomic;
use serde::Serialize;
use serde_json::Value;

/// Kennzeichen im Feld `format`.
pub const FORMAT: &str = "arpeo-project";
/// Version, die dieses Programm schreibt.
pub const VERSION: u32 = 2;
/// Endung der Projektdatei.
pub const EXTENSION: &str = "rustdaw";
/// Größte Projektdatei, die gelesen wird.
///
/// Zustände von Plugins stehen als Base64 darin, einer darf allein 64 MiB haben.
pub const MAX_BYTES: u64 = 512 * 1024 * 1024;
const _: () = assert!(MAX_BYTES > 4 * (rustdaw_plugins::control::MAX_STATE as u64 * 4 / 3));

/// Ein Schritt, der einen Stand der Version `i + 1` in die Version `i + 2` überführt und
/// meldet, was dabei nicht mitkommen konnte.
pub type Migration = fn(&mut Value) -> Result<Vec<Repair>, String>;

/// Die Schritte bis [`VERSION`].
const MIGRATIONS: &[Migration] = &[chords_v1::migrate];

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

/// Aufbau der Datei beim Schreiben.
#[derive(Serialize)]
struct FileRef<'a> {
    format: &'static str,
    version: u32,
    #[serde(flatten)]
    document: &'a ProjectDocument,
}

/// Der Text der Projektdatei für den Projekt Ordner `root`. Nicht endliche Zahlen werden
/// neutral, Verwaistes wird aufgeräumt.
///
/// # Errors
///
/// [`ProjectFileError::Invalid`] bei Widersprüchen: eine Datei, die sich nicht mehr laden
/// ließe, wird nie geschrieben. [`ProjectFileError::Damaged`] bei einem Pfad, der kein UTF-8
/// ist.
pub fn encode(document: &ProjectDocument, root: &Path) -> Result<String, ProjectFileError> {
    let mut document = document.clone();
    document.sanitize_numbers();
    document.repair();
    document.check().map_err(ProjectFileError::Invalid)?;
    let root = std::path::absolute(root)?;
    for path in file_paths(&mut document) {
        // Unter Windows ist `/srv/x.wav` aus einem Projekt von Linux nicht absolut. Er bleibt, wie
        // er ist, damit das Projekt unter Linux seine Datei wiederfindet.
        if path.has_root() && !path.is_absolute() {
            continue;
        }
        *path = stored_path(&std::path::absolute(&*path)?, &root);
    }
    let file = FileRef {
        format: FORMAT,
        version: VERSION,
        document: &document,
    };
    let mut text = serde_json::to_string_pretty(&file)
        .map_err(|e| ProjectFileError::Damaged(e.to_string()))?;
    text.push('\n');
    if text.len() as u64 > MAX_BYTES {
        return Err(ProjectFileError::TooLarge);
    }
    Ok(text)
}

/// Alle Dateipfade des Dokuments: Datei Tabelle und eingefrorene Spuren.
fn file_paths(document: &mut ProjectDocument) -> impl Iterator<Item = &mut PathBuf> {
    let frozen = document
        .project
        .tracks
        .iter_mut()
        .filter_map(|t| t.frozen.as_mut().map(|f| &mut f.path));
    document
        .assets
        .iter_mut()
        .map(|a| &mut a.path)
        .chain(frozen)
}

/// Relativ zum Projekt Ordner, wenn die Datei darin liegt, sonst absolut.
fn stored_path(path: &Path, root: &Path) -> PathBuf {
    match path.strip_prefix(root) {
        Ok(inside) if is_inside(inside) => portable(inside),
        _ => path.to_path_buf(),
    }
}

/// Derselbe relative Pfad mit `/`, das jedes System liest. Unter Linux ist er das schon.
fn portable(inside: &Path) -> PathBuf {
    if !cfg!(windows) {
        return inside.to_path_buf();
    }
    let mut out = std::ffi::OsString::new();
    for part in inside {
        if !out.is_empty() {
            out.push("/");
        }
        out.push(part);
    }
    out.into()
}

/// Ein relativer Pfad, der den Projekt Ordner nicht verlässt.
fn is_inside(path: &Path) -> bool {
    path.components().next().is_some()
        && path.components().all(|c| matches!(c, Component::Normal(_)))
}

/// Liest den Inhalt einer Projektdatei aus dem Ordner `root`.
///
/// # Errors
///
/// Siehe [`ProjectFileError`]. Kein Inhalt führt zu einer Panik.
pub fn decode(bytes: &[u8], root: &Path) -> Result<Loaded, ProjectFileError> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err(ProjectFileError::TooLarge);
    }
    let mut value: Value = serde_json::from_slice(bytes).map_err(|e| {
        // Ein abgeschnittenes oder zerstörtes Projekt beginnt wie eines.
        if bytes.trim_ascii_start().starts_with(b"{") {
            ProjectFileError::Damaged(e.to_string())
        } else {
            ProjectFileError::NotAProject
        }
    })?;
    if value.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(ProjectFileError::NotAProject);
    }
    let version = value
        .get("version")
        .and_then(Value::as_u64)
        .filter(|&v| v >= 1)
        .ok_or(ProjectFileError::NotAProject)?;
    if version > u64::from(VERSION) {
        return Err(ProjectFileError::Newer {
            found: version,
            supported: VERSION,
        });
    }
    let mut repairs = migrate(&mut value, version, MIGRATIONS)?;
    let mut document: ProjectDocument =
        serde_json::from_value(value).map_err(|e| ProjectFileError::Damaged(e.to_string()))?;
    let root = std::path::absolute(root)?;
    // Erst aufräumen, dann die Pfade: ein leerer eingefrorener Stand fällt vorher weg.
    repairs.extend(document.repair());
    for path in file_paths(&mut document) {
        // `/srv/x.wav` aus einem Projekt von Linux ist unter Windows nicht absolut, liegt aber
        // genauso außerhalb. Die Datei fehlt dann, das Projekt lädt trotzdem.
        if !path.is_absolute() && !path.has_root() {
            if !is_inside(path) {
                return Err(ProjectFileError::Damaged(format!(
                    "Pfad verlässt den Projekt Ordner: {}",
                    path.display()
                )));
            }
            *path = root.join(&*path);
        }
    }
    document.check().map_err(ProjectFileError::Invalid)?;
    document.project.normalise_lane_modes();
    Ok(Loaded { document, repairs })
}

/// Der Projekt Ordner einer Projektdatei.
fn folder_of(path: &Path) -> &Path {
    match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    }
}

/// Schreibt das Projekt atomar nach `path`, sein Ordner ist der Projekt Ordner. Die Datei
/// gehört nur dem Nutzer (0600).
///
/// # Errors
///
/// Wie [`encode`], dazu [`ProjectFileError::Io`]. Bei einem Fehler bleibt die alte Datei.
pub fn save(path: &Path, document: &ProjectDocument) -> Result<(), ProjectFileError> {
    let text = encode(document, folder_of(path))?;
    write_atomic(path, text.as_bytes())?;
    Ok(())
}

/// Liest die Projektdatei `path`.
///
/// # Errors
///
/// Siehe [`ProjectFileError`].
pub fn load(path: &Path) -> Result<Loaded, ProjectFileError> {
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path)?;
    // Ein Byte mehr als erlaubt, damit [`decode`] zu große Dateien erkennt.
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    decode(&bytes, folder_of(path))
}

/// Hebt `value` von `version` mit den `steps` auf die neueste Version.
fn migrate(
    value: &mut Value,
    version: u64,
    steps: &[Migration],
) -> Result<Vec<Repair>, ProjectFileError> {
    let done = usize::try_from(version.saturating_sub(1)).unwrap_or(usize::MAX);
    let mut repairs = Vec::new();
    for step in steps.iter().skip(done) {
        repairs.extend(step(value).map_err(ProjectFileError::Damaged)?);
    }
    Ok(repairs)
}

mod chords_v1;

#[cfg(test)]
mod tests;
