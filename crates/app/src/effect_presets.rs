//! Eigene Presets der eingebauten Effekte als Dateien (ADR 0068).
//!
//! Je Effekt ein Ordner, je Preset eine Datei: `$XDG_DATA_HOME/arpeo/presets/<Kurzname>/<Name>.json`.
//! Der Dateiname ist der Name des Presets, im Inhalt stehen der Kurzname des Effekts und die Werte
//! nach Reglername. Geschrieben wird atomar und nur für den Nutzer lesbar. Was kein Preset dieses
//! Effekts ist, überspringt die Liste und sagt warum. Die Aufrufe warten auf die Platte, die
//! Oberfläche macht sie im Hintergrund.

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::io::{ErrorKind, Read as _};
use std::path::{Path, PathBuf};

use rustdaw_plugins::private_fs::write_atomic;
use rustdaw_ui::fx_presets::{EffectPresets, Preset, PresetList, SaveError, clean_name};

use crate::json::{self, Json};

/// Kennung im Feld `format`.
const FORMAT: &str = "arpeo-effekt-preset";
/// Version des Aufbaus. Neuere Dateien liest diese Fassung nicht.
const VERSION: f64 = 1.0;
/// Größer ist kein Preset. Schützt vor versehentlich abgelegten großen Dateien.
const MAX_BYTES: u64 = 64 * 1024;
/// So viele Dateien liest die Liste je Effekt.
const MAX_FILES: usize = 2000;

/// Die Presets unter einem Ordner.
#[derive(Clone, Debug)]
pub struct FilePresets {
    root: PathBuf,
}

impl FilePresets {
    /// Presets unter `root`. Der Ordner entsteht erst beim Speichern.
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Die Presets im Datenordner des Nutzers, `None` ohne Datenordner.
    pub fn for_user() -> Option<Self> {
        crate::project_dirs::presets_root(
            std::env::var_os("XDG_DATA_HOME").as_deref(),
            std::env::var_os("HOME").as_deref(),
        )
        .map(Self::new)
    }

    fn dir(&self, effect: &str) -> Result<PathBuf, String> {
        safe(effect).map(|name| self.root.join(name))
    }

    fn file(&self, effect: &str, name: &str) -> Result<PathBuf, String> {
        Ok(self.dir(effect)?.join(format!("{}.json", safe(name)?)))
    }
}

/// Nur ein schon gesäuberter Name wird Teil eines Pfads.
fn safe(name: &str) -> Result<&str, String> {
    if clean_name(name).as_deref() == Some(name) {
        Ok(name)
    } else {
        Err(format!("\u{201e}{name}\u{201c} taugt nicht als Dateiname"))
    }
}

impl EffectPresets for FilePresets {
    fn list(&self, effect: &str) -> Result<PresetList, String> {
        let dir = self.dir(effect)?;
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(PresetList::default()),
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension() == Some(OsStr::new("json")))
            .collect();
        paths.sort();
        let mut list = PresetList::default();
        if paths.len() > MAX_FILES {
            let rest = paths.len() - MAX_FILES;
            list.skipped.push(format!("{rest} Dateien zu viel"));
            paths.truncate(MAX_FILES);
        }
        for path in paths {
            match read(&path, effect) {
                Ok(preset) => list.presets.push(preset),
                Err(why) => {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    list.skipped.push(format!("{name}: {why}"));
                }
            }
        }
        list.presets
            .sort_by_cached_key(|p| (p.name.to_lowercase(), p.name.clone()));
        Ok(list)
    }

    fn save(&self, effect: &str, preset: &Preset, overwrite: bool) -> Result<(), SaveError> {
        let path = self.file(effect, &preset.name).map_err(SaveError::Failed)?;
        // Auch ein kaputter Verweis gleichen Namens zählt als vorhanden.
        if !overwrite && path.symlink_metadata().is_ok() {
            return Err(SaveError::Exists);
        }
        write_atomic(&path, encode(effect, preset).as_bytes())
            .map_err(|e| SaveError::Failed(e.to_string()))
    }

    fn delete(&self, effect: &str, name: &str) -> Result<(), String> {
        match std::fs::remove_file(self.file(effect, name)?) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

/// Liest eine Datei. Der Fehler sagt in wenigen Worten, warum sie kein Preset ist.
fn read(path: &Path, effect: &str) -> Result<Preset, String> {
    let name = path
        .file_stem()
        .and_then(OsStr::to_str)
        .and_then(|n| safe(n).ok())
        .ok_or("Name nicht erlaubt")?;
    // Erst fragen, dann öffnen: eine Pipe hielte das Öffnen für immer auf.
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("keine Datei".into());
    }
    let mut text = String::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_BYTES + 1).read_to_string(&mut text))
        .map_err(|e| match e.kind() {
            ErrorKind::InvalidData => "kein Text".to_owned(),
            _ => e.to_string(),
        })?;
    if text.len() as u64 > MAX_BYTES {
        return Err("zu groß".into());
    }
    decode(&text, effect).map(|values| Preset {
        name: name.to_owned(),
        values,
    })
}

/// Die Werte aus dem Inhalt einer Datei.
fn decode(text: &str, effect: &str) -> Result<Vec<(String, f32)>, String> {
    let doc = json::parse(text).map_err(|e| format!("beschädigt ({e})"))?;
    if doc.get("format").and_then(Json::as_str) != Some(FORMAT) {
        return Err("kein Effekt Preset".into());
    }
    match doc.get("version") {
        Some(Json::Number(v)) if *v == VERSION => {}
        Some(Json::Number(v)) if *v > VERSION => return Err("aus einem neueren Arpeo".into()),
        _ => return Err("Version fehlt".into()),
    }
    match doc.get("effekt").and_then(Json::as_str) {
        Some(found) if found == effect => {}
        Some(found) => return Err(format!("gehört zu {found}")),
        None => return Err("Effekt fehlt".into()),
    }
    let Some(Json::Object(fields)) = doc.get("werte") else {
        return Err("Werte fehlen".into());
    };
    fields
        .iter()
        .map(|(name, value)| match value {
            Json::Number(v) if (*v as f32).is_finite() => Ok((name.clone(), *v as f32)),
            _ => Err(format!("{name} ist keine Zahl")),
        })
        .collect()
}

/// Der Inhalt der Datei, ein Regler je Zeile.
fn encode(effect: &str, preset: &Preset) -> String {
    let mut out = format!(
        "{{\n  \"format\": {},\n  \"version\": {VERSION},\n  \"effekt\": {},\n  \"werte\": {{",
        json::quote(FORMAT),
        json::quote(effect)
    );
    let mut separator = "";
    for (name, value) in preset.values.iter().filter(|(_, v)| v.is_finite()) {
        let _ = write!(out, "{separator}\n    {}: {value}", json::quote(name));
        separator = ",";
    }
    out.push_str("\n  }\n}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("arpeo-fxp-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn store(&self) -> FilePresets {
            FilePresets::new(self.0.join("presets"))
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn preset(name: &str, value: f32) -> Preset {
        Preset {
            name: name.into(),
            values: vec![("Schwelle".into(), value), ("Mix \"nass\"".into(), 0.1)],
        }
    }

    #[test]
    fn presets_come_back_as_they_were_saved_sorted_and_per_effect() {
        let t = Temp::new("round");
        let store = t.store();
        assert_eq!(store.list("Comp").unwrap(), PresetList::default());
        store
            .save("Comp", &preset("b Größe", -18.3), false)
            .unwrap();
        store.save("Comp", &preset("A", -6.0), false).unwrap();
        store.save("Pre 73", &preset("Andere", 1.0), false).unwrap();
        let list = store.list("Comp").unwrap();
        assert_eq!(list.presets, [preset("A", -6.0), preset("b Größe", -18.3)]);
        assert!(list.skipped.is_empty(), "{:?}", list.skipped);
        store.delete("Comp", "A").unwrap();
        store.delete("Comp", "A").unwrap();
        assert_eq!(store.list("Comp").unwrap().presets.len(), 1);
        assert_eq!(store.list("Pre 73").unwrap().presets.len(), 1);
    }

    #[test]
    fn the_file_is_readable_json_and_private() {
        let t = Temp::new("text");
        t.store().save("Comp", &preset("A", -6.5), false).unwrap();
        let path = t.0.join("presets/Comp/A.json");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\n    \"Schwelle\": -6.5,\n"), "{text}");
        assert!(text.contains("\"effekt\": \"Comp\""), "{text}");
        json::parse(&text).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let files = std::fs::read_dir(path.parent().unwrap()).unwrap().count();
        assert_eq!(files, 1, "keine Reste vom Schreiben");
    }

    #[test]
    fn an_existing_preset_is_only_replaced_on_demand() {
        let t = Temp::new("overwrite");
        let store = t.store();
        store.save("Comp", &preset("A", -1.0), false).unwrap();
        assert_eq!(
            store.save("Comp", &preset("A", -2.0), false),
            Err(SaveError::Exists)
        );
        assert_eq!(store.list("Comp").unwrap().presets, [preset("A", -1.0)]);
        store.save("Comp", &preset("A", -3.0), true).unwrap();
        assert_eq!(store.list("Comp").unwrap().presets, [preset("A", -3.0)]);
    }

    /// Die Oberfläche säubert Namen, die Ablage verlässt sich nicht darauf.
    #[test]
    fn nothing_is_written_or_deleted_outside_the_folder() {
        let t = Temp::new("escape");
        let store = t.store();
        let outside = t.0.join("fremd.json");
        std::fs::write(&outside, "x").unwrap();
        for name in [
            "../fremd",
            "../../fremd",
            "/tmp/fremd",
            "a/b",
            "",
            ".",
            "..",
        ] {
            assert!(
                matches!(
                    store.save("Comp", &preset(name, 1.0), true),
                    Err(SaveError::Failed(_))
                ),
                "{name:?}"
            );
            assert!(store.delete("Comp", name).is_err(), "{name:?}");
            assert!(store.save(name, &preset("A", 1.0), true).is_err());
            assert!(store.list(name).is_err(), "{name:?}");
        }
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "x");
        assert!(!t.0.join("presets").exists());
    }

    #[test]
    fn broken_and_foreign_files_are_skipped_and_named() {
        let t = Temp::new("broken");
        let store = t.store();
        store.save("Comp", &preset("Gut", -1.0), false).unwrap();
        store.save("EQ", &preset("Fremd", -1.0), false).unwrap();
        let dir = t.0.join("presets/Comp");
        std::fs::rename(t.0.join("presets/EQ/Fremd.json"), dir.join("Fremd.json")).unwrap();
        let good = std::fs::read_to_string(dir.join("Gut.json")).unwrap();
        let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        write("Halb.json", &good[..good.len() / 2]);
        write("Leer.json", "");
        write("Liste.json", "[1, 2]");
        write(
            "Neu.json",
            &good.replace("\"version\": 1", "\"version\": 2"),
        );
        write("Text.json", &good.replace("-1", "\"laut\""));
        write("Riesig.json", &" ".repeat(MAX_BYTES as usize + 1));
        write(".versteckt.json", &good);
        write("notiz.txt", "zählt nicht");
        std::fs::write(dir.join("Binär.json"), [0xff, 0xfe, 0x00]).unwrap();
        std::fs::create_dir(dir.join("Ordner.json")).unwrap();
        symlink("/dev/zero", dir.join("Endlos.json")).unwrap();
        symlink("fehlt", dir.join("Verweis.json")).unwrap();
        let list = store.list("Comp").unwrap();
        assert_eq!(list.presets, [preset("Gut", -1.0)]);
        for file in [
            "Fremd",
            "Halb",
            "Leer",
            "Liste",
            "Neu",
            "Text",
            "Riesig",
            ".versteckt",
            "Binär",
            "Ordner",
            "Endlos",
            "Verweis",
        ] {
            let start = format!("{file}.json: ");
            assert!(
                list.skipped.iter().any(|m| m.starts_with(&start)),
                "{file}: {:?}",
                list.skipped
            );
        }
        assert_eq!(list.skipped.len(), 12);
        assert!(
            list.skipped
                .contains(&"Fremd.json: gehört zu EQ".to_owned())
        );
    }
}
