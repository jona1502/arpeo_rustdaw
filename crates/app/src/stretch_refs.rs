//! Wer eine gedehnte Datei außer dem laufenden Projekt und seiner Historie noch braucht
//! (Issue #334): gespeicherte Stände im Projekt Ordner und laufende Aufträge. Der
//! [`crate::stretch_file::StretchCache`] fragt hier, bevor er löscht. Läuft nie im Audio Thread.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::project_dirs::{AUDIO_FILES, BACKUP};

/// Endung der Projektdatei und ihrer Sicherungen (ADR 0056).
const PROJECT_EXTENSION: &str = "rustdaw";
/// Größer ist kein Stand, den das Lesen wert ist, er gilt als nicht lesbar.
const MAX_STATE_BYTES: u64 = 64 * 1024 * 1024;

/// Die Dateien laufender Aufträge, je Auftrag ein Eintrag.
static HELD: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn held() -> MutexGuard<'static, Vec<PathBuf>> {
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Derselbe Ort unter jedem Namen (Link, `..`).
fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Solange er lebt, löscht kein Cache seine Dateien.
#[cfg(any(feature = "gui", test))]
#[derive(Debug)]
#[must_use = "die Dateien sind nur gehalten, solange der Wert lebt"]
pub(crate) struct Hold(Vec<PathBuf>);

#[cfg(any(feature = "gui", test))]
impl Drop for Hold {
    fn drop(&mut self) {
        let mut held = held();
        for path in &self.0 {
            if let Some(i) = held.iter().position(|p| p == path) {
                held.swap_remove(i);
            }
        }
    }
}

/// Ein Auftrag liest `paths` und braucht sie bis zu seinem Ende.
#[cfg(any(feature = "gui", test))]
pub(crate) fn hold(paths: impl IntoIterator<Item = PathBuf>) -> Hold {
    let paths: Vec<PathBuf> = paths.into_iter().map(|p| real(&p)).collect();
    held().extend(paths.iter().cloned());
    Hold(paths)
}

/// Ob ein laufender Auftrag `path` liest.
pub(crate) fn is_held(path: &Path) -> bool {
    let held = held();
    !held.is_empty() && held.contains(&real(path))
}

/// Die Texte aller gespeicherten Stände eines Projekts.
#[derive(Debug, Default)]
pub(crate) struct SavedStates(Vec<String>);

impl SavedStates {
    /// Liest die Projektdateien zum Ordner `audio` (`<Projekt>/Audio Files`): die im Projekt
    /// Ordner und die in `Backup/`. Ein anderer Ordner gehört zu keinem Projekt.
    ///
    /// # Errors
    ///
    /// Wenn ein Stand da ist, sich aber nicht lesen lässt. Dann darf nichts gelöscht werden.
    pub(crate) fn read(audio: &Path) -> io::Result<Self> {
        let Some(root) = audio
            .parent()
            .filter(|_| audio.file_name().is_some_and(|n| n == AUDIO_FILES))
        else {
            return Ok(Self::default());
        };
        let mut texts = Vec::new();
        for dir in [root.to_path_buf(), root.join(BACKUP)] {
            let entries = match std::fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            for entry in entries {
                let path = entry?.path();
                if path.extension().is_none_or(|e| e != PROJECT_EXTENSION) {
                    continue;
                }
                match read_state(&path) {
                    Ok(Some(text)) => texts.push(text),
                    Ok(None) => {}
                    // Inzwischen weg, etwa eine aufgeräumte Sicherung.
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(Self(texts))
    }

    /// Nennt ein Stand die Datei `file`? Gesucht wird nur der Name, so, wie JSON ihn schreibt:
    /// ein Treffer zu viel behält eine Datei, mehr nicht.
    pub(crate) fn names(&self, file: &Path) -> bool {
        let Some(name) = file
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.chars().any(char::is_control))
        else {
            // Ein Name, dessen Schreibweise unsicher ist, gilt als genannt.
            return true;
        };
        let written = name.replace('\\', "\\\\").replace('"', "\\\"");
        self.0.iter().any(|text| text.contains(&written))
    }
}

/// Der Text eines Standes, `None` wenn `path` keine Datei ist.
fn read_state(path: &Path) -> io::Result<Option<String>> {
    let meta = std::fs::metadata(path)?;
    if !meta.is_file() {
        return Ok(None);
    }
    if meta.len() > MAX_STATE_BYTES {
        return Err(io::Error::from(io::ErrorKind::FileTooLarge));
    }
    std::fs::read_to_string(path).map(Some)
}
