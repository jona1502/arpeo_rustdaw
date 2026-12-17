//! Leitereigene Akkorde einer Tonart und einfache Stimmführung.

use super::chord::{Chord, ChordNotes, ChordQuality};
use super::pitch::{PcSet, PitchClass};
use super::scale::Scale;
use std::fmt;

/// Leitereigener Akkord auf einer Stufe einer siebenstufigen Skala.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiatonicChord {
    /// Stufe, 0 bis 6.
    pub degree: usize,
    pub root: PitchClass,
    /// `None`, wenn die geschichteten Terzen keine bekannte Akkordart ergeben.
    pub quality: Option<ChordQuality>,
}

impl DiatonicChord {
    /// Der Akkord, wenn seine Art bekannt ist.
    pub fn chord(self) -> Option<Chord> {
        self.quality.map(|q| Chord::new(self.root, q))
    }
}

/// Stufenzahl wie "I", "ii", "vii°", "V7", "IVmaj7", "iiø7". Die Zahl zählt die Stufe der
/// Skala selbst (in Moll ist die Mediante "III"), ohne Vorzeichen vor der Zahl.
impl fmt::Display for DiatonicChord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const UPPER: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];
        const LOWER: [&str; 7] = ["i", "ii", "iii", "iv", "v", "vi", "vii"];
        let Some(q) = self.quality else {
            return write!(f, "{}?", UPPER[self.degree % 7]);
        };
        let table = if q.has_minor_third() { &LOWER } else { &UPPER };
        let suffix = match q {
            ChordQuality::Major | ChordQuality::Minor => "",
            ChordQuality::Diminished => "°",
            ChordQuality::Augmented => "+",
            ChordQuality::Dominant7 | ChordQuality::Minor7 => "7",
            ChordQuality::Major7 => "maj7",
            ChordQuality::MinorMajor7 => "M7",
            ChordQuality::Diminished7 => "°7",
            ChordQuality::HalfDiminished7 => "ø7",
            ChordQuality::Augmented7 => "+7",
            other => other.symbol(),
        };
        write!(f, "{}{}", table[self.degree % 7], suffix)
    }
}

/// Die sieben leitereigenen Akkorde, als Dreiklänge oder (`sevenths`) Vierklänge, durch
/// Schichten von Terzen auf den Skalenstufen. `None` für Skalen ohne genau sieben Töne.
pub fn diatonic_chords(scale: Scale, sevenths: bool) -> Option<[DiatonicChord; 7]> {
    if scale.kind.len() != 7 {
        return None;
    }
    let steps: &[usize] = if sevenths { &[0, 2, 4, 6] } else { &[0, 2, 4] };
    Some(std::array::from_fn(|degree| {
        let root = scale.degree(degree);
        let rel = steps.iter().fold(PcSet::EMPTY, |set, &s| {
            set.with(PitchClass::new(root.up_to(scale.degree(degree + s))))
        });
        DiatonicChord {
            degree,
            root,
            quality: ChordQuality::from_pcs(rel),
        }
    }))
}

/// Wählt Umkehrung und Oktave von `chord`, die sich von `prev` (MIDI Noten des vorigen
/// Akkords) am wenigsten entfernen: Jeder neue Ton wird mit seinem nächsten alten Ton
/// verglichen und umgekehrt, die Abstände werden summiert. Gemeinsame Töne kosten nichts und
/// bleiben liegen. Bei Gleichstand gewinnt der kleinere Schwerpunkt Abstand, dann die tiefere
/// Lage. Ohne `prev` wird die Lage um die Mitte von 48 bis 79 gewählt.
pub fn nearest_voicing(prev: &[u8], chord: Chord) -> ChordNotes {
    if prev.is_empty() {
        return chord
            .voice_in_range(48, 79)
            .unwrap_or_else(|| chord.notes(60));
    }
    let centroid = |n: &[u8]| n.iter().map(|&x| x as i32).sum::<i32>() * 100 / n.len() as i32;
    let prev_centroid = centroid(prev);
    let dist = |a: &[u8], b: &[u8]| -> i32 {
        a.iter()
            .map(|&x| {
                b.iter()
                    .map(|&y| (x as i32 - y as i32).abs())
                    .min()
                    .unwrap_or(0)
            })
            .sum()
    };
    let size = chord.quality.intervals().len();
    let expected = size + usize::from(chord.bass.is_some());
    let mut best: Option<((i32, i32, u8), ChordNotes)> = None;
    for base in (0..=127u8).filter(|&b| PitchClass::from_note(b) == chord.root) {
        for inv in 0..size {
            let plain = Chord {
                bass: None,
                ..chord
            }
            .inversion(base, inv);
            let notes = match chord.bass {
                Some(bass) => match super::chord::prepend_bass(&plain, bass) {
                    Some(n) => n,
                    None => continue,
                },
                None => plain,
            };
            if notes.len() != expected {
                continue;
            }
            let cost = dist(&notes, prev) + dist(prev, &notes);
            let key = (cost, (centroid(&notes) - prev_centroid).abs(), notes[0]);
            if best.is_none_or(|(k, _)| key < k) {
                best = Some((key, notes));
            }
        }
    }
    best.map_or_else(|| chord.notes(60), |(_, n)| n)
}
