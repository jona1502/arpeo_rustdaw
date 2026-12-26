//! Takes und Comp auf der Song Seite: was die Zeitleiste meldet, ändert das Projekt in einem
//! Schritt, direkte Edits an Clips eines Comps gelten nicht.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{Entity, TestAppContext, VisualTestContext};
use rustdaw_model::{
    AssetId, ClipId, Project, Rgb, Take, TakeGroup, TakeGroupId, Tick, Track, TrackId, TrackKind,
};

use super::super::{SongEvent, TakeFiles, TakeJob};
use super::*;
use crate::history::Edit;
use crate::song::comp::{fill_gaps, put_at};
use crate::song::comp_edit::{CompKind, create_group};
use crate::song::comp_guard::BLOCKED;
use crate::song::import::{AudioInfo, Probed, RecordedFile};
use crate::song::loop_takes::LoopTiming;
use crate::song::record_place::TakeTiming;
use crate::theme::Theme;
use crate::timeline::edit::{ClipEditKind, ClipPlacement, ReplaceClipEdit};
use crate::timeline::group::GroupClipEdit;
use crate::timeline::view::TimelineEvent;

type Events = Rc<RefCell<Vec<SongEvent>>>;

/// Spur mit einer Gruppe 1920..9600 aus zwei Takes, im Comp der zweite.
fn project() -> (Project, TrackId, TakeGroupId) {
    let mut p = Project::new("t");
    let id = p.next_track_id();
    let mut track = Track::new(id, "Gitarre", Rgb(1, 2, 3), TrackKind::Audio);
    track.rec_arm = true;
    p.tracks.push(track);
    let gid = p.next_take_group_id();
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
        id: gid,
        start: Tick(1920),
        length: Tick(7680),
        takes,
        comp: Vec::new(),
    };
    fill_gaps(&mut group, Tick(10));
    let change = create_group(&mut p, id, group).expect("Gruppe");
    CompEdit {
        kind: CompKind::Record,
        changes: vec![change],
        new_track: None,
    }
    .apply_project(&mut p);
    (p, id, gid)
}

fn page(cx: &mut TestAppContext) -> (Entity<SongPage>, &mut VisualTestContext, Events) {
    let (p, ..) = project();
    let events = Events::default();
    let (page, cx) = cx.add_window_view(|_, cx| SongPage::with_project(p, Theme::dark(), cx));
    let sink = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&page, move |_, event: &SongEvent, _| {
            sink.borrow_mut().push(event.clone())
        })
        .detach();
    });
    (page, cx, events)
}

/// Lässt die Zeitleiste `event` melden.
fn timeline(page: &Entity<SongPage>, cx: &mut VisualTestContext, event: TimelineEvent) {
    let view = page.read_with(cx, |p, _| p.timeline.clone());
    view.update(cx, |_, cx| cx.emit(event));
    cx.run_until_parked();
}

fn current(page: &Entity<SongPage>, cx: &mut VisualTestContext) -> Project {
    page.read_with(cx, |p, _| p.project().clone())
}

fn derived(p: &Project) -> ClipPlacement {
    ClipPlacement {
        track: p.tracks[0].id,
        index: 0,
        clip: p.tracks[0].clips[0].clone(),
    }
}

fn comp_edits(events: &Events) -> Vec<CompEdit> {
    events
        .borrow()
        .iter()
        .filter_map(|e| match e {
            SongEvent::CompEdit(edit) => Some((**edit).clone()),
            _ => None,
        })
        .collect()
}

fn blocked(events: &Events) -> usize {
    events
        .borrow()
        .iter()
        .filter(|e| matches!(e, SongEvent::Status(s) if s == BLOCKED))
        .count()
}

/// Weder ein Edit noch eine Anfrage an die Shell.
fn only_hints(events: &Events) -> bool {
    events
        .borrow()
        .iter()
        .all(|e| matches!(e, SongEvent::Status(_)))
}

#[gpui::test]
fn direct_edits_of_a_comp_clip_are_refused_with_a_hint(cx: &mut TestAppContext) {
    let (page, cx, events) = page(cx);
    let before = current(&page, cx);
    let delete = ReplaceClipEdit {
        kind: ClipEditKind::Delete,
        before: Some(derived(&before)),
        after: None,
        also: None,
    };
    timeline(&page, cx, TimelineEvent::Edit(Box::new(delete.clone())));
    let group = GroupClipEdit {
        kind: ClipEditKind::Delete,
        edits: vec![delete],
    };
    timeline(&page, cx, TimelineEvent::GroupEdit(Box::new(group)));
    let clip = derived(&before).clip.id;
    timeline(&page, cx, TimelineEvent::StretchClip { clip });
    timeline(&page, cx, TimelineEvent::AlignClips { clips: vec![clip] });
    assert_eq!(current(&page, cx).tracks, before.tracks);
    assert_eq!(blocked(&events), 4);
    assert!(only_hints(&events), "{:?}", events.borrow());
}

#[gpui::test]
fn a_duplicate_of_a_comp_clip_is_a_normal_clip(cx: &mut TestAppContext) {
    let (page, cx, _) = page(cx);
    let mut copy = derived(&current(&page, cx));
    copy.index = 1;
    copy.clip.id = ClipId(500);
    copy.clip.start = Tick(20_000);
    let edit = ReplaceClipEdit {
        kind: ClipEditKind::Duplicate,
        before: None,
        after: Some(copy),
        also: None,
    };
    timeline(&page, cx, TimelineEvent::Edit(Box::new(edit)));
    let after = current(&page, cx);
    let links: Vec<bool> = after.tracks[0]
        .clips
        .iter()
        .map(|c| c.comp_of.is_some())
        .collect();
    assert_eq!(links, [true, false]);
}

#[gpui::test]
fn a_comp_change_from_the_lanes_is_one_step_and_reverts(cx: &mut TestAppContext) {
    let (page, cx, events) = page(cx);
    let before = current(&page, cx);
    let group = &before.tracks[0].take_groups[0];
    let new = put_at(group, group.takes[0].id, Tick(3000), Tick(10));
    timeline(
        &page,
        cx,
        TimelineEvent::Comp {
            track: before.tracks[0].id,
            group: Box::new(new),
            kind: CompKind::Select,
        },
    );
    let edits = comp_edits(&events);
    assert_eq!(edits.len(), 1);
    let mut after = current(&page, cx);
    assert_eq!(after.tracks[0].clips[0].name, "Take 1");
    edits[0].revert_project(&mut after);
    assert_eq!(after.tracks, before.tracks);
}

#[gpui::test]
fn dissolve_from_the_clip_menu_keeps_the_clips(cx: &mut TestAppContext) {
    let (page, cx, events) = page(cx);
    let before = current(&page, cx);
    let track = before.tracks[0].id;
    let group = before.tracks[0].take_groups[0].id;
    timeline(&page, cx, TimelineEvent::DissolveComp { track, group });
    let mut after = current(&page, cx);
    assert!(after.tracks[0].take_groups.is_empty());
    assert_eq!(after.tracks[0].clips.len(), before.tracks[0].clips.len());
    assert!(after.tracks[0].clips[0].comp_of.is_none());
    let edits = comp_edits(&events);
    assert_eq!(edits.len(), 1);
    edits[0].revert_project(&mut after);
    assert_eq!(after.tracks, before.tracks);
}

#[gpui::test]
fn the_take_lanes_open_and_close_without_a_history_step(cx: &mut TestAppContext) {
    let (page, cx, events) = page(cx);
    let rows = |page: &Entity<SongPage>, cx: &mut VisualTestContext| {
        page.read_with(cx, |p, cx| p.timeline.read(cx).project().tracks.len())
    };
    let track = current(&page, cx).tracks[0].id;
    let closed = rows(&page, cx);
    page.update(cx, |p, cx| p.toggle_takes(track, cx));
    assert_eq!(rows(&page, cx), closed + 3);
    assert_eq!(
        page.read_with(cx, |p, _| p.takes_menu_state(track)),
        Some(true)
    );
    page.update(cx, |p, cx| p.toggle_takes(track, cx));
    assert_eq!(rows(&page, cx), closed);
    assert!(events.borrow().is_empty());
}

#[gpui::test]
fn a_loop_recording_adds_the_takes_in_one_step_and_opens_the_lanes(cx: &mut TestAppContext) {
    let (page, cx, events) = page(cx);
    let before = current(&page, cx);
    let file = Probed {
        path: PathBuf::from("/r/rec.wav"),
        result: Ok(AudioInfo {
            duration_seconds: 10.0,
            peaks: vec![0.5],
            detail: None,
        }),
    };
    let timing = LoopTiming {
        range: (Tick(19_200), Tick(26_880)),
        start: Tick(19_200),
        lead_seconds: 0.0,
        wait_seconds: 0.0,
    };
    let done = page.update(cx, |p, cx| {
        let file = RecordedFile::for_armed(&p.project, file);
        p.finish_loop_recording(&[file], timing, None, cx).is_some()
    });
    cx.run_until_parked();
    assert!(done);
    let mut after = current(&page, cx);
    assert_eq!(after.tracks[0].take_groups.len(), 2);
    let track = after.tracks[0].id;
    assert_eq!(
        page.read_with(cx, |p, _| p.takes_menu_state(track)),
        Some(true)
    );
    let edits = comp_edits(&events);
    assert_eq!(edits.len(), 1);
    edits[0].revert_project(&mut after);
    assert_eq!(after.tracks, before.tracks);
}

#[gpui::test]
fn a_loop_recording_after_a_count_in_skips_the_waiting_time_in_the_file(cx: &mut TestAppContext) {
    let (page, cx, _) = page(cx);
    let file = Probed {
        path: PathBuf::from("/r/rec.wav"),
        result: Ok(AudioInfo {
            duration_seconds: 10.0,
            peaks: vec![0.5],
            detail: None,
        }),
    };
    // 2 s Vorzähler, dann zwei Durchgänge von je 4 s.
    let timing = TakeTiming {
        start: Tick(19_200),
        lead_micros: 0,
        wait_micros: 2_000_000,
    };
    let range = Some((Tick(19_200), Tick(26_880)));
    page.update(cx, |p, cx| {
        let job = TakeJob {
            files: TakeFiles::Armed(file.path.clone()),
            timing,
            punch: None,
            looped: range,
            note: None,
        };
        p.finish_recording(vec![file], job, cx);
    });
    cx.run_until_parked();
    let after = current(&page, cx);
    let offsets: Vec<Tick> = after.tracks[0].take_groups[1]
        .takes
        .iter()
        .map(|t| t.offset)
        .collect();
    assert_eq!(offsets, [Tick(3840), Tick(11_520)]);
}
