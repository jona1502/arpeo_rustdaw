use super::*;
use crate::{
    AutoLane, AutoMode, AutoPoint, AutoTarget, Clip, ClipContent, Fades, InsertValues, Note,
    PointCurve, Project, Rgb, Send, Track, TrackKind,
};
use crate::{
    ChordEvent, ChordId, ChordSym, CompSegment, KeyChange, KeyMode, MarkerId, PadId, PadItem,
    ScratchPad, Take, TakeGroup, TakeGroupId, TakeId, Warp, WarpQuality,
};

/// Drums (0, Audio), Hall (1, Bus), Gruppe (2, Bus).
fn document() -> ProjectDocument {
    let mut project = Project::new("Test");
    for (name, kind) in [
        ("Drums", TrackKind::Audio),
        ("Hall", TrackKind::Bus),
        ("Gruppe", TrackKind::Bus),
    ] {
        let id = project.next_track_id();
        project
            .tracks
            .push(Track::new(id, name, Rgb(1, 2, 3), kind));
    }
    ProjectDocument {
        project,
        ..ProjectDocument::default()
    }
}

fn clip(id: u32, content: ClipContent) -> Clip {
    Clip {
        comp_of: None,
        id: ClipId(id),
        start: Tick(0),
        length: Tick(960),
        offset: Tick(0),
        name: String::new(),
        color: None,
        content,
    }
}

fn midi(id: u32, pitch: u8) -> Clip {
    clip(
        id,
        ClipContent::Midi {
            notes: vec![Note {
                start: Tick(0),
                length: Tick(1),
                pitch,
                velocity: 100,
            }],
        },
    )
}

fn audio(id: u32, asset: u32) -> Clip {
    clip(
        id,
        ClipContent::Audio {
            warp: None,
            asset: AssetId(asset),
            gain_db: 0.0,
            fades: Fades::NONE,
        },
    )
}

#[test]
fn a_clean_document_needs_no_repair_and_passes() {
    let mut doc = document();
    doc.project.tracks[0].output = Some(TrackId(2));
    doc.project.tracks[0].sends[0] = Send {
        target: Some(TrackId(1)),
        ..Send::default()
    };
    assert_eq!(doc.repair(), []);
    assert_eq!(doc.check(), Ok(()));
}

#[test]
fn dangling_sends_and_outputs_are_cleared() {
    let mut doc = document();
    doc.project.tracks[0].output = Some(TrackId(9));
    doc.project.tracks[0].sends[3] = Send {
        target: Some(TrackId(8)),
        ..Send::default()
    };
    doc.project.tracks[2].output = Some(TrackId(0)); // kein Bus
    assert_eq!(
        doc.repair(),
        [
            Repair::Output(TrackId(0)),
            Repair::Send {
                track: TrackId(0),
                slot: 3
            },
            Repair::Output(TrackId(2)),
        ]
    );
    assert_eq!(doc.project.tracks[0].output, None);
    assert_eq!(doc.project.tracks[0].sends[3], Send::default());
    assert_eq!(doc.check(), Ok(()));
}

#[test]
fn lanes_notes_loops_and_insert_values_are_tidied() {
    let mut doc = document();
    let mut gone = AutoLane::new(LaneId(0), AutoTarget::TrackVolume(TrackId(7)));
    gone.mode = AutoMode::Read;
    let slot = AutoLane::new(
        LaneId(1),
        AutoTarget::Send {
            track: TrackId(0),
            slot: 10,
        },
    );
    let mut kept = AutoLane::new(LaneId(2), AutoTarget::TrackPan(TrackId(0)));
    let point = |tick, value| AutoPoint {
        tick: Tick(tick),
        value,
        curve: PointCurve::Linear,
    };
    kept.points = vec![point(20, 2.0), point(10, 0.5), point(20, 0.25)];
    doc.project.tracks[0].lanes = vec![gone, slot, kept];
    doc.project.tracks[0].clips = vec![midi(0, 200)];
    doc.project.loop_range = Some((Tick(10), Tick(10)));
    let values = |track, slot| InsertValues {
        track,
        slot,
        effect: "EQ".into(),
        values: vec![1.0],
    };
    doc.inserts = vec![
        values(None, 0),
        values(Some(TrackId(9)), 0),
        values(None, 10),
    ];
    let repairs = doc.repair();
    assert!(repairs.contains(&Repair::Lane(LaneId(0))), "{repairs:?}");
    assert!(repairs.contains(&Repair::Lane(LaneId(1))));
    assert!(repairs.contains(&Repair::Note(ClipId(0))));
    assert!(repairs.contains(&Repair::LoopRange));
    assert_eq!(doc.inserts, [values(None, 0)]);
    assert_eq!(doc.project.loop_range, None);
    let lanes = &doc.project.tracks[0].lanes;
    assert_eq!(lanes.len(), 1);
    assert_eq!(lanes[0].points, [point(10, 0.5), point(20, 0.25)]);
}

#[test]
fn duplicate_ids_are_an_error() {
    let mut doc = document();
    doc.project.tracks[2].id = TrackId(1);
    assert_eq!(doc.check(), Err(ProjectError::DuplicateTrack(TrackId(1))));

    let mut doc = document();
    doc.project.tracks[0].clips = vec![audio(4, 0)];
    doc.project.tracks[1].clips = vec![audio(4, 0)];
    assert_eq!(doc.check(), Err(ProjectError::DuplicateClip(ClipId(4))));

    let mut doc = document();
    doc.project.tracks[0].lanes = vec![AutoLane::new(LaneId(3), AutoTarget::MasterVolume)];
    doc.project.master_lanes = vec![AutoLane::new(LaneId(3), AutoTarget::MasterVolume)];
    assert_eq!(doc.check(), Err(ProjectError::DuplicateLane(LaneId(3))));

    let mut doc = document();
    let asset = crate::AssetEntry {
        id: AssetId(1),
        path: "/a".into(),
    };
    doc.assets = vec![asset.clone(), asset];
    assert_eq!(doc.check(), Err(ProjectError::DuplicateAsset(AssetId(1))));
}

#[test]
fn cycles_over_outputs_and_sends_are_an_error() {
    let mut doc = document();
    doc.project.tracks[1].output = Some(TrackId(2));
    doc.project.tracks[2].output = Some(TrackId(1));
    assert!(matches!(doc.check(), Err(ProjectError::RoutingCycle(_))));

    let mut doc = document();
    doc.project.tracks[1].output = Some(TrackId(2));
    doc.project.tracks[2].sends[0] = Send {
        target: Some(TrackId(1)),
        ..Send::default()
    };
    assert!(matches!(doc.check(), Err(ProjectError::RoutingCycle(_))));

    let mut doc = document();
    doc.project.tracks[0].sends[0] = Send {
        target: Some(TrackId(0)),
        ..Send::default()
    };
    assert_eq!(doc.check(), Err(ProjectError::RoutingCycle(TrackId(0))));
}

#[test]
fn unusable_numbers_are_an_error_and_sanitizing_removes_them() {
    let mut doc = document();
    doc.project.tracks[0].volume_db = f32::NEG_INFINITY;
    doc.master_volume_db = f32::NEG_INFINITY;
    assert_eq!(doc.check(), Ok(()), "stumm ist erlaubt");

    for bad in [f32::NAN, f32::INFINITY] {
        let mut doc = document();
        doc.project.tracks[0].volume_db = bad;
        assert!(matches!(doc.check(), Err(ProjectError::NotFinite(_))));
        doc.sanitize_numbers();
        assert_eq!(doc.check(), Ok(()));
        assert_eq!(doc.project.tracks[0].volume_db, 0.0);
    }
    let mut doc = document();
    doc.project.tracks[0].pan = f32::NEG_INFINITY;
    assert!(matches!(doc.check(), Err(ProjectError::NotFinite(_))));
    doc.sanitize_numbers();
    assert_eq!(doc.project.tracks[0].pan, 0.0);
}

#[test]
fn huge_positions_and_ids_are_an_error() {
    let mut doc = document();
    let mut c = audio(0, 0);
    c.start = Tick(u64::MAX - 1);
    doc.project.tracks[0].clips = vec![c];
    assert!(matches!(doc.check(), Err(ProjectError::OutOfRange(_))));

    let mut doc = document();
    doc.project.tracks[0].id = TrackId(u32::MAX);
    assert_eq!(doc.check(), Err(ProjectError::IdTooLarge(u32::MAX)));
}

#[test]
fn id_counters_continue_above_the_highest_used_id() {
    let mut doc = document();
    doc.project.tracks[0].id = TrackId(40);
    doc.project.tracks[0].clips = vec![audio(17, 5)];
    doc.project.tracks[0].lanes = vec![AutoLane::new(LaneId(8), AutoTarget::TrackPan(TrackId(40)))];
    doc.project.sections.push(crate::Section {
        id: SectionId(3),
        name: "A".into(),
        start: Tick(0),
        length: Tick(1),
        color: Rgb(0, 0, 0),
    });
    doc.repair();
    assert_eq!(doc.project.next_track_id(), TrackId(41));
    assert_eq!(doc.project.next_clip_id(), ClipId(18));
    assert_eq!(doc.project.next_lane_id(), LaneId(9));
    assert_eq!(doc.project.next_section_id(), SectionId(4));
    assert_eq!(doc.next_asset_id(), AssetId(6));
}

#[test]
fn markers_on_one_tick_are_tidied_and_bad_ones_rejected() {
    let mut doc = document();
    let marker = |id, tick| format!(r#"{{"id":{id},"name":"m","tick":{tick}}}"#);
    let markers = |list: &[String]| -> crate::Markers {
        serde_json::from_str(&format!(r#"{{"items":[{}]}}"#, list.join(","))).expect("markers")
    };
    doc.project.markers = markers(&[marker(4, 960), marker(1, 0), marker(2, 960)]);
    assert_eq!(doc.repair(), [Repair::Marker(MarkerId(2))]);
    let ticks: Vec<u64> = doc.project.markers.all().iter().map(|m| m.tick.0).collect();
    assert_eq!(ticks, [0, 960]);
    let mut p = doc.project.clone();
    assert_eq!(
        p.markers.add(Tick(5)),
        Some(MarkerId(5)),
        "über der höchsten"
    );

    doc.project.markers = markers(&[marker(3, 0), marker(3, 960)]);
    assert_eq!(doc.check(), Err(ProjectError::DuplicateMarker(MarkerId(3))));
    doc.project.markers = markers(&[marker(0, u64::MAX)]);
    assert!(matches!(doc.check(), Err(ProjectError::OutOfRange(_))));
}

#[test]
fn a_frozen_state_without_audio_is_dropped_and_its_tempo_must_be_finite() {
    let frozen = |sample_rate, bpm| crate::FrozenTrack {
        path: "/a.wav".into(),
        hash: 1,
        bpm,
        frames: 10,
        sample_rate,
    };
    let mut doc = document();
    doc.project.tracks[0].frozen = Some(frozen(0, 120.0));
    assert_eq!(doc.repair(), [Repair::Frozen(TrackId(0))]);
    assert_eq!(doc.project.tracks[0].frozen, None);
    doc.project.tracks[0].frozen = Some(frozen(48_000, f32::NAN));
    assert!(matches!(doc.check(), Err(ProjectError::NotFinite(_))));
}

fn take_group(id: u32, take: u32, asset: u32) -> TakeGroup {
    TakeGroup {
        id: TakeGroupId(id),
        start: Tick(0),
        length: Tick(1000),
        takes: vec![Take {
            id: TakeId(take),
            name: "Take 1".into(),
            asset: AssetId(asset),
            offset: Tick(0),
            lead: Tick(0),
            length: Tick(1000),
            gain_db: 0.0,
        }],
        comp: vec![CompSegment {
            take: TakeId(take),
            start: Tick(0),
            length: Tick(1000),
            fade_in: Tick(0),
            fade_out: Tick(0),
        }],
    }
}

#[test]
fn comps_are_cut_to_the_material_and_dangling_comp_of_is_cleared() {
    let mut doc = document();
    let mut group = take_group(2, 4, 9);
    group.comp[0].length = Tick(5000);
    doc.project.tracks[0].take_groups = vec![group];
    let mut own = audio(0, 9);
    own.comp_of = Some(TakeGroupId(2));
    let mut lost = audio(1, 9);
    lost.comp_of = Some(TakeGroupId(3));
    doc.project.tracks[0].clips = vec![own, lost];
    assert_eq!(
        doc.repair(),
        [Repair::Comp(TakeGroupId(2)), Repair::CompOf(ClipId(1))]
    );
    assert_eq!(doc.check(), Ok(()));
    assert_eq!(
        doc.project.tracks[0].take_groups[0].comp[0].length,
        Tick(1000)
    );
    assert_eq!(doc.project.tracks[0].clips[0].comp_of, Some(TakeGroupId(2)));
    let mut p = doc.project.clone();
    assert_eq!(p.next_take_id(), TakeId(5));
    assert_eq!(p.next_take_group_id(), TakeGroupId(3));
    assert_eq!(doc.next_asset_id(), AssetId(10), "auch Takes zählen");
}

#[test]
fn the_lead_of_a_take_is_checked_and_repair_cuts_the_comp_to_it() {
    let mut doc = document();
    let mut group = take_group(0, 0, 0);
    group.takes[0].lead = Tick(400);
    doc.project.tracks[0].take_groups = vec![group];
    assert_eq!(doc.repair(), [Repair::Comp(TakeGroupId(0))]);
    let comp = &doc.project.tracks[0].take_groups[0].comp;
    assert_eq!((comp[0].start, comp[0].length), (Tick(400), Tick(600)));
    assert_eq!(doc.check(), Ok(()));
    doc.project.tracks[0].take_groups[0].takes[0].lead = Tick(u64::MAX);
    assert!(matches!(doc.check(), Err(ProjectError::OutOfRange(_))));
}

#[test]
fn take_ids_are_unique_in_the_whole_project() {
    let mut doc = document();
    doc.project.tracks[0].take_groups = vec![take_group(0, 0, 0)];
    doc.project.tracks[1].take_groups = vec![take_group(1, 0, 0)];
    assert_eq!(doc.check(), Err(ProjectError::DuplicateTake(TakeId(0))));
    doc.project.tracks[1].take_groups = vec![take_group(0, 1, 0)];
    assert_eq!(
        doc.check(),
        Err(ProjectError::DuplicateTakeGroup(TakeGroupId(0)))
    );
    doc.project.tracks[1].take_groups = vec![take_group(1, 1, 0)];
    doc.project.tracks[1].take_groups[0].takes[0].gain_db = f32::NAN;
    assert!(matches!(doc.check(), Err(ProjectError::NotFinite(_))));
}

#[test]
fn a_copied_track_gets_its_own_take_ids() {
    let mut p = Project::new("x");
    let group = p.next_take_group_id();
    let take = p.next_take_id();
    let mut track = Track::new(p.next_track_id(), "a", Rgb(0, 0, 0), TrackKind::Audio);
    track.take_groups = vec![take_group(group.0, take.0, 0)];
    let mut clip = audio(0, 0);
    clip.comp_of = Some(group);
    track.clips = vec![clip];
    let mut copy = track.clone();
    p.renumber_takes(&mut copy);
    let new = &copy.take_groups[0];
    assert_ne!(new.id, group);
    assert_ne!(new.takes[0].id, take);
    assert_eq!(new.comp[0].take, new.takes[0].id);
    assert_eq!(copy.clips[0].comp_of, Some(new.id));
    assert_eq!(track.clips[0].comp_of, Some(group), "das Original bleibt");
}

fn chord(id: u32, start: u64, length: u64, root: u8) -> ChordEvent {
    ChordEvent {
        id: ChordId(id),
        start: Tick(start),
        length: Tick(length),
        chord: Some(ChordSym {
            root,
            kind: 200,
            bass: Some(root),
        }),
    }
}

#[test]
fn chords_and_keys_are_tidied_and_unknown_kinds_survive() {
    let mut doc = document();
    doc.project.chords = vec![
        chord(4, 500, 100, 13),
        chord(1, 0, 900, 2),
        chord(2, 700, 0, 0),
    ];
    let key = |at, tonic| KeyChange {
        at: Tick(at),
        tonic,
        mode: KeyMode::Major,
    };
    doc.project.keys = vec![key(960, 14), key(0, 1), key(0, 3)];
    assert_eq!(
        doc.repair(),
        [Repair::Chord(ChordId(4)), Repair::Chords, Repair::Keys]
    );
    let spans: Vec<_> = doc
        .project
        .chords
        .iter()
        .map(|c| (c.id.0, c.start.0, c.length.0))
        .collect();
    assert_eq!(spans, [(1, 0, 500), (4, 500, 100)]);
    let cut = doc.project.chords[1].chord.expect("chord");
    assert_eq!((cut.root, cut.kind, cut.bass), (1, 200, Some(1)));
    assert_eq!(doc.project.keys, [key(0, 3), key(960, 2)]);
    assert_eq!(doc.repair(), []);
    assert_eq!(doc.project.clone().next_chord_id(), ChordId(5));
}

#[test]
fn chord_ids_are_unique() {
    let mut doc = document();
    doc.project.chords = vec![chord(1, 0, 10, 0), chord(1, 10, 10, 0)];
    assert_eq!(doc.check(), Err(ProjectError::DuplicateChord(ChordId(1))));
}

#[test]
fn pads_lose_what_no_longer_exists() {
    let mut doc = document();
    doc.project.sections = vec![crate::Section {
        id: crate::SectionId(3),
        name: "a".into(),
        start: Tick(0),
        length: Tick(10),
        color: Rgb(0, 0, 0),
    }];
    let item = |section, repeat| PadItem {
        section: crate::SectionId(section),
        repeat,
    };
    doc.project.pads = vec![ScratchPad {
        id: PadId(6),
        name: "a".into(),
        items: vec![item(3, 0), item(4, 2)],
    }];
    doc.project.active_pad = Some(PadId(7));
    assert_eq!(doc.repair(), [Repair::Pad(PadId(6)), Repair::ActivePad]);
    assert_eq!(doc.project.pads[0].items, [item(3, 1)]);
    assert_eq!(doc.project.active_pad, None);
    assert_eq!(doc.project.clone().next_pad_id(), PadId(7));
    doc.project.pads.push(doc.project.pads[0].clone());
    assert_eq!(doc.check(), Err(ProjectError::DuplicatePad(PadId(6))));
}

fn warped(id: u32, source_bpm: f64) -> Clip {
    let mut clip = audio(id, 0);
    if let ClipContent::Audio { warp, .. } = &mut clip.content {
        *warp = Some(Warp {
            source_bpm,
            follow: true,
            quality: WarpQuality::Tonal,
        });
    }
    clip
}

fn bpm_of(clip: &Clip) -> Option<f64> {
    match clip.content {
        ClipContent::Audio { warp, .. } => warp.map(|w| w.source_bpm),
        ClipContent::Midi { .. } => None,
    }
}

#[test]
#[ignore = "implemented in next commit"]
fn the_source_tempo_is_limited_and_must_be_finite() {
    let mut doc = document();
    doc.project.tracks[0].clips = vec![warped(0, 5.0), warped(1, 4000.0), warped(2, 90.0)];
    assert_eq!(
        doc.repair(),
        [Repair::Warp(ClipId(0)), Repair::Warp(ClipId(1))]
    );
    let bpm: Vec<_> = doc.project.tracks[0].clips.iter().map(bpm_of).collect();
    assert_eq!(bpm, [Some(20.0), Some(400.0), Some(90.0)]);
    doc.project.tracks[0].clips = vec![warped(0, f64::NAN)];
    assert!(matches!(doc.check(), Err(ProjectError::NotFinite(_))));
    doc.sanitize_numbers();
    assert_eq!(bpm_of(&doc.project.tracks[0].clips[0]), Some(120.0));
    assert_eq!(doc.check(), Ok(()));
}

#[test]
#[ignore = "implemented in next commit"]
fn a_new_warp_is_within_the_limits() {
    let bpm = |v| Warp::new(v, false, WarpQuality::Beats).map(|w| w.source_bpm);
    assert_eq!(bpm(1.0), Some(20.0));
    assert_eq!(bpm(128.0), Some(128.0));
    assert_eq!(bpm(f64::INFINITY), None);
}
