//! Eine zu tiefe Stimme durch Wiedergabe, Export und Einfrieren.

use std::path::Path;
use std::time::Instant;

use rustdaw_engine::{ClipAudio, Command, CommandSender, Engine, command_queue};
use rustdaw_io::{AudioBuffer, WavFormat, write_wav};
use rustdaw_model::{AutoLane, AutoPoint, LaneId, ParamId, PointCurve, Tick};

use super::*;
use crate::clip_loader::Source;
use crate::freeze::render_track;
use crate::insert_sync::TrackInserts;
use crate::offline::render_aligned;
use crate::plan_build::build_plan;
use crate::plan_build::tests::{add_clip, project};
use crate::plan_link::{PlanInbox, PlanOutbox, plan_channel};

const SR: u32 = 48_000;
const TUNE: InsertKind = InsertKind::Rack(RackKind::Tuner);
/// A Moll, je eine halbe Sekunde. Ohne Vorwissen landet die erste Note daneben.
const NOTES: [i32; 12] = [60, 57, 59, 60, 62, 64, 62, 60, 59, 57, 60, 57];
const HALF: usize = SR as usize / 2;
const TICKS: u64 = 960 * NOTES.len() as u64;

/// Singt [`NOTES`] um `off` Halbtoene daneben.
fn voice(off: f32) -> Vec<f32> {
    let mut phase = 0.0f32;
    (0..NOTES.len() * HALF)
        .map(|i| {
            let (note, at) = (NOTES[i / HALF], i % HALF);
            let hz = 440.0 * ((note as f32 + off - 69.0) / 12.0).exp2();
            phase = (phase + hz / SR as f32).fract();
            // Kurz Luft zwischen den Noten.
            let edge = at.min(HALF * 9 / 10 - at.min(HALF * 9 / 10));
            let part = |k: i32| (std::f32::consts::TAU * phase * k as f32).cos() * 0.1 / k as f32;
            (1..8).map(part).sum::<f32>() * (edge as f32 / 480.0).min(1.0)
        })
        .collect()
}

fn timing() -> Vec<AssetTiming> {
    vec![AssetTiming {
        id: AssetId(1),
        duration_seconds: NOTES.len() as f64 / 2.0,
        nominal_ticks: Tick(TICKS),
    }]
}

fn song() -> Project {
    let mut p = project(120.0);
    add_clip(&mut p, 0, 1, (0, TICKS, 0), 0.0);
    p
}

fn index(name: &str) -> usize {
    let params = RackKind::Tuner.params();
    params.iter().position(|p| p.name == name).expect(name)
}

/// Hart auf A Moll.
fn knobs() -> Vec<f32> {
    let mut values: Vec<f32> = (RackKind::Tuner.params().iter())
        .map(|p| p.default)
        .collect();
    values[index("Modus")] = 1.0;
    values[index("Grundton")] = 9.0;
    values[index("Tonleiter")] = 2.0;
    values
}

fn tune(slot: usize) -> InsertSetting {
    InsertSetting {
        slot,
        kind: TUNE,
        bypass: false,
        values: knobs(),
        plugin: None,
        miss: None,
    }
}

fn memory(x: Vec<f32>) -> impl Fn(AssetId) -> Option<Source> {
    let audio = Arc::new(ClipAudio::new(x.clone(), x));
    move |_| Some(Source::Memory(Arc::clone(&audio)))
}

fn learned(p: &Project, set: Vec<InsertSetting>, off: f32) -> Vec<Option<f32>> {
    let mut inserts = [(p.tracks[0].id, set)];
    let mut audio = memory(voice(off));
    learn_all(p, &timing(), SR, &mut inserts, &mut audio, &|| true);
    inserts[0].1.iter().map(|i| i.miss).collect()
}

fn export(p: &Project, off: f32) -> AudioBuffer {
    let mut inserts = [(p.tracks[0].id, vec![tune(0)])];
    let mut audio = memory(voice(off));
    learn_all(p, &timing(), SR, &mut inserts, &mut audio, &|| true);
    let job = ExportJob {
        project: p,
        assets: &timing(),
        sample_rate: SR,
        inserts: &inserts,
        master_inserts: &[],
        master_gain: 1.0,
        rack: None,
    };
    let range = span(&job, false).unwrap();
    let length = Length::Exact(range.1 as usize);
    render(&job, None, range, length, &mut audio, &|_| true).unwrap()
}

/// Bruecke und Engine wie in der app, die Stimme liegt als Datei vor.
struct Player {
    out: PlanOutbox,
    inbox: PlanInbox,
    tx: CommandSender,
    engine: Engine,
    path: PathBuf,
}

impl Player {
    fn new(dir: &Path, off: f32) -> Self {
        let (out, inbox) = plan_channel();
        let (tx, rx) = command_queue(SR as f32);
        let engine = Engine::new(SR as f32, rx, Vec::new());
        let path = dir.join("stimme.wav");
        let mut player = Self {
            out,
            inbox,
            tx,
            engine,
            path,
        };
        player.sing(off);
        player
    }

    fn sing(&mut self, off: f32) {
        let x = voice(off);
        let buffer = AudioBuffer {
            sample_rate: SR,
            left: x.clone(),
            right: x,
        };
        write_wav(&self.path, &buffer, WavFormat::Float32).unwrap();
    }

    /// Ein neuer Stand des Songs, wie vom Thread des Songs.
    fn load(&mut self, p: &Project, off: f32) {
        let track = p.tracks[0].id;
        let mut slots = [None; rustdaw_engine::INSERT_SLOTS];
        slots[0] = Some((TUNE, false));
        self.out.send_inserts(vec![TrackInserts { track, slots }]);
        self.out.send_material(Material {
            project: Arc::new(p.clone()),
            assets: Arc::new(timing()),
            paths: Arc::new(HashMap::from([(AssetId(1), self.path.clone())])),
            sample_rate: SR,
        });
        let plan = build_plan(1, SR, p, &timing(), memory(voice(off)));
        self.out.send_plan(Box::new(plan), vec![track]);
        self.inbox.deliver(&mut self.tx);
        for (param, value) in knobs().into_iter().enumerate() {
            let param = u8::try_from(param).unwrap();
            self.inbox
                .set_insert_param(&mut self.tx, track, 0, TUNE, param, value);
        }
    }

    /// Wartet, bis Tune gelernt hat, und liefert den Wert.
    fn wait(&mut self) -> Option<f32> {
        let begin = Instant::now();
        while !self.inbox.has_learned() {
            assert!(begin.elapsed() < Duration::from_secs(60), "keine Antwort");
            std::thread::sleep(Duration::from_millis(10));
            self.inbox.deliver(&mut self.tx);
        }
        self.inbox.miss(TrackId(1), 0)
    }

    fn play(&mut self) -> AudioBuffer {
        self.tx.send(Command::Seek { tick: 0 }).unwrap();
        self.tx.send(Command::Play).unwrap();
        let out = render_aligned(&mut self.engine, SR, NOTES.len() * HALF);
        self.tx.send(Command::Stop).unwrap();
        self.engine.render(&mut vec![0.0; SR as usize]);
        out
    }
}

/// Anteil des Unterschieds zwischen zwei Fassungen, je Note.
fn apart(a: &AudioBuffer, b: &AudioBuffer) -> Vec<f32> {
    (a.left.chunks(HALF).zip(b.left.chunks(HALF)))
        .map(|(a, b)| {
            let power = |x: &mut dyn Iterator<Item = f32>| x.map(|v| v * v).sum::<f32>();
            let diff = power(&mut a.iter().zip(b).map(|(a, b)| a - b));
            (diff / power(&mut a.iter().copied())).sqrt()
        })
        .collect()
}

/// Tonhoehe der Note `n` in Halbtoenen aus der Autokorrelation.
fn pitch(x: &AudioBuffer, n: usize) -> f32 {
    let from = n * HALF + HALF * 2 / 5;
    let at = |lag: usize| {
        let x = &x.left[from..from + HALF / 3 + 400];
        (0..HALF / 3).map(|i| x[i] * x[i + lag]).sum::<f32>()
    };
    let best = (110..400).max_by(|a, b| at(*a).total_cmp(&at(*b))).unwrap();
    let (a, b, c) = (at(best - 1), at(best), at(best + 1));
    let lag = best as f32 + 0.5 * (a - c) / (a - 2.0 * b + c);
    69.0 + 12.0 * (SR as f32 / lag / 440.0).log2()
}

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("arpeo-tune-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn export_and_every_playback_of_a_low_voice_are_the_same_from_the_first_note() {
    let dir = dir("gleich");
    let p = song();
    let file = export(&p, -0.8);
    for (n, want) in NOTES.iter().enumerate() {
        let got = pitch(&file, n);
        assert!((got - *want as f32).abs() < 0.2, "Note {n}: {got}");
    }
    let mut player = Player::new(&dir, -0.8);
    player.load(&p, -0.8);
    assert_eq!(player.wait(), Some(-0.8));
    for take in 0..2 {
        let apart = apart(&file, &player.play());
        println!("Wiedergabe {take}: {apart:?}");
        assert!(apart.iter().all(|d| *d < 1e-3), "{take}: {apart:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_frozen_low_voice_is_right_from_the_first_note() {
    let p = song();
    let mut inserts = [(p.tracks[0].id, vec![tune(0)])];
    let mut audio = memory(voice(-0.8));
    learn_all(&p, &timing(), SR, &mut inserts, &mut audio, &|| true);
    let (track, set) = &inserts[0];
    let file = render_track(&p, *track, SR, &timing(), (set, None), audio, &|_| {}).unwrap();
    for (n, want) in NOTES.iter().enumerate() {
        let got = pitch(&file, n);
        assert!((got - *want as f32).abs() < 0.2, "Note {n}: {got}");
    }
}

/// Play wartet nicht auf den Wert, und nach einer Aenderung kommt ein neuer.
#[test]
fn playback_starts_at_once_and_learns_again_after_an_edit() {
    let dir = dir("neu");
    let mut p = song();
    let mut player = Player::new(&dir, -0.8);
    player.load(&p, -0.8);
    assert!(!player.inbox.has_learned());
    let first = player.play();
    assert!(first.left.iter().any(|v| v.abs() > 0.05));
    assert_eq!(player.wait(), Some(-0.8));

    // Anderes Material, der alte Wert hilft bis zur Antwort.
    player.sing(0.4);
    p.tracks[0].clips[0].length = Tick(TICKS - 10);
    player.load(&p, 0.4);
    assert_eq!(player.inbox.miss(p.tracks[0].id, 0), Some(-0.8));
    assert_eq!(player.wait(), Some(0.4));

    // Eine andere Tonart: der alte Wert gilt sofort nicht mehr. Bei "Auto" kommt keiner.
    let key = u8::try_from(index("Tonart")).unwrap();
    let track = p.tracks[0].id;
    player
        .inbox
        .set_insert_param(&mut player.tx, track, 0, TUNE, key, 0.0);
    player.inbox.deliver(&mut player.tx);
    assert_eq!(player.inbox.miss(track, 0), None);
    assert!(player.inbox.has_learned(), "nichts zu fragen");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn what_cannot_be_known_stays_open() {
    let p = song();
    assert_eq!(learned(&p, vec![tune(0)], -0.8), [Some(-0.8)]);
    let mut auto = tune(0);
    auto.values[index("Tonart")] = 0.0;
    assert_eq!(learned(&p, vec![auto], -0.8), [None]);
    // Das zweite Tune hoert schon das Ergebnis des ersten.
    assert_eq!(
        learned(&p, vec![tune(0), tune(3)], -0.8),
        [Some(-0.8), Some(0.0)]
    );
    assert_eq!(learned(&project(120.0), vec![tune(0)], -0.8), [None]);

    let lane = |slot: u8, name: &str| {
        let mut p = song();
        let track = p.tracks[0].id;
        let param = ParamId(index(name) as u32);
        let target = AutoTarget::Insert { track, slot, param };
        let mut lane = AutoLane::new(LaneId(1), target);
        lane.insert_point(AutoPoint {
            tick: Tick::ZERO,
            value: 0.5,
            curve: PointCurve::Linear,
        });
        p.tracks[0].lanes.push(lane);
        learned(&p, vec![tune(0)], -0.8)
    };
    assert_eq!(lane(0, "Grundton"), [None]);
    assert_eq!(lane(0, "Mix"), [Some(-0.8)]);
}

/// Was hinter Tune liegt und was man nicht hoert, loest kein neues Lernen aus.
#[test]
fn only_what_matters_asks_again() {
    let p = song();
    let track = p.tracks[0].id;
    let ask = |p: &Project, set: &[InsertSetting]| Question::new(p, track, SR, set, 1).unwrap();
    let plain = [tune(1)];
    let base = ask(&p, &plain);
    let mut quiet = p.clone();
    quiet.tracks[0].volume_db = -9.0;
    quiet.tracks[0].mute = true;
    quiet.tracks[0].name = "Anders".into();
    assert!(ask(&quiet, &plain) == base);
    let mut other = tune(1);
    other.values[index("Tempo")] = 80.0;
    other.miss = Some(0.3);
    assert!(ask(&p, &[other, tune(2)]) == base);
    let mut moved = p.clone();
    moved.tracks[0].clips[0].start = Tick(10);
    assert!(ask(&moved, &plain) != base);
    assert!(ask(&p, &[tune(0), tune(1)]) != base);
    let mut key = tune(1);
    key.values[index("Grundton")] = 2.0;
    assert!(ask(&p, &[key]) != base);
}
