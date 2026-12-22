//! Wer eine gedehnte Datei außer dem laufenden Projekt und seiner Historie noch braucht
//! (Issue #334): gespeicherte Stände im Projekt Ordner. Der [`crate::stretch_file::StretchCache`]
//! fragt hier, bevor er löscht. Läuft nie im Audio Thread.

use std::io;
use std::path::{Path, PathBuf};

use crate::project_dirs::{AUDIO_FILES, BACKUP};

/// Endung der Projektdatei und ihrer Sicherungen (ADR 0056).
const PROJECT_EXTENSION: &str = "rustdaw";
/// Größer ist kein Stand, den das Lesen wert ist, er gilt als nicht lesbar.
const MAX_STATE_BYTES: u64 = 64 * 1024 * 1024;

/// Solange er lebt, löscht kein Cache seine Dateien.
#[derive(Debug)]
#[must_use = "die Dateien sind nur gehalten, solange der Wert lebt"]
pub(crate) struct Hold;

/// Ein Auftrag liest `paths` und braucht sie bis zu seinem Ende.
pub(crate) fn hold(_paths: impl IntoIterator<Item = PathBuf>) -> Hold {
    Hold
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
