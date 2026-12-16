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
}

/// Ob der Fokus auf einem Element liegt, das in diesem Bild nicht gezeichnet wird. `bottom` ist
/// der sichtbare Reiter des unteren Docks, `None` bei verborgenem Dock.
pub fn orphaned(page: Page, bottom: Option<BottomTab>, held: FocusIn) -> bool {
    (held.song && page != Page::Song)
        || (held.beat && page != Page::Beat)
        || (held.piano && bottom != Some(BottomTab::PianoRoll))
        || (held.history && bottom != Some(BottomTab::History))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: FocusIn = FocusIn {
        song: false,
        beat: false,
        piano: false,
        history: false,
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
}
