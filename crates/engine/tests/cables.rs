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
    use rustdaw_dsp::rack::RackKind;
    use rustdaw_engine::InsertKind;
    let run = |kind: InsertKind, keyed: bool| {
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
            kind: Some(kind),
        })
        .unwrap();
        level(&mut e)
    };
    let vintage = InsertKind::Rack(RackKind::VintageComp);
    for kind in [InsertKind::Compressor, vintage] {
        let (open, ducked) = (run(kind, false), run(kind, true));
        assert!(ducked < open * 0.7, "{kind:?}: {ducked} gegen {open}");
    }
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

/// Quelle neu, gewechselt und weg, waehrend beide Spuren klingen: der Kompressor gleitet hinueber.
#[test]
fn changing_the_source_does_not_click() {
    use rustdaw_dsp::rack::RackKind;
    use rustdaw_engine::InsertKind;
    let sine = |track: usize, hz: f32, level: f32| AudioRegion {
        audio: Arc::new(ClipAudio::mono(
            (0..LEN)
                .map(|i| level * (std::f32::consts::TAU * hz * i as f32 / SR as f32).sin())
                .collect(),
        )),
        ..region(track, 0.0)
    };
    let song = |source: Option<usize>| {
        let mut p = plan(vec![
            sine(0, 60.0, 0.9),
            sine(1, 220.0, 0.2),
            sine(2, 90.0, 0.4),
        ]);
        p.tracks[0].mute = true;
        p.tracks[2].mute = true;
        p.keys = source
            .map(|source| PlanKey {
                track: 1,
                slot: 0,
                source,
            })
            .into_iter()
            .collect();
        p
    };
    let kinds = [
        InsertKind::Compressor,
        InsertKind::Gate,
        InsertKind::Rack(RackKind::VintageComp),
    ];
    for kind in kinds {
        let (mut e, mut tx) = demo_engine(SR as f32);
        tx.send(Command::SetInsertKind {
            target: InsertTarget::Plan(1),
            slot: 0,
            kind: Some(kind),
        })
        .unwrap();
        tx.set_plan(Box::new(song(None)))
            .unwrap_or_else(|_| panic!("Ring voll"));
        tx.send(Command::Play).unwrap();
        e.prepare();
        let mut out = frames(&mut e, 12_000, 256);
        for source in [Some(0), Some(2), None, Some(2)] {
            tx.set_plan(Box::new(song(source)))
                .unwrap_or_else(|_| panic!("Ring voll"));
            out.extend(frames(&mut e, 9_600, 256));
        }
        // Ohne Absenkung ist der Sinus am steilsten, ein Knack waere steiler.
        let steps = |out: &[[f32; 2]]| {
            let steps = out
                .windows(2)
                .map(|w| (w[1][0] + w[1][1] - w[0][0] - w[0][1]).abs());
            steps.fold(0.0f32, f32::max)
        };
        let usual = steps(&out[6_000..12_000]).max(steps(&out[33_000..40_000]));
        let worst = steps(&out[12_000..]);
        println!("{kind:?}: {worst} statt {usual}");
        assert!(
            usual > 1e-3 && worst < 1.5 * usual,
            "{kind:?}: {worst} statt {usual}"
        );
    }
}

/// Links das eigene Signal, rechts der Schluessel, beide um `latency` spaeter.
struct Meet {
    line: Vec<[f32; 2]>,
    latency: usize,
    keyed: bool,
}

/// Verzoegert nur (`keyed` falsch) oder zeigt den Schluessel.
fn meet(latency: usize, keyed: bool) -> Box<Meet> {
    Box::new(Meet {
        line: vec![[0.0; 2]; latency],
        latency,
        keyed,
    })
}

impl ExternalFx for Meet {
    fn token(&self) -> u64 {
        1_000 + self.latency as u64
    }
    fn latency_samples(&self) -> usize {
        self.latency
    }
    fn takes_notes(&self) -> bool {
        false
    }
    fn note(&mut self, _: ExternalNote) {}
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.process_keyed(left, right, None);
    }
    fn process_keyed(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key: Option<(&[f32], &[f32])>,
    ) {
        for (i, (l, r)) in left.iter_mut().zip(right).enumerate() {
            if self.keyed {
                *r = key.map_or(0.0, |k| k.0[i]);
            }
            self.line.push([*l, *r]);
            [*l, *r] = self.line.remove(0);
        }
    }
    fn all_notes_off(&mut self) {}
    fn set_param(&mut self, _: u32, _: f32) -> bool {
        true
    }
    fn set_transport(&mut self, _: ExternalTransport) {}
}

/// Ein Impuls an derselben Stelle auf Spur 0 (stumm, Quelle) und Spur 1 mit dem Schluessel in
/// Platz 1. `places` sind Kette, Platz und Latenz weiterer Effekte.
fn impulses(places: &[(usize, usize, usize)], bus: bool) -> (Engine, CommandSender) {
    let mut p = plan(vec![]);
    let mut click = vec![0.0; LEN];
    click[10_000] = 0.5;
    p.regions = [0, 1]
        .map(|track| AudioRegion {
            audio: Arc::new(ClipAudio::mono(click.clone())),
            ..region(track, 0.0)
        })
        .to_vec();
    p.tracks[0].mute = true;
    p.tracks[1].pan = 0.0;
    p.tracks[2].pan = 0.0;
    p.tracks[1].output = bus.then_some(2);
    p.keys = vec![PlanKey {
        track: 1,
        slot: 1,
        source: 0,
    }];
    let (mut e, mut tx) = demo_engine(SR as f32);
    tx.set_plan(Box::new(p))
        .unwrap_or_else(|_| panic!("Ring voll"));
    tx.install_external(InsertTarget::Plan(1), 1, meet(0, true))
        .unwrap();
    for &(chain, slot, latency) in places {
        tx.install_external(InsertTarget::Plan(chain), slot, meet(latency, false))
            .unwrap();
    }
    tx.send(Command::Play).unwrap();
    e.prepare();
    (e, tx)
}

fn frames(e: &mut Engine, n: usize, block: usize) -> Vec<[f32; 2]> {
    let mut out = vec![0.0f32; 2 * n];
    for b in out.chunks_mut(2 * block) {
        e.render(b);
    }
    out.as_chunks::<2>().0.to_vec()
}

/// Wo die Latenz auch liegt: im Effekt trifft der Schluessel auf dieselbe Stelle des Songs.
#[test]
fn the_key_meets_its_track_on_the_sample() {
    for places in [
        &[][..],
        &[(0, 0, 300)],
        &[(1, 0, 300)],
        &[(0, 0, 700), (1, 0, 300)],
        &[(0, 0, 300), (1, 0, 700)],
        &[(0, 0, 300), (1, 2, 200), (2, 0, 100)],
    ] {
        for bus in [false, true] {
            for block in [64, 333] {
                let (mut e, _tx) = impulses(places, bus);
                let late = e.latency_samples();
                let out = frames(&mut e, 14_000, block);
                let peak = |side: usize| {
                    let loud = |f: &[f32; 2]| f[side].abs() > 0.1;
                    let hits: Vec<usize> = (0..out.len()).filter(|&i| loud(&out[i])).collect();
                    assert_eq!(hits.len(), 1, "{places:?} {bus} Seite {side}");
                    hits[0]
                };
                assert_eq!(peak(0), 10_000 + late, "{places:?} {bus}");
                assert_eq!(peak(1), 10_000 + late, "{places:?} {bus} Schluessel");
            }
        }
    }
}

/// Kommt vor der Quelle ein Effekt mit Latenz dazu, wandern beide Signale ohne Knack mit.
#[test]
fn a_new_latency_before_the_source_does_not_click() {
    let (mut e, mut tx) = impulses(&[], false);
    let mut p = plan(vec![]);
    let tone: Vec<f32> = (0..LEN)
        .map(|i| 0.4 * (std::f32::consts::TAU * 220.0 * i as f32 / SR as f32).sin())
        .collect();
    p.regions = [0, 1]
        .map(|track| AudioRegion {
            audio: Arc::new(ClipAudio::mono(tone.clone())),
            ..region(track, 0.0)
        })
        .to_vec();
    p.tracks[0].mute = true;
    p.tracks[1].pan = 0.0;
    p.keys = vec![PlanKey {
        track: 1,
        slot: 1,
        source: 0,
    }];
    tx.set_plan(Box::new(p))
        .unwrap_or_else(|_| panic!("Ring voll"));
    let mut out = frames(&mut e, 8_000, 256);
    tx.install_external(InsertTarget::Plan(0), 0, meet(480, false))
        .unwrap();
    out.extend(frames(&mut e, 8_000, 256));
    let steepest = |from: usize, to: usize, side: usize| {
        let steps = out[from..to].windows(2);
        steps.fold(0.0f32, |m, w| m.max((w[1][side] - w[0][side]).abs()))
    };
    for side in [0, 1] {
        let (before, after) = (steepest(5_000, 7_900, side), steepest(7_900, 16_000, side));
        assert!(after < 1.6 * before, "Seite {side}: {after} statt {before}");
    }
    let last = &out[14_000..];
    assert!(last.iter().all(|f| (f[0] - f[1]).abs() < 1e-3));
}
