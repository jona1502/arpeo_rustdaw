//! Fremde Instanzen in den Insert Ketten (`rustdaw_engine::external`): Noten, Transport, Latenz und
//! Bypass, mit einem nachgestellten Plugin ohne Prozess.

use std::sync::{Arc, Mutex};

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, ExternalControl, ExternalFx,
    ExternalNote, ExternalTransport, InsertKind, InsertTarget, LiveKind, LiveNote, NoteEvent, Plan,
    PlanLane, PlanPoint, PlanTarget, PlanTrack, TempoTable, demo_engine,
};

use rustdaw_model::PointCurve;

const SR: u32 = 48_000;

/// Was das nachgestellte Plugin gesehen hat.
#[derive(Default)]
struct Log {
    notes: Vec<(u64, ExternalNote)>,
    controls: Vec<ExternalControl>,
    offs: usize,
    transport: ExternalTransport,
    /// Frame, Parameter und Wert.
    params: Vec<(u64, u32, f32)>,
    /// Nimmt keine Parameter an.
    deaf: bool,
    /// Frames bisher.
    frames: u64,
}

/// Instrument: Ausgang ist die Summe der Anschlaege. Effekt: Eingang mal `gain`.
struct Fake {
    token: u64,
    instrument: bool,
    gain: f32,
    latency: usize,
    line: Vec<f32>,
    held: [f32; 128],
    log: Arc<Mutex<Log>>,
}

fn fake(token: u64, instrument: bool) -> (Box<Fake>, Arc<Mutex<Log>>) {
    let log = Arc::new(Mutex::new(Log::default()));
    let fx = Box::new(Fake {
        token,
        instrument,
        gain: 0.5,
        latency: 0,
        line: Vec::new(),
        held: [0.0; 128],
        log: log.clone(),
    });
    (fx, log)
}

impl ExternalFx for Fake {
    fn token(&self) -> u64 {
        self.token
    }
    fn latency_samples(&self) -> usize {
        self.latency
    }
    fn takes_notes(&self) -> bool {
        self.instrument
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let sum: f32 = self.held.iter().sum();
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if self.instrument {
                (*l, *r) = (sum, sum);
            } else {
                self.line.push(*l);
                let at = self.line.len() - 1;
                let old = at.checked_sub(self.latency).map_or(0.0, |i| self.line[i]);
                (*l, *r) = (old * self.gain, old * self.gain);
            }
        }
        self.log.lock().unwrap().frames += left.len() as u64;
    }
    fn note(&mut self, note: ExternalNote) {
        self.held[usize::from(note.pitch)] = if note.on { note.velocity } else { 0.0 };
        let mut log = self.log.lock().unwrap();
        let at = log.frames + u64::from(note.offset);
        log.notes.push((at, note));
    }
    fn control(&mut self, control: ExternalControl) {
        self.log.lock().unwrap().controls.push(control);
    }
    fn all_notes_off(&mut self) {
        self.held = [0.0; 128];
        self.log.lock().unwrap().offs += 1;
    }
    fn set_param(&mut self, id: u32, value: f32) -> bool {
        let mut log = self.log.lock().unwrap();
        if log.deaf {
            return false;
        }
        let at = log.frames;
        log.params.push((at, id, value));
        true
    }
    fn set_transport(&mut self, transport: ExternalTransport) {
        self.log.lock().unwrap().transport = transport;
    }
}

fn plan(notes: Vec<NoteEvent>, regions: Vec<AudioRegion>) -> Box<Plan> {
    let mut p = Plan::new(1, SR);
    p.tempo = TempoTable::constant(25.0); // 120 BPM bei 960 Ticks je Viertel
    p.tracks = vec![PlanTrack {
        pan: -1.0,
        inserts: Some(3),
        ..PlanTrack::default()
    }];
    p.notes = notes;
    p.regions = regions;
    Box::new(p)
}

fn note(sample: u64, on: bool, pitch: u8) -> NoteEvent {
    NoteEvent {
        sample,
        on,
        pitch,
        velocity: 0.25,
        track: 0,
    }
}

fn start(plan: Box<Plan>, fx: Option<Box<Fake>>) -> (Engine, CommandSender) {
    let (mut e, mut tx) = demo_engine(SR as f32);
    tx.set_plan(plan).unwrap_or_else(|_| panic!("Ring voll"));
    if let Some(fx) = fx {
        tx.install_external(InsertTarget::Plan(3), 0, fx).unwrap();
    }
    e.render(&mut []);
    (e, tx)
}

fn render(e: &mut Engine, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; frames * 2];
    for block in out.chunks_mut(2 * 512) {
        e.render(block);
    }
    out.chunks(2).map(|f| f[0]).collect()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}

#[test]
fn notes_go_to_the_plugin_instead_of_the_built_in_synth() {
    let notes = vec![note(1000, true, 60), note(5000, false, 60)];
    let (fx, log) = fake(7, true);
    let (mut e, mut tx) = start(plan(notes, vec![]), Some(fx));
    assert_eq!(
        e.insert_kind(InsertTarget::Plan(3), 0),
        Some(InsertKind::External(7))
    );
    tx.send(Command::Play).unwrap();
    let out = render(&mut e, 12_000);
    let log = log.lock().unwrap();
    let seen: Vec<_> = log
        .notes
        .iter()
        .map(|(_, n)| (n.offset, n.pitch, n.on))
        .collect();
    // Stuecke zu 256 Frames.
    assert_eq!(seen, vec![(1000 % 256, 60, true), (5000 % 256, 60, false)]);
    // Der Synth klaenge noch nach, das nachgestellte Plugin ist nach dem Ende genau still.
    assert!(peak(&out[2000..5000]) > 0.1);
    assert_eq!(peak(&out[6000..]), 0.0);
}

#[test]
fn a_track_without_an_instrument_keeps_the_built_in_synth() {
    let notes = vec![note(0, true, 60), note(20_000, false, 60)];
    let (fx, log) = fake(7, false);
    let (mut e, mut tx) = start(plan(notes, vec![]), Some(fx));
    tx.send(Command::Play).unwrap();
    assert!(peak(&render(&mut e, 4000)) > 0.01);
    assert!(log.lock().unwrap().notes.is_empty());
}

#[test]
fn the_plugin_knows_position_and_tempo() {
    let (fx, log) = fake(7, true);
    let end = note(200_000, true, 60);
    let (mut e, mut tx) = start(plan(vec![end], vec![]), Some(fx));
    render(&mut e, 256);
    assert!(!log.lock().unwrap().transport.playing);
    tx.send(Command::Seek { tick: 1920 }).unwrap();
    tx.send(Command::Play).unwrap();
    render(&mut e, 64 + 256);
    let t = log.lock().unwrap().transport;
    assert!(t.playing);
    assert_eq!(t.samples_per_tick, 25.0);
    assert!((t.ticks - t.seconds * 1920.0).abs() < 1e-6, "{t:?}");
    assert!((1920.0..1920.0 + 320.0 / 25.0).contains(&t.ticks), "{t:?}");
}

#[test]
fn stop_and_seek_let_the_notes_go() {
    let (fx, log) = fake(7, true);
    let (mut e, mut tx) = start(
        plan(vec![note(0, true, 60), note(90_000, false, 60)], vec![]),
        Some(fx),
    );
    tx.send(Command::Play).unwrap();
    assert!(peak(&render(&mut e, 2000)) > 0.1);
    let before = log.lock().unwrap().offs;
    tx.send(Command::Stop).unwrap();
    let out = render(&mut e, 4000);
    assert!(log.lock().unwrap().offs > before);
    assert_eq!(peak(&out[2000..]), 0.0);
}

#[test]
fn live_notes_play_the_plugin_while_the_transport_stands() {
    let (fx, log) = fake(7, true);
    let (mut e, _tx) = start(plan(vec![], vec![]), Some(fx));
    let mut live = e.take_live_notes().unwrap();
    let mut key = |kind| {
        assert!(live.push(LiveNote {
            track: 0,
            pitch: 64,
            velocity: 127,
            kind,
        }));
    };
    key(LiveKind::On);
    assert!(peak(&render(&mut e, 2000)) > 0.5);
    key(LiveKind::Off);
    render(&mut e, 512);
    assert_eq!(log.lock().unwrap().notes.len(), 2);
}

#[test]
fn the_wheels_reach_the_plugin_of_their_track_even_while_it_sleeps() {
    let (fx, log) = fake(7, true);
    let (mut e, _tx) = start(plan(vec![], vec![]), Some(fx));
    let mut live = e.take_live_notes().unwrap();
    render(&mut e, SR as usize); // die Kette schlaeft
    for (track, number, value) in [(0, 129, 8192), (0, 1, 127), (1, 1, 3), (9, 64, 127)] {
        assert!(live.push(LiveNote::control(track, number, value)));
    }
    render(&mut e, 512);
    let want = [(129, 8192), (1, 127)].map(|(number, value)| ExternalControl { number, value });
    assert_eq!(log.lock().unwrap().controls, want);
}

#[test]
fn a_held_note_keeps_a_silent_plugin_running() {
    let (fx, log) = fake(7, true);
    let mut silent = note(0, true, 60);
    silent.velocity = 1e-6; // unter der Schwelle, ab der eine Fahne als still gilt
    let (mut e, mut tx) = start(
        plan(vec![silent, note(SR as u64 * 60, false, 60)], vec![]),
        Some(fx),
    );
    tx.send(Command::Play).unwrap();
    let frames = SR as usize * 6;
    render(&mut e, frames);
    assert!(e.insert_running(InsertTarget::Plan(3)));
    assert!(log.lock().unwrap().frames >= frames as u64);
    tx.send(Command::Stop).unwrap();
    render(&mut e, frames);
    assert!(!e.insert_running(InsertTarget::Plan(3)), "schlaeft danach");
}

#[test]
fn the_first_note_after_a_long_silence_sounds() {
    let at = u64::from(SR) * 6;
    let notes = vec![
        note(0, true, 60),
        note(1000, false, 60),
        note(at, true, 62),
        note(at + 48_000, false, 62),
    ];
    let (fx, _) = fake(7, true);
    let (mut e, mut tx) = start(plan(notes, vec![]), Some(fx));
    tx.send(Command::Play).unwrap();
    render(&mut e, at as usize - 1000);
    assert!(!e.insert_running(InsertTarget::Plan(3)), "schlaeft");
    assert!(peak(&render(&mut e, 4000)) > 0.1);
}

fn impulse() -> Vec<AudioRegion> {
    vec![AudioRegion {
        stream_slot: None,
        fade: Default::default(),
        start_sample: 1000,
        len_samples: 1,
        source_offset_samples: 0,
        gain: 1.0,
        track: 0,
        audio: Arc::new(ClipAudio::mono(vec![0.25])),
    }]
}

#[test]
fn latency_counts_and_the_bypass_keeps_the_delay() {
    let (mut fx, _) = fake(7, false);
    fx.latency = 300;
    let (mut e, mut tx) = start(plan(vec![], impulse()), Some(fx));
    let (fx0, _) = fake(8, false);
    let (mut plain, mut tx0) = start(plan(vec![], impulse()), Some(fx0));
    let extra = e.latency_samples() - plain.latency_samples();
    assert_eq!(extra, 300);
    for tx in [&mut tx, &mut tx0] {
        tx.send(Command::Play).unwrap();
    }
    let at = |out: &[f32]| out.iter().position(|v| v.abs() > 0.05).unwrap();
    let (late, early) = (render(&mut e, 4000), render(&mut plain, 4000));
    assert_eq!(at(&late), at(&early) + 300);

    tx.send(Command::SetInsertBypass {
        target: InsertTarget::Plan(3),
        slot: 0,
        bypass: true,
    })
    .unwrap();
    render(&mut e, 4000);
    tx.send(Command::Seek { tick: 0 }).unwrap();
    let dry = render(&mut e, 4000);
    assert_eq!(at(&dry), at(&late), "gleiche Lage im Bypass");
    assert!(
        (peak(&dry) / peak(&late) - 2.0).abs() < 0.01,
        "ohne Gain 0,5"
    );
}

#[test]
fn a_bypassed_instrument_is_silent_and_a_missing_one_plays_the_synth() {
    let notes = vec![note(3000, true, 60), note(20_000, false, 60)];
    let (fx, log) = fake(7, true);
    let (mut e, mut tx) = start(plan(notes.clone(), vec![]), Some(fx));
    tx.send(Command::SetInsertBypass {
        target: InsertTarget::Plan(3),
        slot: 0,
        bypass: true,
    })
    .unwrap();
    tx.send(Command::Play).unwrap();
    assert_eq!(peak(&render(&mut e, 8000)), 0.0);
    assert!(log.lock().unwrap().notes.is_empty());

    let (mut e, mut tx) = start(plan(notes, vec![]), None);
    tx.send(Command::SetInsertKind {
        target: InsertTarget::Plan(3),
        slot: 0,
        kind: Some(InsertKind::External(99)),
    })
    .unwrap();
    tx.send(Command::Play).unwrap();
    assert!(peak(&render(&mut e, 8000)) > 0.01, "Durchgang ohne Instanz");
}

/// Ein Plan mit einer Lane von 0 auf 1 ueber 1000 Samples am Parameter 70000 im Platz 0.
fn automated() -> Box<Plan> {
    let mut p = plan(vec![note(200_000, true, 60)], vec![]);
    let points = [(0, 0.0), (1000, 1.0)].map(|(sample, value)| PlanPoint {
        sample,
        value,
        curve: PointCurve::Linear,
    });
    p.lanes = vec![PlanLane {
        id: 1,
        target: PlanTarget::External {
            track: 0,
            slot: 0,
            param: 70_000,
        },
        points: points.into(),
        scale: None,
    }];
    p
}

#[test]
fn a_lane_moves_the_parameter_of_the_plugin_and_then_rests() {
    let (fx, log) = fake(7, false);
    let (mut e, mut tx) = start(automated(), Some(fx));
    tx.send(Command::Play).unwrap();
    render(&mut e, 4096);
    let params = log.lock().unwrap().params.clone();
    assert!(params.iter().all(|p| p.1 == 70_000));
    assert!(params.windows(2).all(|w| w[0].2 < w[1].2), "{params:?}");
    for &(at, _, value) in &params {
        // Der Wert am Ende des Stuecks geht vor dem Stueck an das Plugin.
        let line = (at as f32 / 1000.0).min(1.0);
        assert!(value >= line && value - line < 0.27, "{at}: {value}");
    }
    assert_eq!(params.last().unwrap().2, 1.0);
}

/// Regler im Fenster des Plugins gehen an der Engine vorbei. Die ruhende Lane holt sich ihren
/// Wert trotzdem zurueck, ohne jedes Stueck zu senden.
#[test]
fn a_resting_lane_takes_the_parameter_back() {
    let (fx, log) = fake(7, false);
    let (mut e, mut tx) = start(automated(), Some(fx));
    tx.send(Command::Play).unwrap();
    render(&mut e, 4096);
    log.lock().unwrap().params.clear();
    render(&mut e, 48_000);
    let params = log.lock().unwrap().params.clone();
    assert!(params.iter().all(|p| p.2 == 1.0));
    assert!((8..=11).contains(&params.len()), "{}", params.len());
}

#[test]
fn after_an_override_the_lane_sends_at_once() {
    let (fx, log) = fake(7, false);
    let (mut e, mut tx) = start(automated(), Some(fx));
    tx.send(Command::Play).unwrap();
    render(&mut e, 4096);
    tx.send(Command::SetLaneOverride { lane: 1, on: true })
        .unwrap();
    log.lock().unwrap().params.clear();
    render(&mut e, 24_000);
    assert!(log.lock().unwrap().params.is_empty(), "Override");
    tx.send(Command::SetLaneOverride { lane: 1, on: false })
        .unwrap();
    render(&mut e, 256);
    assert_eq!(log.lock().unwrap().params.len(), 1);
}

#[test]
fn a_new_instance_and_a_refused_value_get_the_lane_again() {
    let (fx, log) = fake(7, false);
    log.lock().unwrap().deaf = true;
    let (mut e, mut tx) = start(automated(), Some(fx));
    tx.send(Command::Play).unwrap();
    render(&mut e, 4096);
    assert!(log.lock().unwrap().params.is_empty());
    log.lock().unwrap().deaf = false;
    render(&mut e, 512);
    assert_eq!(log.lock().unwrap().params.len(), 1, "einmal genuegt");
    let (next, log) = fake(8, false);
    tx.install_external(InsertTarget::Plan(3), 0, next).unwrap();
    render(&mut e, 4096);
    assert_eq!(log.lock().unwrap().params.last().unwrap().2, 1.0);
}
