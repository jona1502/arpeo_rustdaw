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
    /// Loops beim Import ans Projekt Tempo anpassen.
    pub warp_import: bool,
    /// Standard Raster, nie [`Snap::Off`].
    pub grid: Snap,
    /// Einrasten an, wenn eine Sitzung beginnt.
    pub snap_on: bool,
    /// Gemerkte Antwort auf "BPM automatisch erkennen?", `None` heißt jedes Mal fragen.
    pub bpm_answer: Option<BpmAnswer>,
    /// Favoriten des Browsers in ihrer Reihenfolge.
    pub favorites: Vec<PathBuf>,
    /// Minuten des Audio Loggers, 0 ist aus.
    pub audio_log: u32,
    /// Eigene Plugin Ordner in ihrer Reihenfolge, nach den Standardordnern durchsucht.
    pub plugin_dirs: Vec<PathBuf>,
}

/// Eine Änderung im Fenster.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// Theme wählen.
    Theme(ThemeMode),
    /// Auto BPM Vorgabe ein oder aus.
    AutoBpm(bool),
    /// Loops beim Import ans Projekt Tempo anpassen, ein oder aus.
    WarpImport(bool),
    /// Gemerkte Antwort ändern, `None` vergisst sie.
    BpmAnswer(Option<BpmAnswer>),
    /// Standard Raster wählen.
    Grid(Snap),
    /// Einrasten Vorgabe ein oder aus.
    SnapOn(bool),
    /// Den Favoriten an dieser Stelle entfernen.
    RemoveFavorite(usize),
    /// Länge des Audio Loggers in Minuten wählen, 0 schaltet ihn aus.
    AudioLog(u32),
    /// Einen eigenen Plugin Ordner hinzufügen (nur absolut, keine Doppelten).
    AddPluginDir(PathBuf),
    /// Den eigenen Plugin Ordner an dieser Stelle entfernen.
    RemovePluginDir(usize),
}

/// Die Längen zur Wahl für den Audio Logger in Minuten, 0 ist aus (Speicher je Minute: rund
/// 23 MB bei 48 kHz).
pub const AUDIO_LOG_CHOICES: [u32; 5] = [0, 1, 5, 10, 15];

/// Beschriftung einer Länge des Audio Loggers.
pub fn audio_log_label(minutes: u32) -> String {
    if minutes == 0 {
        "Aus".to_owned()
    } else {
        format!("{minutes} min")
    }
}

impl Settings {
    /// Liest alle Werte aus dem Speicher.
    pub fn load(prefs: &dyn Preferences) -> Self {
        Self {
            theme: prefs.theme_mode(),
            auto_bpm: prefs.auto_bpm(),
            warp_import: prefs.warp_import(),
            grid: prefs.default_grid(),
            snap_on: prefs.default_snap_on(),
            bpm_answer: prefs.bpm_answer(),
            favorites: prefs.favorites(),
            audio_log: prefs.audio_log_minutes(),
            plugin_dirs: prefs.plugin_dirs(),
        }
    }

    /// Übernimmt die Änderung und schreibt sie in den Speicher. Ungültiges (Raster `Off`, ein
    /// Favorit außerhalb der Liste) ändert nichts. Gibt zurück, ob sich etwas geändert hat.
    pub fn apply(&mut self, change: &Change, prefs: &dyn Preferences) -> bool {
        match change {
            Change::Theme(mode) if *mode != self.theme => {
                self.theme = *mode;
                prefs.set_theme_mode(*mode);
            }
            Change::AutoBpm(on) if *on != self.auto_bpm => {
                self.auto_bpm = *on;
                prefs.set_auto_bpm(*on);
            }
            Change::WarpImport(on) if *on != self.warp_import => {
                self.warp_import = *on;
                prefs.set_warp_import(*on);
            }
            Change::BpmAnswer(answer) if *answer != self.bpm_answer => {
                self.bpm_answer = *answer;
                prefs.set_bpm_answer(*answer);
            }
            Change::Grid(grid) if *grid != Snap::Off && *grid != self.grid => {
                self.grid = *grid;
                prefs.set_default_grid(*grid);
            }
            Change::SnapOn(on) if *on != self.snap_on => {
                self.snap_on = *on;
                prefs.set_default_snap_on(*on);
            }
            Change::RemoveFavorite(ix) if *ix < self.favorites.len() => {
                self.favorites.remove(*ix);
                prefs.set_favorites(&self.favorites);
            }
            Change::AudioLog(minutes)
                if *minutes != self.audio_log && AUDIO_LOG_CHOICES.contains(minutes) =>
            {
                self.audio_log = *minutes;
                prefs.set_audio_log_minutes(*minutes);
            }
            Change::AddPluginDir(dir) if dir.is_absolute() && !self.plugin_dirs.contains(dir) => {
                self.plugin_dirs.push(dir.clone());
                prefs.set_plugin_dirs(&self.plugin_dirs);
            }
            Change::RemovePluginDir(ix) if *ix < self.plugin_dirs.len() => {
                self.plugin_dirs.remove(*ix);
                prefs.set_plugin_dirs(&self.plugin_dirs);
            }
            _ => return false,
        }
        true
    }

    /// Das Raster, mit dem eine Sitzung beginnt: das Standard Raster oder `Off` bei
    /// ausgeschaltetem Einrasten.
    pub fn startup_snap(&self) -> Snap {
        if self.snap_on { self.grid } else { Snap::Off }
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
    match mode {
        ThemeMode::Dark => "Dunkel",
        ThemeMode::Light => "Hell",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::MemoryPreferences;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn load_reads_the_defaults_of_an_empty_store() {
        let s = Settings::load(&MemoryPreferences::default());
        assert_eq!(s.theme, ThemeMode::Dark);
        assert!(s.auto_bpm && s.snap_on && s.warp_import);
        assert_eq!(s.grid, Snap::DEFAULT);
        assert_eq!(s.bpm_answer, None);
        assert!(s.favorites.is_empty());
    }

    #[test]
    fn every_change_lands_in_the_model_and_in_the_store() {
        let prefs = MemoryPreferences::default();
        prefs.set_favorites(&[p("/a"), p("/b"), p("/c")]);
        let mut s = Settings::load(&prefs);
        assert!(s.apply(&Change::Theme(ThemeMode::Light), &prefs));
        assert!(s.apply(&Change::AutoBpm(false), &prefs));
        assert!(s.apply(&Change::WarpImport(false), &prefs));
        assert!(s.apply(&Change::Grid(Snap::Beat), &prefs));
        assert!(s.apply(&Change::SnapOn(false), &prefs));
        assert!(s.apply(&Change::BpmAnswer(Some(BpmAnswer::Skip)), &prefs));
        assert!(s.apply(&Change::RemoveFavorite(1), &prefs));
        assert_eq!(s, Settings::load(&prefs));
        assert_eq!(s.theme, ThemeMode::Light);
        assert!(!s.auto_bpm && !s.snap_on && !s.warp_import);
        assert_eq!(s.grid, Snap::Beat);
        assert_eq!(s.bpm_answer, Some(BpmAnswer::Skip));
        assert_eq!(prefs.favorites(), [p("/a"), p("/c")]);
    }

    #[test]
    fn the_audio_log_is_off_by_default_and_only_takes_listed_lengths() {
        let prefs = MemoryPreferences::default();
        let mut s = Settings::load(&prefs);
        assert_eq!(s.audio_log, 0);
        assert!(s.apply(&Change::AudioLog(5), &prefs));
        assert_eq!(prefs.audio_log_minutes(), 5);
        assert!(!s.apply(&Change::AudioLog(5), &prefs));
        assert!(!s.apply(&Change::AudioLog(7), &prefs));
        assert_eq!(s.audio_log, 5);
        assert!(s.apply(&Change::AudioLog(0), &prefs));
        assert_eq!(prefs.audio_log_minutes(), 0);
        assert_eq!(audio_log_label(0), "Aus");
        assert_eq!(audio_log_label(5), "5 min");
    }

    #[cfg(unix)]
    #[test]
    fn plugin_dirs_are_added_removed_and_stored() {
        let prefs = MemoryPreferences::default();
        let mut s = Settings::load(&prefs);
        assert!(s.plugin_dirs.is_empty());
        assert!(s.apply(&Change::AddPluginDir(p("/opt/a")), &prefs));
        assert!(s.apply(&Change::AddPluginDir(p("/opt/b")), &prefs));
        assert_eq!(prefs.plugin_dirs(), [p("/opt/a"), p("/opt/b")]);
        assert!(!s.apply(&Change::AddPluginDir(p("/opt/a")), &prefs));
        assert!(!s.apply(&Change::AddPluginDir(p("relativ")), &prefs));
        assert!(!s.apply(&Change::RemovePluginDir(2), &prefs));
        assert!(s.apply(&Change::RemovePluginDir(0), &prefs));
        assert_eq!(s.plugin_dirs, [p("/opt/b")]);
        assert_eq!(s, Settings::load(&prefs));
    }

    #[test]
    fn the_answer_can_be_reset_to_ask_every_time() {
        let prefs = MemoryPreferences::default();
        prefs.set_bpm_answer(Some(BpmAnswer::Detect));
        let mut s = Settings::load(&prefs);
        assert!(s.apply(&Change::BpmAnswer(None), &prefs));
        assert_eq!(s.bpm_answer, None);
        assert_eq!(prefs.bpm_answer(), None);
    }

    #[test]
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
    fn the_answer_choices_cover_every_state_once() {
        let choices = bpm_answer_choices();
        let answers: Vec<_> = choices.iter().map(|c| c.0).collect();
        assert!(answers.contains(&None));
        assert!(answers.contains(&Some(BpmAnswer::Detect)));
        assert!(answers.contains(&Some(BpmAnswer::Skip)));
        assert_eq!(choices[2].1, "Jedes Mal fragen");
    }

    #[test]
    fn theme_labels_are_german() {
        assert_eq!(theme_label(ThemeMode::Light), "Hell");
        assert_eq!(theme_label(ThemeMode::Dark), "Dunkel");
    }
}
