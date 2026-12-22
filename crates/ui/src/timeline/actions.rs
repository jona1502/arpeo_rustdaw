//! Tastenkürzel der Zeitleiste (Clips löschen, duplizieren, teilen, alle wählen, Zug oder Auswahl
//! abbrechen, Schleife umschalten, Mitlaufen umschalten, Ansicht anpassen, Marker setzen und
//! anspringen, Edit Modus wählen).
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
        /// Kopiert die gewählten Clips (Strg+C).
        CopyClips,
        /// Schneidet die gewählten Clips aus (Strg+X).
        CutClips,
        /// Fügt die kopierten Clips am Abspielkopf ein (Strg+V).
        PasteClips,
        /// Bricht einen laufenden Zug oder Rahmen ab, sonst hebt sie die Auswahl auf (Escape).
        CancelClipDrag,
        /// Schaltet die Schleife ein oder aus (L).
        ToggleLoop,
        /// Schaltet das Mitlaufen mit dem Abspielkopf um (F).
        ToggleFollow,
        /// Zeigt die gewählten Clips (Z).
        FitSelection,
        /// Zeigt den ganzen Song (Umschalt+Z).
        FitAll,
        /// Setzt einen Marker am Abspielkopf (M).
        AddMarker,
        /// Springt zum vorigen Marker (Komma).
        PrevMarker,
        /// Springt zum nächsten Marker (Punkt).
        NextMarker,
        /// Edit Modus Grid (1).
        EditModeGrid,
        /// Edit Modus Slip (2).
        EditModeSlip,
        /// Edit Modus Shuffle (3).
        EditModeShuffle,
        /// Edit Modus Spot (4).
        EditModeSpot,
        /// Fragt nach der Startposition des gewählten Clips (P).
        SpotClip,
        /// Wählt den Radierer (E).
        EraserTool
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
        KeyBinding::new("f", ToggleFollow, Some(KEY_CONTEXT)),
        KeyBinding::new("z", FitSelection, Some(KEY_CONTEXT)),
        KeyBinding::new("shift-z", FitAll, Some(KEY_CONTEXT)),
        KeyBinding::new("m", AddMarker, Some(KEY_CONTEXT)),
        KeyBinding::new(",", PrevMarker, Some(KEY_CONTEXT)),
        KeyBinding::new(".", NextMarker, Some(KEY_CONTEXT)),
        KeyBinding::new("1", EditModeGrid, Some(KEY_CONTEXT)),
        KeyBinding::new("2", EditModeSlip, Some(KEY_CONTEXT)),
        KeyBinding::new("3", EditModeShuffle, Some(KEY_CONTEXT)),
        KeyBinding::new("4", EditModeSpot, Some(KEY_CONTEXT)),
        KeyBinding::new("p", SpotClip, Some(KEY_CONTEXT)),
        KeyBinding::new("e", EraserTool, Some(KEY_CONTEXT)),
    ]);
}
