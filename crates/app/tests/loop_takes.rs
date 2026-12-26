//! Loop Aufnahme gegen die echte Engine (ADR 0038), ohne Gerät: was die Engine in der Schleife
//! ausgibt, ist die "aufgenommene" Datei (eine Schleife über den Lautsprecher, ohne Verlust).
//! Aus ihr macht die Oberfläche Takes, und jeder Take muss an seinem Platz wieder dasselbe
//! spielen. Das prüft zugleich, dass die Datei über den Sprung durchläuft, jeder Durchgang eine
//! Schleifenlänge lang ist und die Latenz nur einmal zählt. Dazu mit Vorzähler und Warten auf
//! ladende Dateien: die Datei beginnt dann, bevor die Position läuft, und die Wartezeit kommt wie
//! im Programm aus [`mark_input`].
#![cfg(feature = "gui")]

use std::path::PathBuf;
use std::sync::Arc;

use rustdaw_app::clip_loader::Source;
use rustdaw_app::plan_build::{AssetTiming, build_plan};
use rustdaw_app::record::StartMark;
use rustdaw_app::record_port::{OutputClock, mark_input};
use rustdaw_engine::{ClipAudio, Command, Engine, PLAN_FADE_FRAMES, command_queue};
use rustdaw_model::{AssetId, Clip, ClipContent, Fades, Project, Rgb, Tick, Track, TrackKind};
use rustdaw_ui::history::Edit;
use rustdaw_ui::link::LiveTake;
use rustdaw_ui::song::comp::{material, put_range};
use rustdaw_ui::song::comp_edit::{CompEdit, CompKind, replace_group};
use rustdaw_ui::song::import::{AssetTable, AudioInfo, Probed};
use rustdaw_ui::song::loop_takes::LoopTiming;
use rustdaw_ui::song::record_takes::{LoopRecording, plan_loop_recording};
use rustdaw_ui::timeline::livetake::LiveRecording;
use rustdaw_ui::timeline::viewport::Viewport;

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
            warp: None,
        },
        comp_of: None,
    }
}

/// Was vor dem Lauf der Position geschah, in Frames.
#[derive(Clone, Copy, Default)]
struct Wait {
    /// Play geht erst so spät an die Engine ("Lädt…"), unterwegs ein Sprung.
    loading: usize,
    /// Vorzähler der Engine.
    count_in: usize,
    /// Zur Hälfte des Vorzählers ein Sprung zum Start: er bricht den Vorzähler ab.
    seek_in_count_in: bool,
}

impl Wait {
    /// So viele Frames steht die Position.
    fn held(&self) -> usize {
        let count_in = if self.seek_in_count_in {
            self.count_in / 2
        } else {
            self.count_in
        };
        self.loading + count_in
    }
}

/// Ein Lauf: ab welchem Tick, mit Schleife oder ohne, wie lange die Position läuft.
#[derive(Clone, Copy)]
struct Run {
    start: u64,
    looped: bool,
    frames: usize,
    wait: Wait,
}

struct Rendered {
    /// Linker Kanal ab dem Beginn der Aufnahme.
    out: Vec<f32>,
    latency: usize,
    /// Was der Eingabe Callback festhält.
    mark: StartMark,
}

fn render(
    project: &Project,
    timing: &[AssetTiming],
    sources: &[(AssetId, Source)],
    run: Run,
) -> Rendered {
    let (mut tx, rx) = command_queue(SR as f32);
    let mut engine = Engine::new(SR as f32, rx, Vec::new());
    let mut plan = build_plan(1, SR, project, timing, |id| {
        sources.iter().find(|s| s.0 == id).map(|s| s.1.clone())
    });
    plan.count_in_frames = run.wait.count_in as u64;
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.set_plan(Box::new(plan)).unwrap();
    // Der Plan und der Master stehen, bevor die Wiedergabe beginnt.
    engine.render(&mut vec![0.0; 2 * 4096]);
    let position = engine.position();
    let latency = engine.latency_samples();
    let clock = OutputClock {
        health: None,
        engine_frames: latency as u32,
        buffer_frames: 0,
        rate: SR,
    };
    let mark = StartMark::default();
    let mut out = Vec::new();
    let mut record = |engine: &mut Engine, frames: usize| {
        for at in (0..frames).step_by(256) {
            let mut block = vec![0.0; 2 * 256.min(frames - at)];
            engine.render(&mut block);
            out.extend(block.iter().step_by(2));
            mark_input(&mark, &position, 0, &clock);
        }
    };
    tx.send(Command::SetLoop { on: run.looped }).unwrap();
    // Beim Warten steht die Position erst woanders, der Sprung zum Start kommt unterwegs.
    let first = if run.wait.loading > 0 || run.wait.seek_in_count_in {
        run.start + 960
    } else {
        run.start
    };
    tx.send(Command::Seek { tick: first }).unwrap();
    mark_input(&mark, &position, 0, &clock);
    record(&mut engine, run.wait.loading / 2);
    tx.send(Command::Seek { tick: run.start }).unwrap();
    record(&mut engine, run.wait.loading - run.wait.loading / 2);
    tx.send(Command::Play).unwrap();
    if run.wait.seek_in_count_in {
        record(&mut engine, run.wait.count_in / 2);
        tx.send(Command::Seek { tick: run.start }).unwrap();
        record(&mut engine, run.frames);
    } else {
        record(&mut engine, run.wait.count_in + run.frames);
    }
    Rendered { out, latency, mark }
}

fn memory(samples: &[f32]) -> Source {
    Source::Memory(Arc::new(ClipAudio::new(samples.to_vec(), samples.to_vec())))
}

/// Der wachsende Clip der Aufnahme `file`, je 256 Frames ein Spitzenpaar.
fn live(file: &[f32], start: Tick, lead_micros: u64, wait_micros: u64) -> LiveRecording {
    let peaks = file
        .chunks(256)
        .map(|c| {
            c.iter()
                .fold((f32::MAX, f32::MIN), |(lo, hi), &s| (lo.min(s), hi.max(s)))
        })
        .collect();
    let batch = LiveTake {
        track: None,
        start,
        lead_micros,
        wait_micros: Some(wait_micros),
        sample_rate: SR,
        frames_per_peak: 256,
        peaks,
        lost: 0,
    };
    LiveRecording::new(&batch, None)
}

/// Nimmt ab `start` Ticks in der Schleife auf und prüft Takes, Comp und den wachsenden Clip
/// gegen das linear Gehörte.
fn loopback(start: u64, wait: Wait, punch: Option<(Tick, Tick)>) {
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
    let linear = Run {
        start: 0,
        looped: false,
        frames: 4 * SR as usize,
        wait: Wait::default(),
    };

    // Linear gehört: so klingt jede Stelle der Zeitleiste.
    let heard = render(&project, &timing, &sources, linear);
    let (heard, latency) = (heard.out, heard.latency);

    // Bis zum Schleifenende, ein ganzer Durchgang, ein angefangener (0,8 s).
    let first_pass = (LOOP.1.0 - start) as usize * PER_TICK;
    let looped = Run {
        start,
        looped: true,
        frames: first_pass + (2.8 * f64::from(SR)) as usize,
        wait,
    };
    let recorded = render(&project, &timing, &sources, looped);
    let mark = &recorded.mark;
    let begin = Tick(mark.tick().expect("Start"));
    assert_eq!(begin, Tick(start), "der Sprung beim Warten zählt");
    let lead_micros = mark.lag_micros().expect("Lag");
    let waited = mark.waited_frames().expect("die Position lief");
    assert_eq!(waited as usize, wait.held());
    let recorded = recorded.out;

    let mut assets = AssetTable::seeded_from(&project);
    let file = Probed {
        path: PathBuf::from("/r/rec.wav"),
        result: Ok(AudioInfo {
            duration_seconds: recorded.len() as f64 / f64::from(SR),
            peaks: Vec::new(),
            detail: None,
        }),
    };
    let loop_timing = LoopTiming {
        range: LOOP,
        start: begin,
        lead_seconds: lead_micros as f64 / 1e6,
        wait_seconds: waited as f64 / f64::from(SR),
    };
    let Some(LoopRecording::Takes(edit)) =
        plan_loop_recording(&mut project, &mut assets, &file, loop_timing, punch)
    else {
        panic!("keine Takes");
    };
    edit.apply_project(&mut project);
    let group = project.tracks[1].take_groups[0].clone();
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
    let worst = std::cell::Cell::new(0.0f32);
    let compare = |project: &Project, from: Tick, to: Tick, what: &str| {
        let out = render(project, &timing, &sources, linear).out;
        let (from, to) = (
            from.0 as usize * PER_TICK + margin,
            to.0 as usize * PER_TICK - margin,
        );
        assert!(from < to, "{what}: nichts zu vergleichen");
        // Der Ausgang verstärkt zweimal (aufgenommen und abgespielt), mit demselben Faktor.
        let gain = heard[latency + from] / reference[from];
        for t in (from..to).step_by(97) {
            let want = heard[latency + t] * gain;
            let got = out[latency + t];
            // Die Referenz steigt je Sample um `STEP`: der Abstand ist ein Versatz in Samples.
            let off = (got - want) / (STEP * gain * gain);
            worst.set(worst.get().max(off.abs()));
            assert!(
                (got - want).abs() <= TOLERANCE,
                "{what}: Sample {t}, {got} statt {want}, Versatz {:.1} ms",
                off / 48.0
            );
        }
    };
    for (i, segment) in group.comp.iter().enumerate() {
        compare(&project, segment.start, segment.end(), &format!("Comp {i}"));
    }
    assert_eq!(group.takes.len(), 3);
    // Take 1 beginnt am Start (um die Latenz davor) oder am Anfang der Gruppe, nie im
    // Vorzähler.
    let lead_ticks = (latency / PER_TICK) as u64;
    let first = group.start.0 + group.takes[0].lead.0;
    let expected = (start - lead_ticks).max(group.start.0);
    assert!(
        first.abs_diff(expected) <= 1,
        "Take 1 ab {first} statt {expected}"
    );

    // Der wachsende Clip zeigt im ersten Durchgang dasselbe am selben Platz.
    let wait_micros = waited * 1_000_000 / u64::from(SR);
    let growing = live(&recorded, begin, lead_micros, wait_micros);
    let shown = growing.span(&project).0;
    assert!(
        shown.0.abs_diff(start - lead_ticks) <= 1,
        "Beginn {shown:?}"
    );
    // 2000 Pixel je Sekunde.
    let viewport = Viewport::new(40_000.0, 2000.0 / 1920.0);
    let columns = growing.columns(&project, &viewport, (0.0, 40_000.0), 1.0);
    let at = Tick(first + 480);
    let x = viewport.tick_to_x(at) as f32;
    let column = columns
        .iter()
        .find(|c| c.0 <= x && x < c.0 + 1.0)
        .expect("Spalte");
    let want = heard[latency + at.0 as usize * PER_TICK];
    assert!(
        (column.2 - want).abs() <= STEP * 600.0,
        "live: {} statt {want}",
        column.2
    );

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
    // Mit `--nocapture` sichtbar: der größte Versatz aller Vergleiche.
    eprintln!(
        "Wartezeit {:.0} ms, größter Versatz {:.3} ms",
        waited as f64 / 48.0,
        worst.get() / 48.0
    );
}

/// 1,5 s Vorzähler, bewusst keine Schleifenlänge: ein Versatz um einen Durchgang fiele sonst
/// nicht auf.
const COUNT_IN: Wait = Wait {
    loading: 0,
    count_in: 72_000,
    seek_in_count_in: false,
};

/// 0,7 s "Lädt…".
const LOADING: Wait = Wait {
    loading: 33_600,
    count_in: 0,
    seek_in_count_in: false,
};

/// 0,2 s hinter dem Schleifenanfang: ein später erster Durchgang.
const LATE: u64 = LOOP.0.0 + 384;

#[test]
fn every_take_of_a_loopback_recording_plays_what_was_heard_at_its_place() {
    loopback(LATE, Wait::default(), None);
}

#[test]
fn with_a_count_in_every_take_lies_at_its_place() {
    loopback(LATE, COUNT_IN, None);
    loopback(LOOP.0.0, COUNT_IN, None);
}

#[test]
fn after_waiting_for_loading_files_every_take_lies_at_its_place() {
    loopback(LATE, LOADING, None);
}

#[test]
fn a_start_in_the_middle_of_the_loop_keeps_the_count_in_out_of_the_first_take() {
    loopback(LOOP.0.0 + 1920, COUNT_IN, None);
}

#[test]
fn a_seek_during_the_count_in_moves_the_takes_with_it() {
    let jump = Wait {
        seek_in_count_in: true,
        ..COUNT_IN
    };
    loopback(LATE, jump, None);
}

#[test]
fn punch_and_count_in_cut_the_group_at_the_punch_points() {
    let punch = Some((Tick(LOOP.0.0 + 768), Tick(LOOP.0.0 + 3072)));
    loopback(LATE, COUNT_IN, punch);
}
