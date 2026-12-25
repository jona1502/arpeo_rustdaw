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
//! Der Cache ist nur ein Cache: eine Datei ohne Kopfzeile ergibt einen leeren Cache, ein
//! kaputter Eintrag fällt allein weg, jeweils mit Warnung und nie als Fehler. Pfade ohne UTF-8
//! werden nicht abgelegt. Schreiben zwei Prozesse gleichzeitig, gewinnt der letzte.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::info::PluginInfo;
use crate::record::{escape, read_plugin, unescape, write_plugin};

/// Erste Zeile der Cache Datei, mit Version des Formats.
pub const CACHE_HEADER: &str = "rustdaw-plugin-cache 1";

/// So viele Einträge eines Bündels zählen höchstens für seinen Stempel.
const BUNDLE_FILES: usize = 10_000;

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
    /// Der Stempel der Datei oder des Bündels unter `path`, Links werden verfolgt.
    pub fn of(path: &Path) -> io::Result<Self> {
        let meta = std::fs::metadata(path)?;
        if meta.is_dir() {
            return Self::of_bundle(path, &meta);
        }
        Self::of_file(&meta)
    }

    /// Der Stempel eines Ordners: die jüngste Änderungszeit darin und die Summe der Größen, über
    /// höchstens [`BUNDLE_FILES`] Einträge. Die Zeit des Ordners allein ändert sich nicht, wenn
    /// ein Update eine Datei darin überschreibt.
    fn of_bundle(path: &Path, meta: &std::fs::Metadata) -> io::Result<Self> {
        let mut stamp = Self::of_file(meta)?;
        stamp.len = 0;
        let mut dirs = vec![path.to_path_buf()];
        let mut left = BUNDLE_FILES;
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir)? {
                if left == 0 {
                    return Ok(stamp);
                }
                left -= 1;
                let entry = entry?;
                let mut meta = entry.metadata()?;
                if meta.is_symlink() {
                    // Eine verlinkte Datei zählt mit ihrem Inhalt. Verlinkten Ordnern folgt der
                    // Lauf nicht, sonst ginge er womöglich im Kreis, und tote Links zählen nicht.
                    match std::fs::metadata(entry.path()) {
                        Ok(target) if target.is_file() => meta = target,
                        _ => continue,
                    }
                }
                if meta.is_dir() {
                    dirs.push(entry.path());
                    continue;
                }
                let file = Self::of_file(&meta)?;
                stamp.len = stamp.len.saturating_add(file.len);
                if (file.secs, file.nanos) > (stamp.secs, stamp.nanos) {
                    (stamp.secs, stamp.nanos) = (file.secs, file.nanos);
                }
            }
        }
        Ok(stamp)
    }

    fn of_file(meta: &std::fs::Metadata) -> io::Result<Self> {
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
        self.entries.get(path).map(|(stamp, entry)| (*stamp, entry))
    }

    /// Alle Pfade im Cache, sortiert.
    pub fn paths(&self) -> Vec<PathBuf> {
        self.entries.keys().cloned().collect()
    }

    /// Vergisst den Eintrag zu `path`. `false`, wenn es keinen gab.
    pub fn remove(&mut self, path: &Path) -> bool {
        self.entries.remove(path).is_some()
    }

    /// Legt den Eintrag zu `path` ab und ersetzt einen alten.
    pub fn insert(&mut self, path: PathBuf, stamp: FileStamp, entry: CacheEntry) {
        self.entries.insert(path, (stamp, entry));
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

    /// Liest [`ScanCache::render`] zurück. Ohne Kopfzeile ist der Cache leer, ein kaputter
    /// Eintrag fällt allein weg. Beides ergibt eine Warnung.
    pub fn parse(text: &str) -> LoadedCache {
        let mut lines = text.lines();
        if lines.next() != Some(CACHE_HEADER) {
            return LoadedCache {
                cache: Self::new(),
                warning: Some("Plugin Cache ohne Kopfzeile, wird neu aufgebaut".to_owned()),
            };
        }
        // Jeder Eintrag beginnt mit `file=`. Keine Zeile innerhalb eines Eintrags beginnt so,
        // deshalb lassen sich die Einträge vorab trennen und einzeln lesen.
        let mut chunks: Vec<Vec<&str>> = Vec::new();
        for line in lines.filter(|l| !l.is_empty()) {
            match chunks.last_mut() {
                Some(chunk) if !line.starts_with("file=") => chunk.push(line),
                _ => chunks.push(vec![line]),
            }
        }
        let mut cache = Self::new();
        let mut errors = Vec::new();
        for chunk in chunks {
            match parse_entry(&chunk) {
                Ok((path, stamp, entry)) => cache.insert(path, stamp, entry),
                Err(e) => errors.push(e),
            }
        }
        let warning = errors.first().map(|first| {
            format!(
                "Plugin Cache: {} kaputte Einträge übergangen, zuerst: {first}",
                errors.len()
            )
        });
        LoadedCache { cache, warning }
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

    /// Schreibt den Cache nach `path` atomar und nur für den Nutzer lesbar, siehe
    /// [`crate::private_fs::write_atomic`]. Schreiben mehrere gleichzeitig, gewinnt der letzte.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        crate::private_fs::write_atomic(path, self.render().as_bytes())
    }
}

/// Liest einen Eintrag, beginnend mit seiner `file=` Zeile. Er muss die Zeilen ganz aufbrauchen.
fn parse_entry(chunk: &[&str]) -> Result<(PathBuf, FileStamp, CacheEntry), String> {
    let mut lines = chunk.iter().copied();
    let path = value(lines.next().ok_or("leerer Eintrag")?, "file")?;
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
    if let Some(extra) = lines.next() {
        return Err(format!("unerwartete Zeile {extra:?}"));
    }
    Ok((PathBuf::from(path), stamp, entry))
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
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&path), 0o600);
            assert_eq!(mode(&dir.join("sub")), 0o700);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bundle_changes_with_any_file_in_it() {
        let dir = temp_dir("bundle-stamp").join("x.lv2");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("manifest.ttl"), "a").unwrap();
        let file = dir.join("sub/x.so");
        std::fs::write(&file, "bb").unwrap();
        let before = FileStamp::of(&dir).unwrap();
        assert_eq!(before.len, 3);
        assert_eq!(FileStamp::of(&dir).unwrap(), before);
        // Überschreiben ändert die Zeit des Ordners nicht.
        std::fs::write(&file, "ccc").unwrap();
        assert_ne!(FileStamp::of(&dir).unwrap(), before);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn a_bundle_changes_with_a_file_behind_a_link() {
        let dir = temp_dir("bundle-link").join("x.lv2");
        std::fs::create_dir_all(&dir).unwrap();
        let real = dir.with_file_name("real.so");
        std::fs::write(&real, "1").unwrap();
        std::os::unix::fs::symlink(&real, dir.join("link.so")).unwrap();
        std::os::unix::fs::symlink(&dir, dir.join("kreis")).unwrap();
        let before = FileStamp::of(&dir).unwrap();
        std::fs::write(&real, "22").unwrap();
        assert_ne!(FileStamp::of(&dir).unwrap(), before);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }
}
