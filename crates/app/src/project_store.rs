//! [`ProjectStore`] der Oberfläche über Dateien: Projekt Ordner nach ADR 0051, Projektdatei nach
//! ADR 0056. Läuft in Hintergrund Tasks der Oberfläche, nie im Audio Thread.
//!
//! Beim Speichern kommen zuerst die Audiodateien in den neuen Ordner ([`crate::project_move`]),
//! dann wird die Projektdatei atomar geschrieben. Scheitert etwas, werden die neuen Ziele wieder
//! entfernt, die Quellen und die alte Projektdatei sind unberührt.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use rustdaw_model::{ProjectDocument, Repair};
use rustdaw_ui::midi_learn::MidiMap;
use rustdaw_ui::persist::{
    AutosaveJob, Moved, Opened, ProjectStore, Recovery, Release, SaveRequest, Saved, Target,
};

use crate::backup;
use crate::controller_file;
use crate::project_dirs::{
    AUDIO_FILES, BACKUP, BOUNCED_FILES, CurrentProject, ProjectDirs, unix_now,
};
use crate::project_file::{self, EXTENSION, Loaded};
use crate::project_move::{self, Mode, Transfer, files_below};
use crate::running;
use crate::stretch_refs;

/// Speichern und Öffnen über das Dateisystem.
#[derive(Clone, Debug)]
pub struct FileStore {
    current: CurrentProject,
    /// Merker für die Wiederherstellung nach einem Absturz, `None` führt keinen.
    markers: Option<Arc<Markers>>,
}

/// Der eigene Merker und die, die abgestürzte Läufe hinterlassen haben.
#[derive(Debug)]
struct Markers {
    dir: PathBuf,
    pid: u32,
    stale: Mutex<Vec<running::Marker>>,
}

impl Markers {
    /// Löscht den Merker eines abgestürzten Laufs, nie den eigenen (Prozess Nummern kommen
    /// wieder vor).
    fn forget(&self, marker: &Path) {
        if marker != self.dir.join(self.pid.to_string()) {
            let _ = std::fs::remove_file(marker);
        }
        self.stale
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|m| m.path != marker);
    }
}

/// Name der Sicherungen eines nie gespeicherten Projekts.
const UNTITLED: &str = "Unbenannt";

impl FileStore {
    /// Store, der den Ordner `current` des laufenden Projekts führt.
    pub fn new(current: CurrentProject) -> Self {
        Self {
            current,
            markers: None,
        }
    }

    /// Führt Merker im Ordner `dir` und bietet an, was abgestürzte Läufe hinterlassen haben.
    #[must_use]
    pub fn with_recovery(mut self, dir: PathBuf) -> Self {
        let pid = std::process::id();
        // Vor dem eigenen Merker lesen: die Nummer kann von einem abgestürzten Lauf stammen.
        let stale = running::stale(&dir, |p| p != pid && running::process_alive(p));
        self.markers = Some(Arc::new(Markers {
            dir,
            pid,
            stale: Mutex::new(stale),
        }));
        if let Some(session) = self.current.unsaved_session() {
            self.mark(session.root(), None);
        }
        self
    }

    fn mark(&self, root: &Path, file: Option<&Path>) {
        if let Some(markers) = &self.markers {
            running::set(&markers.dir, markers.pid, root, file);
        }
    }

    /// Legt die Audiodateien des Auftrags in den neuen Ordner `root`. Ob danach die Quellen weg
    /// können, sagt die Rückgabe: der Sitzungs Ordner bei einem Verschieben, `None` beim Kopieren.
    fn place_files(
        &self,
        request: &SaveRequest,
        root: &Path,
        transfer: &mut Transfer,
    ) -> Result<Option<PathBuf>, String> {
        let io = |e: std::io::Error| format!("Audiodateien nicht übernommen: {e}");
        match &request.previous {
            None => {
                let Some(session) = self.current.unsaved_session() else {
                    return Ok(None);
                };
                let from = session.root();
                if root == from {
                    return Ok(None);
                }
                if root.starts_with(from) || from.starts_with(root) {
                    return Err("Der Projekt Ordner darf nicht im Sitzungs Ordner liegen \
                                oder ihn enthalten"
                        .to_owned());
                }
                for sub in [AUDIO_FILES, BACKUP, BOUNCED_FILES] {
                    for file in files_below(&from.join(sub)).map_err(io)? {
                        // Eine laufende Sicherung benennt ihre Nebendatei gleich um.
                        if backup::is_part(&file) {
                            continue;
                        }
                        place_below(transfer, &file, from, root, Mode::Link).map_err(io)?;
                    }
                }
                Ok(Some(from.to_path_buf()))
            }
            Some(previous) => {
                let from = folder_of(previous);
                if root != from {
                    let wanted: BTreeSet<&PathBuf> = request
                        .files
                        .iter()
                        .chain(request.document.assets.iter().map(|a| &a.path))
                        .filter(|p| p.starts_with(from) && p.is_file())
                        .collect();
                    for file in wanted {
                        place_below(transfer, file, from, root, Mode::Copy).map_err(io)?;
                    }
                }
                Ok(None)
            }
        }
    }
}

/// Legt `file` aus dem Projekt Ordner `from` an dieselbe Stelle unter `root`.
fn place_below(
    transfer: &mut Transfer,
    file: &Path,
    from: &Path,
    root: &Path,
    mode: Mode,
) -> std::io::Result<()> {
    let inside = file.strip_prefix(from).unwrap_or(file);
    let dir = match inside.parent() {
        Some(parent) if parent.is_relative() => root.join(parent),
        _ => root.join(AUDIO_FILES),
    };
    transfer.place(file, &dir, mode).map(|_| ())
}

/// Ob `file` schon genau den Inhalt von `document` hat.
fn is_written(file: &Path, document: &ProjectDocument) -> bool {
    project_file::encode(document, folder_of(file))
        .is_ok_and(|text| std::fs::read(file).is_ok_and(|b| b == text.as_bytes()))
}

/// Der Ordner einer Projektdatei.
fn folder_of(file: &Path) -> &Path {
    file.parent().unwrap_or(Path::new("."))
}

/// Ob beide Pfade dieselbe Datei nennen.
fn same_file(a: &Path, b: &Path) -> bool {
    a == b
        || std::fs::canonicalize(a)
            .and_then(|a| Ok(a == std::fs::canonicalize(b)?))
            .unwrap_or(false)
}

/// Die Projektdateien direkt in `dir`, sortiert.
fn project_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == EXTENSION) && p.is_file())
        .collect();
    files.sort();
    files
}

/// Das gelesene Projekt samt den Dateien, die fehlen.
fn opened(file: PathBuf, mut loaded: Loaded) -> Opened {
    // Ohne ihre Datei wäre eine eingefrorene Spur stumm, live klingt sie weiter.
    for track in &mut loaded.document.project.tracks {
        if track.frozen.as_ref().is_some_and(|f| !f.path.is_file()) {
            track.frozen = None;
            loaded.repairs.push(Repair::Frozen(track.id));
        }
    }
    let missing = loaded
        .document
        .assets
        .iter()
        .map(|a| &a.path)
        .filter(|p| !p.is_file())
        .cloned()
        .collect();
    Opened {
        file,
        missing,
        repairs: loaded.repairs.iter().map(ToString::to_string).collect(),
        document: loaded.document,
    }
}

/// Legt den bisherigen Stand von `file` nach `dir`, bevor er überschrieben wird.
fn keep_previous(file: &Path, dir: &Path) -> Result<(), String> {
    if !file.is_file() {
        return Ok(());
    }
    std::fs::read(file)
        .and_then(|bytes| backup::write(dir, &name_of(file), unix_now(), &bytes))
        .map(|_| ())
        .map_err(|e| format!("Der bisherige Stand ließ sich nicht sichern: {e}"))
}

/// Der Projekt Ordner zu einer Datei in `Backup/`.
fn root_of_backup(backup: &Path) -> Result<&Path, String> {
    backup
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| "Die Sicherung liegt in keinem Projekt Ordner".to_owned())
}

/// Das Angebot zu einem liegen gebliebenen Merker: die neueste Sicherung, wenn sie jünger als
/// die Projektdatei ist.
fn offer(marker: &running::Marker) -> Option<Recovery> {
    let name = marker
        .file
        .as_deref()
        .map_or_else(|| UNTITLED.to_owned(), name_of);
    let newest = backup::list(&ProjectDirs::new(marker.root.clone()).backup(), &name)
        .into_iter()
        .next()?;
    let changed = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    if let Some(saved) = marker.file.as_deref().and_then(changed)
        && changed(&newest)? <= saved
    {
        return None;
    }
    let (stamp, _) = backup::parse(newest.file_name()?.to_str()?, &name)?;
    Some(Recovery {
        label: format!("{name}, {} UTC", clock(&stamp)),
        backup: newest,
        file: marker.file.clone(),
        marker: marker.path.clone(),
    })
}

/// `YYYY-MM-DD HH-MM-SS` mit Doppelpunkten in der Uhrzeit.
fn clock(stamp: &str) -> String {
    match stamp.split_once(' ') {
        Some((date, time)) => format!("{date} {}", time.replace('-', ":")),
        None => stamp.to_owned(),
    }
}

fn name_of(path: &Path) -> String {
    path.file_stem()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

impl ProjectStore for FileStore {
    fn folder(&self) -> PathBuf {
        let saved = self
            .current
            .dirs()
            .filter(|_| self.current.unsaved_session().is_none())
            .and_then(|d| d.root().parent().map(Path::to_path_buf));
        saved
            .or_else(|| {
                let home = PathBuf::from(std::env::var_os("HOME")?);
                let music = home.join("Music");
                Some(if music.is_dir() { music } else { home })
            })
            .unwrap_or_else(|| PathBuf::from("/"))
    }

    fn target(&self, chosen: &Path, current: Option<&Path>) -> Result<Target, String> {
        let is_project = chosen.extension().is_some_and(|e| e == EXTENSION);
        let name = if is_project {
            chosen.file_stem()
        } else {
            chosen.file_name()
        };
        let (Some(name), Some(parent)) = (name, chosen.parent()) else {
            return Err("Bitte einen Namen für das Projekt wählen".to_owned());
        };
        let root = if parent.file_name() == Some(name) {
            parent.to_path_buf()
        } else {
            parent.join(name)
        };
        let mut file_name = name.to_os_string();
        file_name.push(".");
        file_name.push(EXTENSION);
        let file = root.join(file_name);
        if root.exists() && !root.is_dir() {
            return Err(format!("{} ist eine Datei, kein Ordner", root.display()));
        }
        if file.is_dir() {
            return Err(format!("{} ist ein Ordner", file.display()));
        }
        let own = current.is_some_and(|c| same_file(c, &file));
        let question = if own {
            None
        } else if file.exists() {
            Some(format!(
                "In {} gibt es „{}“ schon. Überschreiben?",
                root.display(),
                name.to_string_lossy()
            ))
        } else {
            project_files(&root)
                .iter()
                .find(|p| !current.is_some_and(|c| same_file(c, p)))
                .map(|other| {
                    format!(
                        "Im Ordner {} liegt schon das Projekt „{}“. Trotzdem hier speichern?",
                        root.display(),
                        name_of(other)
                    )
                })
        };
        Ok(Target { file, question })
    }

    fn save(&self, request: &SaveRequest) -> Result<Saved, String> {
        let file = std::path::absolute(&request.file).map_err(|e| e.to_string())?;
        let root = folder_of(&file).to_path_buf();
        if request.previous.as_deref() == Some(request.file.as_path()) && !root.is_dir() {
            return Err(format!(
                "Der Projekt Ordner {} ist nicht mehr da. Bitte „Speichern unter …“ wählen.",
                root.display()
            ));
        }
        // Bis der neue Stand auf der Platte ist, kennt der Stretch Cache ihn nicht (Issue #334).
        let _held = stretch_refs::hold(request.document.assets.iter().map(|a| a.path.clone()));
        let existed = root.exists();
        let mut transfer = Transfer::default();
        let dirs = ProjectDirs::new(root.clone());
        let result = dirs
            .create()
            .map_err(|e| format!("Projekt Ordner nicht angelegt: {e}"))
            .and_then(|()| self.place_files(request, &root, &mut transfer))
            .and_then(|session| {
                let mut document = request.document.clone();
                // Fehlende Dateien, die nur ihren Pfad wechseln.
                let mut renamed = Vec::new();
                let new_path: HashMap<&Path, &Path> = transfer
                    .moved()
                    .iter()
                    .map(|m| (m.from.as_path(), m.to.as_path()))
                    .collect();
                // Eine fehlende Datei des alten Ordners zeigt danach in den neuen.
                let old_root = session.clone().or_else(|| {
                    request
                        .previous
                        .as_deref()
                        .map(|p| folder_of(p).to_path_buf())
                });
                for asset in &mut document.assets {
                    if let Some(to) = new_path.get(asset.path.as_path()) {
                        asset.path = to.to_path_buf();
                    } else if let Some(inside) = old_root
                        .as_ref()
                        .and_then(|old| asset.path.strip_prefix(old).ok())
                        .filter(|_| !asset.path.exists())
                    {
                        let to = root.join(inside);
                        renamed.push(Moved {
                            from: std::mem::replace(&mut asset.path, to.clone()),
                            to,
                        });
                    }
                }
                for frozen in document
                    .project
                    .tracks
                    .iter_mut()
                    .filter_map(|t| t.frozen.as_mut())
                {
                    if let Some(to) = new_path.get(frozen.path.as_path()) {
                        frozen.path = to.to_path_buf();
                    }
                }
                document.project.name = name_of(&file);
                keep_previous(&file, &dirs.backup())?;
                if let Err(e) = project_file::save(&file, &document) {
                    if !is_written(&file, &document) {
                        return Err(e.to_string());
                    }
                    // Der Fehler kam nach dem Umbenennen (Sichern des Ordners): die neue Datei
                    // nennt die neuen Ziele, sie bleiben, die Quellen auch.
                    transfer.keep();
                    return Err(format!(
                        "Die Projektdatei ist geschrieben, aber noch nicht sicher auf der \
                         Platte: {e}. Bitte noch einmal speichern."
                    ));
                }
                backup::prune(&dirs.backup(), &name_of(&file), backup::KEEP);
                Ok((document, session, renamed))
            });
        let (document, session, renamed) = match result {
            Ok(done) => done,
            Err(e) => {
                transfer.undo();
                if !existed {
                    for dir in [dirs.audio_files(), dirs.backup(), dirs.bounced_files()] {
                        let _ = std::fs::remove_dir(dir);
                    }
                    let _ = std::fs::remove_dir(&root);
                }
                return Err(e);
            }
        };
        self.current.saved_at(dirs);
        self.mark(&root, Some(&file));
        let mut moved: Vec<Moved> = transfer
            .moved()
            .iter()
            .map(|m| Moved {
                from: m.from.clone(),
                to: m.to.clone(),
            })
            .collect();
        let release = session.map(|folder| Release {
            moved: moved.clone(),
            folder,
        });
        moved.extend(renamed);
        Ok(Saved {
            document,
            release,
            moved,
        })
    }

    fn save_controllers(
        &self,
        file: &Path,
        map: &MidiMap,
        own: bool,
    ) -> Result<Option<String>, String> {
        controller_file::save(file, map, own).map_err(|e| e.to_string())
    }

    fn load_controllers(&self, file: &Path) -> (MidiMap, Option<String>) {
        controller_file::load(file)
    }

    fn release(&self, release: &Release) {
        let moved: Vec<project_move::Moved> = release
            .moved
            .iter()
            .map(|m| project_move::Moved {
                from: m.from.clone(),
                to: m.to.clone(),
            })
            .collect();
        for kept in project_move::release(&moved, Some(&release.folder)) {
            eprintln!("arpeo: {} bleibt liegen", kept.display());
        }
    }

    fn load(&self, chosen: &Path) -> Result<Opened, String> {
        let file = if chosen.is_dir() {
            let mut found = project_files(chosen);
            let own = chosen.file_name().map(|n| {
                let mut name = n.to_os_string();
                name.push(".");
                name.push(EXTENSION);
                chosen.join(name)
            });
            match own.filter(|f| found.contains(f)) {
                Some(file) => file,
                None if found.len() == 1 => found.remove(0),
                None => {
                    return Err(format!(
                        "In {} liegt nicht genau eine Projektdatei",
                        chosen.display()
                    ));
                }
            }
        } else {
            chosen.to_path_buf()
        };
        let file = std::path::absolute(file).map_err(|e| e.to_string())?;
        let loaded = project_file::load(&file).map_err(|e| e.to_string())?;
        Ok(opened(file, loaded))
    }

    fn adopt(&self, file: &Path) {
        let dirs = ProjectDirs::new(folder_of(file).to_path_buf());
        // Ein schreibgeschützter Ordner lässt sich öffnen, nur nicht ergänzen.
        let _ = dirs.create();
        self.current.saved_at(dirs);
        self.mark(folder_of(file), Some(file));
    }

    fn start_new(&self) {
        self.current.start_new(unix_now());
        match self.current.dirs() {
            Some(dirs) => self.mark(dirs.root(), None),
            None => self.closed(),
        }
    }

    fn autosave(&self, file: Option<&Path>, document: ProjectDocument) -> Option<AutosaveJob> {
        let (root, name) = match file {
            Some(file) => (folder_of(file).to_path_buf(), name_of(file)),
            None => (
                self.current.unsaved_session()?.root().to_path_buf(),
                UNTITLED.to_owned(),
            ),
        };
        // Ab jetzt, nicht erst im Auftrag: bis dahin kann der Stretch Cache schon aufräumen.
        let held = stretch_refs::hold(document.assets.iter().map(|a| a.path.clone()));
        Some(Box::new(move || {
            let _held = held;
            // Einen verschwundenen Projekt Ordner legt die Sicherung nicht wieder an.
            if !root.is_dir() {
                return Err(format!("{} ist nicht mehr da", root.display()));
            }
            let dir = ProjectDirs::new(root.clone()).backup();
            let text = project_file::encode(&document, &root).map_err(|e| e.to_string())?;
            backup::write(&dir, &name, unix_now(), text.as_bytes()).map_err(|e| e.to_string())?;
            backup::prune(&dir, &name, backup::KEEP);
            Ok(())
        }))
    }

    fn recovery(&self) -> Option<Recovery> {
        let markers = self.markers.as_ref()?;
        let stale = markers
            .stale
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        for marker in stale {
            match offer(&marker) {
                Some(recovery) => return Some(recovery),
                None => markers.forget(&marker.path),
            }
        }
        None
    }

    fn restore(&self, recovery: &Recovery) -> Result<Opened, String> {
        let root = root_of_backup(&recovery.backup)?;
        let too_large = || "Die Sicherung ist zu groß".to_owned();
        let meta = std::fs::metadata(&recovery.backup).map_err(|e| e.to_string())?;
        if meta.len() > project_file::MAX_BYTES {
            return Err(too_large());
        }
        let bytes = std::fs::read(&recovery.backup).map_err(|e| e.to_string())?;
        let loaded = project_file::decode(&bytes, root).map_err(|e| e.to_string())?;
        let file = recovery.file.as_deref().unwrap_or(&recovery.backup);
        Ok(opened(file.to_path_buf(), loaded))
    }

    fn resume(&self, recovery: &Recovery) {
        match &recovery.file {
            Some(file) => self.adopt(file),
            None => {
                if let Ok(root) = root_of_backup(&recovery.backup) {
                    let dirs = ProjectDirs::new(root.to_path_buf());
                    let _ = dirs.create();
                    self.current.resume_unsaved(dirs);
                    self.mark(root, None);
                }
            }
        }
        if let Some(markers) = &self.markers {
            markers.forget(&recovery.marker);
        }
    }

    fn dismiss(&self, recovery: &Recovery) {
        if let Some(markers) = &self.markers {
            markers.forget(&recovery.marker);
        }
    }

    fn closed(&self) {
        if let Some(markers) = &self.markers {
            running::clear(&markers.dir, markers.pid);
        }
    }
}

#[cfg(test)]
mod tests;
