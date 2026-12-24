//! Die installierten Plugins in der Auswahl der Insert Plätze.
//!
//! Alle Menüs, der Browser und das Ziehen kennen einen Effekt nur als Index: unter
//! [`EFFECTS`]`.len()` ein eingebauter, darüber ein Plugin aus der Liste hier. Die Liste gehört dem
//! Thread der Oberfläche und wächst nur: ein neuer Scan verschiebt keinen Index, den ein offenes
//! Menü oder ein laufendes Ziehen schon hält.

use std::cell::RefCell;
use std::hash::{BuildHasher, Hasher};
use std::rc::Rc;

use rustdaw_model::{PluginRef, Slot, Track, TrackKind};

use crate::fx_params::FxKind;
use crate::plugin_settings::{EntryKind, PluginEntry};
use crate::song::effect_folders::Folder;
use crate::song::inserts::EFFECTS;

/// Ein installiertes Plugin in der Auswahl.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginChoice {
    /// Name für Chip und Platz.
    pub name: String,
    /// Wie das Plugin sich nennt und woher es kommt.
    pub entry: PluginEntry,
}

impl PluginChoice {
    /// Ob es Klang aus Noten erzeugt.
    pub fn instrument(&self) -> bool {
        self.entry.kind == EntryKind::Instrument
    }
}

/// Was in einen Insert Platz kommt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Ein eingebauter Effekt, Index in [`EFFECTS`].
    BuiltIn(usize),
    /// Ein Plugin.
    Plugin(Rc<PluginChoice>),
}

impl Choice {
    /// Kurzer Name für Menü und Chip.
    pub fn short(&self) -> String {
        match self {
            Self::BuiltIn(i) => EFFECTS[*i].short.to_owned(),
            Self::Plugin(p) => p.name.clone(),
        }
    }

    /// Nebentext: der lange Name, bei Plugins Hersteller oder Art und das Format. Viele Plugins
    /// gibt es in mehreren.
    pub fn detail(&self) -> String {
        match self {
            Self::BuiltIn(i) => EFFECTS[*i].long.to_owned(),
            Self::Plugin(p) => {
                let entry = &p.entry;
                let who = match entry.vendor.as_str() {
                    "" => entry.kind.label(),
                    vendor => vendor,
                };
                format!("{who}, {}", entry.format.label())
            }
        }
    }

    /// Ordner eines eingebauten Effekts, `None` bei einem Plugin.
    pub fn folder(&self) -> Option<Folder> {
        match self {
            Self::BuiltIn(i) => Some(EFFECTS[*i].folder),
            Self::Plugin(_) => None,
        }
    }

    /// Hersteller eines Plugins, leer, wenn es keinen nennt.
    pub fn vendor(&self) -> Option<&str> {
        match self {
            Self::BuiltIn(_) => None,
            Self::Plugin(p) => Some(&p.entry.vendor),
        }
    }

    /// Name in Listen, die nur eine Spalte haben.
    pub fn label(&self) -> String {
        match self {
            Self::BuiltIn(i) => EFFECTS[*i].long.to_owned(),
            Self::Plugin(p) => p.name.clone(),
        }
    }

    /// Der belegte Platz. Ein Plugin bekommt jedes Mal eine neue Instanz.
    pub fn slot(&self) -> Slot {
        match self {
            Self::BuiltIn(i) => Slot::built_in(EFFECTS[*i].short),
            Self::Plugin(p) => Slot::Plugin {
                name: p.name.clone(),
                bypass: false,
                external: Some(PluginRef {
                    id: p.entry.id.clone(),
                    path: p.entry.path.clone(),
                    instance: new_instance(),
                    instrument: p.instrument(),
                }),
            },
        }
    }
}

struct Known {
    choice: Rc<PluginChoice>,
    installed: bool,
}

/// Eine Kopie: die alte Instanz und die neue, die ihren Zustand bekommt.
pub type Copied = (u64, PluginRef);

thread_local! {
    static KNOWN: RefCell<Vec<Known>> = const { RefCell::new(Vec::new()) };
    static COPIES: RefCell<Vec<Copied>> = const { RefCell::new(Vec::new()) };
}

/// Übernimmt das Ergebnis eines Scans.
pub fn set_plugins(entries: &[PluginEntry]) {
    KNOWN.with_borrow_mut(|known| {
        for k in known.iter_mut() {
            k.installed = entries.contains(&k.choice.entry);
        }
        for entry in entries.iter().filter(|e| usable(e.kind)) {
            if known.iter().all(|k| k.choice.entry != *entry) {
                known.push(Known {
                    choice: Rc::new(PluginChoice {
                        name: slot_name(entry),
                        entry: entry.clone(),
                    }),
                    installed: true,
                });
            }
        }
    });
}

/// Ob ein Plugin dieser Art in einem Insert Platz etwas tut. Reine Noten Plugins nicht.
fn usable(kind: EntryKind) -> bool {
    !matches!(kind, EntryKind::NoteEffect | EntryKind::NoteDetector)
}

/// Der Name im Platz. Die eingebauten Effekte erkennt die Oberfläche am Namen, ein Plugin darf
/// also nicht genauso heißen.
fn slot_name(entry: &PluginEntry) -> String {
    let name = &entry.name;
    match FxKind::from_name(name) {
        Some(_) => format!("{name} ({})", entry.format.label()),
        None => name.clone(),
    }
}

/// Die Auswahl zum Index, `None` außerhalb. Kennt auch Plugins, die der letzte Scan nicht mehr
/// fand.
pub fn choice(index: usize) -> Option<Choice> {
    let Some(plugin) = index.checked_sub(EFFECTS.len()) else {
        return Some(Choice::BuiltIn(index));
    };
    KNOWN.with_borrow(|known| {
        let known = known.get(plugin)?;
        Some(Choice::Plugin(known.choice.clone()))
    })
}

/// Die Indizes der angebotenen Auswahl: erst die eingebauten Effekte, dann die installierten
/// Plugins nach Namen. Instrumente nur, wo Noten sind.
pub fn choices(instruments: bool) -> Vec<usize> {
    let mut plugins: Vec<(String, usize)> = KNOWN.with_borrow(|known| {
        known
            .iter()
            .enumerate()
            .filter(|(_, k)| k.installed && (instruments || !k.choice.instrument()))
            .map(|(i, k)| (k.choice.name.to_lowercase(), EFFECTS.len() + i))
            .collect()
    });
    plugins.sort();
    (0..EFFECTS.len())
        .chain(plugins.into_iter().map(|(_, i)| i))
        .collect()
}

/// Ob der Platz auf der Spur etwas taugt: ein Instrument braucht Noten.
pub fn fits(track: &Track, slot: &Slot) -> bool {
    track.kind == TrackKind::Midi || !slot.external().is_some_and(|p| p.instrument)
}

/// Eine Kopie des Platzes. Ein Plugin bekommt eine eigene Instanz, deren Zustand die Shell mit
/// [`take_copies`] nachreicht.
pub fn copy_slot(slot: &Slot) -> Slot {
    let mut copy = slot.clone();
    if let Slot::Plugin {
        external: Some(plugin),
        ..
    } = &mut copy
    {
        let from = std::mem::replace(&mut plugin.instance, new_instance());
        COPIES.with_borrow_mut(|c| c.push((from, plugin.clone())));
    }
    copy
}

/// Die Kopien seit dem letzten Aufruf.
pub fn take_copies() -> Vec<Copied> {
    COPIES.take()
}

/// Eine zufällige Kennung. Zähler taugen nicht: Rückgängig bringt alte Instanzen zurück.
fn new_instance() -> u64 {
    let state = std::collections::hash_map::RandomState::new();
    state.build_hasher().finish()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::plugin_settings::EntryFormat;

    pub(crate) fn entry(name: &str, kind: EntryKind) -> PluginEntry {
        PluginEntry {
            id: format!("org.test.{name}"),
            name: name.to_owned(),
            vendor: "Test".to_owned(),
            kind,
            format: EntryFormat::Clap,
            path: "/p/test.clap".into(),
        }
    }

    fn names(instruments: bool) -> Vec<String> {
        let all = choices(instruments).into_iter().skip(EFFECTS.len());
        all.map(|i| choice(i).expect("Auswahl").short()).collect()
    }

    #[test]
    fn plugins_follow_the_builtins_sorted_and_only_where_they_fit() {
        set_plugins(&[
            entry("Zeta", EntryKind::AudioEffect),
            entry("alpha", EntryKind::Instrument),
            entry("Arp", EntryKind::NoteEffect),
        ]);
        assert_eq!(names(true), ["alpha", "Zeta"]);
        assert_eq!(names(false), ["Zeta"]);
        assert_eq!(choice(0), Some(Choice::BuiltIn(0)));
        assert_eq!(choice(EFFECTS.len() + 2), None);
    }

    #[test]
    fn a_new_scan_keeps_every_index() {
        let (a, b) = (
            entry("A", EntryKind::AudioEffect),
            entry("B", EntryKind::AudioEffect),
        );
        set_plugins(&[a.clone(), b.clone()]);
        let held = EFFECTS.len();
        set_plugins(&[b]);
        assert_eq!(names(true), ["B"]);
        assert_eq!(choice(held).expect("alter Index").short(), "A");
        set_plugins(&[a]);
        assert_eq!(names(true), ["A"]);
    }

    #[test]
    fn a_plugin_named_like_a_builtin_is_not_mistaken_for_it() {
        set_plugins(&[entry("EQ", EntryKind::AudioEffect)]);
        assert_eq!(names(true), ["EQ (CLAP)"]);
        assert!(FxKind::from_name("EQ (CLAP)").is_none());
    }

    #[test]
    fn the_same_plugin_in_two_formats_is_told_apart() {
        let clap = entry("Hall", EntryKind::AudioEffect);
        let lv2 = PluginEntry {
            format: EntryFormat::Lv2,
            vendor: String::new(),
            ..clap.clone()
        };
        set_plugins(&[clap, lv2]);
        let detail = |i| choice(EFFECTS.len() + i).expect("Plugin").detail();
        assert_eq!(detail(0), "Test, CLAP");
        assert!(detail(1).ends_with(", LV2"));
    }

    #[test]
    fn every_slot_and_every_copy_is_an_instance_of_its_own() {
        set_plugins(&[entry("A", EntryKind::AudioEffect)]);
        let plugin = choice(EFFECTS.len()).expect("Plugin");
        let (one, two) = (plugin.slot(), plugin.slot());
        let instance = |s: &Slot| s.external().expect("Plugin").instance;
        assert_ne!(instance(&one), instance(&two));
        let copy = copy_slot(&one);
        assert_ne!(instance(&copy), instance(&one));
        let copies = take_copies();
        assert_eq!(copies.len(), 1);
        assert_eq!(
            (copies[0].0, copies[0].1.instance),
            (instance(&one), instance(&copy))
        );
        assert_eq!(copy_slot(&Slot::built_in("EQ")), Slot::built_in("EQ"));
        assert!(take_copies().is_empty());
    }
}
