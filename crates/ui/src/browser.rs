//! Browser in der linken Seitenleiste: Liste der abgelegten Audio Dateien.
//!
//! Die Dateien werden nur gelistet, nicht geladen, analysiert oder abgespielt.

use std::path::{Path, PathBuf};

/// Ergebnis eines Hinzufügens von Dateien zum Browser.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AddOutcome {
    /// Neu in die Liste aufgenommene Audio Dateien.
    pub added: usize,
    /// Audio Dateien, die schon in der Liste standen.
    pub duplicates: usize,
    /// Verworfene Dateien ohne Audio Endung.
    pub ignored: usize,
}

impl AddOutcome {
    /// Alle angenommenen Audio Dateien, neue wie doppelte.
    pub fn dropped(&self) -> usize {
        self.added + self.duplicates
    }
}

/// Zustand des Browsers ohne gpui.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BrowserState {
    files: Vec<PathBuf>,
}

impl BrowserState {
    /// Leerer Browser.
    pub fn new() -> Self {
        Self::default()
    }

    /// Die gelisteten Dateien in der Reihenfolge, in der sie hinzukamen.
    pub fn files(&self) -> &[PathBuf] {
        &self.files
    }

    /// Ob noch nichts abgelegt wurde.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Nimmt die Audio Dateien auf, übergeht Doppelte und zählt, was verworfen wurde.
    pub fn add(&mut self, _paths: &[PathBuf]) -> AddOutcome {
        AddOutcome::default()
    }

    /// Der Anzeigename eines Eintrags: nur der Dateiname.
    pub fn display_name(_path: &Path) -> String {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn starts_empty() {
        let b = BrowserState::new();
        assert!(b.is_empty());
        assert!(b.files().is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn add_keeps_audio_and_counts_the_rest() {
        let mut b = BrowserState::new();
        let out = b.add(&[p("/a/kick.wav"), p("/a/notes.txt"), p("/a/snare.FLAC")]);
        assert_eq!(
            out,
            AddOutcome {
                added: 2,
                duplicates: 0,
                ignored: 1
            }
        );
        assert_eq!(b.files(), [p("/a/kick.wav"), p("/a/snare.FLAC")]);
        assert!(!b.is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn duplicates_are_listed_once_and_counted() {
        let mut b = BrowserState::new();
        b.add(&[p("/a/kick.wav")]);
        let out = b.add(&[p("/a/kick.wav"), p("/a/hat.wav"), p("/a/hat.wav")]);
        assert_eq!(
            out,
            AddOutcome {
                added: 1,
                duplicates: 2,
                ignored: 0
            }
        );
        assert_eq!(b.files(), [p("/a/kick.wav"), p("/a/hat.wav")]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn order_is_the_order_of_arrival() {
        let mut b = BrowserState::new();
        b.add(&[p("/z.wav"), p("/a.wav")]);
        b.add(&[p("/m.wav")]);
        assert_eq!(b.files(), [p("/z.wav"), p("/a.wav"), p("/m.wav")]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn only_non_audio_leaves_the_list_empty() {
        let mut b = BrowserState::new();
        let out = b.add(&[p("/a.txt"), p("/b")]);
        assert_eq!(out.ignored, 2);
        assert_eq!(out.dropped(), 0);
        assert!(b.is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn dropped_counts_new_and_duplicate_files() {
        let out = AddOutcome {
            added: 1,
            duplicates: 2,
            ignored: 4,
        };
        assert_eq!(out.dropped(), 3);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn display_name_is_the_file_name_only() {
        assert_eq!(
            BrowserState::display_name(Path::new("/a/b/kick.wav")),
            "kick.wav"
        );
        assert_eq!(
            BrowserState::display_name(Path::new("kick.wav")),
            "kick.wav"
        );
    }
}
