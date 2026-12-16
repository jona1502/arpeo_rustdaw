//! Tastenkürzel der Zeitleiste (Clip löschen, duplizieren, teilen, Zug abbrechen).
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
        /// Löscht den gewählten Clip (Entf, Rücktaste).
        DeleteClip,
        /// Dupliziert den gewählten Clip direkt dahinter (Strg+D).
        DuplicateClip,
        /// Teilt den gewählten Clip am Abspielkopf (S).
        SplitClip,
        /// Bricht einen laufenden Zug ab (Escape).
        CancelClipDrag
    ]
);

/// Bindet die Kürzel der Zeitleiste. Einmal beim Start aufrufen, neben den anderen Kürzeln.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("delete", DeleteClip, Some(KEY_CONTEXT)),
        KeyBinding::new("backspace", DeleteClip, Some(KEY_CONTEXT)),
        KeyBinding::new("ctrl-d", DuplicateClip, Some(KEY_CONTEXT)),
        KeyBinding::new("s", SplitClip, Some(KEY_CONTEXT)),
        KeyBinding::new("escape", CancelClipDrag, Some(KEY_CONTEXT)),
    ]);
}
