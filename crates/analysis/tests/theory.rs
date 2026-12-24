//! Tests der Musiktheorie: Tonklassen, Skalen, Akkorde, Benennung, Stimmführung.

use rustdaw_analysis::theory::chord::{Chord, ChordQuality, chord_from_notes};
use rustdaw_analysis::theory::harmony::{diatonic_chords, nearest_voicing};
use rustdaw_analysis::theory::pitch::{PcSet, PitchClass, interval_name};
use rustdaw_analysis::theory::scale::{Scale, ScaleKind, SnapMode};

const C: PitchClass = PitchClass::C;
const D: PitchClass = PitchClass::D;
const E: PitchClass = PitchClass::E;
const F: PitchClass = PitchClass::F;
const G: PitchClass = PitchClass::G;
const A: PitchClass = PitchClass::A;
const B: PitchClass = PitchClass::B;

fn pc(v: u8) -> PitchClass {
    PitchClass::new(v)
}

// Tonklassen

#[test]
fn pitch_class_wraps_and_names() {
    assert_eq!(PitchClass::new(14), D);
    assert_eq!(PitchClass::from_note(60), C);
    assert_eq!(PitchClass::from_note(127), G);
    assert_eq!(C.add(14), D);
    assert_eq!(B.add(1), C);
    assert_eq!(pc(1).name(false), "C#");
    assert_eq!(pc(1).name(true), "Db");
    assert_eq!(pc(10).name(true), "Bb");
    assert_eq!(A.to_string(), "A");
}

#[test]
fn pitch_class_up_to_is_upward_distance() {
    assert_eq!(C.up_to(G), 7);
    assert_eq!(G.up_to(C), 5);
    assert_eq!(C.up_to(C), 0);
    assert_eq!(B.up_to(C), 1);
}

#[test]
fn pcset_basics() {
    let set = PcSet::from_notes(&[60, 64, 67, 72]);
    assert_eq!(set.len(), 3);
    assert!(set.contains(C) && set.contains(E) && set.contains(G));
    assert!(!set.contains(D));
    assert!(PcSet::EMPTY.is_empty());
    assert_eq!(set.iter().collect::<Vec<_>>(), vec![C, E, G]);
}

#[test]
fn pcset_transpose_rotates_and_wraps() {
    let major = PcSet::from_semitones(&[0, 4, 7]);
    let a_major = major.transpose(9);
    assert_eq!(a_major.iter().collect::<Vec<_>>(), vec![pc(1), E, A]);
    assert_eq!(major.transpose(12), major);
    assert_eq!(major.transpose(0), major);
    let round_trip = major.transpose(5).transpose(7);
    assert_eq!(round_trip, major);
}

#[test]
fn interval_names() {
    assert_eq!(interval_name(0), "Prime");
    assert_eq!(interval_name(7), "Quinte");
    assert_eq!(interval_name(6), "Tritonus");
    assert_eq!(interval_name(12), "Oktave");
    assert_eq!(interval_name(16), "große Terz");
}

// Skalen

#[test]
fn at_least_fifteen_scales_each_valid() {
    assert!(ScaleKind::ALL.len() >= 15);
    for kind in ScaleKind::ALL {
        let iv = kind.intervals();
        assert_eq!(iv[0], 0, "{kind:?} beginnt nicht mit dem Grundton");
        assert!(
            iv.windows(2).all(|w| w[0] < w[1]),
            "{kind:?} nicht aufsteigend"
        );
        assert!(iv.iter().all(|&i| i < 12));
        assert_eq!(kind.len(), iv.len());
        assert!(!kind.name().is_empty());
    }
}

#[test]
fn scale_kinds_are_unique() {
    for (i, a) in ScaleKind::ALL.iter().enumerate() {
        for b in &ScaleKind::ALL[i + 1..] {
            assert_ne!(a.intervals(), b.intervals(), "{a:?} gleich {b:?}");
        }
    }
}

#[test]
fn c_major_pcs() {
    let s = Scale::new(C, ScaleKind::Major);
    assert_eq!(
        s.pcs().iter().collect::<Vec<_>>(),
        vec![C, D, E, F, G, A, B]
    );
}

#[test]
fn transposed_scale_pcs() {
    let s = Scale::new(D, ScaleKind::Major);
    let expected = [D, E, pc(6), G, A, B, pc(1)];
    for pc in expected {
        assert!(s.pcs().contains(pc));
    }
    assert_eq!(s.pcs().len(), 7);
}

#[test]
fn modes_are_rotations_of_major() {
    let major_c = Scale::new(C, ScaleKind::Major).pcs();
    for (kind, root) in [
        (ScaleKind::Dorian, D),
        (ScaleKind::Phrygian, E),
        (ScaleKind::Lydian, F),
        (ScaleKind::Mixolydian, G),
        (ScaleKind::NaturalMinor, A),
        (ScaleKind::Locrian, B),
    ] {
        assert_eq!(Scale::new(root, kind).pcs(), major_c, "{kind:?}");
    }
}

#[test]
fn minor_variants_differ_in_sixth_and_seventh() {
    let n = Scale::new(A, ScaleKind::NaturalMinor).pcs();
    let h = Scale::new(A, ScaleKind::HarmonicMinor).pcs();
    let m = Scale::new(A, ScaleKind::MelodicMinor).pcs();
    assert!(n.contains(G) && !n.contains(pc(8)));
    assert!(h.contains(pc(8)) && !h.contains(G) && h.contains(pc(8)) && h.contains(F));
    assert!(m.contains(pc(8)) && m.contains(pc(6)));
}

#[test]
fn pentatonic_blues_whole_tone_sizes() {
    assert_eq!(ScaleKind::MajorPentatonic.len(), 5);
    assert_eq!(ScaleKind::MinorPentatonic.len(), 5);
    assert_eq!(ScaleKind::Blues.len(), 6);
    assert_eq!(ScaleKind::WholeTone.len(), 6);
    assert_eq!(ScaleKind::Chromatic.len(), 12);
    assert_eq!(ScaleKind::DiminishedHalfWhole.len(), 8);
    let a_blues = Scale::new(A, ScaleKind::Blues).pcs();
    assert!(a_blues.contains(pc(3)), "Blue Note Es fehlt");
}

#[test]
fn scale_contains_by_octave() {
    let s = Scale::new(C, ScaleKind::Major);
    for note in [0u8, 60, 62, 64, 65, 67, 69, 71, 72, 127] {
        assert!(s.contains(note), "{note}");
    }
    for note in [1u8, 61, 63, 66, 68, 70, 126] {
        assert!(!s.contains(note), "{note}");
    }
}

#[test]
fn scale_degree_and_degree_of() {
    let s = Scale::new(G, ScaleKind::Mixolydian);
    assert_eq!(s.degree(0), G);
    assert_eq!(s.degree(6), F);
    assert_eq!(s.degree(7), G, "zyklisch");
    assert_eq!(s.degree_of(A), Some(1));
    assert_eq!(s.degree_of(pc(6)), None);
    assert_eq!(s.degree_of(F), Some(6));
}

#[test]
fn snap_in_scale_is_unchanged() {
    let s = Scale::new(C, ScaleKind::Major);
    for mode in [SnapMode::Nearest, SnapMode::Down, SnapMode::Up] {
        assert_eq!(s.snap(64, mode), 64);
    }
}

#[test]
fn snap_directions() {
    let s = Scale::new(C, ScaleKind::Major);
    // 61 (Cis) liegt zwischen 60 und 62, Gleichstand geht nach unten.
    assert_eq!(s.snap(61, SnapMode::Nearest), 60);
    assert_eq!(s.snap(61, SnapMode::Down), 60);
    assert_eq!(s.snap(61, SnapMode::Up), 62);
    // 66 (Fis): 65 und 67 gleich weit.
    assert_eq!(s.snap(66, SnapMode::Nearest), 65);
    assert_eq!(s.snap(66, SnapMode::Up), 67);
}

#[test]
fn snap_nearest_prefers_closer_note() {
    // Pentatonik C D E G A: 66 ist 1 von 67 entfernt, 2 von 64.
    let s = Scale::new(C, ScaleKind::MajorPentatonic);
    assert_eq!(s.snap(66, SnapMode::Nearest), 67);
    // 70 liegt 1 unter 69? Nein: 69 ist drei Halbtöne unter 72 und 1 unter 70.
    assert_eq!(s.snap(70, SnapMode::Nearest), 69);
}

#[test]
fn snap_stays_in_midi_range() {
    let s = Scale::new(C, ScaleKind::Major);
    assert_eq!(s.snap(200, SnapMode::Nearest), 127);
    // 127 ist G, in der Skala. Skala ohne die oberste Note:
    let t = Scale::new(C, ScaleKind::MajorPentatonic);
    assert_eq!(t.snap(126, SnapMode::Nearest), 127);
    let d = Scale::new(D, ScaleKind::Major); // 127 (G) ist drin, 1 (Cis) auch
    assert_eq!(
        d.snap(0, SnapMode::Down),
        1,
        "unten keine Note, also nach oben"
    );
    assert_eq!(d.snap(0, SnapMode::Nearest), 1);
    let e = Scale::new(E, ScaleKind::MajorPentatonic); // E F# G# B C#: ohne G (7)
    let r = e.snap(127, SnapMode::Up);
    assert!(r <= 127 && e.contains(r));
    assert_eq!(r, 126);
}

#[test]
fn snap_result_always_in_scale() {
    for kind in ScaleKind::ALL {
        let s = Scale::new(pc(3), kind);
        for note in 0..=127u8 {
            for mode in [SnapMode::Nearest, SnapMode::Down, SnapMode::Up] {
                assert!(s.contains(s.snap(note, mode)), "{kind:?} {note} {mode:?}");
            }
        }
    }
}

#[test]
fn scale_names_and_flat_keys() {
    assert_eq!(Scale::new(C, ScaleKind::Major).name(), "C Major");
    assert_eq!(
        Scale::new(A, ScaleKind::NaturalMinor).name(),
        "A Natural Minor"
    );
    assert_eq!(Scale::new(pc(10), ScaleKind::Major).name(), "Bb Major");
    assert_eq!(Scale::new(pc(6), ScaleKind::Major).name(), "F# Major");
    // D Moll hat ein B: Been.
    assert!(Scale::new(D, ScaleKind::NaturalMinor).prefers_flats());
    // E Dorisch gehört zu D Dur: Kreuze.
    assert!(!Scale::new(E, ScaleKind::Dorian).prefers_flats());
    // G Dorisch gehört zu F Dur: Been.
    assert!(Scale::new(G, ScaleKind::Dorian).prefers_flats());
}

// Akkordarten

#[test]
fn at_least_twenty_qualities_valid_and_distinct() {
    assert!(ChordQuality::ALL.len() >= 20);
    for (i, q) in ChordQuality::ALL.iter().enumerate() {
        let iv = q.intervals();
        assert_eq!(iv[0], 0, "{q:?}");
        assert!(iv.windows(2).all(|w| w[0] < w[1]), "{q:?}");
        assert!(iv.iter().all(|&x| x < 12));
        for other in &ChordQuality::ALL[i + 1..] {
            assert_ne!(q.pcs(), other.pcs(), "{q:?} gleich {other:?}");
            assert_ne!(q.symbol(), other.symbol());
        }
        assert_eq!(ChordQuality::from_pcs(q.pcs()), Some(*q));
    }
}

#[test]
fn build_triads_and_sevenths_from_root() {
    let c = |q| Chord::new(C, q).notes(60).to_vec();
    assert_eq!(c(ChordQuality::Major), [60, 64, 67]);
    assert_eq!(c(ChordQuality::Minor), [60, 63, 67]);
    assert_eq!(c(ChordQuality::Diminished), [60, 63, 66]);
    assert_eq!(c(ChordQuality::Augmented), [60, 64, 68]);
    assert_eq!(c(ChordQuality::Sus2), [60, 62, 67]);
    assert_eq!(c(ChordQuality::Sus4), [60, 65, 67]);
    assert_eq!(c(ChordQuality::Dominant7), [60, 64, 67, 70]);
    assert_eq!(c(ChordQuality::Major7), [60, 64, 67, 71]);
    assert_eq!(c(ChordQuality::Minor7), [60, 63, 67, 70]);
    assert_eq!(c(ChordQuality::HalfDiminished7), [60, 63, 66, 70]);
    assert_eq!(c(ChordQuality::Diminished7), [60, 63, 66, 69]);
    assert_eq!(c(ChordQuality::Add9), [60, 62, 64, 67]);
    assert_eq!(c(ChordQuality::Dominant9), [60, 62, 64, 67, 70]);
    assert_eq!(c(ChordQuality::Dominant13), [60, 62, 64, 67, 69, 70]);
}

#[test]
fn build_cuts_notes_above_127() {
    let notes = Chord::new(G, ChordQuality::Major).notes(127);
    assert_eq!(notes.to_vec(), [127]);
    let notes = Chord::new(C, ChordQuality::Dominant13).notes(120);
    assert!(notes.iter().all(|&n| n <= 127));
}

#[test]
fn slash_chord_notes_put_bass_below() {
    let notes = Chord::new(C, ChordQuality::Major).with_bass(E).notes(60);
    assert_eq!(notes.to_vec(), [52, 60, 64, 67]);
    let notes = Chord::new(C, ChordQuality::Major).with_bass(G).notes(60);
    assert_eq!(notes.to_vec(), [55, 60, 64, 67]);
}

#[test]
fn inversions() {
    let chord = Chord::new(C, ChordQuality::Major);
    assert_eq!(chord.inversion(60, 0).to_vec(), [60, 64, 67]);
    assert_eq!(chord.inversion(60, 1).to_vec(), [64, 67, 72]);
    assert_eq!(chord.inversion(60, 2).to_vec(), [67, 72, 76]);
    assert_eq!(chord.inversion(60, 3).to_vec(), [60, 64, 67], "zyklisch");
    let seventh = Chord::new(C, ChordQuality::Dominant7);
    assert_eq!(seventh.inversion(60, 3).to_vec(), [70, 72, 76, 79]);
}

#[test]
fn inversion_keeps_pitch_classes() {
    for q in ChordQuality::ALL {
        let chord = Chord::new(pc(2), q);
        let base = chord.pcs();
        for n in 0..q.intervals().len() {
            let inv = chord.inversion(50, n);
            assert_eq!(PcSet::from_notes(&inv), base, "{q:?} {n}");
            assert_eq!(inv.len(), q.intervals().len());
            assert!(inv.windows(2).all(|w| w[0] <= w[1]));
        }
    }
}

#[test]
fn voice_in_range_fits_and_centers() {
    let chord = Chord::new(C, ChordQuality::Major);
    let v = chord.voice_in_range(48, 72).unwrap();
    assert!(v[0] >= 48 && *v.last().unwrap() <= 72);
    assert_eq!(PcSet::from_notes(&v), chord.pcs());
    assert_eq!(v.len(), 3);
    // Eine höhere Mitte verschiebt die Lage nach oben.
    let high = chord.voice_in_range(72, 96).unwrap();
    assert!(high[0] > v[0]);
}

#[test]
fn voice_in_range_with_exact_fit_and_failure() {
    let chord = Chord::new(C, ChordQuality::Major);
    assert_eq!(chord.voice_in_range(60, 67).unwrap().to_vec(), [60, 64, 67]);
    // Zu eng für eine Quinte plus Terz.
    assert_eq!(chord.voice_in_range(60, 66), None);
    // Gesamter Bereich: jede Art passt.
    for q in ChordQuality::ALL {
        let v = Chord::new(F, q).voice_in_range(36, 96).expect("passt");
        assert!(v[0] >= 36 && *v.last().unwrap() <= 96, "{q:?}");
    }
}

#[test]
fn voice_in_range_with_bass() {
    let chord = Chord::new(C, ChordQuality::Major).with_bass(G);
    let v = chord.voice_in_range(36, 84).unwrap();
    assert_eq!(PitchClass::from_note(v[0]), G, "Bass liegt unten");
    assert_eq!(v.len(), 4);
    assert!(v[0] >= 36 && *v.last().unwrap() <= 84);
}

// Benennung

fn name(notes: &[u8]) -> Option<String> {
    chord_from_notes(notes).map(|c| c.name(false))
}

#[test]
fn naming_triads() {
    assert_eq!(name(&[60, 64, 67]).as_deref(), Some("C"));
    assert_eq!(name(&[57, 60, 64]).as_deref(), Some("Am"));
    assert_eq!(name(&[60, 63, 66]).as_deref(), Some("Cdim"));
    assert_eq!(name(&[60, 64, 68]).as_deref(), Some("Caug"));
    assert_eq!(name(&[60, 62, 67]).as_deref(), Some("Csus2"));
    assert_eq!(name(&[60, 65, 67]).as_deref(), Some("Csus4"));
    assert_eq!(name(&[60, 67]).as_deref(), Some("C5"));
}

#[test]
fn naming_sevenths_and_extensions() {
    assert_eq!(name(&[60, 64, 67, 70]).as_deref(), Some("C7"));
    assert_eq!(name(&[60, 64, 67, 71]).as_deref(), Some("Cmaj7"));
    assert_eq!(name(&[57, 60, 64, 67]).as_deref(), Some("Am7"));
    assert_eq!(name(&[60, 63, 66, 70]).as_deref(), Some("Cm7b5"));
    assert_eq!(name(&[60, 62, 64, 67]).as_deref(), Some("Cadd9"));
    assert_eq!(name(&[60, 64, 67, 70, 74]).as_deref(), Some("C9"));
    assert_eq!(name(&[60, 64, 67, 69, 70, 74]).as_deref(), Some("C13"));
    assert_eq!(name(&[60, 64, 67, 70, 73]).as_deref(), Some("C7b9"));
}

#[test]
fn naming_ignores_octave_and_doubling() {
    assert_eq!(name(&[36, 48, 60, 64, 67, 76, 79]).as_deref(), Some("C"));
    assert_eq!(name(&[67, 72, 76]).as_deref(), Some("C/G"));
}

#[test]
fn naming_slash_chords() {
    assert_eq!(name(&[52, 60, 67]).as_deref(), Some("C/E"));
    assert_eq!(name(&[52, 55, 60]).as_deref(), Some("C/E"));
    assert_eq!(name(&[55, 60, 64]).as_deref(), Some("C/G"));
    // Am7 über E: Septakkord geht der Sexte (C6) vor.
    assert_eq!(name(&[40, 57, 60, 67]).as_deref(), Some("Am7/E"));
    // Dasselbe Tonmaterial mit Bass C ist C6.
    assert_eq!(name(&[48, 57, 64, 67]).as_deref(), Some("C6"));
    // Bass A: Am7.
    assert_eq!(name(&[45, 60, 64, 67]).as_deref(), Some("Am7"));
}

#[test]
fn naming_symmetric_chords_use_bass_as_root() {
    assert_eq!(name(&[60, 63, 66, 69]).as_deref(), Some("Cdim7"));
    assert_eq!(name(&[63, 66, 69, 72]).as_deref(), Some("D#dim7"));
    assert_eq!(name(&[60, 64, 68]).as_deref(), Some("Caug"));
    assert_eq!(name(&[64, 68, 72]).as_deref(), Some("Eaug"));
}

#[test]
fn naming_unknown_or_too_small() {
    assert_eq!(chord_from_notes(&[]), None);
    assert_eq!(chord_from_notes(&[60]), None);
    assert_eq!(chord_from_notes(&[60, 72]), None, "nur eine Tonklasse");
    assert_eq!(chord_from_notes(&[60, 61]), None, "kleine Sekunde");
    assert_eq!(chord_from_notes(&[60, 61, 62, 63, 64]), None);
}

#[test]
fn naming_flat_spelling() {
    let c = chord_from_notes(&[58, 62, 65]).unwrap();
    assert_eq!(c.name(true), "Bb");
    assert_eq!(c.name(false), "A#");
    assert_eq!(c.to_string(), "A#");
    let slash = chord_from_notes(&[50, 58, 65]).unwrap();
    assert_eq!(slash.name(true), "Bb/D");
}

#[test]
fn build_then_name_roundtrip() {
    for q in ChordQuality::ALL {
        for root in 0..12u8 {
            let chord = Chord::new(pc(root), q);
            let notes = chord.notes(48 + root);
            let named = chord_from_notes(&notes).expect("benannt");
            assert_eq!(named, chord, "{q:?} auf {root}");
        }
    }
}

#[test]
fn name_inversions_back_to_slash_or_same_chord() {
    for q in ChordQuality::ALL {
        let chord = Chord::new(E, q);
        for n in 0..q.intervals().len() {
            let notes = chord.inversion(52, n);
            let named = chord_from_notes(&notes).expect("benannt");
            // Die Töne der Benennung stimmen immer überein.
            assert_eq!(named.pcs(), chord.pcs(), "{q:?} {n}");
            assert_eq!(
                named.bass.unwrap_or(named.root),
                PitchClass::from_note(notes[0])
            );
        }
    }
}

// Leitereigene Akkorde

fn romans(scale: Scale, sevenths: bool) -> Vec<String> {
    diatonic_chords(scale, sevenths)
        .unwrap()
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn names(scale: Scale, sevenths: bool) -> Vec<String> {
    diatonic_chords(scale, sevenths)
        .unwrap()
        .iter()
        .map(|d| d.chord().unwrap().name(scale.prefers_flats()))
        .collect()
}

#[test]
fn diatonic_triads_c_major() {
    let s = Scale::new(C, ScaleKind::Major);
    assert_eq!(
        romans(s, false),
        ["I", "ii", "iii", "IV", "V", "vi", "vii°"]
    );
    assert_eq!(names(s, false), ["C", "Dm", "Em", "F", "G", "Am", "Bdim"]);
}

#[test]
fn diatonic_sevenths_c_major() {
    let s = Scale::new(C, ScaleKind::Major);
    assert_eq!(
        romans(s, true),
        ["Imaj7", "ii7", "iii7", "IVmaj7", "V7", "vi7", "viiø7"]
    );
    assert_eq!(
        names(s, true),
        ["Cmaj7", "Dm7", "Em7", "Fmaj7", "G7", "Am7", "Bm7b5"]
    );
}

#[test]
fn diatonic_natural_minor() {
    let s = Scale::new(A, ScaleKind::NaturalMinor);
    assert_eq!(
        romans(s, false),
        ["i", "ii°", "III", "iv", "v", "VI", "VII"]
    );
    assert_eq!(names(s, false), ["Am", "Bdim", "C", "Dm", "Em", "F", "G"]);
}

#[test]
fn diatonic_harmonic_minor() {
    let s = Scale::new(A, ScaleKind::HarmonicMinor);
    let t = romans(s, false);
    assert_eq!(t, ["i", "ii°", "III+", "iv", "V", "VI", "vii°"]);
    let sev = romans(s, true);
    assert_eq!(sev[0], "iM7");
    assert_eq!(sev[4], "V7");
    assert_eq!(sev[6], "vii°7");
}

#[test]
fn diatonic_modes_have_expected_tonic() {
    let dorian = Scale::new(D, ScaleKind::Dorian);
    assert_eq!(names(dorian, true)[0], "Dm7");
    let mixo = Scale::new(G, ScaleKind::Mixolydian);
    assert_eq!(names(mixo, true)[0], "G7");
    let lydian = Scale::new(F, ScaleKind::Lydian);
    assert_eq!(names(lydian, false)[1], "G");
}

#[test]
fn diatonic_chords_belong_to_the_scale() {
    for kind in ScaleKind::ALL.iter().filter(|k| k.len() == 7) {
        let scale = Scale::new(pc(5), *kind);
        for sevenths in [false, true] {
            let chords = diatonic_chords(scale, sevenths).unwrap();
            for (i, d) in chords.iter().enumerate() {
                assert_eq!(d.degree, i);
                assert_eq!(d.root, scale.degree(i));
                if let Some(c) = d.chord() {
                    let pcs = c.pcs();
                    for p in pcs.iter() {
                        assert!(scale.pcs().contains(p), "{kind:?} Stufe {i}");
                    }
                }
            }
        }
    }
}

#[test]
fn diatonic_none_for_non_heptatonic() {
    assert!(diatonic_chords(Scale::new(C, ScaleKind::MajorPentatonic), false).is_none());
    assert!(diatonic_chords(Scale::new(C, ScaleKind::Chromatic), true).is_none());
    assert!(diatonic_chords(Scale::new(C, ScaleKind::DiminishedWholeHalf), false).is_none());
}

#[test]
fn diatonic_unknown_quality_prints_question_mark() {
    // Alteriert: auf manchen Stufen ergibt sich kein bekannter Vierklang oder Dreiklang.
    let chords = diatonic_chords(Scale::new(C, ScaleKind::HungarianMinor), false).unwrap();
    for d in chords {
        if d.quality.is_none() {
            assert!(d.to_string().ends_with('?'));
            assert!(d.chord().is_none());
        }
    }
}

// Stimmführung

fn total_motion(a: &[u8], b: &[u8]) -> i32 {
    // Bewegung zwischen gleich langen, sortierten Stimmen.
    a.iter()
        .zip(b)
        .map(|(&x, &y)| (x as i32 - y as i32).abs())
        .sum()
}

#[test]
fn voice_leading_c_to_f_keeps_common_tone() {
    let c = [60u8, 64, 67];
    let f = nearest_voicing(&c, Chord::new(F, ChordQuality::Major));
    assert_eq!(
        f.to_vec(),
        [60, 65, 69],
        "zweite Umkehrung von F, C bleibt liegen"
    );
    assert_eq!(total_motion(&c, &f), 3);
}

#[test]
fn voice_leading_c_to_g() {
    let c = [60u8, 64, 67];
    let g = nearest_voicing(&c, Chord::new(G, ChordQuality::Major));
    assert_eq!(g.to_vec(), [59, 62, 67]);
    assert_eq!(total_motion(&c, &g), 3);
}

#[test]
fn voice_leading_is_no_worse_than_root_position() {
    let progression = [
        Chord::new(C, ChordQuality::Major),
        Chord::new(A, ChordQuality::Minor),
        Chord::new(F, ChordQuality::Major),
        Chord::new(G, ChordQuality::Dominant7),
        Chord::new(C, ChordQuality::Major7),
    ];
    let mut prev = nearest_voicing(&[], progression[0]).to_vec();
    for chord in &progression[1..] {
        let next = nearest_voicing(&prev, *chord);
        assert_eq!(PcSet::from_notes(&next), chord.pcs());
        for base in 48..60u8 {
            if PitchClass::from_note(base) != chord.root {
                continue;
            }
            let plain = chord.notes(base);
            let cost = |n: &[u8]| -> i32 {
                let d = |a: &[u8], b: &[u8]| -> i32 {
                    a.iter()
                        .map(|&x| {
                            b.iter()
                                .map(|&y| (x as i32 - y as i32).abs())
                                .min()
                                .unwrap()
                        })
                        .sum()
                };
                d(n, &prev) + d(&prev, n)
            };
            assert!(cost(&next) <= cost(&plain));
        }
        prev = next.to_vec();
    }
}

#[test]
fn voice_leading_without_previous_is_centered() {
    let v = nearest_voicing(&[], Chord::new(C, ChordQuality::Major));
    assert!(v[0] >= 48 && *v.last().unwrap() <= 79);
    assert_eq!(
        PcSet::from_notes(&v),
        Chord::new(C, ChordQuality::Major).pcs()
    );
}

#[test]
fn voice_leading_same_chord_stays_put() {
    let c = [64u8, 67, 72];
    let again = nearest_voicing(&c, Chord::new(C, ChordQuality::Major));
    assert_eq!(again.to_vec(), c);
}

#[test]
fn voice_leading_with_slash_bass() {
    let prev = [60u8, 64, 67];
    let v = nearest_voicing(&prev, Chord::new(G, ChordQuality::Major).with_bass(B));
    assert_eq!(PitchClass::from_note(v[0]), B);
    assert_eq!(v.len(), 4);
    assert_eq!(
        PcSet::from_notes(&v),
        Chord::new(G, ChordQuality::Major).pcs()
    );
}

#[test]
fn voice_leading_extremes_stay_in_midi() {
    let low = nearest_voicing(&[0, 4], Chord::new(C, ChordQuality::Major));
    assert!(low.iter().all(|&n| n <= 127));
    let high = nearest_voicing(&[120, 127], Chord::new(G, ChordQuality::Dominant13));
    assert!(high.iter().all(|&n| n <= 127));
    assert!(!high.is_empty());
}

#[test]
fn the_order_of_chord_qualities_is_fixed_for_project_files() {
    // Die Projektdatei speichert den Index in `ALL` (ADR 0042): nur anhängen, nie umordnen.
    const SYMBOLS: [&str; 30] = [
        "", "m", "dim", "aug", "sus2", "sus4", "5", "7", "maj7", "m7", "mMaj7", "dim7", "m7b5",
        "7#5", "7sus4", "6", "m6", "add9", "madd9", "6/9", "9", "maj9", "m9", "7b9", "7#9", "11",
        "m11", "13", "maj13", "m13",
    ];
    for (index, symbol) in SYMBOLS.iter().enumerate() {
        assert_eq!(ChordQuality::ALL[index].symbol(), *symbol, "{index}");
    }
}
