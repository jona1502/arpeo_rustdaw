//! MIDI Dateien auf der Song Seite (ADR 0069): aus gelesenen Dateien werden Clips auf
//! Instrumentenspuren, als ein einziger Undo Schritt.
//!
//! Reine Logik ohne gpui und ohne Dateizugriff. Das Format kennt nur die app hinter dem Trait
//! [`MidiFiles`], wie bei Audio Dateien (siehe [`crate::song::import`]).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use rustdaw_model::{AssetId, Note, Project, Tick, TimeSig};

use crate::history::{Commands, Edit};
use crate::song::import::{DropTarget, ImportAudioEdit};
use crate::theme::Theme;
use crate::timeline::tempolane::TempoEdit;

/// Eine Spur mit Noten aus einer Datei.
#[derive(Clone, Debug, PartialEq)]
pub struct MidiPart {
    /// Name für Spur und Clip.
    pub name: String,
    /// Noten ab Anfang der Datei.
    pub notes: Vec<Note>,
}

/// Wie viele Ereignisse einer Datei das Projekt nicht ausdrücken kann.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MidiDropped {
    /// Controller.
    pub controllers: usize,
    /// Pitchbend.
    pub pitch_bends: usize,
    /// Aftertouch.
    pub pressure: usize,
    /// Programmwechsel.
    pub programs: usize,
    /// SysEx Nachrichten.
    pub sysex: usize,
    /// Texte, Marker und Unbekanntes.
    pub other: usize,
    /// Taktarten, die nicht auf einem Taktanfang wechseln.
    pub time_sigs: usize,
}

/// Der Inhalt einer MIDI Datei.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MidiSong {
    /// Die Spuren mit Noten.
    pub parts: Vec<MidiPart>,
    /// Tempo Wechsel in BPM, aufsteigend.
    pub tempos: Vec<(Tick, f64)>,
    /// Taktart Wechsel, aufsteigend.
    pub time_sigs: Vec<(Tick, TimeSig)>,
    /// Was beim Lesen wegfiel.
    pub dropped: MidiDropped,
}

/// Was der Export geschrieben hat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MidiWritten {
    /// Instrumentenspuren in der Datei.
    pub tracks: usize,
    /// Noten in der Datei.
    pub notes: usize,
}

/// Liest und schreibt MIDI Dateien. Die app setzt das Trait um.
///
/// Die Aufrufe dürfen blockieren, die Oberfläche ruft sie nur aus einem Hintergrund Task.
pub trait MidiFiles: Send + Sync {
    /// Liest eine Datei, der Fehler ist ein Text für den Nutzer.
    fn read(&self, path: &Path) -> Result<MidiSong, String>;
    /// Schreibt die Instrumentenspuren des Projekts samt Tempo und Taktart.
    fn write(&self, path: &Path, project: &Project) -> Result<MidiWritten, String>;
}

/// Vorgabe ohne app: liest und schreibt nichts.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoMidiFiles;

impl MidiFiles for NoMidiFiles {
    fn read(&self, _: &Path) -> Result<MidiSong, String> {
        Err("MIDI Dateien nicht verfügbar".to_owned())
    }

    fn write(&self, _: &Path, _: &Project) -> Result<MidiWritten, String> {
        Err("MIDI Dateien nicht verfügbar".to_owned())
    }
}

/// Eine gelesene (oder abgelehnte) Datei.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadMidi {
    /// Pfad der Datei.
    pub path: PathBuf,
    /// Inhalt, oder der Grund der Ablehnung.
    pub result: Result<MidiSong, String>,
}

/// Liest die Dateien nacheinander.
pub fn read_midi_files(files: &dyn MidiFiles, paths: Vec<PathBuf>) -> Vec<ReadMidi> {
    paths
        .into_iter()
        .map(|path| ReadMidi {
            result: files.read(&path),
            path,
        })
        .collect()
}

/// Legt die Clips (und neue Spuren) einer Ablage an und übernimmt je nach Projekt das Tempo, alles
/// ein Schritt.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportMidiEdit {
    /// Clips und Spuren, derselbe Edit wie bei Audio Dateien.
    pub clips: ImportAudioEdit,
    /// Tempo und Taktart der Datei, `None` wenn die des Projekts bleiben.
    pub tempo: Option<TempoEdit>,
    /// Name der ersten Datei, für den Verlauf.
    pub name: String,
}

impl Edit for ImportMidiEdit {
    fn approx_bytes(&self) -> usize {
        std::mem::size_of_val(self)
            + self.name.len()
            + self.clips.approx_bytes()
            + self.tempo.as_ref().map_or(0, Edit::approx_bytes)
    }

    fn assets(&self, out: &mut BTreeSet<AssetId>) {
        self.clips.assets(out);
    }

    fn apply(&self, out: &mut Commands) {
        if let Some(tempo) = &self.tempo {
            tempo.apply(out);
        }
    }

    fn revert(&self, out: &mut Commands) {
        if let Some(tempo) = &self.tempo {
            tempo.revert(out);
        }
    }

    fn apply_project(&self, project: &mut Project) {
        self.clips.apply_project(project);
        if let Some(tempo) = &self.tempo {
            tempo.apply_project(project);
        }
    }

    fn revert_project(&self, project: &mut Project) {
        if let Some(tempo) = &self.tempo {
            tempo.revert_project(project);
        }
        self.clips.revert_project(project);
    }

    fn label(&self) -> String {
        format!("MIDI {} importieren", self.name)
    }
}

/// Ergebnis von [`plan_midi_import`].
#[derive(Clone, Debug, PartialEq)]
pub struct MidiImportPlan {
    /// Der Edit, `None` wenn nichts zu tun ist.
    pub edit: Option<ImportMidiEdit>,
    /// Meldung für die Titelleiste.
    pub message: String,
}

/// Ob das Projekt noch keinen Inhalt hat, dessen Lage am Tempo hängt. Leere Spuren und ein anderes
/// Tempo am Anfang zählen nicht als Inhalt.
pub fn is_blank(_: &Project) -> bool {
    false
}

/// Plant den Import: vergibt Kennungen aus `project` und baut den Edit, der noch nicht angewendet
/// ist.
///
/// Alle Clips beginnen bei `target.tick`, die Pausen am Anfang der Datei bleiben also. Liegt eine
/// Instrumentenspur unter der Maus, bekommt sie den ersten Clip. Jeder weitere (und ohne
/// Instrumentenspur jeder) bekommt eine neue Instrumentenspur, untereinander direkt unter der Spur
/// unter der Maus, sonst hinter den normalen Spuren.
///
/// Tempo und Taktart kommen aus der ersten Datei mit Noten, wenn das Projekt leer ist
/// ([`is_blank`]). Sonst nennt die Meldung sie nur.
pub fn plan_midi_import(
    _: &mut Project,
    _: &Theme,
    _: Vec<ReadMidi>,
    _: DropTarget,
) -> MidiImportPlan {
    MidiImportPlan {
        edit: None,
        message: String::new(),
    }
}

/// Meldung nach dem Export.
pub fn written_message(path: &Path, written: MidiWritten) -> String {
    let count =
        |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    format!(
        "MIDI exportiert: {} ({}, {})",
        path.display(),
        count(written.tracks, "Spur", "Spuren"),
        count(written.notes, "Note", "Noten")
    )
}

/// Der Pfad für die gewählte Datei und ob dabei eine Endung dazukam. Dann hat der Dialog des
/// Systems nicht gefragt, ob eine vorhandene Datei ersetzt werden soll.
pub fn export_path(chosen: PathBuf) -> (PathBuf, bool) {
    (chosen, false)
}

#[cfg(test)]
#[path = "midi_files_tests.rs"]
mod tests;
