//! Die Seiten des Hauptbereichs (Song und Beat) und ihre Umschaltlogik ohne gpui.

pub mod beat;
pub mod song;
pub mod switcher;

/// Eine Seite des Hauptbereichs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Page {
    /// Arrangement entlang der Zeit, die Startseite.
    #[default]
    Song,
    /// Step Grid.
    Beat,
}

impl Page {
    /// Alle Seiten in der Reihenfolge der Segmente im Umschalter.
    pub const ALL: [Page; 2] = [Page::Song, Page::Beat];

    /// Die jeweils andere Seite.
    pub const fn toggled(self) -> Self {
        match self {
            Self::Song => Self::Beat,
            Self::Beat => Self::Song,
        }
    }

    /// Anzeigename im Umschalter.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Song => "SONG",
            Self::Beat => "BEAT",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_page_is_song() {
        assert_eq!(Page::default(), Page::Song);
    }

    #[test]
    fn toggled_switches_and_is_an_involution() {
        assert_eq!(Page::Song.toggled(), Page::Beat);
        assert_eq!(Page::Beat.toggled(), Page::Song);
        for page in Page::ALL {
            assert_eq!(page.toggled().toggled(), page);
        }
    }

    #[test]
    fn labels_are_upper_case_names() {
        assert_eq!(Page::Song.label(), "SONG");
        assert_eq!(Page::Beat.label(), "BEAT");
    }

    #[test]
    fn all_lists_every_page_once_song_first() {
        assert_eq!(Page::ALL, [Page::Song, Page::Beat]);
    }
}
