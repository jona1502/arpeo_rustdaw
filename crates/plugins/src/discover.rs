//! Suche nach installierten Plugins, je Format nach seinen Regeln für Linux ([`FORMATS`]).
//!
//! Gesucht wird je Format in jedem Eintrag seiner Umgebungsvariable (durch `:` getrennt), dann in
//! seinem Ordner unter `$HOME` und in seinen Systemordnern, zuletzt in eigenen Ordnern des
//! Nutzers ([`search_paths`]). In jedem Ordner zählen alle Formate, rekursiv: Dateien mit der
//! Endung `.clap` und Ordner mit den Endungen `.lv2` und `.vst3`.
//! Symbolische Links werden verfolgt, Schleifen und doppelte Treffer über Links fallen weg.
//! Läuft nie im Audio Thread.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// Wo ein Format seine Plugins ablegt.
#[derive(Clone, Copy, Debug)]
pub struct FormatDirs {
    /// Umgebungsvariable mit Ordnern, durch `:` getrennt.
    pub variable: &'static str,
    /// Ordner unter `$HOME`.
    pub home: &'static str,
    /// Systemordner in dieser Reihenfolge.
    pub system: [&'static str; 2],
}

/// Die Ordner der Formate, in dieser Reihenfolge durchsucht.
pub const FORMATS: [FormatDirs; 3] = [
    FormatDirs {
        variable: "CLAP_PATH",
        home: ".clap",
        system: ["/usr/lib/clap", "/usr/local/lib/clap"],
    },
    FormatDirs {
        variable: "LV2_PATH",
        home: ".lv2",
        system: ["/usr/lib/lv2", "/usr/local/lib/lv2"],
    },
    // VST3 nennt selbst keine Variable, der Name folgt den anderen.
    FormatDirs {
        variable: "VST3_PATH",
        home: ".vst3",
        system: ["/usr/lib/vst3", "/usr/local/lib/vst3"],
    },
];

/// Tiefste Ordner Ebene unter einem Suchordner. Schützt vor sehr tiefen Bäumen.
const MAX_DEPTH: usize = 16;

/// Die Suchordner aller Formate, dann die eigenen des Nutzers. `var` liest die Umgebung. Leere und
/// relative Einträge gelten nicht, doppelte Ordner stehen nur einmal in der Liste, an ihrer ersten
/// Stelle.
pub fn search_paths(var: impl Fn(&str) -> Option<OsString>, custom: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut push = |dir: PathBuf| {
        if dir.is_absolute() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    };
    let home = var("HOME").map(PathBuf::from);
    for format in FORMATS {
        if let Some(list) = var(format.variable) {
            std::env::split_paths(&list).for_each(&mut push);
        }
        if let Some(home) = &home {
            push(home.join(format.home));
        }
        for dir in format.system {
            push(PathBuf::from(dir));
        }
    }
    custom.iter().cloned().for_each(push);
    dirs
}

/// [`search_paths`] aus der Umgebung des Prozesses.
pub fn default_search_paths() -> Vec<PathBuf> {
    search_paths(|name| std::env::var_os(name), &[])
}

/// Alle Plugins unter `dirs`, rekursiv: `*.clap` Dateien und Bündel (`*.lv2`, `*.vst3`). Fehlende oder unlesbare Ordner werden
/// übergangen. Dieselbe Datei über mehrere Wege (Links, doppelte Ordner) kommt nur einmal vor,
/// unter dem zuerst gefundenen Pfad. Die Liste ist je Suchordner nach Pfad sortiert.
pub fn find_plugins(dirs: &[PathBuf]) -> Vec<PathBuf> {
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
            let ends = |ext: &str| path.extension() == Some(OsStr::new(ext));
            // In ein Bündel geht die Suche nicht hinein. Ohne Inhalt nach den Regeln ist es keines.
            let has = |name: &str| path.join(name).exists();
            let bundle = meta.is_dir()
                && ((ends("lv2") && has("manifest.ttl")) || (ends("vst3") && has("Contents")));
            if meta.is_dir() && !bundle {
                self.dir(&path, depth + 1);
            } else if bundle || (meta.is_file() && ends("clap")) {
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

    #[cfg(unix)]
    /// Eine Umgebung aus festen Werten.
    fn env<'a>(vars: &'a [(&str, &str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        |name| {
            vars.iter()
                .find(|v| v.0 == name)
                .map(|v| OsString::from(v.1))
        }
    }

    #[cfg(unix)]
    fn paths<const N: usize>(list: [&str; N]) -> Vec<PathBuf> {
        list.map(PathBuf::from).to_vec()
    }

    #[cfg(unix)]
    const SYSTEM: [&str; 6] = [
        "/usr/lib/clap",
        "/usr/local/lib/clap",
        "/usr/lib/lv2",
        "/usr/local/lib/lv2",
        "/usr/lib/vst3",
        "/usr/local/lib/vst3",
    ];

    #[cfg(unix)]
    #[test]
    fn every_format_has_its_variable_then_home_then_the_system() {
        let vars = [
            ("CLAP_PATH", "/opt/a:relativ::/opt/b:/opt/a"),
            ("LV2_PATH", "/opt/c"),
            ("HOME", "/home/u"),
        ];
        assert_eq!(
            search_paths(env(&vars), &[]),
            paths([
                "/opt/a",
                "/opt/b",
                "/home/u/.clap",
                "/usr/lib/clap",
                "/usr/local/lib/clap",
                "/opt/c",
                "/home/u/.lv2",
                "/usr/lib/lv2",
                "/usr/local/lib/lv2",
                "/home/u/.vst3",
                "/usr/lib/vst3",
                "/usr/local/lib/vst3",
            ])
        );
        assert_eq!(search_paths(env(&[]), &[]), paths(SYSTEM));
        assert_eq!(search_paths(env(&[("HOME", "")]), &[]), paths(SYSTEM));
    }

    #[cfg(unix)]
    #[test]
    fn custom_dirs_come_after_the_defaults_without_duplicates_or_relative_paths() {
        let custom = paths([
            "/opt/mine",
            "relativ",
            "/usr/lib/clap",
            "/opt/mine",
            "/opt/other",
        ]);
        let got = search_paths(env(&[]), &custom);
        assert_eq!(got[..6], paths(SYSTEM));
        assert_eq!(got[6..], paths(["/opt/mine", "/opt/other"]));
    }

    #[test]
    fn custom_dirs_are_searched_for_every_format() {
        let root = temp_dir("custom");
        let (a, b) = (root.join("mine/a.clap"), root.join("mine/b.lv2"));
        let c = root.join("mine/c.vst3");
        touch(&c.join("Contents/x86_64-linux/c.so"));
        touch(&a);
        touch(&b.join("manifest.ttl"));
        // Kein eigenes Plugin, sondern Beiwerk des Bündels.
        touch(&b.join("innen.clap"));
        touch(&root.join("mine/leer.lv2/readme.txt"));
        assert_eq!(find_plugins(&[root.join("mine")]), [a, b, c]);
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
        let got = find_plugins(&[root.join("one"), root.join("two"), root.join("fehlt")]);
        assert_eq!(got, vec![a, b, c]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn links_do_not_loop_or_duplicate() {
        let root = temp_dir("links");
        let a = root.join("real/a.clap");
        touch(&a);
        std::os::unix::fs::symlink(root.join("real"), root.join("real/loop")).unwrap();
        std::os::unix::fs::symlink(&a, root.join("real/alias.clap")).unwrap();
        std::os::unix::fs::symlink(root.join("fehlt.clap"), root.join("real/broken.clap")).unwrap();
        let got = find_plugins(&[root.join("real"), root.join("real")]);
        assert_eq!(got, vec![a]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
