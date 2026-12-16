//! Speicher für Einstellungen der Oberfläche ohne gpui: das Trait [`Preferences`] und sein
//! Arbeitsspeicher Ersatz.
//!
//! Wo die Einstellungen liegen, weiß `ui` nicht (kein Dateizugriff, siehe TECHSTACK): die app setzt
//! das Trait mit einer Datei um, so wie `AudioProbe` beim Audio Import.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use crate::bpm_ask::BpmAnswer;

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
