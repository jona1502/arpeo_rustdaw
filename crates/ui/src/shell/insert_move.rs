//! Hält Reglerwerte und Fenster der Insert Effekte bei ihrem Effekt: beim Umsortieren, beim Kopieren
//! auf eine andere Spur, beim Duplizieren einer Spur und über Undo und Redo. Beides liegt außerhalb des Projekts (ADR 0017).

use rustdaw_model::INSERT_SLOTS;

use super::*;
use crate::fxdrop::{FxDrag, FxSource};
use crate::history::{InsertChanges, InsertState};
use crate::mixer::full::insert_move::SlotOrder;
use crate::song::track_ops::DuplicateTrackEdit;

impl Shell {
    /// Das Projekt hat Plätze umsortiert: Werte und Fenster ziehen nach, die Engine bekommt die
    /// Werte an den neuen Plätzen.
    pub(super) fn move_effects(&mut self, order: Option<SlotOrder>, cx: &mut Context<Self>) {
        let Some(order) = order else {
            return;
        };
        self.effects.reorder(&order);
        for key in order.changed() {
            if let Some((_, kind)) = self.effect_at(key, cx) {
                self.send_params(key, kind);
            }
        }
        self.resend_params();
        cx.notify();
    }

    /// Vergisst die Werte verschwundener Effekte und liefert sie für den Verlauf.
    pub(super) fn prune_effects(&mut self, cx: &App) -> Vec<InsertState> {
        let project = self.song_page.read(cx).project();
        self.effects.prune(|key| {
            effect_logic::info(project, key).and_then(|i| FxKind::from_name(&i.effect))
        })
    }

    /// Vor einem Undo oder Redo: was `next` danach an den Effekten nachzuziehen hat. Was seit dem
    /// letzten Zeichnen verschwand, gehört noch dem letzten Schritt.
    pub(super) fn leave_step(
        &mut self,
        next: impl FnOnce(&mut History) -> InsertChanges,
        cx: &App,
    ) -> InsertChanges {
        let lost = self.prune_effects(cx);
        self.state.history.keep_for_undo(lost);
        // Eine laufende Bewegung eines Controllers ist der jüngste Schritt, `next` meint ihn.
        self.state.finish_gestures();
        next(&mut self.state.history)
    }

    /// Nach einem Undo oder Redo: zieht Plätze um, merkt mit `keep` die Werte verschwundener
    /// Effekte für die Gegenrichtung und setzt die der zurückgekehrten.
    pub(super) fn enter_step(
        &mut self,
        inserts: InsertChanges,
        keep: impl FnOnce(&mut History, Vec<InsertState>),
        cx: &mut Context<Self>,
    ) {
        self.move_effects(inserts.order, cx);
        let lost = self.prune_effects(cx);
        keep(&mut self.state.history, lost);
        if !inserts.lost.is_empty() || !inserts.values.is_empty() {
            self.resend_params();
        }
        for state in inserts.lost.into_iter().chain(inserts.values) {
            let (key, kind) = (state.key, state.kind);
            if let Some(panel) = self.effects.preset_panel(state.key) {
                panel.update(cx, |p, cx| p.clear_loaded(cx));
            }
            self.apply_insert_state(state, cx);
            if self.effect_at(key, cx).map(|(_, k)| k) == Some(kind) {
                self.send_params(key, kind);
            }
        }
    }

    /// Die Werte des gezogenen Effekts, wenn er aus einem Platz kommt und eingebaut ist.
    pub(super) fn dragged_values(&self, drag: &FxDrag, cx: &App) -> Option<InsertState> {
        let FxSource::Slot { owner, slot } = drag.source else {
            return None;
        };
        let key = (owner.into(), slot);
        let (_, kind) = self.effect_at(key, cx)?;
        let values = self.effects.values().values(key, kind);
        Some(InsertState { key, kind, values })
    }

    /// Die eingebauten Effekte einer duplizierten Spur bekommen die Werte des Originals.
    pub(super) fn fill_duplicate(&mut self, copy: &DuplicateTrackEdit, cx: &mut Context<Self>) {
        // Die Kopie steht direkt hinter dem Original.
        let tracks = &self.song_page.read(cx).project().tracks;
        let Some(original) = copy.index.checked_sub(1).and_then(|i| tracks.get(i)) else {
            return;
        };
        let original = InsertOwner::Track(original.id);
        for slot in 0..INSERT_SLOTS {
            if let Some((_, kind)) = self.effect_at((original, slot), cx) {
                let state = InsertState {
                    key: (InsertOwner::Track(copy.track.id), slot),
                    kind,
                    values: self.effects.values().values((original, slot), kind),
                };
                self.apply_insert_state(state, cx);
            }
        }
        self.resend_params();
    }

    /// Hat `step` den gezogenen Effekt eingesetzt, bekommt er die Werte des Originals.
    pub(super) fn fill_copy(
        &mut self,
        step: &MixerEvent,
        copied: Option<&InsertState>,
        cx: &mut Context<Self>,
    ) {
        let key = match *step {
            MixerEvent::Insert { track, slot, .. } => (InsertOwner::Track(track), slot),
            MixerEvent::MasterInsert { slot, .. } => (InsertOwner::Master, slot),
            MixerEvent::MoveEffect {
                to: (owner, slot), ..
            } => (owner.into(), slot),
            _ => return,
        };
        if let Some(copied) = copied {
            let state = InsertState {
                key,
                ..copied.clone()
            };
            self.apply_insert_state(state, cx);
            self.resend_params();
        }
    }
}

#[cfg(test)]
#[path = "insert_move_tests.rs"]
mod tests;
