//! Benennung erkannter Akkorde und Tonarten für das Akkord Panel.

use rustdaw_analysis::{Chord, Key, Mode, Quality, chord_label, key_label};

fn chord(root: u8, quality: Quality) -> Chord {
    Chord { root, quality }
}

fn key(tonic: u8, mode: Mode) -> Key {
    Key {
        tonic,
        mode,
        correlation: 0.9,
    }
}

#[test]
fn qualities_get_their_usual_symbols() {
    let cases = [
        (Quality::Major, "C"),
        (Quality::Minor, "Cm"),
        (Quality::Dominant7, "C7"),
        (Quality::Major7, "Cmaj7"),
        (Quality::Minor7, "Cm7"),
        (Quality::Diminished, "Cdim"),
        (Quality::Augmented, "Caug"),
        (Quality::Sus2, "Csus2"),
        (Quality::Sus4, "Csus4"),
    ];
    for (quality, expected) in cases {
        assert_eq!(chord_label(chord(0, quality), None), expected);
    }
}

#[test]
fn without_a_key_black_keys_are_sharps() {
    assert_eq!(chord_label(chord(10, Quality::Major), None), "A#");
    assert_eq!(chord_label(chord(1, Quality::Minor), None), "C#m");
}

#[test]
fn flat_keys_spell_with_flats() {
    // F Dur und D Moll haben ein B.
    let f_major = Some(key(5, Mode::Major));
    let d_minor = Some(key(2, Mode::Minor));
    assert_eq!(chord_label(chord(10, Quality::Major), f_major), "Bb");
    assert_eq!(chord_label(chord(10, Quality::Major), d_minor), "Bb");
    assert_eq!(chord_label(chord(3, Quality::Major7), d_minor), "Ebmaj7");
}

#[test]
fn sharp_keys_spell_with_sharps() {
    let g_major = Some(key(7, Mode::Major));
    assert_eq!(chord_label(chord(6, Quality::Dominant7), g_major), "F#7");
    let e_minor = Some(key(4, Mode::Minor));
    assert_eq!(chord_label(chord(1, Quality::Diminished), e_minor), "C#dim");
}

#[test]
fn c_major_and_a_minor_stay_natural() {
    let c_major = Some(key(0, Mode::Major));
    assert_eq!(chord_label(chord(9, Quality::Minor), c_major), "Am");
    assert_eq!(chord_label(chord(7, Quality::Dominant7), c_major), "G7");
}

#[test]
fn key_labels_are_root_and_mode_in_german() {
    assert_eq!(key_label(key(0, Mode::Major)), "C Dur");
    assert_eq!(key_label(key(9, Mode::Minor)), "A Moll");
    assert_eq!(key_label(key(10, Mode::Major)), "Bb Dur");
    assert_eq!(key_label(key(6, Mode::Major)), "F# Dur");
    assert_eq!(key_label(key(0, Mode::Minor)), "C Moll");
    assert_eq!(key_label(key(7, Mode::Minor)), "G Moll");
}

#[test]
fn roots_above_eleven_wrap() {
    assert_eq!(chord_label(chord(12, Quality::Major), None), "C");
}
