//! Das Fenster "Tune" in der Shell (ADR 0070): Messwerte verteilen und eine Tonart übernehmen.

use super::*;
use crate::history::{Commands, Edit, InsertState};

/// Setzt mehrere Regler von Tune, etwa für eine Tonart. Er merkt sich nur, was er ändert, damit Undo
/// später gedrehte Regler in Ruhe lässt.
#[derive(Clone, Debug, PartialEq)]
struct TuneEdit {
    key: Key,
    kind: FxKind,
    /// Regler, Wert vorher und Wert nachher.
    changes: Vec<(usize, f32, f32)>,
    label: String,
}

impl TuneEdit {
    /// Die geänderten Regler mit ihrem neuen oder alten Wert, alle anderen als NaN.
    fn state(&self, redo: bool) -> InsertState {
        let mut values = vec![f32::NAN; self.kind.param_count()];
        for &(index, before, after) in &self.changes {
            if let Some(slot) = values.get_mut(index) {
                *slot = if redo { after } else { before };
            }
        }
        InsertState {
            key: self.key,
            kind: self.kind,
            values,
        }
    }
}

impl Edit for TuneEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn insert_values(&self, redo: bool) -> Vec<InsertState> {
        vec![self.state(redo)]
    }

    fn label(&self) -> String {
        self.label.clone()
    }
}

impl Shell {
    /// Zeigt in allen Effektfenstern alle Regler oder die einfache Ansicht und merkt sich das.
    pub(crate) fn set_advanced_effects(&mut self, on: bool, cx: &mut Context<Self>) {
        self.prefs.set_advanced_effects(on);
        self.effects.set_advanced(on, cx);
    }

    /// Gibt den offenen Tune Fenstern ihre Messwerte. Ohne offenes Fenster wird nichts gelesen.
    pub(super) fn sync_tune(&mut self, now: Instant, dt: f32, cx: &mut Context<Self>) {
        if !self.effects.tune_open() {
            return;
        }
        let page = self.song_page.read(cx);
        let project_key = page
            .project()
            .key_at(page.playhead_at(now, cx))
            .map(|k| (k.tonic, k.mode));
        let tracks = crate::tune_melody::sources(page.project());
        let state = &self.state;
        self.effects.tick_tune(
            |key| (state.insert_pitch(key), state.insert_delay(key)),
            project_key,
            &tracks,
            dt,
            cx,
        );
    }

    /// Setzt die Regler `changes` auf ihre neuen Werte, ein Undo Schritt mit dem Namen `label`.
    /// Ändert sich nichts, entsteht keiner.
    pub(crate) fn set_tune_params(
        &mut self,
        key: Key,
        kind: FxKind,
        changes: &[(usize, f32)],
        label: &str,
        cx: &mut Context<Self>,
    ) {
        let values = self.effects.values().values(key, kind);
        let changes: Vec<_> = changes
            .iter()
            .filter_map(|&(index, after)| Some((index, *values.get(index)?, after)))
            .filter(|(_, before, after)| before != after)
            .collect();
        if changes.is_empty() {
            return;
        }
        let edit = TuneEdit {
            key,
            kind,
            changes,
            label: label.to_owned(),
        };
        self.apply_insert_state(edit.state(true), cx);
        self.state.record(edit);
        cx.notify();
    }
}

#[cfg(test)]
#[path = "effect_menu_tests.rs"]
mod menu_tests;

#[cfg(test)]
#[path = "tune_tests.rs"]
mod tests;
