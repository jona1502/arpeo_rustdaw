//! Eigene Effektketten als Dateien (ADR 0073), nach denselben Regeln wie die Presets
//! ([`crate::effect_presets`]).
//!
//! Je Kette eine Datei: `$XDG_DATA_HOME/arpeo/chains/<Name>.json`. Im Inhalt stehen die Effekte ab
//! Platz A mit Kurzname, Bypass und den Werten nach Reglername. Was keine Kette ist oder einen
//! unbekannten Effekt nennt, überspringt die Liste und sagt warum.

use std::fmt::Write as _;
use std::path::PathBuf;

use rustdaw_model::INSERT_SLOTS;
use rustdaw_ui::fx_chains::{Chain, ChainEffect};
use rustdaw_ui::fx_params::FxKind;
use rustdaw_ui::fx_presets::{PresetList, PresetStore, SaveError};

use crate::json::{self, Json};
use crate::preset_files::{self as files, VERSION};

/// Kennung im Feld `format`.
const FORMAT: &str = "arpeo-effektkette";

/// Die Ketten in einem Ordner.
#[derive(Clone, Debug)]
pub struct FileChains {
    dir: PathBuf,
}

impl FileChains {
    /// Ketten in `dir`. Der Ordner entsteht erst beim Speichern.
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Die Ketten im Datenordner des Nutzers, `None` ohne Datenordner.
    pub fn for_user() -> Option<Self> {
        crate::project_dirs::chains_root(
            std::env::var_os("XDG_DATA_HOME").as_deref(),
            std::env::var_os("HOME").as_deref(),
        )
        .map(Self::new)
    }
}

impl PresetStore<Chain> for FileChains {
    fn list(&self) -> Result<PresetList<Chain>, String> {
        files::list(&self.dir, |name, text| {
            Ok(Chain {
                name: name.to_owned(),
                effects: decode(text)?,
            })
        })
    }

    fn save(&self, chain: &Chain, overwrite: bool) -> Result<(), SaveError> {
        files::save(&self.dir, &chain.name, &encode(chain), overwrite)
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        files::delete(&self.dir, name)
    }
}

/// Die Effekte aus dem Inhalt einer Datei.
fn decode(text: &str) -> Result<Vec<ChainEffect>, String> {
    let doc = files::document(text, FORMAT, "Kette")?;
    let Some(Json::Array(items)) = doc.get("effekte") else {
        return Err("Effekte fehlen".into());
    };
    if !(1..=INSERT_SLOTS).contains(&items.len()) {
        return Err(format!(
            "{} Effekte statt 1 bis {INSERT_SLOTS}",
            items.len()
        ));
    }
    items.iter().map(effect).collect()
}

fn effect(item: &Json) -> Result<ChainEffect, String> {
    let name = item.get("effekt").and_then(Json::as_str);
    let name = name.ok_or("Effekt ohne Namen")?;
    if FxKind::from_name(name).is_none() {
        return Err(format!("den Effekt {name} gibt es nicht"));
    }
    let bypass = match item.get("bypass") {
        None => false,
        Some(Json::Bool(on)) => *on,
        Some(_) => return Err(format!("{name}: Bypass ist kein Schalter")),
    };
    Ok(ChainEffect {
        effect: name.to_owned(),
        bypass,
        values: files::values(item).map_err(|e| format!("{name}: {e}"))?,
    })
}

/// Der Inhalt der Datei, ein Regler je Zeile.
fn encode(chain: &Chain) -> String {
    let mut out = format!(
        "{{\n  \"format\": {},\n  \"version\": {VERSION},\n  \"effekte\": [",
        json::quote(FORMAT)
    );
    let mut separator = "";
    for effect in &chain.effects {
        let _ = write!(
            out,
            "{separator}\n    {{\n      \"effekt\": {},\n      \"bypass\": {},\n      ",
            json::quote(&effect.effect),
            effect.bypass
        );
        files::write_values(&mut out, &effect.values, "      ");
        out.push_str("\n    }");
        separator = ",";
    }
    out.push_str("\n  ]\n}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("arpeo-fxc-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn store(&self) -> FileChains {
            FileChains::new(self.0.join("chains"))
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn chain(name: &str, level: f32) -> Chain {
        let effect = |effect: &str, bypass, values| ChainEffect {
            effect: effect.into(),
            bypass,
            values,
        };
        Chain {
            name: name.into(),
            effects: vec![
                effect("Tune", false, vec![("Tempo".into(), level)]),
                effect("Comp", true, Vec::new()),
            ],
        }
    }

    #[test]
    fn chains_come_back_as_they_were_saved() {
        let t = Temp::new("round");
        let store = t.store();
        assert_eq!(store.list().unwrap(), PresetList::default());
        store.save(&chain("b Höhe", 12.5), false).unwrap();
        store.save(&chain("A", 1.0), false).unwrap();
        let list = store.list().unwrap();
        assert_eq!(list.presets, [chain("A", 1.0), chain("b Höhe", 12.5)]);
        assert!(list.skipped.is_empty(), "{:?}", list.skipped);
        assert_eq!(store.save(&chain("A", 2.0), false), Err(SaveError::Exists));
        store.save(&chain("A", 2.0), true).unwrap();
        assert_eq!(store.list().unwrap().presets[0], chain("A", 2.0));
        store.delete("A").unwrap();
        store.delete("A").unwrap();
        assert_eq!(store.list().unwrap().presets.len(), 1);
        assert!(store.delete("../b").is_err());
        assert!(store.save(&chain("../b", 0.0), true).is_err());
    }

    #[test]
    fn a_factory_chain_survives_the_file() {
        for factory in rustdaw_ui::fx_chains::factory() {
            let chain = factory.chain();
            assert_eq!(decode(&encode(&chain)).as_ref(), Ok(&chain.effects));
        }
    }

    #[test]
    fn broken_and_foreign_files_are_skipped_and_named() {
        let t = Temp::new("broken");
        let store = t.store();
        store.save(&chain("Gut", 1.0), false).unwrap();
        let file = |effects: &str| {
            format!("{{\"format\":\"{FORMAT}\",\"version\":1,\"effekte\":{effects}}}")
        };
        let one = |fields: &str| file(&format!("[{{{fields}}}]"));
        let cases = [
            ("a", "{".to_owned(), "beschädigt"),
            (
                "b",
                "{\"format\":\"arpeo-effekt-preset\"}".to_owned(),
                "nicht als Kette",
            ),
            ("c", file("[]"), "0 Effekte"),
            (
                "d",
                one("\"effekt\":\"Neu\",\"werte\":{}"),
                "Neu gibt es nicht",
            ),
            ("e", one("\"effekt\":\"EQ\""), "EQ: Werte fehlen"),
            (
                "f",
                one("\"effekt\":\"EQ\",\"bypass\":1,\"werte\":{}"),
                "EQ: Bypass",
            ),
            ("g", one("\"werte\":{}"), "Effekt ohne Namen"),
            ("h", file("3"), "Effekte fehlen"),
        ];
        for (name, text, _) in &cases {
            std::fs::write(t.0.join(format!("chains/{name}.json")), text).unwrap();
        }
        let list = store.list().unwrap();
        assert_eq!(list.presets, [chain("Gut", 1.0)]);
        assert_eq!(list.skipped.len(), cases.len());
        for (skipped, (name, _, why)) in list.skipped.iter().zip(&cases) {
            assert!(skipped.starts_with(&format!("{name}.json: ")), "{skipped}");
            assert!(skipped.contains(why), "{skipped}");
        }
    }
}
