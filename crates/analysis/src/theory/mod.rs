//! Musiktheorie ohne Audio: Tonklassen, Skalen, Akkorde und Stimmführung.
//!
//! Alles ist reine Rechnung auf MIDI Notennummern (0 bis 127, 60 ist C4) und Tonklassen
//! (0 bis 11, 0 ist C). Das Modul hat keine Abhängigkeiten und allokiert nur dort, wo Text
//! entsteht (`name`). Tonklassen Mengen sind Bitmasken, Akkordtöne liegen in festen Feldern.

pub mod chord;
pub mod harmony;
pub mod pitch;
pub mod scale;

pub use chord::{Chord, ChordNotes, ChordQuality, chord_from_notes};
pub use harmony::{DiatonicChord, diatonic_chords, nearest_voicing};
pub use pitch::{PcSet, PitchClass, interval_name};
pub use scale::{Scale, ScaleKind, SnapMode};
