//! Dateien und Ordner, die nur dem Nutzer gehören: Ordner mit 0700, Dateien mit 0600.
//!
//! Gemeinsam für `ui.conf`, `audio.conf`, `plugins.cache` und die Sitzungsordner, damit
//! niemand sonst auf dem Rechner Aufnahmen oder Plugin Pfade lesen kann, egal welche Umask gilt.
//! Windows kennt diese Rechte nicht, dort gelten die des Nutzerordners, in dem alles liegt.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Legt `dir` samt fehlenden Elternordnern mit 0700 an. Vorhandene Ordner bleiben unberührt,
/// ihre Rechte werden nicht geändert.
pub fn create_private_dir_all(dir: &Path) -> io::Result<()> {
    private_dir_builder().recursive(true).create(dir)
}

/// Legt genau einen Ordner mit 0700 an, ein vorhandener ist `AlreadyExists`.
pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    private_dir_builder().create(dir)
}

fn private_dir_builder() -> DirBuilder {
    #[cfg_attr(
        not(unix),
        expect(unused_mut, reason = "ohne Rechte bleibt er, wie er ist")
    )]
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
}

/// Öffnet eine neue Datei mit 0600 zum Schreiben, eine vorhandene ist `AlreadyExists`.
pub fn create_private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Schreibt `bytes` atomar nach `path`: erst in eine Nachbardatei mit eindeutigem Namen (PID und
/// Zähler) und Rechten 0600, dann `fsync` der Datei, `rename` und `fsync` des Ordners. Ein Absturz
/// lässt die alte Datei stehen, zwei gleichzeitige Schreiber erzeugen nie eine kaputte Datei, der
/// letzte gewinnt. Fehlende Ordner entstehen mit 0700.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
        _ => PathBuf::from("."),
    };
    create_private_dir_all(&dir)?;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(
        ".{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let tmp = PathBuf::from(tmp);
    let result = create_private_file(&tmp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&tmp, path));
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    // Erst das Sichern des Ordners macht das `rename` nach einem Absturz dauerhaft.
    sync_dir(&dir)
}

/// Sichert die Einträge des Ordners `dir` auf die Platte. Windows öffnet Ordner nicht als Datei
/// und kennt diesen Schritt nicht, dort passiert nichts.
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    if cfg!(unix) {
        File::open(dir)?.sync_all()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("arpeo-pfs-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[cfg(unix)]
    #[test]
    fn new_dirs_are_0700_and_existing_ones_stay_as_they_are() {
        let t = TempDir::new("dirs");
        let existing = t.0.join("alt");
        std::fs::create_dir(&existing).unwrap();
        std::fs::set_permissions(&existing, std::fs::Permissions::from_mode(0o755)).unwrap();
        let deep = existing.join("a/b");
        create_private_dir_all(&deep).unwrap();
        assert_eq!(mode(&existing), 0o755);
        assert_eq!(mode(&existing.join("a")), 0o700);
        assert_eq!(mode(&deep), 0o700);
        create_private_dir_all(&deep).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_creates_a_0600_file_in_a_0700_dir_and_leaves_no_temp() {
        let t = TempDir::new("file");
        let path = t.0.join("arpeo/x.conf");
        write_atomic(&path, b"eins").unwrap();
        write_atomic(&path, b"zwei").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"zwei");
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
        let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("x.conf")]);
    }

    #[test]
    fn parallel_writers_never_fail_and_never_leave_a_broken_file() {
        let t = TempDir::new("race");
        let path = t.0.join("race.conf");
        let payloads: Vec<Vec<u8>> = (b'a'..=b'd').map(|c| vec![c; 4096]).collect();
        let (path_ref, all) = (&path, &payloads);
        std::thread::scope(|s| {
            for payload in all {
                let path = path_ref;
                s.spawn(move || {
                    for _ in 0..300 {
                        write_atomic(path, payload).unwrap();
                        let read = std::fs::read(path).unwrap();
                        assert!(all.contains(&read), "kaputte Datei");
                    }
                });
            }
        });
        assert!(payloads.contains(&std::fs::read(&path).unwrap()));
    }
}
