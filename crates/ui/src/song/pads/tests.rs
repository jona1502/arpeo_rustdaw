use rustdaw_model::{
    AssetId, Clip, ClipContent, ClipId, PadId, PadItem, Project, Rgb, ScratchPad, Section,
    SectionId, Tick, Track, TrackId, TrackKind,
};

use super::*;
use crate::history::History;

const BAR: u64 = 3840;

fn section(id: u32, start_bar: u64) -> Section {
    Section {
        id: SectionId(id),
        name: format!("S{id}"),
        start: Tick(start_bar * BAR),
        length: Tick(BAR),
        color: Rgb(1, 1, 1),
    }
}

fn clip(id: u32, start_bar: u64) -> Clip {
    Clip {
        comp_of: None,
        id: ClipId(id),
        start: Tick(start_bar * BAR),
        length: Tick(BAR),
        offset: Tick::ZERO,
        name: format!("c{id}"),
        color: None,
        content: ClipContent::Audio {
            asset: AssetId(id),
            gain_db: 0.0,
            fades: Default::default(),
            warp: None,
        },
    }
}

/// Abschnitte 1, 2, 3 in den Takten 0, 1, 2, je ein Clip mit eigener Datei darin.
fn project() -> Project {
    let mut p = Project::new("T");
    let mut track = Track::new(TrackId(1), "S", Rgb(1, 2, 3), TrackKind::Audio);
    track.clips = vec![clip(1, 0), clip(2, 1), clip(3, 2)];
    p.tracks.push(track);
    p.sections = vec![section(1, 0), section(2, 1), section(3, 2)];
    for _ in 0..4 {
        p.next_section_id();
        p.next_clip_id();
    }
    p
}

fn with_pad(mut p: Project, items: &[(u32, u16)]) -> Project {
    let id = p.next_pad_id();
    p.pads.push(ScratchPad {
        id,
        name: "Idee".into(),
        items: items
            .iter()
            .map(|&(section, repeat)| PadItem {
                section: SectionId(section),
                repeat,
            })
            .collect(),
    });
    p
}

fn run(p: &mut Project, history: &mut History, request: PadRequest) -> Option<String> {
    let edit = request.into_edit(p).expect("möglich")?;
    edit.apply_project(p);
    let label = edit.label();
    history.push(edit);
    Some(label)
}

fn items_of(p: &Project, pad: PadId) -> Vec<(u32, u16)> {
    p.pad(pad)
        .expect("Pad")
        .items
        .iter()
        .map(|i| (i.section.0, i.repeat))
        .collect()
}

/// Die Dateien der Clips in Spielreihenfolge und ihre Takte.
fn layout(p: &Project) -> Vec<(u32, u64)> {
    let mut v: Vec<_> = p.tracks[0]
        .clips
        .iter()
        .filter_map(|c| match c.content {
            ClipContent::Audio { asset, .. } => Some((asset.0, c.start.0 / BAR)),
            ClipContent::Midi { .. } => None,
        })
        .collect();
    v.sort_by_key(|c| c.1);
    v
}

#[test]
#[ignore = "implemented in next commit"]
fn a_pad_is_created_filled_reordered_and_each_step_undoes() {
    let mut p = project();
    let original = p.clone();
    let mut history = History::new();
    run(&mut p, &mut history, PadRequest::Create);
    let pad = p.pads[0].id;
    assert_eq!(p.pads[0].name, "Pad 1");
    for section in [1, 2] {
        let add = PadRequest::Add {
            pad,
            section: SectionId(section),
        };
        run(&mut p, &mut history, add);
    }
    run(
        &mut p,
        &mut history,
        PadRequest::Move {
            pad,
            index: 1,
            up: true,
        },
    );
    run(
        &mut p,
        &mut history,
        PadRequest::Repeat {
            pad,
            index: 0,
            more: true,
        },
    );
    assert_eq!(items_of(&p, pad), [(2, 2), (1, 1)]);
    run(
        &mut p,
        &mut history,
        PadRequest::Rename {
            pad,
            name: " Kurz ".into(),
        },
    );
    assert_eq!(p.pads[0].name, "Kurz");
    run(&mut p, &mut history, PadRequest::Remove { pad, index: 0 });
    run(&mut p, &mut history, PadRequest::Activate(Some(pad)));
    assert_eq!(p.active_pad, Some(pad));
    run(&mut p, &mut history, PadRequest::Delete { pad });
    assert!(p.pads.is_empty() && p.active_pad.is_none());
    while history.can_undo() {
        history.undo_in(&mut p);
    }
    assert_eq!((p.pads.len(), p.active_pad), (0, None));
    assert_eq!(p.sections, original.sections);
    while history.can_redo() {
        history.redo_in(&mut p);
    }
    assert!(p.pads.is_empty());
}

#[test]
#[ignore = "implemented in next commit"]
fn requests_without_an_effect_make_no_edit() {
    let mut p = with_pad(project(), &[(1, 1)]);
    let pad = p.pads[0].id;
    for request in [
        PadRequest::Activate(None),
        PadRequest::Activate(Some(PadId(99))),
        PadRequest::Rename {
            pad,
            name: "  ".into(),
        },
        PadRequest::Move {
            pad,
            index: 0,
            up: true,
        },
        PadRequest::Move {
            pad,
            index: 0,
            up: false,
        },
        PadRequest::Repeat {
            pad,
            index: 0,
            more: false,
        },
        PadRequest::Remove { pad, index: 5 },
        PadRequest::Add {
            pad,
            section: SectionId(99),
        },
    ] {
        assert_eq!(request.clone().into_edit(&mut p), Ok(None), "{request:?}");
    }
}

#[test]
#[ignore = "implemented in next commit"]
fn applying_writes_the_pad_order_into_the_arrangement_in_one_step() {
    let mut p = with_pad(project(), &[(3, 1), (1, 2)]);
    let pad = p.pads[0].id;
    p.active_pad = Some(pad);
    let original = p.clone();
    let mut history = History::new();
    run(&mut p, &mut history, PadRequest::Apply { pad });
    assert_eq!(layout(&p), [(3, 0), (1, 1), (1, 2)]);
    let mut sections: Vec<_> = p
        .sections
        .iter()
        .map(|s| (s.start.0 / BAR, s.id.0))
        .collect();
    sections.sort_unstable();
    assert_eq!(sections.len(), 3);
    assert_eq!(
        [sections[0], sections[1]],
        [(0, 3), (1, 1)],
        "erste Vorkommen behalten die Kennung"
    );
    assert_eq!(p.active_pad, None);
    assert_eq!(items_of(&p, pad), [(3, 1), (1, 2)]);
    let applied = p.clone();
    history.undo_in(&mut p);
    assert!(!history.can_undo());
    assert_eq!(p.tracks, original.tracks);
    assert_eq!(p.sections, original.sections);
    assert_eq!(p.pads, original.pads);
    assert_eq!(p.active_pad, Some(pad));
    history.redo_in(&mut p);
    assert_eq!(p.tracks, applied.tracks);
    assert_eq!(p.sections, applied.sections);
    assert_eq!(p.active_pad, None);
}

#[test]
#[ignore = "implemented in next commit"]
fn applying_keeps_the_files_of_dropped_clips_for_undo() {
    let mut p = with_pad(project(), &[(1, 1)]);
    let pad = p.pads[0].id;
    let edit = PadRequest::Apply { pad }
        .into_edit(&mut p)
        .expect("möglich")
        .expect("Edit");
    assert_eq!(layout(&p), [(1, 0)]);
    let mut files = std::collections::BTreeSet::new();
    edit.assets(&mut files);
    assert!(files.contains(&AssetId(2)) && files.contains(&AssetId(3)));
    assert!(edit.approx_bytes() > std::mem::size_of_val(&edit));
}

#[test]
#[ignore = "implemented in next commit"]
fn applying_an_empty_pad_is_refused_and_changes_nothing() {
    let mut p = with_pad(project(), &[]);
    let pad = p.pads[0].id;
    let original = p.clone();
    assert!(PadRequest::Apply { pad }.into_edit(&mut p).is_err());
    assert_eq!(p.tracks, original.tracks);
    assert_eq!(p.sections, original.sections);
}

#[test]
#[ignore = "implemented in next commit"]
fn while_recording_what_plays_stays() {
    let active = Some(PadId(1));
    let change = [
        PadRequest::Activate(None),
        PadRequest::Apply { pad: PadId(2) },
        PadRequest::Delete { pad: PadId(1) },
        PadRequest::Repeat {
            pad: PadId(1),
            index: 0,
            more: true,
        },
    ];
    for request in &change {
        assert!(refusal(request, active, true).is_some(), "{request:?}");
        assert!(refusal(request, active, false).is_none());
    }
    for request in [
        PadRequest::Create,
        PadRequest::Activate(active),
        PadRequest::Delete { pad: PadId(2) },
    ] {
        assert!(refusal(&request, active, true).is_none(), "{request:?}");
    }
}

#[test]
#[ignore = "implemented in next commit"]
fn playhead_and_seek_translate_between_pad_and_arrangement() {
    let mut p = with_pad(project(), &[(3, 1), (1, 2)]);
    assert_eq!(shown_tick(&p, Tick(10)), Tick(10), "ohne Pad");
    assert_eq!(engine_tick(&p, Tick(10)), Some(Tick(10)));
    p.active_pad = Some(p.pads[0].id);
    assert_eq!(shown_tick(&p, Tick(10)), Tick(2 * BAR + 10));
    assert_eq!(shown_tick(&p, Tick(BAR + 10)), Tick(10));
    assert_eq!(shown_tick(&p, Tick(2 * BAR)), Tick(0), "Wiederholung");
    assert_eq!(shown_tick(&p, Tick(9 * BAR)), Tick(BAR), "am Ende");
    assert_eq!(engine_tick(&p, Tick(10)), Some(Tick(BAR + 10)));
    assert_eq!(engine_tick(&p, Tick(2 * BAR + 1)), Some(Tick(1)));
    assert_eq!(engine_tick(&p, Tick(BAR + 1)), None, "spielt nicht");
}
