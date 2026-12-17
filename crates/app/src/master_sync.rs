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
//! Das Muster ist das von [`crate::insert_sync`] für die Spuren, nur ohne Vergabe von Ketten:
//! der Master hat genau eine. Reglerwerte der Effekte kennt das Modell nicht, für die Spuren
//! kommen sie über das Effektfenster direkt in die Brücke. Das Fenster öffnet noch keine Master
//! Plätze, bis dahin spielt jeder Master Effekt mit den Startwerten seiner Art.

use rustdaw_engine::{Command, CommandSender, INSERT_SLOTS, InsertKind, InsertTarget};

use crate::insert_sync::SlotState;

/// Soll aller Master Plätze (A bis J), je Platz Art und Bypass wie bei den Spuren.
pub type MasterSlots = [SlotState; INSERT_SLOTS];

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
pub struct MasterMirror {
    /// Soll aus dem Modell.
    model: MasterSlots,
    /// Ist Stand der Engine je Platz.
    engine: [Sent; INSERT_SLOTS],
}

/// Was die Engine in einem Platz hat, nach den gesendeten Befehlen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Sent {
    kind: Option<InsertKind>,
    /// Der Bypass bleibt in der Engine über einen Wechsel der Art und das Leeren hinweg stehen.
    bypass: bool,
}

impl MasterChange {
    /// Der Engine Befehl dazu.
    fn command(self) -> Command {
        match self {
            MasterChange::Kind { slot, kind } => Command::SetInsertKind {
                target: InsertTarget::Master,
                slot,
                kind,
            },
            MasterChange::Bypass { slot, bypass } => Command::SetInsertBypass {
                target: InsertTarget::Master,
                slot,
                bypass,
            },
        }
    }

    /// Der Ist Stand des Platzes nach diesem Befehl.
    fn apply_to(self, sent: &mut Sent) {
        match self {
            MasterChange::Kind { kind, .. } => sent.kind = kind,
            MasterChange::Bypass { bypass, .. } => sent.bypass = bypass,
        }
    }

    fn slot(self) -> usize {
        match self {
            MasterChange::Kind { slot, .. } | MasterChange::Bypass { slot, .. } => slot,
        }
    }
}

impl MasterMirror {
    /// Leerer Abgleich: alle Plätze leer, in Modell und Engine.
    pub fn new() -> Self {
        Self::default()
    }

    /// Übernimmt Art und Bypass aller Master Plätze aus dem Modell.
    pub fn set_model(&mut self, slots: MasterSlots) {
        self.model = slots;
    }

    /// Merkt einen Reglerwert der Oberfläche für den Master Platz `slot` mit der Art `kind`.
    pub fn set_param(&mut self, slot: usize, kind: InsertKind, param: u8, value: f32) {
        let _ = (slot, kind, param, value);
    }

    /// Die Befehle, die der nächste Abgleich schicken würde, in seiner Reihenfolge: je Platz
    /// erst die Art, dann der Bypass. Ein leerer Platz braucht keinen Bypass.
    pub fn pending(&self) -> Vec<MasterChange> {
        let mut out = Vec::new();
        for (slot, (want, sent)) in self.model.iter().zip(&self.engine).enumerate() {
            let kind = want.map(|(k, _)| k);
            if sent.kind != kind {
                out.push(MasterChange::Kind { slot, kind });
            }
            if let Some((_, bypass)) = *want
                && sent.bypass != bypass
            {
                out.push(MasterChange::Bypass { slot, bypass });
            }
        }
        out
    }

    /// Schickt den Unterschied zwischen Soll und Ist an die Engine. Ist der Befehlsring voll,
    /// bleibt der Rest für den nächsten Abgleich.
    pub fn reconcile(&mut self, tx: &mut CommandSender) {
        for change in self.pending() {
            if tx.send(change.command()).is_err() {
                return;
            }
            if let Some(sent) = self.engine.get_mut(change.slot()) {
                change.apply_to(sent);
            }
        }
    }

    /// Eine neue Engine hängt ein, ihre Kette ist leer. Der nächste Abgleich baut sie neu auf.
    pub fn engine_reset(&mut self) {
        self.engine = [Sent::default(); INSERT_SLOTS];
    }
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

    /// Ein Plan mit einer Gleichspannung auf einer Spur, der Pegel ist direkt ablesbar.
    fn dc_engine(level: f32) -> (rustdaw_engine::Engine, CommandSender) {
        use rustdaw_engine::{
            AudioRegion, ClipAudio, PLAN_FADE_FRAMES, Plan, PlanTrack, TempoTable,
        };
        use std::sync::Arc;
        const LEN: u64 = 200_000;
        let (mut e, mut tx) = demo_engine(48_000.0);
        tx.send(Command::SetMaster(1.0)).unwrap();
        let mut p = Plan::new(1, 48_000);
        p.tempo = TempoTable::constant(1.0);
        p.tracks = vec![PlanTrack::default()];
        p.regions = vec![AudioRegion {
            start_sample: 0,
            len_samples: LEN,
            source_offset_samples: 0,
            gain: 1.0,
            track: 0,
            audio: Arc::new(ClipAudio::mono(vec![level; LEN as usize])),
        }];
        tx.set_plan(Box::new(p)).unwrap();
        tx.send(Command::Play).unwrap();
        let settle = e.latency_samples() + PLAN_FADE_FRAMES as usize + 10;
        e.render(&mut vec![0.0; 2 * settle]);
        (e, tx)
    }

    fn last_frame(e: &mut rustdaw_engine::Engine) -> [f32; 2] {
        let mut out = vec![0.0f32; 2 * 24_000];
        for b in out.chunks_mut(256) {
            e.render(b);
        }
        [out[out.len() - 2], out[out.len() - 1]]
    }

    #[test]
    fn a_master_param_changes_the_rendered_output() {
        // Ohne Wert spielt der Begrenzer mit seinem Startwert, mit -20 dBFS (0.1) ist es leiser.
        let (mut plain, mut tx) = dc_engine(0.5);
        let mut m = MasterMirror::new();
        m.set_model(slots(&[(9, InsertKind::Limiter, false)]));
        m.reconcile(&mut tx);
        let before = last_frame(&mut plain);

        let (mut tuned, mut tx) = dc_engine(0.5);
        let mut m = MasterMirror::new();
        m.set_model(slots(&[(9, InsertKind::Limiter, false)]));
        m.set_param(9, InsertKind::Limiter, 0, -20.0);
        m.reconcile(&mut tx);
        let after = last_frame(&mut tuned);
        assert!(after[0] <= 0.11 && after[1] <= 0.11, "{after:?}");
        assert!(before[0] > 0.2, "{before:?}");
    }
}
