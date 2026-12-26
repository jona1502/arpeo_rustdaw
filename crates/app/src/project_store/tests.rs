//! Wege, auf denen Daten verloren gehen könnten: fehlgeschlagenes oder abgebrochenes Speichern,
//! vorhandene Ziele, Namensgleichheit und eine laufende Aufnahme.

use std::fs;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use rustdaw_model::{AssetEntry, AssetId, ProjectDocument};
use rustdaw_ui::persist::{ProjectStore, SaveRequest};

use super::FileStore;
use crate::project_dirs::{AUDIO_FILES, BACKUP, BOUNCED_FILES, CurrentProject};

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("arpeo-store-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self, rest: &str) -> PathBuf {
        self.0.join(rest)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Store mit frischer Sitzung, darin eine Aufnahme.
fn session(t: &Tmp) -> (FileStore, CurrentProject, PathBuf) {
    let current = CurrentProject::with_sessions(t.path("unsaved"));
    current.start_new(1);
    let dirs = current.unsaved_session().unwrap();
    let take = dirs.audio_files().join("rec-1.wav");
    fs::write(&take, b"aufnahme").unwrap();
    (FileStore::new(current.clone()), current, take)
}

fn document(paths: &[&Path]) -> ProjectDocument {
    ProjectDocument {
        assets: paths
            .iter()
            .enumerate()
            .map(|(i, p)| AssetEntry {
                id: AssetId(i as u32),
                path: p.to_path_buf(),
            })
            .collect(),
        ..ProjectDocument::default()
    }
}

fn request(file: &Path, previous: Option<&Path>, paths: &[&Path]) -> SaveRequest {
    SaveRequest {
        file: file.to_path_buf(),
        previous: previous.map(Path::to_path_buf),
        document: document(paths),
        files: paths.iter().map(|p| p.to_path_buf()).collect(),
    }
}

#[test]
fn the_chosen_path_becomes_a_folder_with_the_file_inside() {
    let t = Tmp::new("target");
    let store = FileStore::new(CurrentProject::default());
    for chosen in ["Song", "Song.rustdaw", "Song/Song.rustdaw", "Song/Song"] {
        let target = store.target(&t.path(chosen), None).unwrap();
        assert_eq!(target.file, t.path("Song/Song.rustdaw"), "{chosen}");
        assert_eq!(target.question, None);
    }
    fs::write(t.path("datei"), b"x").unwrap();
    assert!(store.target(&t.path("datei"), None).is_err());
}

#[test]
fn an_existing_or_foreign_project_is_only_replaced_after_asking() {
    let t = Tmp::new("exists");
    let store = FileStore::new(CurrentProject::default());
    let file = t.path("Song/Song.rustdaw");
    fs::create_dir_all(t.path("Song")).unwrap();
    fs::write(&file, b"fremd").unwrap();
    let target = store.target(&t.path("Song"), None).unwrap();
    assert!(target.question.unwrap().contains("Song"));
    assert_eq!(
        store.target(&t.path("Song"), Some(&file)).unwrap().question,
        None
    );
    fs::rename(&file, t.path("Song/Anderes.rustdaw")).unwrap();
    let target = store.target(&t.path("Song"), None).unwrap();
    assert!(target.question.unwrap().contains("Anderes"));
    assert_eq!(fs::read(t.path("Song/Anderes.rustdaw")).unwrap(), b"fremd");
}

#[test]
fn first_save_moves_the_session_and_rewrites_the_paths() {
    let t = Tmp::new("first");
    let (store, current, take) = session(&t);
    let session_root = current.unsaved_session().unwrap().root().to_path_buf();
    let export = session_root.join(BOUNCED_FILES).join("mix.wav");
    fs::write(&export, b"mix").unwrap();
    let outside = t.path("extern.wav");
    fs::write(&outside, b"extern").unwrap();
    let file = t.path("Song/Song.rustdaw");

    let saved = store
        .save(&request(&file, None, &[&take, &outside]))
        .unwrap();

    let new_take = t.path("Song").join(AUDIO_FILES).join("rec-1.wav");
    assert_eq!(saved.document.assets[0].path, new_take);
    assert_eq!(saved.document.assets[1].path, outside, "externe bleiben");
    assert_eq!(saved.document.project.name, "Song");
    assert_eq!(fs::read(&new_take).unwrap(), b"aufnahme");
    assert!(t.path("Song").join(BOUNCED_FILES).join("mix.wav").exists());
    assert!(t.path("Song").join(BACKUP).is_dir());
    assert!(take.exists(), "die Quelle bleibt bis release");
    assert_eq!(current.dirs().unwrap().root(), t.path("Song"));
    assert_eq!(current.unsaved_session(), None);
    let loaded = crate::project_file::load(&file).unwrap();
    assert_eq!(loaded.document.assets[0].path, new_take);
    let text = fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("\"Audio Files/rec-1.wav\""),
        "relativ: {text}"
    );

    store.release(saved.release.as_ref().unwrap());
    assert!(!session_root.exists());
    assert_eq!(fs::read(&new_take).unwrap(), b"aufnahme");
}

#[test]
fn a_failed_write_keeps_the_old_file_and_the_session() {
    let t = Tmp::new("fail");
    let (store, current, take) = session(&t);
    // Ein Ordner unter dem Namen der Projektdatei: das Schreiben scheitert nach dem Verschieben.
    let file = t.path("Song/Song.rustdaw");
    fs::create_dir_all(&file).unwrap();
    let before = current.dirs();
    assert!(store.save(&request(&file, None, &[&take])).is_err());
    assert_eq!(fs::read(&take).unwrap(), b"aufnahme");
    assert_eq!(current.dirs(), before, "weiter in der Sitzung");
    assert!(!t.path("Song").join(AUDIO_FILES).join("rec-1.wav").exists());
}

#[test]
fn a_full_or_locked_target_keeps_everything() {
    let t = Tmp::new("locked");
    let (store, current, take) = session(&t);
    let audio = t.path("Song").join(AUDIO_FILES);
    fs::create_dir_all(t.path("Song")).unwrap();
    fs::write(t.path("Song/Song.rustdaw"), b"alt").unwrap();
    // Eine Datei statt des Ordners scheitert auch als root, anders als entzogene Rechte.
    fs::write(&audio, b"belegt").unwrap();
    let result = store.save(&request(&t.path("Song/Song.rustdaw"), None, &[&take]));
    assert!(result.is_err());
    assert_eq!(fs::read(t.path("Song/Song.rustdaw")).unwrap(), b"alt");
    assert_eq!(fs::read(&take).unwrap(), b"aufnahme");
    assert!(current.unsaved_session().is_some());
}

#[test]
fn a_new_folder_is_removed_again_when_saving_fails() {
    let t = Tmp::new("cleanup");
    let (store, _, take) = session(&t);
    let mut bad = request(&t.path("Neu/Neu.rustdaw"), None, &[&take]);
    // Zwei Einträge mit derselben Kennung: die Datei ließe sich nicht laden und entsteht nicht.
    bad.document.assets.push(bad.document.assets[0].clone());
    assert!(store.save(&bad).is_err());
    assert!(!t.path("Neu").exists());
    assert_eq!(fs::read(&take).unwrap(), b"aufnahme");
}

#[test]
fn a_file_of_the_same_name_in_the_target_is_not_overwritten() {
    let t = Tmp::new("collision");
    let (store, _, take) = session(&t);
    let audio = t.path("Song").join(AUDIO_FILES);
    fs::create_dir_all(&audio).unwrap();
    fs::write(audio.join("rec-1.wav"), b"fremd").unwrap();
    let saved = store
        .save(&request(&t.path("Song/Song.rustdaw"), None, &[&take]))
        .unwrap();
    assert_eq!(saved.document.assets[0].path, audio.join("rec-1-2.wav"));
    assert_eq!(fs::read(audio.join("rec-1.wav")).unwrap(), b"fremd");
    assert_eq!(fs::read(audio.join("rec-1-2.wav")).unwrap(), b"aufnahme");
}

#[test]
fn saving_again_during_a_recording_touches_no_audio() {
    let t = Tmp::new("recording");
    let (store, current, take) = session(&t);
    let file = t.path("Song/Song.rustdaw");
    let saved = store.save(&request(&file, None, &[&take])).unwrap();
    store.release(saved.release.as_ref().unwrap());
    // Die Aufnahme schreibt in den Ordner des Projekts und wächst während des Speicherns.
    let running = current.dirs().unwrap().audio_files().join("rec-2.wav");
    let mut writer = fs::File::create(&running).unwrap();
    writer.write_all(b"laeuft").unwrap();
    let path = saved.document.assets[0].path.clone();
    let again = store.save(&request(&file, Some(&file), &[&path])).unwrap();
    writer.write_all(b" noch").unwrap();
    assert!(again.moved.is_empty());
    assert!(again.release.is_none());
    assert_eq!(fs::read(&running).unwrap(), b"laeuft noch");
}

#[test]
fn save_as_copies_and_leaves_the_old_project_complete() {
    let t = Tmp::new("saveas");
    let (store, current, take) = session(&t);
    let old = t.path("Alt/Alt.rustdaw");
    let saved = store.save(&request(&old, None, &[&take])).unwrap();
    store.release(saved.release.as_ref().unwrap());
    let path = saved.document.assets[0].path.clone();
    let undo_only = t.path("Alt").join(AUDIO_FILES).join("nur-undo.wav");
    fs::write(&undo_only, b"undo").unwrap();
    let old_text = fs::read(&old).unwrap();

    let new = t.path("Neu/Neu.rustdaw");
    let mut req = request(&new, Some(&old), &[&path]);
    req.files.push(undo_only.clone());
    let as_new = store.save(&req).unwrap();

    assert!(
        as_new.release.is_none(),
        "nie Dateien des alten Projekts löschen"
    );
    assert_eq!(fs::read(&old).unwrap(), old_text);
    assert_eq!(fs::read(&path).unwrap(), b"aufnahme");
    assert_eq!(as_new.moved.len(), 2);
    let copy = t.path("Neu").join(AUDIO_FILES).join("rec-1.wav");
    assert_eq!(as_new.document.assets[0].path, copy);
    assert_eq!(fs::read(&copy).unwrap(), b"aufnahme");
    assert!(
        t.path("Neu")
            .join(AUDIO_FILES)
            .join("nur-undo.wav")
            .exists()
    );
    assert_eq!(current.dirs().unwrap().root(), t.path("Neu"));
}

#[test]
fn a_missing_audio_file_does_not_stop_saving_or_loading() {
    let t = Tmp::new("missing");
    let (store, current, _) = session(&t);
    let gone = current
        .unsaved_session()
        .unwrap()
        .audio_files()
        .join("weg.wav");
    let file = t.path("Song/Song.rustdaw");
    let saved = store.save(&request(&file, None, &[&gone])).unwrap();
    let expected = t.path("Song").join(AUDIO_FILES).join("weg.wav");
    assert_eq!(saved.document.assets[0].path, expected);
    let opened = store.load(&file).unwrap();
    assert_eq!(opened.missing, vec![expected]);
    assert_eq!(opened.document.assets.len(), 1, "der Verweis bleibt");
}

#[test]
fn a_vanished_project_folder_is_not_recreated_silently() {
    let t = Tmp::new("vanished");
    let (store, _, take) = session(&t);
    let file = t.path("Song/Song.rustdaw");
    store.save(&request(&file, None, &[&take])).unwrap();
    fs::rename(t.path("Song"), t.path("woanders")).unwrap();
    let error = store.save(&request(&file, Some(&file), &[])).unwrap_err();
    assert!(error.contains("Speichern unter"), "{error}");
    assert!(!t.path("Song").exists());
}

#[test]
fn a_target_inside_the_session_is_refused() {
    let t = Tmp::new("inside");
    let (store, current, take) = session(&t);
    let inside = current
        .unsaved_session()
        .unwrap()
        .root()
        .join("Song/Song.rustdaw");
    assert!(store.save(&request(&inside, None, &[&take])).is_err());
    assert_eq!(fs::read(&take).unwrap(), b"aufnahme");
}

#[test]
fn loading_takes_the_folder_too_and_changes_nothing() {
    let t = Tmp::new("load");
    let (store, current, take) = session(&t);
    let file = t.path("Song/Song.rustdaw");
    store.save(&request(&file, None, &[&take])).unwrap();
    current.start_new(5);
    let before = current.dirs();
    let opened = store.load(&t.path("Song")).unwrap();
    assert_eq!(opened.file, file);
    assert_eq!(current.dirs(), before, "erst adopt wechselt");
    store.adopt(&opened.file);
    assert_eq!(current.dirs().unwrap().root(), t.path("Song"));
    fs::write(t.path("leer.rustdaw"), b"kein Projekt").unwrap();
    assert!(store.load(&t.path("leer.rustdaw")).is_err());
}

#[cfg(unix)]
#[test]
fn files_stay_when_the_new_file_is_in_place_but_the_write_reports_an_error() {
    let t = Tmp::new("dirsync");
    let (store, _, take) = session(&t);
    let root = t.path("Song");
    fs::create_dir(&root).unwrap();
    // Schreiben und Umbenennen gehen, erst das Sichern des Ordners scheitert (nicht lesbar).
    fs::set_permissions(&root, fs::Permissions::from_mode(0o300)).unwrap();
    if fs::read_dir(&root).is_ok() {
        eprintln!("übersprungen: root darf trotz entzogener Rechte alles");
        return;
    }
    let file = root.join("Song.rustdaw");

    let result = store.save(&request(&file, None, &[&take]));
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();

    assert!(result.is_err(), "nicht sicher auf der Platte");
    let written = fs::read_to_string(&file).unwrap();
    assert!(written.contains("Audio Files/rec-1.wav"), "{written}");
    let target = t.path("Song/Audio Files/rec-1.wav");
    assert_eq!(fs::read(&target).unwrap(), b"aufnahme");
    assert!(take.exists(), "die Quelle bleibt auch");
}

#[test]
fn a_missing_file_of_the_session_is_reported_as_moved() {
    let t = Tmp::new("missing-moved");
    let (store, current, take) = session(&t);
    let gone = current
        .unsaved_session()
        .unwrap()
        .audio_files()
        .join("weg.wav");
    let file = t.path("Song/Song.rustdaw");
    let saved = store.save(&request(&file, None, &[&take, &gone])).unwrap();
    // Sonst gälte das gespeicherte Projekt in der Oberfläche sofort wieder als geändert.
    let to = t.path("Song/Audio Files/weg.wav");
    assert_eq!(saved.document.assets[1].path, to);
    assert!(saved.moved.iter().any(|m| m.from == gone && m.to == to));
    let release = saved.release.expect("die Sitzung zieht um");
    assert!(release.moved.iter().all(|m| m.from != gone));
}

mod autosave;

/// Eine eingefrorene Spur zieht mit ihrer Datei um. Ohne Datei taut sie beim Öffnen auf, statt
/// zu schweigen.
#[test]
fn a_frozen_track_keeps_its_file_or_thaws() {
    let t = Tmp::new("frozen");
    let (store, _, take) = session(&t);
    let render = take.with_file_name("spur-0-1.wav");
    fs::write(&render, b"render").unwrap();
    let file = t.path("Song/Song.rustdaw");
    let mut request = request(&file, None, &[&take]);
    let mut track = rustdaw_model::Track::new(
        rustdaw_model::TrackId(0),
        "Bass",
        rustdaw_model::Rgb(0, 0, 0),
        rustdaw_model::TrackKind::Midi,
    );
    track.frozen = Some(rustdaw_model::FrozenTrack {
        path: render.clone(),
        hash: 1,
        bpm: 120.0,
        frames: 10,
        sample_rate: 48_000,
    });
    request.document.project.tracks.push(track);
    request.files.push(render);

    let saved = store.save(&request).unwrap();
    let moved = t.path("Song").join(AUDIO_FILES).join("spur-0-1.wav");
    let path = |d: &ProjectDocument| d.project.tracks[0].frozen.as_ref().map(|f| f.path.clone());
    assert_eq!(path(&saved.document), Some(moved.clone()));
    let opened = store.load(&file).unwrap();
    assert_eq!(path(&opened.document), Some(moved.clone()));
    assert!(opened.repairs.is_empty());

    fs::remove_file(&moved).unwrap();
    let opened = store.load(&file).unwrap();
    assert_eq!(path(&opened.document), None);
    assert_eq!(opened.repairs.len(), 1, "{:?}", opened.repairs);
}
