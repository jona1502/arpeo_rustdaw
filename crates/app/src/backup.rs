//! Sicherungen im Ordner `Backup/` eines Projekts (ADR 0051).
//!
//! Eine Sicherung heißt `<Name> YYYY-MM-DD HH-MM-SS.rustdaw` (UTC), bei gleicher Sekunde mit
//! `-2`, `-3` vor der Endung. Aufgeräumt wird nur, was genau so heißt und eine gewöhnliche Datei
//! ist, alles andere im Ordner bleibt. Keine Sicherung überschreibt eine andere.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::project_dirs::timestamp_name;

/// So viele Sicherungen bleiben je Projektname.
pub const KEEP: usize = 20;
/// Endung der Sicherungen, wie die Projektdatei.
const SUFFIX: &str = ".rustdaw";

/// Anfang und Ende des Namens der Nebendatei.
const PART_PREFIX: &str = ".backup-";
const PART_SUFFIX: &str = ".part";

/// Wann eine Sicherung entstand, zum Sortieren: Zeitstempel und laufende Nummer.
pub type Stamp = (String, u32);

/// Der Zeitstempel `YYYY-MM-DD HH-MM-SS`.
fn stamp_text(unix_secs: u64) -> String {
    timestamp_name(unix_secs).replace('_', " ")
}

/// Der Name der `n`ten Sicherung der Sekunde `stamp`.
fn file_name(project: &str, stamp: &str, n: u32) -> String {
    if n <= 1 {
        format!("{project} {stamp}{SUFFIX}")
    } else {
        format!("{project} {stamp}-{n}{SUFFIX}")
    }
}

/// Zeitstempel und Nummer, wenn `name` genau eine Sicherung von `project` ist.
pub fn parse(name: &str, project: &str) -> Option<Stamp> {
    let rest = name
        .strip_prefix(project)?
        .strip_prefix(' ')?
        .strip_suffix(SUFFIX)?;
    let stamp = rest.get(..19)?;
    let shaped = stamp.bytes().enumerate().all(|(i, b)| match i {
        4 | 7 | 13 | 16 => b == b'-',
        10 => b == b' ',
        _ => b.is_ascii_digit(),
    });
    if !shaped {
        return None;
    }
    let n = match &rest[19..] {
        "" => 1,
        tail => {
            let digits = tail.strip_prefix('-')?;
            if digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            digits.parse().ok().filter(|n| *n >= 2)?
        }
    };
    Some((stamp.to_owned(), n))
}

/// Die Sicherungen von `project` in `dir`, die neueste zuerst.
pub fn list(dir: &Path, project: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<(Stamp, PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| {
            let stamp = parse(e.file_name().to_str()?, project)?;
            Some((stamp, e.path()))
        })
        .collect();
    found.sort();
    found.into_iter().rev().map(|(_, path)| path).collect()
}

/// Löscht alle Sicherungen von `project` in `dir` bis auf die `keep` neuesten. Gibt die Zahl der
/// gelöschten zurück.
pub fn prune(dir: &Path, project: &str, keep: usize) -> usize {
    list(dir, project)
        .iter()
        .skip(keep)
        .filter(|path| std::fs::remove_file(path).is_ok())
        .count()
}

/// Schreibt `bytes` als neue Sicherung von `project` nach `dir`, erst in eine Nebendatei: eine
/// Sicherung ist ganz da oder gar nicht.
pub fn write(dir: &Path, project: &str, unix_secs: u64, bytes: &[u8]) -> io::Result<PathBuf> {
    use std::os::unix::fs::OpenOptionsExt;
    rustdaw_plugins::private_fs::create_private_dir_all(dir)?;
    // Eigener Name je Aufruf: Speichern und Autosave können gleichzeitig schreiben.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let part = dir.join(format!(
        "{PART_PREFIX}{}-{}{PART_SUFFIX}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&part)?;
    let written = file
        .write_all(bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| publish(dir, project, &stamp_text(unix_secs), &part));
    let _ = std::fs::remove_file(&part);
    written
}

/// Ob `path` die Nebendatei einer Sicherung ist, die gerade entsteht oder liegen blieb.
pub fn is_part(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with(PART_PREFIX) && n.ends_with(PART_SUFFIX))
}

/// Gibt der fertigen Nebendatei den ersten freien Namen.
fn publish(dir: &Path, project: &str, stamp: &str, part: &Path) -> io::Result<PathBuf> {
    // Nummern zählen weiter, auch wenn eine frühere schon aufgeräumt ist.
    let used = list(dir, project)
        .iter()
        .filter_map(|p| parse(p.file_name()?.to_str()?, project))
        .filter(|(s, _)| s == stamp)
        .map(|(_, n)| n)
        .max()
        .unwrap_or(0);
    for n in used + 1.. {
        let target = dir.join(file_name(project, stamp, n));
        match std::fs::hard_link(part, &target) {
            Ok(()) => return Ok(target),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            // Ein Dateisystem ohne harte Links.
            Err(e) => {
                if target.symlink_metadata().is_ok() {
                    continue;
                }
                return std::fs::rename(part, &target).map(|()| target).or(Err(e));
            }
        }
    }
    Err(io::Error::other("kein freier Name für die Sicherung"))
}

#[cfg(test)]
mod tests;
