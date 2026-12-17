//! Akkordarten, Aufbau aus dem Grundton, Umkehrungen, Lagen und Benennung.

use super::pitch::{PcSet, PitchClass};
use std::fmt;
use std::ops::Deref;

/// Akkordart. Die Reihenfolge ist zugleich die Vorrangliste beim Benennen: Was weiter oben
/// steht, wird bei gleicher Tonmenge bevorzugt (Septakkorde stehen vor Sexten, daher Am7/E statt C6/E).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChordQuality {
    Major,
    Minor,
    Diminished,
    Augmented,
    Sus2,
    Sus4,
    Power,
    Dominant7,
    Major7,
    Minor7,
    MinorMajor7,
    Diminished7,
    HalfDiminished7,
    Augmented7,
    Dominant7Sus4,
    Major6,
    Minor6,
    Add9,
    MinorAdd9,
    SixNine,
    Dominant9,
    Major9,
    Minor9,
    Dominant7Flat9,
    Dominant7Sharp9,
    Dominant11,
    Minor11,
    Dominant13,
    Major13,
    Minor13,
}

impl ChordQuality {
    pub const ALL: [ChordQuality; 30] = [
        Self::Major,
        Self::Minor,
        Self::Diminished,
        Self::Augmented,
        Self::Sus2,
        Self::Sus4,
        Self::Power,
        Self::Dominant7,
        Self::Major7,
        Self::Minor7,
        Self::MinorMajor7,
        Self::Diminished7,
        Self::HalfDiminished7,
        Self::Augmented7,
        Self::Dominant7Sus4,
        Self::Major6,
        Self::Minor6,
        Self::Add9,
        Self::MinorAdd9,
        Self::SixNine,
        Self::Dominant9,
        Self::Major9,
        Self::Minor9,
        Self::Dominant7Flat9,
        Self::Dominant7Sharp9,
        Self::Dominant11,
        Self::Minor11,
        Self::Dominant13,
        Self::Major13,
        Self::Minor13,
    ];

    /// Halbton Abstände zum Grundton, aufsteigend, mit Erweiterungen innerhalb der Oktave
    /// (9 als 2, 11 als 5, 13 als 9).
    pub const fn intervals(self) -> &'static [u8] {
        match self {
            Self::Major => &[0, 4, 7],
            Self::Minor => &[0, 3, 7],
            Self::Diminished => &[0, 3, 6],
            Self::Augmented => &[0, 4, 8],
            Self::Sus2 => &[0, 2, 7],
            Self::Sus4 => &[0, 5, 7],
            Self::Power => &[0, 7],
            Self::Dominant7 => &[0, 4, 7, 10],
            Self::Major7 => &[0, 4, 7, 11],
            Self::Minor7 => &[0, 3, 7, 10],
            Self::MinorMajor7 => &[0, 3, 7, 11],
            Self::Diminished7 => &[0, 3, 6, 9],
            Self::HalfDiminished7 => &[0, 3, 6, 10],
            Self::Augmented7 => &[0, 4, 8, 10],
            Self::Dominant7Sus4 => &[0, 5, 7, 10],
            Self::Major6 => &[0, 4, 7, 9],
            Self::Minor6 => &[0, 3, 7, 9],
            Self::Add9 => &[0, 2, 4, 7],
            Self::MinorAdd9 => &[0, 2, 3, 7],
            Self::SixNine => &[0, 2, 4, 7, 9],
            Self::Dominant9 => &[0, 2, 4, 7, 10],
            Self::Major9 => &[0, 2, 4, 7, 11],
            Self::Minor9 => &[0, 2, 3, 7, 10],
            Self::Dominant7Flat9 => &[0, 1, 4, 7, 10],
            Self::Dominant7Sharp9 => &[0, 3, 4, 7, 10],
            Self::Dominant11 => &[0, 2, 4, 5, 7, 10],
            Self::Minor11 => &[0, 2, 3, 5, 7, 10],
            Self::Dominant13 => &[0, 2, 4, 7, 9, 10],
            Self::Major13 => &[0, 2, 4, 7, 9, 11],
            Self::Minor13 => &[0, 2, 3, 7, 9, 10],
        }
    }

    /// Kürzel hinter dem Grundton ("" für Dur).
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Major => "",
            Self::Minor => "m",
            Self::Diminished => "dim",
            Self::Augmented => "aug",
            Self::Sus2 => "sus2",
            Self::Sus4 => "sus4",
            Self::Power => "5",
            Self::Dominant7 => "7",
            Self::Major7 => "maj7",
            Self::Minor7 => "m7",
            Self::MinorMajor7 => "mMaj7",
            Self::Diminished7 => "dim7",
            Self::HalfDiminished7 => "m7b5",
            Self::Augmented7 => "7#5",
            Self::Dominant7Sus4 => "7sus4",
            Self::Major6 => "6",
            Self::Minor6 => "m6",
            Self::Add9 => "add9",
            Self::MinorAdd9 => "madd9",
            Self::SixNine => "6/9",
            Self::Dominant9 => "9",
            Self::Major9 => "maj9",
            Self::Minor9 => "m9",
            Self::Dominant7Flat9 => "7b9",
            Self::Dominant7Sharp9 => "7#9",
            Self::Dominant11 => "11",
            Self::Minor11 => "m11",
            Self::Dominant13 => "13",
            Self::Major13 => "maj13",
            Self::Minor13 => "m13",
        }
    }

    /// Tonklassen Menge relativ zum Grundton C.
    pub const fn pcs(self) -> PcSet {
        PcSet::from_semitones(self.intervals())
    }

    /// Die Art, deren Töne genau `rel` (Grundton bei 0) sind.
    pub fn from_pcs(rel: PcSet) -> Option<Self> {
        Self::ALL.into_iter().find(|q| q.pcs() == rel)
    }

    /// Ob die Terz klein ist (für Kleinschreibung in Stufenzahlen).
    pub const fn has_minor_third(self) -> bool {
        self.pcs().contains(PitchClass::new(3))
    }
}

/// Töne eines Akkords in fester Größe, aufsteigend. Dereferenziert zu `&[u8]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChordNotes {
    notes: [u8; 8],
    len: u8,
}

impl ChordNotes {
    pub const fn new() -> Self {
        Self {
            notes: [0; 8],
            len: 0,
        }
    }

    fn push(&mut self, note: u8) {
        if (self.len as usize) < self.notes.len() {
            self.notes[self.len as usize] = note;
            self.len += 1;
        }
    }

    fn sort(&mut self) {
        self.notes[..self.len as usize].sort_unstable();
    }
}

impl Default for ChordNotes {
    fn default() -> Self {
        Self::new()
    }
}

impl Deref for ChordNotes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.notes[..self.len as usize]
    }
}

/// Akkord aus Grundton, Art und optionalem Basston (Slash Akkord).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Chord {
    pub root: PitchClass,
    pub quality: ChordQuality,
    /// Tiefster Ton, wenn er nicht der Grundton ist.
    pub bass: Option<PitchClass>,
}

impl Chord {
    pub const fn new(root: PitchClass, quality: ChordQuality) -> Self {
        Self {
            root,
            quality,
            bass: None,
        }
    }

    pub const fn with_bass(mut self, bass: PitchClass) -> Self {
        self.bass = Some(bass);
        self
    }

    /// Tonklassen des Akkords (ein Basston außerhalb zählt dazu).
    pub fn pcs(self) -> PcSet {
        let set = self.quality.pcs().transpose(self.root.value());
        match self.bass {
            Some(b) => set.with(b),
            None => set,
        }
    }

    /// Töne in Grundstellung, der Grundton liegt bei `root_note`. Ein Basston kommt darunter
    /// (höchstens eine Oktave unter den tiefsten Ton). Über 127 hinausgehende Töne entfallen.
    pub fn notes(self, root_note: u8) -> ChordNotes {
        let mut out = ChordNotes::new();
        for &i in self.quality.intervals() {
            if let Some(n) = root_note.checked_add(i).filter(|&n| n <= 127) {
                out.push(n);
            }
        }
        match self.bass.and_then(|bass| prepend_bass(&out, bass)) {
            Some(with_bass) => with_bass,
            None => out,
        }
    }

    /// `n`-te Umkehrung der Grundstellung: der tiefste Ton wandert jeweils eine Oktave nach
    /// oben. `n` läuft zyklisch über die Zahl der Akkordtöne (ohne Basston).
    pub fn inversion(self, root_note: u8, n: usize) -> ChordNotes {
        let plain = Chord { bass: None, ..self }.notes(root_note);
        let mut out = ChordNotes::new();
        if plain.is_empty() {
            return out;
        }
        let steps = n % plain.len();
        for (i, &note) in plain.iter().enumerate() {
            let note = if i < steps { note + 12 } else { note };
            if note <= 127 {
                out.push(note);
            }
        }
        out.sort();
        out
    }

    /// Stimmt den Akkord in `low..=high` (MIDI) und wählt unter allen Umkehrungen und
    /// Oktaven jene, deren Schwerpunkt der Mitte des Bereichs am nächsten liegt. `None`, wenn
    /// der Akkord (mit Basston) nicht in den Bereich passt.
    pub fn voice_in_range(self, low: u8, high: u8) -> Option<ChordNotes> {
        let target = (low as i32 + high as i32) * 2; // Summe * 4 Vergleichsgröße
        let mut best: Option<(i32, ChordNotes)> = None;
        for base in 0..=127u8 {
            if PitchClass::from_note(base) != self.root {
                continue;
            }
            for inv in 0..self.quality.intervals().len() {
                let notes = self.inversion(base, inv);
                let full = match self.bass {
                    Some(bass) => match prepend_bass(&notes, bass) {
                        Some(f) => f,
                        None => continue,
                    },
                    None => notes,
                };
                if full.len() != self.quality.intervals().len() + usize::from(self.bass.is_some()) {
                    continue;
                }
                if full[0] < low || full[full.len() - 1] > high {
                    continue;
                }
                let sum: i32 = full.iter().map(|&n| n as i32).sum();
                let cost = (sum * 4 / full.len() as i32 - target).abs();
                if best.is_none_or(|(c, _)| cost < c) {
                    best = Some((cost, full));
                }
            }
        }
        best.map(|(_, n)| n)
    }

    /// Name wie "Cmaj7", "Am7/E". `flats` wählt Been statt Kreuze.
    pub fn name(self, flats: bool) -> String {
        let mut s = format!("{}{}", self.root.name(flats), self.quality.symbol());
        if let Some(b) = self.bass {
            s.push('/');
            s.push_str(b.name(flats));
        }
        s
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name(false))
    }
}

/// Stellt der tiefsten Note einen Basston mit Tonklasse `bass` darunter, höchstens eine Oktave
/// tiefer. `None`, wenn das unter MIDI 0 fiele oder die Liste leer ist.
pub(super) fn prepend_bass(notes: &[u8], bass: PitchClass) -> Option<ChordNotes> {
    let lowest = *notes.first()?;
    let down = (lowest % 12 + 12 - bass.value()) % 12;
    let down = if down == 0 { 12 } else { down };
    let mut out = ChordNotes::new();
    out.push(lowest.checked_sub(down)?);
    for &n in notes {
        out.push(n);
    }
    Some(out)
}

/// Benennt einen Akkord aus MIDI Noten. Der tiefste Ton ist der Bass: Er wird, wenn möglich,
/// als Grundton gewählt, sonst entsteht ein Slash Akkord mit der Art von höchstem Vorrang.
/// `None` bei weniger als zwei verschiedenen Tonklassen oder unbekannter Tonmenge.
pub fn chord_from_notes(notes: &[u8]) -> Option<Chord> {
    let bass = PitchClass::from_note(*notes.iter().min()?);
    let set = PcSet::from_notes(notes);
    if set.len() < 2 {
        return None;
    }
    let candidates = |root: PitchClass| {
        let rel = set.transpose(12 - root.value());
        ChordQuality::from_pcs(rel).map(|q| Chord::new(root, q))
    };
    if let Some(c) = candidates(bass) {
        return Some(c);
    }
    let mut best: Option<Chord> = None;
    for root in set.iter() {
        if let Some(c) = candidates(root) {
            let rank = |c: Chord| ChordQuality::ALL.iter().position(|&q| q == c.quality);
            if best.is_none_or(|b| rank(c) < rank(b)) {
                best = Some(c);
            }
        }
    }
    best.map(|c| c.with_bass(bass))
}
