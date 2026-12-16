//! Modell des Einstellungsfensters ohne gpui: die Werte, ihre Änderungen und das Anwenden auf
//! den Speicher ([`Preferences`]) und die Leiste ([`crate::chrome::state::ChromeState`]).
//!
//! Die gpui Ansicht steht in [`crate::settings_view`] und zeichnet nur.

use std::path::PathBuf;

use crate::bpm_ask::BpmAnswer;
use crate::prefs::Preferences;
use crate::theme::ThemeMode;
use crate::timeline::viewport::Snap;

/// Die Werte im Fenster, so wie sie gerade gelten.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Theme.
    pub theme: ThemeMode,
    /// Auto BPM an, wenn eine Sitzung beginnt.
    pub auto_bpm: bool,
    /// Standard Raster, nie [`Snap::Off`].
    pub grid: Snap,
    /// Einrasten an, wenn eine Sitzung beginnt.
    pub snap_on: bool,
    /// Gemerkte Antwort auf "BPM automatisch erkennen?", `None` heißt jedes Mal fragen.
    pub bpm_answer: Option<BpmAnswer>,
    /// Favoriten des Browsers in ihrer Reihenfolge.
    pub favorites: Vec<PathBuf>,
}

/// Eine Änderung im Fenster.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// Theme wählen.
    Theme(ThemeMode),
    /// Auto BPM Vorgabe ein oder aus.
    AutoBpm(bool),
    /// Gemerkte Antwort ändern, `None` vergisst sie.
    BpmAnswer(Option<BpmAnswer>),
    /// Standard Raster wählen.
    Grid(Snap),
    /// Einrasten Vorgabe ein oder aus.
    SnapOn(bool),
    /// Den Favoriten an dieser Stelle entfernen.
    RemoveFavorite(usize),
}

impl Settings {
    /// Liest alle Werte aus dem Speicher.
    pub fn load(prefs: &dyn Preferences) -> Self {
        let _ = prefs;
        todo!("implemented in next commit")
    }

    /// Übernimmt die Änderung und schreibt sie in den Speicher. Ungültiges (Raster `Off`, ein
    /// Favorit außerhalb der Liste) ändert nichts. Gibt zurück, ob sich etwas geändert hat.
    pub fn apply(&mut self, change: &Change, prefs: &dyn Preferences) -> bool {
        let _ = (change, prefs);
        todo!("implemented in next commit")
    }

    /// Das Raster, mit dem eine Sitzung beginnt: das Standard Raster oder `Off` bei
    /// ausgeschaltetem Einrasten.
    pub fn startup_snap(&self) -> Snap {
        todo!("implemented in next commit")
    }
}

/// Die drei Möglichkeiten für "BPM automatisch erkennen?" mit Beschriftung, in der Reihenfolge
/// der Auswahl.
pub fn bpm_answer_choices() -> [(Option<BpmAnswer>, &'static str); 3] {
    [
        (Some(BpmAnswer::Detect), "Immer erkennen"),
        (Some(BpmAnswer::Skip), "Nie erkennen"),
        (None, "Jedes Mal fragen"),
    ]
}

/// Beschriftung des Themes.
pub fn theme_label(mode: ThemeMode) -> &'static str {
    let _ = mode;
    todo!("implemented in next commit")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::MemoryPreferences;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn load_reads_the_defaults_of_an_empty_store() {
        let s = Settings::load(&MemoryPreferences::default());
        assert_eq!(s.theme, ThemeMode::Dark);
        assert!(s.auto_bpm && s.snap_on);
        assert_eq!(s.grid, Snap::DEFAULT);
        assert_eq!(s.bpm_answer, None);
        assert!(s.favorites.is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn every_change_lands_in_the_model_and_in_the_store() {
        let prefs = MemoryPreferences::default();
        prefs.set_favorites(&[p("/a"), p("/b"), p("/c")]);
        let mut s = Settings::load(&prefs);
        assert!(s.apply(&Change::Theme(ThemeMode::Light), &prefs));
        assert!(s.apply(&Change::AutoBpm(false), &prefs));
        assert!(s.apply(&Change::Grid(Snap::Beat), &prefs));
        assert!(s.apply(&Change::SnapOn(false), &prefs));
        assert!(s.apply(&Change::BpmAnswer(Some(BpmAnswer::Skip)), &prefs));
        assert!(s.apply(&Change::RemoveFavorite(1), &prefs));
        assert_eq!(s, Settings::load(&prefs));
        assert_eq!(s.theme, ThemeMode::Light);
        assert!(!s.auto_bpm && !s.snap_on);
        assert_eq!(s.grid, Snap::Beat);
        assert_eq!(s.bpm_answer, Some(BpmAnswer::Skip));
        assert_eq!(prefs.favorites(), [p("/a"), p("/c")]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_answer_can_be_reset_to_ask_every_time() {
        let prefs = MemoryPreferences::default();
        prefs.set_bpm_answer(Some(BpmAnswer::Detect));
        let mut s = Settings::load(&prefs);
        assert!(s.apply(&Change::BpmAnswer(None), &prefs));
        assert_eq!(s.bpm_answer, None);
        assert_eq!(prefs.bpm_answer(), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn invalid_changes_and_no_ops_report_no_change() {
        let prefs = MemoryPreferences::default();
        prefs.set_favorites(&[p("/a")]);
        let mut s = Settings::load(&prefs);
        let before = s.clone();
        assert!(!s.apply(&Change::Grid(Snap::Off), &prefs));
        assert!(!s.apply(&Change::RemoveFavorite(5), &prefs));
        assert!(!s.apply(&Change::Theme(ThemeMode::Dark), &prefs));
        assert!(!s.apply(&Change::AutoBpm(true), &prefs));
        assert_eq!(s, before);
        assert_eq!(prefs.favorites(), [p("/a")]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_startup_snap_is_the_grid_or_off() {
        let prefs = MemoryPreferences::default();
        let mut s = Settings::load(&prefs);
        assert_eq!(s.startup_snap(), Snap::DEFAULT);
        s.apply(&Change::Grid(Snap::Triplet(16)), &prefs);
        assert_eq!(s.startup_snap(), Snap::Triplet(16));
        s.apply(&Change::SnapOn(false), &prefs);
        assert_eq!(s.startup_snap(), Snap::Off);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_answer_choices_cover_every_state_once() {
        let choices = bpm_answer_choices();
        let answers: Vec<_> = choices.iter().map(|c| c.0).collect();
        assert!(answers.contains(&None));
        assert!(answers.contains(&Some(BpmAnswer::Detect)));
        assert!(answers.contains(&Some(BpmAnswer::Skip)));
        assert_eq!(choices[2].1, "Jedes Mal fragen");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn theme_labels_are_german() {
        assert_eq!(theme_label(ThemeMode::Light), "Hell");
        assert_eq!(theme_label(ThemeMode::Dark), "Dunkel");
    }
}
