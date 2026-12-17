//! Skalen und Modi: Zugehörigkeit und Einrasten von Noten.

use super::pitch::{PcSet, PitchClass};

/// Art der Skala, unabhängig vom Grundton.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScaleKind {
    Major,
    NaturalMinor,
    HarmonicMinor,
    MelodicMinor,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    Locrian,
    MajorPentatonic,
    MinorPentatonic,
    Blues,
    MajorBlues,
    WholeTone,
    DiminishedWholeHalf,
    DiminishedHalfWhole,
    PhrygianDominant,
    HarmonicMajor,
    LydianDominant,
    Altered,
    HungarianMinor,
    Chromatic,
}

impl ScaleKind {
    pub const ALL: [ScaleKind; 22] = [
        Self::Major,
        Self::NaturalMinor,
        Self::HarmonicMinor,
        Self::MelodicMinor,
        Self::Dorian,
        Self::Phrygian,
        Self::Lydian,
        Self::Mixolydian,
        Self::Locrian,
        Self::MajorPentatonic,
        Self::MinorPentatonic,
        Self::Blues,
        Self::MajorBlues,
        Self::WholeTone,
        Self::DiminishedWholeHalf,
        Self::DiminishedHalfWhole,
        Self::PhrygianDominant,
        Self::HarmonicMajor,
        Self::LydianDominant,
        Self::Altered,
        Self::HungarianMinor,
        Self::Chromatic,
    ];

    /// Halbton Abstände zum Grundton, aufsteigend, beginnend mit 0.
    pub const fn intervals(self) -> &'static [u8] {
        match self {
            Self::Major => &[0, 2, 4, 5, 7, 9, 11],
            Self::NaturalMinor => &[0, 2, 3, 5, 7, 8, 10],
            Self::HarmonicMinor => &[0, 2, 3, 5, 7, 8, 11],
            Self::MelodicMinor => &[0, 2, 3, 5, 7, 9, 11],
            Self::Dorian => &[0, 2, 3, 5, 7, 9, 10],
            Self::Phrygian => &[0, 1, 3, 5, 7, 8, 10],
            Self::Lydian => &[0, 2, 4, 6, 7, 9, 11],
            Self::Mixolydian => &[0, 2, 4, 5, 7, 9, 10],
            Self::Locrian => &[0, 1, 3, 5, 6, 8, 10],
            Self::MajorPentatonic => &[0, 2, 4, 7, 9],
            Self::MinorPentatonic => &[0, 3, 5, 7, 10],
            Self::Blues => &[0, 3, 5, 6, 7, 10],
            Self::MajorBlues => &[0, 2, 3, 4, 7, 9],
            Self::WholeTone => &[0, 2, 4, 6, 8, 10],
            Self::DiminishedWholeHalf => &[0, 2, 3, 5, 6, 8, 9, 11],
            Self::DiminishedHalfWhole => &[0, 1, 3, 4, 6, 7, 9, 10],
            Self::PhrygianDominant => &[0, 1, 4, 5, 7, 8, 10],
            Self::HarmonicMajor => &[0, 2, 4, 5, 7, 8, 11],
            Self::LydianDominant => &[0, 2, 4, 6, 7, 9, 10],
            Self::Altered => &[0, 1, 3, 4, 6, 8, 10],
            Self::HungarianMinor => &[0, 2, 3, 6, 7, 8, 11],
            Self::Chromatic => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Major => "Dur",
            Self::NaturalMinor => "Moll natürlich",
            Self::HarmonicMinor => "Moll harmonisch",
            Self::MelodicMinor => "Moll melodisch",
            Self::Dorian => "Dorisch",
            Self::Phrygian => "Phrygisch",
            Self::Lydian => "Lydisch",
            Self::Mixolydian => "Mixolydisch",
            Self::Locrian => "Lokrisch",
            Self::MajorPentatonic => "Pentatonik Dur",
            Self::MinorPentatonic => "Pentatonik Moll",
            Self::Blues => "Blues",
            Self::MajorBlues => "Blues Dur",
            Self::WholeTone => "Ganzton",
            Self::DiminishedWholeHalf => "Halbton Ganzton vermindert (Ganzton zuerst)",
            Self::DiminishedHalfWhole => "Halbton Ganzton vermindert (Halbton zuerst)",
            Self::PhrygianDominant => "Phrygisch Dominant",
            Self::HarmonicMajor => "Dur harmonisch",
            Self::LydianDominant => "Lydisch Dominant",
            Self::Altered => "Alteriert",
            Self::HungarianMinor => "Ungarisch Moll",
            Self::Chromatic => "Chromatisch",
        }
    }

    /// Anzahl der Töne je Oktave.
    pub const fn len(self) -> usize {
        self.intervals().len()
    }

    pub const fn is_empty(self) -> bool {
        false
    }

    /// Halbtöne, um die der Grundton über dem Grundton der gleichnamigen Dur Tonart liegt,
    /// aus der die Vorzeichen stammen (Dorisch 2, Moll 9, ...). Ohne Diatonik der Grundton selbst.
    const fn major_offset(self) -> u8 {
        match self {
            Self::Dorian => 2,
            Self::Phrygian => 4,
            Self::Lydian => 5,
            Self::Mixolydian => 7,
            Self::NaturalMinor
            | Self::HarmonicMinor
            | Self::MelodicMinor
            | Self::MinorPentatonic
            | Self::Blues => 9,
            Self::Locrian => 11,
            _ => 0,
        }
    }
}

/// Wohin eine Note außerhalb der Skala wandert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapMode {
    /// Zur nächsten Skalennote, bei Gleichstand nach unten.
    Nearest,
    Down,
    Up,
}

/// Skala mit Grundton.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Scale {
    pub root: PitchClass,
    pub kind: ScaleKind,
}

impl Scale {
    pub const fn new(root: PitchClass, kind: ScaleKind) -> Self {
        Self { root, kind }
    }

    /// Tonklassen der Skala.
    pub const fn pcs(self) -> PcSet {
        PcSet::from_semitones(self.kind.intervals()).transpose(self.root.value())
    }

    /// Die `n`-te Stufe (0 ist der Grundton), über die Oktave hinaus zyklisch.
    pub fn degree(self, n: usize) -> PitchClass {
        let iv = self.kind.intervals();
        self.root.add(iv[n % iv.len()])
    }

    /// Stufe der Tonklasse (0 ist der Grundton), `None` außerhalb der Skala.
    pub fn degree_of(self, pc: PitchClass) -> Option<usize> {
        let rel = self.root.up_to(pc);
        self.kind.intervals().iter().position(|&i| i == rel)
    }

    pub fn contains(self, note: u8) -> bool {
        self.pcs().contains(PitchClass::from_note(note))
    }

    /// Rastet eine MIDI Note auf die Skala ein. Das Ergebnis bleibt in 0 bis 127.
    pub fn snap(self, note: u8, mode: SnapMode) -> u8 {
        let note = note.min(127);
        if self.contains(note) {
            return note;
        }
        let down = (1..=note)
            .find(|&d| self.contains(note - d))
            .map(|d| note - d);
        let up = (1..=127 - note)
            .find(|&d| self.contains(note + d))
            .map(|d| note + d);
        let pick = match mode {
            SnapMode::Down => down.or(up),
            SnapMode::Up => up.or(down),
            SnapMode::Nearest => match (down, up) {
                (Some(d), Some(u)) => Some(if note - d <= u - note { d } else { u }),
                (d, u) => d.or(u),
            },
        };
        pick.unwrap_or(note)
    }

    /// Ob die Tonart mit Been geschrieben wird (F, B, Es, As, Des Dur und ihre Moll und Modus Verwandten).
    pub fn prefers_flats(self) -> bool {
        let major = self.root.value() + 12 - self.kind.major_offset();
        matches!(major % 12, 5 | 10 | 3 | 8 | 1)
    }

    /// Name wie "C Dur" oder "A Moll natürlich".
    pub fn name(self) -> String {
        format!(
            "{} {}",
            self.root.name(self.prefers_flats()),
            self.kind.name()
        )
    }
}
