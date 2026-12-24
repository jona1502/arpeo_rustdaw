//! Tune folgt einer anderen Spur (ADR 0075): Plan, Einfrieren und Export geben die Noten mit.

use std::sync::Arc;

use rustdaw_dsp::rack::RackKind;
use rustdaw_engine::{ClipAudio, InsertKind, Plan};
use rustdaw_model::{AssetId, Project, Rgb, Tick, Track, TrackId, TrackKind};

use crate::clip_loader::Source;
use crate::export::render::{ExportJob, Length, render, span};
use crate::freeze::{InsertSetting, render_track};
use crate::plan_build::tests::{add_clip, add_midi_clip, project};
use crate::plan_build::{AssetTiming, build_plan};

const SR: u32 = 48_000;
const SECS: usize = 3;
/// Gesungen, in der Melodie und in der chromatischen Tonleiter am naechsten.
const SUNG: f32 = 55.3;
const MELODY: u8 = 58;

fn hz(note: f32) -> f32 {
    440.0 * ((note - 69.0) / 12.0).exp2()
}

/// Eine obertonreiche Stimme auf [`SUNG`].
fn source(_: AssetId) -> Option<Source> {
    let turn = std::f32::consts::TAU * hz(SUNG) / SR as f32;
    let x: Vec<f32> = (0..SECS * SR as usize)
        .map(|i| {
            let part = |k: i32| (turn * k as f32 * i as f32).cos() * 0.1 / k as f32;
            (1..8).map(part).sum()
        })
        .collect();
    Some(Source::Memory(Arc::new(ClipAudio::new(x.clone(), x))))
}

fn timing() -> Vec<AssetTiming> {
    vec![AssetTiming {
        id: AssetId(1),
        duration_seconds: SECS as f64,
        nominal_ticks: Tick(6 * 960),
    }]
}

/// Gesang und eine stumme MIDI Spur, die eine lange Note vorgibt.
fn song() -> Project {
    let mut p = project(120.0);
    add_clip(&mut p, 0, 1, (0, 5_760, 0), 0.0);
    let id = p.next_track_id();
    let mut melody = Track::new(id, "Melodie", Rgb(1, 2, 3), TrackKind::Midi);
    melody.mute = true;
    p.tracks.push(melody);
    add_midi_clip(&mut p, 1, (0, 5_760, 0), &[(0, 5_760, MELODY, 100)]);
    p
}

/// Tune, hart, das der Spur `source` folgt.
fn tune(source: TrackId) -> Vec<InsertSetting> {
    let params = RackKind::Tuner.params();
    let mut values: Vec<f32> = params.iter().map(|p| p.default).collect();
    let mut set = |name: &str, value: f32| {
        let at = params.iter().position(|p| p.name == name).expect(name);
        values[at] = value;
    };
    set("Modus", 1.0);
    set("Ziel", 1.0);
    set("Quelle", (source.0 + 1) as f32);
    vec![InsertSetting {
        slot: 0,
        kind: InsertKind::Rack(RackKind::Tuner),
        bypass: false,
        values,
        plugin: None,
    }]
}

/// Welcher der beiden Grundtoene in der Mitte klingt.
fn sounds_like(x: &[f32]) -> u8 {
    let x = &x[SR as usize..2 * SR as usize];
    let level = |note: u8| {
        let turn = std::f32::consts::TAU * hz(f32::from(note)) / SR as f32;
        let (mut re, mut im) = (0.0, 0.0);
        for (i, v) in x.iter().enumerate() {
            let (s, c) = (turn * i as f32).sin_cos();
            (re, im) = (re + v * c, im + v * s);
        }
        re.hypot(im)
    };
    if level(MELODY) > level(55) {
        MELODY
    } else {
        55
    }
}

fn plan(p: &Project) -> Plan {
    build_plan(1, SR, p, &timing(), source)
}

#[test]
fn the_plan_carries_the_notes_of_every_midi_track() {
    let mut p = song();
    let steps = |p: &Project| {
        let plan = plan(p);
        let ids: Vec<u32> = plan.guides.iter().map(|g| g.id).collect();
        assert_eq!(ids, [p.tracks[1].id.0]);
        plan.guides[0].steps.clone()
    };
    let before = steps(&p);
    assert_eq!((before[0].at, before[0].notes), (0, 1 << MELODY));
    assert_eq!((before[1].at, before[1].notes), (SECS as u64 * 48_000, 0));
    // Doppeltes Tempo, halbe Laenge.
    p.tempo_map.set_tempo(Tick::ZERO, 240.0);
    assert_eq!(steps(&p)[1].at, SECS as u64 * 24_000);
}

/// Eine eingefrorene MIDI Spur traegt ihre Datei und daneben noch die Noten, die nicht mehr
/// klingen (siehe `rustdaw_ui::song::freeze::apply`).
#[test]
fn a_frozen_source_still_gives_its_notes_without_playing_them() {
    let mut p = song();
    assert!(!plan(&p).notes.is_empty());
    add_clip(&mut p, 1, 1, (0, 5_760, 0), 0.0);
    let plan = plan(&p);
    assert!(plan.notes.is_empty());
    assert_eq!(plan.guides[0].steps.len(), 2);
}

#[test]
fn a_frozen_voice_sings_the_melody() {
    let p = song();
    for (source_track, want) in [(p.tracks[1].id, MELODY), (TrackId(77), 55)] {
        let ins = tune(source_track);
        let out = render_track(
            &p,
            p.tracks[0].id,
            SR,
            &timing(),
            (&ins, None),
            source,
            &|_| {},
        )
        .unwrap();
        assert_eq!(sounds_like(&out.left), want);
    }
}

#[test]
fn the_mix_and_the_stem_sing_the_melody() {
    let p = song();
    let inserts = [(p.tracks[0].id, tune(p.tracks[1].id))];
    let job = ExportJob {
        project: &p,
        assets: &timing(),
        sample_rate: SR,
        inserts: &inserts,
        master_inserts: &[],
        master_gain: 1.0,
        rack: None,
    };
    let whole = span(&job, false).unwrap();
    for stem in [None, Some(0)] {
        let length = Length::Exact(SECS * SR as usize);
        let out = render(&job, stem, whole, length, &mut source, &|_| true).unwrap();
        assert_eq!(sounds_like(&out.left), MELODY, "{stem:?}");
    }
}

/// Die Oberflaeche nennt die Regler nach ihrer Nummer.
#[cfg(feature = "gui")]
#[test]
fn the_ui_means_the_knobs_of_the_effect() {
    use rustdaw_ui::tune_melody::{GOAL, SOURCE};
    let params = RackKind::Tuner.params();
    assert_eq!((params[GOAL].name, params[SOURCE].name), ("Ziel", "Quelle"));
}
