//! Namen der Akkord Spur (ADR 0042): [`ChordSym`] zu [`Chord`] aus `analysis::theory` und zurück,
//! Beschriftungen für Akkorde und Tonarten. Ohne gpui.
//!
//! Eine Art außerhalb der Tabelle `ChordQuality::ALL` (aus einem neueren Programm) wird nie
//! verändert, sie zeigt sich als Grundton mit `(?<Nummer>)`.

use rustdaw_analysis::theory::{Chord, ChordQuality, PitchClass, Scale, ScaleKind};
use rustdaw_model::{ChordSym, KeyMode, Project, Tick};

/// Der Akkord des Theorie Moduls, `None` bei unbekannter Art.
pub fn to_theory(sym: ChordSym) -> Option<Chord> {
    let quality = *ChordQuality::ALL.get(usize::from(sym.kind))?;
    let chord = Chord::new(PitchClass::new(sym.root), quality);
    Some(match sym.bass {
        Some(bass) => chord.with_bass(PitchClass::new(bass)),
        None => chord,
    })
}

/// Der Akkord als Zahlen.
pub fn from_theory(chord: Chord) -> ChordSym {
    let kind = ChordQuality::ALL
        .iter()
        .position(|&q| q == chord.quality)
        .and_then(|i| u8::try_from(i).ok())
        .unwrap_or(0);
    ChordSym {
        root: chord.root.value(),
        kind,
        bass: chord.bass.map(PitchClass::value),
    }
}

/// Name wie "Cmaj7" oder "Am7/E", `flats` wählt Been statt Kreuze.
pub fn chord_name(sym: ChordSym, flats: bool) -> String {
    if let Some(chord) = to_theory(sym) {
        return chord.name(flats);
    }
    let mut name = format!("{}(?{})", PitchClass::new(sym.root).name(flats), sym.kind);
    if let Some(bass) = sym.bass {
        name.push('/');
        name.push_str(PitchClass::new(bass).name(flats));
    }
    name
}

/// Ob die Tonart mit Been geschrieben wird.
pub fn key_flats(tonic: u8, mode: KeyMode) -> bool {
    let kind = match mode {
        KeyMode::Major => ScaleKind::Major,
        KeyMode::Minor => ScaleKind::NaturalMinor,
    };
    Scale::new(PitchClass::new(tonic), kind).prefers_flats()
}

/// Name der Tonart wie "F Major" oder "A Minor".
pub fn key_name(tonic: u8, mode: KeyMode) -> String {
    let root = PitchClass::new(tonic).name(key_flats(tonic, mode));
    let mode = match mode {
        KeyMode::Major => "Major",
        KeyMode::Minor => "Minor",
    };
    format!("{root} {mode}")
}

/// Die Schreibweise, die an der Stelle `at` gilt. Ohne Tonart Kreuze.
pub fn flats_at(project: &Project, at: Tick) -> bool {
    project
        .key_at(at)
        .is_some_and(|k| key_flats(k.tonic, k.mode))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::KeyChange;

    fn sym(root: u8, kind: u8, bass: Option<u8>) -> ChordSym {
        ChordSym { root, kind, bass }
    }

    #[test]
    fn every_known_kind_and_root_survives_the_round_trip() {
        for root in 0..12 {
            for kind in 0..ChordQuality::ALL.len() as u8 {
                for bass in [None, Some((root + 7) % 12)] {
                    let s = sym(root, kind, bass);
                    assert_eq!(to_theory(s).map(from_theory), Some(s));
                }
            }
        }
    }

    #[test]
    fn names_follow_kind_bass_and_spelling() {
        assert_eq!(chord_name(sym(0, 0, None), false), "C");
        assert_eq!(chord_name(sym(10, 1, None), true), "Bbm");
        assert_eq!(chord_name(sym(9, 9, Some(4)), false), "Am7/E");
    }

    #[test]
    fn an_unknown_kind_stays_and_is_shown_with_its_number() {
        let s = sym(2, 200, Some(6));
        assert_eq!(to_theory(s), None);
        assert_eq!(chord_name(s, false), "D(?200)/F#");
        assert_eq!(s.transposed(1).kind, 200);
    }

    #[test]
    fn keys_choose_their_spelling() {
        assert_eq!(key_name(5, KeyMode::Major), "F Major");
        assert_eq!(key_name(10, KeyMode::Major), "Bb Major");
        assert_eq!(key_name(6, KeyMode::Minor), "F# Minor");
        let mut p = Project::new("t");
        assert!(!flats_at(&p, Tick(0)));
        p.set_key(KeyChange {
            at: Tick(100),
            tonic: 5,
            mode: KeyMode::Major,
        });
        assert!(!flats_at(&p, Tick(99)));
        assert!(flats_at(&p, Tick(100)));
    }
}
