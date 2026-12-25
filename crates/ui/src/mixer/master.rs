//! Insert Plätze des Masters ohne gpui: Edits, Menü und Zeilen.
//!
//! Der Master hat wie jede Spur zehn Plätze (`Project::master_inserts`). Einsetzen, Entfernen
//! und Bypass sind Projekt Edits mit Undo, genau wie [`crate::song::inserts::SetSlotEdit`] für
//! Spuren. Die Ansichten zeigen die Plätze über dieselben Zeilen und Menüs wie bei Spuren.

use rustdaw_model::{Project, Slot};

use crate::history::{Commands, Edit};

/// Name des Masters in Labels und Menüs.
pub const MASTER_NAME: &str = "Master";

/// Setzt einen Master Platz von `old` auf `new`. Zurücknehmen stellt `old` wieder her.
///
/// Deckt Einsetzen, Entfernen und Bypass ab. Ein Platz außerhalb bleibt unberührt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetMasterSlotEdit {
    /// Platz im Master, 0 bis 9.
    pub slot: usize,
    /// Inhalt vor der Änderung.
    pub old: Slot,
    /// Inhalt nach der Änderung.
    pub new: Slot,
}

impl SetMasterSlotEdit {
    /// Schreibt `value` in den Platz, ein Platz außerhalb bleibt unberührt.
    fn set(&self, project: &mut Project, value: &Slot) {
        if let Some(slot) = project.master_inserts.get_mut(self.slot) {
            *slot = value.clone();
        }
    }
}

impl Edit for SetMasterSlotEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        self.set(project, &self.new);
    }

    fn revert_project(&self, project: &mut Project) {
        self.set(project, &self.old);
    }

    fn label(&self) -> String {
        let name = MASTER_NAME;
        match (&self.old, &self.new) {
            (Slot::Empty, Slot::Plugin { name: plugin, .. }) => {
                format!("{plugin} in {name} einsetzen")
            }
            (Slot::Plugin { name: plugin, .. }, Slot::Empty) => {
                format!("{plugin} aus {name} entfernen")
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

/// Der Edit, der `effect` in den freien Master Platz `slot` setzt. `None`, wenn der Platz
/// außerhalb von 0 bis 9 liegt oder schon belegt ist, und bei einem Instrument.
pub fn master_insert_edit(
    project: &Project,
    slot: usize,
    effect: impl Into<Slot>,
) -> Option<SetMasterSlotEdit> {
    if !matches!(project.master_inserts.get(slot)?, Slot::Empty) {
        return None;
    }
    let new = effect.into();
    if new.external().is_some_and(|p| p.instrument) {
        return None;
    }
    Some(SetMasterSlotEdit {
        slot,
        old: Slot::Empty,
        new,
    })
}

/// Der Edit, der das Plugin im Master Platz `slot` entfernt. `None` bei leerem Platz.
pub fn master_remove_edit(project: &Project, slot: usize) -> Option<SetMasterSlotEdit> {
    let old = project.master_inserts.get(slot)?;
    if matches!(old, Slot::Empty) {
        return None;
    }
    Some(SetMasterSlotEdit {
        slot,
        old: old.clone(),
        new: Slot::Empty,
    })
}

/// Der Edit, der den Bypass im Master Platz `slot` umlegt. `None` bei leerem Platz.
pub fn master_bypass_edit(project: &Project, slot: usize) -> Option<SetMasterSlotEdit> {
    let old = project.master_inserts.get(slot)?;
    let mut new = old.clone();
    let Slot::Plugin { bypass, .. } = &mut new else {
        return None;
    };
    *bypass = !*bypass;
    Some(SetMasterSlotEdit {
        slot,
        old: old.clone(),
        new,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::History;
    use crate::mixer::full::filter::Rows;
    use crate::mixer::full::rows::{InsertRow, insert_rows_of};
    use crate::mixer::{SlotMenu, slot_menu_of};
    use crate::song::inserts::EFFECTS;

    fn plugin(name: &str, bypass: bool) -> Slot {
        Slot::Plugin {
            name: name.to_string(),
            bypass,
            external: None,
            sidechain: None,
        }
    }

    #[test]
    fn insert_remove_and_bypass_edit_the_master_slots() {
        let mut p = Project::new("t");
        let limiter = EFFECTS
            .iter()
            .find(|e| e.short == "Limiter")
            .expect("limiter");
        let insert = master_insert_edit(&p, 9, limiter).expect("free slot");
        insert.apply_project(&mut p);
        assert_eq!(p.master_inserts[9], plugin("Limiter", false));
        assert_eq!(insert.label(), "Limiter in Master einsetzen");
        assert!(master_insert_edit(&p, 9, limiter).is_none(), "belegt");
        assert!(master_insert_edit(&p, 10, limiter).is_none(), "außerhalb");

        let bypass = master_bypass_edit(&p, 9).expect("filled");
        bypass.apply_project(&mut p);
        assert_eq!(p.master_inserts[9], plugin("Limiter", true));
        assert_eq!(bypass.label(), "Limiter in Master umgehen");
        assert!(master_bypass_edit(&p, 0).is_none(), "leer");

        let remove = master_remove_edit(&p, 9).expect("filled");
        remove.apply_project(&mut p);
        assert_eq!(p.master_inserts[9], Slot::Empty);
        assert_eq!(remove.label(), "Limiter aus Master entfernen");
        assert!(master_remove_edit(&p, 9).is_none(), "schon leer");
        // Die Spuren bleiben unberührt.
        assert!(p.tracks.is_empty());
    }

    #[test]
    fn master_slot_edits_undo_and_redo_through_the_history() {
        let mut p = Project::new("t");
        let mut history = History::new();
        let eq = EFFECTS.first().expect("eq");
        let edit = master_insert_edit(&p, 0, eq).expect("free");
        edit.apply_project(&mut p);
        history.push(edit);
        assert_eq!(p.master_inserts[0], plugin("EQ", false));
        history.undo_in(&mut p);
        assert_eq!(p.master_inserts[0], Slot::Empty);
        history.redo_in(&mut p);
        assert_eq!(p.master_inserts[0], plugin("EQ", false));
    }

    #[test]
    fn master_rows_and_menu_use_the_same_helpers_as_tracks() {
        let mut p = Project::new("t");
        p.master_inserts[1] = plugin("Comp", true);
        let rows = insert_rows_of(&p.master_inserts, Rows::Compact(5));
        assert_eq!(
            rows,
            [
                InsertRow::Plugin {
                    slot: 1,
                    name: "Comp".into(),
                    bypass: true
                },
                InsertRow::Add { slot: 0 },
            ]
        );
        assert_eq!(insert_rows_of(&p.master_inserts, Rows::All).len(), 10);
        let menu = |slot| slot_menu_of(&p.master_inserts, slot);
        assert_eq!(menu(1), Some(SlotMenu::Taken));
        assert_eq!(menu(0), Some(SlotMenu::Free { instruments: false }));
        assert_eq!(menu(10), None);
    }
}
