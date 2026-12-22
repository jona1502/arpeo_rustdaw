use rustdaw_model::{
    AssetId, Clip, ClipContent, ClipId, MoveMode, Project, Rgb, Section, SectionId, Tick, Track,
    TrackId, TrackKind,
};

use super::*;
use crate::history::History;
use crate::timeline::arrange::SECTION_COLOR;
use crate::timeline::edit::{ClipEditKind, ClipPlacement, ReplaceClipEdit};

const BAR: u64 = 3840;

fn section(id: u32, name: &str, start_bar: u64, bars: u64) -> Section {
    Section {
        id: SectionId(id),
        name: name.into(),
        start: Tick(start_bar * BAR),
        length: Tick(bars * BAR),
        color: SECTION_COLOR,
    }
}

fn clip(id: u32, asset: u32, start_bar: u64, bars: u64) -> Clip {
    Clip {
        comp_of: None,
        id: ClipId(id),
        start: Tick(start_bar * BAR),
        length: Tick(bars * BAR),
        offset: Tick::ZERO,
        name: format!("c{id}"),
        color: None,
        content: ClipContent::Audio {
            asset: AssetId(asset),
            gain_db: 0.0,
            fades: Default::default(),
            warp: None,
        },
    }
}

/// A (Takt 0, 2), B (Takt 4, 2), C (Takt 8, 2), je ein Clip darin.
fn project() -> Project {
    let mut p = Project::new("T");
    let mut track = Track::new(TrackId(1), "S", Rgb(1, 2, 3), TrackKind::Audio);
    track.clips = vec![clip(1, 11, 0, 2), clip(2, 12, 4, 2), clip(3, 13, 8, 2)];
    p.tracks.push(track);
    p.sections = vec![
        section(1, "A", 0, 2),
        section(2, "B", 4, 2),
        section(3, "C", 8, 2),
    ];
    for _ in 0..3 {
        p.next_section_id();
        p.next_clip_id();
    }
    p
}

fn starts(p: &Project) -> Vec<(u32, u64)> {
    p.sections
        .iter()
        .map(|s| (s.id.0, s.start.0 / BAR))
        .collect()
}

fn clip_starts(p: &Project) -> Vec<(u32, u64)> {
    let mut v: Vec<_> = p.tracks[0]
        .clips
        .iter()
        .map(|c| (c.id.0, c.start.0 / BAR))
        .collect();
    v.sort_by_key(|c| c.1);
    v
}

fn target(
    p: &Project,
    id: u32,
    copy: bool,
    mode: MoveMode,
    pointer: u64,
    grab: u64,
) -> Option<u64> {
    drop_target(p, SectionId(id), copy, mode, Tick(pointer), Tick(grab)).map(|t| t.0)
}

#[test]
#[ignore = "implemented in next commit"]
fn shift_switches_the_move_mode() {
    assert_eq!(move_mode(false), MoveMode::Insert);
    assert_eq!(move_mode(true), MoveMode::Overwrite);
}

#[test]
#[ignore = "implemented in next commit"]
fn inserting_over_a_section_lands_before_or_after_it() {
    let p = project();
    // Zeiger über A, erste und zweite Hälfte.
    assert_eq!(target(&p, 3, false, MoveMode::Insert, BAR / 2, 0), Some(0));
    assert_eq!(
        target(&p, 3, false, MoveMode::Insert, BAR + 10, 0),
        Some(2 * BAR)
    );
}

#[test]
#[ignore = "implemented in next commit"]
fn inserting_into_a_gap_snaps_to_the_bar() {
    let p = project();
    assert_eq!(
        target(&p, 1, false, MoveMode::Insert, 7 * BAR + 100, 0),
        Some(7 * BAR)
    );
    // Der Anfang fiele in B, obwohl der Zeiger schon hinter B steht: die nähere Kante.
    assert_eq!(
        target(&p, 3, false, MoveMode::Insert, 6 * BAR + 10, BAR),
        Some(6 * BAR)
    );
}

#[test]
#[ignore = "implemented in next commit"]
fn a_drag_without_an_effect_has_no_target() {
    let p = project();
    for copy in [false, true] {
        for mode in [MoveMode::Insert, MoveMode::Overwrite] {
            assert_eq!(target(&p, 2, copy, mode, 4 * BAR + 100, 100), None);
        }
    }
    // Einfügen direkt vor oder hinter sich selbst ändert nichts.
    assert_eq!(target(&p, 2, false, MoveMode::Insert, 6 * BAR, 0), None);
    assert_eq!(target(&p, 9, false, MoveMode::Insert, 0, 0), None);
}

#[test]
#[ignore = "implemented in next commit"]
fn overwrite_takes_the_bar_under_the_drag_even_inside_itself() {
    let p = project();
    assert_eq!(
        target(&p, 2, false, MoveMode::Overwrite, 5 * BAR, 0),
        Some(5 * BAR)
    );
}

#[test]
#[ignore = "implemented in next commit"]
fn a_copy_dragged_a_little_goes_behind_the_original() {
    let p = project();
    assert_eq!(
        target(&p, 2, true, MoveMode::Insert, 5 * BAR, 0),
        Some(6 * BAR)
    );
}

#[test]
#[ignore = "implemented in next commit"]
fn the_drag_request_says_move_or_duplicate() {
    let p = project();
    let ask = |copy| {
        drag_request(
            &p,
            SectionId(3),
            copy,
            MoveMode::Insert,
            Tick(0),
            Tick::ZERO,
        )
    };
    assert_eq!(
        ask(false),
        Some(ArrangeRequest::MoveSection {
            id: SectionId(3),
            to: Tick::ZERO,
            mode: MoveMode::Insert
        })
    );
    assert_eq!(
        ask(true),
        Some(ArrangeRequest::DuplicateSection {
            id: SectionId(3),
            to: Tick::ZERO,
            mode: MoveMode::Insert
        })
    );
}

#[test]
#[ignore = "implemented in next commit"]
fn the_preview_shows_what_the_move_will_do() {
    for copy in [false, true] {
        for mode in [MoveMode::Insert, MoveMode::Overwrite] {
            let mut p = project();
            let preview = preview_sections(&p, SectionId(3), copy, mode, Tick(2 * BAR));
            if copy {
                p.duplicate_section(SectionId(3), Tick(2 * BAR), mode);
            } else {
                p.move_section(SectionId(3), Tick(2 * BAR), mode);
            }
            let shape = |s: &[Section]| {
                s.iter()
                    .map(|s| (s.name.clone(), s.start, s.length))
                    .collect::<Vec<_>>()
            };
            assert_eq!(shape(&preview), shape(&p.sections), "{copy} {mode:?}");
            let ids: std::collections::BTreeSet<_> = preview.iter().map(|s| s.id).collect();
            assert_eq!(ids.len(), preview.len(), "Kennungen eindeutig");
        }
    }
}

#[test]
#[ignore = "implemented in next commit"]
fn a_range_becomes_whole_bars_and_must_not_overlap() {
    let p = project();
    assert_eq!(
        section_from_range(&p, (Tick(2 * BAR + 5), Tick(3 * BAR + 5))),
        Some((Tick(2 * BAR), Tick(2 * BAR)))
    );
    assert_eq!(
        section_from_range(&p, (Tick(2 * BAR), Tick(3 * BAR))),
        Some((Tick(2 * BAR), Tick(BAR)))
    );
    assert_eq!(section_from_range(&p, (Tick(BAR), Tick(3 * BAR))), None);
    assert_eq!(section_from_range(&p, (Tick(2 * BAR), Tick(2 * BAR))), None);
}

#[test]
#[ignore = "implemented in next commit"]
fn the_selection_range_covers_the_selected_clips() {
    let p = project();
    assert_eq!(
        selection_range(&p, &[ClipId(3), ClipId(2)]),
        Some((Tick(4 * BAR), Tick(10 * BAR)))
    );
    assert_eq!(selection_range(&p, &[]), None);
}

#[test]
#[ignore = "implemented in next commit"]
fn the_lane_menu_offers_only_what_works() {
    let p = project();
    let labels = |at: u64, lp: Option<(u64, u64)>, sel: &[ClipId]| {
        lane_menu(&p, Tick(at), lp.map(|(a, b)| (Tick(a), Tick(b))), sel)
            .into_iter()
            .map(|(label, _)| label)
            .collect::<Vec<_>>()
    };
    assert_eq!(labels(2 * BAR, None, &[]), ["Abschnitt anlegen"]);
    assert_eq!(
        labels(2 * BAR, Some((2 * BAR, 4 * BAR)), &[ClipId(1)]),
        ["Abschnitt anlegen", "Abschnitt aus Schleife"]
    );
    assert_eq!(
        labels(0, Some((0, BAR)), &[]),
        Vec::<&str>::new(),
        "auf A und über A"
    );
}

#[test]
#[ignore = "implemented in next commit"]
fn menu_items_ask_for_the_matching_change() {
    let p = project();
    let ask = |item: SectionMenuItem| item.request(&p, SectionId(2));
    assert_eq!(ask(SectionMenuItem::Rename), None);
    assert_eq!(
        ask(SectionMenuItem::Duplicate),
        Some(ArrangeRequest::DuplicateSection {
            id: SectionId(2),
            to: Tick(6 * BAR),
            mode: MoveMode::Insert
        })
    );
    assert_eq!(
        ask(SectionMenuItem::DeleteCloseGap),
        Some(ArrangeRequest::DeleteContent {
            id: SectionId(2),
            close_gap: true
        })
    );
    assert_eq!(
        ask(SectionMenuItem::RemoveMarker),
        Some(ArrangeRequest::DeleteSection(p.sections[1].clone()))
    );
}

#[test]
#[ignore = "implemented in next commit"]
fn a_colour_change_is_an_edit_of_the_section() {
    let p = project();
    assert_eq!(recolor_request(&p, SectionId(1), SECTION_COLOR), None);
    let request = recolor_request(&p, SectionId(1), Rgb(9, 9, 9));
    let mut q = p.clone();
    let edit = request.and_then(|r| r.into_edit(&mut q)).expect("Edit");
    assert_eq!(edit.label(), "Farbe von Sektion A ändern");
}

/// Wendet `request` an und zeichnet den Schritt auf, wie die Seite und die Shell.
fn run(p: &mut Project, history: &mut History, request: ArrangeRequest) -> Option<String> {
    let edit = request.into_edit(p)?;
    edit.apply_project(p);
    let label = edit.label();
    history.push(edit);
    Some(label)
}

#[test]
#[ignore = "implemented in next commit"]
fn moving_takes_the_clips_along_in_one_undo_step() {
    let mut p = project();
    let original = p.clone();
    let mut history = History::new();
    let label = run(
        &mut p,
        &mut history,
        ArrangeRequest::MoveSection {
            id: SectionId(3),
            to: Tick::ZERO,
            mode: MoveMode::Insert,
        },
    );
    assert_eq!(label.as_deref(), Some("Sektion C verschieben"));
    assert_eq!(starts(&p), [(3, 0), (1, 2), (2, 6)]);
    assert_eq!(clip_starts(&p), [(3, 0), (1, 2), (2, 6)]);
    let moved = p.clone();
    history.undo_in(&mut p);
    assert_eq!(p.sections, original.sections);
    assert_eq!(p.tracks, original.tracks);
    assert!(!history.can_undo());
    history.redo_in(&mut p);
    assert_eq!(p.sections, moved.sections);
    assert_eq!(p.tracks, moved.tracks);
}

#[test]
#[ignore = "implemented in next commit"]
fn duplicate_and_delete_change_content_and_report_their_files() {
    let mut p = project();
    let original = p.clone();
    let mut history = History::new();
    run(
        &mut p,
        &mut history,
        ArrangeRequest::DuplicateSection {
            id: SectionId(1),
            to: Tick(2 * BAR),
            mode: MoveMode::Insert,
        },
    );
    assert_eq!(p.tracks[0].clips.len(), 4);
    assert_eq!(p.sections.len(), 4);
    let copied = p.clone();
    let delete = ArrangeRequest::DeleteContent {
        id: SectionId(2),
        close_gap: true,
    };
    let edit = delete.into_edit(&mut p).expect("Edit");
    let mut files = std::collections::BTreeSet::new();
    edit.assets(&mut files);
    assert!(
        files.contains(&AssetId(12)),
        "der gelöschte Clip: {files:?}"
    );
    assert!(edit.approx_bytes() > std::mem::size_of_val(&edit));
    assert_eq!(edit.label(), "Sektion B löschen, Lücke schließen");
    history.push(edit);
    assert!(p.sections.iter().all(|s| s.id != SectionId(2)));
    history.undo_in(&mut p);
    assert_eq!(p.tracks, copied.tracks);
    history.undo_in(&mut p);
    assert_eq!(p.tracks, original.tracks);
    assert_eq!(p.sections, original.sections);
}

#[test]
#[ignore = "implemented in next commit"]
fn a_request_without_an_effect_makes_no_edit() {
    let mut p = project();
    let original = p.clone();
    for request in [
        ArrangeRequest::MoveSection {
            id: SectionId(1),
            to: Tick::ZERO,
            mode: MoveMode::Overwrite,
        },
        ArrangeRequest::DeleteContent {
            id: SectionId(9),
            close_gap: false,
        },
    ] {
        assert!(request.into_edit(&mut p).is_none());
    }
    assert_eq!(p.tracks, original.tracks);
}

#[test]
#[ignore = "implemented in next commit"]
fn removing_only_the_section_also_drops_its_pad_entries() {
    use rustdaw_model::{PadId, PadItem, ScratchPad};
    let mut p = project();
    p.pads.push(ScratchPad {
        id: PadId(1),
        name: "Idee".into(),
        items: vec![
            PadItem {
                section: SectionId(2),
                repeat: 1,
            },
            PadItem {
                section: SectionId(1),
                repeat: 2,
            },
        ],
    });
    let original = p.clone();
    let mut history = History::new();
    let request = SectionMenuItem::RemoveMarker
        .request(&p, SectionId(2))
        .expect("Abschnitt B");
    run(&mut p, &mut history, request);
    assert_eq!(p.tracks, original.tracks, "der Inhalt bleibt");
    assert_eq!(p.pads[0].items.len(), 1);
    history.undo_in(&mut p);
    assert_eq!(p.pads, original.pads);
    assert_eq!(p.sections, original.sections);
}

/// Während der Aufnahme sind Abschnitts Änderungen erlaubt wie jede andere Bearbeitung: der
/// Take landet an seiner Stelle auf der Zeitleiste, die Schritte bleiben einzeln rücknehmbar.
#[test]
#[ignore = "implemented in next commit"]
fn a_move_during_a_recording_keeps_both_steps_undoable() {
    let mut p = project();
    let original = p.clone();
    let mut history = History::new();
    run(
        &mut p,
        &mut history,
        ArrangeRequest::MoveSection {
            id: SectionId(3),
            to: Tick::ZERO,
            mode: MoveMode::Insert,
        },
    );
    assert_eq!(starts(&p)[0], (3, 0), "verschoben, nicht abgelehnt");
    // Die Aufnahme endet: ihr Clip kommt an seiner Startstelle dazu.
    let take = clip(20, 99, 20, 1);
    let track = p.tracks[0].id;
    let edit = ReplaceClipEdit {
        kind: ClipEditKind::Create,
        before: None,
        after: Some(ClipPlacement {
            track,
            index: p.tracks[0].clips.len(),
            clip: take,
        }),
        also: None,
    };
    edit.apply_project(&mut p);
    history.push(edit);
    history.undo_in(&mut p);
    history.undo_in(&mut p);
    assert_eq!(p.tracks, original.tracks);
    assert_eq!(p.sections, original.sections);
}
