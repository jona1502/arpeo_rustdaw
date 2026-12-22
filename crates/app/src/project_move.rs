//! Audiodateien eines Projekts in einen anderen Projekt Ordner bringen (ADR 0051), ohne je eine
//! vorhandene Datei zu überschreiben und ohne eine Quelle zu verlieren.
//!
//! Der Ablauf hat zwei Schritte. [`Transfer::place`] legt jede Datei am Ziel ab, die Quelle bleibt
//! liegen: auf demselben Dateisystem als zweiter Name derselben Datei (harter Link, eine laufende
//! Aufnahme oder ein offener Strom arbeiten unbeeinflusst weiter), sonst als geprüfte Kopie.
//! Erst wenn die Projektdatei geschrieben ist, entfernt [`release`] die Quellen, und auch dann
//! nur die, deren Ziel denselben Inhalt hat. Bricht etwas vorher ab, nimmt [`Transfer::undo`]
//! die neu angelegten Ziele wieder weg und alles ist wie vorher. Läuft nie im Audio Thread.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// Eine Datei, die von `from` nach `to` gebracht wurde.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    /// Alter Ort.
    pub from: PathBuf,
    /// Neuer Ort.
    pub to: PathBuf,
}

/// Wie eine Datei an den neuen Ort kommt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Zweiter Name derselben Datei, sonst Kopie. Für das Verschieben, die Quelle fällt danach
    /// weg.
    Link,
    /// Immer eine eigene Kopie. Für "Speichern unter": das alte Projekt behält seine Datei.
    Copy,
}

/// Die in einem Durchgang abgelegten Dateien, bis der Durchgang gilt oder zurückgenommen wird.
#[derive(Debug, Default)]
pub struct Transfer {
    moved: Vec<Moved>,
    /// Ziele, die dieser Durchgang neu angelegt hat, nur sie nimmt [`Transfer::undo`] weg.
    created: Vec<PathBuf>,
}

impl Transfer {
    /// Legt `from` in den Ordner `dir` und gibt den neuen Pfad zurück. Heißt dort schon eine
    /// andere Datei so, kommt `-2`, `-3` an den Namen. Eine Datei mit gleichem Inhalt wird
    /// weiterbenutzt (Rest eines früheren Versuchs).
    pub fn place(&mut self, from: &Path, dir: &Path, mode: Mode) -> io::Result<PathBuf> {
        let _ = (from, dir, mode);
        Err(io::Error::other("noch nicht gebaut"))
    }

    /// Alle abgelegten Dateien.
    pub fn moved(&self) -> &[Moved] {
        &self.moved
    }

    /// Nimmt die neu angelegten Ziele wieder weg, die Quellen waren nie weg.
    pub fn undo(self) {
        let _ = self.created;
    }
}

/// Entfernt die Quellen der verschobenen Dateien, aber nur, wenn das Ziel denselben Inhalt hat.
/// Danach leere Ordner unter `root` und `root` selbst. Gibt die Quellen zurück, die bleiben
/// mussten.
pub fn release(moved: &[Moved], root: Option<&Path>) -> Vec<PathBuf> {
    let _ = root;
    moved.iter().map(|m| m.from.clone()).collect()
}

/// Ob beide Pfade gewöhnliche Dateien mit demselben Inhalt sind.
pub fn same_content(a: &Path, b: &Path) -> io::Result<bool> {
    let _ = (a, b);
    Ok(false)
}

/// Alle gewöhnlichen Dateien unter `dir`, auch in Unterordnern, sortiert. Links werden weder
/// verfolgt noch mitgenommen. Fehlt `dir`, ist die Liste leer.
pub fn files_below(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let _ = dir;
    Ok(Vec::new())
}

#[cfg(test)]
mod tests;
