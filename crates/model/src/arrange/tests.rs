use super::*;
use crate::{
    AssetId, AutoMode, AutoPoint, AutoTarget, ChordSym, ClipContent, ClipId, CompSegment, Fades,
    KeyMode, Note, PadItem, PointCurve, ProjectDocument, Rgb, Take, TakeGroup, Track, TrackKind,
};

const BAR: u64 = 3840;

fn audio(p: &mut Project, start: u64, length: u64) -> Clip {
    Clip {
        id: p.next_clip_id(),
        start: Tick(start),
        length: Tick(length),
        offset: Tick(0),
        name: String::new(),
        color: None,
        content: ClipContent::Audio {
            asset: AssetId(0),
            gain_db: 0.0,
            fades: Fades::default(),
        },
        comp_of: None,
    }
}

fn section(p: &mut Project, name: &str, start: u64, length: u64) -> SectionId {
    let id = p.next_section_id();
    p.sections.push(Section {
        id,
        name: name.into(),
        start: Tick(start),
        length: Tick(length),
        color: Rgb(1, 2, 3),
    });
    id
}

fn chord(root: u8) -> Option<ChordSym> {
    Some(ChordSym {
        root,
        kind: 0,
        bass: None,
    })
}

/// Zwei Abschnitte zu je einem Takt, A (Strophe) vor B (Refrain).
fn song() -> (Project, SectionId, SectionId) {
    let mut p = Project::new("x");
    let a = section(&mut p, "Strophe", 0, BAR);
    let b = section(&mut p, "Refrain", BAR, BAR);
    let mut drums = Track::new(p.next_track_id(), "Drums", Rgb(0, 0, 0), TrackKind::Audio);
    drums.clips = vec![audio(&mut p, 0, BAR), audio(&mut p, BAR, BAR)];
    let mut lane = AutoLane::new(p.next_lane_id(), AutoTarget::TrackVolume(drums.id));
    lane.mode = AutoMode::Read;
    for (tick, value) in [(0, 0.2), (BAR, 0.4), (2 * BAR, 0.8)] {
        lane.insert_point(AutoPoint {
            tick: Tick(tick),
            value,
            curve: PointCurve::Linear,
        });
    }
    drums.lanes = vec![lane];
    let mut keys = Track::new(p.next_track_id(), "Keys", Rgb(0, 0, 0), TrackKind::Midi);
    keys.clips = vec![Clip {
        content: ClipContent::Midi {
            notes: vec![Note {
                start: Tick(BAR - 100),
                length: Tick(200),
                pitch: 60,
                velocity: 100,
            }],
        },
        ..audio(&mut p, 0, 2 * BAR)
    }];
    p.tracks = vec![drums, keys];
    p.insert_chord(Tick(0), Tick(BAR), chord(0));
    p.insert_chord(Tick(BAR), Tick(BAR), chord(7));
    for (at, tonic) in [(0, 0), (BAR, 7)] {
        p.set_key(KeyChange {
            at: Tick(at),
            tonic,
            mode: KeyMode::Major,
        });
    }
    p.markers.add(Tick(0));
    p.markers.add(Tick(BAR + 960));
    (p, a, b)
}

fn assert_sound(p: &Project) {
    let mut doc = ProjectDocument {
        project: p.clone(),
        ..ProjectDocument::default()
    };
    assert_eq!(doc.check(), Ok(()));
    assert_eq!(doc.repair(), []);
}

fn spans(track: &Track) -> Vec<(u64, u64, u64)> {
    let mut spans: Vec<_> = track
        .clips
        .iter()
        .map(|c| (c.start.0, c.length.0, c.offset.0))
        .collect();
    spans.sort_unstable();
    spans
}

fn section_spans(p: &Project) -> Vec<(&str, u64, u64)> {
    let mut spans: Vec<_> = p
        .sections
        .iter()
        .map(|s| (s.name.as_str(), s.start.0, s.length.0))
        .collect();
    spans.sort_by_key(|s| s.1);
    spans
}

fn roots(p: &Project) -> Vec<(u64, u8)> {
    p.chords
        .iter()
        .map(|c| (c.start.0, c.chord.expect("chord").root))
        .collect()
}

fn tonics(p: &Project) -> Vec<(u64, u8)> {
    p.keys.iter().map(|k| (k.at.0, k.tonic)).collect()
}

fn marker_ticks(p: &Project) -> Vec<u64> {
    p.markers.all().iter().map(|m| m.tick.0).collect()
}

fn volume(p: &Project, at: u64) -> f32 {
    p.tracks[0].lanes[0].value_at(Tick(at)).expect("points")
}

/// Eine Take Gruppe über beide Abschnitte, das Material beginnt `lead` Ticks spät. Die Clips
/// ihres Comps ersetzen die der ersten Spur.
fn add_late_take_group(p: &mut Project, lead: u64) {
    let group = p.next_take_group_id();
    let take = p.next_take_id();
    let take_group = TakeGroup {
        id: group,
        start: Tick(0),
        length: Tick(2 * BAR),
        takes: vec![Take {
            id: take,
            name: "Take 1".into(),
            asset: AssetId(0),
            offset: Tick(100),
            lead: Tick(lead),
            length: Tick(2 * BAR),
            gain_db: 0.0,
        }],
        comp: vec![CompSegment {
            take,
            start: Tick(lead),
            length: Tick(2 * BAR - lead),
            fade_in: Tick(0),
            fade_out: Tick(0),
        }],
    };
    p.tracks[0].clips = take_group.materialize(|| p.next_clip_id());
    p.tracks[0].take_groups = vec![take_group];
}

/// Jeder Comp Clip liest die Stelle der Datei, die sein Take dort hat.
fn assert_comp_offsets(p: &Project) {
    for track in &p.tracks {
        for clip in &track.clips {
            let Some(group) = clip.comp_of else {
                continue;
            };
            let group = track
                .take_groups
                .iter()
                .find(|g| g.id == group)
                .expect("group");
            let take = &group.takes[0];
            let first = group.start.0 + take.lead.0;
            assert!(clip.start.0 >= first, "vor dem Material");
            assert_eq!(clip.offset.0, take.offset.0 + clip.start.0 - first);
        }
    }
}

/// Wert der Lane wie vorher, für Stellen von `new` und wo sie vorher lagen.
fn assert_volume_moved(old: &Project, new: &Project, pairs: &[(u64, u64)]) {
    for &(from, to) in pairs {
        let (a, b) = (volume(old, from), volume(new, to));
        assert!((a - b).abs() < 1e-3, "{from} nach {to}: {a} gegen {b}");
    }
}

#[test]
fn the_section_at_a_tick_is_the_one_that_began_last() {
    let (mut p, a, b) = song();
    assert_eq!(p.section_at(Tick(BAR - 1)).map(|s| s.id), Some(a));
    assert_eq!(p.section_at(Tick(BAR)).map(|s| s.id), Some(b));
    assert_eq!(p.section_at(Tick(2 * BAR)), None);
    let inner = section(&mut p, "Break", 100, 100);
    assert_eq!(p.section_at(Tick(150)).map(|s| s.id), Some(inner));
}

#[test]
fn inserting_the_second_section_first_swaps_everything() {
    let (old, a, b) = song();
    let mut p = old.clone();
    let edit = p.move_section(b, Tick(0), MoveMode::Insert).expect("moves");
    assert_sound(&p);
    assert_eq!(
        section_spans(&p),
        [("Refrain", 0, BAR), ("Strophe", BAR, BAR)]
    );
    assert_eq!(
        p.sections.iter().find(|s| s.id == a).map(|s| s.start.0),
        Some(BAR)
    );
    assert_eq!(spans(&p.tracks[0]), [(0, BAR, 0), (BAR, BAR, 0)]);
    assert_eq!(roots(&p), [(0, 7), (BAR, 0)]);
    // Hinter dem Bereich gilt weiter die Tonart, die dort vorher galt.
    assert_eq!(tonics(&p), [(0, 7), (BAR, 0), (2 * BAR, 7)]);
    assert_eq!(marker_ticks(&p), [960, BAR]);
    assert_volume_moved(
        &old,
        &p,
        &[(BAR, 0), (BAR + 960, 960), (0, BAR), (960, BAR + 960)],
    );
    // Die Note über der Grenze ist geteilt, der zweite Teil liegt jetzt vorn.
    let notes: Vec<(u64, u64)> = p.tracks[1]
        .clips
        .iter()
        .flat_map(|c| {
            let ClipContent::Midi { notes } = &c.content else {
                panic!("midi");
            };
            notes.iter().map(|n| (c.start.0 + n.start.0, n.length.0))
        })
        .collect();
    let mut notes = notes;
    notes.sort_unstable();
    assert_eq!(notes, [(0, 100), (2 * BAR - 100, 100)]);
    let after = p.clone();
    edit.revert(&mut p);
    assert_eq!(Timeline::of(&p), Timeline::of(&old));
    edit.apply(&mut p);
    assert_eq!(Timeline::of(&p), Timeline::of(&after));
}

#[test]
fn overwriting_replaces_the_target_and_leaves_a_gap() {
    let (old, a, b) = song();
    let mut p = old.clone();
    p.move_section(a, Tick(BAR), MoveMode::Overwrite)
        .expect("moves");
    assert_sound(&p);
    assert_eq!(section_spans(&p), [("Strophe", BAR, BAR)]);
    assert!(p.sections.iter().all(|s| s.id != b));
    assert_eq!(spans(&p.tracks[0]), [(BAR, BAR, 0)]);
    assert_eq!(roots(&p), [(BAR, 0)]);
    assert_eq!(marker_ticks(&p), [BAR]);
    assert_volume_moved(&old, &p, &[(0, BAR), (960, BAR + 960)]);
}

#[test]
fn overwriting_trims_a_partly_covered_section() {
    let (mut p, a, _) = song();
    p.move_section(a, Tick(BAR + 960), MoveMode::Overwrite)
        .expect("moves");
    assert_sound(&p);
    assert_eq!(
        section_spans(&p),
        [("Refrain", BAR, 960), ("Strophe", BAR + 960, BAR)]
    );
}

#[test]
fn a_duplicate_gets_new_ids_and_pushes_the_rest_back() {
    let (old, a, b) = song();
    let mut p = old.clone();
    let edit = p
        .duplicate_section(a, Tick(BAR), MoveMode::Insert)
        .expect("copies");
    assert_sound(&p);
    assert_eq!(
        section_spans(&p),
        [
            ("Strophe", 0, BAR),
            ("Strophe", BAR, BAR),
            ("Refrain", 2 * BAR, BAR)
        ]
    );
    assert_eq!(
        p.sections.iter().find(|s| s.id == b).map(|s| s.start.0),
        Some(2 * BAR)
    );
    assert_eq!(
        spans(&p.tracks[0]),
        [(0, BAR, 0), (BAR, BAR, 0), (2 * BAR, BAR, 0)]
    );
    assert_eq!(roots(&p), [(0, 0), (BAR, 0), (2 * BAR, 7)]);
    assert_eq!(tonics(&p), [(0, 0), (2 * BAR, 7)]);
    assert_eq!(marker_ticks(&p), [0, BAR, 2 * BAR + 960]);
    assert_volume_moved(
        &old,
        &p,
        &[(960, 960), (960, BAR + 960), (BAR + 960, 2 * BAR + 960)],
    );
    edit.revert(&mut p);
    assert_eq!(Timeline::of(&p), Timeline::of(&old));
}

#[test]
fn deleting_can_close_the_gap_and_cleans_the_pads() {
    let (mut old, a, b) = song();
    let pad = old.next_pad_id();
    old.pads = vec![ScratchPad {
        id: pad,
        name: "Idee".into(),
        items: vec![
            PadItem {
                section: a,
                repeat: 1,
            },
            PadItem {
                section: b,
                repeat: 2,
            },
        ],
    }];
    let mut open = old.clone();
    open.delete_section(a, false).expect("deletes");
    assert_sound(&open);
    assert_eq!(section_spans(&open), [("Refrain", BAR, BAR)]);
    assert_eq!(spans(&open.tracks[0]), [(BAR, BAR, 0)]);
    assert_eq!(open.pads[0].items.len(), 1);

    let mut closed = old.clone();
    let edit = closed.delete_section(a, true).expect("deletes");
    assert_sound(&closed);
    assert_eq!(section_spans(&closed), [("Refrain", 0, BAR)]);
    assert_eq!(spans(&closed.tracks[0]), [(0, BAR, 0)]);
    assert_eq!(roots(&closed), [(0, 7)]);
    assert_eq!(tonics(&closed), [(0, 7)]);
    assert_eq!(marker_ticks(&closed), [960]);
    assert_volume_moved(&old, &closed, &[(BAR, 0), (BAR + 960, 960)]);
    edit.revert(&mut closed);
    assert_eq!(Timeline::of(&closed), Timeline::of(&old));
}

#[test]
fn a_take_group_is_split_with_its_comp() {
    let (mut p, _, b) = song();
    let group = p.next_take_group_id();
    let take = p.next_take_id();
    let take_group = TakeGroup {
        id: group,
        start: Tick(0),
        length: Tick(2 * BAR),
        takes: vec![Take {
            id: take,
            name: "Take 1".into(),
            asset: AssetId(0),
            offset: Tick(100),
            lead: Tick(0),
            length: Tick(2 * BAR),
            gain_db: 0.0,
        }],
        comp: vec![CompSegment {
            take,
            start: Tick(0),
            length: Tick(2 * BAR),
            fade_in: Tick(0),
            fade_out: Tick(0),
        }],
    };
    p.tracks[0].clips = take_group.materialize(|| ClipId(90));
    p.tracks[0].take_groups = vec![take_group];
    p.move_section(b, Tick(0), MoveMode::Insert).expect("moves");
    assert_sound(&p);
    let track = &p.tracks[0];
    assert_eq!(spans(track), [(0, BAR, BAR + 100), (BAR, BAR, 100)]);
    assert_eq!(track.take_groups.len(), 2);
    for g in &track.take_groups {
        assert_eq!(g.length, Tick(BAR));
        assert_eq!(g.comp[0].start, g.start);
        let clip = track
            .clips
            .iter()
            .find(|c| c.start == g.start)
            .expect("clip");
        assert_eq!(clip.comp_of, Some(g.id), "der Clip gehört zu seiner Hälfte");
    }
}

#[test]
fn moves_that_change_nothing_are_refused() {
    let (old, a, b) = song();
    let mut p = old.clone();
    assert_eq!(p.move_section(a, Tick(0), MoveMode::Overwrite), None);
    assert_eq!(p.move_section(a, Tick(BAR), MoveMode::Insert), None);
    assert_eq!(p.move_section(b, Tick(BAR + 1), MoveMode::Insert), None);
    assert_eq!(
        p.duplicate_section(a, Tick(1), MoveMode::Insert),
        None,
        "nicht in sich selbst"
    );
    assert_eq!(p.move_section(a, Tick(u64::MAX), MoveMode::Insert), None);
    assert_eq!(p.delete_section(SectionId(99), true), None);
    assert_eq!(p, old);
}

#[test]
#[ignore = "implemented in next commit"]
fn random_edits_keep_the_project_sound_and_revert_exactly() {
    for seed in 1..200_u64 {
        let mut state = seed;
        let mut next = |limit: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % limit
        };
        let (mut p, _, _) = song();
        add_late_take_group(&mut p, next(2 * BAR - 1));
        for _ in 0..6 {
            if p.sections.is_empty() {
                break;
            }
            let id = p.sections[next(p.sections.len() as u64) as usize].id;
            let to = Tick(next(8) * 960 + next(2) * 333);
            let mode = if next(2) == 0 {
                MoveMode::Insert
            } else {
                MoveMode::Overwrite
            };
            let before = p.clone();
            let edit = match next(3) {
                0 => p.move_section(id, to, mode),
                1 => p.duplicate_section(id, to, mode),
                _ => p.delete_section(id, mode == MoveMode::Insert),
            };
            assert_sound(&p);
            assert_comp_offsets(&p);
            if let Some(edit) = edit {
                let after = Timeline::of(&p);
                edit.revert(&mut p);
                assert_eq!(Timeline::of(&p), Timeline::of(&before), "seed {seed}");
                edit.apply(&mut p);
                assert_eq!(Timeline::of(&p), after, "seed {seed}");
            }
        }
    }
}
