//! Sicherungen, Autosave und Wiederherstellung.

use super::*;
use crate::{backup, running};

fn backups(folder: &Path, name: &str) -> Vec<PathBuf> {
    backup::list(&folder.join(BACKUP), name)
}

#[test]
fn every_save_keeps_the_previous_state_in_backup() {
    let t = Tmp::new("backup");
    let (store, _, take) = session(&t);
    let file = t.path("Song/Song.rustdaw");
    let moved = t.path("Song/Audio Files/rec-1.wav");
    store.save(&request(&file, None, &[&take])).unwrap();
    assert!(backups(&t.path("Song"), "Song").is_empty());
    let first = fs::read(&file).unwrap();

    let mut again = request(&file, Some(&file), &[&moved]);
    again.document.master_volume_db = -6.0;
    store.save(&again).unwrap();
    let kept = backups(&t.path("Song"), "Song");
    assert_eq!(kept.len(), 1);
    assert_eq!(fs::read(&kept[0]).unwrap(), first);
}

#[test]
fn a_save_without_its_backup_keeps_the_old_file() {
    let t = Tmp::new("nobackup");
    let (store, _, take) = session(&t);
    let file = t.path("Song/Song.rustdaw");
    let moved = t.path("Song/Audio Files/rec-1.wav");
    store.save(&request(&file, None, &[&take])).unwrap();
    let first = fs::read(&file).unwrap();
    fs::remove_dir(t.path("Song/Backup")).unwrap();
    fs::write(t.path("Song/Backup"), b"kein Ordner").unwrap();

    let mut again = request(&file, Some(&file), &[&moved]);
    again.document.master_volume_db = -6.0;
    assert!(store.save(&again).is_err());
    assert_eq!(fs::read(&file).unwrap(), first);
}

#[test]
fn autosave_goes_to_backup_and_never_over_the_project_file() {
    let t = Tmp::new("autosave");
    let (store, _, take) = session(&t);
    let file = t.path("Song/Song.rustdaw");
    let moved = t.path("Song/Audio Files/rec-1.wav");
    store.save(&request(&file, None, &[&take])).unwrap();
    let saved = fs::read(&file).unwrap();
    let mut changed = document(&[&moved]);
    changed.master_volume_db = -12.0;

    for _ in 0..backup::KEEP + 2 {
        store.autosave(Some(&file), changed.clone()).unwrap()().unwrap();
    }
    assert_eq!(fs::read(&file).unwrap(), saved);
    let kept = backups(&t.path("Song"), "Song");
    assert_eq!(kept.len(), backup::KEEP);
    let text = fs::read_to_string(&kept[0]).unwrap();
    assert!(
        text.contains("\"Audio Files/rec-1.wav\""),
        "relativ: {text}"
    );
}

#[test]
fn an_unsaved_project_is_autosaved_into_its_session() {
    let t = Tmp::new("autosave-session");
    let (store, current, take) = session(&t);
    store.autosave(None, document(&[&take])).unwrap()().unwrap();
    let root = current.unsaved_session().unwrap().root().to_path_buf();
    assert_eq!(backups(&root, "Unbenannt").len(), 1);
    // Ohne Sitzung gibt es keinen Ort.
    let none = FileStore::new(CurrentProject::default());
    assert!(none.autosave(None, document(&[])).is_none());
}

#[test]
fn autosave_never_recreates_a_vanished_project_folder() {
    let t = Tmp::new("autosave-gone");
    let store = FileStore::new(CurrentProject::default());
    let file = t.path("weg/weg.rustdaw");
    assert!(store.autosave(Some(&file), document(&[])).unwrap()().is_err());
    assert!(!t.path("weg").exists());
}

/// Eine Prozess Nummer, die es nicht gibt.
const DEAD: u32 = u32::MAX - 1;

/// Ein abgestürzter Prozess mit dem Projekt in `root`.
fn crashed(t: &Tmp, root: &Path, file: Option<&Path>) {
    running::set(&t.path("running"), DEAD, root, file);
}

fn restarted(t: &Tmp, current: CurrentProject) -> FileStore {
    FileStore::new(current).with_recovery(t.path("running"))
}

#[test]
fn after_a_crash_the_unsaved_session_is_offered_and_resumed() {
    let t = Tmp::new("recover-session");
    let (store, current, take) = session(&t);
    store.autosave(None, document(&[&take])).unwrap()().unwrap();
    let root = current.unsaved_session().unwrap().root().to_path_buf();
    crashed(&t, &root, None);

    let next = CurrentProject::with_sessions(t.path("unsaved"));
    next.start_new(2);
    let store = restarted(&t, next.clone());
    let recovery = store.recovery().expect("ein Angebot");
    assert_eq!(recovery.file, None);
    assert!(
        recovery.label.starts_with("Unbenannt"),
        "{}",
        recovery.label
    );
    let opened = store.restore(&recovery).unwrap();
    assert_eq!(opened.document.assets, document(&[&take]).assets);
    assert!(opened.missing.is_empty());
    store.resume(&recovery);
    assert_eq!(next.unsaved_session().unwrap().root(), root);
    assert!(!recovery.marker.exists(), "nicht noch einmal anbieten");
}

#[test]
fn a_backup_older_than_the_project_file_is_not_offered() {
    let t = Tmp::new("recover-old");
    let (store, _, take) = session(&t);
    let file = t.path("Song/Song.rustdaw");
    let moved = t.path("Song/Audio Files/rec-1.wav");
    store.save(&request(&file, None, &[&take])).unwrap();
    store.save(&request(&file, Some(&file), &[&moved])).unwrap();
    crashed(&t, &t.path("Song"), Some(&file));
    assert_eq!(restarted(&t, CurrentProject::default()).recovery(), None);
}

#[test]
fn a_newer_autosave_is_offered_and_can_be_declined() {
    let t = Tmp::new("recover-newer");
    let (store, _, take) = session(&t);
    let file = t.path("Song/Song.rustdaw");
    store.save(&request(&file, None, &[&take])).unwrap();
    let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(hour_ago)
        .unwrap();
    store.autosave(Some(&file), document(&[])).unwrap()().unwrap();
    crashed(&t, &t.path("Song"), Some(&file));

    let store = restarted(&t, CurrentProject::default());
    let recovery = store.recovery().expect("ein Angebot");
    assert_eq!(recovery.file, Some(file));
    store.dismiss(&recovery);
    assert!(!recovery.marker.exists());
    assert!(recovery.backup.exists(), "die Sicherung bleibt");
}

// `process_alive` liest `/proc`.
#[cfg(target_os = "linux")]
#[test]
fn a_running_process_is_not_a_crash_and_a_clean_end_leaves_no_marker() {
    let t = Tmp::new("recover-alive");
    let (store, current, take) = session(&t);
    store.autosave(None, document(&[&take])).unwrap()().unwrap();
    let root = current.unsaved_session().unwrap().root().to_path_buf();
    // Prozess 1 läuft immer.
    running::set(&t.path("running"), 1, &root, None);
    let store = restarted(&t, current);
    assert_eq!(store.recovery(), None);
    let own = t.path("running").join(std::process::id().to_string());
    assert!(own.exists());
    store.closed();
    assert!(!own.exists());
}

#[test]
fn a_half_written_backup_stays_out_of_the_move() {
    let t = Tmp::new("part");
    let (store, current, take) = session(&t);
    let backup_dir = current.unsaved_session().unwrap().backup();
    // Eine laufende Sicherung benennt sie gleich um, das Speichern darf nicht daran hängen.
    fs::write(backup_dir.join(".backup-1.part"), b"halb").unwrap();
    store
        .save(&request(&t.path("Song/Song.rustdaw"), None, &[&take]))
        .unwrap();
    assert!(!t.path("Song/Backup/.backup-1.part").exists());
}

#[cfg(unix)]
#[test]
fn a_backup_that_cannot_be_written_costs_no_older_one() {
    let t = Tmp::new("backup-fails");
    let (store, _, take) = session(&t);
    let file = t.path("Song/Song.rustdaw");
    let moved = t.path("Song/Audio Files/rec-1.wav");
    store.save(&request(&file, None, &[&take])).unwrap();
    for _ in 0..backup::KEEP {
        store.autosave(Some(&file), document(&[])).unwrap()().unwrap();
    }
    let kept = backups(&t.path("Song"), "Song");
    let saved = fs::read(&file).unwrap();
    // Wie ein voller Datenträger: im Ordner lässt sich nichts Neues anlegen.
    let dir = t.path("Song/Backup");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
    if fs::write(dir.join("probe"), b"").is_ok() {
        eprintln!("übersprungen: root darf trotz entzogener Rechte alles");
        return;
    }

    let autosaved = store.autosave(Some(&file), document(&[])).unwrap()();
    let mut again = request(&file, Some(&file), &[&moved]);
    again.document.master_volume_db = -6.0;
    let result = store.save(&again);
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();

    assert!(autosaved.is_err());
    assert!(result.is_err());
    assert_eq!(backups(&t.path("Song"), "Song"), kept);
    assert_eq!(fs::read(&file).unwrap(), saved);
}

#[test]
fn an_autosave_holds_its_files_until_it_is_written() {
    let t = Tmp::new("autosave-hold");
    let (store, _, take) = session(&t);
    let job = store.autosave(None, document(&[&take])).unwrap();
    assert!(
        crate::stretch_refs::is_held(&take),
        "noch steht sie in keinem gespeicherten Stand"
    );
    job().unwrap();
    assert!(!crate::stretch_refs::is_held(&take));
}
