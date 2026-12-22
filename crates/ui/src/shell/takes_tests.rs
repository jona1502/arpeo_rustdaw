//! Takes und Comp mit der Historie der Shell: jeder Befehl ist genau ein Schritt für Rückgängig
//! und Wiederholen (ADR 0038).

use gpui::{Entity, TestAppContext, VisualTestContext};
use rustdaw_model::{
    AssetId, Project, Rgb, Take, TakeGroup, TakeGroupId, TakeId, Tick, Track, TrackId, TrackKind,
};

use super::*;
use crate::history::Edit;
use crate::mock::{MockEngine, demo_rows};
use crate::song::comp::fill_gaps;
use crate::song::comp_edit::{CompEdit, CompKind, create_group};

/// Legt in das Projekt der Seite eine Spur mit zwei Takes.
fn open(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    let rows = demo_rows();
    let link = Box::new(MockEngine::new(rows.clone()));
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, rows, cx));
    shell.update(cx, |shell, cx| {
        shell.song_page.update(cx, |page, cx| {
            add_group(page.project_mut());
            page.project_edited(cx);
        });
    });
    cx.run_until_parked();
    (shell, cx)
}

fn add_group(p: &mut Project) {
    let id = p.next_track_id();
    p.tracks
        .push(Track::new(id, "T", Rgb(1, 2, 3), TrackKind::Audio));
    let takes: Vec<Take> = (0..2)
        .map(|i| Take {
            id: p.next_take_id(),
            name: format!("Take {}", i + 1),
            asset: AssetId(0),
            offset: Tick(7680 * i),
            lead: Tick::ZERO,
            length: Tick(7680),
            gain_db: 0.0,
        })
        .collect();
    let mut group = TakeGroup {
        id: p.next_take_group_id(),
        start: Tick(1920),
        length: Tick(7680),
        takes,
        comp: Vec::new(),
    };
    fill_gaps(&mut group, Tick(10));
    let change = create_group(p, id, group).expect("Gruppe");
    CompEdit {
        kind: CompKind::Record,
        changes: vec![change],
        new_track: None,
    }
    .apply_project(p);
}

fn tracks(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<Track> {
    shell.read_with(cx, |shell, cx| {
        shell.song_page.read(cx).project().tracks.clone()
    })
}

/// Führt `act` aus und prüft: ein Rückgängig stellt genau den Stand davor her, ein
/// Wiederholen genau den danach.
fn one_step(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    act: impl FnOnce(&mut SongPage, TrackId, TakeGroupId, [TakeId; 2], &mut Context<SongPage>),
) {
    let before = tracks(shell, cx);
    let track = before.last().expect("Spur").clone();
    let (mine, group) = (track.id, &track.take_groups[0]);
    let ids = [group.takes[0].id, group.takes[1].id];
    let group = group.id;
    shell.update(cx, |shell, cx| {
        shell
            .song_page
            .update(cx, |page, cx| act(page, mine, group, ids, cx));
    });
    cx.run_until_parked();
    let after = tracks(shell, cx);
    assert_ne!(after, before);
    shell.update(cx, |shell, cx| shell.undo(cx));
    cx.run_until_parked();
    assert_eq!(tracks(shell, cx), before, "Rückgängig");
    shell.update(cx, |shell, cx| shell.redo(cx));
    cx.run_until_parked();
    assert_eq!(tracks(shell, cx), after, "Wiederholen");
}

#[gpui::test]
#[ignore = "implemented in next commit"]
fn dissolve_is_one_undo_step(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    one_step(&shell, cx, |page, track, group, _, cx| {
        page.dissolve_comp(track, group, cx)
    });
}

#[gpui::test]
#[ignore = "implemented in next commit"]
fn deleting_a_take_is_one_undo_step(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    one_step(&shell, cx, |page, track, group, [_, second], cx| {
        page.delete_take(track, group, second, cx)
    });
}

#[gpui::test]
#[ignore = "implemented in next commit"]
fn a_take_as_its_own_track_is_one_undo_step(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    one_step(&shell, cx, |page, track, group, [first, _], cx| {
        page.take_as_track(track, group, first, cx)
    });
}

#[gpui::test]
#[ignore = "implemented in next commit"]
fn a_duplicated_track_keeps_its_own_group_in_one_step(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    one_step(&shell, cx, |page, track, _, _, cx| {
        page.duplicate_track(track, cx)
    });
    let tracks = tracks(&shell, cx);
    let [.., original, copy] = tracks.as_slice() else {
        panic!("keine Kopie");
    };
    let (a, b) = (&original.take_groups[0], &copy.take_groups[0]);
    assert_ne!(a.id, b.id);
    assert_ne!(a.takes[0].id, b.takes[0].id);
    assert!(copy.clips.iter().all(|c| c.comp_of == Some(b.id)));
}
