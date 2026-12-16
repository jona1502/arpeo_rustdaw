//! Skalen für die Hervorhebung in der Piano Roll, rein und ohne gpui.
//!
//! Eine Einstellung besteht aus Grundton (0 = C bis 11 = H) und Skala. Die Ansicht dunkelt
//! Zeilen außerhalb der Skala ab und hebt den Grundton hervor, nur bei einer Skala ungleich
//! [`Scale::Chromatic`].

/// Anzahl der Halbtöne einer Oktave.
pub const OCTAVE: u8 = 12;

/// Eine Tonleiter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scale {
    /// Alle zwölf Töne, also keine Hervorhebung.
    #[default]
    Chromatic,
    /// Dur.
    Major,
    /// Natürliches Moll.
    Minor,
    /// Dorisch.
    Dorian,
    /// Mixolydisch.
    Mixolydian,
    /// Pentatonik Dur.
    PentatonicMajor,
    /// Pentatonik Moll.
    PentatonicMinor,
    /// Blues.
    Blues,
}

impl Scale {
    /// Alle Skalen in der Reihenfolge des Weiterschaltens.
    pub const ALL: [Scale; 8] = [
        Scale::Chromatic,
        Scale::Major,
        Scale::Minor,
        Scale::Dorian,
        Scale::Mixolydian,
        Scale::PentatonicMajor,
        Scale::PentatonicMinor,
        Scale::Blues,
    ];

    /// Deutscher Name für den Knopf.
    pub fn label(self) -> &'static str {
        match self {
            Scale::Chromatic => "Aus",
            Scale::Major => "Dur",
            Scale::Minor => "Moll",
            Scale::Dorian => "Dorisch",
            Scale::Mixolydian => "Mixolydisch",
            Scale::PentatonicMajor => "Pent. Dur",
            Scale::PentatonicMinor => "Pent. Moll",
            Scale::Blues => "Blues",
        }
    }

    /// Halbtonabstände der Skalentöne zum Grundton, aufsteigend, ab 0.
    pub fn intervals(self) -> &'static [u8] {
        match self {
            Scale::Chromatic => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
            Scale::Major => &[0, 2, 4, 5, 7, 9, 11],
            Scale::Minor => &[0, 2, 3, 5, 7, 8, 10],
            Scale::Dorian => &[0, 2, 3, 5, 7, 9, 10],
            Scale::Mixolydian => &[0, 2, 4, 5, 7, 9, 10],
            Scale::PentatonicMajor => &[0, 2, 4, 7, 9],
            Scale::PentatonicMinor => &[0, 3, 5, 7, 10],
            Scale::Blues => &[0, 3, 5, 6, 7, 10],
        }
    }

    /// Die nächste Skala der Liste, nach der letzten wieder die erste.
    pub fn next(self) -> Scale {
        let all = Self::ALL;
        let i = all.iter().position(|s| *s == self).unwrap_or(0);
        all.get((i + 1) % all.len()).copied().unwrap_or(self)
    }
}

/// Grundton und Skala.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScaleSetting {
    /// Grundton, 0 (C) bis 11 (H).
    pub root: u8,
    /// Die Skala.
    pub scale: Scale,
}

impl ScaleSetting {
    /// Ob die Ansicht etwas hervorhebt, also die Skala nicht chromatisch ist.
    pub fn highlights(self) -> bool {
        self.scale != Scale::Chromatic
    }

    /// Ob die Tonhöhe zur Skala gehört. Chromatisch enthält alles.
    pub fn in_scale(self, pitch: u8) -> bool {
        let degree = (pitch % OCTAVE + OCTAVE - self.root % OCTAVE) % OCTAVE;
        self.scale.intervals().contains(&degree)
    }

    /// Ob die Tonhöhe der Grundton ist, in jeder Oktave.
    pub fn is_root(self, pitch: u8) -> bool {
        pitch % OCTAVE == self.root % OCTAVE
    }

    /// Schaltet den Grundton einen Halbton weiter, nach H wieder C.
    pub fn next_root(self) -> Self {
        Self {
            root: (self.root + 1) % OCTAVE,
            ..self
        }
    }

    /// Schaltet zur nächsten Skala weiter.
    pub fn next_scale(self) -> Self {
        Self {
            scale: self.scale.next(),
            ..self
        }
    }

    /// Name des Grundtons ohne Oktave, zum Beispiel "C#".
    pub fn root_name(self) -> String {
        let name = super::notes::pitch_name(self.root % OCTAVE);
        name.trim_end_matches(|c: char| c == '-' || c.is_ascii_digit())
            .to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(root: u8, scale: Scale) -> ScaleSetting {
        ScaleSetting { root, scale }
    }

    #[test]
    fn default_is_chromatic_without_highlight() {
        let s = ScaleSetting::default();
        assert!(!s.highlights());
        assert!((0..=127).all(|p| s.in_scale(p)));
    }

    #[test]
    fn c_major_has_the_white_keys() {
        let s = setting(0, Scale::Major);
        let notes: Vec<u8> = (60..72).filter(|p| s.in_scale(*p)).collect();
        assert_eq!(notes, vec![60, 62, 64, 65, 67, 69, 71]);
    }

    #[test]
    fn the_root_moves_the_scale_and_wraps_around_the_octave() {
        let s = setting(9, Scale::Minor); // A Moll hat die weißen Tasten
        assert!(s.in_scale(60) && s.in_scale(69) && !s.in_scale(61));
        let s = setting(7, Scale::Major); // G Dur: Fis statt F
        assert!(s.in_scale(66) && !s.in_scale(65));
        assert!(s.in_scale(0) && s.in_scale(7));
    }

    #[test]
    fn every_scale_starts_at_zero_and_stays_inside_the_octave() {
        for scale in Scale::ALL {
            let iv = scale.intervals();
            assert_eq!(iv.first(), Some(&0), "{scale:?}");
            assert!(iv.windows(2).all(|w| w[0] < w[1]), "{scale:?}");
            assert!(iv.iter().all(|i| *i < OCTAVE), "{scale:?}");
        }
        assert_eq!(Scale::Chromatic.intervals().len(), 12);
        assert_eq!(Scale::PentatonicMinor.intervals(), &[0, 3, 5, 7, 10]);
        assert_eq!(Scale::Blues.intervals(), &[0, 3, 5, 6, 7, 10]);
    }

    #[test]
    fn root_rows_are_marked_in_every_octave() {
        let s = setting(2, Scale::Dorian);
        assert!(s.is_root(2) && s.is_root(62) && s.is_root(122));
        assert!(!s.is_root(63));
    }

    #[test]
    fn buttons_cycle_through_all_values() {
        let mut s = setting(11, Scale::Blues);
        s = s.next_root().next_scale();
        assert_eq!((s.root, s.scale), (0, Scale::Chromatic));
        let mut seen = Vec::new();
        let mut s = ScaleSetting::default();
        for _ in 0..Scale::ALL.len() {
            seen.push(s.scale);
            s = s.next_scale();
        }
        assert_eq!(seen, Scale::ALL.to_vec());
        assert_eq!(s.scale, Scale::Chromatic);
    }

    #[test]
    fn names_are_german_and_the_root_name_has_no_octave() {
        assert_eq!(setting(1, Scale::Major).root_name(), "C#");
        assert_eq!(Scale::Major.label(), "Dur");
        assert_eq!(Scale::Chromatic.label(), "Aus");
        assert!(Scale::ALL.iter().all(|s| !s.label().is_empty()));
    }
}
