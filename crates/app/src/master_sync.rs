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
//! der Master hat genau eine. Reglerwerte der Effekte kennt das Modell nicht, sie kommen wie bei
//! den Spuren direkt in die Brücke ([`MasterMirror::set_param`], geschickt als `SetInsertParam`).
//! Das Effektfenster öffnet noch keine Master Plätze, bis dahin ruft es niemand auf und jeder
//! Master Effekt spielt mit den Startwerten seiner Art.

use rustdaw_engine::{Command, CommandSender, INSERT_SLOTS, InsertKind, InsertTarget};

use crate::insert_params::param_start;
use crate::insert_sync::{Hold, SlotState, install, resolve, waits};
use crate::plugin_rack::PluginRack;

/// Soll aller Master Plätze (A bis J), je Platz Art und Bypass wie bei den Spuren.
pub type MasterSlots = [SlotState; INSERT_SLOTS];

/// Ein Befehl an die Master Kette, wie [`MasterMirror::reconcile`] ihn schickt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MasterChange {
    /// `SetInsertParam` mit `InsertTarget::Master`.
    Param {
        /// Platz, 0 bis 9.
        slot: usize,
        /// Parameter der Art, Tabelle in der Engine.
        param: u8,
        /// Wert, die Engine rampt ihn.
        value: f32,
    },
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
    /// Reglerwerte der Oberfläche je Platz mit der Art, zu der sie gehören.
    params: [Option<Knobs>; INSERT_SLOTS],
    /// Ist Stand der Engine je Platz.
    engine: [Sent; INSERT_SLOTS],
    /// Werte, die gerade nicht an die Engine dürfen.
    hold: Option<Hold>,
}

/// Reglerwerte eines Platzes mit der Art, zu der sie gehören, `None` für einen nie gesetzten
/// Parameter.
type Knobs = (InsertKind, Vec<Option<f32>>);

/// Was die Engine in einem Platz hat, nach den gesendeten Befehlen.
#[derive(Clone, Debug, Default, PartialEq)]
struct Sent {
    kind: Option<InsertKind>,
    /// Gesendete Werte je Parameter der Art, `None` für den Startwert der Instanz.
    params: Vec<Option<f32>>,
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
            MasterChange::Param { slot, param, value } => Command::SetInsertParam {
                target: InsertTarget::Master,
                slot,
                param,
                value,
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
            MasterChange::Kind { kind, .. } => {
                sent.kind = kind;
                sent.params.clear();
            }
            MasterChange::Param { param, value, .. } => {
                let i = usize::from(param);
                if sent.params.len() <= i {
                    sent.params.resize(i + 1, None);
                }
                sent.params[i] = Some(value);
            }
            MasterChange::Bypass { bypass, .. } => sent.bypass = bypass,
        }
    }

    fn slot(self) -> usize {
        match self {
            MasterChange::Kind { slot, .. }
            | MasterChange::Param { slot, .. }
            | MasterChange::Bypass { slot, .. } => slot,
        }
    }
}

impl MasterMirror {
    /// Leerer Abgleich: alle Plätze leer, in Modell und Engine.
    pub fn new() -> Self {
        Self::default()
    }

    /// Wie `InsertMirror::is_waiting`.
    pub fn is_waiting(&self, slot: usize, param: u8) -> bool {
        let i = usize::from(param);
        let knobs = self.params.get(slot).and_then(Option::as_ref);
        let (Some(sent), Some((kind, values))) = (self.engine.get(slot), knobs) else {
            return false;
        };
        let value = |v: &[Option<f32>]| v.get(i).copied().flatten();
        sent.kind == Some(*kind)
            && waits(self.hold, *kind, param, value(values), value(&sent.params))
    }

    /// Wie `InsertMirror::set_hold`.
    pub fn set_hold(&mut self, hold: Option<Hold>) {
        self.hold = hold;
    }

    /// Übernimmt Art und Bypass aller Master Plätze aus dem Modell.
    /// Reglerwerte eines Platzes, dessen Art sich geändert hat oder der leer ist, gelten nicht
    /// mehr.
    pub fn set_model(&mut self, slots: MasterSlots) {
        self.model = slots;
        for (knobs, want) in self.params.iter_mut().zip(&self.model) {
            if knobs
                .as_ref()
                .is_some_and(|(k, _)| want.map(|(w, _)| w) != Some(*k))
            {
                *knobs = None;
            }
        }
    }

    /// Merkt einen Reglerwert der Oberfläche für den Master Platz `slot` mit der Art `kind`.
    /// Werte einer anderen Art im selben Platz fallen weg. Ein Parameter jenseits der Art, ein
    /// Platz außerhalb oder ein nicht endlicher Wert wird ignoriert.
    pub fn set_param(&mut self, slot: usize, kind: InsertKind, param: u8, value: f32) {
        if param >= kind.param_count() || !value.is_finite() {
            return;
        }
        let Some(entry) = self.params.get_mut(slot) else {
            return;
        };
        let knobs = entry.get_or_insert_with(|| (kind, Vec::new()));
        if knobs.0 != kind {
            *knobs = (kind, Vec::new());
        }
        let values = &mut knobs.1;
        if values.len() < usize::from(kind.param_count()) {
            values.resize(usize::from(kind.param_count()), None);
        }
        if let Some(v) = values.get_mut(usize::from(param)) {
            *v = Some(value);
        }
    }

    /// Wie `InsertMirror::restore_param` für den Master Platz `slot`: holt den festen Wert eines
    /// Parameters zurück, nachdem eine Automation Lane ihn verstellt hat (ADR 0040). Ohne
    /// bekannten Reglerwert kommt mit `start` der Startwert des Effekts.
    pub fn restore_param(&mut self, slot: usize, param: u8, start: bool) {
        let Some(sent) = self.engine.get_mut(slot) else {
            return;
        };
        let known = self
            .params
            .get(slot)
            .and_then(Option::as_ref)
            .is_some_and(|(kind, v)| {
                sent.kind == Some(*kind) && v.get(usize::from(param)).copied().flatten().is_some()
            });
        if known {
            if let Some(v) = sent.params.get_mut(usize::from(param)) {
                *v = None;
            }
        } else if start
            && let Some(kind) = sent.kind
            // Regler einer neuen Art, die gleich in den Platz kommt, bleiben.
            && self.params[slot].as_ref().is_none_or(|(k, _)| *k == kind)
            && let Some(value) = param_start(kind, param)
        {
            self.set_param(slot, kind, param, value);
        }
    }

    /// Die Befehle, die der nächste Abgleich schicken würde, in seiner Reihenfolge: je Platz
    /// erst die Art, dann der Bypass. Ein leerer Platz braucht keinen Bypass.
    /// Plugins kommen aus `rack`, ohne Rack bleiben ihre Plätze leer.
    pub fn pending(&self, rack: Option<&PluginRack>) -> Vec<MasterChange> {
        let mut out = Vec::new();
        for (slot, (want, sent)) in self.model.iter().zip(&self.engine).enumerate() {
            let kind = want.and_then(|(k, _)| resolve(rack, k));
            if sent.kind != kind {
                out.push(MasterChange::Kind { slot, kind });
            }
            if let Some((_, bypass)) = *want
                && kind.is_some()
                && sent.bypass != bypass
            {
                out.push(MasterChange::Bypass { slot, bypass });
            }
            // Werte erst nach der Art: nach einem Wechsel ist `sent.params` leer.
            let Some((k, values)) = self.params[slot].as_ref().filter(|_| kind.is_some()) else {
                continue;
            };
            if Some(*k) != kind {
                continue;
            }
            // Gegen den Ist Stand nach einem Wechsel der Art in diesem Abgleich.
            let sent_params: &[Option<f32>] = if sent.kind == kind { &sent.params } else { &[] };
            let hold = self.hold.filter(|_| sent.kind == kind);
            for (i, value) in values.iter().enumerate() {
                let Some(value) =
                    value.filter(|v| sent_params.get(i).copied().flatten() != Some(*v))
                else {
                    continue;
                };
                if let Ok(param) = u8::try_from(i)
                    && !hold.is_some_and(|held| held(*k, param))
                {
                    out.push(MasterChange::Param { slot, param, value });
                }
            }
        }
        out
    }

    /// Schickt den Unterschied zwischen Soll und Ist an die Engine. Ist der Befehlsring voll,
    /// bleibt der Rest für den nächsten Abgleich.
    pub fn reconcile(&mut self, tx: &mut CommandSender, rack: Option<&PluginRack>) {
        // Ein Plugin, das gerade nicht zu haben ist, hält die anderen Plätze nicht auf.
        let mut waiting = None;
        for change in self.pending(rack) {
            if waiting == Some(change.slot()) {
                continue;
            }
            let sent = match change {
                MasterChange::Kind { slot, kind } => {
                    let model = self.model.get(slot).copied().flatten().map(|(k, _)| k);
                    install(tx, rack, InsertTarget::Master, slot, model, kind)
                }
                _ => tx.send(change.command()).is_ok(),
            };
            if !sent {
                waiting = Some(change.slot());
                continue;
            }
            if let Some(sent) = self.engine.get_mut(change.slot()) {
                change.apply_to(sent);
            }
        }
    }

    /// Eine neue Engine hängt ein, ihre Kette ist leer. Der nächste Abgleich baut sie neu auf.
    pub fn engine_reset(&mut self) {
        self.engine = Default::default();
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
        m.reconcile(&mut tx, None);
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
        m.reconcile(&mut tx, None);
        engine.render(&mut [0.0; 128]);
        assert_eq!(engine.insert_kind(InsertTarget::Master, 0), None);
        assert_eq!(
            engine.insert_kind(InsertTarget::Master, 9),
            Some(InsertKind::Reverb)
        );
    }

    #[test]
    fn a_restored_param_is_sent_again_and_an_unknown_one_goes_to_its_start() {
        let (_engine, mut tx) = demo_engine(48_000.0);
        let mut m = MasterMirror::new();
        m.set_model(slots(&[(3, InsertKind::Limiter, false)]));
        m.set_param(3, InsertKind::Limiter, 0, -12.0);
        m.reconcile(&mut tx, None);
        assert_eq!(m.pending(None), Vec::new());
        // Bekannter Wert: nur er geht noch einmal an die Engine.
        m.restore_param(3, 0, true);
        assert_eq!(
            m.pending(None),
            vec![MasterChange::Param {
                slot: 3,
                param: 0,
                value: -12.0
            }]
        );
        m.reconcile(&mut tx, None);
        // Nie bewegt: ohne `start` bleibt alles stehen, sonst kommt der Startwert.
        m.restore_param(3, 1, false);
        assert_eq!(m.pending(None), Vec::new());
        m.restore_param(3, 1, true);
        assert_eq!(
            m.pending(None),
            vec![MasterChange::Param {
                slot: 3,
                param: 1,
                value: 100.0
            }]
        );
        // Eine neue Art kommt mit ihren Reglern, die alte verdrängt sie nicht.
        m.reconcile(&mut tx, None);
        m.set_model(slots(&[(3, InsertKind::Gate, false)]));
        m.set_param(3, InsertKind::Gate, 0, -30.0);
        m.restore_param(3, 1, true);
        assert_eq!(m.pending(None).len(), 2, "Art und Wert");
        // Ein leerer Platz oder einer außerhalb tut nichts.
        m.restore_param(5, 0, true);
        m.restore_param(99, 0, true);
    }

    #[test]
    fn only_changes_are_sent_and_an_empty_model_sends_nothing() {
        let (_engine, mut tx) = demo_engine(48_000.0);
        let mut m = MasterMirror::new();
        m.set_model([None; INSERT_SLOTS]);
        assert_eq!(m.pending(None), Vec::new(), "leer gegen leer");
        m.set_model(slots(&[(2, InsertKind::Gate, false)]));
        assert_eq!(
            m.pending(None),
            vec![MasterChange::Kind {
                slot: 2,
                kind: Some(InsertKind::Gate),
            }]
        );
        m.reconcile(&mut tx, None);
        assert_eq!(m.pending(None), Vec::new(), "schon gesendet");
        m.set_model(slots(&[(2, InsertKind::Gate, true)]));
        assert_eq!(
            m.pending(None),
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
        m.reconcile(&mut tx, None);
        m.engine_reset();
        assert_eq!(
            m.pending(None),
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
            stream_slot: None,
            fade: Default::default(),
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
        m.reconcile(&mut tx, None);
        let before = last_frame(&mut plain);

        let (mut tuned, mut tx) = dc_engine(0.5);
        let mut m = MasterMirror::new();
        m.set_model(slots(&[(9, InsertKind::Limiter, false)]));
        m.set_param(9, InsertKind::Limiter, 0, -20.0);
        m.reconcile(&mut tx, None);
        let after = last_frame(&mut tuned);
        assert!(after[0] <= 0.11 && after[1] <= 0.11, "{after:?}");
        assert!(before[0] > 0.2, "{before:?}");
    }

    #[test]
    fn params_are_sent_once_dropped_on_a_kind_change_and_replayed_on_a_new_engine() {
        let (_engine, mut tx) = demo_engine(48_000.0);
        let mut m = MasterMirror::new();
        m.set_model(slots(&[(1, InsertKind::Limiter, false)]));
        m.set_param(1, InsertKind::Limiter, 0, -12.0);
        m.set_param(1, InsertKind::Limiter, 99, 1.0);
        m.set_param(1, InsertKind::Limiter, 1, f32::NAN);
        m.set_param(10, InsertKind::Limiter, 0, 1.0);
        assert_eq!(
            m.pending(None),
            vec![
                MasterChange::Kind {
                    slot: 1,
                    kind: Some(InsertKind::Limiter),
                },
                MasterChange::Param {
                    slot: 1,
                    param: 0,
                    value: -12.0,
                },
            ]
        );
        m.reconcile(&mut tx, None);
        assert_eq!(m.pending(None), Vec::new(), "schon gesendet");
        m.set_param(1, InsertKind::Limiter, 0, -6.0);
        assert_eq!(m.pending(None).len(), 1, "nur der geänderte Wert");
        m.engine_reset();
        assert_eq!(m.pending(None).len(), 2, "Art und Wert für die neue Engine");
        m.set_model(slots(&[(1, InsertKind::Gate, false)]));
        assert_eq!(m.pending(None).len(), 1, "Werte der alten Art sind weg");
    }
}
