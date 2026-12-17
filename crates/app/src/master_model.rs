//! Die Master Plätze des Modells für die Engine (ADR 0019, Nachtrag "Master Inserts").
//!
//! Das Modell trägt je Platz nur Name und Bypass (`Slot::Plugin`). Die Oberfläche kennt zu jedem
//! eingebauten Effekt eine Art (`FxKind::from_name`), die Engine ihre `InsertKind`.
//! [`master_slots`] liest daraus Art und Bypass je Master Platz, wie
//! [`crate::master_sync::MasterMirror`] sie braucht. Ein Name ohne eingebauten Effekt bleibt in
//! der Engine ein leerer Platz.

use rustdaw_engine::INSERT_SLOTS;
use rustdaw_model::Project;

use crate::master_sync::MasterSlots;

/// Art und Bypass jedes Master Platzes des Projekts.
pub fn master_slots(_project: &Project) -> MasterSlots {
    [None; INSERT_SLOTS]
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_engine::InsertKind;
    use rustdaw_model::Slot;

    #[test]
    #[ignore = "implemented in next commit"]
    fn named_builtins_become_engine_kinds_and_unknown_names_stay_empty() {
        let mut p = Project::new("t");
        p.master_inserts[0] = Slot::Plugin {
            name: "EQ".into(),
            bypass: false,
        };
        p.master_inserts[3] = Slot::Plugin {
            name: "Comp".into(),
            bypass: true,
        };
        p.master_inserts[9] = Slot::Plugin {
            name: "Fremdes Plugin".into(),
            bypass: false,
        };
        let s = master_slots(&p);
        assert_eq!(s[0], Some((InsertKind::Eq, false)));
        assert_eq!(s[3], Some((InsertKind::Compressor, true)));
        assert_eq!(s[9], None);
        assert_eq!(s.iter().filter(|x| x.is_some()).count(), 2);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn every_builtin_effect_has_an_engine_kind() {
        for effect in rustdaw_ui::song::inserts::EFFECTS {
            let mut p = Project::new("t");
            p.master_inserts[0] = Slot::Plugin {
                name: effect.short.into(),
                bypass: false,
            };
            assert!(master_slots(&p)[0].is_some(), "{}", effect.short);
        }
    }
}
