//! Insert Plätze der Spurliste: Auswahl der eingebauten Effekte, Einsetzen, Entfernen,
//! Bypass und Verschieben.
//!
//! Reine Logik ohne gpui, nur Oberfläche und Projektdaten. Verarbeiten tut noch nichts
//! (das DSP gehört zu Spur A). Jede Änderung ist ein Projekt Edit mit `apply_project` und
//! `revert_project`, den die Seite anwendet und als Ereignis meldet.

use rustdaw_model::{INSERT_SLOTS, PluginCables, Project, Slot, Track, TrackId};

use crate::history::{Commands, Edit};
use crate::mixer::full::insert_move::SlotOrder;
use crate::popup::effect_logic::InsertOwner;
use crate::song::effect_folders::Folder;
use crate::song::plugin_choice::fits;
use crate::song::track_list::{SlotWindow, VISIBLE_SLOTS};

/// Ein eingebauter Effekt in der Auswahl.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Effect {
    /// Kurzname für den Chip, er wird als Name im Platz gespeichert.
    pub short: &'static str,
    /// Langer Name in der Liste.
    pub long: &'static str,
    /// Ordner in der Auswahl.
    pub folder: Folder,
}

impl From<&Effect> for Slot {
    fn from(effect: &Effect) -> Self {
        Self::built_in(effect.short)
    }
}

/// Die eingebauten Effekte in der Reihenfolge der Auswahl. Dahinter kommen die installierten
/// Plugins, siehe [`crate::song::plugin_choice`].
pub const EFFECTS: [Effect; 49] = [
    Effect {
        short: "EQ",
        long: "Equalizer",
        folder: Folder::Eq,
    },
    Effect {
        short: "Comp",
        long: "Kompressor",
        folder: Folder::Dynamics,
    },
    Effect {
        short: "Sat",
        long: "Sättigung",
        folder: Folder::Distortion,
    },
    Effect {
        short: "DeEss",
        long: "De-Esser",
        folder: Folder::Dynamics,
    },
    Effect {
        short: "Reverb",
        long: "Hall",
        folder: Folder::Space,
    },
    Effect {
        short: "Delay",
        long: "Echo",
        folder: Folder::Space,
    },
    Effect {
        short: "Gate",
        long: "Noise Gate",
        folder: Folder::Dynamics,
    },
    Effect {
        short: "Limiter",
        long: "Limiter",
        folder: Folder::Master,
    },
    Effect {
        short: "Chorus",
        long: "Chorus",
        folder: Folder::Modulation,
    },
    Effect {
        short: "Flanger",
        long: "Flanger",
        folder: Folder::Modulation,
    },
    Effect {
        short: "Phaser",
        long: "Phaser",
        folder: Folder::Modulation,
    },
    Effect {
        short: "Bitcrusher",
        long: "Bit Crusher",
        folder: Folder::Distortion,
    },
    Effect {
        short: "Denoise",
        long: "Rauschunterdrückung",
        folder: Folder::Repair,
    },
    Effect {
        short: "Pre 73",
        long: "Vorverstärker mit EQ",
        folder: Folder::Distortion,
    },
    Effect {
        short: "Kanal E",
        long: "Kanalzug",
        folder: Folder::Dynamics,
    },
    Effect {
        short: "P1 EQ",
        long: "Passiver Röhren EQ",
        folder: Folder::Eq,
    },
    Effect {
        short: "Dyn EQ",
        long: "Dynamischer Equalizer",
        folder: Folder::Eq,
    },
    Effect {
        short: "Vintage",
        long: "Kompressor, vier Bauarten",
        folder: Folder::Dynamics,
    },
    Effect {
        short: "V Comp",
        long: "Kompressor für Stimme",
        folder: Folder::Dynamics,
    },
    Effect {
        short: "Rider",
        long: "Pegel der Stimme halten",
        folder: Folder::Dynamics,
    },
    Effect {
        short: "Multi 4",
        long: "Kompressor, vier Bänder",
        folder: Folder::Dynamics,
    },
    Effect {
        short: "MV Lift",
        long: "Leises anheben",
        folder: Folder::Dynamics,
    },
    Effect {
        short: "Maxi",
        long: "Maximizer",
        folder: Folder::Master,
    },
    Effect {
        short: "Soft Clip",
        long: "Fängt Spitzen weich ab",
        folder: Folder::Master,
    },
    Effect {
        short: "Loudness",
        long: "Lautheit und True Peak messen",
        folder: Folder::Metering,
    },
    Effect {
        short: "Trans",
        long: "Transienten formen",
        folder: Folder::Dynamics,
    },
    Effect {
        short: "NS Eins",
        long: "Rauschen senken",
        folder: Folder::Repair,
    },
    Effect {
        short: "X Brumm",
        long: "Netzbrummen entfernen",
        folder: Folder::Repair,
    },
    Effect {
        short: "X Klick",
        long: "Knackser entfernen",
        folder: Folder::Repair,
    },
    Effect {
        short: "Tune",
        long: "Tonhöhen Korrektur",
        folder: Folder::Pitch,
    },
    Effect {
        short: "Pitch",
        long: "Tonhöhe und Formanten",
        folder: Folder::Pitch,
    },
    Effect {
        short: "Doubler",
        long: "Stimmen verdoppeln",
        folder: Folder::Modulation,
    },
    Effect {
        short: "Vocoder",
        long: "Vocoder",
        folder: Folder::Pitch,
    },
    Effect {
        short: "Band",
        long: "Bandmaschine",
        folder: Folder::Distortion,
    },
    Effect {
        short: "Konsole",
        long: "Mischpult Wärme",
        folder: Folder::Distortion,
    },
    Effect {
        short: "Amp",
        long: "Verstärker und Box",
        folder: Folder::Distortion,
    },
    Effect {
        short: "Exciter",
        long: "Obertöne für Höhen",
        folder: Folder::Distortion,
    },
    Effect {
        short: "R Bass",
        long: "Obertöne für Bass",
        folder: Folder::Distortion,
    },
    Effect {
        short: "S Breite",
        long: "Stereo Breite",
        folder: Folder::Stereo,
    },
    Effect {
        short: "Tremolo",
        long: "Tremolo und Auto Pan",
        folder: Folder::Modulation,
    },
    Effect {
        short: "Filter",
        long: "Auto Filter",
        folder: Folder::Modulation,
    },
    Effect {
        short: "Bandecho",
        long: "Echo mit Bandklang",
        folder: Folder::Space,
    },
    Effect {
        short: "Plate",
        long: "Hallplatte",
        folder: Folder::Space,
    },
    Effect {
        short: "Lin EQ",
        long: "EQ mit wenig Phasendrehung",
        folder: Folder::Eq,
    },
    Effect {
        short: "Raum",
        long: "Berechneter Raumhall",
        folder: Folder::Space,
    },
    Effect {
        short: "Stereo M",
        long: "Stereo aus Mono",
        folder: Folder::Stereo,
    },
    Effect {
        short: "Pedal",
        long: "Verzerrer Pedale",
        folder: Folder::Distortion,
    },
    Effect {
        short: "Frische",
        long: "Obertöne in fünf Bändern",
        folder: Folder::Distortion,
    },
    Effect {
        short: "Atem",
        long: "Atem leiser machen",
        folder: Folder::Repair,
    },
];

/// Richtung beim Verschieben eines Plugins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shift {
    /// Einen Platz nach links (zu A hin).
    Left,
    /// Einen Platz nach rechts (zu J hin).
    Right,
}

/// Eine Aktion im Menü eines belegten Plugins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipAction {
    /// Bypass an oder aus.
    ToggleBypass,
    /// Einen Platz nach links.
    MoveLeft,
    /// Einen Platz nach rechts.
    MoveRight,
    /// Plugin entfernen.
    Remove,
}

/// Ein Eintrag des Chip Menüs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuEntry {
    /// Die Aktion.
    pub action: ChipAction,
    /// Beschriftung.
    pub label: String,
    /// Ob die Aktion im Moment möglich ist.
    pub enabled: bool,
}

/// Platz in der Spur zur Position `cell` (0 bis 4) im Fenster, `None` außerhalb.
pub fn slot_of_cell(window: SlotWindow, cell: usize) -> Option<usize> {
    (cell < VISIBLE_SLOTS).then(|| window.range().start + cell)
}

/// Position im Fenster zum Platz `slot`, `None` wenn der Platz im anderen Fenster liegt.
pub fn cell_of_slot(window: SlotWindow, slot: usize) -> Option<usize> {
    window
        .range()
        .contains(&slot)
        .then(|| slot - window.range().start)
}

/// Setzt einen Platz von `old` auf `new`. Zurücknehmen stellt `old` wieder her.
///
/// Deckt Einsetzen, Entfernen und Bypass ab. Fehlt die Spur, tut der Edit nichts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetSlotEdit {
    /// Die Spur.
    pub track: TrackId,
    /// Name der Spur zum Zeitpunkt der Änderung, nur für das Label.
    pub name: String,
    /// Platz in der Spur, 0 bis 9.
    pub slot: usize,
    /// Inhalt vor der Änderung.
    pub old: Slot,
    /// Inhalt nach der Änderung.
    pub new: Slot,
}

/// Tauscht zwei Plätze einer Spur. Verschieben auf einen freien Platz ist ein Tausch mit
/// `Slot::Empty`, Zurücknehmen tauscht noch einmal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveSlotEdit {
    /// Die Spur.
    pub track: TrackId,
    /// Name der Spur, nur für das Label.
    pub name: String,
    /// Name des verschobenen Plugins, nur für das Label.
    pub plugin: String,
    /// Platz vor dem Verschieben.
    pub from: usize,
    /// Platz danach.
    pub to: usize,
}

/// Eine Änderung eines Insert Platzes, so wie die Seite sie meldet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InsertEdit {
    /// Einsetzen, Entfernen oder Bypass.
    Set(Box<SetSlotEdit>),
    /// Verschieben.
    Move(MoveSlotEdit),
}

impl SetSlotEdit {
    /// Schreibt `value` in den Platz, eine fehlende Spur oder ein Platz außerhalb bleibt unberührt.
    fn set(&self, project: &mut Project, value: &Slot) {
        if let Some(slot) = project
            .track_mut(self.track)
            .and_then(|t| t.inserts.get_mut(self.slot))
        {
            *slot = value.clone();
        }
    }
}

fn cables(slot: &Slot) -> Option<&PluginCables> {
    slot.external().map(|p| p.cables.as_ref())
}

fn plugin_name(slot: &Slot) -> &str {
    match slot {
        Slot::Plugin { name, .. } => name,
        Slot::Empty => "",
    }
}

impl Edit for SetSlotEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        self.set(project, &self.new);
    }

    fn revert_project(&self, project: &mut Project) {
        self.set(project, &self.old);
    }

    fn label(&self) -> String {
        let name = &self.name;
        match (&self.old, &self.new) {
            (Slot::Empty, Slot::Plugin { name: plugin, .. }) => {
                format!("{plugin} in {name} einsetzen")
            }
            (Slot::Plugin { name: plugin, .. }, Slot::Empty) => {
                format!("{plugin} aus {name} entfernen")
            }
            (old, new) if cables(old) != cables(new) => {
                format!("{} in {name} verkabeln", plugin_name(new))
            }
            (Slot::Plugin { name: plugin, .. }, Slot::Plugin { bypass: false, .. }) => {
                format!("{plugin} in {name} nicht mehr umgehen")
            }
            (Slot::Plugin { name: plugin, .. }, Slot::Plugin { .. }) => {
                format!("{plugin} in {name} umgehen")
            }
            (Slot::Empty, Slot::Empty) => format!("Insert in {name}"),
        }
    }
}

impl MoveSlotEdit {
    /// Der Tausch der beiden Plätze, hin und zurück derselbe.
    fn order(&self) -> SlotOrder {
        SlotOrder::new(InsertOwner::Track(self.track), |slots| {
            if self.from < slots.len() && self.to < slots.len() {
                slots.swap(self.from, self.to);
            }
        })
    }
}

impl Edit for MoveSlotEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        self.order().apply(project);
    }

    fn revert_project(&self, project: &mut Project) {
        self.order().apply(project);
    }

    fn slot_order(&self, _redo: bool) -> Option<SlotOrder> {
        Some(self.order())
    }

    fn label(&self) -> String {
        format!("{} in {} verschieben", self.plugin, self.name)
    }
}

/// Der Edit, der `effect` in den freien Platz `slot` setzt. `None`, wenn es die Spur nicht
/// gibt, der Platz außerhalb von 0 bis 9 liegt oder schon belegt ist, und bei einem Instrument
/// auf einer Spur ohne Noten.
pub fn insert_edit(
    project: &Project,
    track: TrackId,
    slot: usize,
    effect: impl Into<Slot>,
) -> Option<SetSlotEdit> {
    let t = project.track(track)?;
    if !matches!(t.inserts.get(slot)?, Slot::Empty) {
        return None;
    }
    let new = effect.into();
    fits(t, &new).then(|| SetSlotEdit {
        track,
        name: t.name.clone(),
        slot,
        old: Slot::Empty,
        new,
    })
}

/// Der Edit, der das Plugin im Platz `slot` entfernt. `None` bei leerem Platz oder fehlender Spur.
pub fn remove_edit(project: &Project, track: TrackId, slot: usize) -> Option<SetSlotEdit> {
    let t = project.track(track)?;
    let old = t.inserts.get(slot)?;
    if matches!(old, Slot::Empty) {
        return None;
    }
    Some(SetSlotEdit {
        track,
        name: t.name.clone(),
        slot,
        old: old.clone(),
        new: Slot::Empty,
    })
}

/// Der Edit, der den Bypass des Plugins im Platz `slot` umlegt. `None` bei leerem Platz.
pub fn bypass_edit(project: &Project, track: TrackId, slot: usize) -> Option<SetSlotEdit> {
    let t = project.track(track)?;
    let old = t.inserts.get(slot)?;
    let mut new = old.clone();
    let Slot::Plugin { bypass, .. } = &mut new else {
        return None;
    };
    *bypass = !*bypass;
    Some(SetSlotEdit {
        track,
        name: t.name.clone(),
        slot,
        old: old.clone(),
        new,
    })
}

/// Der Edit, der das Plugin im Platz `slot` einen Platz verschiebt. `None` bei leerem Platz,
/// an den Grenzen (A nach links, J nach rechts) und bei fehlender Spur.
pub fn move_edit(
    project: &Project,
    track: TrackId,
    slot: usize,
    shift: Shift,
) -> Option<MoveSlotEdit> {
    let t = project.track(track)?;
    let Slot::Plugin { name, .. } = t.inserts.get(slot)? else {
        return None;
    };
    let to = match shift {
        Shift::Left => slot.checked_sub(1)?,
        Shift::Right => slot.checked_add(1).filter(|&n| n < INSERT_SLOTS)?,
    };
    Some(MoveSlotEdit {
        track,
        name: t.name.clone(),
        plugin: name.clone(),
        from: slot,
        to,
    })
}

/// Die Einträge des Menüs für das Plugin im Platz `slot`, leer bei freiem Platz.
pub fn chip_menu(track: &Track, slot: usize) -> Vec<MenuEntry> {
    let Some(Slot::Plugin { bypass, .. }) = track.inserts.get(slot) else {
        return Vec::new();
    };
    let entry = |action, label: &str, enabled| MenuEntry {
        action,
        label: label.to_string(),
        enabled,
    };
    vec![
        entry(
            ChipAction::ToggleBypass,
            if *bypass { "Bypass aus" } else { "Bypass an" },
            true,
        ),
        entry(ChipAction::MoveLeft, "Nach links", slot > 0),
        entry(
            ChipAction::MoveRight,
            "Nach rechts",
            slot + 1 < INSERT_SLOTS,
        ),
        entry(ChipAction::Remove, "Entfernen", true),
    ]
}

/// Der Edit zur Aktion des Chip Menüs, `None` wenn sie nicht möglich ist.
pub fn action_edit(
    project: &Project,
    track: TrackId,
    slot: usize,
    action: ChipAction,
) -> Option<InsertEdit> {
    match action {
        ChipAction::ToggleBypass => {
            bypass_edit(project, track, slot).map(|e| InsertEdit::Set(Box::new(e)))
        }
        ChipAction::Remove => {
            remove_edit(project, track, slot).map(|e| InsertEdit::Set(Box::new(e)))
        }
        ChipAction::MoveLeft => move_edit(project, track, slot, Shift::Left).map(InsertEdit::Move),
        ChipAction::MoveRight => {
            move_edit(project, track, slot, Shift::Right).map(InsertEdit::Move)
        }
    }
}

/// Ob ein Plugin im Platz `slot` umgangen ist, `false` bei leerem Platz.
pub fn is_bypassed(track: &Track, slot: usize) -> bool {
    matches!(
        track.inserts.get(slot),
        Some(Slot::Plugin { bypass: true, .. })
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{Rgb, TrackKind};

    const T: TrackId = TrackId(1);

    fn plugin(name: &str, bypass: bool) -> Slot {
        Slot::Plugin {
            name: name.to_string(),
            bypass,
            external: None,
        }
    }

    fn project_with(kind: TrackKind, slots: &[(usize, Slot)]) -> Project {
        let mut p = Project::new("t");
        let mut t = Track::new(T, "Drums", Rgb(1, 2, 3), kind);
        for (i, s) in slots {
            t.inserts[*i] = s.clone();
        }
        p.tracks.push(t);
        p
    }

    fn slots(p: &Project) -> Vec<Slot> {
        p.track(T).map(|t| t.inserts.to_vec()).unwrap_or_default()
    }

    #[test]
    fn bypass_keeps_the_plugin_and_its_instance() {
        let reference = rustdaw_model::PluginRef {
            id: "org.x".into(),
            path: "/p/x.clap".into(),
            instance: 7,
            instrument: false,
            cables: Default::default(),
        };
        let slot = Slot::Plugin {
            name: "X".into(),
            bypass: false,
            external: Some(reference.clone()),
        };
        let mut p = project_with(TrackKind::Audio, &[(1, slot)]);
        let edit = bypass_edit(&p, T, 1).expect("Edit");
        edit.apply_project(&mut p);
        assert_eq!(slots(&p)[1].external(), Some(&reference));
        assert!(is_bypassed(p.track(T).expect("Spur"), 1));
    }

    #[test]
    fn name_and_description_fit_side_by_side_into_the_menu() {
        for e in &EFFECTS {
            let chars = e.short.chars().count() + e.long.chars().count();
            let width = chars as f32 * 6.5 + 2.0 * crate::design::INSERT_MENU_PAD_X;
            assert!(width <= crate::design::INSERT_MENU_W, "{}", e.short);
        }
    }

    #[test]
    fn every_builtin_has_a_parameter_table() {
        use crate::fx_params::FxKind;
        let without: Vec<&str> = EFFECTS
            .iter()
            .filter(|e| FxKind::from_name(e.short).is_none())
            .map(|e| e.short)
            .collect();
        assert!(without.is_empty(), "{without:?}");
    }

    #[test]
    fn effects_list_keeps_the_first_thirteen_and_has_unique_short_names() {
        let shorts: Vec<&str> = EFFECTS.iter().map(|e| e.short).collect();
        assert_eq!(
            shorts[..13],
            [
                "EQ",
                "Comp",
                "Sat",
                "DeEss",
                "Reverb",
                "Delay",
                "Gate",
                "Limiter",
                "Chorus",
                "Flanger",
                "Phaser",
                "Bitcrusher",
                "Denoise"
            ]
        );
        for (i, e) in EFFECTS.iter().enumerate() {
            assert!(!e.long.is_empty());
            assert!(EFFECTS[..i].iter().all(|o| o.short != e.short));
        }
    }

    #[test]
    fn cell_and_slot_convert_for_both_windows() {
        assert_eq!(slot_of_cell(SlotWindow::AE, 0), Some(0));
        assert_eq!(slot_of_cell(SlotWindow::AE, 4), Some(4));
        assert_eq!(slot_of_cell(SlotWindow::FJ, 0), Some(5));
        assert_eq!(slot_of_cell(SlotWindow::FJ, 4), Some(9));
        assert_eq!(slot_of_cell(SlotWindow::FJ, 5), None);
        assert_eq!(cell_of_slot(SlotWindow::AE, 4), Some(4));
        assert_eq!(cell_of_slot(SlotWindow::AE, 5), None);
        assert_eq!(cell_of_slot(SlotWindow::FJ, 5), Some(0));
        assert_eq!(cell_of_slot(SlotWindow::FJ, 9), Some(4));
        assert_eq!(cell_of_slot(SlotWindow::FJ, 10), None);
        for w in SlotWindow::ALL {
            for cell in 0..VISIBLE_SLOTS {
                let slot = slot_of_cell(w, cell);
                assert_eq!(slot.and_then(|s| cell_of_slot(w, s)), Some(cell));
            }
        }
    }

    #[test]
    fn insert_sets_a_free_slot_without_bypass() {
        let mut p = project_with(TrackKind::Audio, &[]);
        let Some(e) = insert_edit(&p, T, 2, &EFFECTS[1]) else {
            panic!("kein Edit")
        };
        assert_eq!(e.old, Slot::Empty);
        assert_eq!(e.new, plugin("Comp", false));
        e.apply_project(&mut p);
        assert_eq!(slots(&p)[2], plugin("Comp", false));
        assert_eq!(slots(&p)[3], Slot::Empty);
    }

    #[test]
    fn insert_works_in_the_f_to_j_window_and_on_send_tracks() {
        let mut p = project_with(TrackKind::Bus, &[]);
        let slot = slot_of_cell(SlotWindow::FJ, 1);
        let e = slot.and_then(|s| insert_edit(&p, T, s, &EFFECTS[4]));
        let Some(e) = e else { panic!("kein Edit") };
        assert_eq!(e.slot, 6);
        e.apply_project(&mut p);
        assert_eq!(slots(&p)[6], plugin("Reverb", false));
    }

    #[test]
    fn insert_rejects_occupied_slots_bad_index_and_missing_track() {
        let p = project_with(TrackKind::Audio, &[(0, plugin("EQ", false))]);
        assert_eq!(insert_edit(&p, T, 0, &EFFECTS[1]), None);
        assert_eq!(insert_edit(&p, T, 10, &EFFECTS[1]), None);
        assert_eq!(insert_edit(&p, TrackId(99), 1, &EFFECTS[1]), None);
    }

    #[test]
    fn remove_empties_the_slot_and_reverts_with_the_old_state() {
        let mut p = project_with(TrackKind::Audio, &[(1, plugin("Sat", true))]);
        let Some(e) = remove_edit(&p, T, 1) else {
            panic!("kein Edit")
        };
        assert_eq!(e.old, plugin("Sat", true));
        assert_eq!(e.new, Slot::Empty);
        e.apply_project(&mut p);
        assert_eq!(slots(&p)[1], Slot::Empty);
        e.revert_project(&mut p);
        assert_eq!(slots(&p)[1], plugin("Sat", true));
    }

    #[test]
    fn remove_and_bypass_of_a_free_slot_are_none() {
        let p = project_with(TrackKind::Audio, &[]);
        assert_eq!(remove_edit(&p, T, 0), None);
        assert_eq!(bypass_edit(&p, T, 0), None);
        assert_eq!(remove_edit(&p, T, 10), None);
        assert_eq!(bypass_edit(&p, TrackId(99), 0), None);
    }

    #[test]
    fn bypass_toggles_and_keeps_the_name() {
        let mut p = project_with(TrackKind::Audio, &[(3, plugin("EQ", false))]);
        let Some(on) = bypass_edit(&p, T, 3) else {
            panic!("kein Edit")
        };
        assert_eq!(on.new, plugin("EQ", true));
        on.apply_project(&mut p);
        assert!(p.track(T).is_some_and(|t| is_bypassed(t, 3)));
        let Some(off) = bypass_edit(&p, T, 3) else {
            panic!("kein Edit")
        };
        assert_eq!(off.new, plugin("EQ", false));
        off.apply_project(&mut p);
        assert!(p.track(T).is_some_and(|t| !is_bypassed(t, 3)));
        assert_eq!(slots(&p)[3], plugin("EQ", false));
    }

    #[test]
    fn set_edit_apply_and_revert_round_trip_and_ignore_a_missing_track() {
        let original = project_with(TrackKind::Audio, &[(0, plugin("EQ", false))]);
        let mut p = original.clone();
        let Some(e) = bypass_edit(&p, T, 0) else {
            panic!("kein Edit")
        };
        e.apply_project(&mut p);
        e.apply_project(&mut p);
        assert_eq!(slots(&p)[0], plugin("EQ", true));
        e.revert_project(&mut p);
        assert_eq!(slots(&p), slots(&original));
        let mut other = Project::new("leer");
        e.apply_project(&mut other);
        e.revert_project(&mut other);
        assert!(other.tracks.is_empty());
    }

    #[test]
    fn move_swaps_with_a_free_or_occupied_neighbour() {
        let mut p = project_with(
            TrackKind::Audio,
            &[(1, plugin("EQ", false)), (2, plugin("Comp", true))],
        );
        let Some(e) = move_edit(&p, T, 1, Shift::Right) else {
            panic!("kein Edit")
        };
        assert_eq!((e.from, e.to, e.plugin.as_str()), (1, 2, "EQ"));
        e.apply_project(&mut p);
        assert_eq!(slots(&p)[1], plugin("Comp", true));
        assert_eq!(slots(&p)[2], plugin("EQ", false));
        e.revert_project(&mut p);
        assert_eq!(slots(&p)[1], plugin("EQ", false));
        assert_eq!(slots(&p)[2], plugin("Comp", true));

        let Some(left) = move_edit(&p, T, 1, Shift::Left) else {
            panic!("kein Edit")
        };
        left.apply_project(&mut p);
        assert_eq!(slots(&p)[0], plugin("EQ", false));
        assert_eq!(slots(&p)[1], Slot::Empty);
    }

    #[test]
    fn move_stops_at_the_borders_and_on_free_slots() {
        let p = project_with(
            TrackKind::Audio,
            &[(0, plugin("EQ", false)), (9, plugin("Limiter", false))],
        );
        assert_eq!(move_edit(&p, T, 0, Shift::Left), None);
        assert_eq!(move_edit(&p, T, 9, Shift::Right), None);
        assert!(move_edit(&p, T, 0, Shift::Right).is_some());
        assert!(move_edit(&p, T, 9, Shift::Left).is_some());
        assert_eq!(move_edit(&p, T, 4, Shift::Left), None);
        assert_eq!(move_edit(&p, T, INSERT_SLOTS, Shift::Left), None);
    }

    #[test]
    fn move_across_the_window_border_works() {
        let mut p = project_with(TrackKind::Audio, &[(4, plugin("Sat", false))]);
        let Some(e) = move_edit(&p, T, 4, Shift::Right) else {
            panic!("kein Edit")
        };
        e.apply_project(&mut p);
        assert_eq!(slots(&p)[5], plugin("Sat", false));
        assert_eq!(slots(&p)[4], Slot::Empty);
    }

    #[test]
    fn chip_menu_lists_four_actions_and_disables_moves_at_the_borders() {
        let p = project_with(
            TrackKind::Audio,
            &[(0, plugin("EQ", false)), (2, plugin("Comp", true))],
        );
        let Some(t) = p.track(T) else {
            panic!("Spur fehlt")
        };
        assert!(chip_menu(t, 1).is_empty());
        let first = chip_menu(t, 0);
        let actions: Vec<ChipAction> = first.iter().map(|m| m.action).collect();
        assert_eq!(
            actions,
            [
                ChipAction::ToggleBypass,
                ChipAction::MoveLeft,
                ChipAction::MoveRight,
                ChipAction::Remove
            ]
        );
        assert!(!first[1].enabled);
        assert!(first[2].enabled && first[3].enabled && first[0].enabled);
        // Der Bypass Eintrag sagt, was als Nächstes passiert.
        assert_ne!(first[0].label, chip_menu(t, 2)[0].label);
    }

    #[test]
    fn action_edit_maps_each_action_and_refuses_impossible_ones() {
        let p = project_with(TrackKind::Audio, &[(0, plugin("EQ", false))]);
        assert!(matches!(
            action_edit(&p, T, 0, ChipAction::ToggleBypass),
            Some(InsertEdit::Set(_))
        ));
        assert!(matches!(
            action_edit(&p, T, 0, ChipAction::Remove),
            Some(InsertEdit::Set(_))
        ));
        assert!(matches!(
            action_edit(&p, T, 0, ChipAction::MoveRight),
            Some(InsertEdit::Move(_))
        ));
        assert_eq!(action_edit(&p, T, 0, ChipAction::MoveLeft), None);
        assert_eq!(action_edit(&p, T, 1, ChipAction::Remove), None);
    }

    #[test]
    fn labels_name_plugin_and_track() {
        let p = project_with(TrackKind::Audio, &[(0, plugin("EQ", false))]);
        let Some(ins) = insert_edit(&p, T, 1, &EFFECTS[1]) else {
            panic!("kein Edit")
        };
        assert_eq!(ins.label(), "Comp in Drums einsetzen");
        let Some(rm) = remove_edit(&p, T, 0) else {
            panic!("kein Edit")
        };
        assert_eq!(rm.label(), "EQ aus Drums entfernen");
        let Some(by) = bypass_edit(&p, T, 0) else {
            panic!("kein Edit")
        };
        assert_eq!(by.label(), "EQ in Drums umgehen");
        let off = SetSlotEdit {
            old: by.new.clone(),
            new: by.old.clone(),
            ..by.clone()
        };
        assert_eq!(off.label(), "EQ in Drums nicht mehr umgehen");
        let Some(mv) = move_edit(&p, T, 0, Shift::Right) else {
            panic!("kein Edit")
        };
        assert_eq!(mv.label(), "EQ in Drums verschieben");
    }
}
