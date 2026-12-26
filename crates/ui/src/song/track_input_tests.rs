//! Eingang je Spur: Auswahl, Beschriftung, Edit, Nummern.

use super::*;
use crate::history::History;
use rustdaw_model::{
    Clip, ClipContent, Fades, Rgb, Take, TakeGroup, TakeGroupId, TakeId, Tick, Track,
};

const MONO5: InputChannels = InputChannels::Mono(4);

fn ports(count: u16, names: &[&str]) -> InputPorts {
    InputPorts {
        count,
        names: names.iter().map(|&n| n.to_owned()).collect(),
        global: InputChannels::default_for(count),
    }
}

fn project(kinds: &[TrackKind]) -> Project {
    let mut p = Project::new("t");
    for (i, &kind) in kinds.iter().enumerate() {
        let id = p.next_track_id();
        p.tracks
            .push(Track::new(id, format!("Spur {i}"), Rgb(1, 2, 3), kind));
    }
    p
}

fn labels(options: &[InputOption]) -> Vec<&str> {
    options.iter().map(|o| o.label.as_str()).collect()
}

#[test]
fn the_choice_is_global_then_every_input_then_the_pairs() {
    let got = input_options(Some(InputChannels::Mono(1)), Some(&ports(4, &[])));
    assert_eq!(
        labels(&got),
        [
            "Wie global: Stereo 1+2",
            "Mono Eingang 1",
            "Mono Eingang 2",
            "Mono Eingang 3",
            "Mono Eingang 4",
            "Stereo 1+2",
            "Stereo 3+4",
        ]
    );
    let current: Vec<bool> = got.iter().map(|o| o.current).collect();
    assert_eq!(current, [false, false, true, false, false, false, false]);
    assert!(got.iter().all(|o| !o.missing));
}

#[test]
fn names_of_the_device_stand_behind_the_number() {
    let ports = ports(2, &["Mic", "Line"]);
    let got = input_options(None, Some(&ports));
    assert_eq!(
        labels(&got),
        [
            "Wie global: Stereo 1+2 (Mic, Line)",
            "Mono Eingang 1 (Mic)",
            "Mono Eingang 2 (Line)",
            "Stereo 1+2 (Mic, Line)",
        ]
    );
}

#[test]
fn an_input_the_device_lost_stays_chosen_and_says_what_is_used_instead() {
    let two = ports(2, &[]);
    let got = input_options(Some(MONO5), Some(&two));
    let last = got.last().unwrap();
    assert_eq!(last.input, Some(MONO5));
    assert!(last.missing && last.current);
    assert_eq!(last.label, "Mono Eingang 5 fehlt, nimmt Stereo 1+2");
    // Mit dem alten Gerät gilt sie wieder.
    let got = input_options(Some(MONO5), Some(&ports(8, &[])));
    assert!(got.iter().all(|o| !o.missing));
    assert_eq!(got.iter().filter(|o| o.current).count(), 1);
}

#[test]
fn before_the_device_answers_the_choice_is_shown_without_judging_it() {
    let got = input_options(Some(MONO5), None);
    assert_eq!(labels(&got), ["Wie global", "Mono Eingang 5"]);
    assert!(!got[1].missing && got[1].current);
}

#[test]
fn the_edit_sets_undoes_and_refuses_tracks_without_an_input() {
    let mut p = project(&[TrackKind::Audio, TrackKind::Midi, TrackKind::Bus]);
    let ids: Vec<TrackId> = p.tracks.iter().map(|t| t.id).collect();
    assert_eq!(input_edit(&p, ids[0], None), None, "unverändert");
    assert_eq!(input_edit(&p, ids[1], Some(MONO5)), None, "MIDI");
    assert_eq!(input_edit(&p, ids[2], Some(MONO5)), None, "Bus");
    let edit = input_edit(&p, ids[0], Some(MONO5)).expect("Edit");
    assert_eq!(edit.label(), "Eingang von Spur 0 auf Mono Eingang 5");
    let mut history = History::new();
    edit.apply_project(&mut p);
    history.push(edit);
    assert_eq!(p.tracks[0].input, Some(MONO5));
    history.undo_in(&mut p);
    assert_eq!(p.tracks[0].input, None);
    history.redo_in(&mut p);
    assert_eq!(p.tracks[0].input, Some(MONO5));
}

#[test]
fn only_armed_or_monitored_audio_tracks_need_the_device() {
    let mut p = project(&[
        TrackKind::Audio,
        TrackKind::Midi,
        TrackKind::Audio,
        TrackKind::Audio,
    ]);
    assert!(input_routes(&p, &HashSet::new()).is_empty(), "Gerät zu");
    p.tracks[1].rec_arm = true;
    p.tracks[2].rec_arm = true;
    p.tracks[2].input = Some(MONO5);
    let monitored = HashSet::from([p.tracks[3].id, p.tracks[2].id]);
    let routes = input_routes(&p, &monitored);
    let got: Vec<_> = routes.iter().map(|r| (r.index, r.input)).collect();
    assert_eq!(got, [(2, Some(MONO5)), (3, None)]);
}

fn named_clip(p: &mut Project, name: &str) -> Clip {
    Clip {
        id: p.next_clip_id(),
        start: Tick(0),
        length: Tick(10),
        offset: Tick(0),
        name: name.into(),
        color: None,
        content: ClipContent::Audio {
            asset: rustdaw_model::AssetId(0),
            gain_db: 0.0,
            fades: Fades::NONE,
            warp: None,
        },
        comp_of: None,
    }
}

#[test]
fn the_number_goes_on_behind_clips_and_takes_of_the_same_name() {
    let mut p = project(&[TrackKind::Audio]);
    p.tracks[0].name = "Lead Vocal".into();
    p.tracks[0].rec_arm = true;
    assert_eq!(record_tracks(&p)[0].number, 1);
    for name in [
        "Lead Vocal 03",
        "Lead Vocal",
        "Lead Vocal Dopplung 09",
        "Lead Vocal x7",
    ] {
        let clip = named_clip(&mut p, name);
        p.tracks[0].clips.push(clip);
    }
    assert_eq!(record_tracks(&p)[0].number, 4);
    let clip = named_clip(&mut p, "Lead Vocal 05 mono");
    p.tracks[0].clips.push(clip);
    assert_eq!(record_tracks(&p)[0].number, 6);
    p.tracks[0].take_groups.push(TakeGroup {
        id: TakeGroupId(0),
        start: Tick(0),
        length: Tick(10),
        takes: vec![Take {
            id: TakeId(0),
            name: "Lead Vocal 11 Take 2".into(),
            asset: rustdaw_model::AssetId(0),
            offset: Tick(0),
            lead: Tick(0),
            length: Tick(10),
            gain_db: 0.0,
        }],
        comp: Vec::new(),
    });
    let got = record_tracks(&p);
    assert_eq!((got[0].number, got[0].name.as_str()), (12, "Lead Vocal"));
}
