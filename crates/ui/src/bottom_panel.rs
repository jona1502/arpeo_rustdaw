//! Reiter des unteren Docks ohne gpui: Mixer, Piano Roll und Verlauf teilen sich den unteren Bereich.
//!
//! Ein Befehl für einen Reiter blendet das Dock ein und zeigt den Reiter. Ist genau dieser
//! Reiter schon sichtbar, blendet derselbe Befehl das Dock aus, so wie F9 und F7 in gängigen
//! DAWs Mixer und Piano Roll umschalten.

use crate::dock::DockLayout;

/// Ein Reiter im unteren Dock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BottomTab {
    /// Mixer mit den Kanalzügen aller Spuren.
    #[default]
    Mixer,
    /// Piano Roll für den gewählten MIDI Clip.
    PianoRoll,
    /// Verlauf der Änderungen mit Sprung zu einem früheren Zustand.
    History,
    /// Metering mit Master Pegeln, Lautheit und Überblick über alle Spuren.
    Metering,
    /// Erkannte Tonart und Akkorde des gewählten Audio Clips.
    Chords,
}

impl BottomTab {
    /// Alle Reiter in der Reihenfolge der Reiterleiste.
    pub const ALL: [BottomTab; 5] = [
        BottomTab::Mixer,
        BottomTab::PianoRoll,
        BottomTab::History,
        BottomTab::Metering,
        BottomTab::Chords,
    ];

    /// Beschriftung in der Reiterleiste.
    pub fn title(self) -> &'static str {
        match self {
            BottomTab::Mixer => "Mixer",
            BottomTab::PianoRoll => "Piano Roll",
            BottomTab::History => "Verlauf",
            BottomTab::Metering => "Metering",
            BottomTab::Chords => "Akkorde",
        }
    }
}

/// Zeigt `tab` im unteren Dock: Dock aus oder anderer Reiter, dann einblenden und wechseln.
/// War genau dieser Reiter sichtbar, wird das Dock ausgeblendet.
pub fn show_tab(docks: &mut DockLayout, current: &mut BottomTab, tab: BottomTab) {
    if docks.bottom.visible && *current == tab {
        docks.bottom.visible = false;
    } else {
        docks.bottom.visible = true;
        *current = tab;
    }
}

/// Zeigt `tab` im unteren Dock, ohne je auszublenden: anders als [`show_tab`] bleibt ein schon
/// sichtbarer Reiter sichtbar.
pub fn ensure_tab(docks: &mut DockLayout, current: &mut BottomTab, tab: BottomTab) {
    docks.bottom.visible = true;
    *current = tab;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dock::DockSide;

    fn hidden() -> DockLayout {
        DockLayout::default()
    }

    #[test]
    fn showing_a_tab_opens_the_hidden_dock() {
        let mut docks = hidden();
        let mut tab = BottomTab::Mixer;
        show_tab(&mut docks, &mut tab, BottomTab::PianoRoll);
        assert!(docks.state(DockSide::Bottom).visible);
        assert_eq!(tab, BottomTab::PianoRoll);
    }

    #[test]
    fn showing_the_visible_tab_again_hides_the_dock() {
        let mut docks = hidden();
        let mut tab = BottomTab::Mixer;
        show_tab(&mut docks, &mut tab, BottomTab::Mixer);
        show_tab(&mut docks, &mut tab, BottomTab::Mixer);
        assert!(!docks.state(DockSide::Bottom).visible);
        assert_eq!(tab, BottomTab::Mixer);
    }

    #[test]
    fn showing_another_tab_switches_and_keeps_the_dock_open() {
        let mut docks = hidden();
        let mut tab = BottomTab::Mixer;
        show_tab(&mut docks, &mut tab, BottomTab::Mixer);
        show_tab(&mut docks, &mut tab, BottomTab::PianoRoll);
        assert!(docks.state(DockSide::Bottom).visible);
        assert_eq!(tab, BottomTab::PianoRoll);
    }

    #[test]
    fn other_docks_stay_untouched() {
        let mut docks = hidden();
        let before = (docks.left, docks.right);
        let mut tab = BottomTab::Mixer;
        show_tab(&mut docks, &mut tab, BottomTab::PianoRoll);
        assert_eq!((docks.left, docks.right), before);
    }

    #[test]
    fn ensuring_a_tab_opens_the_hidden_dock() {
        let mut docks = hidden();
        let mut tab = BottomTab::Mixer;
        ensure_tab(&mut docks, &mut tab, BottomTab::PianoRoll);
        assert!(docks.state(DockSide::Bottom).visible);
        assert_eq!(tab, BottomTab::PianoRoll);
    }

    #[test]
    fn ensuring_the_visible_tab_keeps_the_dock_open() {
        let mut docks = hidden();
        let mut tab = BottomTab::Mixer;
        ensure_tab(&mut docks, &mut tab, BottomTab::PianoRoll);
        ensure_tab(&mut docks, &mut tab, BottomTab::PianoRoll);
        assert!(docks.state(DockSide::Bottom).visible);
        assert_eq!(tab, BottomTab::PianoRoll);
    }

    #[test]
    fn ensuring_another_tab_switches_it() {
        let mut docks = hidden();
        let mut tab = BottomTab::Mixer;
        ensure_tab(&mut docks, &mut tab, BottomTab::Mixer);
        ensure_tab(&mut docks, &mut tab, BottomTab::PianoRoll);
        assert!(docks.state(DockSide::Bottom).visible);
        assert_eq!(tab, BottomTab::PianoRoll);
    }

    #[test]
    fn titles_are_mixer_piano_roll_verlauf_metering_and_akkorde() {
        let titles: Vec<_> = BottomTab::ALL.iter().map(|t| t.title()).collect();
        assert_eq!(
            titles,
            ["Mixer", "Piano Roll", "Verlauf", "Metering", "Akkorde"]
        );
    }
}
