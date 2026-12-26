//! Verwaiste Tastaturfoki ohne gpui.
//!
//! gpui sucht die Tastenkontexte ab dem Element mit Fokus. Verschwindet dieses Element, etwa weil
//! die Seite oder der Reiter im unteren Dock wechselt, fällt die Suche auf die Wurzel zurück. Der
//! Kontext "Shell" liegt darunter, Leertaste, Tab und Strg+Z täten dann nichts mehr, bis man
//! irgendwo hinklickt. Die Shell holt den Fokus deshalb zurück, sobald er auf einem Element
//! liegt, das nicht mehr gezeichnet wird.

use crate::beat::editor::EditorTab;
use crate::bottom_panel::BottomTab;
use crate::pages::Page;

/// Wo der Fokus gerade liegt, soweit das Element nur zeitweise gezeichnet wird.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FocusIn {
    /// In Zeitleiste oder Spurliste (auch Umbenennen), sie stehen auf Song und auf Beat.
    pub song: bool,
    /// Im Step Grid der Beat Seite (Reiter Steps des Editors).
    pub beat: bool,
    /// In der Piano Roll, im unteren Dock oder im Reiter Piano Roll der Beat Seite.
    pub piano: bool,
    /// Im Verlauf.
    pub history: bool,
    /// Im Mixer (Umbenennen eines Kanalzugs).
    pub mixer: bool,
}

/// Was die Beat Seite gerade zeigt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BeatView {
    /// Der sichtbare Reiter des Editors.
    pub tab: EditorTab,
    /// Der Editor ist maximiert und verdeckt die Zeitleiste.
    pub maximized: bool,
}

/// Ob die Zeitleiste gezeichnet wird: auf Song immer, auf Beat ohne maximierten Editor.
pub fn timeline_shown(page: Page, beat: BeatView) -> bool {
    page == Page::Song || !beat.maximized
}

/// Ob der Fokus auf einem Element liegt, das in diesem Bild nicht gezeichnet wird. `bottom` ist
/// der sichtbare Reiter des unteren Docks, `None` bei verborgenem Dock. `beat` zählt nur, solange
/// die Beat Seite sichtbar ist.
pub fn orphaned(page: Page, bottom: Option<BottomTab>, beat: BeatView, held: FocusIn) -> bool {
    let beat_tab = (page == Page::Beat).then_some(beat.tab);
    let piano_drawn =
        bottom == Some(BottomTab::PianoRoll) || beat_tab == Some(EditorTab::PianoRoll);
    (held.song && !timeline_shown(page, beat))
        || (held.beat && beat_tab != Some(EditorTab::Steps))
        || (held.piano && !piano_drawn)
        || (held.history && bottom != Some(BottomTab::History))
        || (held.mixer && bottom != Some(BottomTab::Mixer))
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
pub fn restore_target(
    page: Page,
    bottom: Option<BottomTab>,
    beat: BeatView,
    held: FocusIn,
) -> Restore {
    if orphaned(page, bottom, beat, held) {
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

    const STEPS: BeatView = BeatView {
        tab: EditorTab::Steps,
        maximized: false,
    };

    const PIANO: BeatView = BeatView {
        tab: EditorTab::PianoRoll,
        maximized: false,
    };

    const MAXIMIZED: BeatView = BeatView {
        tab: EditorTab::Steps,
        maximized: true,
    };

    #[test]
    fn focus_on_the_shell_is_never_orphaned() {
        for page in Page::ALL {
            assert!(!orphaned(page, None, STEPS, NONE));
            assert!(!orphaned(page, Some(BottomTab::Mixer), STEPS, NONE));
        }
    }

    #[test]
    fn timeline_focus_is_lost_only_under_a_maximized_editor() {
        let held = FocusIn { song: true, ..NONE };
        for page in Page::ALL {
            assert!(!orphaned(page, None, STEPS, held));
            assert!(!orphaned(page, None, PIANO, held));
        }
        assert!(orphaned(Page::Beat, None, MAXIMIZED, held));
        // Auf der Song Seite zählt der Editor nicht.
        assert!(!orphaned(Page::Song, None, MAXIMIZED, held));
    }

    #[test]
    fn beat_focus_is_lost_on_the_song_page() {
        let held = FocusIn { beat: true, ..NONE };
        assert!(!orphaned(Page::Beat, None, STEPS, held));
        assert!(orphaned(Page::Song, None, STEPS, held));
    }

    #[test]
    fn piano_focus_is_lost_when_the_dock_hides_or_the_tab_changes() {
        let held = FocusIn {
            piano: true,
            ..NONE
        };
        assert!(!orphaned(
            Page::Song,
            Some(BottomTab::PianoRoll),
            STEPS,
            held
        ));
        assert!(orphaned(Page::Song, None, STEPS, held));
        assert!(orphaned(Page::Song, Some(BottomTab::Mixer), STEPS, held));
        assert!(orphaned(Page::Song, Some(BottomTab::History), STEPS, held));
    }

    #[test]
    fn history_focus_is_lost_when_the_dock_hides_or_the_tab_changes() {
        let held = FocusIn {
            history: true,
            ..NONE
        };
        assert!(!orphaned(Page::Beat, Some(BottomTab::History), STEPS, held));
        assert!(orphaned(Page::Beat, None, STEPS, held));
        assert!(orphaned(
            Page::Beat,
            Some(BottomTab::PianoRoll),
            STEPS,
            held
        ));
    }

    #[test]
    fn mixer_focus_is_lost_when_the_dock_hides_or_the_tab_changes() {
        let held = FocusIn {
            mixer: true,
            ..NONE
        };
        assert!(!orphaned(Page::Song, Some(BottomTab::Mixer), STEPS, held));
        assert!(!orphaned(Page::Beat, Some(BottomTab::Mixer), STEPS, held));
        assert!(orphaned(Page::Song, None, STEPS, held));
        assert!(orphaned(
            Page::Song,
            Some(BottomTab::PianoRoll),
            STEPS,
            held
        ));
        assert!(orphaned(Page::Song, Some(BottomTab::History), STEPS, held));
    }

    #[test]
    fn restore_falls_back_to_the_shell_when_the_mixer_is_gone() {
        let held = FocusIn {
            mixer: true,
            ..NONE
        };
        assert_eq!(
            restore_target(Page::Song, Some(BottomTab::Mixer), STEPS, held),
            Restore::Previous
        );
        assert_eq!(
            restore_target(Page::Song, None, STEPS, held),
            Restore::Shell
        );
    }

    #[test]
    fn restore_goes_back_to_an_element_that_is_still_drawn() {
        let held = FocusIn { song: true, ..NONE };
        assert_eq!(
            restore_target(Page::Song, None, STEPS, held),
            Restore::Previous
        );
        let held = FocusIn {
            piano: true,
            ..NONE
        };
        assert_eq!(
            restore_target(Page::Beat, Some(BottomTab::PianoRoll), STEPS, held),
            Restore::Previous
        );
    }

    #[test]
    fn restore_falls_back_to_the_shell_when_the_element_is_gone() {
        let held = FocusIn { song: true, ..NONE };
        assert_eq!(
            restore_target(Page::Beat, None, MAXIMIZED, held),
            Restore::Shell
        );
        let held = FocusIn {
            history: true,
            ..NONE
        };
        assert_eq!(
            restore_target(Page::Song, Some(BottomTab::Mixer), STEPS, held),
            Restore::Shell
        );
    }

    #[test]
    fn restore_of_an_untracked_element_goes_back_to_it() {
        // Fokus lag auf der Shell oder einem Element, das immer gezeichnet wird.
        assert_eq!(
            restore_target(Page::Song, None, STEPS, NONE),
            Restore::Previous
        );
    }

    #[test]
    fn step_grid_focus_is_lost_when_the_beat_editor_leaves_steps() {
        let held = FocusIn { beat: true, ..NONE };
        assert!(!orphaned(Page::Beat, None, STEPS, held));
        assert!(orphaned(Page::Beat, None, PIANO, held));
    }

    #[test]
    fn piano_focus_survives_in_the_beat_editor() {
        let held = FocusIn {
            piano: true,
            ..NONE
        };
        assert!(!orphaned(Page::Beat, None, PIANO, held));
        assert!(!orphaned(Page::Beat, Some(BottomTab::Mixer), PIANO, held));
        assert!(orphaned(Page::Beat, None, STEPS, held));
        // Die Beat Seite ist verborgen, ihr Reiter zählt nicht.
        assert!(orphaned(Page::Song, None, PIANO, held));
        assert_eq!(
            restore_target(Page::Beat, None, PIANO, held),
            Restore::Previous
        );
    }
}
