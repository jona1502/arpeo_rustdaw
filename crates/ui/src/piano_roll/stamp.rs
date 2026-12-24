//! Akkord Stempel der Piano Roll, rein und ohne gpui. Die Akkorde kommen aus
//! `rustdaw_analysis::theory` (ADR 0034): alle 30 Akkordarten und die leitereigenen Akkorde der
//! Skala der Hervorhebung.

use rustdaw_analysis::theory::{ChordQuality, PitchClass, diatonic_chords};

use super::lock::theory_scale;
use super::scale::ScaleSetting;

/// Was der Doppelklick ins Raster setzt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stamp {
    /// Stempel aus, ein Doppelklick setzt eine einzelne Note.
    #[default]
    Off,
    /// Der leitereigene Dreiklang auf der angeklickten Stufe der Skala.
    Diatonic,
    /// Der leitereigene Vierklang (Septakkord) auf der angeklickten Stufe der Skala.
    DiatonicSeventh,
    /// Eine feste Akkordart auf dem angeklickten Ton.
    Quality(ChordQuality),
}

impl Stamp {
    /// Alle Stempel in der Reihenfolge des Weiterschaltens: aus, leitereigen, dann alle Arten.
    pub fn all() -> Vec<Stamp> {
        [Stamp::Off, Stamp::Diatonic, Stamp::DiatonicSeventh]
            .into_iter()
            .chain(ChordQuality::ALL.into_iter().map(Stamp::Quality))
            .collect()
    }

    /// Name für den Knopf.
    pub fn label(self) -> &'static str {
        match self {
            Stamp::Off => "Aus",
            Stamp::Diatonic => "Leitereigen",
            Stamp::DiatonicSeventh => "Leitereigen 7",
            Stamp::Quality(q) => quality_label(q),
        }
    }

    /// Der nächste Stempel der Liste, nach dem letzten wieder der erste.
    pub fn next(self) -> Stamp {
        self.step(1)
    }

    /// Der vorige Stempel der Liste, vor dem ersten der letzte.
    pub fn prev(self) -> Stamp {
        self.step(-1)
    }

    fn step(self, by: isize) -> Stamp {
        let all = Self::all();
        let len = isize::try_from(all.len()).unwrap_or(1).max(1);
        let at = all.iter().position(|s| *s == self).unwrap_or(0);
        let next = (isize::try_from(at).unwrap_or(0) + by).rem_euclid(len);
        all.get(usize::try_from(next).unwrap_or(0))
            .copied()
            .unwrap_or(self)
    }

    /// Halbtonabstände der Akkordtöne zum angeklickten Ton `root`, aufsteigend, beginnend mit 0.
    /// Leer bei [`Stamp::Off`]. Die leitereigenen Stempel richten sich nach `scale`: liegt `root`
    /// nicht in der Skala, hat die Skala keine sieben Töne oder gibt die Stufe keine bekannte
    /// Akkordart, bleibt nur der Ton selbst (`[0]`).
    pub fn intervals(self, root: u8, scale: ScaleSetting) -> Vec<u8> {
        let sevenths = match self {
            Stamp::Off => return Vec::new(),
            Stamp::Quality(q) => return q.intervals().to_vec(),
            Stamp::Diatonic => false,
            Stamp::DiatonicSeventh => true,
        };
        let theory = theory_scale(scale);
        theory
            .degree_of(PitchClass::from_note(root))
            .and_then(|degree| {
                let chords = diatonic_chords(theory, sevenths)?;
                chords.get(degree)?.quality
            })
            .map_or_else(|| vec![0], |q| q.intervals().to_vec())
    }
}

/// Name einer Akkordart für den Knopf.
fn quality_label(quality: ChordQuality) -> &'static str {
    match quality {
        ChordQuality::Major => "Major",
        ChordQuality::Minor => "Minor",
        ChordQuality::Diminished => "Diminished",
        ChordQuality::Augmented => "Augmented",
        ChordQuality::Sus2 => "Sus2",
        ChordQuality::Sus4 => "Sus4",
        ChordQuality::Power => "Power 5",
        ChordQuality::Dominant7 => "Dominant7",
        ChordQuality::Major7 => "Major7",
        ChordQuality::Minor7 => "Minor7",
        ChordQuality::MinorMajor7 => "Minor Major7",
        ChordQuality::Diminished7 => "Diminished7",
        ChordQuality::HalfDiminished7 => "Half Diminished7",
        ChordQuality::Augmented7 => "Augmented7",
        ChordQuality::Dominant7Sus4 => "7sus4",
        ChordQuality::Major6 => "Major6",
        ChordQuality::Minor6 => "Minor6",
        ChordQuality::Add9 => "add9",
        ChordQuality::MinorAdd9 => "Minor add9",
        ChordQuality::SixNine => "6/9",
        ChordQuality::Dominant9 => "9",
        ChordQuality::Major9 => "Major9",
        ChordQuality::Minor9 => "Minor9",
        ChordQuality::Dominant7Flat9 => "7b9",
        ChordQuality::Dominant7Sharp9 => "7#9",
        ChordQuality::Dominant11 => "11",
        ChordQuality::Minor11 => "Minor11",
        ChordQuality::Dominant13 => "13",
        ChordQuality::Major13 => "Major13",
        ChordQuality::Minor13 => "Minor13",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::piano_roll::scale::Scale;

    fn setting(root: u8, scale: Scale) -> ScaleSetting {
        ScaleSetting { root, scale }
    }

    #[test]
    fn off_is_the_default_and_has_no_intervals() {
        assert_eq!(Stamp::default(), Stamp::Off);
        assert!(Stamp::Off.intervals(60, ScaleSetting::default()).is_empty());
        assert_eq!(Stamp::Off.label(), "Aus");
    }

    #[test]
    fn the_list_has_off_two_diatonic_and_every_quality() {
        let all = Stamp::all();
        assert_eq!(all.len(), 3 + ChordQuality::ALL.len());
        assert_eq!(all.first(), Some(&Stamp::Off));
        assert_eq!(all.get(1), Some(&Stamp::Diatonic));
        assert_eq!(all.get(2), Some(&Stamp::DiatonicSeventh));
        assert!(all.contains(&Stamp::Quality(ChordQuality::Dominant13)));
    }

    #[test]
    fn fixed_qualities_use_the_theory_intervals_for_the_old_and_new_types() {
        let none = ScaleSetting::default();
        let iv = |q| Stamp::Quality(q).intervals(60, none);
        assert_eq!(iv(ChordQuality::Major), vec![0, 4, 7]);
        assert_eq!(iv(ChordQuality::Minor7), vec![0, 3, 7, 10]);
        assert_eq!(iv(ChordQuality::Dominant7), vec![0, 4, 7, 10]);
        assert_eq!(iv(ChordQuality::Power), vec![0, 7]);
        assert_eq!(iv(ChordQuality::Minor9), vec![0, 2, 3, 7, 10]);
        assert_eq!(iv(ChordQuality::Major13), vec![0, 2, 4, 7, 9, 11]);
    }

    #[test]
    fn next_and_prev_walk_the_whole_list_and_wrap() {
        let mut s = Stamp::Off;
        let mut seen = Vec::new();
        for _ in 0..Stamp::all().len() {
            seen.push(s);
            s = s.next();
        }
        assert_eq!(seen, Stamp::all());
        assert_eq!(s, Stamp::Off);
        assert_eq!(Stamp::Off.prev(), Stamp::Quality(ChordQuality::Minor13));
        assert_eq!(Stamp::Diatonic.prev(), Stamp::Off);
        for s in Stamp::all() {
            assert_eq!(s.next().prev(), s);
        }
    }

    #[test]
    fn labels_are_distinct_and_not_empty() {
        let labels: Vec<&str> = Stamp::all().iter().map(|s| s.label()).collect();
        assert!(labels.iter().all(|l| !l.is_empty()));
        let mut sorted = labels.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), labels.len());
    }

    #[test]
    fn the_diatonic_stamp_builds_the_chord_of_the_clicked_degree() {
        let c_major = setting(0, Scale::Major);
        // C Dur: I Dur, ii Moll, vii Vermindert.
        assert_eq!(Stamp::Diatonic.intervals(60, c_major), vec![0, 4, 7]);
        assert_eq!(Stamp::Diatonic.intervals(62, c_major), vec![0, 3, 7]);
        assert_eq!(Stamp::Diatonic.intervals(71, c_major), vec![0, 3, 6]);
        // Septakkorde: Imaj7, V7.
        assert_eq!(
            Stamp::DiatonicSeventh.intervals(60, c_major),
            vec![0, 4, 7, 11]
        );
        assert_eq!(
            Stamp::DiatonicSeventh.intervals(67, c_major),
            vec![0, 4, 7, 10]
        );
        // Die Oktave spielt keine Rolle.
        assert_eq!(Stamp::Diatonic.intervals(36, c_major), vec![0, 4, 7]);
    }

    #[test]
    fn the_diatonic_stamp_follows_the_root_and_the_scale() {
        // A Moll: i Moll, III Dur.
        let a_minor = setting(9, Scale::Minor);
        assert_eq!(Stamp::Diatonic.intervals(69, a_minor), vec![0, 3, 7]);
        assert_eq!(Stamp::Diatonic.intervals(72, a_minor), vec![0, 4, 7]);
    }

    #[test]
    fn the_diatonic_stamp_falls_back_to_a_single_note() {
        let c_major = setting(0, Scale::Major);
        // Cis liegt nicht in C Dur.
        assert_eq!(Stamp::Diatonic.intervals(61, c_major), vec![0]);
        // Chromatisch und Pentatonik haben keine sieben Stufen.
        assert_eq!(
            Stamp::Diatonic.intervals(60, ScaleSetting::default()),
            vec![0]
        );
        assert_eq!(
            Stamp::DiatonicSeventh.intervals(60, setting(0, Scale::PentatonicMajor)),
            vec![0]
        );
    }
}
