//! Speichern und Öffnen ohne gpui: die Schnittstelle zur app ([`ProjectStore`]) und was die
//! Oberfläche dafür rechnet (ADR 0051, ADR 0056).
//!
//! `ui` liest und schreibt selbst keine Dateien. Alle Aufrufe des Stores, außer den
//! ausdrücklich billigen, laufen in einem Hintergrund Task.

pub mod document;
pub mod recent;

use std::path::{Path, PathBuf};

use crate::midi_learn::MidiMap;
use rustdaw_model::ProjectDocument;

/// Wohin ein gewählter Pfad führt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// Die Projektdatei `<Ordner>/<Name>.rustdaw`.
    pub file: PathBuf,
    /// Rückfrage, weil dort schon etwas Fremdes liegt, `None` wenn frei.
    pub question: Option<String>,
}

/// Ein Auftrag zum Speichern.
#[derive(Clone, Debug, PartialEq)]
pub struct SaveRequest {
    /// Die Projektdatei, ihr Ordner ist der Projekt Ordner.
    pub file: PathBuf,
    /// Die Datei, aus der das Projekt stammt, `None` wenn es nie gespeichert wurde.
    pub previous: Option<PathBuf>,
    /// Der Inhalt, Pfade absolut.
    pub document: ProjectDocument,
    /// Alle Audiodateien, die die Sitzung noch kennt, auch die, die nur Undo braucht.
    pub files: Vec<PathBuf>,
}

/// Eine Datei, die einen neuen Ort hat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    /// Alter Ort.
    pub from: PathBuf,
    /// Neuer Ort.
    pub to: PathBuf,
}

/// Quellen, die nach einem Verschieben weg können (siehe [`ProjectStore::release`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Die verschobenen Dateien.
    pub moved: Vec<Moved>,
    /// Der alte Sitzungs Ordner, leer geworden fällt er weg.
    pub folder: PathBuf,
}

/// Ergebnis eines gelungenen Speicherns.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    /// Der geschriebene Inhalt, Pfade am neuen Ort.
    pub document: ProjectDocument,
    /// Jede Datei mit neuem Ort, für die Tabellen der Oberfläche.
    pub moved: Vec<Moved>,
    /// Alte Dateien, die noch liegen, `None` wenn nichts verschoben wurde.
    pub release: Option<Release>,
}

/// Ein gelesenes Projekt.
#[derive(Clone, Debug, PartialEq)]
pub struct Opened {
    /// Die gelesene Projektdatei.
    pub file: PathBuf,
    /// Der Inhalt, Pfade absolut.
    pub document: ProjectDocument,
    /// Was beim Lesen aufgeräumt wurde, lesbar.
    pub repairs: Vec<String>,
    /// Audiodateien, die es nicht gibt. Ihre Clips bleiben, sie sind stumm.
    pub missing: Vec<PathBuf>,
}

/// Eine Sicherung, die sich nach einem Absturz wiederherstellen lässt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recovery {
    /// Die Datei in `Backup/`.
    pub backup: PathBuf,
    /// Die Projektdatei, `None` bei einem nie gespeicherten Projekt.
    pub file: Option<PathBuf>,
    /// Name und Zeit für die Frage.
    pub label: String,
    /// Der Merker des abgestürzten Laufs.
    pub marker: PathBuf,
}

/// Eine automatische Sicherung, für einen Hintergrund Task.
pub type AutosaveJob = Box<dyn FnOnce() -> Result<(), String> + Send>;

/// Dateizugriffe für Projekte. Die app setzt ihn um.
pub trait ProjectStore: Send + Sync {
    /// Ordner, in dem die Dateiauswahl beginnt. Kehrt sofort zurück.
    fn folder(&self) -> PathBuf;

    /// Prüft den gewählten Pfad, bevor etwas geschrieben wird. `current` ist die Datei des
    /// laufenden Projekts.
    fn target(&self, chosen: &Path, current: Option<&Path>) -> Result<Target, String>;

    /// Schreibt das Projekt. Bei einem Fehler bleibt alles, wie es war, auch die alte Datei.
    fn save(&self, request: &SaveRequest) -> Result<Saved, String>;

    /// Schreibt die MIDI Zuweisungen neben die Projektdatei `file` (ADR 0071), nach einem
    /// gelungenen [`Self::save`]. Ohne Zuweisungen entfernt es ihre Datei. `own` heißt, dass
    /// die Datei genau das enthält, was dieses Projekt zuletzt las oder schrieb. Eine andere
    /// bleibt unter einem neuen Namen erhalten, der Text sagt es.
    fn save_controllers(
        &self,
        _file: &Path,
        _map: &MidiMap,
        _own: bool,
    ) -> Result<Option<String>, String> {
        Ok(None)
    }

    /// Liest die MIDI Zuweisungen zur Projektdatei `file`. Was sich nicht lesen lässt, fehlt in
    /// der Rückgabe, der Text sagt es.
    fn load_controllers(&self, _file: &Path) -> (MidiMap, Option<String>) {
        (MidiMap::default(), None)
    }

    /// Entfernt die alten Dateien eines Verschiebens, wenn niemand sie mehr öffnet.
    fn release(&self, release: &Release);

    /// Liest eine Projektdatei oder die eines Projekt Ordners, ohne etwas zu ändern.
    fn load(&self, chosen: &Path) -> Result<Opened, String>;

    /// Das Projekt aus `file` ist jetzt das laufende: Aufnahmen gehen in seinen Ordner.
    fn adopt(&self, file: &Path);

    /// Ein neues, noch nie gespeichertes Projekt beginnt. Kehrt sofort zurück: die Oberfläche
    /// ersetzt das Projekt im selben Zug.
    fn start_new(&self);

    /// Sichert `document` nach `Backup/` des laufenden Projekts, nie über die Projektdatei.
    /// Der Aufruf kehrt sofort zurück und legt den Ordner fest, geschrieben wird im Auftrag.
    /// `None`, wenn es keinen Ordner gibt.
    fn autosave(&self, _file: Option<&Path>, _document: ProjectDocument) -> Option<AutosaveJob> {
        None
    }

    /// Nach einem Absturz: was sich wiederherstellen lässt.
    fn recovery(&self) -> Option<Recovery> {
        None
    }

    /// Liest die Sicherung, ohne etwas zu ändern.
    fn restore(&self, _recovery: &Recovery) -> Result<Opened, String> {
        Err("Wiederherstellen ist nicht angebunden".to_owned())
    }

    /// Die Sicherung ist jetzt das laufende Projekt.
    fn resume(&self, _recovery: &Recovery) {}

    /// Die Sicherung wird nicht wieder angeboten, sie bleibt aber liegen.
    fn dismiss(&self, _recovery: &Recovery) {}

    /// Das Programm endet ordentlich. Kehrt sofort zurück.
    fn closed(&self) {}
}

/// Ohne app: nichts wird gelesen oder geschrieben.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoStore;

/// Meldung von [`NoStore`].
const NO_STORE: &str = "Speichern und Öffnen ist nicht angebunden";

impl ProjectStore for NoStore {
    fn folder(&self) -> PathBuf {
        PathBuf::from(".")
    }

    fn target(&self, _chosen: &Path, _current: Option<&Path>) -> Result<Target, String> {
        Err(NO_STORE.to_owned())
    }

    fn save(&self, _request: &SaveRequest) -> Result<Saved, String> {
        Err(NO_STORE.to_owned())
    }

    fn release(&self, _release: &Release) {}

    fn load(&self, _chosen: &Path) -> Result<Opened, String> {
        Err(NO_STORE.to_owned())
    }

    fn adopt(&self, _file: &Path) {}

    fn start_new(&self) {}
}
