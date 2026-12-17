//! Tonklassen, Tonklassen Mengen und Intervalle.

use std::fmt;

const SHARP: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
const FLAT: [&str; 12] = [
    "C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B",
];

/// Ton ohne Oktave, 0 (C) bis 11 (H).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PitchClass(u8);

impl PitchClass {
    pub const C: Self = Self(0);
    pub const D: Self = Self(2);
    pub const E: Self = Self(4);
    pub const F: Self = Self(5);
    pub const G: Self = Self(7);
    pub const A: Self = Self(9);
    pub const B: Self = Self(11);

    /// Tonklasse einer beliebigen Zahl, modulo 12.
    pub const fn new(value: u8) -> Self {
        Self(value % 12)
    }

    /// Tonklasse einer MIDI Note.
    pub const fn from_note(note: u8) -> Self {
        Self(note % 12)
    }

    pub const fn value(self) -> u8 {
        self.0
    }

    /// Um Halbtöne nach oben verschoben (modulo 12).
    pub const fn add(self, semitones: u8) -> Self {
        Self((self.0 + semitones % 12) % 12)
    }

    /// Aufwärts Abstand zu `other` in Halbtönen, 0 bis 11.
    pub const fn up_to(self, other: Self) -> u8 {
        (other.0 + 12 - self.0) % 12
    }

    /// Name mit Kreuzen oder Been.
    pub const fn name(self, flats: bool) -> &'static str {
        if flats {
            FLAT[self.0 as usize]
        } else {
            SHARP[self.0 as usize]
        }
    }
}

impl fmt::Display for PitchClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name(false))
    }
}

/// Menge von Tonklassen als Bitmaske (Bit 0 ist C).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct PcSet(u16);

impl PcSet {
    pub const EMPTY: Self = Self(0);

    /// Menge aus Halbton Abständen, jeweils modulo 12.
    pub const fn from_semitones(semitones: &[u8]) -> Self {
        let mut mask = 0u16;
        let mut i = 0;
        while i < semitones.len() {
            mask |= 1 << (semitones[i] % 12);
            i += 1;
        }
        Self(mask)
    }

    /// Menge der Tonklassen von MIDI Noten.
    pub fn from_notes(notes: &[u8]) -> Self {
        notes
            .iter()
            .fold(Self::EMPTY, |set, &n| set.with(PitchClass::from_note(n)))
    }

    pub const fn bits(self) -> u16 {
        self.0
    }

    pub const fn with(self, pc: PitchClass) -> Self {
        Self(self.0 | 1 << pc.0)
    }

    pub const fn contains(self, pc: PitchClass) -> bool {
        self.0 >> pc.0 & 1 == 1
    }

    pub const fn len(self) -> u32 {
        self.0.count_ones()
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Um Halbtöne nach oben verschoben.
    pub const fn transpose(self, semitones: u8) -> Self {
        let s = (semitones % 12) as u32;
        let m = self.0 as u32;
        Self((((m << s) | (m >> (12 - s))) & 0xFFF) as u16)
    }

    /// Die Töne aufsteigend ab C.
    pub fn iter(self) -> impl Iterator<Item = PitchClass> {
        (0..12u8)
            .map(PitchClass)
            .filter(move |&pc| self.contains(pc))
    }
}

/// Deutscher Name des Intervalls in Halbtönen (0 bis 12, darüber modulo mit Oktave).
pub const fn interval_name(semitones: u8) -> &'static str {
    match semitones {
        0 => "Prime",
        1 => "kleine Sekunde",
        2 => "große Sekunde",
        3 => "kleine Terz",
        4 => "große Terz",
        5 => "Quarte",
        6 => "Tritonus",
        7 => "Quinte",
        8 => "kleine Sexte",
        9 => "große Sexte",
        10 => "kleine Septime",
        11 => "große Septime",
        12 => "Oktave",
        _ => interval_name(semitones % 12),
    }
}
