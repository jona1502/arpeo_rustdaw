//! Aufnahme des Masters, während die Songposition noch steht: Vorzähler und Warten auf ladende
//! Dateien (ADR 0027, Nachtrag Vorzähler). Echte Engine ohne Gerät, der Takt der Oberfläche ist
//! `BridgeCore::poll`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustdaw_engine::{AudioRegion, ClipAudio, Plan, PlanTrack, TempoTable};
use rustdaw_model::{Clip, Project, Tick};
use rustdaw_ui::song::import::{
    Anchor, AssetTable, AudioInfo, Probed, length_in_ticks, plan_new_track_clip,
};
use rustdaw_ui::song::record_place::TakeTiming;
use rustdaw_ui::theme::Theme;

use super::*;

const SR: u32 = 48_000;
const BLOCK: usize = 480;
/// 120 bpm: eine Sekunde sind 1920 Ticks.
const SEC: u64 = 1920;
const TOLERANCE: f64 = 0.002;

struct Rig {
    core: BridgeCore,
    engine: Engine,
    dir: PathBuf,
}

impl Rig {
    /// `count_in` Sekunden Vorzähler, ein Stoß im Song bei `marker_at` Sekunden.
    fn new(name: &str, count_in: f64, marker_at: f64) -> Self {
        let (core, engine) = BridgeCore::demo(SR as f32);
        let dir = std::env::temp_dir().join(format!(
            "arpeo-recordwait-master-{}-{name}",
            std::process::id()
        ));
        let mut rig = Self { core, engine, dir };
        let mut plan = Plan::new(1, SR);
        plan.tempo = TempoTable::from_bpm(SR, 960, &[(0, 120.0)]);
        plan.tracks = vec![PlanTrack::default()];
        plan.regions = vec![AudioRegion {
            stream_slot: None,
            fade: Default::default(),
            start_sample: (marker_at * f64::from(SR)).round() as u64,
            len_samples: 48,
            source_offset_samples: 0,
            gain: 1.0,
            track: 0,
            audio: Arc::new(ClipAudio::mono(vec![0.8; 48])),
        }];
        plan.count_in_frames = (count_in * f64::from(SR)).round() as u64;
        rig.core.tx.set_plan(Box::new(plan)).unwrap();
        rig.run(0.05);
        rig
    }

    /// Rendert und führt nach jedem Block den Takt der Oberfläche aus. Die kurze Pause lässt
    /// dem Capture Thread Zeit, den Abgriff zu leeren.
    fn run(&mut self, seconds: f64) {
        let blocks = (seconds * f64::from(SR) / BLOCK as f64).round() as usize;
        let mut block = vec![0.0f32; 2 * BLOCK];
        for _ in 0..blocks {
            self.engine.render(&mut block);
            self.core.poll(&mut |_| {});
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn record(&mut self) {
        let dir = self.dir.clone();
        self.core.start_master_take_in(Some(dir));
    }

    /// Stoppt und liefert den Master Take und den linken Kanal seiner Datei.
    fn stop(&mut self) -> (MasterTake, Vec<f32>) {
        self.core.stop_master_take();
        let until = Instant::now() + Duration::from_secs(10);
        let mut takes = loop {
            let takes = self.core.take_master_takes();
            if !takes.is_empty() || Instant::now() > until {
                break takes;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(takes.len(), 1, "{takes:?}");
        let take = takes.remove(0);
        let done = take.result.as_ref().expect("done");
        let left = hound::WavReader::open(&done.path)
            .unwrap()
            .samples::<f32>()
            .map(Result::unwrap)
            .step_by(2)
            .collect();
        let _ = std::fs::remove_dir_all(&self.dir);
        (take, left)
    }
}

/// Der Clip, den die Oberfläche für den Master Take anlegt, `None` ohne Clip.
fn clip_of(take: &MasterTake, data: &[f32]) -> Option<Clip> {
    let mut project = Project::new("t");
    let anchor = Anchor::Take(TakeTiming {
        start: Tick(take.start_tick),
        lead_micros: 0,
        wait_micros: take.wait_micros?,
    });
    let probed = Probed {
        path: take.result.as_ref().expect("done").path.clone(),
        result: Ok(AudioInfo {
            duration_seconds: data.len() as f64 / f64::from(SR),
            peaks: Vec::new(),
            detail: None,
        }),
    };
    let plan = plan_new_track_clip(
        &mut project,
        &mut AssetTable::default(),
        &Theme::dark(),
        probed,
        anchor,
        "Resample",
    );
    plan.edit.map(|edit| edit.entries[0].clip.clone())
}

fn assert_plays(take: &MasterTake, data: &[f32], at: f64) -> Clip {
    let clip = clip_of(take, data).expect("a clip");
    let frame = data
        .iter()
        .position(|s| s.abs() > 0.05)
        .expect("the marker is in the file");
    let project = Project::new("t");
    let duration = data.len() as f64 / f64::from(SR);
    let nominal = length_in_ticks(&project, Tick::ZERO, duration);
    let skip = clip.offset.0 as f64 / nominal.0 as f64 * duration;
    let in_clip = frame as f64 / f64::from(SR) - skip;
    assert!(in_clip >= -TOLERANCE, "the marker is cut off");
    let heard = project.tempo_map.tick_to_seconds(clip.start) + in_clip;
    assert!(
        (heard - at).abs() < TOLERANCE,
        "the marker was heard at {at} s, the clip plays it at {heard:.4} s \
         (off by {:.1} ms; wait {:?} us, clip start {}, offset {})",
        (heard - at) * 1000.0,
        take.wait_micros,
        clip.start.0,
        clip.offset.0,
    );
    clip
}

#[test]
fn a_master_take_with_a_count_in_plays_what_was_heard_at_its_place() {
    let mut rig = Rig::new("countin", 2.0, 1.0);
    rig.record();
    rig.core.send(Command::Play);
    rig.run(4.0);
    let (take, data) = rig.stop();
    let clip = assert_plays(&take, &data, 1.0);
    assert_eq!(clip.start, Tick::ZERO);
    assert!(clip.offset.0 >= 2 * SEC, "offset {}", clip.offset.0);
}

#[test]
fn a_master_take_that_waits_for_loading_files_plays_what_was_heard_at_its_place() {
    let mut rig = Rig::new("loading", 0.0, 1.0);
    rig.record();
    rig.run(1.5);
    rig.core.send(Command::Play);
    rig.run(2.0);
    let (take, data) = rig.stop();
    assert_plays(&take, &data, 1.0);
}

#[test]
fn a_master_take_from_the_middle_of_the_song_starts_its_clip_there() {
    let mut rig = Rig::new("middle", 2.0, 9.0);
    rig.core.send(Command::Seek { tick: 8 * SEC });
    rig.run(0.05);
    rig.record();
    rig.core.send(Command::Play);
    rig.run(4.0);
    let (take, data) = rig.stop();
    let clip = assert_plays(&take, &data, 9.0);
    assert_eq!(clip.start, Tick(8 * SEC));
}

#[test]
fn a_master_take_of_a_running_playback_needs_no_correction() {
    let mut rig = Rig::new("running", 2.0, 4.0);
    rig.core.send(Command::Play);
    rig.run(3.0);
    rig.record();
    rig.run(4.0);
    let (take, data) = rig.stop();
    assert_eq!(take.wait_micros, Some(0));
    let clip = assert_plays(&take, &data, 4.0);
    assert_eq!(clip.offset, Tick::ZERO);
}

#[test]
fn stopping_a_master_take_during_the_count_in_makes_no_clip() {
    let mut rig = Rig::new("aborted", 2.0, 1.0);
    rig.record();
    rig.core.send(Command::Play);
    rig.run(1.0);
    let (take, data) = rig.stop();
    assert!(!data.is_empty(), "the file keeps the material");
    assert_eq!(take.wait_micros, None);
    assert_eq!(clip_of(&take, &data), None);
}

#[test]
fn a_late_error_of_an_older_take_leaves_the_running_one_alone() {
    let mut rig = Rig::new("stale-error", 2.0, 1.0);
    // Take A: als Ordner dient eine Datei, der Thread kann nichts anlegen.
    let blocked =
        std::env::temp_dir().join(format!("arpeo-recordwait-blocked-{}", std::process::id()));
    std::fs::write(&blocked, b"x").unwrap();
    rig.core.start_master_take_in(Some(blocked.join("takes")));
    rig.core.stop_master_take();
    // Take B beginnt, bevor der Fehler von A abgeholt ist.
    rig.record();
    let until = Instant::now() + Duration::from_secs(10);
    let failed = loop {
        let takes = rig.core.take_master_takes();
        if !takes.is_empty() || Instant::now() > until {
            break takes;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let _ = std::fs::remove_file(blocked);
    assert!(
        matches!(failed.as_slice(), [MasterTake { result: Err(_), .. }]),
        "{failed:?}"
    );
    assert!(rig.core.master_take_active, "B läuft noch");
    // B wird weiter beobachtet (Vorzähler) und lässt sich stoppen.
    rig.core.send(Command::Play);
    rig.run(4.0);
    let (take, data) = rig.stop();
    assert_plays(&take, &data, 1.0);
}

/// Die Wahl gilt je Play: die Aufnahme zählt und nennt die Schläge, das Abspielen danach nicht.
#[test]
fn only_the_plays_that_should_count_in_do() {
    let mut rig = Rig::new("choice", 1.0, 1.0);
    rig.core.set_count_in(false);
    rig.core.send(Command::Play);
    rig.run(0.02);
    assert!(!rig.core.position_held(), "läuft sofort");
    assert_eq!(rig.core.count_in_beat(), None);
    rig.core.send(Command::Stop);
    rig.core.set_count_in(true);
    rig.core.send(Command::Play);
    rig.run(0.5);
    assert!(rig.core.position_held(), "zählt");
    rig.core.send(Command::Stop);
    rig.core.set_count_in(false);
    rig.core.send(Command::Play);
    rig.run(0.02);
    assert!(!rig.core.position_held(), "danach wieder ohne");
}
