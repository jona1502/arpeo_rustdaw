//! Offline Render Tests fuer die Insert Ketten der Plan Spuren (ADR 0019, Nachtrag "Inserts der
//! Plan Spuren").
//!
//! Die Quellen sind Gleichspannung oder ein kurzer Stoss, die Tempo Tabelle ist `constant(1.0)`.
//! Alle Pegel bleiben unter der Decke des Begrenzers, der Ausgang entspricht also nach dessen
//! Latenz dem Signal.

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, INSERT_SLOTS, InsertKind, InsertTarget,
    PLAN_FADE_FRAMES, PLAN_MIX_TRACKS, Plan, PlanTrack, TempoTable, demo_engine,
};
use std::sync::Arc;

const SR: u32 = 48_000;
const LONG: u64 = 2_000_000;

/// Eine Gleichspannung `level` auf beiden Kanaelen ueber den ganzen Test.
fn dc(track: usize, level: f32) -> AudioRegion {
    AudioRegion {
        start_sample: 0,
        len_samples: LONG,
        source_offset_samples: 0,
        gain: 1.0,
        track,
        audio: Arc::new(ClipAudio::mono(vec![level; LONG as usize])),
    }
}

/// Ein Stoss von `len` Samples mit `level` ab Sample 0.
fn burst(track: usize, level: f32, len: usize) -> AudioRegion {
    AudioRegion {
        start_sample: 0,
        len_samples: len as u64,
        source_offset_samples: 0,
        gain: 1.0,
        track,
        audio: Arc::new(ClipAudio::mono(vec![level; len])),
    }
}

fn track(chain: Option<usize>) -> PlanTrack {
    PlanTrack {
        pan: -1.0,
        inserts: chain,
        ..PlanTrack::default()
    }
}

fn plan(id: u32, tracks: Vec<PlanTrack>, regions: Vec<AudioRegion>) -> Box<Plan> {
    let mut p = Plan::new(id, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = tracks;
    p.regions = regions;
    Box::new(p)
}

/// Demo Engine mit Master 1 und gesetztem Plan, noch ohne Play.
fn engine(p: Box<Plan>) -> (Engine, CommandSender) {
    let (e, mut tx) = demo_engine(SR as f32);
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.set_plan(p).unwrap();
    (e, tx)
}

fn render(e: &mut Engine, frames: usize, block: usize) -> Vec<[f32; 2]> {
    let mut out = vec![0.0f32; 2 * frames];
    for b in out.chunks_mut(2 * block) {
        e.render(b);
    }
    out.as_chunks::<2>().0.to_vec()
}

fn kind(tx: &mut CommandSender, chain: usize, slot: usize, kind: Option<InsertKind>) {
    tx.send(Command::SetInsertKind {
        target: InsertTarget::Plan(chain),
        slot,
        kind,
    })
    .unwrap();
}

fn param(tx: &mut CommandSender, chain: usize, slot: usize, param: u8, value: f32) {
    tx.send(Command::SetInsertParam {
        target: InsertTarget::Plan(chain),
        slot,
        param,
        value,
    })
    .unwrap();
}

fn peak(out: &[[f32; 2]]) -> f32 {
    out.iter()
        .flat_map(|f| f.iter())
        .fold(0.0f32, |m, s| m.max(s.abs()))
}

fn max_step(out: &[[f32; 2]], ch: usize) -> f32 {
    out.windows(2)
        .map(|w| (w[1][ch] - w[0][ch]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn an_empty_chain_is_bit_identical_to_no_chain() {
    for block in [1usize, 37, 256, 1000] {
        let mut outs = Vec::new();
        for chain in [None, Some(0), Some(PLAN_MIX_TRACKS - 1)] {
            let (mut e, mut tx) = engine(plan(1, vec![track(chain)], vec![dc(0, 0.4)]));
            if let Some(c) = chain {
                // Ein Effekt, der fertig umgangen ist, laesst das Signal ebenfalls bitgleich.
                kind(&mut tx, c, 3, Some(InsertKind::Reverb));
                tx.send(Command::SetInsertBypass {
                    target: InsertTarget::Plan(c),
                    slot: 3,
                    bypass: true,
                })
                .unwrap();
            }
            tx.send(Command::Play).unwrap();
            outs.push(render(&mut e, 6000, block));
        }
        assert!(outs[0].iter().any(|f| f[0] != 0.0), "{block}: Signal da");
        assert_eq!(outs[0], outs[1], "{block}");
        assert_eq!(outs[0], outs[2], "{block}");
    }
}

#[test]
fn a_limiter_insert_on_a_plan_track_changes_its_output() {
    let (mut e, mut tx) = engine(plan(1, vec![track(Some(7))], vec![dc(0, 0.4)]));
    kind(&mut tx, 7, 0, Some(InsertKind::Limiter));
    param(&mut tx, 7, 0, 0, -12.0);
    assert_eq!(
        e.insert_kind(InsertTarget::Plan(7), 0),
        None,
        "erst mit dem naechsten Block"
    );
    tx.send(Command::Play).unwrap();
    let out = render(&mut e, 9600, 128);
    assert_eq!(
        e.insert_kind(InsertTarget::Plan(7), 0),
        Some(InsertKind::Limiter)
    );
    let [l, r] = *out.last().unwrap();
    let ceiling = 10f32.powf(-12.0 / 20.0);
    assert!((l - ceiling).abs() < 2e-3, "{l} statt {ceiling}");
    assert!(r.abs() < 1e-6, "ganz links: {r}");
}

#[test]
fn inserts_run_in_slot_order_before_the_fader() {
    // Saettigung vor einem Limiter auf -20 dB: der Limiter begrenzt, was die Saettigung liefert.
    // Umgekehrt hebt die Saettigung (Ausgang +12 dB) den begrenzten Pegel wieder an.
    let level = |first: InsertKind, second: InsertKind| {
        let mut t = track(Some(2));
        t.gain = 0.5;
        let (mut e, mut tx) = engine(plan(1, vec![t], vec![dc(0, 0.4)]));
        for (slot, k) in [(0, first), (5, second)] {
            kind(&mut tx, 2, slot, Some(k));
            match k {
                InsertKind::Limiter => param(&mut tx, 2, slot, 0, -20.0),
                _ => param(&mut tx, 2, slot, 2, 12.0),
            }
        }
        tx.send(Command::Play).unwrap();
        render(&mut e, 9600, 256).last().unwrap()[0]
    };
    let ceiling = 10f32.powf(-20.0 / 20.0);
    let limited_last = level(InsertKind::Saturation, InsertKind::Limiter);
    // Der Fader (0.5) liegt hinter der Kette.
    assert!(
        (limited_last - 0.5 * ceiling).abs() < 2e-3,
        "{limited_last}"
    );
    let saturated_last = level(InsertKind::Limiter, InsertKind::Saturation);
    assert!(saturated_last > 2.0 * limited_last, "{saturated_last}");
}

#[test]
fn a_parameter_change_is_heard_live_and_glides() {
    let (mut e, mut tx) = engine(plan(1, vec![track(Some(1))], vec![dc(0, 0.3)]));
    kind(&mut tx, 1, 4, Some(InsertKind::Saturation));
    tx.send(Command::Play).unwrap();
    let before = render(&mut e, 4800, 128);
    let base = before.last().unwrap()[0];
    assert!(base > 0.05, "{base}");
    // Ausgang -6 dB, ohne neuen Plan.
    param(&mut tx, 1, 4, 2, -6.0);
    let out = render(&mut e, 9600, 128);
    let now = out.last().unwrap()[0];
    let want = base * 10f32.powf(-6.0 / 20.0);
    assert!((now - want).abs() < 1e-3, "{now} statt {want}");
    // Der Ausgangsregler gleitet, er springt nicht.
    assert!(max_step(&out, 0) < 0.01, "{}", max_step(&out, 0));
}

/// Delay mit 50 ms, Rueckkopplung 0.8, nur Effekt, auf Platz 0 der Kette `chain`.
fn echo(tx: &mut CommandSender, chain: usize) {
    kind(tx, chain, 0, Some(InsertKind::Delay));
    param(tx, chain, 0, 0, 50.0);
    param(tx, chain, 0, 1, 0.8);
    param(tx, chain, 0, 2, 1.0);
}

#[test]
fn a_delay_tail_rings_on_after_the_clip() {
    let (mut e, mut tx) = engine(plan(1, vec![track(Some(4))], vec![burst(0, 0.5, 480)]));
    echo(&mut tx, 4);
    tx.send(Command::Play).unwrap();
    let out = render(&mut e, 12_000, 256);
    // Das erste Echo liegt 50 ms (2400 Samples) hinter dem Stoss, der Bus hat dann kein Signal.
    assert!(
        peak(&out[..2000]) < 1e-3,
        "nur Effekt: {}",
        peak(&out[..2000])
    );
    assert!(peak(&out[2400..3200]) > 0.2, "{}", peak(&out[2400..3200]));
    assert!(peak(&out[7200..8000]) > 0.1, "{}", peak(&out[7200..8000]));
}

#[test]
fn a_plan_swap_keeps_the_effect_state_of_a_moved_track() {
    let tail_after_swap = |chain_after: usize| {
        let (mut e, mut tx) = engine(plan(1, vec![track(Some(4))], vec![burst(0, 0.5, 480)]));
        echo(&mut tx, 4);
        tx.send(Command::Play).unwrap();
        render(&mut e, 3000, 256);
        // Neuer Plan: eine neue Spur davor, die alte Spur rueckt auf Index 1, ihr Stoss ist
        // vorbei. Ein spaeter Bereich haelt das Testmuster still.
        let mut later = burst(0, 0.5, 480);
        later.start_sample = LONG;
        tx.set_plan(plan(
            2,
            vec![track(None), track(Some(chain_after))],
            vec![later],
        ))
        .unwrap();
        let out = render(&mut e, 12_000, 256);
        peak(&out[PLAN_FADE_FRAMES as usize + 64..])
    };
    // Dieselbe Kette: das Delay laeuft mit seinem Zustand weiter, die Echos kommen.
    let kept = tail_after_swap(4);
    assert!(kept > 0.05, "{kept}");
    // Eine andere (leere) Kette: kein Echo, der Zustand liegt nicht am Index.
    let other = tail_after_swap(9);
    assert!(other < 1e-6, "{other}");
}

#[test]
fn plan_chains_take_every_slot_and_ignore_unknown_targets() {
    let (mut e, mut tx) = engine(plan(1, vec![track(Some(0))], Vec::new()));
    for slot in 0..INSERT_SLOTS {
        kind(&mut tx, PLAN_MIX_TRACKS - 1, slot, Some(InsertKind::Eq));
    }
    kind(&mut tx, PLAN_MIX_TRACKS, 0, Some(InsertKind::Delay));
    kind(&mut tx, 0, INSERT_SLOTS, Some(InsertKind::Delay));
    // Eine Quelle nimmt eine Plan Kette nicht an, sie hat keine Schluessel.
    kind(&mut tx, 0, 0, Some(InsertKind::Compressor));
    tx.send(Command::SetInsertSidechain {
        target: InsertTarget::Plan(0),
        slot: 0,
        source: Some(0),
    })
    .unwrap();
    // Danach laeuft der Ring weiter im Takt.
    kind(&mut tx, 3, 1, Some(InsertKind::Gate));
    render(&mut e, 256, 256);
    for slot in 0..INSERT_SLOTS {
        assert_eq!(
            e.insert_kind(InsertTarget::Plan(PLAN_MIX_TRACKS - 1), slot),
            Some(InsertKind::Eq)
        );
    }
    assert_eq!(e.insert_kind(InsertTarget::Plan(PLAN_MIX_TRACKS), 0), None);
    assert_eq!(e.insert_sidechain(InsertTarget::Plan(0), 0), None);
    assert_eq!(
        e.insert_kind(InsertTarget::Plan(3), 1),
        Some(InsertKind::Gate)
    );
    kind(&mut tx, 3, 1, None);
    render(&mut e, 256, 256);
    assert_eq!(e.insert_kind(InsertTarget::Plan(3), 1), None);
}

#[test]
fn insert_slots_cover_the_ten_slots_of_the_song() {
    assert_eq!(INSERT_SLOTS, 10);
}

/// Delay mit `ms`, Rueckkopplung `feedback`, nur Effekt, auf Platz 0 der Kette `chain`.
fn delay(tx: &mut CommandSender, chain: usize, ms: f32, feedback: f32) {
    kind(tx, chain, 0, Some(InsertKind::Delay));
    param(tx, chain, 0, 0, ms);
    param(tx, chain, 0, 1, feedback);
    param(tx, chain, 0, 2, 1.0);
}

#[test]
fn a_dead_tail_stops_costing_cpu_and_wakes_on_a_command() {
    let target = InsertTarget::Plan(4);
    let (mut e, mut tx) = engine(plan(1, vec![track(Some(4))], vec![burst(0, 0.5, 480)]));
    delay(&mut tx, 4, 50.0, 0.3);
    tx.send(Command::Play).unwrap();
    render(&mut e, 4800, 256);
    assert!(e.insert_running(target), "die Fahne laeuft");
    // Im Stop klingt die Fahne aus, danach steht die Kette still.
    tx.send(Command::Stop).unwrap();
    // Die Echos klingen nach dem Stop weiter, bis sie verklungen sind (0.3 je Echo).
    let early = render(&mut e, 4800, 256);
    assert!(peak(&early[2400..]) > 1e-3, "{}", peak(&early[2400..]));
    let out = render(&mut e, 4 * SR as usize, 256);
    assert!(
        peak(&out[SR as usize..]) < 1e-5,
        "{}",
        peak(&out[SR as usize..])
    );
    assert!(!e.insert_running(target), "eine tote Fahne rechnet nicht");
    // Ein Befehl an die Kette weckt sie.
    param(&mut tx, 4, 0, 1, 0.5);
    render(&mut e, 256, 256);
    assert!(e.insert_running(target));
}

#[test]
fn new_input_wakes_a_sleeping_chain() {
    let target = InsertTarget::Plan(4);
    let mut later = burst(0, 0.5, 480);
    later.start_sample = 4 * u64::from(SR);
    let (mut e, mut tx) = engine(plan(
        1,
        vec![track(Some(4))],
        vec![burst(0, 0.5, 480), later],
    ));
    delay(&mut tx, 4, 50.0, 0.0);
    tx.send(Command::Play).unwrap();
    render(&mut e, 4 * SR as usize - 4800, 256);
    assert!(!e.insert_running(target));
    let out = render(&mut e, 12_000, 256);
    assert!(e.insert_running(target));
    // Das Echo des zweiten Stosses kommt 50 ms nach ihm.
    assert!(peak(&out[4800 + 2400..4800 + 3200]) > 0.3);
}

#[test]
fn the_longest_delay_still_echoes_after_its_silent_gap() {
    let (mut e, mut tx) = engine(plan(1, vec![track(Some(0))], vec![burst(0, 0.5, 480)]));
    delay(&mut tx, 0, 2000.0, 0.0);
    tx.send(Command::Play).unwrap();
    let out = render(&mut e, 2 * SR as usize + 4800, 256);
    let echo = &out[2 * SR as usize..];
    assert!(peak(&out[2000..2 * SR as usize - 100]) < 1e-6);
    assert!(peak(echo) > 0.3, "{}", peak(echo));
}

#[test]
fn unbypass_after_an_idle_start_crossfades() {
    let (mut e, mut tx) = engine(plan(1, vec![track(Some(2))], vec![dc(0, 0.4)]));
    kind(&mut tx, 2, 0, Some(InsertKind::Saturation));
    param(&mut tx, 2, 0, 2, -12.0);
    tx.send(Command::SetInsertBypass {
        target: InsertTarget::Plan(2),
        slot: 0,
        bypass: true,
    })
    .unwrap();
    tx.send(Command::Play).unwrap();
    let before = render(&mut e, 4800, 128);
    assert!((before.last().unwrap()[0] - 0.4).abs() < 1e-4, "trocken");
    tx.send(Command::SetInsertBypass {
        target: InsertTarget::Plan(2),
        slot: 0,
        bypass: false,
    })
    .unwrap();
    let out = render(&mut e, 4800, 128);
    let wet = out.last().unwrap()[0];
    assert!(wet < 0.25, "{wet}");
    assert!(max_step(&out, 0) < 0.01, "{}", max_step(&out, 0));
}

#[test]
fn mute_during_a_pure_tail_ramps() {
    use rustdaw_engine::PlanTrackValue;
    let (mut e, mut tx) = engine(plan(1, vec![track(Some(4))], vec![burst(0, 0.5, 480)]));
    delay(&mut tx, 4, 50.0, 0.8);
    tx.send(Command::Play).unwrap();
    let lat = e.latency_samples();
    // Mitten im ersten Echo (2400 bis 2880), der Bus hat dann kein Signal.
    render(&mut e, 2600, 100);
    tx.send(Command::SetPlanTrack {
        track: 0,
        value: PlanTrackValue::Mute(true),
    })
    .unwrap();
    let out = render(&mut e, 2000, 100);
    let window = &out[lat - 10..lat + 250];
    assert!(peak(&out[..lat]) > 0.2, "das Echo klingt");
    assert!(max_step(window, 0) < 0.01, "{}", max_step(window, 0));
}

/// Delay mit `ms`, Rueckkopplung `feedback` und Mischung `mix` auf Platz `slot` der Kette.
fn delay_at(tx: &mut CommandSender, chain: usize, slot: usize, ms: f32, feedback: f32, mix: f32) {
    kind(tx, chain, slot, Some(InsertKind::Delay));
    param(tx, chain, slot, 0, ms);
    param(tx, chain, slot, 1, feedback);
    param(tx, chain, slot, 2, mix);
}

#[test]
#[ignore = "implemented in next commit"]
fn two_delays_in_series_still_echo_after_their_long_gap() {
    let (mut e, mut tx) = engine(plan(1, vec![track(Some(1))], vec![burst(0, 0.5, 480)]));
    delay_at(&mut tx, 1, 0, 1500.0, 0.0, 1.0);
    delay_at(&mut tx, 1, 3, 1500.0, 0.0, 1.0);
    tx.send(Command::Play).unwrap();
    let out = render(&mut e, 3 * SR as usize + 4800, 256);
    // Das Echo kommt erst nach 3 s, laenger als ein einzelnes Delay schweigt.
    assert!(peak(&out[2000..3 * SR as usize - 100]) < 1e-6);
    let echo = peak(&out[3 * SR as usize..]);
    assert!(echo > 0.3, "{echo}");
}

#[test]
#[ignore = "implemented in next commit"]
fn a_sleeping_compressor_does_not_duck_the_next_clip() {
    // Langsame Rueckstellung: ohne Zuruecksetzen beim Einschlafen laege die Absenkung des
    // ersten Clips noch auf dem zweiten.
    let mut second = burst(0, 0.5, 9600);
    second.start_sample = 4 * u64::from(SR);
    let (mut e, mut tx) = engine(plan(
        1,
        vec![track(Some(3))],
        vec![burst(0, 0.5, 24_000), second],
    ));
    kind(&mut tx, 3, 0, Some(InsertKind::Compressor));
    param(&mut tx, 3, 0, 0, -40.0);
    param(&mut tx, 3, 0, 1, 20.0);
    param(&mut tx, 3, 0, 4, 5000.0);
    tx.send(Command::Play).unwrap();
    let lat = e.latency_samples();
    let out = render(&mut e, 4 * SR as usize + 4800, 256);
    assert!(
        !out[..24_000].is_empty() && peak(&out[20_000..24_000]) < 0.2,
        "der Kompressor greift"
    );
    let onset = 4 * SR as usize + lat;
    let start = peak(&out[onset..onset + 48]);
    assert!(start > 0.4, "{start}");
}

#[test]
#[ignore = "implemented in next commit"]
fn a_sleeping_delay_does_not_bring_back_its_old_buffer() {
    // Mischung 0 mit hoher Rueckkopplung: der Ausgang ist still, der Puffer voll. Nach dem
    // Einschlafen darf das Aufdrehen der Mischung den alten Puffer nicht hoerbar machen.
    let (mut e, mut tx) = engine(plan(1, vec![track(Some(6))], vec![burst(0, 0.5, 480)]));
    delay_at(&mut tx, 6, 0, 500.0, 0.9, 0.0);
    tx.send(Command::Play).unwrap();
    render(&mut e, 7 * SR as usize / 2, 256);
    assert!(!e.insert_running(InsertTarget::Plan(6)), "eingeschlafen");
    param(&mut tx, 6, 0, 2, 1.0);
    let out = render(&mut e, SR as usize, 256);
    assert!(peak(&out) < 1e-4, "{}", peak(&out));
}
