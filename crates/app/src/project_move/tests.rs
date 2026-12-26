//! Datenverlust Wege beim Verschieben: Namen, die es schon gibt, Abbruch in der Mitte,
//! fehlgeschlagenes Schreiben und eine Datei, die während des Verschiebens weiter wächst.

use std::fs;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use super::*;

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("arpeo-mv-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::create_dir_all(dir.join("dst")).unwrap();
        Self(dir)
    }

    fn src(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join("src").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }

    fn dst(&self) -> PathBuf {
        self.0.join("dst")
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        #[cfg(unix)]
        let _ = fs::set_permissions(self.0.join("dst"), fs::Permissions::from_mode(0o700));
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn read(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap()
}

#[cfg(unix)]
#[test]
fn link_mode_keeps_the_source_until_release() {
    let t = Tmp::new("link");
    let a = t.src("rec-1.wav", b"eins");
    let mut transfer = Transfer::default();
    let to = transfer.place(&a, &t.dst(), Mode::Link).unwrap();
    assert_eq!(to, t.dst().join("rec-1.wav"));
    assert_eq!(read(&a), b"eins", "die Quelle bleibt bis release");
    assert_eq!(
        fs::metadata(&a).unwrap().ino(),
        fs::metadata(&to).unwrap().ino()
    );
    assert!(release(transfer.moved(), None).is_empty());
    assert!(!a.exists());
    assert_eq!(read(&to), b"eins");
}

#[test]
fn copy_mode_makes_an_own_file() {
    let t = Tmp::new("copy");
    let a = t.src("a.wav", b"eins");
    let mut transfer = Transfer::default();
    let to = transfer.place(&a, &t.dst(), Mode::Copy).unwrap();
    #[cfg(unix)]
    assert_ne!(
        fs::metadata(&a).unwrap().ino(),
        fs::metadata(&to).unwrap().ino()
    );
    fs::write(&a, b"neu").unwrap();
    assert_eq!(read(&to), b"eins");
    let names: Vec<_> = fs::read_dir(t.dst()).unwrap().collect();
    assert_eq!(names.len(), 1, "keine Zwischendatei bleibt");
}

#[test]
fn an_existing_other_file_is_never_overwritten() {
    let t = Tmp::new("collide");
    let a = t.src("a.wav", b"meins");
    fs::write(t.dst().join("a.wav"), b"fremd").unwrap();
    fs::write(t.dst().join("a-2.wav"), b"auch fremd").unwrap();
    for mode in [Mode::Link, Mode::Copy] {
        let mut transfer = Transfer::default();
        let to = transfer.place(&a, &t.dst(), mode).unwrap();
        assert_eq!(read(&to), b"meins");
        assert_eq!(read(&t.dst().join("a.wav")), b"fremd");
        assert_eq!(read(&t.dst().join("a-2.wav")), b"auch fremd");
        transfer.undo();
    }
}

#[test]
fn an_identical_file_is_reused_and_survives_undo() {
    let t = Tmp::new("reuse");
    let a = t.src("a.wav", b"gleich");
    let there = t.dst().join("a.wav");
    fs::write(&there, b"gleich").unwrap();
    let mut transfer = Transfer::default();
    assert_eq!(transfer.place(&a, &t.dst(), Mode::Link).unwrap(), there);
    transfer.undo();
    assert_eq!(read(&there), b"gleich", "war schon da, bleibt");
}

#[test]
fn an_interrupted_transfer_is_undone_without_loss() {
    let t = Tmp::new("interrupt");
    let a = t.src("a.wav", b"eins");
    let missing = t.0.join("src/weg.wav");
    let mut transfer = Transfer::default();
    let to = transfer.place(&a, &t.dst(), Mode::Link).unwrap();
    assert!(transfer.place(&missing, &t.dst(), Mode::Link).is_err());
    transfer.undo();
    assert!(!to.exists());
    assert_eq!(read(&a), b"eins");
}

#[test]
fn a_failed_write_leaves_source_and_target_folder_alone() {
    let t = Tmp::new("readonly");
    let a = t.src("a.wav", b"eins");
    // Eine Datei statt des Ordners scheitert auch als root, anders als entzogene Rechte.
    let blocked = t.dst().join("belegt");
    fs::write(&blocked, b"zwei").unwrap();
    for mode in [Mode::Link, Mode::Copy] {
        let mut transfer = Transfer::default();
        assert!(transfer.place(&a, &blocked, mode).is_err(), "{mode:?}");
        transfer.undo();
    }
    assert_eq!(read(&a), b"eins");
    assert_eq!(read(&blocked), b"zwei");
    assert_eq!(fs::read_dir(t.dst()).unwrap().count(), 1);
}

#[test]
fn a_growing_recording_keeps_writing_into_the_linked_file() {
    let t = Tmp::new("record");
    let a = t.src("rec-9.wav", b"anfang");
    let mut writer = fs::OpenOptions::new().append(true).open(&a).unwrap();
    let mut transfer = Transfer::default();
    let to = transfer.place(&a, &t.dst(), Mode::Link).unwrap();
    writer.write_all(b"-weiter").unwrap();
    assert!(release(transfer.moved(), None).is_empty());
    writer.write_all(b"-ende").unwrap();
    assert_eq!(read(&to), b"anfang-weiter-ende");
}

#[test]
fn release_keeps_a_source_whose_copy_fell_behind() {
    let t = Tmp::new("behind");
    let a = t.src("rec-9.wav", b"anfang");
    let mut transfer = Transfer::default();
    let to = transfer.place(&a, &t.dst(), Mode::Copy).unwrap();
    fs::write(&a, b"anfang und mehr").unwrap();
    assert_eq!(release(transfer.moved(), None), vec![a.clone()]);
    assert_eq!(read(&a), b"anfang und mehr");
    assert_eq!(read(&to), b"anfang");
}

#[test]
fn release_keeps_a_source_whose_target_is_gone() {
    let t = Tmp::new("gone");
    let a = t.src("a.wav", b"eins");
    let mut transfer = Transfer::default();
    let to = transfer.place(&a, &t.dst(), Mode::Copy).unwrap();
    fs::remove_file(&to).unwrap();
    assert_eq!(release(transfer.moved(), None), vec![a.clone()]);
    assert_eq!(read(&a), b"eins");
}

#[test]
fn release_removes_only_empty_folders_below_the_root() {
    let t = Tmp::new("empty");
    let a = t.src("Audio Files/a.wav", b"eins");
    let keep = t.src("Backup/bleibt.rustdaw", b"x");
    fs::create_dir_all(t.0.join("src/Bounced Files")).unwrap();
    let mut transfer = Transfer::default();
    transfer.place(&a, &t.dst(), Mode::Link).unwrap();
    release(transfer.moved(), Some(&t.0.join("src")));
    assert!(!t.0.join("src/Audio Files").exists());
    assert!(!t.0.join("src/Bounced Files").exists());
    assert_eq!(read(&keep), b"x");
    assert!(t.0.join("src").exists());
}

#[cfg(unix)]
#[test]
fn files_below_lists_nested_files_and_skips_links() {
    let t = Tmp::new("below");
    let a = t.src("a.wav", b"1");
    let b = t.src("sub/b.wav", b"2");
    std::os::unix::fs::symlink("/etc/hostname", t.0.join("src/link.wav")).unwrap();
    assert_eq!(files_below(&t.0.join("src")).unwrap(), vec![a, b]);
    assert!(files_below(&t.0.join("nichts")).unwrap().is_empty());
}

#[test]
fn same_content_compares_bytes() {
    let t = Tmp::new("same");
    let a = t.src("a", &vec![7u8; 200_000]);
    let mut other = vec![7u8; 200_000];
    other[199_999] = 8;
    let b = t.src("b", &other);
    let c = t.src("c", &vec![7u8; 200_000]);
    assert!(!same_content(&a, &b).unwrap());
    assert!(same_content(&a, &c).unwrap());
    assert!(!same_content(&a, &t.0.join("src")).unwrap());
    assert!(same_content(&a, &t.0.join("fehlt")).is_err());
}

#[cfg(unix)]
#[test]
fn release_never_deletes_the_only_name_of_a_file() {
    let t = Tmp::new("alias");
    let a = t.src("a.wav", b"eins");
    std::os::unix::fs::symlink(t.0.join("src"), t.0.join("alias")).unwrap();
    let mut transfer = Transfer::default();
    // Ziel ist derselbe Ordner, einmal direkt und einmal über einen Link.
    let direct = transfer.place(&a, &t.0.join("src"), Mode::Link).unwrap();
    assert_eq!(direct, a);
    let aliased = transfer.place(&a, &t.0.join("alias"), Mode::Link).unwrap();
    assert!(release(transfer.moved(), None).is_empty());
    assert_eq!(read(&a), b"eins");
    assert_eq!(read(&aliased), b"eins");
}
