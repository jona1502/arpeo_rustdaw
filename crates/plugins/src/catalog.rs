//! Eine Suche über alle Plugin Dateien: Cache nutzen, Neues scannen, Fehlschläge sperren.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::cache::{CacheEntry, FileStamp, ScanCache};
use crate::info::PluginInfo;
use crate::scanner::ScanFailure;

/// Was eine Suche getan hat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RefreshReport {
    /// Dateien, die neu gescannt wurden, mit Erfolg oder ohne.
    pub scanned: usize,
    /// Dateien, deren Eintrag unverändert aus dem Cache kam, auch gesperrte.
    pub from_cache: usize,
    /// Dateien, die bei dieser Suche gesperrt wurden, mit Grund.
    pub newly_blocked: Vec<(PathBuf, String)>,
    /// Dateien, die nicht gescannt werden konnten, weil der Scanner nicht startete, mit Grund.
    /// Sie werden nicht gesperrt, ein alter Eintrag bleibt stehen.
    pub not_scanned: Vec<(PathBuf, String)>,
    /// Dateien, deren Eintrag bei dieser Suche neu geschrieben wurde.
    pub updated: Vec<PathBuf>,
    /// Dateien, die aus dem Cache fielen, weil sie nicht mehr da sind.
    pub removed: Vec<PathBuf>,
}

/// Bringt `cache` auf den Stand von `files`: unveränderte Dateien (gleicher [`FileStamp`])
/// übernimmt er, gesperrte bleiben gesperrt und werden nicht geladen, alle anderen gehen an
/// `scan`. Ein Fehlschlag des Plugins sperrt die Datei, ein Scanner, der nicht startet
/// ([`ScanFailure::Spawn`]), nicht. Doppelte Pfade in `files` zählen einmal. Dateien, die nicht
/// mehr in `files` stehen oder keinen Stempel haben, fallen aus dem Cache.
pub fn refresh(
    cache: &mut ScanCache,
    files: &[PathBuf],
    mut scan: impl FnMut(&Path) -> Result<Vec<PluginInfo>, ScanFailure>,
) -> RefreshReport {
    let mut report = RefreshReport::default();
    let mut present: HashSet<&Path> = HashSet::new();
    for file in files {
        let Ok(stamp) = FileStamp::of(file) else {
            continue;
        };
        if !present.insert(file) {
            continue;
        }
        if cache.get(file, stamp).is_some() {
            report.from_cache += 1;
            continue;
        }
        let entry = match scan(file) {
            Ok(plugins) => CacheEntry::Scanned(plugins),
            Err(ScanFailure::Spawn(reason)) => {
                report.not_scanned.push((file.clone(), reason));
                continue;
            }
            Err(failure) => {
                let reason = failure.to_string();
                report.newly_blocked.push((file.clone(), reason.clone()));
                CacheEntry::Blocked(reason)
            }
        };
        report.scanned += 1;
        report.updated.push(file.clone());
        cache.insert(file.clone(), stamp, entry);
    }
    for path in cache.paths() {
        if !present.contains(path.as_path()) {
            cache.remove(&path);
            report.removed.push(path);
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discover::tests::temp_dir;
    use crate::info::sample;
    use std::time::{Duration, SystemTime};

    fn set_mtime(path: &Path, secs: u64) {
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap();
    }

    fn file(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, b"x").unwrap();
        set_mtime(&path, 1_700_000_000);
        path
    }

    #[test]
    fn unchanged_files_come_from_the_cache() {
        let dir = temp_dir("refresh-cache");
        let a = file(&dir, "a.clap");
        let mut cache = ScanCache::new();
        let mut calls = 0;
        let first = refresh(&mut cache, std::slice::from_ref(&a), |p| {
            calls += 1;
            let mut info = sample("a", &["audio-effect"]);
            info.path = p.to_path_buf();
            Ok(vec![info])
        });
        assert_eq!((first.scanned, first.from_cache), (1, 0));
        let second = refresh(&mut cache, std::slice::from_ref(&a), |_| {
            calls += 1;
            Ok(vec![])
        });
        assert_eq!((second.scanned, second.from_cache), (0, 1));
        assert_eq!(calls, 1);
        assert_eq!(cache.plugins().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_mtime_invalidates_the_entry() {
        let dir = temp_dir("refresh-mtime");
        let a = file(&dir, "a.clap");
        let mut cache = ScanCache::new();
        refresh(&mut cache, std::slice::from_ref(&a), |_| {
            Ok(vec![sample("old", &[])])
        });
        set_mtime(&a, 1_700_000_100);
        let report = refresh(&mut cache, std::slice::from_ref(&a), |_| {
            Ok(vec![sample("new", &[])])
        });
        assert_eq!(report.scanned, 1);
        let ids: Vec<String> = cache.plugins().into_iter().map(|p| p.id).collect();
        assert_eq!(ids, ["new"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_scan_is_blocked_and_not_loaded_again() {
        let dir = temp_dir("refresh-block");
        let bad = file(&dir, "bad.clap");
        let good = file(&dir, "good.clap");
        let files = [bad.clone(), good.clone()];
        let mut cache = ScanCache::new();
        let report = refresh(&mut cache, &files, |p| {
            if p == bad {
                Err(ScanFailure::Timeout(Duration::from_secs(15)))
            } else {
                Ok(vec![sample("good", &[])])
            }
        });
        assert_eq!(report.newly_blocked.len(), 1);
        assert_eq!(report.newly_blocked[0].0, bad);
        assert_eq!(cache.blocked().len(), 1);
        // Gesperrt heißt: die nächste Suche lädt die Datei nicht.
        let again = refresh(&mut cache, &files, |p| panic!("{p:?} neu geladen"));
        assert_eq!((again.scanned, again.from_cache), (0, 2));
        assert!(again.newly_blocked.is_empty());
        // Eine geänderte Datei bekommt eine neue Chance.
        set_mtime(&bad, 1_700_000_200);
        let retry = refresh(&mut cache, &files, |_| Ok(vec![sample("fixed", &[])]));
        assert_eq!(retry.scanned, 1);
        assert!(cache.blocked().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unblocked_files_are_scanned_again() {
        let dir = temp_dir("refresh-unblock");
        let bad = file(&dir, "bad.clap");
        let files = [bad.clone()];
        let mut cache = ScanCache::new();
        refresh(&mut cache, &files, |_| {
            Err(ScanFailure::Garbage("x".into()))
        });
        assert!(cache.unblock(&bad));
        let report = refresh(&mut cache, &files, |_| Ok(vec![]));
        assert_eq!(report.scanned, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_scanner_that_does_not_start_blocks_nothing() {
        let dir = temp_dir("refresh-spawn");
        let a = file(&dir, "a.clap");
        let files = [a.clone()];
        let mut cache = ScanCache::new();
        refresh(&mut cache, &files, |_| Ok(vec![sample("a", &[])]));
        set_mtime(&a, 1_700_000_300);
        let report = refresh(&mut cache, &files, |_| {
            Err(ScanFailure::Spawn("fehlt".into()))
        });
        assert_eq!(report.not_scanned, vec![(a.clone(), "fehlt".to_owned())]);
        assert_eq!((report.scanned, report.newly_blocked.len()), (0, 0));
        assert!(cache.blocked().is_empty());
        // Der alte Eintrag bleibt stehen, passt aber nicht mehr und wird beim nächsten Mal gescannt.
        assert_eq!(cache.plugins().len(), 1);
        let retry = refresh(&mut cache, &files, |_| Ok(vec![]));
        assert_eq!(retry.scanned, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn duplicate_paths_are_scanned_once() {
        let dir = temp_dir("refresh-dup");
        let a = file(&dir, "a.clap");
        let mut cache = ScanCache::new();
        let mut calls = 0;
        let report = refresh(&mut cache, &[a.clone(), a.clone()], |_| {
            calls += 1;
            Ok(vec![])
        });
        assert_eq!((calls, report.scanned, report.from_cache), (1, 1, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_report_names_updated_and_removed_files() {
        let dir = temp_dir("refresh-report");
        let a = file(&dir, "a.clap");
        let b = file(&dir, "b.clap");
        let mut cache = ScanCache::new();
        let first = refresh(&mut cache, &[a.clone(), b.clone()], |_| Ok(vec![]));
        assert_eq!(first.updated, vec![a.clone(), b.clone()]);
        std::fs::remove_file(&b).unwrap();
        let second = refresh(&mut cache, &[a.clone(), b.clone()], |_| Ok(vec![]));
        assert!(second.updated.is_empty());
        assert_eq!(second.removed, vec![b]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn vanished_files_leave_the_cache() {
        let dir = temp_dir("refresh-gone");
        let a = file(&dir, "a.clap");
        let b = file(&dir, "b.clap");
        let mut cache = ScanCache::new();
        refresh(&mut cache, &[a.clone(), b.clone()], |_| Ok(vec![]));
        assert_eq!(cache.len(), 2);
        std::fs::remove_file(&b).unwrap();
        refresh(&mut cache, &[a.clone(), b.clone()], |_| Ok(vec![]));
        assert_eq!(cache.len(), 1);
        refresh(&mut cache, &[], |_| Ok(vec![]));
        assert!(cache.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
