//! Rückfragen wie "Änderungen speichern?" als eigenes Fenster in der Oberfläche.

use gpui::App;

/// Zeichnet alle Rückfragen des Programms selbst.
pub fn install(cx: &mut App) {
    cx.set_prompt_builder(gpui::fallback_prompt_renderer);
}
