//! Tastenkürzel der Spurliste: Aktionen und Bindungen.
//!
//! Die Rechnung steht in [`crate::song::track_keys`], die Seite (`SongPage`) setzt die Aktionen
//! um. Die Kürzel gelten, solange der Fokus in der Spurliste oder der Zeitleiste liegt
//! ([`NAV_CONTEXT`] sitzt auf der ganzen Seite). Ein Textfeld (Umbenennen, Farbauswahl, Eingabe
//! in der Zeitleiste, Send Fenster, Auswahl der Effekte) schaltet sie ab, dort bleiben die Tasten Text.
//!
//! Gewählt sind Kürzel, die nicht mit den Clip Kürzeln der Zeitleiste kollidieren (S teilt, L, F,
//! Z, Strg+D) und die Buchstaben frei lassen, die Marker oder anderes später brauchen: M, S und R
//! gelten daher nur mit Umschalt, das Duplizieren mit Strg+Umschalt+D. Ein Kürzel mit Strg und
//! Umschalt zum Verschieben ist frei, Alt+Pfeil fangen manche Fenstermanager ab.

use gpui::{App, KeyBinding, actions};

use crate::timeline::actions::{CopyClips, CutClips, PasteClips};

/// Kontext auf der ganzen Song Seite (Spurliste und Zeitleiste).
pub const NAV_CONTEXT: &str = "TrackNav";
/// Kontext auf der Spurliste allein, für Pfeil links und rechts (in der Zeitleiste sind sie frei
/// für anderes).
pub const LIST_CONTEXT: &str = "TrackList";

/// Gilt auf der Seite, aber nicht in einem Textfeld oder Fenster darüber.
const NAV_WHEN: &str =
    "TrackNav && !TrackRename && !ColorPicker && !ArrangeInput && !SendOverlay && !EffectMenu";
/// Gilt in der Spurliste, aber nicht in einem Textfeld.
const LIST_WHEN: &str = "TrackList && !TrackRename && !ColorPicker && !SendOverlay && !EffectMenu";

actions!(
    track_nav,
    [
        /// Wählt die vorige Spur (Pfeil hoch).
        SelectPrevTrack,
        /// Wählt die nächste Spur (Pfeil runter).
        SelectNextTrack,
        /// Wählt die erste Spur (Pos1).
        SelectFirstTrack,
        /// Wählt die letzte Spur (Ende).
        SelectLastTrack,
        /// Schiebt die gewählte Spur eine Zeile nach oben (Strg+Umschalt+Pfeil hoch).
        MoveTrackUp,
        /// Schiebt die gewählte Spur eine Zeile nach unten (Strg+Umschalt+Pfeil runter).
        MoveTrackDown,
        /// Schaltet die gewählte Spur stumm oder wieder laut (Umschalt+M).
        ToggleTrackMute,
        /// Schaltet Solo der gewählten Spur um (Umschalt+S).
        ToggleTrackSolo,
        /// Schaltet die Aufnahme der gewählten Spur scharf oder aus (Umschalt+R).
        ToggleTrackArm,
        /// Dupliziert die gewählte Spur (Strg+Umschalt+D).
        DuplicateTrack,
        /// Klappt die gewählte Spur ein (Pfeil links, nur in der Spurliste).
        CollapseTrack,
        /// Klappt die gewählte Spur aus (Pfeil rechts, nur in der Spurliste).
        ExpandTrack
    ]
);

/// Bindet die Kürzel der Spurliste. Einmal beim Start aufrufen, neben den anderen Kürzeln.
pub fn bind_keys(cx: &mut App) {
    let nav = Some(NAV_WHEN);
    let list = Some(LIST_WHEN);
    cx.bind_keys([
        KeyBinding::new("up", SelectPrevTrack, nav),
        KeyBinding::new("down", SelectNextTrack, nav),
        KeyBinding::new("home", SelectFirstTrack, nav),
        KeyBinding::new("end", SelectLastTrack, nav),
        KeyBinding::new("ctrl-shift-up", MoveTrackUp, nav),
        KeyBinding::new("ctrl-shift-down", MoveTrackDown, nav),
        KeyBinding::new("shift-m", ToggleTrackMute, nav),
        KeyBinding::new("shift-s", ToggleTrackSolo, nav),
        KeyBinding::new("shift-r", ToggleTrackArm, nav),
        KeyBinding::new("ctrl-shift-d", DuplicateTrack, nav),
        // Die Zwischenablage der Clips gilt auch in der Spurliste: ein Klick auf eine Spur
        // wählt das Ziel fürs Einfügen und holt den Fokus dorthin.
        KeyBinding::new("ctrl-c", CopyClips, nav),
        KeyBinding::new("ctrl-x", CutClips, nav),
        KeyBinding::new("ctrl-v", PasteClips, nav),
        KeyBinding::new("left", CollapseTrack, list),
        KeyBinding::new("right", ExpandTrack, list),
    ]);
}
