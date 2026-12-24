//! Latenzausgleich der Inserts (ADR 0055).
//!
//! Als latente Effekte dienen die Rauschunterdrueckung mit Staerke 0 (gibt den Eingang genau um
//! 128 Frames verzoegert aus) und der Limiter unter seiner Obergrenze (verzoegert um 0,5 ms). So
//! laesst sich die Lage jedes Signals sample genau vergleichen.

mod switched;

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, InsertKind, InsertTarget,
    MAX_COMPENSATION_FRAMES, Plan, PlanLane, PlanPoint, PlanSend, PlanTarget, PlanTrack,
    TempoTable, demo_engine,
};
use rustdaw_model::PointCurve;
use std::sync::Arc;

use switched::delay;

const SR: u32 = 48_000;
const TOL: f32 = 1e-4;
/// Latenz eines Effekts, der laenger wartet als die Blende dauert.
const WAIT: usize = 1024;
const DENOISE: usize = 128;
const LONG: usize = 200_000;
/// Position des Impulses im Song, hinter der Einblendung.
const AT: u64 = 1_000;
const BLOCKS: [usize; 4] = [1, 37, 256, 1000];

fn region(track: usize, start: u64, samples: Vec<f32>) -> AudioRegion {
    AudioRegion {
        stream_slot: None,
        fade: Default::default(),
        start_sample: start,
        len_samples: samples.len() as u64,
        source_offset_samples: 0,
        gain: 1.0,
        track,
        audio: Arc::new(ClipAudio::mono(samples)),
    }
}

fn impulse(track: usize) -> AudioRegion {
    region(track, AT, vec![0.25])
}

fn sine(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| 0.25 * (std::f32::consts::TAU * 220.0 * i as f32 / SR as f32).sin())
        .collect()
}

/// Spur hart links (`-1`) oder rechts (`1`), Insert Kette `chain`.
fn track(pan: f32, chain: usize) -> PlanTrack {
    PlanTrack {
        pan,
        inserts: Some(chain),
        ..PlanTrack::default()
    }
}

fn send(target: usize, pre_fader: bool) -> Option<PlanSend> {
    Some(PlanSend {
        target,
        level: 1.0,
        pre_fader,
        pan: 0.0,
    })
}

fn plan_of(id: u32, tracks: Vec<PlanTrack>, regions: Vec<AudioRegion>) -> Box<Plan> {
    let mut p = Plan::new(id, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = tracks;
    p.regions = regions;
    Box::new(p)
}

fn insert(tx: &mut CommandSender, target: InsertTarget, slot: usize, kind: InsertKind) {
    tx.send(Command::SetInsertKind {
        target,
        slot,
        kind: Some(kind),
    })
    .unwrap();
    if kind == InsertKind::Denoise {
        tx.send(Command::SetInsertParam {
            target,
            slot,
            param: 0,
            value: 0.0,
        })
        .unwrap();
    }
}

/// Engine mit Plan und Effekten `(Kette, Art)` auf Platz 0, spielt ab dem ersten Frame.
fn start(plan: Box<Plan>, fx: &[(usize, InsertKind)]) -> (Engine, CommandSender) {
    let (mut e, mut tx) = demo_engine(SR as f32);
    tx.send(Command::SetMaster(1.0)).unwrap();
    for &(chain, kind) in fx {
        insert(&mut tx, InsertTarget::Plan(chain), 0, kind);
    }
    tx.set_plan(plan).unwrap();
    tx.send(Command::Play).unwrap();
    e.prepare();
    (e, tx)
}

fn render(e: &mut Engine, frames: usize, block: usize) -> Vec<[f32; 2]> {
    let mut out = vec![0.0f32; 2 * frames];
    for b in out.chunks_mut(2 * block) {
        e.render(b);
    }
    out.as_chunks::<2>().0.to_vec()
}

/// Frames eines Kanals ueber der Schwelle.
fn hits(out: &[[f32; 2]], side: usize) -> Vec<usize> {
    (0..out.len())
        .filter(|&i| out[i][side].abs() > 0.01)
        .collect()
}

/// Laengste Verstaerkung des Begrenzers: die Latenz ohne latente Effekte.
fn base_latency() -> usize {
    demo_engine(SR as f32).0.latency_samples()
}

/// Beide Kanaele haben genau den Impuls, beide auf `AT + latency_samples()`.
fn assert_aligned(e: &mut Engine, extra: usize, block: usize, what: &str) {
    assert_eq!(
        e.latency_samples(),
        base_latency() + extra,
        "{what} {block}"
    );
    let want = AT as usize + e.latency_samples();
    let out = render(e, want + 3_000, block);
    assert_eq!(hits(&out, 0), [want], "{what} links, Block {block}");
    assert_eq!(hits(&out, 1), [want], "{what} rechts, Block {block}");
}

#[test]
fn a_latent_and_a_plain_track_arrive_on_the_same_sample() {
    for block in BLOCKS {
        for (kind, extra) in [(InsertKind::Denoise, DENOISE), (InsertKind::Limiter, 24)] {
            let p = plan_of(
                1,
                vec![track(-1.0, 0), track(1.0, 1)],
                vec![impulse(0), impulse(1)],
            );
            let (mut e, _tx) = start(p, &[(1, kind)]);
            assert_aligned(&mut e, extra, block, "Spur");
        }
    }
}

#[test]
fn paths_through_a_bus_line_up() {
    for block in BLOCKS {
        // A (latent) direkt, B ueber einen Bus.
        let mut b = track(1.0, 1);
        b.output = Some(2);
        let bus = track(0.0, 2);
        let mut bus_right = bus;
        bus_right.pan = 1.0;
        let p = plan_of(
            1,
            vec![track(-1.0, 0), b, bus_right],
            vec![impulse(0), impulse(1)],
        );
        let (mut e, _tx) = start(p, &[(0, InsertKind::Denoise)]);
        assert_aligned(&mut e, DENOISE, block, "Spur neben Bus");

        // Der Effekt liegt auf dem Bus: die direkte Spur wartet.
        let mut b = track(0.0, 1);
        b.output = Some(2);
        let p = plan_of(
            1,
            vec![track(-1.0, 0), b, bus_right],
            vec![impulse(0), impulse(1)],
        );
        let (mut e, _tx) = start(p, &[(2, InsertKind::Denoise)]);
        assert_aligned(&mut e, DENOISE, block, "Effekt auf dem Bus");

        // Zwei latente Stufen: Spur und Bus, dazu eigener Inhalt des Busses.
        let mut b = track(0.0, 1);
        b.output = Some(2);
        let p = plan_of(
            1,
            vec![track(-1.0, 0), b, bus_right],
            vec![impulse(0), impulse(1), impulse(2)],
        );
        let (mut e, _tx) = start(p, &[(1, InsertKind::Denoise), (2, InsertKind::Denoise)]);
        assert_aligned(&mut e, 2 * DENOISE, block, "Spur und Bus");
    }
}

#[test]
fn a_send_lines_up_with_the_direct_path_before_and_after_the_fader() {
    for block in BLOCKS {
        for pre in [false, true] {
            // Der Bus (Index 0, rechts) ist latent: der direkte Weg der Quelle wartet. Die Quelle
            // steht in der Mitte, rechts liegen so beide Wege uebereinander.
            let mut source = track(0.0, 1);
            source.sends[0] = send(0, pre);
            let p = plan_of(1, vec![track(1.0, 0), source], vec![impulse(1)]);
            let (mut e, _tx) = start(p, &[(0, InsertKind::Denoise)]);
            assert_aligned(&mut e, DENOISE, block, "latenter Send Bus");

            // Die Quelle ist latent, eine zweite, schlichte Spur sendet in denselben Bus.
            let mut a = track(0.0, 1);
            a.sends[0] = send(0, pre);
            let mut b = PlanTrack {
                gain: 0.0,
                inserts: Some(2),
                ..PlanTrack::default()
            };
            b.sends[0] = send(0, true);
            let p = plan_of(1, vec![track(1.0, 0), a, b], vec![impulse(1), impulse(2)]);
            let (mut e, _tx) = start(p, &[(1, InsertKind::Denoise)]);
            assert_aligned(&mut e, DENOISE, block, "latente Quelle");
        }
    }
}

#[test]
fn the_master_insert_and_the_clicks_count_into_the_latency() {
    let mut p = plan_of(1, vec![track(-1.0, 0)], vec![impulse(0)]);
    p.clicks = vec![region(0, AT, vec![0.5])];
    let (mut e, mut tx) = start(p, &[(0, InsertKind::Denoise)]);
    insert(&mut tx, InsertTarget::Master, 0, InsertKind::Denoise);
    e.prepare();
    assert_eq!(e.latency_samples(), base_latency() + 2 * DENOISE);
    assert_eq!(e.latency_reader().frames() as usize, e.latency_samples());
    let want = AT as usize + e.latency_samples();
    let out = render(&mut e, want + 2_000, 256);
    // Klick (beide Kanaele) und Bereich (links) auf demselben Frame, nirgends sonst.
    assert_eq!(hits(&out, 0), [want]);
    assert_eq!(hits(&out, 1), [want]);
}

/// Groesster Sprung zwischen zwei Frames eines Kanals.
fn steepest(out: &[[f32; 2]], side: usize) -> f32 {
    out.windows(2)
        .map(|w| (w[1][side] - w[0][side]).abs())
        .fold(0.0, f32::max)
}

/// Zwei Spuren mit demselben Sinus, links und rechts, eingeschwungen.
fn sines(fx: &[(usize, InsertKind)]) -> (Engine, CommandSender, f32) {
    let p = plan_of(
        1,
        vec![track(-1.0, 0), track(1.0, 1)],
        vec![region(0, 0, sine(LONG)), region(1, 0, sine(LONG))],
    );
    let (mut e, tx) = start(p, fx);
    let settled = render(&mut e, 12_000, 256);
    let normal = steepest(&settled[6_000..], 0);
    (e, tx, normal)
}

fn assert_together(out: &[[f32; 2]], what: &str) {
    let tail = &out[out.len() - 2_000..];
    let worst = tail.iter().map(|f| (f[0] - f[1]).abs()).fold(0.0, f32::max);
    assert!(worst <= TOL, "{what}: {worst}");
    assert!(tail.iter().any(|f| f[0].abs() > 0.1), "{what}: Stille");
}

#[test]
fn bypass_keeps_the_delay_and_neither_moves_nor_clicks() {
    let (mut e, mut tx, _) = sines(&[(1, InsertKind::Denoise)]);
    let latency = e.latency_samples();
    let reference = {
        let (mut r, _tx, _) = sines(&[(1, InsertKind::Denoise)]);
        render(&mut r, 24_000, 256)
    };
    let mut out = Vec::new();
    for (bypass, frames) in [
        (true, 4_000),
        (false, 100),
        (true, 300),
        (false, 8_000),
        (true, 11_600),
    ] {
        tx.send(Command::SetInsertBypass {
            target: InsertTarget::Plan(1),
            slot: 0,
            bypass,
        })
        .unwrap();
        out.extend(render(&mut e, frames, 100));
        assert_eq!(e.latency_samples(), latency, "Bypass {bypass}");
    }
    // Staerke 0 ist genau die Verzoegerung: mit und ohne Bypass dasselbe Signal.
    for (i, (a, b)) in out.iter().zip(&reference).enumerate() {
        assert!(
            (a[0] - b[0]).abs() <= TOL && (a[1] - b[1]).abs() <= TOL,
            "Frame {i}: {a:?} {b:?}"
        );
    }
}

#[test]
fn a_bypass_from_the_start_keeps_the_delay_too() {
    let p = plan_of(
        1,
        vec![track(-1.0, 0), track(1.0, 1)],
        vec![impulse(0), impulse(1)],
    );
    let (mut e, mut tx) = demo_engine(SR as f32);
    tx.send(Command::SetMaster(1.0)).unwrap();
    insert(&mut tx, InsertTarget::Plan(1), 0, InsertKind::Denoise);
    tx.send(Command::SetInsertBypass {
        target: InsertTarget::Plan(1),
        slot: 0,
        bypass: true,
    })
    .unwrap();
    tx.set_plan(p).unwrap();
    tx.send(Command::Play).unwrap();
    e.prepare();
    assert_aligned(&mut e, DENOISE, 256, "Bypass");
}

#[test]
fn adding_and_removing_a_latent_insert_while_playing_does_not_click() {
    for block in BLOCKS {
        let (mut e, mut tx, normal) = sines(&[]);
        insert(&mut tx, InsertTarget::Plan(1), 0, InsertKind::Denoise);
        let added = render(&mut e, 12_000, block);
        assert_eq!(e.latency_samples(), base_latency() + DENOISE);
        for side in 0..2 {
            let s = steepest(&added, side);
            assert!(
                s < 2.0 * normal,
                "dazu, Seite {side}, Block {block}: {s} {normal}"
            );
        }
        assert_together(&added, "dazu");
        tx.send(Command::SetInsertKind {
            target: InsertTarget::Plan(1),
            slot: 0,
            kind: None,
        })
        .unwrap();
        let removed = render(&mut e, 12_000, block);
        assert_eq!(e.latency_samples(), base_latency());
        for side in 0..2 {
            let s = steepest(&removed, side);
            assert!(
                s < 2.0 * normal,
                "weg, Seite {side}, Block {block}: {s} {normal}"
            );
        }
        assert_together(&removed, "weg");
    }
}

#[test]
fn a_plan_that_reorders_the_tracks_keeps_the_delayed_signals() {
    let (mut e, mut tx, normal) = sines(&[(1, InsertKind::Denoise)]);
    // Gleiche Spuren, andere Reihenfolge: die Leitungen folgen der Insert Kette.
    let p = plan_of(
        2,
        vec![track(1.0, 1), track(-1.0, 0)],
        vec![region(0, 0, sine(LONG)), region(1, 0, sine(LONG))],
    );
    tx.set_plan(p).unwrap();
    let out = render(&mut e, 8_000, 256);
    for side in 0..2 {
        assert!(steepest(&out, side) < 2.0 * normal, "Seite {side}");
    }
    assert_together(&out, "umsortiert");
}

#[test]
fn a_longer_path_than_the_lines_saturates_and_is_reported() {
    let p = plan_of(
        1,
        vec![track(-1.0, 0), track(1.0, 1)],
        vec![impulse(0), impulse(1)],
    );
    let (mut e, mut tx) = demo_engine(SR as f32);
    tx.send(Command::SetMaster(1.0)).unwrap();
    for slot in 0..9 {
        tx.install(InsertTarget::Plan(1), slot, delay(WAIT))
            .unwrap();
    }
    tx.set_plan(p).unwrap();
    tx.send(Command::Play).unwrap();
    let reader = e.latency_reader();
    assert!(!reader.saturated());
    e.prepare();
    assert!(reader.saturated());
    let total = 9 * WAIT;
    assert_eq!(e.latency_samples(), base_latency() + total);
    let out = render(&mut e, AT as usize + total + 3_000, 256);
    // Die schlichte Spur wartet so lange wie moeglich, die latente kommt spaeter.
    let early = AT as usize + base_latency() + MAX_COMPENSATION_FRAMES;
    let late = AT as usize + base_latency() + total;
    assert_eq!(hits(&out, 0), [early]);
    assert_eq!(hits(&out, 1), [late]);
}

#[test]
fn the_position_anchor_counts_the_latency_of_the_inserts() {
    // Die Master Aufnahme beginnt am Frame des Ankers: es muss die Inserts mitzaehlen.
    let p = plan_of(
        1,
        vec![track(-1.0, 0), track(1.0, 1)],
        vec![impulse(0), impulse(1)],
    );
    let (mut e, _tx) = start(p, &[(1, InsertKind::Denoise)]);
    let position = e.position();
    let latency = (base_latency() + DENOISE) as u64;
    assert_eq!(position.anchor().frame, latency);
    render(&mut e, 3_000, 256);
    assert_eq!(position.anchor().frame, 3_000 + latency);
}

// Uebergaenge waehrend der Wiedergabe mit laufendem Ausgleich.

/// Rauschunterdrueckungen in Reihe auf den Plaetzen `0..count` der Kette `chain`.
fn delays(tx: &mut CommandSender, chain: usize, count: usize) {
    for slot in 0..count {
        insert(tx, InsertTarget::Plan(chain), slot, InsertKind::Denoise);
    }
}

/// Zwei Engines mit demselben Plan, eingeschwungen. Die zweite bleibt als Vergleich unberuehrt.
fn twins(
    plan: impl Fn() -> Box<Plan>,
    effects: impl Fn(&mut CommandSender),
) -> ((Engine, CommandSender), (Engine, CommandSender), f32) {
    let make = || {
        let (mut e, mut tx) = demo_engine(SR as f32);
        tx.send(Command::SetMaster(1.0)).unwrap();
        effects(&mut tx);
        tx.set_plan(plan()).unwrap();
        tx.send(Command::Play).unwrap();
        e.prepare();
        let settled = render(&mut e, 16_000, 256);
        (e, tx, steepest(&settled[12_000..], 0))
    };
    let (e, tx, normal) = make();
    let (reference, keep, _) = make();
    ((e, tx), (reference, keep), normal)
}

/// Erster Frame ab `from`, in dem sich die Seiten `side` um mehr als `TOL` unterscheiden.
fn differs(a: &[[f32; 2]], b: &[[f32; 2]], side: usize, from: usize, to: usize) -> Option<usize> {
    (from..to.min(a.len())).find(|&i| (a[i][side] - b[i][side]).abs() > TOL)
}

/// Spur mit Pegel Wurzel 2 in der Mitte: vor und hinter dem Fader klingt sie gleich.
fn unity(chain: usize) -> PlanTrack {
    PlanTrack {
        gain: std::f32::consts::SQRT_2,
        ..track(0.0, chain)
    }
}

#[test]
fn a_deleted_track_plays_out_what_it_still_holds() {
    // Spur 0 (links) wartet auf die latente Spur 1 und wird geloescht.
    let plan = || {
        plan_of(
            1,
            vec![track(-1.0, 0), track(1.0, 1)],
            vec![region(0, 0, sine(LONG)), region(1, 0, sine(LONG))],
        )
    };
    let ((mut e, mut tx), (mut r, _keep), normal) = twins(plan, |tx| delays(tx, 1, 1));
    let left = plan_of(2, vec![track(1.0, 1)], vec![region(0, 0, sine(LONG))]);
    tx.set_plan(left).unwrap();
    let out = render(&mut e, 8_000, 256);
    let want = render(&mut r, 8_000, 256);
    assert_eq!(differs(&out, &want, 0, 0, DENOISE), None, "Rest der Spur");
    let s = steepest(&out, 0);
    assert!(s < 2.0 * normal, "Knack: {s} {normal}");
    assert!(
        out[DENOISE + 256..].iter().all(|f| f[0].abs() < TOL),
        "danach Stille"
    );
}

#[test]
fn a_deleted_group_member_plays_out_through_its_group_and_send() {
    for pre in [false, true] {
        // Spur 1 laeuft in die leise Gruppe 2 (links) und sendet in den Bus 3 (rechts).
        let tracks = |deleted: bool| {
            let mut member = unity(0);
            member.output = Some(if deleted { 1 } else { 2 });
            member.sends[0] = send(if deleted { 2 } else { 3 }, pre);
            let group = PlanTrack {
                gain: 0.5,
                ..track(-1.0, 2)
            };
            let bus = track(1.0, 3);
            // Die stumme latente Spur fuehrt in beide Busse: dorthin wartet die geloeschte.
            let mut latent = PlanTrack {
                gain: 0.0,
                ..track(0.0, 1)
            };
            latent.output = Some(if deleted { 1 } else { 2 });
            latent.sends[0] = send(if deleted { 2 } else { 3 }, false);
            if deleted {
                vec![latent, group, bus]
            } else {
                vec![member, latent, group, bus]
            }
        };
        let plan = || plan_of(1, tracks(false), vec![region(0, 0, sine(LONG))]);
        let ((mut e, mut tx), (mut r, _keep), normal) = twins(plan, |tx| delays(tx, 1, 1));
        // Ohne jeden Bereich spielte wieder das Testmuster: die stumme Spur behaelt einen.
        let silent = vec![region(0, 0, sine(LONG))];
        tx.set_plan(plan_of(2, tracks(true), silent)).unwrap();
        let out = render(&mut e, 8_000, 256);
        let want = render(&mut r, 8_000, 256);
        for side in 0..2 {
            assert_eq!(
                differs(&out, &want, side, 0, DENOISE),
                None,
                "Seite {side}, pre {pre}"
            );
            let s = steepest(&out, side);
            assert!(s < 2.0 * normal.max(0.004), "Seite {side}, pre {pre}: {s}");
        }
    }
}

#[test]
fn toggling_a_send_between_pre_and_post_fader_leaves_no_gap() {
    for (from, to) in [(false, true), (true, false)] {
        // Die dritte Spur ist latent und stumm und fuehrt in den Bus: der Send wartet auf sie.
        let tracks = |pre: bool| {
            let mut source = unity(1);
            source.sends[0] = send(0, pre);
            let mut latent = PlanTrack {
                gain: 0.0,
                ..track(0.0, 2)
            };
            latent.output = Some(0);
            vec![track(1.0, 0), source, latent]
        };
        let plan = |pre| plan_of(1, tracks(pre), vec![region(1, 0, sine(LONG))]);
        let ((mut e, mut tx), (mut r, _keep), _) = twins(|| plan(from), |tx| delays(tx, 2, 1));
        tx.set_plan(plan(to)).unwrap();
        let out = render(&mut e, 8_000, 256);
        let want = render(&mut r, 8_000, 256);
        for side in 0..2 {
            assert_eq!(
                differs(&out, &want, side, 0, 8_000),
                None,
                "Seite {side}, von pre {from}"
            );
        }
    }
}

#[test]
fn a_latent_insert_on_a_shorter_path_does_not_move_its_track() {
    // Spur 1 haelt den laengsten Weg (zwei Stufen), Spur 0 bekommt eine dazu: sie bleibt, wo
    // sie ist.
    let plan = || {
        plan_of(
            1,
            vec![track(-1.0, 0), track(1.0, 1)],
            vec![region(0, 0, sine(LONG)), region(1, 0, sine(LONG))],
        )
    };
    // Mit einem Effekt, dessen Latenz laenger ist als die Blende: sonst ueberlappen sich die Blenden
    // im Effekt und im Ausgleich, und 10 ms lang klingen zwei Zeitpunkte zugleich.
    let long = |tx: &mut CommandSender, chain: usize, count: usize| {
        for slot in 0..count {
            tx.install(InsertTarget::Plan(chain), slot, delay(WAIT))
                .unwrap();
        }
    };
    for block in BLOCKS {
        let ((mut e, mut tx), (mut r, _keep), _) = twins(plan, |tx| long(tx, 1, 2));
        long(&mut tx, 0, 1);
        let out = render(&mut e, 12_000, block);
        let want = render(&mut r, 12_000, block);
        assert_eq!(differs(&out, &want, 0, 0, 12_000), None, "Block {block}");
    }
}

#[test]
fn removing_a_latent_insert_from_a_shorter_path_switches_when_the_change_arrives() {
    let plan = || {
        plan_of(
            1,
            vec![track(-1.0, 0), track(1.0, 1)],
            vec![region(0, 0, sine(LONG)), region(1, 0, sine(LONG))],
        )
    };
    // Spur 0: eine Stufe, ihr Abgriff wartet 2 * DENOISE. Spur 1 haelt drei Stufen.
    let ((mut e, mut tx), (mut r, _keep), normal) = twins(plan, |tx| {
        delays(tx, 1, 3);
        delays(tx, 0, 1);
    });
    tx.send(Command::SetInsertKind {
        target: InsertTarget::Plan(0),
        slot: 0,
        kind: None,
    })
    .unwrap();
    let out = render(&mut e, 12_000, 256);
    let want = render(&mut r, 12_000, 256);
    // Was noch in der Leitung steckt, ist unveraendert, danach fehlt hoechstens die entfernte
    // Stufe lang etwas: der Inhalt des Effekts ist weg.
    assert_eq!(differs(&out, &want, 0, 0, 2 * DENOISE), None, "davor");
    let settled = 3 * DENOISE + 1_000;
    assert_eq!(differs(&out, &want, 0, settled, 12_000), None, "danach");
    let s = steepest(&out, 0);
    assert!(s < 2.0 * normal, "Knack: {s} {normal}");
}

#[test]
fn a_track_added_while_playing_starts_at_its_delay() {
    // Erst nur die latente Spur, dann kommt eine Spur dazu.
    let both = |id| {
        plan_of(
            id,
            vec![track(-1.0, 0), track(1.0, 1)],
            vec![region(0, 0, sine(LONG)), region(1, 0, sine(LONG))],
        )
    };
    let one = || plan_of(1, vec![track(1.0, 1)], vec![region(0, 0, sine(LONG))]);
    let ((mut e, mut tx), _, _) = twins(one, |tx| delays(tx, 1, 1));
    let (_, (mut r, _keep), _) = twins(|| both(1), |tx| delays(tx, 1, 1));
    tx.set_plan(both(2)).unwrap();
    let out = render(&mut e, 8_000, 256);
    let want = render(&mut r, 8_000, 256);
    assert!(
        out[..DENOISE].iter().all(|f| f[0].abs() < TOL),
        "vorher nichts"
    );
    assert_eq!(differs(&out, &want, 0, DENOISE + 600, 8_000), None);
}

#[test]
fn a_send_added_while_playing_starts_at_its_delay() {
    let tracks = |with_send: bool| {
        let mut source = unity(1);
        if with_send {
            source.sends[0] = send(0, false);
        }
        let mut latent = PlanTrack {
            gain: 0.0,
            ..track(0.0, 2)
        };
        latent.output = Some(0);
        vec![track(1.0, 0), source, latent]
    };
    let plan = |with_send| plan_of(1, tracks(with_send), vec![region(1, 0, sine(LONG))]);
    let ((mut e, mut tx), _, _) = twins(|| plan(false), |tx| delays(tx, 2, 1));
    let (_, (mut r, _keep), _) = twins(|| plan(true), |tx| delays(tx, 2, 1));
    tx.set_plan(plan(true)).unwrap();
    let out = render(&mut e, 8_000, 256);
    let want = render(&mut r, 8_000, 256);
    for side in 0..2 {
        // Der Pegel des neuen Sends blendet ein, danach liegt er genau auf seinem Platz.
        assert_eq!(differs(&out, &want, side, 600, 8_000), None, "Seite {side}");
    }
}

/// Groesster Betrag beider Kanaele.
fn peak(out: &[[f32; 2]]) -> f32 {
    out.iter()
        .flat_map(|f| f.iter())
        .fold(0.0, |m, v| m.max(v.abs()))
}

#[test]
fn deleting_a_group_with_its_member_never_gets_louder() {
    // Spur 0 laeuft in die leise oder stumme Gruppe und wartet darin auf die latente, stumme
    // Spur 1. Mit `deep` liegt zwischen Spur 0 und der Gruppe noch eine zweite Gruppe. Mit
    // `waits` wartet die Gruppe selbst auf eine latente Spur neben ihr.
    for (level, mute) in [(0.0, true), (0.1, false), (0.5, false)] {
        for (deep, waits) in [(false, false), (false, true), (true, false), (true, true)] {
            for block in BLOCKS {
                let what = format!("Pegel {level}, tief {deep}, wartet {waits}, Block {block}");
                let silent = |chain, output| PlanTrack {
                    gain: 0.0,
                    output,
                    ..track(0.0, chain)
                };
                let plan = || {
                    // 0: Mitglied, 1: latent, 2: Gruppe, 3: latent daneben, 4: innere Gruppe.
                    let mut member = unity(0);
                    member.output = Some(if deep { 4 } else { 2 });
                    let group = PlanTrack {
                        gain: level,
                        mute,
                        ..track(-1.0, 2)
                    };
                    let beside = silent(3, None);
                    let mut inner = unity(4);
                    inner.output = Some(2);
                    plan_of(
                        1,
                        vec![member, silent(1, member.output), group, beside, inner],
                        vec![region(0, 0, sine(LONG))],
                    )
                };
                let ((mut e, mut tx), (mut r, _keep), normal) = twins(plan, |tx| {
                    delays(tx, 1, 1);
                    if waits {
                        delays(tx, 3, 2);
                    }
                });
                let before = peak(&render(&mut r, 8_000, block));
                // Es bleiben die stummen Spuren, ihr Bereich haelt das Testmuster fern.
                let left = vec![silent(1, None), silent(3, None)];
                tx.set_plan(plan_of(2, left, vec![region(0, 0, sine(LONG))]))
                    .unwrap();
                let out = render(&mut e, 8_000, block);
                let after = peak(&out);
                assert!(after <= before + TOL, "{what}: {after} statt {before}");
                let s = steepest(&out, 0);
                assert!(s <= 2.0 * normal + TOL, "{what}, Knack: {s} {normal}");
            }
        }
    }
}

/// Lane mit festem Wert.
fn flat(target: PlanTarget, value: f32) -> PlanLane {
    PlanLane {
        id: 1,
        target,
        points: Box::new([PlanPoint {
            sample: 0,
            value,
            curve: PointCurve::Hold,
        }]),
        scale: None,
    }
}

#[test]
fn deleting_a_muted_track_with_a_lane_stays_silent() {
    for lane in [PlanTarget::TrackVolume(0), PlanTarget::TrackPan(0)] {
        for block in BLOCKS {
            // Spur 0 ist stumm, wartet auf die latente stumme Spur 1 und wird geloescht.
            let plan = || {
                let muted = PlanTrack {
                    mute: true,
                    ..track(0.0, 0)
                };
                let latent = PlanTrack {
                    gain: 0.0,
                    ..track(0.0, 1)
                };
                let mut p = plan_of(1, vec![muted, latent], vec![region(0, 0, sine(LONG))]);
                p.lanes = vec![flat(lane, 0.0)];
                p
            };
            let ((mut e, mut tx), _, _) = twins(plan, |tx| delays(tx, 1, 1));
            let latent = PlanTrack {
                gain: 0.0,
                ..track(0.0, 1)
            };
            tx.set_plan(plan_of(2, vec![latent], vec![region(0, 0, sine(LONG))]))
                .unwrap();
            let loudest = peak(&render(&mut e, 8_000, block));
            assert!(loudest <= TOL, "{lane:?}, Block {block}: {loudest}");
        }
    }
}

#[test]
fn a_second_change_during_the_crossfade_keeps_its_wait() {
    // Spur 0 (links) wartet auf Spur 1. Der dritte Effekt kommt, waehrend ihr Abgriff vom
    // ersten auf den zweiten ueberblendet: auch er ist erst DENOISE Frames spaeter zu hoeren.
    let plan = || {
        plan_of(
            1,
            vec![track(-1.0, 0), track(1.0, 1)],
            vec![region(0, 0, sine(LONG)), region(1, 0, sine(LONG))],
        )
    };
    let ((mut e, mut tx), (mut r, mut keep), _) = twins(plan, |tx| delays(tx, 1, 1));
    insert(&mut tx, InsertTarget::Plan(1), 1, InsertKind::Denoise);
    insert(&mut keep, InsertTarget::Plan(1), 1, InsertKind::Denoise);
    let third = DENOISE + 16;
    let mut out = render(&mut e, third, 16);
    insert(&mut tx, InsertTarget::Plan(1), 2, InsertKind::Denoise);
    out.extend(render(&mut e, 4_000, 16));
    let want = render(&mut r, third + 4_000, 16);
    assert_eq!(differs(&out, &want, 0, 0, third + DENOISE), None);
}

#[test]
fn a_plan_change_during_the_wait_does_not_cut_it_short() {
    // Spur 1 geht nach dem neuen Effekt noch waehrend des Wartens in den latenten Bus 2: Spur 0
    // (links) wartet dann laenger, schaltet aber nicht vor dem neuen Effekt um.
    let plan = |id, output| {
        let mut right = track(1.0, 1);
        right.output = output;
        let bus = PlanTrack {
            gain: std::f32::consts::SQRT_2,
            ..track(0.0, 2)
        };
        plan_of(
            id,
            vec![track(-1.0, 0), right, bus],
            vec![region(0, 0, sine(LONG)), region(1, 0, sine(LONG))],
        )
    };
    let ((mut e, mut tx), (mut r, mut keep), _) = twins(
        || plan(1, None),
        |tx| {
            delays(tx, 1, 1);
            delays(tx, 2, 1);
        },
    );
    insert(&mut tx, InsertTarget::Plan(1), 1, InsertKind::Denoise);
    insert(&mut keep, InsertTarget::Plan(1), 1, InsertKind::Denoise);
    let mut out = render(&mut e, 512, 16);
    tx.set_plan(plan(2, Some(2))).unwrap();
    out.extend(render(&mut e, 4_000, 16));
    let want = render(&mut r, 4_512, 16);
    assert_eq!(differs(&out, &want, 0, 0, DENOISE), None);
}

#[test]
fn a_first_pre_fader_send_added_while_playing_fades_in() {
    // Vor dem ersten Send ist die Leitung vor dem Fader leer: die Rampe des Pegels wartet, bis
    // dort Signal ankommt, statt vorher abzulaufen.
    let tracks = |with_send: bool| {
        let mut source = unity(1);
        if with_send {
            source.sends[0] = send(0, true);
        }
        let mut latent = PlanTrack {
            gain: 0.0,
            ..track(0.0, 2)
        };
        latent.output = Some(0);
        vec![track(1.0, 0), source, latent]
    };
    let plan = |with_send| plan_of(1, tracks(with_send), vec![region(1, 0, sine(LONG))]);
    let ((mut e, mut tx), _, _) = twins(|| plan(false), |tx| delays(tx, 2, 1));
    let (_, (mut r, _keep), _) = twins(|| plan(true), |tx| delays(tx, 2, 1));
    // Der Send kommt an einer Stelle an, an der der Sinus weit von 0 liegt.
    render(&mut e, 50, 1);
    render(&mut r, 50, 1);
    tx.set_plan(plan(true)).unwrap();
    let out = render(&mut e, 8_000, 256);
    let want = render(&mut r, 8_000, 256);
    for side in 0..2 {
        let (s, normal) = (steepest(&out, side), steepest(&want, side));
        assert!(s < 1.5 * normal, "Knack, Seite {side}: {s} {normal}");
        assert_eq!(
            differs(&out, &want, side, 2_000, 8_000),
            None,
            "Seite {side}"
        );
    }
}
