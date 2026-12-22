//! Latenzausgleich der Inserts (ADR 0055).
//!
//! Als latente Effekte dienen die Rauschunterdrueckung mit Staerke 0 (gibt den Eingang genau um
//! 1024 Frames verzoegert aus) und der Limiter unter seiner Obergrenze (verzoegert um 1 ms). So
//! laesst sich die Lage jedes Signals sample genau vergleichen.

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, InsertKind, InsertTarget,
    MAX_COMPENSATION_FRAMES, Plan, PlanSend, PlanTrack, TempoTable, demo_engine,
};
use std::sync::Arc;

const SR: u32 = 48_000;
const TOL: f32 = 1e-4;
const DENOISE: usize = 1024;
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
        for (kind, extra) in [(InsertKind::Denoise, DENOISE), (InsertKind::Limiter, 48)] {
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
        insert(&mut tx, InsertTarget::Plan(1), slot, InsertKind::Denoise);
    }
    tx.set_plan(p).unwrap();
    tx.send(Command::Play).unwrap();
    let reader = e.latency_reader();
    assert!(!reader.saturated());
    e.prepare();
    assert!(reader.saturated());
    let total = 9 * DENOISE;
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
