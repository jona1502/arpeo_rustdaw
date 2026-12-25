//! Namen für erkannte Akkorde und Tonarten, mit der Schreibweise der Tonart.
//!
//! Die Erkennung in [`crate::chords`] kennt nur Tonklassen. Hier entsteht der Text für die
//! Oberfläche über das Theorie Modul: Die Tonart bestimmt, ob Kreuze oder Been geschrieben
//! werden (F Dur: "Bb", G Dur: "F#"). Ohne Tonart gelten Kreuze.

use crate::chords::{Chord, Key, Mode, Quality};
use crate::theory::{self, PitchClass, Scale, ScaleKind};

/// Die Skala der Tonart, aus der die Vorzeichen stammen.
fn scale_of(key: Key) -> Scale {
    let kind = match key.mode {
        Mode::Major => ScaleKind::Major,
        Mode::Minor => ScaleKind::NaturalMinor,
    };
    Scale::new(PitchClass::new(key.tonic), kind)
}

/// Die Akkordart der Erkennung als Art des Theorie Moduls.
fn quality_of(quality: Quality) -> theory::ChordQuality {
    match quality {
        Quality::Major => theory::ChordQuality::Major,
        Quality::Minor => theory::ChordQuality::Minor,
        Quality::Dominant7 => theory::ChordQuality::Dominant7,
        Quality::Major7 => theory::ChordQuality::Major7,
        Quality::Minor7 => theory::ChordQuality::Minor7,
        Quality::Diminished => theory::ChordQuality::Diminished,
        Quality::Augmented => theory::ChordQuality::Augmented,
        Quality::Sus2 => theory::ChordQuality::Sus2,
        Quality::Sus4 => theory::ChordQuality::Sus4,
    }
}

/// Ob die Tonart mit Been geschrieben wird. Ohne Tonart nie.
fn flats(key: Option<Key>) -> bool {
    key.is_some_and(|k| scale_of(k).prefers_flats())
}

/// Name eines Akkords wie "Cmaj7" oder "Bb", in der Schreibweise von `key`. Ein Grundton über
/// 11 wird auf eine Oktave gefaltet.
pub fn chord_label(chord: Chord, key: Option<Key>) -> String {
    theory::Chord::new(PitchClass::new(chord.root), quality_of(chord.quality)).name(flats(key))
}

/// Name der Tonart wie "C Major" oder "A Minor".
pub fn key_label(key: Key) -> String {
    let root = PitchClass::new(key.tonic).name(flats(Some(key)));
    let mode = match key.mode {
        Mode::Major => "Major",
        Mode::Minor => "Minor",
    };
    format!("{root} {mode}")
}
