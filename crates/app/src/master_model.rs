//! Die Master Plätze des Modells für die Engine (ADR 0019, Nachtrag "Master Inserts").
//!
//! Wie [`crate::insert_model`] für die Spuren: das Modell trägt je Platz nur Name und Bypass,
//! [`master_slots`] liest daraus Art und Bypass je Master Platz (über dieselbe Abbildung), wie [`crate::master_sync::MasterMirror`] sie braucht. Ein Name ohne
//! eingebauten Effekt bleibt in der Engine ein leerer Platz.

use rustdaw_engine::INSERT_SLOTS;
use rustdaw_model::Project;

use crate::insert_model::slot_state;
use crate::master_sync::MasterSlots;

/// Art und Bypass jedes Master Platzes des Projekts.
pub fn master_slots(project: &Project) -> MasterSlots {
    let mut slots = [None; INSERT_SLOTS];
    for (state, slot) in slots.iter_mut().zip(&project.master_inserts) {
        *state = slot_state(slot);
    }
    slots
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_engine::InsertKind;
    use rustdaw_model::Slot;

    #[test]
    fn named_builtins_become_engine_kinds_and_unknown_names_stay_empty() {
        let mut p = Project::new("t");
        p.master_inserts[0] = Slot::Plugin {
            name: "EQ".into(),
            bypass: false,
            external: None,
            sidechain: None,
        };
        p.master_inserts[3] = Slot::Plugin {
            name: "Comp".into(),
            bypass: true,
            external: None,
            sidechain: None,
        };
        p.master_inserts[9] = Slot::Plugin {
            name: "Fremdes Plugin".into(),
            bypass: false,
            external: None,
            sidechain: None,
        };
        let s = master_slots(&p);
        assert_eq!(s[0], Some((InsertKind::Eq, false)));
        assert_eq!(s[3], Some((InsertKind::Compressor, true)));
        assert_eq!(s[9], None);
        assert_eq!(s.iter().filter(|x| x.is_some()).count(), 2);
    }

    #[test]
    fn every_builtin_effect_has_an_engine_kind() {
        for effect in rustdaw_ui::song::inserts::EFFECTS {
            let mut p = Project::new("t");
            p.master_inserts[0] = Slot::Plugin {
                name: effect.short.into(),
                bypass: false,
                external: None,
                sidechain: None,
            };
            assert!(master_slots(&p)[0].is_some(), "{}", effect.short);
        }
    }
}
