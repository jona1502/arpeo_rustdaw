//! Die gemerkte Zeile je Spur beim Anlegen, Umsortieren, Löschen und Duplizieren.

use rustdaw_model::{Project, Rgb, Track, TrackId, TrackKind};

use crate::history::{AddTrackEdit, Edit};
use crate::song::track_ops::{delete_edit, detach_edit, duplicate_edit, move_edit};

const COLOR: Rgb = Rgb(9, 9, 9);

/// Projekt mit einer normalen Audio Spur je Eintrag, mit ihrer gemerkten Zeile.
fn project(rows: &[Option<u32>]) -> Project {
    let mut p = Project::new("t");
    for &row in rows {
        add(&mut p, TrackKind::Audio, None, row);
    }
    p
}

fn add(p: &mut Project, kind: TrackKind, parent: Option<TrackId>, row: Option<u32>) -> TrackId {
    let id = p.next_track_id();
    let mut track = Track::new(id, format!("T{}", id.0), Rgb(1, 2, 3), kind);
    track.parent = parent;
    track.row = row;
    p.tracks.push(track);
    id
}

/// Kennung und Zeile der normalen Spuren.
fn rows(p: &Project) -> Vec<(u32, u32)> {
    p.track_rows()
        .into_iter()
        .map(|(id, row)| (id.0, row))
        .collect()
}

fn stored(p: &Project) -> Vec<Option<u32>> {
    p.tracks.iter().map(|t| t.row).collect()
}

/// Wendet den Edit an, nimmt ihn zurück und wiederholt ihn: beides muss exakt sein.
fn apply(p: &mut Project, edit: &dyn Edit) {
    let before = p.clone();
    edit.apply_project(p);
    let after = p.clone();
    edit.revert_project(p);
    assert_eq!(*p, before, "Undo");
    edit.apply_project(p);
    assert_eq!(*p, after, "Redo");
}

fn new_track(p: &mut Project, row: Option<u32>) -> AddTrackEdit {
    let id = p.next_track_id();
    let mut track = Track::new(id, "neu", COLOR, TrackKind::Audio);
    track.row = row;
    AddTrackEdit { track }
}

#[test]
fn a_new_track_with_a_row_lands_there() {
    let mut p = project(&[None, Some(20)]);
    let bus = add(&mut p, TrackKind::Bus, None, None);
    let edit = new_track(&mut p, Some(5));
    let id = edit.track.id;
    apply(&mut p, &edit);
    assert_eq!(rows(&p), [(0, 0), (id.0, 5), (1, 20)]);
    assert_eq!(p.tracks.last().map(|t| t.id), Some(bus));
}

#[test]
fn a_new_track_without_a_row_follows_the_last_one() {
    let mut p = project(&[None, Some(20)]);
    let edit = new_track(&mut p, None);
    let id = edit.track.id.0;
    apply(&mut p, &edit);
    assert_eq!(rows(&p), [(0, 0), (1, 20), (id, 21)]);
}

#[test]
fn moving_keeps_the_occupied_rows() {
    let mut p = project(&[Some(2), None, Some(10)]);
    let edit = move_edit(&p, TrackId(2), 0).expect("verschieben");
    apply(&mut p, &edit);
    assert_eq!(rows(&p), [(2, 2), (0, 3), (1, 10)]);
    // Und wieder nach unten.
    let edit = move_edit(&p, TrackId(2), 3).expect("verschieben");
    apply(&mut p, &edit);
    assert_eq!(rows(&p), [(0, 2), (1, 3), (2, 10)]);
}

#[test]
fn moving_without_remembered_rows_writes_none() {
    let mut p = project(&[None, None, None]);
    let edit = move_edit(&p, TrackId(2), 0).expect("verschieben");
    apply(&mut p, &edit);
    assert_eq!(stored(&p), [None, None, None]);
}

#[test]
fn moving_a_family_counts_one_row() {
    let mut p = project(&[Some(4)]);
    add(&mut p, TrackKind::Audio, Some(TrackId(0)), None);
    let other = add(&mut p, TrackKind::Audio, None, Some(12));
    let edit = move_edit(&p, other, 0).expect("verschieben");
    apply(&mut p, &edit);
    assert_eq!(rows(&p), [(2, 4), (0, 12)]);
}

#[test]
fn moving_a_send_track_changes_no_row() {
    let mut p = project(&[Some(4)]);
    let first = add(&mut p, TrackKind::Bus, None, None);
    let second = add(&mut p, TrackKind::Bus, None, None);
    let before = stored(&p);
    let edit = move_edit(&p, second, 1).expect("verschieben");
    apply(&mut p, &edit);
    assert_eq!(p.tracks[1].id, second);
    assert_eq!(p.tracks[2].id, first);
    assert_eq!(stored(&p), [before[0], None, None]);
}

#[test]
fn deleting_leaves_a_gap() {
    let mut p = project(&[Some(3), None, None, Some(9)]);
    let edit = delete_edit(&p, TrackId(1)).expect("löschen");
    apply(&mut p, &edit);
    assert_eq!(rows(&p), [(0, 3), (2, 5), (3, 9)]);
    // Die Spur, die den einzigen Wert trug, ist weg: die anderen bleiben trotzdem.
    let mut p = project(&[Some(5), None, None]);
    let edit = delete_edit(&p, TrackId(0)).expect("löschen");
    apply(&mut p, &edit);
    assert_eq!(rows(&p), [(1, 6), (2, 7)]);
}

#[test]
fn deleting_without_remembered_rows_writes_none() {
    let mut p = project(&[None, None, None]);
    let edit = delete_edit(&p, TrackId(0)).expect("löschen");
    apply(&mut p, &edit);
    assert_eq!(stored(&p), [None, None]);
}

#[test]
fn a_copy_takes_the_next_row() {
    let mut p = project(&[Some(3), Some(10)]);
    let edit = duplicate_edit(&mut p, TrackId(0), COLOR).expect("kopieren");
    let copy = edit.track.id.0;
    assert_eq!(edit.track.row, None);
    apply(&mut p, &edit);
    assert_eq!(rows(&p), [(0, 3), (copy, 4), (1, 10)]);
}

#[test]
fn a_copy_pushes_only_the_tracks_in_its_way() {
    let mut p = project(&[Some(3), Some(4), None, Some(9)]);
    let edit = duplicate_edit(&mut p, TrackId(0), COLOR).expect("kopieren");
    let copy = edit.track.id.0;
    apply(&mut p, &edit);
    assert_eq!(rows(&p), [(0, 3), (copy, 4), (1, 5), (2, 6), (3, 9)]);
    // Wird die Kopie gelöscht, bleiben die verschobenen Spuren, wo sie jetzt sind.
    let edit = delete_edit(&p, TrackId(copy)).expect("löschen");
    apply(&mut p, &edit);
    assert_eq!(rows(&p), [(0, 3), (1, 5), (2, 6), (3, 9)]);
}

#[test]
fn a_detached_sub_track_takes_the_next_row() {
    let mut p = project(&[Some(3)]);
    let layer = add(&mut p, TrackKind::Audio, Some(TrackId(0)), None);
    let other = add(&mut p, TrackKind::Audio, None, Some(8));
    let edit = detach_edit(&p, layer).expect("lösen");
    apply(&mut p, &edit);
    assert_eq!(rows(&p), [(0, 3), (layer.0, 4), (other.0, 8)]);
}
