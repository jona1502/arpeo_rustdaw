//! Wellenform Cache auf der Platte: je Quelldatei eine kleine Binärdatei mit der feinsten Ebene
//! der [`PeakPyramid`], den groben Spitzenwerten und der Dauer. Öffnet oder importiert man eine
//! Datei erneut, entfallen Dekodieren und Analyse.
//!
//! Nur `std`, kein Zugriff auf die Umgebung: den Ordner gibt der Aufrufer vor (die app nimmt
//! `$XDG_CACHE_HOME/rustdaw/peaks`). Lesen und Schreiben blockieren und gehören in einen
//! Hintergrund Thread, nie in den Audio Thread und nie in den UI Thread.
//!
//! # Schlüssel
//!
//! Eine Quelle ist durch [`SourceKey`] bestimmt: kanonischer Pfad, Dateigröße und Änderungszeit
//! (Sekunden und Nanosekunden). Der Dateiname im Cache ist der FNV-1a Hash (64 Bit) des Pfads,
//! der volle Schlüssel steht zusätzlich im Kopf. Weicht etwas ab (andere Größe, andere Zeit,
//! Hash Kollision), ist das ein Fehlschlag, und der nächste [`PeakCache::store`] überschreibt.
//!
//! # Format, Version 1
//!
//! Alle Zahlen little endian, ohne Ausrichtung:
//!
//! | Feld | Typ | Inhalt |
//! | --- | --- | --- |
//! | magic | 8 Bytes | `RDAWPEAK` |
//! | version | u32 | [`FORMAT_VERSION`] |
//! | path_len | u32 | Länge des Pfads in Bytes |
//! | path | path_len Bytes | kanonischer Pfad (`OsStr::as_encoded_bytes`) |
//! | size | u64 | Größe der Quelle in Bytes |
//! | mtime_secs | i64 | Änderungszeit, Sekunden seit 1970 (vor 1970 negativ) |
//! | mtime_nanos | u32 | Nanosekunden dazu, `0..1e9` |
//! | duration | f64 | Dauer in Sekunden |
//! | frames | u64 | Länge in Frames |
//! | base_bucket | u64 | Frames je Block der Ebene 0, mindestens 1 |
//! | overview_len | u32 | Anzahl grober Spitzenwerte |
//! | base_len | u32 | Anzahl Blöcke der Ebene 0 |
//! | overview | overview_len × f32 | grobe Spitzenwerte |
//! | base | base_len × (f32, f32) | Minimum und Maximum je Block der Ebene 0 |
//! | checksum | u64 | FNV-1a (64 Bit) über alle Bytes davor |
//!
//! Die höheren Ebenen stehen nicht in der Datei, [`PeakPyramid::from_base`] baut sie beim Laden
//! neu. Das halbiert die Datei und schließt widersprüchliche Ebenen aus. Eine Datei mit
//! falscher Kennung, anderer Version, falscher Prüfsumme oder falscher Länge gilt als nicht
//! vorhanden.
//!
//! # Schreiben und Aufräumen
//!
//! [`PeakCache::store`] schreibt in eine Temporärdatei im selben Ordner und benennt sie dann um.
//! Ein Leser sieht also nur die alte oder die neue Datei, nie eine halbe. Nach einem Absturz
//! mitten im Schreiben kann eine Temporärdatei liegen bleiben, sie heißt `.*.tmp` und wird nie
//! gelesen. Mit [`PeakCache::with_max_bytes`] werden nach jedem Schreiben die ältesten Einträge
//! (nach Änderungszeit, ein Treffer frischt sie auf) gelöscht, bis die Summe passt. Der gerade
//! geschriebene Eintrag bleibt immer.

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::PeakPyramid;

/// Kennung am Anfang jeder Cache Datei.
pub const MAGIC: [u8; 8] = *b"RDAWPEAK";

/// Version des Formats. Jede Änderung am Aufbau erhöht sie, alte Dateien werden dann neu gebaut.
pub const FORMAT_VERSION: u32 = 1;

/// Endung der Cache Dateien.
pub const EXTENSION: &str = "peaks";

/// Größte Cache Datei, die gelesen wird. Größere gelten als kaputt.
pub const MAX_FILE_BYTES: u64 = 64 << 20;

/// Was für eine Quelldatei im Cache liegt.
#[derive(Debug, Clone, PartialEq)]
pub struct CachedPeaks {
    /// Dauer in Sekunden.
    pub duration_seconds: f64,
    /// Länge in Frames.
    pub frames: u64,
    /// Grobe Spitzenwerte über die ganze Datei, wie sie die Leseschicht liefert.
    pub overview: Vec<f32>,
    /// Feine Min/Max Wellenform. Ohne Ebenen, wenn die Leseschicht keine liefert.
    pub pyramid: PeakPyramid,
}

/// Bestimmt eine Quelldatei: kanonischer Pfad, Größe und Änderungszeit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceKey {
    path: PathBuf,
    size: u64,
    mtime_secs: i64,
    mtime_nanos: u32,
}

impl SourceKey {
    /// Schlüssel der Datei `source`, so wie sie jetzt auf der Platte liegt.
    pub fn of(_source: &Path) -> io::Result<Self> {
        Err(io::Error::other("noch nicht umgesetzt"))
    }

    /// Schlüssel aus fertigen Angaben. `path` sollte kanonisch sein.
    pub fn new(path: PathBuf, size: u64, _modified: SystemTime) -> Self {
        Self {
            path,
            size,
            mtime_secs: 0,
            mtime_nanos: 0,
        }
    }

    /// Kanonischer Pfad der Quelle.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Größe der Quelle in Bytes.
    pub fn size(&self) -> u64 {
        self.size
    }
}

/// Warum eine Cache Datei nicht gelesen wurde.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// Keine rustdaw Peak Datei.
    Magic,
    /// Andere Version des Formats.
    Version(u32),
    /// Zu kurz oder zu lang für die angegebenen Längen.
    Length,
    /// Prüfsumme stimmt nicht.
    Checksum,
    /// Ungültiger Wert, etwa Blockgröße 0.
    Invalid,
    /// Die Datei gehört zu einer anderen Quelle oder einem anderen Stand der Quelle.
    KeyMismatch,
}

/// Schreibt die Cache Datei für `key` und `peaks`.
pub fn encode(_key: &SourceKey, _peaks: &CachedPeaks) -> Vec<u8> {
    Vec::new()
}

/// Liest eine Cache Datei und prüft, dass sie zu `key` gehört.
pub fn decode(_bytes: &[u8], _key: &SourceKey) -> Result<CachedPeaks, DecodeError> {
    Err(DecodeError::Magic)
}

/// Ordner mit Cache Dateien, optional mit Obergrenze für ihre Summe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeakCache {
    dir: PathBuf,
    max_bytes: Option<u64>,
}

impl PeakCache {
    /// Cache im Ordner `dir`, ohne Obergrenze. Der Ordner wird beim ersten Schreiben angelegt.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            max_bytes: None,
        }
    }

    /// Begrenzt die Summe aller Einträge auf `max_bytes`, älteste zuerst raus.
    pub fn with_max_bytes(mut self, max_bytes: u64) -> Self {
        self.max_bytes = Some(max_bytes);
        self
    }

    /// Ordner des Caches.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Pfad des Eintrags für `key`.
    pub fn entry_path(&self, _key: &SourceKey) -> PathBuf {
        self.dir.clone()
    }

    /// Eintrag für `key`, `None` wenn keiner da ist oder er kaputt, veraltet oder fremd ist.
    pub fn load(&self, _key: &SourceKey) -> Option<CachedPeaks> {
        None
    }

    /// Schreibt den Eintrag für `key` atomar und räumt danach bis zur Obergrenze auf.
    pub fn store(&self, _key: &SourceKey, _peaks: &CachedPeaks) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{Duration, UNIX_EPOCH};

    /// Temporärer Ordner, der beim Verwerfen samt Inhalt gelöscht wird.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("rustdaw-peakcache-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn cache(&self) -> PeakCache {
            PeakCache::new(self.0.join("cache"))
        }

        /// Legt eine Quelldatei mit `bytes` an.
        fn source(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, bytes).unwrap();
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sample_peaks() -> CachedPeaks {
        let samples: Vec<f32> = (0..777)
            .map(|i| ((i * 37 % 101) as f32 - 50.0) / 50.0)
            .collect();
        CachedPeaks {
            duration_seconds: 777.0 / 8000.0,
            frames: 777,
            overview: vec![0.25, 1.0, 0.5],
            pyramid: PeakPyramid::new(&samples, 16),
        }
    }

    fn key() -> SourceKey {
        SourceKey::new(
            PathBuf::from("/music/loop.wav"),
            1234,
            UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_789),
        )
    }

    fn set_mtime(path: &Path, time: SystemTime) {
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(time)
            .unwrap();
    }

    fn files_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn encode_and_decode_round_trip() {
        let peaks = sample_peaks();
        let bytes = encode(&key(), &peaks);
        assert_eq!(&bytes[..8], b"RDAWPEAK");
        assert_eq!(bytes[8..12], FORMAT_VERSION.to_le_bytes());
        assert_eq!(decode(&bytes, &key()), Ok(peaks));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn only_the_base_level_is_stored() {
        let peaks = sample_peaks();
        let base = peaks.pyramid.level(0).unwrap().len();
        let bytes = encode(&key(), &peaks);
        let header = 8 + 4 + 4 + "/music/loop.wav".len() + 8 + 8 + 4 + 8 + 8 + 8 + 4 + 4;
        assert_eq!(bytes.len(), header + 3 * 4 + base * 8 + 8);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn empty_pyramid_round_trips() {
        let peaks = CachedPeaks {
            duration_seconds: 0.0,
            frames: 0,
            overview: Vec::new(),
            pyramid: PeakPyramid::from_base(256, Vec::new()),
        };
        let back = decode(&encode(&key(), &peaks), &key()).unwrap();
        assert_eq!(back, peaks);
        assert_eq!(back.pyramid.level_count(), 0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn decode_rejects_other_sources_and_states() {
        let bytes = encode(&key(), &sample_peaks());
        let time = UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_789);
        let other_path = SourceKey::new(PathBuf::from("/music/other.wav"), 1234, time);
        let other_size = SourceKey::new(PathBuf::from("/music/loop.wav"), 1235, time);
        let other_nanos = SourceKey::new(
            PathBuf::from("/music/loop.wav"),
            1234,
            time + Duration::from_nanos(1),
        );
        for other in [other_path, other_size, other_nanos] {
            assert_eq!(decode(&bytes, &other), Err(DecodeError::KeyMismatch));
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn decode_rejects_wrong_magic_version_and_checksum() {
        let bytes = encode(&key(), &sample_peaks());

        let mut magic = bytes.clone();
        magic[0] = b'X';
        assert_eq!(decode(&magic, &key()), Err(DecodeError::Magic));

        let mut version = bytes.clone();
        version[8..12].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(decode(&version, &key()), Err(DecodeError::Version(2)));

        let mut flipped = bytes.clone();
        let middle = bytes.len() / 2;
        flipped[middle] ^= 0x40;
        assert_eq!(decode(&flipped, &key()), Err(DecodeError::Checksum));

        let mut longer = bytes.clone();
        longer.push(0);
        assert!(decode(&longer, &key()).is_err());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn every_truncation_is_rejected_without_panic() {
        let peaks = CachedPeaks {
            duration_seconds: 1.0,
            frames: 40,
            overview: vec![0.5; 3],
            pyramid: PeakPyramid::from_base(8, vec![(-0.5, 0.5); 5]),
        };
        let bytes = encode(&key(), &peaks);
        for len in 0..bytes.len() {
            assert!(decode(&bytes[..len], &key()).is_err(), "Länge {len}");
        }
        assert!(decode(&bytes, &key()).is_ok());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn key_follows_the_file_on_disk() {
        let tmp = TempDir::new("key");
        let source = tmp.source("a.wav", b"1234567");
        let key = SourceKey::of(&source).unwrap();
        assert_eq!(key.size(), 7);
        assert_eq!(key.path(), fs::canonicalize(&source).unwrap());
        // Ein Umweg über `..` ergibt denselben Schlüssel.
        let detour = tmp.0.join("cache").join("..").join("a.wav");
        fs::create_dir_all(tmp.0.join("cache")).unwrap();
        assert_eq!(SourceKey::of(&detour).unwrap(), key);
        assert!(SourceKey::of(&tmp.0.join("fehlt.wav")).is_err());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn store_then_load_round_trip() {
        let tmp = TempDir::new("roundtrip");
        let cache = tmp.cache();
        let source = tmp.source("a.wav", b"audio");
        let key = SourceKey::of(&source).unwrap();
        assert_eq!(cache.load(&key), None);
        cache.store(&key, &sample_peaks()).unwrap();
        assert_eq!(cache.load(&key), Some(sample_peaks()));
        let entry = cache.entry_path(&key);
        assert!(entry.starts_with(cache.dir()));
        assert_eq!(entry.extension().unwrap(), EXTENSION);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn different_sources_get_different_entries() {
        let tmp = TempDir::new("sources");
        let cache = tmp.cache();
        let a = SourceKey::of(&tmp.source("a.wav", b"a")).unwrap();
        let b = SourceKey::of(&tmp.source("b.wav", b"b")).unwrap();
        assert_ne!(cache.entry_path(&a), cache.entry_path(&b));
        cache.store(&a, &sample_peaks()).unwrap();
        assert_eq!(cache.load(&b), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn size_change_invalidates_the_entry() {
        let tmp = TempDir::new("size");
        let cache = tmp.cache();
        let source = tmp.source("a.wav", b"short");
        let before = SourceKey::of(&source).unwrap();
        cache.store(&before, &sample_peaks()).unwrap();
        let time = fs::metadata(&source).unwrap().modified().unwrap();
        fs::write(&source, b"much longer").unwrap();
        set_mtime(&source, time);
        let after = SourceKey::of(&source).unwrap();
        assert_ne!(before, after);
        assert_eq!(cache.load(&after), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn mtime_change_invalidates_the_entry() {
        let tmp = TempDir::new("mtime");
        let cache = tmp.cache();
        let source = tmp.source("a.wav", b"same");
        set_mtime(&source, UNIX_EPOCH + Duration::new(1_600_000_000, 500));
        let before = SourceKey::of(&source).unwrap();
        cache.store(&before, &sample_peaks()).unwrap();
        // Gleiche Größe, eine Nanosekunde später.
        set_mtime(&source, UNIX_EPOCH + Duration::new(1_600_000_000, 501));
        let after = SourceKey::of(&source).unwrap();
        assert_ne!(before, after);
        assert_eq!(cache.load(&after), None);
        assert_eq!(cache.load(&before), Some(sample_peaks()));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn corrupt_entry_is_ignored_and_rebuilt() {
        let tmp = TempDir::new("corrupt");
        let cache = tmp.cache();
        let key = SourceKey::of(&tmp.source("a.wav", b"audio")).unwrap();
        cache.store(&key, &sample_peaks()).unwrap();
        let entry = cache.entry_path(&key);
        let good = fs::read(&entry).unwrap();

        let mut flipped = good.clone();
        let middle = good.len() / 2;
        flipped[middle] ^= 0x01;
        for bad in [
            flipped,
            good[..good.len() / 3].to_vec(),
            b"kein cache".to_vec(),
            Vec::new(),
        ] {
            fs::write(&entry, &bad).unwrap();
            assert_eq!(cache.load(&key), None);
            cache.store(&key, &sample_peaks()).unwrap();
            assert_eq!(cache.load(&key), Some(sample_peaks()));
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn version_mismatch_is_ignored_and_rebuilt() {
        let tmp = TempDir::new("version");
        let cache = tmp.cache();
        let key = SourceKey::of(&tmp.source("a.wav", b"audio")).unwrap();
        cache.store(&key, &sample_peaks()).unwrap();
        let entry = cache.entry_path(&key);
        let mut bytes = fs::read(&entry).unwrap();
        bytes[8..12].copy_from_slice(&(FORMAT_VERSION + 1).to_le_bytes());
        fs::write(&entry, &bytes).unwrap();
        assert_eq!(cache.load(&key), None);
        cache.store(&key, &sample_peaks()).unwrap();
        assert_eq!(cache.load(&key), Some(sample_peaks()));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn store_leaves_only_the_finished_entry() {
        let tmp = TempDir::new("atomic");
        let cache = tmp.cache();
        let key = SourceKey::of(&tmp.source("a.wav", b"audio")).unwrap();
        cache.store(&key, &sample_peaks()).unwrap();
        cache.store(&key, &sample_peaks()).unwrap();
        let entry = cache.entry_path(&key);
        let name = entry.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(files_in(cache.dir()), vec![name]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn failed_store_leaves_no_partial_file() {
        let tmp = TempDir::new("failed");
        let cache = tmp.cache();
        let key = SourceKey::of(&tmp.source("a.wav", b"audio")).unwrap();
        // Ein Ordner am Platz des Eintrags lässt das Umbenennen scheitern.
        let entry = cache.entry_path(&key);
        fs::create_dir_all(entry.join("blockiert")).unwrap();
        assert!(cache.store(&key, &sample_peaks()).is_err());
        let name = entry.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(files_in(cache.dir()), vec![name]);
        assert_eq!(cache.load(&key), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn size_cap_evicts_oldest_first() {
        let tmp = TempDir::new("evict");
        let keys: Vec<SourceKey> = ["a.wav", "b.wav", "c.wav"]
            .iter()
            .map(|name| SourceKey::of(&tmp.source(name, name.as_bytes())).unwrap())
            .collect();
        let entry_len = encode(&keys[0], &sample_peaks()).len() as u64;
        let cache = tmp.cache().with_max_bytes(2 * entry_len + entry_len / 2);
        let now = SystemTime::now();
        for (i, key) in keys[..2].iter().enumerate() {
            cache.store(key, &sample_peaks()).unwrap();
            // a ist älter als b.
            let age = Duration::from_secs(100 - 50 * i as u64);
            set_mtime(&cache.entry_path(key), now - age);
        }
        cache.store(&keys[2], &sample_peaks()).unwrap();
        assert!(!cache.entry_path(&keys[0]).exists());
        assert!(cache.entry_path(&keys[1]).exists());
        assert!(cache.entry_path(&keys[2]).exists());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_hit_refreshes_the_eviction_order() {
        let tmp = TempDir::new("refresh");
        let keys: Vec<SourceKey> = ["a.wav", "b.wav", "c.wav"]
            .iter()
            .map(|name| SourceKey::of(&tmp.source(name, name.as_bytes())).unwrap())
            .collect();
        let entry_len = encode(&keys[0], &sample_peaks()).len() as u64;
        let cache = tmp.cache().with_max_bytes(2 * entry_len + entry_len / 2);
        let now = SystemTime::now();
        for (i, key) in keys[..2].iter().enumerate() {
            cache.store(key, &sample_peaks()).unwrap();
            let age = Duration::from_secs(100 - 50 * i as u64);
            set_mtime(&cache.entry_path(key), now - age);
        }
        // a wird gelesen und ist damit jünger als b.
        assert!(cache.load(&keys[0]).is_some());
        cache.store(&keys[2], &sample_peaks()).unwrap();
        assert!(cache.entry_path(&keys[0]).exists());
        assert!(!cache.entry_path(&keys[1]).exists());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_newest_entry_survives_a_tiny_cap() {
        let tmp = TempDir::new("tiny");
        let cache = tmp.cache().with_max_bytes(1);
        let a = SourceKey::of(&tmp.source("a.wav", b"a")).unwrap();
        let b = SourceKey::of(&tmp.source("b.wav", b"b")).unwrap();
        cache.store(&a, &sample_peaks()).unwrap();
        cache.store(&b, &sample_peaks()).unwrap();
        assert_eq!(cache.load(&a), None);
        assert_eq!(cache.load(&b), Some(sample_peaks()));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn other_files_in_the_folder_are_left_alone() {
        let tmp = TempDir::new("foreign");
        let cache = tmp.cache().with_max_bytes(1);
        fs::create_dir_all(cache.dir()).unwrap();
        fs::write(cache.dir().join("notiz.txt"), b"bleibt").unwrap();
        let a = SourceKey::of(&tmp.source("a.wav", b"a")).unwrap();
        cache.store(&a, &sample_peaks()).unwrap();
        assert!(cache.dir().join("notiz.txt").exists());
    }
}
