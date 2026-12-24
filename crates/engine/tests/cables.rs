//! Sidechain und weitere Ausgaenge fremder Instanzen zwischen Plan Spuren (`Plan::keys`,
//! `Plan::taps`), mit einem nachgestellten Plugin ohne Prozess.

use std::sync::Arc;

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, ExternalFx, ExternalNote,
    ExternalTransport, InsertTarget, NoteEvent, Plan, PlanKey, PlanTap, PlanTrack, demo_engine,
};

const SR: u32 = 48_000;
const LEN: usize = 48_000;

/// Gibt den Sidechain aus, ohne Quelle Stille. Der weitere Ausgang `n` liefert den Eingang mal
/// `n + 2`. Eine gehaltene Note kommt zu beidem dazu, `drone` nur zum weiteren Ausgang.
#[derive(Default)]
struct Fake {
    token: u64,
    latency: usize,
    last: Vec<f32>,
    instrument: bool,
    held: f32,
    drone: f32,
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
        self.process_keyed(left, right, None);
    }
    fn process_keyed(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key: Option<(&[f32], &[f32])>,
    ) {
        self.last = left.to_vec();
        match key {
            Some((l, r)) => {
                left.copy_from_slice(l);
                right.copy_from_slice(r);
            }
            None => {
                left.fill(0.0);
                right.fill(0.0);
            }
        }
        for x in left.iter_mut().chain(right) {
            *x += self.held;
        }
    }
    fn tap(&mut self, output: usize, left: &mut [f32], right: &mut [f32]) {
        for ((l, r), x) in left.iter_mut().zip(right.iter_mut()).zip(&self.last) {
            *l = x * (output + 2) as f32 + self.held + self.drone;
            *r = *l;
        }
    }
    fn note(&mut self, note: ExternalNote) {
        self.held = if note.on { note.velocity } else { 0.0 };
    }
    fn all_notes_off(&mut self) {}
    fn set_param(&mut self, _: u32, _: f32) -> bool {
        true
    }
    fn set_transport(&mut self, _: ExternalTransport) {}
}

fn region(track: usize, level: f32) -> AudioRegion {
    AudioRegion {
        stream_slot: None,
        fade: Default::default(),
        start_sample: 0,
        len_samples: LEN as u64,
        source_offset_samples: 0,
        gain: 1.0,
        track,
        audio: Arc::new(ClipAudio::mono(vec![level; LEN])),
    }
}

/// Drei Spuren, ganz links, mit Kette nach ihrer Nummer.
fn plan(regions: Vec<AudioRegion>) -> Plan {
    let mut p = Plan::new(1, SR);
    p.tracks = (0..3)
        .map(|i| PlanTrack {
            pan: -1.0,
            inserts: Some(i),
            ..PlanTrack::default()
        })
        .collect();
    p.regions = regions;
    p
}

fn start(plan: Plan, slots: &[(usize, usize, usize)]) -> (Engine, CommandSender) {
    let (mut e, mut tx) = demo_engine(SR as f32);
    tx.set_plan(Box::new(plan))
        .unwrap_or_else(|_| panic!("Ring voll"));
    for (token, &(chain, slot, latency)) in slots.iter().enumerate() {
        let fx = Fake {
            token: token as u64 + 1,
            latency,
            ..Fake::default()
        };
        tx.install_external(InsertTarget::Plan(chain), slot, Box::new(fx))
            .unwrap();
    }
    tx.send(Command::Play).unwrap();
    (e.render(&mut []), (e, tx)).1
}

/// Pegel links am Ende von einer Viertelsekunde.
fn level(e: &mut Engine) -> f32 {
    let mut out = vec![0.0f32; 12_000 * 2];
    for block in out.chunks_mut(2 * 512) {
        e.render(block);
    }
    out[out.len() - 2]
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

/// Vergleich ueber eine Spur allein: der Weg zum Ausgang hat eigene Faktoren.
fn reference(level_in: f32) -> f32 {
    level(&mut start(plan(vec![region(0, level_in)]), &[]).0)
}

#[test]
fn a_plugin_hears_the_track_of_its_key() {
    for (source, target) in [(0, 1), (1, 0)] {
        let mut p = plan(vec![region(source, 0.2), region(target, 0.1)]);
        // Stumm: die Quelle schluesselt trotzdem.
        p.tracks[source].mute = true;
        p.keys = vec![PlanKey {
            track: target,
            slot: 2,
            source,
        }];
        let (mut e, _tx) = start(p, &[(target, 2, 0)]);
        assert!(near(level(&mut e), reference(0.2)), "{source} {target}");
    }
}

#[test]
fn without_a_key_the_plugin_gets_none() {
    let (mut e, _tx) = start(plan(vec![region(0, 0.2)]), &[(0, 0, 0)]);
    assert_eq!(level(&mut e), 0.0);
}

/// Der Schluessel liegt hinter den Effekten der Quelle: dort sitzt auch ein Instrument.
#[test]
fn the_key_is_taken_behind_the_inserts_of_its_source() {
    let mut p = plan(vec![region(0, 0.3), region(1, 0.1), region(2, 0.1)]);
    p.tracks[0].mute = true;
    p.tracks[1].mute = true;
    let key = |track, source| PlanKey {
        track,
        slot: 0,
        source,
    };
    p.keys = vec![key(2, 1), key(1, 0)];
    let (mut e, _tx) = start(p, &[(1, 0, 0), (2, 0, 0)]);
    assert!(near(level(&mut e), reference(0.3)));
}

#[test]
fn a_built_in_compressor_takes_the_key_of_a_plan_track() {
    use rustdaw_engine::InsertKind;
    let run = |keyed: bool| {
        let mut p = plan(vec![region(0, 0.9), region(1, 0.05)]);
        p.tracks[0].mute = true;
        if keyed {
            p.keys = vec![PlanKey {
                track: 1,
                slot: 0,
                source: 0,
            }];
        }
        let (mut e, mut tx) = start(p, &[]);
        tx.send(Command::SetInsertKind {
            target: InsertTarget::Plan(1),
            slot: 0,
            kind: Some(InsertKind::Compressor),
        })
        .unwrap();
        level(&mut e)
    };
    let (open, ducked) = (run(false), run(true));
    assert!(ducked < open * 0.7, "{ducked} gegen {open}");
}

#[test]
fn a_tap_plays_on_its_target_track() {
    for (source, target) in [(0, 1), (1, 0)] {
        let mut p = plan(vec![region(source, 0.1), region(target, 0.05)]);
        p.tracks[target].gain = 0.5;
        p.taps = vec![PlanTap {
            track: source,
            slot: 1,
            output: 1,
            target,
        }];
        let (mut e, mut tx) = start(p, &[(source, 1, 0)]);
        // Eingang 0.1 mal 3, dazu der eigene Inhalt, mit dem Fader des Ziels.
        let want = reference((0.3 + 0.05) * 0.5);
        assert!(near(level(&mut e), want), "{source} {target}");
        tx.send(Command::SetInsertBypass {
            target: InsertTarget::Plan(source),
            slot: 1,
            bypass: true,
        })
        .unwrap();
        level(&mut e);
        let dry = level(&mut e);
        assert!(near(dry, reference(0.1 + 0.05 * 0.5)), "Bypass: {dry}");
    }
}

#[test]
fn a_tap_counts_the_latency_of_its_plugin() {
    let mut p = plan(vec![region(0, 0.1)]);
    p.taps = vec![PlanTap {
        track: 0,
        slot: 0,
        output: 0,
        target: 1,
    }];
    // Dieselbe Latenz noch einmal auf dem Ziel: der Weg ueber beide ist der laengste.
    let (mut e, _tx) = start(p, &[(0, 0, 300), (1, 0, 300)]);
    let base = demo_engine(SR as f32).0.latency_samples();
    level(&mut e);
    assert_eq!(e.latency_samples() - base, 600);
}

/// Eine Spur mit einem Instrument als Plugin, das die ganze Zeit eine Note haelt.
fn with_note(mut plan: Plan, connect: impl FnOnce(&mut Plan)) -> (Engine, CommandSender) {
    let note = |sample, on| NoteEvent {
        sample,
        track: 0,
        on,
        pitch: 60,
        velocity: 0.2,
    };
    plan.notes = vec![note(0, true), note(LEN as u64, false)];
    connect(&mut plan);
    let (mut e, mut tx) = start(plan, &[(1, 0, 0)]);
    let fx = Fake {
        token: 99,
        instrument: true,
        ..Fake::default()
    };
    tx.install_external(InsertTarget::Plan(0), 0, Box::new(fx))
        .unwrap();
    e.render(&mut []);
    (e, tx)
}

#[test]
fn a_muted_instrument_still_plays_its_key() {
    for solo in [false, true] {
        let (mut e, _tx) = with_note(plan(vec![]), |p| {
            p.tracks[0].mute = !solo;
            p.tracks[1].solo = solo;
            p.keys = vec![PlanKey {
                track: 1,
                slot: 0,
                source: 0,
            }];
        });
        let got = level(&mut e);
        assert!(near(got, reference(0.2)), "Solo: {solo}, {got}");
    }
}

#[test]
fn a_tap_follows_the_solo_of_either_side() {
    // Solo auf dem Ziel: nur der Abgriff. Auf der Quelle: beides.
    for (solo, want) in [(2, 0.2), (0, 0.4)] {
        let (mut e, _tx) = with_note(plan(vec![region(1, 0.1)]), |p| {
            p.tracks[solo].solo = true;
            p.taps = vec![PlanTap {
                track: 0,
                slot: 0,
                output: 0,
                target: 2,
            }];
        });
        let got = level(&mut e);
        assert!(near(got, reference(want)), "Solo auf {solo}: {got}");
    }
}

/// Wann der Impuls bei `AT` am Ausgang ankommt, nach Abzug der gemeldeten Latenz.
fn arrival(p: Plan, slots: &[(usize, usize, usize)]) -> usize {
    let (mut e, _tx) = start(p, slots);
    let mut out = vec![0.0f32; 48_000 * 2];
    for block in out.chunks_mut(2 * 512) {
        e.render(block);
    }
    let left = out.iter().step_by(2).map(|x| x.abs());
    let (at, _) = left
        .enumerate()
        .fold((0, 0.0), |m, x| if x.1 > m.1 { x } else { m });
    at - e.latency_samples()
}

#[test]
fn a_tap_arrives_together_with_every_other_path() {
    const AT: usize = 24_000;
    let mut click = vec![0.0; LEN];
    click[AT] = 0.2;
    let mut impulse = region(0, 0.0);
    impulse.audio = Arc::new(ClipAudio::mono(click));
    let make = |output: Option<usize>| {
        let mut p = plan(vec![impulse.clone()]);
        p.tracks[2].output = output;
        p.taps = vec![PlanTap {
            track: 0,
            slot: 0,
            output: 0,
            target: 1,
        }];
        p
    };
    let plain = arrival(make(None), &[(0, 0, 0)]);
    // Ein anderer Weg ins Ziel ist spaeter.
    assert_eq!(arrival(make(Some(1)), &[(0, 0, 0), (2, 0, 1000)]), plain);
    // Hinter dem Plugin sitzt ein Effekt mit Latenz, den der Abgriff nicht sieht.
    assert_eq!(arrival(make(None), &[(0, 0, 0), (0, 1, 700)]), plain);
    // Das Plugin selbst ist latent: hier verzoegert die Attrappe nicht, der Abgriff ist zu frueh.
    assert_eq!(arrival(make(None), &[(0, 0, 300)]) + 300, plain);
}

/// Aendert sich der Ausgleich, waehrend die Quelle schlaeft, gilt er ab ihrem ersten Ton.
#[test]
fn a_sleeping_tap_wakes_up_with_the_new_delay() {
    const LATE: usize = 480_000;
    let make = |output: Option<usize>| {
        let mut click = region(0, 0.0);
        click.audio = Arc::new(ClipAudio::mono(vec![0.2]));
        (click.start_sample, click.len_samples) = (100, 1);
        let mut late = click.clone();
        late.start_sample = LATE as u64 + 6_000;
        let mut p = plan(vec![click, late]);
        p.tracks[2].output = output;
        p.taps = vec![PlanTap {
            track: 0,
            slot: 0,
            output: 0,
            target: 1,
        }];
        p
    };
    let hits = |from: Option<usize>, to: Option<usize>| -> Vec<usize> {
        let (mut e, mut tx) = start(make(from), &[(0, 0, 0), (2, 0, 1000)]);
        for _ in 0..LATE / 12_000 {
            level(&mut e);
        }
        tx.set_plan(Box::new(make(to)))
            .unwrap_or_else(|_| panic!("Ring voll"));
        let mut out = vec![0.0f32; 12_000 * 2];
        out.chunks_mut(2 * 512).for_each(|block| e.render(block));
        let frames = out.chunks(2).enumerate();
        frames
            .filter_map(|(i, f)| (f[0].abs() > 1e-4).then_some(i))
            .collect()
    };
    let expected = hits(None, None);
    assert_eq!(expected.len(), 1);
    assert_eq!(hits(Some(1), None), expected, "Ausgleich faellt weg");
    assert_eq!(hits(None, Some(1)), expected, "Ausgleich kommt dazu");
}

/// Bekommt das Ziel seinen ersten Effekt, klingt der weitere Ausgang ohne Loch weiter.
#[test]
fn a_tap_keeps_its_line_when_the_target_gets_a_chain() {
    let make = |chain: Option<usize>| {
        let mut p = plan(vec![region(0, 0.1)]);
        p.tracks[1].inserts = chain;
        p.tracks[2].output = Some(1);
        p.taps = vec![PlanTap {
            track: 0,
            slot: 0,
            output: 0,
            target: 1,
        }];
        p
    };
    let (mut e, mut tx) = start(make(None), &[(0, 0, 0), (2, 0, 1000)]);
    level(&mut e);
    let steady = level(&mut e);
    assert!(near(steady, reference(0.2)));
    tx.set_plan(Box::new(make(Some(5))))
        .unwrap_or_else(|_| panic!("Ring voll"));
    let mut out = vec![0.0f32; 4_096 * 2];
    out.chunks_mut(2 * 512).for_each(|block| e.render(block));
    let low = out.chunks(2).map(|f| f[0]).fold(f32::MAX, f32::min);
    assert!(near(low, steady), "{low} statt {steady}");
}

#[test]
fn a_chain_stays_awake_for_its_taps_and_its_key() {
    // Nach einer Sekunde kommt nichts mehr hinein, nur der weitere Ausgang klingt weiter.
    let mut p = plan(vec![region(0, 0.1)]);
    p.taps = vec![PlanTap {
        track: 0,
        slot: 0,
        output: 0,
        target: 1,
    }];
    let (mut e, mut tx) = start(p, &[]);
    let fx = Fake {
        token: 9,
        drone: 0.2,
        ..Fake::default()
    };
    tx.install_external(InsertTarget::Plan(0), 0, Box::new(fx))
        .unwrap();
    for _ in 0..40 {
        level(&mut e);
    }
    assert!(near(level(&mut e), reference(0.2)), "weiterer Ausgang");

    // Die Quelle beginnt erst, wenn die Kette am Ziel laengst schlaeft.
    let mut late = region(0, 0.2);
    late.start_sample = 480_000;
    let mut p = plan(vec![late]);
    p.tracks[0].mute = true;
    p.keys = vec![PlanKey {
        track: 1,
        slot: 0,
        source: 0,
    }];
    let (mut e, _tx) = start(p, &[(1, 0, 0)]);
    for _ in 0..40 {
        level(&mut e);
    }
    assert!(near(level(&mut e), reference(0.2)), "Schluessel");
}

#[test]
fn a_bypass_fades_the_taps() {
    for latency in [0, 200] {
        let mut p = plan(vec![region(0, 0.2)]);
        p.tracks[0].mute = true;
        p.taps = vec![PlanTap {
            track: 0,
            slot: 0,
            output: 0,
            target: 1,
        }];
        let (mut e, mut tx) = start(p, &[(0, 0, latency)]);
        level(&mut e);
        tx.send(Command::SetInsertBypass {
            target: InsertTarget::Plan(0),
            slot: 0,
            bypass: true,
        })
        .unwrap();
        let mut out = vec![0.0f32; 2 * 4096];
        e.render(&mut out);
        let left: Vec<f32> = out.iter().step_by(2).copied().collect();
        let jump = left.windows(2).map(|w| (w[1] - w[0]).abs());
        let jump = jump.fold(0.0, f32::max);
        assert!(left[0] > 0.1 && left[4095] == 0.0, "Latenz {latency}");
        assert!(jump < 0.02, "Latenz {latency}: Sprung {jump}");
    }
}

#[test]
fn a_dropped_second_key_leaves_no_trace() {
    let mut p = plan(vec![]);
    let key = |track, slot, source| PlanKey {
        track,
        slot,
        source,
    };
    // Bliebe die Kante 2 nach 0 stehen, fiele die letzte als Kreis weg.
    p.keys = vec![key(0, 3, 1), key(0, 3, 2), key(2, 0, 0)];
    p.normalize();
    assert_eq!(p.keys, vec![key(0, 3, 1), key(2, 0, 0)]);
}

#[test]
fn normalize_drops_cables_to_self_unknown_tracks_and_circles() {
    let mut p = plan(vec![]);
    p.tracks[0].output = Some(1);
    let key = |track, slot, source| PlanKey {
        track,
        slot,
        source,
    };
    let tap = |track, output, target| PlanTap {
        track,
        slot: 0,
        output,
        target,
    };
    p.keys = vec![
        key(0, 0, 0),
        key(0, 0, 7),
        key(7, 0, 0),
        key(0, 10, 2),
        key(0, 0, 1), // Kreis ueber den Ausgang
        key(1, 3, 2),
        key(1, 3, 0), // der Platz hat schon eine Quelle
    ];
    p.taps = vec![
        tap(0, 0, 0),
        tap(0, 0, 9),
        tap(2, 99, 1),
        tap(1, 0, 0), // Kreis
        tap(2, 1, 1),
    ];
    p.normalize();
    assert_eq!(p.keys, vec![key(1, 3, 2)]);
    assert_eq!(p.taps, vec![tap(2, 1, 1)]);
    let at = |i: usize| p.mix_order.iter().position(|&x| x == i).unwrap();
    assert!(at(2) < at(1) && at(0) < at(1));
}
