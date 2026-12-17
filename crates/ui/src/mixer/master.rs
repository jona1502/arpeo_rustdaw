//! Insert Plätze des Masters ohne gpui: Edits, Menü und Zeilen.
//!
//! Der Master hat wie jede Spur zehn Plätze (`Project::master_inserts`). Einsetzen, Entfernen
//! und Bypass sind Projekt Edits mit Undo, genau wie [`crate::song::inserts::SetSlotEdit`] für
//! Spuren. Die Ansichten zeigen die Plätze über dieselben Zeilen und Menüs wie bei Spuren.

use rustdaw_model::{Project, Slot};

use crate::history::{Commands, Edit};
use crate::song::inserts::Effect;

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
    fn set(&self, _project: &mut Project, _value: &Slot) {}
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
        String::new()
    }
}

/// Der Edit, der `effect` in den freien Master Platz `slot` setzt. `None`, wenn der Platz
/// außerhalb von 0 bis 9 liegt oder schon belegt ist.
pub fn master_insert_edit(
    _project: &Project,
    _slot: usize,
    _effect: &Effect,
) -> Option<SetMasterSlotEdit> {
    None
}

/// Der Edit, der das Plugin im Master Platz `slot` entfernt. `None` bei leerem Platz.
pub fn master_remove_edit(_project: &Project, _slot: usize) -> Option<SetMasterSlotEdit> {
    None
}

/// Der Edit, der den Bypass im Master Platz `slot` umlegt. `None` bei leerem Platz.
pub fn master_bypass_edit(_project: &Project, _slot: usize) -> Option<SetMasterSlotEdit> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::History;
    use crate::mixer::full::filter::Rows;
    use crate::mixer::full::rows::{InsertRow, insert_rows_of};
    use crate::mixer::{InsertChoice, slot_menu_of};
    use crate::song::inserts::EFFECTS;

    fn plugin(name: &str, bypass: bool) -> Slot {
        Slot::Plugin {
            name: name.to_string(),
            bypass,
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
        assert_eq!(slot_menu_of(&p.master_inserts, 1), [InsertChoice::Remove]);
        assert_eq!(slot_menu_of(&p.master_inserts, 0).len(), EFFECTS.len());
        assert!(slot_menu_of(&p.master_inserts, 10).is_empty());
    }
}
