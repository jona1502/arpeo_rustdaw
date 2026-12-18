//! Suche nach CLAP Dateien nach der CLAP Spezifikation für Linux.
//!
//! Gesucht wird in jedem Eintrag von `$CLAP_PATH` (durch `:` getrennt), dann in `~/.clap`,
//! `/usr/lib/clap` und `/usr/local/lib/clap`, dann in eigenen Ordnern des Nutzers
//! ([`clap_search_paths_with`]), darin rekursiv nach Dateien mit der Endung `.clap`.
//! Symbolische Links werden verfolgt, Schleifen und doppelte Treffer über Links fallen weg.
//! Läuft nie im Audio Thread.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Systemordner nach der CLAP Spezifikation, in dieser Reihenfolge nach `~/.clap`.
pub const CLAP_SYSTEM_DIRS: [&str; 2] = ["/usr/lib/clap", "/usr/local/lib/clap"];

/// Tiefste Ordner Ebene unter einem Suchordner. Schützt vor sehr tiefen Bäumen.
const MAX_DEPTH: usize = 16;

/// Die Suchordner aus `$CLAP_PATH` und `$HOME`. Leere und relative Einträge von `CLAP_PATH`
/// gelten nicht, doppelte Ordner stehen nur einmal in der Liste, an ihrer ersten Stelle.
pub fn clap_search_paths(clap_path: Option<&OsStr>, home: Option<&OsStr>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut push = |dir: PathBuf| {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    };
    if let Some(list) = clap_path {
        for entry in std::env::split_paths(list) {
            if entry.is_absolute() {
                push(entry);
            }
        }
    }
    if let Some(home) = home.filter(|h| !h.is_empty()) {
        let home = Path::new(home);
        if home.is_absolute() {
            push(home.join(".clap"));
        }
    }
    for dir in CLAP_SYSTEM_DIRS {
        push(PathBuf::from(dir));
    }
    dirs
}

/// [`clap_search_paths`] aus der Umgebung des Prozesses.
pub fn default_clap_search_paths() -> Vec<PathBuf> {
    default_clap_search_paths_with(&[])
}

/// [`clap_search_paths`] mit eigenen Ordnern des Nutzers nach den Standardordnern. Relative
/// Pfade gelten nicht, Ordner, die schon in der Liste stehen, fallen weg.
pub fn clap_search_paths_with(
    clap_path: Option<&OsStr>,
    home: Option<&OsStr>,
    custom: &[PathBuf],
) -> Vec<PathBuf> {
    let mut dirs = clap_search_paths(clap_path, home);
    for dir in custom {
        if dir.is_absolute() && !dirs.contains(dir) {
            dirs.push(dir.clone());
        }
    }
    dirs
}

/// [`clap_search_paths_with`] aus der Umgebung des Prozesses.
pub fn default_clap_search_paths_with(custom: &[PathBuf]) -> Vec<PathBuf> {
    clap_search_paths_with(
        std::env::var_os("CLAP_PATH").as_deref(),
        std::env::var_os("HOME").as_deref(),
        custom,
    )
}

/// Alle `*.clap` Dateien unter `dirs`, rekursiv. Fehlende oder unlesbare Ordner werden
/// übergangen. Dieselbe Datei über mehrere Wege (Links, doppelte Ordner) kommt nur einmal vor,
/// unter dem zuerst gefundenen Pfad. Die Liste ist je Suchordner nach Pfad sortiert.
pub fn find_clap_files(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut walk = Walk {
        seen_dirs: HashSet::new(),
        seen_files: HashSet::new(),
        found: Vec::new(),
    };
    for dir in dirs {
        walk.dir(dir, 0);
    }
    walk.found
}

struct Walk {
    seen_dirs: HashSet<PathBuf>,
    seen_files: HashSet<PathBuf>,
    found: Vec<PathBuf>,
}

impl Walk {
    fn dir(&mut self, dir: &Path, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        // Über den echten Pfad erkennt der Lauf Schleifen aus Links.
        let Ok(real) = dir.canonicalize() else {
            return;
        };
        if !self.seen_dirs.insert(real) {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            // `metadata` folgt Links, ein kaputter Link fällt hier weg.
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                self.dir(&path, depth + 1);
            } else if meta.is_file() && path.extension() == Some(OsStr::new("clap")) {
                let real = path.canonicalize().unwrap_or_else(|_| path.clone());
                if self.seen_files.insert(real) {
                    self.found.push(path);
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Ein frischer, leerer Ordner unter dem Temp Ordner, eindeutig je Test und Prozess.
    pub(crate) fn temp_dir(name: &str) -> PathBuf {
        // Zähler im Namen: Tests im selben Prozess laufen parallel, gleiche Namen in
        // verschiedenen Modulen würden sich gegenseitig den Ordner löschen.
        static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("arpeo-plugins-{}-{n}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"x").unwrap();
    }

    #[test]
    fn search_paths_follow_the_clap_spec_order() {
        let got = clap_search_paths(
            Some(OsStr::new("/opt/a:relativ::/opt/b:/opt/a")),
            Some(OsStr::new("/home/u")),
        );
        assert_eq!(
            got,
            [
                "/opt/a",
                "/opt/b",
                "/home/u/.clap",
                "/usr/lib/clap",
                "/usr/local/lib/clap"
            ]
            .map(PathBuf::from)
        );
    }

    #[test]
    fn search_paths_without_env_are_the_system_dirs() {
        assert_eq!(
            clap_search_paths(None, Some(OsStr::new(""))),
            CLAP_SYSTEM_DIRS.map(PathBuf::from)
        );
        assert_eq!(
            clap_search_paths(None, None),
            CLAP_SYSTEM_DIRS.map(PathBuf::from)
        );
    }

    #[test]
    fn custom_dirs_come_after_the_defaults_without_duplicates_or_relative_paths() {
        let custom = [
            "/opt/mine",
            "relativ",
            "/usr/lib/clap",
            "/opt/mine",
            "/opt/other",
        ]
        .map(PathBuf::from);
        let got = clap_search_paths_with(None, Some(OsStr::new("/home/u")), &custom);
        assert_eq!(
            got,
            [
                "/home/u/.clap",
                "/usr/lib/clap",
                "/usr/local/lib/clap",
                "/opt/mine",
                "/opt/other"
            ]
            .map(PathBuf::from)
        );
        assert_eq!(
            clap_search_paths_with(None, None, &[]),
            clap_search_paths(None, None)
        );
    }

    #[test]
    fn custom_dirs_are_searched() {
        let root = temp_dir("custom");
        let a = root.join("mine/a.clap");
        touch(&a);
        let dirs = clap_search_paths_with(None, None, &[root.join("mine")]);
        assert!(find_clap_files(&dirs).contains(&a));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn finds_clap_files_recursively_and_ignores_others() {
        let root = temp_dir("find");
        let a = root.join("one/a.clap");
        let b = root.join("one/deep/er/b.clap");
        let c = root.join("two/c.clap");
        for p in [&a, &b, &c] {
            touch(p);
        }
        touch(&root.join("one/readme.txt"));
        touch(&root.join("one/x.clap.bak"));
        std::fs::create_dir_all(root.join("one/dir.clap")).unwrap();
        let got = find_clap_files(&[root.join("one"), root.join("two"), root.join("fehlt")]);
        assert_eq!(got, vec![a, b, c]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn clap_path_dirs_from_the_env_value_are_searched() {
        let root = temp_dir("env");
        let a = root.join("x/a.clap");
        let b = root.join("y/b.clap");
        touch(&a);
        touch(&b);
        let env = std::env::join_paths([root.join("y"), root.join("x")]).unwrap();
        let dirs = clap_search_paths(Some(&env), Some(OsStr::new("/nirgends")));
        let got = find_clap_files(&dirs);
        assert_eq!(&got[..2], &[b, a]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn links_do_not_loop_or_duplicate() {
        let root = temp_dir("links");
        let a = root.join("real/a.clap");
        touch(&a);
        std::os::unix::fs::symlink(root.join("real"), root.join("real/loop")).unwrap();
        std::os::unix::fs::symlink(&a, root.join("real/alias.clap")).unwrap();
        std::os::unix::fs::symlink(root.join("fehlt.clap"), root.join("real/broken.clap")).unwrap();
        let got = find_clap_files(&[root.join("real"), root.join("real")]);
        assert_eq!(got, vec![a]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
