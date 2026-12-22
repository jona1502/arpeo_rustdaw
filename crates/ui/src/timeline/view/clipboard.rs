//! Zwischenablage der Zeitleiste: Strg+C, Strg+X, Strg+V, siehe
//! [`crate::timeline::clipboard`].

use gpui::Context;
use rustdaw_model::ClipId;

use super::TimelineView;

impl TimelineView {
    /// Wählt genau die Clips `ids` und meldet den Hauptclip.
    pub fn select_clips(&mut self, ids: &[ClipId], cx: &mut Context<Self>) {
        self.selection.apply_hits(ids, false);
        self.emit_primary(cx);
        cx.notify();
    }
}
