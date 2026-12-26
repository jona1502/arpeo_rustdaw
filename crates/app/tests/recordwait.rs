//! Aufnahme vom Eingang, während die Songposition noch steht: Vorzähler und Warten auf ladende
//! Dateien (ADR 0027, Nachtrag Vorzähler). Ohne Gerät: die echte Engine rendert, der "Eingang"
//! hört ihren Ausgang mit den Latenzen eines Treibers, der Callback und das Ende der Aufnahme
//! laufen durch dieselben Funktionen wie im Programm. Geprüft wird, dass der Clip an jeder
//! Stelle spielt, was dort zu hören war.

#![cfg(feature = "gui")]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustdaw_app::record::{self, Format, StartMark};
use rustdaw_app::record_port::{OutputClock, Take, collect_live, finish_take, mark_input};
use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, Plan, PlanTrack, PositionReader,
    TempoTable, command_queue,
};
use rustdaw_model::{Clip, Project, Rgb, Tick, Track, TrackKind};
use rustdaw_ui::link::LiveTake;
use rustdaw_ui::song::import::{AssetTable, AudioInfo, Probed, length_in_ticks, plan_recording};
use rustdaw_ui::song::record_place::{TakeTiming, place};
use rustdaw_ui::timeline::livetake::LiveRecording;
use rustdaw_ui::timeline::viewport::Viewport;

const SR: u32 = 48_000;
/// Ausgabe Block der Engine, nach jedem folgt ein Eingabe Callback.
const BLOCK: usize = 480;
/// Puffer des Ausgabestreams.
const BUFFER: u32 = 960;
/// Zeit zwischen Erfassen und Callback des Eingangs.
const INPUT_MICROS: u64 = 5_000;
const INPUT_FRAMES: usize = 240;
/// 120 bpm: eine Sekunde sind 1920 Ticks.
const SEC: u64 = 1920;
/// Erlaubter Fehler: die Ticks runden Beginn und Offset.
const TOLERANCE: f64 = 0.002;

/// Ein kurzer, lauter Stoß im Song, den die Aufnahme wiederfinden muss.
fn marker(at_seconds: f64) -> AudioRegion {
    AudioRegion {
        stream_slot: None,
        fade: Default::default(),
        start_sample: (at_seconds * f64::from(SR)).round() as u64,
        len_samples: 48,
        source_offset_samples: 0,
        gain: 1.0,
        track: 0,
        audio: Arc::new(ClipAudio::mono(vec![0.8; 48])),
    }
}

struct Rig {
    engine: Engine,
    tx: CommandSender,
    position: PositionReader,
    mark: StartMark,
    clock: OutputClock,
    /// Linker Kanal alles Gerenderten.
    out: Vec<f32>,
    /// Gerenderte Frames beim ersten Callback der Aufnahme.
    first_callback: Option<usize>,
    recording: bool,
    waiting: bool,
}

impl Rig {
    /// `count_in` Sekunden Vorzähler (stumm), ein Stoß im Song bei `marker_at` Sekunden.
    fn new(count_in: f64, marker_at: f64) -> Self {
        let (tx, rx) = command_queue(SR as f32);
        let engine = Engine::new(SR as f32, rx, Vec::new());
        let mut rig = Self {
            position: engine.position(),
            clock: OutputClock {
                health: None,
                engine_frames: engine.latency_samples() as u32,
                buffer_frames: BUFFER,
                rate: SR,
            },
            engine,
            tx,
            mark: StartMark::default(),
            out: Vec::new(),
            first_callback: None,
            recording: false,
            waiting: true,
        };
        let mut plan = Plan::new(1, SR);
        plan.tempo = TempoTable::from_bpm(SR, 960, &[(0, 120.0)]);
        plan.tracks = vec![PlanTrack::default()];
        plan.regions = vec![marker(marker_at)];
        plan.count_in_frames = (count_in * f64::from(SR)).round() as u64;
        rig.tx.set_plan(Box::new(plan)).unwrap();
        rig.run(0.05);
        rig
    }

    fn run(&mut self, seconds: f64) {
        let blocks = (seconds * f64::from(SR) / BLOCK as f64).round() as usize;
        let mut block = vec![0.0f32; 2 * BLOCK];
        for _ in 0..blocks {
            self.engine.render(&mut block);
            self.out.extend(block.chunks(2).map(|f| f[0]));
            if self.recording {
                self.first_callback.get_or_insert(self.out.len());
                if self.waiting {
                    self.waiting =
                        !mark_input(&self.mark, &self.position, INPUT_MICROS, &self.clock);
                }
            }
        }
    }

    /// Wie die Aufnahme Taste: ab dem nächsten Block läuft der Eingang.
    fn record(&mut self) {
        self.recording = true;
    }

    fn play(&mut self) {
        self.tx.send(Command::Play).unwrap();
    }

    fn seek(&mut self, tick: u64) {
        self.tx.send(Command::Seek { tick }).unwrap();
    }

    /// Was der Eingang erfasst hat: der Ausgang, um Treiber und Eingabe versetzt.
    fn captured(&self) -> Vec<f32> {
        let first = self.first_callback.expect("a callback ran") as isize;
        let from = first - BUFFER as isize - INPUT_FRAMES as isize;
        (from..self.out.len() as isize - BUFFER as isize)
            .map(|i| usize::try_from(i).map_or(0.0, |i| self.out[i]))
            .collect()
    }

    /// Die Datei der Aufnahme samt ihrem Schreiber, noch offen.
    fn write(&self, name: &str) -> (PathBuf, Vec<f32>, record::Recording) {
        let path =
            std::env::temp_dir().join(format!("arpeo-recordwait-{}-{name}", std::process::id()));
        let data = self.captured();
        let format = Format {
            channels: 1,
            sample_rate: SR,
        };
        let (mut sink, recording) = record::start(&path, format, data.len() + 1).unwrap();
        sink.push(&data);
        (path, data, recording)
    }

    /// Stoppt die Aufnahme: der Take wie nach der Aufnahme Taste und der Inhalt der Datei.
    fn stop(&self, name: &str) -> (Take, Vec<f32>) {
        let (path, data, recording) = self.write(name);
        let take = finish_take(recording.finish(), &self.mark, 0, &self.clock, false);
        let _ = std::fs::remove_file(path);
        (take, data)
    }
}

fn project() -> Project {
    let mut project = Project::new("t");
    let color = Rgb(200, 80, 80);
    let mut track = Track::new(project.next_track_id(), "Mic", color, TrackKind::Audio);
    track.rec_arm = true;
    project.tracks.push(track);
    project
}

/// Der Clip, den die Oberfläche nach dem Stopp anlegt, `None` ohne Clip.
fn clip_of(take: &Take, data: &[f32], punch: Option<(Tick, Tick)>) -> Option<Clip> {
    let mut project = project();
    let timing = TakeTiming {
        start: Tick(take.start_tick),
        lead_micros: take.lead_micros,
        wait_micros: take.wait_micros?,
    };
    let at = place(&project, timing);
    let probed = Probed {
        path: take.path.clone().expect("a file"),
        result: Ok(AudioInfo {
            duration_seconds: data.len() as f64 / f64::from(SR),
            peaks: Vec::new(),
            detail: None,
        }),
    };
    let plan = plan_recording(&mut project, &mut AssetTable::default(), probed, at, punch);
    plan.edit.map(|edit| edit.entries[0].clip.clone())
}

/// Das erste Frame der Datei mit dem Stoß.
fn found(data: &[f32]) -> usize {
    data.iter()
        .position(|s| s.abs() > 0.2)
        .expect("the marker is in the file")
}

/// Songsekunde, an der der Clip das Frame `frame` seiner Datei spielt, `None`, wenn er es nicht
/// spielt.
fn plays_at(clip: &Clip, data: &[f32], frame: usize) -> Option<f64> {
    let project = project();
    let map = &project.tempo_map;
    let duration = data.len() as f64 / f64::from(SR);
    let nominal = length_in_ticks(&project, Tick::ZERO, duration);
    let skip = clip.offset.0 as f64 / nominal.0 as f64 * duration;
    let start = map.tick_to_seconds(clip.start);
    let length = map.tick_to_seconds(Tick(clip.start.0 + clip.length.0)) - start;
    let in_clip = frame as f64 / f64::from(SR) - skip;
    (in_clip >= -TOLERANCE && in_clip < length).then_some(start + in_clip)
}

fn assert_plays(take: &Take, data: &[f32], punch: Option<(Tick, Tick)>, at: f64) -> Clip {
    let clip = clip_of(take, data, punch).expect("a clip");
    let heard = plays_at(&clip, data, found(data)).expect("the marker is inside the clip");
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
fn a_recording_with_a_count_in_plays_what_was_heard_at_its_place() {
    let mut rig = Rig::new(2.0, 1.0);
    rig.record();
    rig.play();
    rig.run(4.0);
    let (take, data) = rig.stop("countin.wav");
    let clip = assert_plays(&take, &data, None, 1.0);
    // Das Material des Vorzählers bleibt in der Datei, vor dem Clip.
    assert_eq!(clip.start, Tick::ZERO);
    assert!(clip.offset.0 >= 2 * SEC, "offset {}", clip.offset.0);
}

#[test]
fn a_recording_that_waits_for_loading_files_plays_what_was_heard_at_its_place() {
    let mut rig = Rig::new(0.0, 1.0);
    rig.record();
    // "Lädt…": Play geht erst nach 1,5 s an die Engine.
    rig.run(1.5);
    rig.play();
    rig.run(2.0);
    let (take, data) = rig.stop("loading.wav");
    assert_plays(&take, &data, None, 1.0);
}

#[test]
fn loading_and_count_in_add_up() {
    let mut rig = Rig::new(2.0, 1.0);
    rig.record();
    rig.run(0.7);
    rig.play();
    rig.run(4.0);
    let (take, data) = rig.stop("both.wav");
    assert_plays(&take, &data, None, 1.0);
}

#[test]
fn a_start_in_the_middle_of_the_song_keeps_the_count_in_before_the_clip() {
    let mut rig = Rig::new(2.0, 9.0);
    rig.seek(8 * SEC);
    rig.run(0.05);
    rig.record();
    rig.play();
    rig.run(4.0);
    let (take, data) = rig.stop("middle.wav");
    let clip = assert_plays(&take, &data, None, 9.0);
    // Der Clip beginnt am Start (um die Latenz davor), nicht um den Vorzähler früher.
    assert!(
        clip.start.0 > 8 * SEC - SEC / 10 && clip.start.0 < 8 * SEC,
        "start {}",
        clip.start.0
    );
}

#[test]
fn a_seek_while_waiting_moves_the_clip_with_it() {
    let mut rig = Rig::new(0.0, 9.0);
    rig.record();
    rig.run(0.5);
    rig.seek(8 * SEC);
    rig.run(0.5);
    rig.play();
    rig.run(2.0);
    let (take, data) = rig.stop("seek.wav");
    assert_plays(&take, &data, None, 9.0);
}

#[test]
fn a_running_playback_needs_no_correction() {
    let mut rig = Rig::new(2.0, 4.0);
    rig.play();
    rig.run(3.0);
    rig.record();
    rig.run(4.0);
    let (take, data) = rig.stop("running.wav");
    assert_eq!(take.wait_micros, Some(0));
    let clip = assert_plays(&take, &data, None, 4.0);
    assert_eq!(clip.offset, Tick::ZERO);
}

#[test]
fn punch_after_a_count_in_cuts_at_the_punch_points() {
    let mut rig = Rig::new(2.0, 1.0);
    rig.record();
    rig.play();
    rig.run(4.5);
    let (take, data) = rig.stop("punch.wav");
    let punch = (Tick(SEC / 2), Tick(3 * SEC / 2));
    let clip = assert_plays(&take, &data, Some(punch), 1.0);
    assert_eq!(clip.start, punch.0);
    assert_eq!(clip.start.0 + clip.length.0, punch.1.0);
}

#[test]
fn stopping_during_the_count_in_makes_no_clip() {
    let mut rig = Rig::new(2.0, 1.0);
    rig.record();
    rig.play();
    rig.run(1.0);
    let (take, data) = rig.stop("aborted.wav");
    assert!(!data.is_empty(), "the file keeps the material");
    assert_eq!(take.wait_micros, None);
    assert_eq!(clip_of(&take, &data, None), None);
}

/// Der wachsende Clip nach `seconds` Aufnahme: die Spalte mit dem Stoß und der Beginn.
fn live(rig: &Rig, name: &str) -> (Option<f64>, Tick, Tick) {
    let (path, data, mut recording) = rig.write(name);
    let project = project();
    let started = Instant::now();
    let mut shown: Option<LiveRecording> = None;
    let mut pairs = 0;
    while pairs < data.len() / 256 {
        assert!(started.elapsed() < Duration::from_secs(10), "no peaks");
        std::thread::sleep(Duration::from_millis(5));
        let Some(b) = collect_live(
            &mut recording,
            &rig.mark,
            0,
            rig.clock.lag_micros(),
            rig.clock.rate,
        ) else {
            continue;
        };
        pairs += b.peaks.len();
        let batch = LiveTake {
            track: None,
            start: Tick(b.start_tick),
            lead_micros: b.lead_micros,
            wait_micros: b.wait_micros,
            sample_rate: b.sample_rate,
            frames_per_peak: b.frames_per_peak,
            peaks: b.peaks,
            lost: b.lost,
        };
        match &mut shown {
            Some(live) => live.apply(&batch),
            None => shown = Some(LiveRecording::new(&batch, None)),
        }
    }
    recording.finish().unwrap();
    let _ = std::fs::remove_file(path);
    let shown = shown.expect("a live clip");
    let (start, end) = shown.span(&project);
    // 2000 Pixel je Sekunde: eine Spalte ist eine halbe Millisekunde.
    let viewport = Viewport::new(40_000.0, 2000.0 / SEC as f64);
    let loudest = shown
        .columns(&project, &viewport, (0.0, 40_000.0), 1.0)
        .into_iter()
        .find(|c| c.2 > 0.2)
        .map(|c| {
            project
                .tempo_map
                .tick_to_seconds(viewport.x_to_tick(f64::from(c.0)))
        });
    (loudest, start, end)
}

#[test]
fn the_live_clip_shows_the_marker_at_its_place_after_a_count_in() {
    let mut rig = Rig::new(2.0, 1.0);
    rig.record();
    rig.play();
    rig.run(4.0);
    let (at, start, end) = live(&rig, "live.wav");
    let at = at.expect("the marker is drawn");
    // Ein Spitzenpaar fasst 256 Frames (5,3 ms) zusammen.
    assert!((at - 1.0).abs() < 0.008, "drawn at {at:.4} s");
    assert_eq!(start, Tick::ZERO);
    // Zwei Sekunden Song, nicht vier Sekunden Datei.
    assert!(end.0 < 2 * SEC + SEC / 10, "end {}", end.0);
}

#[test]
fn the_live_clip_is_empty_during_the_count_in() {
    let mut rig = Rig::new(2.0, 1.0);
    rig.record();
    rig.play();
    rig.run(1.0);
    let (at, start, end) = live(&rig, "live-countin.wav");
    assert_eq!(at, None);
    assert_eq!(start, end);
}
