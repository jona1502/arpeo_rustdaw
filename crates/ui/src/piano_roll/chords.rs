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
        match self {
            Chord::Off => "Aus",
            Chord::Major => "Dur",
            Chord::Minor => "Moll",
            Chord::Diminished => "Vermindert",
            Chord::Augmented => "Übermäßig",
            Chord::Sus2 => "Sus2",
            Chord::Sus4 => "Sus4",
            Chord::Major7 => "Dur7",
            Chord::Minor7 => "Moll7",
            Chord::Dominant7 => "Dominant7",
        }
    }

    /// Halbtonabstände der Akkordtöne zum Grundton, aufsteigend, beginnend mit 0.
    /// Leer bei [`Chord::Off`].
    pub fn intervals(self) -> &'static [u8] {
        match self {
            Chord::Off => &[],
            Chord::Major => &[0, 4, 7],
            Chord::Minor => &[0, 3, 7],
            Chord::Diminished => &[0, 3, 6],
            Chord::Augmented => &[0, 4, 8],
            Chord::Sus2 => &[0, 2, 7],
            Chord::Sus4 => &[0, 5, 7],
            Chord::Major7 => &[0, 4, 7, 11],
            Chord::Minor7 => &[0, 3, 7, 10],
            Chord::Dominant7 => &[0, 4, 7, 10],
        }
    }

    /// Der nächste Typ der Liste, nach dem letzten wieder der erste.
    pub fn next(self) -> Chord {
        let all = Self::ALL;
        let i = all.iter().position(|c| *c == self).unwrap_or(0);
        all.get((i + 1) % all.len()).copied().unwrap_or(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_has_no_intervals_and_is_the_default() {
        assert_eq!(Chord::default(), Chord::Off);
        assert!(Chord::Off.intervals().is_empty());
        assert_eq!(Chord::Off.label(), "Aus");
    }

    #[test]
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
    fn labels_are_distinct_and_not_empty() {
        let labels: Vec<&str> = Chord::ALL.iter().map(|c| c.label()).collect();
        assert!(labels.iter().all(|l| !l.is_empty()));
        let mut sorted = labels.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), labels.len());
    }
}
