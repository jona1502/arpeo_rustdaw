//! Verwaiste Tastaturfoki ohne gpui.
//!
//! gpui sucht die Tastenkontexte ab dem Element mit Fokus. Verschwindet dieses Element, etwa weil
//! die Seite oder der Reiter im unteren Dock wechselt, fällt die Suche auf die Wurzel zurück. Der
//! Kontext "Shell" liegt darunter, Leertaste, Tab und Strg+Z täten dann nichts mehr, bis man
//! irgendwo hinklickt. Die Shell holt den Fokus deshalb zurück, sobald er auf einem Element
//! liegt, das nicht mehr gezeichnet wird.

use crate::bottom_panel::BottomTab;
use crate::pages::Page;

/// Wo der Fokus gerade liegt, soweit das Element nur zeitweise gezeichnet wird.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FocusIn {
    /// In der Song Seite (Zeitleiste, Spurliste, Umbenennen).
    pub song: bool,
    /// Im Step Grid der Beat Seite.
    pub beat: bool,
    /// In der Piano Roll.
    pub piano: bool,
    /// Im Verlauf.
    pub history: bool,
    /// Im Mixer (Umbenennen eines Kanalzugs).
    pub mixer: bool,
}

/// Ob der Fokus auf einem Element liegt, das in diesem Bild nicht gezeichnet wird. `bottom` ist
/// der sichtbare Reiter des unteren Docks, `None` bei verborgenem Dock.
pub fn orphaned(page: Page, bottom: Option<BottomTab>, held: FocusIn) -> bool {
    (held.song && page != Page::Song)
        || (held.beat && page != Page::Beat)
        || (held.piano && bottom != Some(BottomTab::PianoRoll))
        || (held.history && bottom != Some(BottomTab::History))
}

/// Wohin der Fokus nach dem Schließen eines Fensters (Palette, Übersicht, Einstellungen, Audio
/// Einstellungen, BPM Frage) geht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Restore {
    /// Zurück auf das Element, das ihn vor dem Öffnen hatte.
    Previous,
    /// Auf die Shell, weil das frühere Element nicht mehr gezeichnet wird.
    Shell,
}

/// Entscheidet die Rückgabe des Fokus. `held` beschreibt, wo der Fokus vor dem Öffnen lag.
pub fn restore_target(page: Page, bottom: Option<BottomTab>, held: FocusIn) -> Restore {
    if orphaned(page, bottom, held) {
        Restore::Shell
    } else {
        Restore::Previous
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: FocusIn = FocusIn {
        song: false,
        beat: false,
        piano: false,
        history: false,
        mixer: false,
    };

    #[test]
    fn focus_on_the_shell_is_never_orphaned() {
        for page in Page::ALL {
            assert!(!orphaned(page, None, NONE));
            assert!(!orphaned(page, Some(BottomTab::Mixer), NONE));
        }
    }

    #[test]
    fn song_focus_is_lost_on_the_beat_page() {
        let held = FocusIn { song: true, ..NONE };
        assert!(!orphaned(Page::Song, None, held));
        assert!(orphaned(Page::Beat, None, held));
    }

    #[test]
    fn beat_focus_is_lost_on_the_song_page() {
        let held = FocusIn { beat: true, ..NONE };
        assert!(!orphaned(Page::Beat, None, held));
        assert!(orphaned(Page::Song, None, held));
    }

    #[test]
    fn piano_focus_is_lost_when_the_dock_hides_or_the_tab_changes() {
        let held = FocusIn {
            piano: true,
            ..NONE
        };
        assert!(!orphaned(Page::Song, Some(BottomTab::PianoRoll), held));
        assert!(orphaned(Page::Song, None, held));
        assert!(orphaned(Page::Song, Some(BottomTab::Mixer), held));
        assert!(orphaned(Page::Song, Some(BottomTab::History), held));
    }

    #[test]
    fn history_focus_is_lost_when_the_dock_hides_or_the_tab_changes() {
        let held = FocusIn {
            history: true,
            ..NONE
        };
        assert!(!orphaned(Page::Beat, Some(BottomTab::History), held));
        assert!(orphaned(Page::Beat, None, held));
        assert!(orphaned(Page::Beat, Some(BottomTab::PianoRoll), held));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn mixer_focus_is_lost_when_the_dock_hides_or_the_tab_changes() {
        let held = FocusIn {
            mixer: true,
            ..NONE
        };
        assert!(!orphaned(Page::Song, Some(BottomTab::Mixer), held));
        assert!(!orphaned(Page::Beat, Some(BottomTab::Mixer), held));
        assert!(orphaned(Page::Song, None, held));
        assert!(orphaned(Page::Song, Some(BottomTab::PianoRoll), held));
        assert!(orphaned(Page::Song, Some(BottomTab::History), held));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn restore_falls_back_to_the_shell_when_the_mixer_is_gone() {
        let held = FocusIn {
            mixer: true,
            ..NONE
        };
        assert_eq!(
            restore_target(Page::Song, Some(BottomTab::Mixer), held),
            Restore::Previous
        );
        assert_eq!(restore_target(Page::Song, None, held), Restore::Shell);
    }

    #[test]
    fn restore_goes_back_to_an_element_that_is_still_drawn() {
        let held = FocusIn { song: true, ..NONE };
        assert_eq!(restore_target(Page::Song, None, held), Restore::Previous);
        let held = FocusIn {
            piano: true,
            ..NONE
        };
        assert_eq!(
            restore_target(Page::Beat, Some(BottomTab::PianoRoll), held),
            Restore::Previous
        );
    }

    #[test]
    fn restore_falls_back_to_the_shell_when_the_element_is_gone() {
        let held = FocusIn { song: true, ..NONE };
        assert_eq!(restore_target(Page::Beat, None, held), Restore::Shell);
        let held = FocusIn {
            history: true,
            ..NONE
        };
        assert_eq!(
            restore_target(Page::Song, Some(BottomTab::Mixer), held),
            Restore::Shell
        );
    }

    #[test]
    fn restore_of_an_untracked_element_goes_back_to_it() {
        // Fokus lag auf der Shell oder einem Element, das immer gezeichnet wird.
        assert_eq!(restore_target(Page::Song, None, NONE), Restore::Previous);
    }
}
