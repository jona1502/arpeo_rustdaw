//! Insert Plätze des Masters für die Engine (ADR 0019, Nachtrag "Master Inserts").
//!
//! Das Modell trägt die Plätze in `Project::master_inserts`, die Engine hat dafür eine Kette
//! (`InsertTarget::Master`). [`MasterMirror`] lebt neben dem einzigen `CommandSender` in der
//! Brücke und hält Soll (Art und Bypass je Platz aus dem Modell, über den Thread des Songs) und
//! Ist (was die Engine nach den gesendeten Befehlen hat) zusammen. [`MasterMirror::reconcile`]
//! schickt den Unterschied als `SetInsertKind` und `SetInsertBypass`. Ein voller Befehlsring
//! verliert nichts: der Ist Stand ändert sich nur bei Erfolg, der nächste Abgleich holt den Rest
//! nach. Eine neue Engine ([`MasterMirror::engine_reset`]) beginnt mit leerer Kette.
//!
//! Reglerwerte der Effekte kennt das Modell nicht. Für die Spuren kommen sie über das
//! Effektfenster direkt in die Brücke (Branch `feat/insertwire`), der Master folgt demselben
//! Muster, sobald das Effektfenster einen Master Platz öffnen kann. Bis dahin spielt jeder
//! Master Effekt mit den Startwerten seiner Art.

use rustdaw_engine::{CommandSender, INSERT_SLOTS, InsertKind};

/// Soll eines Platzes: Art und Bypass, `None` für einen leeren Platz oder einen Namen ohne
/// eingebauten Effekt.
pub type MasterSlot = Option<(InsertKind, bool)>;

/// Soll aller Master Plätze (A bis J).
pub type MasterSlots = [MasterSlot; INSERT_SLOTS];

/// Ein Befehl an die Master Kette, wie [`MasterMirror::reconcile`] ihn schickt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MasterChange {
    /// `SetInsertKind` mit `InsertTarget::Master`.
    Kind {
        /// Platz, 0 bis 9.
        slot: usize,
        /// Neue Art, `None` leert den Platz.
        kind: Option<InsertKind>,
    },
    /// `SetInsertBypass` mit `InsertTarget::Master`.
    Bypass {
        /// Platz, 0 bis 9.
        slot: usize,
        /// Neuer Bypass.
        bypass: bool,
    },
}

/// Abgleich der Master Inserts zwischen Modell und Engine, siehe Moduldoku.
#[derive(Debug, Default)]
pub struct MasterMirror {}

impl MasterMirror {
    /// Leerer Abgleich: alle Plätze leer, in Modell und Engine.
    pub fn new() -> Self {
        Self::default()
    }

    /// Übernimmt Art und Bypass aller Master Plätze aus dem Modell.
    pub fn set_model(&mut self, _slots: MasterSlots) {}

    /// Die Befehle, die der nächste Abgleich schicken würde, in seiner Reihenfolge.
    pub fn pending(&self) -> Vec<MasterChange> {
        Vec::new()
    }

    /// Schickt den Unterschied zwischen Soll und Ist an die Engine.
    pub fn reconcile(&mut self, _tx: &mut CommandSender) {}

    /// Eine neue Engine hängt ein, ihre Kette ist leer. Der nächste Abgleich baut sie neu auf.
    pub fn engine_reset(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_engine::{InsertTarget, demo_engine};

    fn slots(entries: &[(usize, InsertKind, bool)]) -> MasterSlots {
        let mut s = [None; INSERT_SLOTS];
        for &(i, kind, bypass) in entries {
            s[i] = Some((kind, bypass));
        }
        s
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn model_slots_reach_the_master_chain_of_the_engine() {
        let (mut engine, mut tx) = demo_engine(48_000.0);
        let mut m = MasterMirror::new();
        m.set_model(slots(&[
            (0, InsertKind::Eq, false),
            (9, InsertKind::Limiter, true),
        ]));
        m.reconcile(&mut tx);
        engine.render(&mut [0.0; 128]);
        assert_eq!(
            engine.insert_kind(InsertTarget::Master, 0),
            Some(InsertKind::Eq)
        );
        assert_eq!(
            engine.insert_kind(InsertTarget::Master, 9),
            Some(InsertKind::Limiter)
        );
        assert_eq!(engine.insert_kind(InsertTarget::Master, 5), None);

        // Leeren und eine andere Art: die Engine folgt.
        m.set_model(slots(&[(9, InsertKind::Reverb, false)]));
        m.reconcile(&mut tx);
        engine.render(&mut [0.0; 128]);
        assert_eq!(engine.insert_kind(InsertTarget::Master, 0), None);
        assert_eq!(
            engine.insert_kind(InsertTarget::Master, 9),
            Some(InsertKind::Reverb)
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn only_changes_are_sent_and_an_empty_model_sends_nothing() {
        let (_engine, mut tx) = demo_engine(48_000.0);
        let mut m = MasterMirror::new();
        m.set_model([None; INSERT_SLOTS]);
        assert_eq!(m.pending(), Vec::new(), "leer gegen leer");
        m.set_model(slots(&[(2, InsertKind::Gate, false)]));
        assert_eq!(
            m.pending(),
            vec![MasterChange::Kind {
                slot: 2,
                kind: Some(InsertKind::Gate),
            }]
        );
        m.reconcile(&mut tx);
        assert_eq!(m.pending(), Vec::new(), "schon gesendet");
        m.set_model(slots(&[(2, InsertKind::Gate, true)]));
        assert_eq!(
            m.pending(),
            vec![MasterChange::Bypass {
                slot: 2,
                bypass: true,
            }]
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_new_engine_gets_the_whole_chain_again() {
        let (_engine, mut tx) = demo_engine(48_000.0);
        let mut m = MasterMirror::new();
        m.set_model(slots(&[(4, InsertKind::Delay, true)]));
        m.reconcile(&mut tx);
        m.engine_reset();
        assert_eq!(
            m.pending(),
            vec![
                MasterChange::Kind {
                    slot: 4,
                    kind: Some(InsertKind::Delay),
                },
                MasterChange::Bypass {
                    slot: 4,
                    bypass: true,
                },
            ]
        );
    }
}
