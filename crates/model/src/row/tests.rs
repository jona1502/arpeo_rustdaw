use super::*;
use crate::{Project, Rgb, Track, TrackId, TrackKind};

/// Projekt mit Spuren aus (Name, Art, Hauptspur als Index, gemerkte Zeile).
fn project(tracks: &[(TrackKind, Option<u32>, Option<u32>)]) -> Project {
    let mut p = Project::new("t");
    for &(kind, parent, row) in tracks {
        let id = p.next_track_id();
        let mut track = Track::new(id, format!("T{}", id.0), Rgb(1, 2, 3), kind);
        track.parent = parent.map(TrackId);
        track.row = row;
        p.tracks.push(track);
    }
    p
}

fn audio(row: Option<u32>) -> (TrackKind, Option<u32>, Option<u32>) {
    (TrackKind::Audio, None, row)
}

fn layer(main: u32) -> (TrackKind, Option<u32>, Option<u32>) {
    (TrackKind::Audio, Some(main), None)
}

const BUS: (TrackKind, Option<u32>, Option<u32>) = (TrackKind::Bus, None, None);

fn rows(p: &Project) -> Vec<(u32, u32)> {
    p.track_rows()
        .into_iter()
        .map(|(id, row)| (id.0, row))
        .collect()
}

#[test]
fn a_track_without_a_row_is_saved_as_before() {
    let p = project(&[audio(None)]);
    assert_eq!(p.tracks[0].row, None);
    let json = serde_json::to_string(&p).expect("speichern");
    assert!(!json.contains("\"row\""), "{json}");
    let back: Project = serde_json::from_str(&json).expect("laden");
    assert_eq!(back, p);
}

#[test]
fn a_remembered_row_survives_saving_and_loading() {
    let p = project(&[audio(Some(19))]);
    let json = serde_json::to_string(&p).expect("speichern");
    assert!(json.contains("\"row\":19"), "{json}");
    let back: Project = serde_json::from_str(&json).expect("laden");
    assert_eq!(back, p);
}

#[test]
fn without_remembered_rows_the_tracks_are_counted_through() {
    let p = project(&[audio(None), audio(None), audio(None)]);
    assert_eq!(rows(&p), [(0, 0), (1, 1), (2, 2)]);
    assert!(!p.has_stored_rows());
    assert!(Project::new("leer").track_rows().is_empty());
}

#[test]
fn remembered_rows_leave_gaps_and_the_others_follow() {
    let p = project(&[audio(Some(2)), audio(None), audio(Some(19)), audio(None)]);
    assert_eq!(rows(&p), [(0, 2), (1, 3), (2, 19), (3, 20)]);
    assert!(p.has_stored_rows());
}

#[test]
fn doubled_and_too_small_rows_resolve_in_list_order() {
    let p = project(&[
        audio(Some(5)),
        audio(Some(5)),
        audio(Some(1)),
        audio(Some(7)),
    ]);
    assert_eq!(rows(&p), [(0, 5), (1, 6), (2, 7), (3, 8)]);
}

#[test]
fn a_huge_row_from_a_file_is_limited() {
    let p = project(&[audio(Some(u32::MAX)), audio(None)]);
    assert_eq!(rows(&p), [(0, MAX_ROW), (1, MAX_ROW + 1)]);
}

#[test]
fn buses_and_sub_tracks_take_no_row() {
    // Bus mitten in der Liste, Unterspur mit einem Wert, der nicht zählt.
    let mut p = project(&[audio(None), layer(0), BUS, audio(None)]);
    p.tracks[1].row = Some(50);
    p.tracks[2].row = Some(60);
    assert_eq!(rows(&p), [(0, 0), (3, 1)]);
    assert!(!p.has_stored_rows());
}

#[test]
fn a_new_track_goes_before_the_first_track_below_the_target_row() {
    let p = project(&[
        audio(None),
        layer(0),
        audio(Some(10)),
        layer(2),
        audio(None),
        BUS,
    ]);
    // Zwischen den beiden Familien: hinter die Unterspur der ersten.
    assert_eq!(p.row_insert_index(1), Some(2));
    assert_eq!(p.row_insert_index(9), Some(2));
    // Unter allen: hinter die letzte normale Spur, vor die Busse.
    assert_eq!(p.row_insert_index(12), Some(5));
    assert_eq!(p.row_insert_index(99), Some(5));
    // Belegte Zeilen.
    assert_eq!(p.row_insert_index(0), None);
    assert_eq!(p.row_insert_index(10), None);
    assert_eq!(p.row_insert_index(11), None);
}

#[test]
fn the_insert_position_lands_exactly_on_the_free_row() {
    let base = project(&[audio(Some(3)), audio(None), audio(Some(8)), audio(None)]);
    for target in [0, 2, 5, 7, 10, 30] {
        let mut p = base.clone();
        let at = p.row_insert_index(target).expect("frei");
        let id = p.next_track_id();
        let mut track = Track::new(id, "neu", Rgb(1, 2, 3), TrackKind::Audio);
        track.row = Some(target);
        p.tracks.insert(at, track);
        let after = p.track_rows();
        assert!(after.contains(&(id, target)), "Zeile {target}: {after:?}");
        for entry in base.track_rows() {
            assert!(after.contains(&entry), "Zeile {target}: {after:?}");
        }
    }
    assert_eq!(Project::new("leer").row_insert_index(4), Some(0));
    assert_eq!(project(&[BUS]).row_insert_index(4), Some(0));
}

#[test]
fn pinned_rows_write_only_what_is_needed_and_go_back_exactly() {
    let mut p = project(&[audio(None), audio(None), audio(Some(9))]);
    let before = p.clone();
    // Die erste Spur bleibt, die zweite muss auf Zeile 4, die dritte steht schon auf 9.
    let wanted = [(TrackId(0), 0), (TrackId(1), 4), (TrackId(2), 9)];
    let changes = p.pin_rows(&wanted);
    assert_eq!(
        changes,
        [RowChange {
            track: TrackId(1),
            old: None,
            new: Some(4),
        }]
    );
    assert_eq!(p, before, "nur gerechnet");
    p.set_rows(&changes, true);
    assert_eq!(p.track_rows(), wanted);
    p.set_rows(&changes, false);
    assert_eq!(p, before);
}

#[test]
fn rows_cannot_be_heard() {
    let old = project(&[audio(None)]);
    let mut new = old.clone();
    new.tracks[0].row = Some(7);
    assert_ne!(new, old, "ungespeichert");
    new.adopt_silent(&old);
    assert_eq!(new, old);
}
