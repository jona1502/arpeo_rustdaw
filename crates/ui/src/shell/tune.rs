//! Das Fenster "Tune" in der Shell (ADR 0070): Messwerte verteilen und eine Tonart übernehmen.

use super::*;

impl Shell {
    /// Gibt den offenen Tune Fenstern ihre Messwerte. Noch ohne Wirkung.
    pub(super) fn sync_tune(&mut self, _now: Instant, _dt: f32, _cx: &mut Context<Self>) {}

    /// Setzt die Regler `changes` als einen Undo Schritt. Noch ohne Wirkung.
    pub(crate) fn set_tune_params(
        &mut self,
        _key: Key,
        _kind: FxKind,
        _changes: &[(usize, f32)],
        _label: &str,
        _cx: &mut Context<Self>,
    ) {
    }
}

#[cfg(test)]
#[path = "tune_tests.rs"]
mod tests;
