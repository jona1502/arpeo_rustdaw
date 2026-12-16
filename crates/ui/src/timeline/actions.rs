//! Tastenkürzel der Zeitleiste (Clips löschen, duplizieren, teilen, alle wählen, Zug oder Auswahl
//! abbrechen, Schleife umschalten).
//!
//! Die Kürzel gelten nur im Tastaturkontext [`KEY_CONTEXT`]. Den setzt die Zeitleiste auf ihr
//! eigenes Element, und er ist nur aktiv, solange sie den Fokus hat (nach einem Klick hinein).
//! Ein Textfeld an anderer Stelle hat den Fokus selbst, dort greifen Entf und Rücktaste weiter
//! als Textbearbeitung.

use gpui::{App, KeyBinding, actions};

/// Name des Tastaturkontexts der Zeitleiste.
pub const KEY_CONTEXT: &str = "Timeline";

actions!(
    timeline,
    [
        /// Löscht die gewählten Clips (Entf, Rücktaste).
        DeleteClip,
        /// Dupliziert die gewählten Clips direkt dahinter (Strg+D).
        DuplicateClip,
        /// Teilt den gewählten Clip am Abspielkopf (S).
        SplitClip,
        /// Wählt alle Clips (Strg+A).
        SelectAllClips,
        /// Bricht einen laufenden Zug oder Rahmen ab, sonst hebt sie die Auswahl auf (Escape).
        CancelClipDrag,
        /// Schaltet die Schleife ein oder aus (L).
        ToggleLoop
    ]
);

/// Bindet die Kürzel der Zeitleiste. Einmal beim Start aufrufen, neben den anderen Kürzeln.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("delete", DeleteClip, Some(KEY_CONTEXT)),
        KeyBinding::new("backspace", DeleteClip, Some(KEY_CONTEXT)),
        KeyBinding::new("ctrl-d", DuplicateClip, Some(KEY_CONTEXT)),
        KeyBinding::new("ctrl-a", SelectAllClips, Some(KEY_CONTEXT)),
        KeyBinding::new("s", SplitClip, Some(KEY_CONTEXT)),
        KeyBinding::new("escape", CancelClipDrag, Some(KEY_CONTEXT)),
        KeyBinding::new("l", ToggleLoop, Some(KEY_CONTEXT)),
    ]);
}
