//! Was ein gespeicherter Stand nennt, darf der Cache nicht löschen (Issue #334).

use std::os::unix::fs::PermissionsExt;

use super::*;

/// Ein Projekt Ordner mit `Audio Files`, weg am Ende des Tests.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("arpeo-saved-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Audio Files")).unwrap();
        Self(root)
    }

    fn audio(&self) -> PathBuf {
        self.0.join("Audio Files")
    }

    /// Schreibt eine Projektdatei, die `asset` nennt, wie sie in der Datei steht.
    fn state(&self, file: &str, asset: &str) -> PathBuf {
        let path = self.0.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text =
            format!(r#"{{"format":"arpeo","assets":[{{"id":1,"path":"Audio Files/{asset}"}}]}}"#);
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Ein Cache, dessen Dateien alle schon in Benutzung waren.
fn used(folder: &Folder, names: &[&str]) -> (StretchCache, Vec<PathBuf>) {
    let cache = StretchCache::new(folder.audio());
    let files: Vec<PathBuf> = names.iter().map(|n| folder.audio().join(n)).collect();
    for file in &files {
        std::fs::write(file, b"x").unwrap();
        cache.record(file);
    }
    let all: HashSet<PathBuf> = files.iter().cloned().collect();
    assert_eq!(cache.release_unused(&all), 0);
    (cache, files)
}

#[test]
fn a_file_named_by_the_saved_project_is_never_deleted() {
    let folder = Folder::new("project");
    let (cache, files) = used(&folder, &["kept.wav", "other.wav"]);
    // Gespeichert, dann Clip weg und Redo verworfen: nichts im laufenden Projekt nennt sie.
    folder.state("Song.rustdaw", "kept.wav");
    assert_eq!(cache.release_unused(&HashSet::new()), 1);
    assert!(files[0].exists(), "das gespeicherte Projekt braucht sie");
    assert!(!files[1].exists());
    // Auch nach dem nächsten Speichern ohne sie bleibt sie.
    folder.state("Song.rustdaw", "neu.wav");
    assert_eq!(cache.release_unused(&HashSet::new()), 0);
    assert!(files[0].exists());
}

#[test]
fn a_file_named_only_by_a_backup_is_never_deleted() {
    let folder = Folder::new("backup");
    let (cache, files) = used(&folder, &["kept.wav"]);
    folder.state("Backup/Song 2026-03-01 12-00-00.rustdaw", "kept.wav");
    assert_eq!(cache.release_unused(&HashSet::new()), 0);
    assert!(files[0].exists());
}

#[test]
fn a_saved_state_that_cannot_be_read_keeps_everything() {
    let folder = Folder::new("unreadable");
    let (cache, files) = used(&folder, &["a.wav"]);
    let state = folder.state("Song.rustdaw", "b.wav");
    std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o000)).unwrap();
    assert_eq!(cache.release_unused(&HashSet::new()), 0);
    assert!(files[0].exists());
    // Wieder lesbar, nennt die Datei nicht: jetzt darf sie weg.
    std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(cache.release_unused(&HashSet::new()), 1);
    assert!(!files[0].exists());
}

#[test]
fn a_name_with_quotes_is_found_as_the_file_writes_it() {
    let folder = Folder::new("quotes");
    let (cache, files) = used(&folder, &["sag \"ja\".wav"]);
    folder.state("Song.rustdaw", r#"sag \"ja\".wav"#);
    assert_eq!(cache.release_unused(&HashSet::new()), 0);
    assert!(files[0].exists());
}

#[test]
fn a_file_a_running_job_reads_is_not_deleted_until_the_job_is_done() {
    let folder = Folder::new("job");
    let (cache, files) = used(&folder, &["source.wav"]);
    let first = crate::stretch_refs::hold([files[0].clone()]);
    // Zwei Aufträge an derselben Datei, auch über einen anderen Weg genannt.
    let other_way = folder.audio().join("..").join("Audio Files/source.wav");
    let second = crate::stretch_refs::hold([other_way]);
    assert_eq!(cache.release_unused(&HashSet::new()), 0);
    drop(first);
    assert_eq!(cache.release_unused(&HashSet::new()), 0, "einer liest noch");
    assert!(files[0].exists());
    drop(second);
    assert_eq!(cache.release_unused(&HashSet::new()), 1);
    assert!(!files[0].exists());
}
