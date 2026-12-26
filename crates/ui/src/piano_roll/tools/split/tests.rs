use super::*;
use rustdaw_model::Tick;

fn n(start: u64, length: u64, pitch: u8, velocity: u8) -> Note {
    Note {
        start: Tick(start),
        length: Tick(length),
        pitch,
        velocity,
    }
}

#[test]
fn a_note_becomes_equal_parts_and_all_parts_are_selected() {
    let notes = vec![n(0, 240, 42, 90), n(240, 240, 42, 70), n(480, 240, 42, 90)];
    let out = split(&notes, &[1], 3);
    assert_eq!(
        out.notes,
        vec![
            n(0, 240, 42, 90),
            n(240, 80, 42, 70),
            n(320, 80, 42, 70),
            n(400, 80, 42, 70),
            n(480, 240, 42, 90),
        ]
    );
    assert_eq!(out.selected, vec![1, 2, 3]);
}

#[test]
fn an_uneven_length_leaves_no_gap_and_no_overlap() {
    for parts in PARTS {
        let out = split(&[n(100, 101, 60, 100)], &[0], parts);
        assert_eq!(out.notes.len(), usize::from(parts));
        let mut at = 100;
        for note in &out.notes {
            assert_eq!(note.start.0, at, "{parts} Teile");
            assert!(note.length.0.abs_diff(101 / u64::from(parts)) <= 1);
            at += note.length.0;
        }
        assert_eq!(at, 201);
    }
}

#[test]
fn chords_are_cut_together_and_stay_sorted() {
    let out = split(&[n(0, 100, 60, 90), n(0, 100, 64, 80)], &[0, 1], 2);
    assert_eq!(
        out.notes,
        vec![
            n(0, 50, 60, 90),
            n(0, 50, 64, 80),
            n(50, 50, 60, 90),
            n(50, 50, 64, 80),
        ]
    );
    assert_eq!(out.selected, vec![0, 1, 2, 3]);
}

#[test]
fn a_note_shorter_than_its_parts_and_bad_indices_stay_as_they_are() {
    let notes = vec![n(0, 5, 60, 90)];
    let out = split(&notes, &[0, 9], 8);
    assert_eq!(out.notes, notes);
    assert_eq!(out.selected, vec![0]);
    assert_eq!(split(&notes, &[0], 0).notes, notes);
}

#[test]
fn only_the_offered_digits_are_keys() {
    let keys: Vec<u8> = (0..=9)
        .filter_map(|d: u8| parts_of(&d.to_string()))
        .collect();
    assert_eq!(keys, PARTS);
    assert_eq!(parts_of("a"), None);
}
