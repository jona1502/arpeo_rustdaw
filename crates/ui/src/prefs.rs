//! Speicher für Einstellungen der Oberfläche ohne gpui: das Trait [`Preferences`] und sein
//! Arbeitsspeicher Ersatz.
//!
//! Wo die Einstellungen liegen, weiß `ui` nicht (kein Dateizugriff, siehe TECHSTACK): die app setzt
//! das Trait mit einer Datei um, so wie `AudioProbe` beim Audio Import.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use crate::bpm_ask::BpmAnswer;
use crate::theme::ThemeMode;
use crate::timeline::viewport::Snap;

/// Speicher für Einstellungen der Oberfläche. Die app setzt ihn mit einer Datei um. Der Aufruf
/// läuft im Oberflächen Thread und darf kurz blockieren, nie im Audio Thread.
pub trait Preferences {
    /// Die gemerkte Antwort, `None` heißt: immer fragen.
    fn bpm_answer(&self) -> Option<BpmAnswer>;
    /// Merkt die Antwort oder vergisst sie mit `None`.
    fn set_bpm_answer(&self, answer: Option<BpmAnswer>);
    /// Die Favoriten des Browsers in ihrer Reihenfolge.
    fn favorites(&self) -> Vec<PathBuf>;
    /// Merkt die Favoriten, ersetzt die bisherigen.
    fn set_favorites(&self, favorites: &[PathBuf]);
    /// Das Theme beim Start, ohne Angabe das dunkle.
    fn theme_mode(&self) -> ThemeMode {
        ThemeMode::default()
    }
    /// Merkt das Theme.
    fn set_theme_mode(&self, _mode: ThemeMode) {}
    /// Auto BPM beim Start, ohne Angabe an.
    fn auto_bpm(&self) -> bool {
        true
    }
    /// Merkt, ob Auto BPM beim Start an ist.
    fn set_auto_bpm(&self, _on: bool) {}
    /// Das Standard Raster neuer Sitzungen, nie [`Snap::Off`], ohne Angabe [`Snap::DEFAULT`].
    fn default_grid(&self) -> Snap {
        Snap::DEFAULT
    }
    /// Merkt das Standard Raster. [`Snap::Off`] ist kein Raster und wird übergangen.
    fn set_default_grid(&self, _grid: Snap) {}
    /// Ob das Einrasten in neuen Sitzungen an ist, ohne Angabe an.
    fn default_snap_on(&self) -> bool {
        true
    }
    /// Merkt, ob das Einrasten in neuen Sitzungen an ist.
    fn set_default_snap_on(&self, _on: bool) {}
}

/// Speicher nur im Arbeitsspeicher: Vorgabe ohne app, Mock Engine und Tests.
#[derive(Debug, Default)]
pub struct MemoryPreferences {
    bpm: Cell<Option<BpmAnswer>>,
    favorites: RefCell<Vec<PathBuf>>,
}

impl Preferences for MemoryPreferences {
    fn bpm_answer(&self) -> Option<BpmAnswer> {
        self.bpm.get()
    }

    fn set_bpm_answer(&self, answer: Option<BpmAnswer>) {
        self.bpm.set(answer);
    }

    fn favorites(&self) -> Vec<PathBuf> {
        self.favorites.borrow().clone()
    }

    fn set_favorites(&self, favorites: &[PathBuf]) {
        *self.favorites.borrow_mut() = favorites.to_vec();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "implemented in next commit"]
    fn memory_preferences_start_with_the_defaults() {
        let prefs = MemoryPreferences::default();
        assert_eq!(prefs.theme_mode(), ThemeMode::Dark);
        assert!(prefs.auto_bpm());
        assert_eq!(prefs.default_grid(), Snap::DEFAULT);
        assert!(prefs.default_snap_on());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn memory_preferences_keep_every_setting_apart() {
        let prefs = MemoryPreferences::default();
        prefs.set_theme_mode(ThemeMode::Light);
        prefs.set_auto_bpm(false);
        prefs.set_default_grid(Snap::Triplet(8));
        prefs.set_default_snap_on(false);
        prefs.set_bpm_answer(Some(BpmAnswer::Detect));
        assert_eq!(prefs.theme_mode(), ThemeMode::Light);
        assert!(!prefs.auto_bpm());
        assert_eq!(prefs.default_grid(), Snap::Triplet(8));
        assert!(!prefs.default_snap_on());
        assert_eq!(prefs.bpm_answer(), Some(BpmAnswer::Detect));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn memory_preferences_ignore_snap_off_as_default_grid() {
        let prefs = MemoryPreferences::default();
        prefs.set_default_grid(Snap::Bar);
        prefs.set_default_grid(Snap::Off);
        assert_eq!(prefs.default_grid(), Snap::Bar);
    }

    #[test]
    fn memory_preferences_store_and_forget() {
        let prefs = MemoryPreferences::default();
        assert_eq!(prefs.bpm_answer(), None);
        prefs.set_bpm_answer(Some(BpmAnswer::Skip));
        assert_eq!(prefs.bpm_answer(), Some(BpmAnswer::Skip));
        prefs.set_bpm_answer(None);
        assert_eq!(prefs.bpm_answer(), None);
    }

    #[test]
    fn memory_preferences_keep_favorites_apart_from_the_answer() {
        let prefs = MemoryPreferences::default();
        assert!(prefs.favorites().is_empty());
        prefs.set_favorites(&[PathBuf::from("/a"), PathBuf::from("/b")]);
        prefs.set_bpm_answer(Some(BpmAnswer::Skip));
        assert_eq!(
            prefs.favorites(),
            [PathBuf::from("/a"), PathBuf::from("/b")]
        );
        prefs.set_favorites(&[]);
        assert_eq!(prefs.bpm_answer(), Some(BpmAnswer::Skip));
        assert!(prefs.favorites().is_empty());
    }
}
