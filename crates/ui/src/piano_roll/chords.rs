//! Akkordtypen für den Akkord Stempel der Piano Roll, rein und ohne gpui.

/// Ein Akkordtyp als Abstände zum Grundton.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Chord {
    /// Stempel aus, ein Doppelklick setzt eine einzelne Note.
    #[default]
    Off,
    /// Dur Dreiklang.
    Major,
    /// Moll Dreiklang.
    Minor,
    /// Verminderter Dreiklang.
    Diminished,
    /// Übermäßiger Dreiklang.
    Augmented,
    /// Sus2.
    Sus2,
    /// Sus4.
    Sus4,
    /// Dur Septakkord (große Septime).
    Major7,
    /// Moll Septakkord.
    Minor7,
    /// Dominantseptakkord.
    Dominant7,
}

impl Chord {
    /// Alle Typen in der Reihenfolge des Weiterschaltens.
    pub const ALL: [Chord; 10] = [
        Chord::Off,
        Chord::Major,
        Chord::Minor,
        Chord::Diminished,
        Chord::Augmented,
        Chord::Sus2,
        Chord::Sus4,
        Chord::Major7,
        Chord::Minor7,
        Chord::Dominant7,
    ];

    /// Deutscher Name für den Knopf.
    pub fn label(self) -> &'static str {
        ""
    }

    /// Halbtonabstände der Akkordtöne zum Grundton, aufsteigend, beginnend mit 0.
    /// Leer bei [`Chord::Off`].
    pub fn intervals(self) -> &'static [u8] {
        &[0]
    }

    /// Der nächste Typ der Liste, nach dem letzten wieder der erste.
    pub fn next(self) -> Chord {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "implemented in next commit"]
    fn off_has_no_intervals_and_is_the_default() {
        assert_eq!(Chord::default(), Chord::Off);
        assert!(Chord::Off.intervals().is_empty());
        assert_eq!(Chord::Off.label(), "Aus");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn triads_and_sevenths_have_the_textbook_intervals() {
        assert_eq!(Chord::Major.intervals(), &[0, 4, 7]);
        assert_eq!(Chord::Minor.intervals(), &[0, 3, 7]);
        assert_eq!(Chord::Diminished.intervals(), &[0, 3, 6]);
        assert_eq!(Chord::Augmented.intervals(), &[0, 4, 8]);
        assert_eq!(Chord::Sus2.intervals(), &[0, 2, 7]);
        assert_eq!(Chord::Sus4.intervals(), &[0, 5, 7]);
        assert_eq!(Chord::Major7.intervals(), &[0, 4, 7, 11]);
        assert_eq!(Chord::Minor7.intervals(), &[0, 3, 7, 10]);
        assert_eq!(Chord::Dominant7.intervals(), &[0, 4, 7, 10]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn next_visits_every_type_once_and_wraps() {
        let mut c = Chord::Off;
        let mut seen = Vec::new();
        for _ in 0..Chord::ALL.len() {
            seen.push(c);
            c = c.next();
        }
        assert_eq!(seen, Chord::ALL.to_vec());
        assert_eq!(c, Chord::Off);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn labels_are_distinct_and_not_empty() {
        let labels: Vec<&str> = Chord::ALL.iter().map(|c| c.label()).collect();
        assert!(labels.iter().all(|l| !l.is_empty()));
        let mut sorted = labels.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), labels.len());
    }
}
