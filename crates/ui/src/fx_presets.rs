//! Eigene Presets und Werkspresets der eingebauten Effekte (ADR 0068), ohne gpui.
//!
//! Ein Preset hält die Werte nach dem Namen des Reglers, nicht nach seinem Index. So bleibt die
//! Datei lesbar, und ein Preset überlebt neue Regler. Dateien liest und schreibt die app hinter
//! [`EffectPresets`], immer aus einem Hintergrund Task.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use crate::fx_params::FxKind;
use crate::fx_values::{defaults, normalize};
use crate::history::{Commands, Edit, InsertState};
use crate::popup::effect_logic::Key;
use crate::tune_melody::is_source;

mod factory;

pub use factory::{FactoryPreset, factory};

/// Längster Name eines Presets in Zeichen.
pub const NAME_CHARS: usize = 60;
/// Längster Name in Bytes. Ein Dateiname fasst 255, Endung und Zusatz beim Schreiben brauchen
/// auch Platz.
const NAME_BYTES: usize = 180;

/// Ein Preset: Name und Werte nach Reglername (siehe [`FxKind::param_label`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preset {
    /// Der Name, wie [`clean_name`] ihn liefert.
    pub name: String,
    /// Reglername und Wert in der Einheit des Reglers.
    pub values: Vec<(String, f32)>,
}

/// Was eine Liste zeigt und eine Ablage speichert: ein Preset oder eine Kette.
pub trait PresetEntry: Clone + PartialEq + 'static {
    /// Der Name in der Liste.
    fn name(&self) -> &str;
}

impl PresetEntry for Preset {
    fn name(&self) -> &str {
        &self.name
    }
}

/// Die eigenen Presets eines Effekts oder die eigenen Ketten.
#[derive(Clone, Debug, PartialEq)]
pub struct PresetList<T = Preset> {
    /// Nach Name sortiert.
    pub presets: Vec<T>,
    /// Übersprungene Dateien, je eine Meldung mit Dateiname und Grund.
    pub skipped: Vec<String>,
}

impl<T> Default for PresetList<T> {
    fn default() -> Self {
        Self {
            presets: Vec::new(),
            skipped: Vec::new(),
        }
    }
}

/// Warum ein Preset nicht gespeichert wurde.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveError {
    /// Es gibt schon eines mit dem Namen, und Überschreiben war nicht erlaubt.
    Exists,
    /// Alles andere, als Text für den Nutzer.
    Failed(String),
}

/// Ablage der eigenen Presets. Die Aufrufe dürfen auf die Platte warten, die Oberfläche ruft sie
/// deshalb nur im Hintergrund.
pub trait EffectPresets: Send + Sync {
    /// Die eigenen Presets des Effekts mit dem Kurznamen `effect`.
    fn list(&self, effect: &str) -> Result<PresetList, String>;

    /// Legt `preset` ab. Ein vorhandenes ersetzt nur, wer `overwrite` setzt.
    fn save(&self, effect: &str, preset: &Preset, overwrite: bool) -> Result<(), SaveError>;

    /// Löscht das Preset `name`. Fehlt es schon, ist das kein Fehler.
    fn delete(&self, effect: &str, name: &str) -> Result<(), String>;
}

/// Ablage einer Liste, etwa der eigenen Ketten. Für die Aufrufe gilt dasselbe wie bei
/// [`EffectPresets`].
pub trait PresetStore<T>: Send + Sync {
    /// Alle Einträge.
    fn list(&self) -> Result<PresetList<T>, String>;

    /// Legt `entry` ab. Einen vorhandenen ersetzt nur, wer `overwrite` setzt.
    fn save(&self, entry: &T, overwrite: bool) -> Result<(), SaveError>;

    /// Löscht den Eintrag `name`. Fehlt er schon, ist das kein Fehler.
    fn delete(&self, name: &str) -> Result<(), String>;
}

/// Die Presets eines Effekts als [`PresetStore`].
pub struct OfEffect {
    /// Kurzname des Effekts.
    pub effect: String,
    /// Die Ablage aller Effekte.
    pub all: Arc<dyn EffectPresets>,
}

impl PresetStore<Preset> for OfEffect {
    fn list(&self) -> Result<PresetList, String> {
        self.all.list(&self.effect)
    }

    fn save(&self, preset: &Preset, overwrite: bool) -> Result<(), SaveError> {
        self.all.save(&self.effect, preset, overwrite)
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        self.all.delete(&self.effect, name)
    }
}

/// Presets nur im Arbeitsspeicher, für Tests und die Oberfläche ohne app.
#[derive(Debug, Default)]
pub struct MemoryPresets {
    stored: Mutex<BTreeMap<(String, String), Preset>>,
}

impl EffectPresets for MemoryPresets {
    fn list(&self, effect: &str) -> Result<PresetList, String> {
        let stored = self.stored.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(PresetList {
            presets: stored
                .iter()
                .filter(|((e, _), _)| e == effect)
                .map(|(_, p)| p.clone())
                .collect(),
            skipped: Vec::new(),
        })
    }

    fn save(&self, effect: &str, preset: &Preset, overwrite: bool) -> Result<(), SaveError> {
        let mut stored = self.stored.lock().unwrap_or_else(PoisonError::into_inner);
        let key = (effect.to_owned(), preset.name.clone());
        if !overwrite && stored.contains_key(&key) {
            return Err(SaveError::Exists);
        }
        stored.insert(key, preset.clone());
        Ok(())
    }

    fn delete(&self, effect: &str, name: &str) -> Result<(), String> {
        let mut stored = self.stored.lock().unwrap_or_else(PoisonError::into_inner);
        stored.remove(&(effect.to_owned(), name.to_owned()));
        Ok(())
    }
}

/// Ein [`PresetStore`] nur im Arbeitsspeicher, für Tests und die Mock Engine.
pub struct MemoryStore<T>(Mutex<BTreeMap<String, T>>);

impl<T> Default for MemoryStore<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T: PresetEntry + Send> PresetStore<T> for MemoryStore<T> {
    fn list(&self) -> Result<PresetList<T>, String> {
        let stored = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(PresetList {
            presets: stored.values().cloned().collect(),
            skipped: Vec::new(),
        })
    }

    fn save(&self, entry: &T, overwrite: bool) -> Result<(), SaveError> {
        let mut stored = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if !overwrite && stored.contains_key(entry.name()) {
            return Err(SaveError::Exists);
        }
        stored.insert(entry.name().to_owned(), entry.clone());
        Ok(())
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        let mut stored = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        stored.remove(name);
        Ok(())
    }
}

/// Das Laden eines Presets als Undo Schritt. Zurücknehmen stellt alle Regler auf den Stand vor
/// dem Laden, auch die danach von Hand bewegten: einzelne Regler zeichnet der Verlauf nicht auf.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadPresetEdit {
    /// Der Platz.
    pub key: Key,
    /// Art des Effekts.
    pub kind: FxKind,
    /// Name des Presets.
    pub name: String,
    /// Werte vorher.
    pub from: Vec<f32>,
    /// Werte des Presets.
    pub to: Vec<f32>,
}

impl Edit for LoadPresetEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn insert_values(&self, redo: bool) -> Vec<InsertState> {
        vec![InsertState {
            key: self.key,
            kind: self.kind,
            values: if redo { &self.to } else { &self.from }.clone(),
        }]
    }

    fn approx_bytes(&self) -> usize {
        std::mem::size_of_val(self)
            + self.name.len()
            + (self.from.len() + self.to.len()) * std::mem::size_of::<f32>()
    }

    fn label(&self) -> String {
        format!("Preset \u{201e}{}\u{201c} laden", self.name)
    }
}

/// Zeichen ohne eigenes Bild: Breite Null, Schreibrichtung, Füllzeichen, Varianten und Markierungen.
/// Zwei Namen, die gleich aussehen, wären damit verschiedene Dateien, und Richtungszeichen
/// vertauschen die Anzeige.
fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{AD}' | '\u{34F}' | '\u{61C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}'
        | '\u{180B}'..='\u{180F}'
        | '\u{200B}'..='\u{200F}'
        | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}'
        | '\u{2800}' | '\u{3164}' | '\u{FEFF}' | '\u{FFA0}'
        | '\u{FE00}'..='\u{FE0F}'
        | '\u{FFF0}'..='\u{FFFB}'
        | '\u{1BCA0}'..='\u{1BCA3}'
        | '\u{1D173}'..='\u{1D17A}'
        | '\u{E0000}'..='\u{E0FFF}'
    )
}

/// Macht aus einer Eingabe einen Namen, der zugleich ein sicherer Dateiname ist: ohne
/// Steuerzeichen und unsichtbare Zeichen, ohne `/`, `\` und andere Sonderzeichen von Dateisystemen (sie werden zu `-`),
/// ohne Punkt am Anfang, höchstens [`NAME_CHARS`] lang. `None`, wenn nichts übrig bleibt. Ein
/// zweiter Durchlauf ändert nichts mehr.
pub fn clean_name(input: &str) -> Option<String> {
    let mapped: String = input
        .chars()
        .filter(|c| !is_invisible(*c))
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let words = mapped.split_whitespace().collect::<Vec<_>>().join(" ");
    let start = words.trim_start_matches(['.', ' ']);
    let mut out = String::new();
    for c in start.chars().take(NAME_CHARS) {
        if out.len() + c.len_utf8() > NAME_BYTES {
            break;
        }
        out.push(c);
    }
    let end = out.trim_end_matches(['.', ' ']).len();
    out.truncate(end);
    (!out.is_empty()).then_some(out)
}

/// Die Werte der Art `kind` nach Reglername. Eine Spur des Songs gehört nicht ins Preset.
pub fn named_values(kind: FxKind, values: &[f32]) -> Vec<(String, f32)> {
    values
        .iter()
        .enumerate()
        .filter(|(i, _)| !is_source(kind, *i))
        .filter_map(|(i, v)| Some((kind.param_label(i)?, *v)))
        .collect()
}

/// Die Werte in der Reihenfolge der Engine zu den benannten. Fehlt ein Regler, gilt seine
/// Vorgabe, unbekannte Namen zählen nicht, jeder Wert kommt in den Bereich seines Reglers.
pub fn values_of(kind: FxKind, named: &[(String, f32)]) -> Vec<f32> {
    let mut out = defaults(kind);
    for (index, slot) in out.iter_mut().enumerate() {
        let label = kind.param_label(index);
        let found = named.iter().rev().find(|(n, _)| Some(n) == label.as_ref());
        if let (Some((_, value)), Some(param)) = (found, kind.param(index))
            && value.is_finite()
        {
            *slot = normalize(&param, *value);
        }
    }
    out
}

/// Die Noten der eigenen Tonleiter in Tune, je ein Schalter.
const OWN_SCALE: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "H",
];

/// Ob der Regler zum Song gehört (Tonart, Stimmung, Stimmlage). Presets ab Werk und Ketten lassen
/// ihn stehen.
pub(crate) fn of_the_song(knob: &str) -> bool {
    factory::OF_THE_SONG.contains(&knob) || OWN_SCALE.contains(&knob)
}

/// Wie [`values_of`], die Regler des Songs kommen aber nie aus `named`: sie behalten die Werte in
/// `current`, ohne ihn gilt ihre Vorgabe.
pub(crate) fn resolve(kind: FxKind, named: &[(String, f32)], current: Option<&[f32]>) -> Vec<f32> {
    let mut out = values_of(kind, named);
    for (index, slot) in out.iter_mut().enumerate() {
        if let Some(param) = kind.param(index).filter(|p| of_the_song(p.name)) {
            let kept = current.and_then(|c| c.get(index)).copied();
            *slot = kept.unwrap_or_else(|| param.default_value());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::inserts::EFFECTS;

    fn kinds() -> impl Iterator<Item = (&'static str, FxKind)> {
        EFFECTS
            .iter()
            .filter_map(|e| Some((e.short, FxKind::from_name(e.short)?)))
            .chain([("Synth", FxKind::Synth), ("Sampler", FxKind::Sampler)])
    }

    #[test]
    fn a_name_cannot_leave_its_folder_or_hide() {
        for (input, want) in [
            ("../../etc/passwd", "-..-etc-passwd"),
            ("/abs", "-abs"),
            ("..", ""),
            (" . ", ""),
            (".versteckt", "versteckt"),
            ("a\\b:c", "a-b-c"),
            ("zwei\nZeilen\0", "zwei Zeilen"),
            ("  Stimme   warm. ", "Stimme warm"),
            ("Größe 5%", "Größe 5%"),
            ("", ""),
        ] {
            assert_eq!(clean_name(input).unwrap_or_default(), want, "{input:?}");
        }
    }

    #[test]
    fn invisible_and_direction_characters_do_not_stay_in_a_name() {
        for (input, want) in [
            ("War\u{200B}m", "Warm"),
            ("\u{FEFF}Warm\u{200E}", "Warm"),
            // Vertauscht die Anzeige: sähe sonst aus wie ein anderer Name.
            ("abc\u{202E}fdp", "abcfdp"),
            ("\u{2066}a\u{2069}\u{2060}b", "ab"),
            ("wei\u{AD}ch\u{34F}", "weich"),
            ("a\u{E0041}\u{3164}\u{115F}\u{FFA0}\u{2800}b", "ab"),
            // Ein Punkt dahinter darf die Datei nicht verstecken.
            ("\u{200B}.versteckt", "versteckt"),
            ("a.\u{200B}", "a"),
            ("\u{200B}\u{202E}\u{3164} \u{2060}", ""),
            ("Größe 🎵 é", "Größe 🎵 é"),
        ] {
            assert_eq!(clean_name(input).unwrap_or_default(), want, "{input:?}");
        }
    }

    #[test]
    fn a_clean_name_fits_into_a_file_name_and_stays_as_it_is() {
        for input in [
            "x".repeat(500),
            "🎵".repeat(500),
            "ä. ".repeat(100),
            format!("{} . y", "x".repeat(NAME_CHARS - 2)),
        ] {
            let name = clean_name(&input).unwrap();
            assert!(name.chars().count() <= NAME_CHARS);
            assert!(name.len() <= 200, "{}", name.len());
            assert_eq!(clean_name(&name).as_deref(), Some(name.as_str()));
        }
    }

    /// Die Namen der Regler sind die Schlüssel der Datei.
    #[test]
    fn every_effect_has_unique_knob_names() {
        for (name, kind) in kinds() {
            let labels: std::collections::BTreeSet<_> = (0..kind.param_count())
                .map(|i| kind.param_label(i))
                .collect();
            assert_eq!(labels.len(), kind.param_count(), "{name}");
        }
    }

    #[test]
    fn values_survive_the_way_through_their_names() {
        for (name, kind) in kinds() {
            let values: Vec<f32> = (0..kind.param_count())
                .filter_map(|i| kind.param(i))
                .map(|p| p.value_at(0.8))
                .collect();
            let named = named_values(kind, &values);
            // Eine Spur des Songs steht nicht im Preset.
            let own = (0..values.len()).filter(|i| !is_source(kind, *i));
            assert_eq!(named.len(), own.clone().count(), "{name}");
            let back = values_of(kind, &named);
            assert!(own.clone().all(|i| back[i] == values[i]), "{name}");
        }
    }

    #[test]
    fn missing_foreign_and_broken_values_do_no_harm() {
        let kind = FxKind::Limiter;
        let named = |list: &[(&str, f32)]| -> Vec<(String, f32)> {
            list.iter().map(|(n, v)| ((*n).to_owned(), *v)).collect()
        };
        assert_eq!(values_of(kind, &[]), defaults(kind));
        assert_eq!(
            values_of(kind, &named(&[("Ceiling", -900.0), ("Gibt es nicht", 3.0)])),
            [-60.0, 100.0]
        );
        assert_eq!(
            values_of(kind, &named(&[("Ceiling", f32::NAN)])),
            defaults(kind)
        );
    }

    #[test]
    fn factory_presets_use_real_knobs_within_their_range() {
        for effect in [
            "Comp",
            "EQ",
            "Pre 73",
            "Vintage",
            "Tune",
            "Soft Clip",
            "Synth",
            "Sampler",
        ] {
            let kind = match effect {
                "Synth" => FxKind::Synth,
                "Sampler" => FxKind::Sampler,
                _ => FxKind::from_name(effect).unwrap(),
            };
            let presets = factory(kind);
            assert!(presets.len() >= 3, "{effect}");
            let mut names = std::collections::BTreeSet::new();
            for p in presets {
                assert_eq!(clean_name(p.name).as_deref(), Some(p.name));
                assert!(names.insert(p.name), "{} doppelt", p.name);
                for (label, value) in p.values {
                    let index = (0..kind.param_count())
                        .find(|i| kind.param_label(*i).as_deref() == Some(label))
                        .unwrap_or_else(|| panic!("{effect} {}: {label}", p.name));
                    let param = kind.param(index).unwrap();
                    assert_eq!(normalize(&param, *value), *value, "{} {label}", p.name);
                }
                assert_ne!(
                    p.resolve(kind, &defaults(kind)),
                    defaults(kind),
                    "{}",
                    p.name
                );
            }
        }
        assert!(factory(FxKind::Delay).is_empty());
    }

    /// Tonart und Stimmlage gehören zum Song, ein Werkspreset verstellt sie nicht.
    #[test]
    fn a_factory_preset_keeps_the_key_of_the_song() {
        let kind = FxKind::from_name("Tune").unwrap();
        let name = |i: usize| kind.param(i).unwrap().name;
        let current: Vec<f32> = (0..kind.param_count())
            .map(|i| kind.param(i).unwrap().value_at(0.7))
            .collect();
        for p in factory(kind) {
            let got = p.resolve(kind, &current);
            for i in 0..got.len() {
                let kept = factory::OF_THE_SONG.contains(&name(i));
                assert!(!kept || got[i] == current[i], "{} {}", p.name, name(i));
            }
            assert_ne!(got, current, "{}", p.name);
        }
        for name in ["Tonart", "Grundton", "Tonleiter", "Live"] {
            assert!(factory::OF_THE_SONG.contains(&name), "{name}");
        }
    }

    #[test]
    fn the_memory_store_asks_before_it_overwrites() {
        let store = MemoryPresets::default();
        let p = |v: f32| Preset {
            name: "Laut".into(),
            values: vec![("Ceiling".into(), v)],
        };
        store.save("Limiter", &p(-1.0), false).unwrap();
        assert_eq!(
            store.save("Limiter", &p(-2.0), false),
            Err(SaveError::Exists)
        );
        store.save("Limiter", &p(-3.0), true).unwrap();
        assert_eq!(store.list("Limiter").unwrap().presets, [p(-3.0)]);
        assert!(store.list("Comp").unwrap().presets.is_empty());
        store.delete("Limiter", "Laut").unwrap();
        store.delete("Limiter", "Laut").unwrap();
        assert!(store.list("Limiter").unwrap().presets.is_empty());
    }
}
