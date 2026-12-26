use std::path::PathBuf;

use rustdaw_model::{
    Clip, ClipContent, Fades, Project, ProjectDocument, Rgb, Slot, Tick, Track, TrackKind,
};

use super::*;
use crate::song::import::AssetInfo;

fn eq() -> Slot {
    Slot::Plugin {
        name: "EQ".to_owned(),
        bypass: false,
        external: None,
        sidechain: None,
    }
}

fn info(path: &str) -> AssetInfo {
    AssetInfo {
        path: PathBuf::from(path),
        duration_seconds: 1.0,
        nominal_ticks: Tick(960),
        peaks: Vec::new(),
        detail: None,
    }
}

/// Eine Spur mit EQ in A, ein Audio Clip, dazu ein EQ im Master.
fn project(assets: &mut AssetTable) -> (Project, TrackId) {
    let asset = assets.register(info("/s/Audio Files/a.wav"));
    assets.register(info("/s/Audio Files/unbenutzt.wav"));
    let mut p = Project::new("Neues Projekt");
    let id = p.next_track_id();
    let mut t = Track::new(id, "Audio", Rgb(1, 2, 3), TrackKind::Audio);
    t.inserts[0] = eq();
    t.clips.push(Clip {
        id: p.next_clip_id(),
        start: Tick(0),
        length: Tick(960),
        offset: Tick(0),
        name: "a".into(),
        color: None,
        comp_of: None,
        content: ClipContent::Audio {
            asset,
            gain_db: 0.0,
            fades: Fades::NONE,
            warp: None,
        },
    });
    p.tracks.push(t);
    p.master_inserts[1] = eq();
    (p, id)
}

static NOTHING_FROZEN: std::sync::LazyLock<FrozenTracks> =
    std::sync::LazyLock::new(FrozenTracks::new);

fn parts<'a>(p: &'a Project, assets: &'a AssetTable, values: &'a FxValues) -> Parts<'a> {
    Parts {
        plugins: Vec::new(),
        frozen: &NOTHING_FROZEN,
        project: p,
        assets,
        values,
        master_volume_db: -3.0,
        bpm: 98.0,
        loop_range: Some((Tick(0), Tick(3840))),
    }
}

#[test]
fn the_document_carries_tempo_loop_volume_and_used_files_only() {
    let mut assets = AssetTable::new();
    let (p, _) = project(&mut assets);
    let values = FxValues::default();
    let doc = build(&parts(&p, &assets, &values));
    assert_eq!(doc.project.tempo_map.tempo_at(Tick::ZERO), 98.0);
    assert_eq!(doc.project.loop_range, Some((Tick(0), Tick(3840))));
    assert_eq!(doc.master_volume_db, -3.0);
    assert_eq!(doc.assets.len(), 1);
    assert_eq!(doc.assets[0].path, PathBuf::from("/s/Audio Files/a.wav"));
    assert!(doc.inserts.is_empty(), "Standardwerte stehen nicht darin");
}

#[test]
fn insert_values_of_tracks_and_master_round_trip() {
    let mut assets = AssetTable::new();
    let (p, id) = project(&mut assets);
    let mut values = FxValues::default();
    let track = (InsertOwner::Track(id), 0);
    let master = (InsertOwner::Master, 1);
    values.set(track, FxKind::Eq, 2, 6.0);
    values.set(master, FxKind::Eq, 5, -4.0);
    // Ein leerer Platz und eine gelöschte Spur zählen nicht.
    values.set((InsertOwner::Track(id), 3), FxKind::Eq, 2, 1.0);
    values.set((InsertOwner::Track(TrackId(99)), 0), FxKind::Eq, 2, 1.0);
    let stored = insert_values(&p, &values);
    assert_eq!(stored.len(), 2);
    assert_eq!((stored[0].track, stored[0].slot), (None, 1));
    assert_eq!((stored[1].track, stored[1].slot), (Some(id), 0));
    assert_eq!(stored[1].effect, "EQ");
    let back = fx_values(&p, &stored);
    assert_eq!(back.values(track, FxKind::Eq)[2], 6.0);
    assert_eq!(back.values(master, FxKind::Eq)[5], -4.0);
    assert_eq!(back.len(), 2);
}

#[test]
fn values_of_another_effect_in_the_slot_are_dropped() {
    let mut assets = AssetTable::new();
    let (p, id) = project(&mut assets);
    let stored = [InsertValues {
        track: Some(id),
        slot: 0,
        effect: "Delay".into(),
        values: vec![500.0],
    }];
    assert!(fx_values(&p, &stored).is_empty());
}

#[test]
fn every_built_in_effect_slot_is_listed() {
    let mut assets = AssetTable::new();
    let (p, id) = project(&mut assets);
    assert_eq!(
        effect_slots(&p),
        vec![
            ((InsertOwner::Master, 1), FxKind::Eq),
            ((InsertOwner::Track(id), 0), FxKind::Eq),
        ]
    );
}

#[test]
fn only_the_name_does_not_count_as_a_change() {
    let mut assets = AssetTable::new();
    let (p, _) = project(&mut assets);
    let values = FxValues::default();
    let saved = build(&parts(&p, &assets, &values));
    let mut now: ProjectDocument = saved.clone();
    now.project.name = "Anders".into();
    assert!(!changed(&saved, &now));
    now.master_volume_db = 0.0;
    assert!(changed(&saved, &now));
    let mut now = saved.clone();
    now.project.tracks[0].clips[0].start = Tick(1);
    assert!(changed(&saved, &now));
    let mut now = saved.clone();
    now.assets[0].path = PathBuf::from("/anders.wav");
    assert!(changed(&saved, &now));
}
