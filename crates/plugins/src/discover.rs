//! Suche nach CLAP Dateien nach der CLAP Spezifikation für Linux.
//!
//! Gesucht wird in jedem Eintrag von `$CLAP_PATH` (durch `:` getrennt), dann in `~/.clap`,
//! `/usr/lib/clap` und `/usr/local/lib/clap`, darin rekursiv nach Dateien mit der Endung `.clap`.
//! Symbolische Links werden verfolgt, Schleifen und doppelte Treffer über Links fallen weg.
//! Läuft nie im Audio Thread.

use std::ffi::OsStr;
use std::path::PathBuf;

/// Systemordner nach der CLAP Spezifikation, in dieser Reihenfolge nach `~/.clap`.
pub const CLAP_SYSTEM_DIRS: [&str; 2] = ["/usr/lib/clap", "/usr/local/lib/clap"];

/// Die Suchordner aus `$CLAP_PATH` und `$HOME`. Leere und relative Einträge von `CLAP_PATH`
/// gelten nicht, doppelte Ordner stehen nur einmal in der Liste, an ihrer ersten Stelle.
pub fn clap_search_paths(clap_path: Option<&OsStr>, home: Option<&OsStr>) -> Vec<PathBuf> {
    let _ = (clap_path, home);
    Vec::new()
}

/// [`clap_search_paths`] aus der Umgebung des Prozesses.
pub fn default_clap_search_paths() -> Vec<PathBuf> {
    clap_search_paths(
        std::env::var_os("CLAP_PATH").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

/// Alle `*.clap` Dateien unter `dirs`, rekursiv. Fehlende oder unlesbare Ordner werden
/// übergangen. Dieselbe Datei über mehrere Wege (Links, doppelte Ordner) kommt nur einmal vor,
/// unter dem zuerst gefundenen Pfad. Die Liste ist je Suchordner nach Pfad sortiert.
pub fn find_clap_files(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let _ = dirs;
    Vec::new()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::Path;

    /// Ein frischer, leerer Ordner unter dem Temp Ordner, eindeutig je Test und Prozess.
    pub(crate) fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("rustdaw-plugins-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"x").unwrap();
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
