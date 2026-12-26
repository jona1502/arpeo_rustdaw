//! Eigene Presets der eingebauten Effekte als Dateien (ADR 0068).
//!
//! Je Effekt ein Ordner, je Preset eine Datei: `$XDG_DATA_HOME/arpeo/presets/<Kurzname>/<Name>.json`.
//! Der Dateiname ist der Name des Presets, im Inhalt stehen der Kurzname des Effekts und die Werte
//! nach Reglername. Geschrieben wird atomar und nur für den Nutzer lesbar. Was kein Preset dieses
//! Effekts ist, überspringt die Liste und sagt warum. Die Aufrufe warten auf die Platte, die
//! Oberfläche macht sie im Hintergrund.

use std::path::PathBuf;

use rustdaw_ui::fx_presets::{EffectPresets, Preset, PresetList, SaveError};

use crate::json::{self, Json};
use crate::preset_files::{self as files, VERSION, safe};

/// Kennung im Feld `format`.
const FORMAT: &str = "arpeo-effekt-preset";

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
}

impl EffectPresets for FilePresets {
    fn list(&self, effect: &str) -> Result<PresetList, String> {
        files::list(&self.dir(effect)?, |name, text| {
            Ok(Preset {
                name: name.to_owned(),
                values: decode(text, effect)?,
            })
        })
    }

    fn save(&self, effect: &str, preset: &Preset, overwrite: bool) -> Result<(), SaveError> {
        let dir = self.dir(effect).map_err(SaveError::Failed)?;
        files::save(&dir, &preset.name, &encode(effect, preset), overwrite)
    }

    fn delete(&self, effect: &str, name: &str) -> Result<(), String> {
        files::delete(&self.dir(effect)?, name)
    }
}

/// Die Werte aus dem Inhalt einer Datei.
fn decode(text: &str, effect: &str) -> Result<Vec<(String, f32)>, String> {
    let doc = files::document(text, FORMAT, "Effekt Preset")?;
    match doc.get("effekt").and_then(Json::as_str) {
        Some(found) if found == effect => files::values(&doc),
        Some(found) => Err(format!("gehört zu {found}")),
        None => Err("Effekt fehlt".into()),
    }
}

/// Der Inhalt der Datei, ein Regler je Zeile.
fn encode(effect: &str, preset: &Preset) -> String {
    let mut out = format!(
        "{{\n  \"format\": {},\n  \"version\": {VERSION},\n  \"effekt\": {},\n  ",
        json::quote(FORMAT),
        json::quote(effect)
    );
    files::write_values(&mut out, &preset.values, "  ");
    out.push_str("\n}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::preset_files::MAX_BYTES;
    #[cfg(unix)]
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
        #[cfg(unix)]
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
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

    #[cfg(unix)]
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
