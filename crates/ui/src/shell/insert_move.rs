//! Hält Reglerwerte und Fenster der Insert Effekte bei ihrem Effekt: beim Umsortieren, beim Kopieren
//! auf eine andere Spur und über Undo und Redo. Beides liegt außerhalb des Projekts (ADR 0017).

use super::*;
use crate::history::{InsertChanges, InsertState};
use crate::mixer::full::insert_move::SlotOrder;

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
        if !inserts.lost.is_empty() {
            self.resend_params();
        }
        for state in inserts.lost.into_iter().chain(inserts.values) {
            if let Some(panel) = self.effects.preset_panel(state.key) {
                panel.update(cx, |p, cx| p.clear_loaded(cx));
            }
            self.apply_insert_state(Some(state), cx);
        }
    }
}

#[cfg(test)]
#[path = "insert_move_tests.rs"]
mod tests;
