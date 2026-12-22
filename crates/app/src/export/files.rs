//! Namen und Ablage der exportierten Dateien (ADR 0054): erst unter einem Zwischennamen, am
//! Ende alle zusammen unter ihren Namen. Eine vorhandene Datei wird nie überschrieben, der Satz
//! bekommt dann eine laufende Nummer.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Höchste laufende Nummer, die probiert wird.
const MAX_NUMBER: u32 = 10_000;

/// Macht aus einem freien Text einen Teil eines Dateinamens, höchstens `max` Bytes.
pub fn sanitize_name(name: &str, max: usize) -> String {
    let mut out = String::new();
    let cleaned = name.trim().chars().skip_while(|&c| c == '.').map(|c| {
        if c == '/' || c == '\\' || c.is_control() {
            '_'
        } else {
            c
        }
    });
    for c in cleaned {
        if out.len() + c.len_utf8() > max {
            break;
        }
        out.push(c);
    }
    let out = out.trim();
    if out.is_empty() {
        "Export".to_owned()
    } else {
        out.to_owned()
    }
}

/// Die noch namenlosen Dateien eines Exports im Zielordner. Wird sie fallen gelassen, ohne dass
/// [`Parts::publish`] lief, verschwinden alle wieder.
#[derive(Debug)]
pub struct Parts {
    dir: PathBuf,
    /// Unterscheidet die Zwischennamen gleichzeitiger Exporte.
    id: u64,
    /// Zwischenname und Anhang an den Grundnamen.
    files: Vec<(PathBuf, String)>,
}

impl Parts {
    /// Legt den Zielordner an, falls er fehlt.
    pub fn new(dir: &Path) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::fs::create_dir_all(dir)?;
        Ok(Self {
            dir: dir.to_owned(),
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            files: Vec::new(),
        })
    }

    /// Der Zwischenname der nächsten Datei. Ihr Name am Ende ist `<Grundname><tail>.<Endung>`.
    pub fn add(&mut self, tail: &str) -> PathBuf {
        let name = format!(
            ".arpeo-export-{}-{}-{}.part",
            std::process::id(),
            self.id,
            self.files.len()
        );
        let path = self.dir.join(name);
        self.files.push((path.clone(), tail.to_owned()));
        path
    }

    /// Gibt allen Dateien ihre Namen und liefert sie in der Reihenfolge von [`Parts::add`].
    /// Ist einer der Namen belegt, bekommt der Grundname `(2)`, `(3)` und so weiter. Gelingt es
    /// nicht für alle, bleibt keine Datei zurück.
    pub fn publish(self, base: &str, ext: &str) -> io::Result<Vec<PathBuf>> {
        if let Some((missing, _)) = self.files.iter().find(|(p, _)| !p.is_file()) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} fehlt", missing.display()),
            ));
        }
        for n in 1..=MAX_NUMBER {
            let number = if n == 1 {
                String::new()
            } else {
                format!(" ({n})")
            };
            let targets: Vec<PathBuf> = self
                .files
                .iter()
                .map(|(_, tail)| self.dir.join(format!("{base}{number}{tail}.{ext}")))
                .collect();
            if targets.iter().any(|t| t.symlink_metadata().is_ok()) {
                continue;
            }
            if self.place(&targets)? {
                return Ok(targets);
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "kein freier Dateiname",
        ))
    }

    /// Setzt jede Datei auf ihr Ziel. `false`, wenn inzwischen ein Ziel belegt ist, dann liegt
    /// wieder keines da.
    fn place(&self, targets: &[PathBuf]) -> io::Result<bool> {
        for (i, ((part, _), target)) in self.files.iter().zip(targets).enumerate() {
            if let Err(e) = place_new(part, target) {
                for done in &targets[..i] {
                    let _ = std::fs::remove_file(done);
                }
                return match e.kind() {
                    io::ErrorKind::AlreadyExists => Ok(false),
                    _ => Err(e),
                };
            }
        }
        Ok(true)
    }
}

impl Drop for Parts {
    fn drop(&mut self) {
        for (part, _) in &self.files {
            let _ = std::fs::remove_file(part);
            // Zwischendatei von `write_wav`, falls das Schreiben mittendrin endete.
            let mut tmp = part.as_os_str().to_owned();
            tmp.push(".tmp");
            let _ = std::fs::remove_file(PathBuf::from(tmp));
        }
    }
}

/// Legt `part` unter `target` ab, ohne je eine vorhandene Datei zu ersetzen: ein harter Verweis
/// scheitert dann. Kann das Dateisystem keine (FAT auf einem Stick), wird nach einem letzten
/// Blick umbenannt. Der Zwischenname bleibt liegen, bis [`Parts`] fällt.
fn place_new(part: &Path, target: &Path) -> io::Result<()> {
    match std::fs::hard_link(part, target) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
        Err(_) if target.symlink_metadata().is_err() => std::fs::rename(part, target),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("arpeo-export-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        v.sort();
        v
    }

    fn write(parts: &mut Parts, tail: &str, content: &str) {
        std::fs::write(parts.add(tail), content).unwrap();
    }

    #[test]
    fn names_lose_separators_control_characters_and_leading_dots() {
        assert_eq!(sanitize_name("  a/b\\c\0d\ne  ", 100), "a_b_c_d_e");
        assert_eq!(sanitize_name("..", 100), "Export");
        assert_eq!(sanitize_name(".versteckt", 100), "versteckt");
        assert_eq!(sanitize_name("", 100), "Export");
        // Nie mitten im Zeichen gekürzt.
        assert_eq!(sanitize_name("ääää", 5), "ää");
    }

    #[test]
    fn publishing_names_the_files_and_leaves_no_parts() {
        let dir = tmp("publish").join("neu");
        let mut parts = Parts::new(&dir).unwrap();
        write(&mut parts, "", "mix");
        write(&mut parts, " - 01 Kick", "kick");
        let paths = parts.publish("Song", "wav").unwrap();
        assert_eq!(
            paths,
            [dir.join("Song.wav"), dir.join("Song - 01 Kick.wav")]
        );
        assert_eq!(names(&dir), ["Song - 01 Kick.wav", "Song.wav"]);
        assert_eq!(std::fs::read(&paths[0]).unwrap(), b"mix");
    }

    #[test]
    fn an_existing_file_is_kept_and_the_whole_set_gets_a_number() {
        let dir = tmp("number");
        std::fs::write(dir.join("Song - 01 Kick.wav"), "alt").unwrap();
        std::fs::write(dir.join("Song (2).wav"), "alt2").unwrap();
        let mut parts = Parts::new(&dir).unwrap();
        write(&mut parts, "", "mix");
        write(&mut parts, " - 01 Kick", "kick");
        let paths = parts.publish("Song", "wav").unwrap();
        assert_eq!(
            paths,
            [dir.join("Song (3).wav"), dir.join("Song (3) - 01 Kick.wav")]
        );
        assert_eq!(
            std::fs::read(dir.join("Song - 01 Kick.wav")).unwrap(),
            b"alt"
        );
        assert_eq!(std::fs::read(dir.join("Song (2).wav")).unwrap(), b"alt2");
        assert_eq!(names(&dir).len(), 4);
    }

    #[test]
    fn dropped_parts_leave_nothing_behind() {
        let dir = tmp("drop");
        let mut parts = Parts::new(&dir).unwrap();
        write(&mut parts, "", "halb");
        // Ein Teil, das nie geschrieben wurde, stört nicht.
        let _ = parts.add(" - 01 x");
        drop(parts);
        assert!(names(&dir).is_empty());
    }

    #[test]
    fn a_missing_part_publishes_nothing() {
        let dir = tmp("missing");
        let mut parts = Parts::new(&dir).unwrap();
        write(&mut parts, "", "mix");
        let _ = parts.add(" - 01 x");
        assert!(parts.publish("Song", "wav").is_err());
        assert!(names(&dir).is_empty());
    }
}
