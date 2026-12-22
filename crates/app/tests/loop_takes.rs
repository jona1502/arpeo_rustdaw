//! Loop Aufnahme gegen die echte Engine (ADR 0038), ohne Gerät: was die Engine in der Schleife
//! ausgibt, ist die "aufgenommene" Datei (eine Schleife über den Lautsprecher, ohne Verlust).
//! Aus ihr macht die Oberfläche Takes, und jeder Take muss an seinem Platz wieder dasselbe
//! spielen. Das prüft zugleich, dass die Datei über den Sprung durchläuft, jeder Durchgang eine
//! Schleifenlänge lang ist und die Latenz nur einmal zählt.
#![cfg(feature = "gui")]

use std::path::PathBuf;
use std::sync::Arc;

use rustdaw_app::clip_loader::Source;
use rustdaw_app::plan_build::{AssetTiming, build_plan};
use rustdaw_engine::{ClipAudio, Command, Engine, PLAN_FADE_FRAMES, command_queue};
use rustdaw_model::{AssetId, Clip, ClipContent, Fades, Project, Rgb, Tick, Track, TrackKind};
use rustdaw_ui::history::Edit;
use rustdaw_ui::song::comp::{material, put_range};
use rustdaw_ui::song::comp_edit::{CompEdit, CompKind, replace_group};
use rustdaw_ui::song::import::{AssetTable, AudioInfo, Probed};
use rustdaw_ui::song::loop_takes::LoopTiming;
use rustdaw_ui::song::record_takes::{LoopRecording, plan_loop_recording};

const SR: u32 = 48_000;
/// 120 BPM: 1920 Ticks je Sekunde, 25 Samples je Tick.
const PER_TICK: usize = 25;
/// Die Schleife von 1 s bis 3 s.
const LOOP: (Tick, Tick) = (Tick(1920), Tick(5760));
/// Anstieg der Referenz je Sample: aus dem Wert folgt die Stelle.
const STEP: f32 = 3.0e-6;
/// Offsets sind ganze Ticks: bis zu einem halben Tick und etwas Rundung daneben.
const TOLERANCE: f32 = STEP * 15.0;

fn clip(project: &mut Project, asset: u32, length: u64) -> Clip {
    Clip {
        id: project.next_clip_id(),
        start: Tick(0),
        length: Tick(length),
        offset: Tick(0),
        name: "ref".into(),
        color: None,
        content: ClipContent::Audio {
            asset: AssetId(asset),
            gain_db: 0.0,
            fades: Fades::NONE,
        },
        comp_of: None,
    }
}

/// Rendert `frames` Frames ab `start` (Ticks) und gibt den linken Kanal zurück, dazu die Latenz.
fn render(
    project: &Project,
    timing: &[AssetTiming],
    sources: &[(AssetId, Source)],
    start: u64,
    looped: bool,
    frames: usize,
) -> (Vec<f32>, usize) {
    let (mut tx, rx) = command_queue(SR as f32);
    let mut engine = Engine::new(SR as f32, rx, Vec::new());
    let plan = build_plan(1, SR, project, timing, |id| {
        sources.iter().find(|s| s.0 == id).map(|s| s.1.clone())
    });
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.set_plan(Box::new(plan)).unwrap();
    // Der Plan und der Master stehen, bevor die Wiedergabe beginnt.
    engine.render(&mut vec![0.0; 2 * 4096]);
    tx.send(Command::SetLoop { on: looped }).unwrap();
    tx.send(Command::Seek { tick: start }).unwrap();
    tx.send(Command::Play).unwrap();
    let mut out = vec![0.0; 2 * frames];
    for block in out.chunks_mut(2 * 256) {
        engine.render(block);
    }
    (
        out.iter().step_by(2).copied().collect(),
        engine.latency_samples(),
    )
}

fn memory(samples: &[f32]) -> Source {
    Source::Memory(Arc::new(ClipAudio::new(samples.to_vec(), samples.to_vec())))
}

#[test]
fn every_take_of_a_loopback_recording_plays_what_was_heard_at_its_place() {
    let mut project = Project::new("loop");
    project.tempo_map.set_tempo(Tick::ZERO, 120.0);
    project.loop_range = Some(LOOP);
    let reference: Vec<f32> = (0..5 * SR as usize).map(|i| i as f32 * STEP).collect();
    for armed in [false, true] {
        let id = project.next_track_id();
        let mut track = Track::new(id, "t", Rgb(1, 2, 3), TrackKind::Audio);
        track.rec_arm = armed;
        project.tracks.push(track);
    }
    let original = clip(&mut project, 0, 9600);
    project.tracks[0].clips.push(original);
    let mut timing = vec![AssetTiming {
        id: AssetId(0),
        duration_seconds: 5.0,
        nominal_ticks: Tick(9600),
    }];
    let mut sources = vec![(AssetId(0), memory(&reference))];

    // Linear gehört: so klingt jede Stelle der Zeitleiste.
    let (heard, latency) = render(&project, &timing, &sources, 0, false, 4 * SR as usize);

    // Die Aufnahme beginnt 0,2 s hinter dem Schleifenanfang: ein später erster Durchgang, ein
    // ganzer, ein angefangener (0,7 s).
    let start = LOOP.0.0 + 384;
    let frames = (1.8 + 2.0 + 0.7) * f64::from(SR);
    let (recorded, _) = render(&project, &timing, &sources, start, true, frames as usize);

    let mut assets = AssetTable::seeded_from(&project);
    let file = Probed {
        path: PathBuf::from("/r/rec.wav"),
        result: Ok(AudioInfo {
            duration_seconds: recorded.len() as f64 / f64::from(SR),
            peaks: Vec::new(),
            detail: None,
        }),
    };
    let looped = LoopTiming {
        range: LOOP,
        start: Tick(start),
        lead_seconds: latency as f64 / f64::from(SR),
    };
    let Some(LoopRecording::Takes(edit)) =
        plan_loop_recording(&mut project, &mut assets, &file, looped, None)
    else {
        panic!("keine Takes");
    };
    edit.apply_project(&mut project);
    let group = project.tracks[1].take_groups[0].clone();
    assert_eq!(group.takes.len(), 3);
    assert!(
        group.takes[0].lead > Tick(300),
        "spät: {:?}",
        group.takes[0]
    );
    let asset = group.takes[0].asset;
    let info = assets.get(asset).expect("Datei");
    timing.push(AssetTiming {
        id: asset,
        duration_seconds: info.duration_seconds,
        nominal_ticks: info.nominal_ticks,
    });
    sources.push((asset, memory(&recorded)));
    // Nur noch die Aufnahme klingt.
    project.tracks[0].mute = true;

    // Die Ränder liegen in den Blenden des Plans und der Stücke (5 ms), dort wird nicht
    // verglichen.
    let margin = 2 * PLAN_FADE_FRAMES as usize + SR as usize / 100;
    let compare = |project: &Project, from: Tick, to: Tick, what: &str| {
        let (out, _) = render(project, &timing, &sources, 0, false, 4 * SR as usize);
        let (from, to) = (
            from.0 as usize * PER_TICK + margin,
            to.0 as usize * PER_TICK - margin,
        );
        // Der Ausgang verstärkt zweimal (aufgenommen und abgespielt), mit demselben Faktor.
        let gain = heard[latency + from] / reference[from];
        for t in (from..to).step_by(97) {
            let want = heard[latency + t] * gain;
            let got = out[latency + t];
            assert!(
                (got - want).abs() <= TOLERANCE,
                "{what}: Sample {t}, {got} statt {want}"
            );
        }
    };
    // Das Comp: der letzte Take, dahinter der vorige.
    let short_end = group.start.0 + group.takes[2].length.0;
    compare(&project, group.start, Tick(short_end), "letzter Take");
    compare(&project, Tick(short_end), group.end(), "Rest aus Take 2");

    for (i, take) in group.takes.iter().enumerate() {
        let (from, to) = material(&group, take);
        let now = project.tracks[1].take_groups[0].clone();
        let new = put_range(&now, take.id, from, to, Tick(10));
        let track = project.tracks[1].id;
        if let Some(change) = replace_group(&mut project, track, now.id, Some(new)) {
            CompEdit {
                kind: CompKind::Select,
                changes: vec![change],
                new_track: None,
            }
            .apply_project(&mut project);
        }
        compare(&project, from, to, &format!("Take {}", i + 1));
    }
}
