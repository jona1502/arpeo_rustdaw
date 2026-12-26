//! Namen und Ablage der exportierten Dateien (ADR 0054): erst unter einem Zwischennamen, am
//! Ende alle zusammen unter ihren Namen. Eine vorhandene Datei wird nie überschrieben, der Satz
//! bekommt dann eine laufende Nummer. Stems liegen in einem eigenen Ordner.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Höchste laufende Nummer, die probiert wird.
const MAX_NUMBER: u32 = 10_000;

/// Macht aus einem freien Text einen Teil eines Dateinamens, höchstens `max` Bytes.
pub fn sanitize_name(name: &str, max: usize) -> String {
    let mut out = String::new();
    let cleaned = name.trim().chars().skip_while(|&c| c == '.').map(|c| {
        // Auch, was unter Windows nicht geht: Stems gehen oft an andere Rechner.
        if "/\\<>:\"|?*".contains(c) || c.is_control() {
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
    let out = out.trim().trim_end_matches(['.', ' ']);
    if out.is_empty() {
        "Export".to_owned()
    } else {
        out.to_owned()
    }
}

/// Die noch namenlosen Dateien eines Exports im Zielordner: der Mix als Datei, die Stems in einem
/// versteckten Ordner. Wird sie fallen gelassen, ohne dass [`Parts::publish`] lief, verschwinden
/// alle wieder, auch Ordner, die es vorher nicht gab.
#[derive(Debug)]
pub struct Parts {
    dir: PathBuf,
    /// Endung aller Dateien.
    ext: &'static str,
    /// Anfang der Zwischennamen, bei gleichzeitigen Exporten verschieden.
    prefix: String,
    /// Selbst angelegte Ordner, der äußerste zuerst.
    created: Vec<PathBuf>,
    mix: Option<PathBuf>,
    /// Der versteckte Ordner, sobald es ihn gibt.
    hidden: Option<PathBuf>,
    /// Namen der Stems darin.
    stems: Vec<String>,
}

impl Parts {
    /// Legt den Zielordner an, falls er fehlt. Die Dateien enden am Ende auf `ext`.
    pub fn new(dir: &Path, ext: &'static str) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let missing = dir
            .ancestors()
            .take_while(|d| !d.as_os_str().is_empty() && !d.exists());
        let mut created: Vec<PathBuf> = missing.map(Path::to_owned).collect();
        created.reverse();
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let parts = Self {
            dir: dir.to_owned(),
            ext,
            prefix: format!(".arpeo-export-{}-{id}", std::process::id()),
            created,
            mix: None,
            hidden: None,
            stems: Vec::new(),
        };
        std::fs::create_dir_all(dir)?;
        Ok(parts)
    }

    /// Der Zwischenname des Mixes.
    pub fn add_mix(&mut self) -> PathBuf {
        let path = self.dir.join(format!("{}.part", self.prefix));
        self.mix.insert(path).clone()
    }

    /// Der Zwischenname eines Stems. In seinem Ordner heißt er am Ende `<name>.<Endung>`, die
    /// Namen müssen verschieden sein.
    pub fn add_stem(&mut self, name: &str) -> io::Result<PathBuf> {
        let file = format!("{name}.{}", self.ext);
        let path = self.hidden()?.join(&file);
        self.stems.push(file);
        Ok(path)
    }

    /// Ein Ort für Zwischenergebnisse, `name` unterscheidet sie. Der Aufrufer löscht sie wieder.
    pub fn spool(&mut self, name: usize) -> io::Result<PathBuf> {
        Ok(self.hidden()?.join(format!(".spool-{name}")))
    }

    fn hidden(&mut self) -> io::Result<&Path> {
        if self.hidden.is_none() {
            let path = self.dir.join(format!("{}.parts", self.prefix));
            std::fs::create_dir(&path)?;
            self.hidden = Some(path);
        }
        Ok(self.hidden.as_deref().unwrap_or(&self.dir))
    }

    /// Gibt allem seinen Namen: der Mix wird `<base>.<Endung>`, die Stems kommen in den neuen
    /// Ordner `<folder>`. Liefert erst den Mix, dann die Stems in ihrer Reihenfolge. Ist einer der
    /// Namen belegt, bekommen beide `(2)`, `(3)` und so weiter. Gelingt es nicht für alle, bleibt
    /// nichts zurück.
    pub fn publish(self, base: &str, folder: &str) -> io::Result<Vec<PathBuf>> {
        let stems = self
            .hidden
            .iter()
            .flat_map(|h| self.stems.iter().map(|s| h.join(s)));
        if let Some(missing) = self.mix.iter().cloned().chain(stems).find(|p| !p.is_file()) {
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
            let mix = self.dir.join(format!("{base}{number}.{}", self.ext));
            let folder = self.dir.join(format!("{folder}{number}"));
            let taken = |path: &Path| path.symlink_metadata().is_ok();
            if self.mix.is_some() && taken(&mix) || !self.stems.is_empty() && taken(&folder) {
                continue;
            }
            if self.place(&mix, &folder)? {
                let mix = self.mix.is_some().then_some(mix);
                let stems = self.stems.iter().map(|s| folder.join(s));
                return Ok(mix.into_iter().chain(stems).collect());
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "kein freier Dateiname",
        ))
    }

    /// Setzt Mix und Ordner auf ihre Ziele. `false`, wenn inzwischen eines belegt ist, dann liegt
    /// wieder keines da.
    fn place(&self, mix: &Path, folder: &Path) -> io::Result<bool> {
        let taken = |e: io::Error| match e.kind() {
            io::ErrorKind::AlreadyExists => Ok(false),
            _ => Err(e),
        };
        if let Some(part) = &self.mix
            && let Err(e) = place_new(part, mix)
        {
            return taken(e);
        }
        let hidden = self.hidden.as_ref().filter(|_| !self.stems.is_empty());
        if let Some(hidden) = hidden
            && let Err(e) = place_folder(hidden, folder)
        {
            if self.mix.is_some() {
                let _ = std::fs::remove_file(mix);
            }
            return taken(e);
        }
        Ok(true)
    }
}

impl Drop for Parts {
    fn drop(&mut self) {
        if let Some(part) = &self.mix {
            let _ = std::fs::remove_file(part);
            // Zwischendatei von `write_wav`, falls das Schreiben mittendrin endete.
            let mut tmp = part.as_os_str().to_owned();
            tmp.push(".tmp");
            let _ = std::fs::remove_file(PathBuf::from(tmp));
        }
        if let Some(hidden) = &self.hidden {
            let _ = std::fs::remove_dir_all(hidden);
        }
        // Nur leere Ordner lassen sich so löschen, nach einem gelungenen Export also keiner.
        for dir in self.created.iter().rev() {
            let _ = std::fs::remove_dir(dir);
        }
    }
}

/// Gibt dem Ordner `from` den Namen `to`, ohne je etwas Vorhandenes zu ersetzen: erst entsteht
/// `to` leer, das scheitert bei einem belegten Namen, dann nimmt `from` den Platz ein.
fn place_folder(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir(to)?;
    std::fs::rename(from, to).inspect_err(|_| {
        let _ = std::fs::remove_dir(to);
    })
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

    fn mix(parts: &mut Parts, content: &str) {
        std::fs::write(parts.add_mix(), content).unwrap();
    }

    fn stem(parts: &mut Parts, name: &str) {
        std::fs::write(parts.add_stem(name).unwrap(), name).unwrap();
    }

    #[test]
    fn names_lose_what_some_system_forbids() {
        assert_eq!(sanitize_name("  a/b\\c\0d\ne  ", 100), "a_b_c_d_e");
        assert_eq!(sanitize_name("Wer? <\"A|B\">: *", 100), "Wer_ __A_B___ _");
        assert_eq!(sanitize_name("..", 100), "Export");
        assert_eq!(sanitize_name(".versteckt", 100), "versteckt");
        assert_eq!(sanitize_name("Kick. .", 100), "Kick");
        assert_eq!(sanitize_name("", 100), "Export");
        // Nie mitten im Zeichen gekürzt.
        assert_eq!(sanitize_name("ääää", 5), "ää");
    }

    #[test]
    fn the_mix_lies_beside_the_folder_of_the_stems() {
        let dir = tmp("publish").join("neu");
        let mut parts = Parts::new(&dir, "wav").unwrap();
        mix(&mut parts, "mix");
        stem(&mut parts, "01 Kick");
        stem(&mut parts, "02 Snare");
        let spool = parts.spool(0).unwrap();
        std::fs::write(&spool, "x").unwrap();
        std::fs::remove_file(spool).unwrap();
        let paths = parts.publish("Song 48kHz", "Song Stems").unwrap();
        let folder = dir.join("Song Stems");
        let want = [
            dir.join("Song 48kHz.wav"),
            folder.join("01 Kick.wav"),
            folder.join("02 Snare.wav"),
        ];
        assert_eq!(paths, want);
        assert_eq!(names(&dir), ["Song 48kHz.wav", "Song Stems"]);
        assert_eq!(names(&folder), ["01 Kick.wav", "02 Snare.wav"]);
        assert_eq!(std::fs::read(&paths[0]).unwrap(), b"mix");
    }

    #[test]
    fn either_part_works_alone() {
        let dir = tmp("alone");
        let mut parts = Parts::new(&dir, "wav").unwrap();
        mix(&mut parts, "mix");
        assert_eq!(parts.publish("A", "A Stems").unwrap(), [dir.join("A.wav")]);
        let mut parts = Parts::new(&dir, "wav").unwrap();
        stem(&mut parts, "01 x");
        // Die Datei des Mixes stört die Stems nicht.
        let paths = parts.publish("A", "A Stems").unwrap();
        assert_eq!(paths, [dir.join("A Stems/01 x.wav")]);
        assert_eq!(names(&dir), ["A Stems", "A.wav"]);
    }

    #[test]
    fn what_exists_is_kept_and_the_whole_set_gets_a_number() {
        let dir = tmp("number");
        // Auch ein leerer Ordner gehört jemandem.
        std::fs::create_dir(dir.join("Song Stems")).unwrap();
        std::fs::write(dir.join("Song (2).wav"), "alt").unwrap();
        let mut parts = Parts::new(&dir, "wav").unwrap();
        mix(&mut parts, "mix");
        stem(&mut parts, "01 Kick");
        let paths = parts.publish("Song", "Song Stems").unwrap();
        let want = [
            dir.join("Song (3).wav"),
            dir.join("Song Stems (3)/01 Kick.wav"),
        ];
        assert_eq!(paths, want);
        assert!(names(&dir.join("Song Stems")).is_empty());
        assert_eq!(std::fs::read(dir.join("Song (2).wav")).unwrap(), b"alt");
        assert_eq!(names(&dir).len(), 4);
    }

    #[test]
    fn dropped_parts_leave_neither_files_nor_new_folders() {
        let dir = tmp("drop");
        for target in [dir.clone(), dir.join("neu/tief")] {
            let mut parts = Parts::new(&target, "wav").unwrap();
            mix(&mut parts, "halb");
            stem(&mut parts, "01 x");
            // Nie geschrieben, stört nicht.
            parts.add_stem("02 y").unwrap();
            std::fs::write(parts.spool(1).unwrap(), "x").unwrap();
            drop(parts);
            assert!(names(&dir).is_empty(), "{:?}", names(&dir));
        }
        // Ein Ordner, in dem inzwischen etwas liegt, bleibt.
        let parts = Parts::new(&dir.join("neu"), "wav").unwrap();
        std::fs::write(dir.join("neu/fremd"), "x").unwrap();
        drop(parts);
        assert_eq!(names(&dir.join("neu")), ["fremd"]);
    }

    #[test]
    fn a_missing_part_publishes_nothing() {
        let dir = tmp("missing");
        let mut parts = Parts::new(&dir, "wav").unwrap();
        mix(&mut parts, "mix");
        parts.add_stem("01 x").unwrap();
        assert!(parts.publish("Song", "Song Stems").is_err());
        assert!(names(&dir).is_empty());
    }
}
