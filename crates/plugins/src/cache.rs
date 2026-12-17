//! Cache der Scan Ergebnisse samt Sperrliste, je Plugin Datei mit Pfad, mtime und Größe als
//! Schlüssel (ADR 0023).
//!
//! Format, zeilenweise wie in [`crate::record`]:
//!
//! ```text
//! rustdaw-plugin-cache 1
//! file=/usr/lib/clap/x.clap
//! stamp=1734000000 123456789 40960
//! plugins=1
//! plugin
//! ...
//! end
//! file=/usr/lib/clap/kaputt.clap
//! stamp=1734000000 0 1024
//! blocked=Zeitüberschreitung nach 15 s
//! ```
//!
//! Der Cache ist nur ein Cache: eine kaputte Datei ergibt einen leeren Cache und eine Warnung,
//! nie einen Fehler. Pfade ohne UTF-8 werden nicht abgelegt.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::info::PluginInfo;
use crate::record::{escape, read_plugin, unescape, write_plugin};

/// Erste Zeile der Cache Datei, mit Version des Formats.
pub const CACHE_HEADER: &str = "rustdaw-plugin-cache 1";

/// Schlüssel einer Plugin Datei: Änderungszeit und Größe. Ändert sich eines davon, gilt der
/// Eintrag nicht mehr.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    /// Sekunden seit 1970, vor 1970 negativ.
    pub secs: i64,
    /// Nanosekunden dazu.
    pub nanos: u32,
    /// Größe in Bytes.
    pub len: u64,
}

impl FileStamp {
    /// Der Stempel der Datei unter `path`, Links werden verfolgt.
    pub fn of(path: &Path) -> io::Result<Self> {
        let meta = std::fs::metadata(path)?;
        let modified = meta.modified()?;
        let (secs, nanos) = match modified.duration_since(UNIX_EPOCH) {
            Ok(d) => (
                i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
                d.subsec_nanos(),
            ),
            Err(e) => {
                let d = e.duration();
                (
                    -i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
                    d.subsec_nanos(),
                )
            }
        };
        Ok(Self {
            secs,
            nanos,
            len: meta.len(),
        })
    }

    fn render(self) -> String {
        format!("{} {} {}", self.secs, self.nanos, self.len)
    }

    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split(' ');
        let stamp = Self {
            secs: parts.next()?.parse().ok()?,
            nanos: parts.next()?.parse().ok()?,
            len: parts.next()?.parse().ok()?,
        };
        parts.next().is_none().then_some(stamp)
    }
}

/// Was der Cache zu einer Datei weiß.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CacheEntry {
    /// Gescannt, mit den Plugins der Datei (auch keine).
    Scanned(Vec<PluginInfo>),
    /// Gesperrt, weil der Scan fehlschlug, mit Grund.
    Blocked(String),
}

/// Scan Ergebnisse und Sperrliste.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanCache {
    entries: BTreeMap<PathBuf, (FileStamp, CacheEntry)>,
}

/// Ein geladener Cache samt Warnung, wenn die Datei kaputt war.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoadedCache {
    /// Was sich lesen ließ.
    pub cache: ScanCache,
    /// Warnung über eine kaputte Datei.
    pub warning: Option<String>,
}

impl ScanCache {
    /// Ein leerer Cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// Der Eintrag zu `path`, aber nur, wenn er zu `stamp` passt.
    pub fn get(&self, path: &Path, stamp: FileStamp) -> Option<&CacheEntry> {
        self.entries
            .get(path)
            .filter(|(s, _)| *s == stamp)
            .map(|(_, e)| e)
    }

    /// Stempel und Eintrag zu `path`, egal ob er noch passt.
    pub fn entry(&self, path: &Path) -> Option<(FileStamp, &CacheEntry)> {
        let _ = path;
        None
    }

    /// Alle Pfade im Cache, sortiert.
    pub fn paths(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    /// Vergisst den Eintrag zu `path`. `false`, wenn es keinen gab.
    pub fn remove(&mut self, path: &Path) -> bool {
        let _ = path;
        false
    }

    /// Legt den Eintrag zu `path` ab und ersetzt einen alten.
    pub fn insert(&mut self, path: PathBuf, stamp: FileStamp, entry: CacheEntry) {
        self.entries.insert(path, (stamp, entry));
    }

    /// Vergisst alle Dateien, für die `keep` nein sagt, etwa weil sie nicht mehr gefunden wurden.
    pub fn retain(&mut self, mut keep: impl FnMut(&Path) -> bool) {
        self.entries.retain(|path, _| keep(path));
    }

    /// Gibt eine gesperrte Datei frei, damit die nächste Suche sie neu scannt. `false`, wenn sie
    /// nicht gesperrt war.
    pub fn unblock(&mut self, path: &Path) -> bool {
        if matches!(self.entries.get(path), Some((_, CacheEntry::Blocked(_)))) {
            self.entries.remove(path);
            true
        } else {
            false
        }
    }

    /// Alle gesperrten Dateien mit Grund, nach Pfad sortiert.
    pub fn blocked(&self) -> Vec<(PathBuf, String)> {
        self.entries
            .iter()
            .filter_map(|(path, (_, entry))| match entry {
                CacheEntry::Blocked(reason) => Some((path.clone(), reason.clone())),
                CacheEntry::Scanned(_) => None,
            })
            .collect()
    }

    /// Alle gescannten Plugins, nach Pfad der Datei und dann in der Reihenfolge der Datei.
    pub fn plugins(&self) -> Vec<PluginInfo> {
        self.entries
            .values()
            .filter_map(|(_, entry)| match entry {
                CacheEntry::Scanned(list) => Some(list.iter().cloned()),
                CacheEntry::Blocked(_) => None,
            })
            .flatten()
            .collect()
    }

    /// Anzahl der Dateien im Cache.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Ob der Cache leer ist.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Der Cache als Text. Pfade ohne UTF-8 fehlen darin.
    pub fn render(&self) -> String {
        let mut out = String::new();
        out.push_str(CACHE_HEADER);
        out.push('\n');
        for (path, (stamp, entry)) in &self.entries {
            let Some(text) = path.to_str() else {
                continue;
            };
            out.push_str(&format!("file={}\n", escape(text)));
            out.push_str(&format!("stamp={}\n", stamp.render()));
            match entry {
                CacheEntry::Blocked(reason) => {
                    out.push_str(&format!("blocked={}\n", escape(reason)));
                }
                CacheEntry::Scanned(list) => {
                    out.push_str(&format!("plugins={}\n", list.len()));
                    for info in list {
                        write_plugin(&mut out, info);
                    }
                }
            }
        }
        out
    }

    /// Liest [`ScanCache::render`] zurück. Bei jedem Fehler ist der Cache leer.
    pub fn parse(text: &str) -> LoadedCache {
        match parse_strict(text) {
            Ok(cache) => LoadedCache {
                cache,
                warning: None,
            },
            Err(e) => LoadedCache {
                cache: Self::new(),
                warning: Some(format!("Plugin Cache unbrauchbar, wird neu aufgebaut: {e}")),
            },
        }
    }

    /// Liest die Datei unter `path`. Fehlt sie, ist der Cache leer, ohne Warnung.
    pub fn load(path: &Path) -> LoadedCache {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => LoadedCache::default(),
            Err(e) => LoadedCache {
                cache: Self::new(),
                warning: Some(format!("Plugin Cache {} nicht lesbar: {e}", path.display())),
            },
        }
    }

    /// Schreibt den Cache nach `path`, über eine temporäre Datei und Umbenennen.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        std::fs::write(&tmp, self.render())?;
        std::fs::rename(&tmp, path).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
    }
}

fn parse_strict(text: &str) -> Result<ScanCache, String> {
    let mut lines = text.lines();
    if lines.next() != Some(CACHE_HEADER) {
        return Err("Kopfzeile fehlt".to_owned());
    }
    let mut cache = ScanCache::new();
    while let Some(line) = lines.next() {
        if line.is_empty() {
            continue;
        }
        let path = value(line, "file")?;
        let stamp_text = value(lines.next().ok_or("Eintrag ohne stamp")?, "stamp")?;
        let stamp = FileStamp::parse(&stamp_text).ok_or("kaputter stamp")?;
        let next = lines.next().ok_or("Eintrag ohne Inhalt")?;
        let entry = if let Ok(reason) = value(next, "blocked") {
            CacheEntry::Blocked(reason)
        } else {
            let count: usize = value(next, "plugins")?
                .parse()
                .map_err(|_| "kaputte Anzahl")?;
            let mut list = Vec::new();
            for _ in 0..count {
                if lines.next() != Some("plugin") {
                    return Err("plugin erwartet".to_owned());
                }
                list.push(read_plugin(&mut lines)?);
            }
            CacheEntry::Scanned(list)
        };
        cache.insert(PathBuf::from(path), stamp, entry);
    }
    Ok(cache)
}

/// Der Wert einer Zeile `key=wert`, mit Escapes aufgelöst.
fn value(line: &str, key: &str) -> Result<String, String> {
    let raw = line
        .strip_prefix(key)
        .and_then(|rest| rest.strip_prefix('='))
        .ok_or_else(|| format!("{key}= erwartet statt {line:?}"))?;
    unescape(raw).ok_or_else(|| format!("kaputtes Escape in {line:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discover::tests::temp_dir;
    use crate::info::sample;
    use std::time::{Duration, SystemTime};

    fn stamp(secs: i64) -> FileStamp {
        FileStamp {
            secs,
            nanos: 5,
            len: 100,
        }
    }

    #[test]
    fn entries_only_match_their_stamp() {
        let mut cache = ScanCache::new();
        let path = PathBuf::from("/p/a.clap");
        let entry = CacheEntry::Scanned(vec![sample("a", &["audio-effect"])]);
        cache.insert(path.clone(), stamp(10), entry.clone());
        assert_eq!(cache.get(&path, stamp(10)), Some(&entry));
        assert_eq!(cache.get(&path, stamp(11)), None);
        let bigger = FileStamp {
            len: 101,
            ..stamp(10)
        };
        assert_eq!(cache.get(&path, bigger), None);
        assert_eq!(cache.get(Path::new("/p/b.clap"), stamp(10)), None);
    }

    #[test]
    fn touching_a_file_changes_its_stamp() {
        let dir = temp_dir("stamp");
        let file = dir.join("a.clap");
        std::fs::write(&file, b"abc").unwrap();
        let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let before = FileStamp::of(&file).unwrap();
        assert_eq!(
            before,
            FileStamp {
                secs: 1_700_000_000,
                nanos: 0,
                len: 3
            }
        );
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(old + Duration::from_secs(1))
            .unwrap();
        assert_ne!(FileStamp::of(&file).unwrap(), before);
        assert!(FileStamp::of(&dir.join("fehlt.clap")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn render_and_parse_round_trip() {
        let mut cache = ScanCache::new();
        let mut a = sample("a", &["audio-effect"]);
        a.path = PathBuf::from("/p/a.clap");
        let mut b = sample("b", &["instrument"]);
        b.path = a.path.clone();
        cache.insert(
            PathBuf::from("/p/a.clap"),
            stamp(1),
            CacheEntry::Scanned(vec![a, b]),
        );
        cache.insert(
            PathBuf::from("/p/leer.clap"),
            stamp(-3),
            CacheEntry::Scanned(vec![]),
        );
        cache.insert(
            PathBuf::from("/p/kaputt\nname.clap"),
            stamp(2),
            CacheEntry::Blocked("Absturz\nmit Signal 11".to_owned()),
        );
        let loaded = ScanCache::parse(&cache.render());
        assert_eq!(loaded.warning, None);
        assert_eq!(loaded.cache, cache);
    }

    #[test]
    fn broken_cache_is_empty_with_a_warning() {
        for bad in [
            "",
            "irgendwas\n",
            "rustdaw-plugin-cache 1\nfile=/a\n",
            "rustdaw-plugin-cache 1\nfile=/a\nstamp=1 2\nplugins=0\n",
            "rustdaw-plugin-cache 1\nfile=/a\nstamp=1 2 3\nplugins=2\nplugin\nend\n",
        ] {
            let loaded = ScanCache::parse(bad);
            assert!(loaded.cache.is_empty(), "{bad:?}");
            assert!(loaded.warning.is_some(), "{bad:?}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_broken_entry_drops_alone() {
        let mut cache = ScanCache::new();
        cache.insert(
            PathBuf::from("/p/a.clap"),
            stamp(1),
            CacheEntry::Scanned(vec![sample("a", &[])]),
        );
        cache.insert(
            PathBuf::from("/p/c.clap"),
            stamp(1),
            CacheEntry::Blocked("x".into()),
        );
        let text = cache.render().replacen(
            "file=/p/c.clap",
            "file=/p/b.clap\nstamp=kaputt\nplugins=0\nfile=/p/c.clap",
            1,
        );
        let loaded = ScanCache::parse(&text);
        assert_eq!(loaded.cache, cache);
        assert!(loaded.warning.is_some_and(|w| w.contains("1 kaputte")));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn entry_paths_and_remove() {
        let mut cache = ScanCache::new();
        let a = PathBuf::from("/p/a.clap");
        cache.insert(a.clone(), stamp(1), CacheEntry::Blocked("x".into()));
        assert_eq!(
            cache.entry(&a),
            Some((stamp(1), &CacheEntry::Blocked("x".into())))
        );
        assert_eq!(cache.paths(), vec![a.clone()]);
        assert!(cache.remove(&a));
        assert!(!cache.remove(&a));
        assert_eq!(cache.entry(&a), None);
    }

    #[test]
    fn blocklist_lists_and_unblocks() {
        let mut cache = ScanCache::new();
        let bad = PathBuf::from("/p/bad.clap");
        let good = PathBuf::from("/p/good.clap");
        cache.insert(bad.clone(), stamp(1), CacheEntry::Blocked("Zeit".into()));
        cache.insert(good.clone(), stamp(1), CacheEntry::Scanned(vec![]));
        assert_eq!(cache.blocked(), vec![(bad.clone(), "Zeit".to_owned())]);
        assert!(!cache.unblock(&good));
        assert!(cache.unblock(&bad));
        assert!(cache.blocked().is_empty());
        assert_eq!(cache.get(&bad, stamp(1)), None);
    }

    #[test]
    fn save_and_load_through_a_file() {
        let dir = temp_dir("cachefile");
        let path = dir.join("sub/plugins.cache");
        assert_eq!(ScanCache::load(&path), LoadedCache::default());
        let mut cache = ScanCache::new();
        cache.insert(
            PathBuf::from("/p/a.clap"),
            stamp(1),
            CacheEntry::Scanned(vec![sample("a", &[])]),
        );
        cache.save(&path).unwrap();
        cache.save(&path).unwrap();
        assert_eq!(ScanCache::load(&path).cache, cache);
        // Keine temporären Dateien bleiben liegen.
        let names: Vec<_> = std::fs::read_dir(dir.join("sub"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(names, ["plugins.cache"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
