//! Ein Effekt aus dem Rack aendert seine Latenz im Betrieb (ADR 0074).

mod switched;

use std::sync::Arc;

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, InsertKind, InsertTarget,
    MonitorControl, MonitorInput, ParamScale, Plan, PlanLane, PlanPoint, PlanTarget, PlanTrack,
    TempoTable, demo_engine,
};
use rustdaw_model::{ParamDescriptor, ParamId, PointCurve};
use switched::{KIND, LATE, LEVEL, LIVE, delay, switched};

const SR: u32 = 48_000;
const TOL: f32 = 1e-4;
const LONG: usize = 200_000;
/// Latenz eines Effekts auf dem laengeren Weg.
const WAIT: usize = 1024;
const BLOCKS: [usize; 4] = [1, 37, 256, 1000];
const TUNE: InsertTarget = InsertTarget::Plan(1);
/// Groesster Schritt des Sinus von Frame zu Frame.
const STEP: f32 = 0.25 * std::f32::consts::TAU * 220.0 / SR as f32;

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

fn sine() -> Vec<f32> {
    (0..LONG)
        .map(|i| 0.25 * (std::f32::consts::TAU * 220.0 * i as f32 / SR as f32).sin())
        .collect()
}

fn track(pan: f32, chain: usize) -> PlanTrack {
    PlanTrack {
        pan,
        inserts: Some(chain),
        ..PlanTrack::default()
    }
}

/// Spur 0 links (Kette 0), Spur 1 rechts (Kette 1), beide mit `samples` ab `start`.
fn pair(start: u64, samples: &[f32]) -> Box<Plan> {
    let mut p = Plan::new(1, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = vec![track(-1.0, 0), track(1.0, 1)];
    p.regions = vec![
        region(0, start, samples.to_vec()),
        region(1, start, samples.to_vec()),
    ];
    Box::new(p)
}

fn wait(tx: &mut CommandSender, target: InsertTarget, slot: usize) {
    tx.install(target, slot, delay(WAIT)).unwrap();
}

fn set(tx: &mut CommandSender, target: InsertTarget, slot: usize, param: u8, value: f32) {
    tx.send(Command::SetInsertParam {
        target,
        slot,
        param,
        value,
    })
    .unwrap();
}

fn live(tx: &mut CommandSender, target: InsertTarget, on: bool) {
    set(tx, target, 0, LIVE, f32::from(u8::from(on)));
}

fn bypass(tx: &mut CommandSender, target: InsertTarget, bypass: bool) {
    tx.send(Command::SetInsertBypass {
        target,
        slot: 0,
        bypass,
    })
    .unwrap();
}

/// Der Pruef Effekt in `target` auf Platz 0, `more` setzt weitere, spielt ab dem ersten Frame.
fn start(
    plan: Box<Plan>,
    target: InsertTarget,
    more: impl Fn(&mut CommandSender),
) -> (Engine, CommandSender) {
    let (mut e, mut tx) = demo_engine(SR as f32);
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.install(target, 0, switched()).unwrap();
    more(&mut tx);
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

fn base() -> usize {
    demo_engine(SR as f32).0.latency_samples()
}

fn steepest(out: &[[f32; 2]], side: usize) -> f32 {
    out.windows(2)
        .map(|w| (w[1][side] - w[0][side]).abs())
        .fold(0.0, f32::max)
}

/// Beide Seiten liegen am Ende `latency` Frames hinter dem Lied, `done` Frames liefen vor `out`.
fn assert_in_place(out: &[[f32; 2]], done: usize, latency: usize, what: &str) {
    let song = sine();
    for (i, f) in out.iter().enumerate().skip(out.len() - 2_000) {
        let want = song[done + i - latency];
        assert!(
            (f[0] - want).abs() <= TOL && (f[1] - want).abs() <= TOL,
            "{what}, Frame {i}: {f:?} statt {want}"
        );
    }
}

#[test]
fn switching_while_playing_neither_clicks_nor_loses_the_place_in_the_song() {
    for block in BLOCKS {
        for bypassed in [false, true] {
            let (mut e, mut tx) = start(pair(0, &sine()), TUNE, |tx| bypass(tx, TUNE, bypassed));
            assert_eq!(e.latency_samples(), base() + LATE);
            let mut out = render(&mut e, 12_000, block);
            for on in [true, false, true] {
                let done = out.len();
                live(&mut tx, TUNE, on);
                out.extend(render(&mut e, 12_000, block));
                let latency = base() + if on { 0 } else { LATE };
                let what = format!("Live {on}, Bypass {bypassed}, Block {block}");
                assert_eq!(e.latency_samples(), latency, "{what}");
                for side in 0..2 {
                    let s = steepest(&out[done - 1..], side);
                    assert!(s < 2.0 * STEP, "{what}, Seite {side}: {s}");
                }
                assert_in_place(&out[done..], done, latency, &what);
            }
        }
    }
}

#[test]
fn switching_on_a_shorter_path_does_not_move_the_song() {
    // Die andere Spur haelt den laengsten Weg.
    let more = |tx: &mut CommandSender| wait(tx, InsertTarget::Plan(0), 0);
    let (mut e, mut tx) = start(pair(0, &sine()), TUNE, more);
    let mut out = render(&mut e, 12_000, 256);
    for on in [true, false] {
        let done = out.len();
        live(&mut tx, TUNE, on);
        out.extend(render(&mut e, 12_000, 256));
        assert_eq!(e.latency_samples(), base() + WAIT);
        assert_in_place(&out[done..], done, base() + WAIT, &format!("Live {on}"));
        let s = steepest(&out[done - 1..], 1);
        assert!(s < 2.0 * STEP, "Live {on}: {s}");
    }
}

#[test]
fn hasty_switching_and_bypassing_ends_in_place() {
    for target in [TUNE, InsertTarget::Master] {
        let (mut e, mut tx) = start(pair(0, &sine()), target, |_| ());
        let mut out = render(&mut e, 12_000, 256);
        // Auch zweimal im selben Block, mitten im Warten und mitten in der Blende.
        let gaps = [0, 100, 0, 300, 1_200, 700, 0, 50, 961, 5];
        for (k, gap) in gaps.into_iter().enumerate() {
            live(&mut tx, target, k % 2 == 0);
            if k % 3 == 0 {
                bypass(&mut tx, target, k % 2 == 0);
            }
            out.extend(render(&mut e, gap, 64));
        }
        bypass(&mut tx, target, false);
        let done = out.len();
        out.extend(render(&mut e, 12_000, 64));
        assert_eq!(e.latency_samples(), base() + LATE);
        assert_in_place(&out[done..], done, base() + LATE, &format!("{target:?}"));
        for side in 0..2 {
            let s = steepest(&out[6_000..], side);
            assert!(s < 3.0 * STEP, "{target:?}, Seite {side}: {s}");
        }
    }
}

#[test]
fn switching_before_the_start_and_while_stopped_leaves_no_trace() {
    let assert_hit = |e: &mut Engine, what: &str| {
        let want = 1_000 + e.latency_samples();
        let out = render(e, 5_000, 256);
        for side in 0..2 {
            let hits: Vec<usize> = (0..out.len())
                .filter(|&i| out[i][side].abs() > 0.01)
                .collect();
            assert_eq!(hits, [want], "{what}, Seite {side}");
        }
    };
    for on in [true, false] {
        // Vor dem ersten Block, wie beim Laden, Einfrieren und Export.
        let (mut e, mut tx) = start(pair(1_000, &[0.25]), TUNE, |_| ());
        live(&mut tx, TUNE, !on);
        live(&mut tx, TUNE, on);
        e.prepare();
        assert_eq!(e.latency_samples(), base() + if on { 0 } else { LATE });
        assert_hit(&mut e, "Laden");
        // Im Stand, danach beginnt das Lied an seinem Platz.
        tx.send(Command::Stop).unwrap();
        render(&mut e, 48_000, 256);
        live(&mut tx, TUNE, !on);
        render(&mut e, 4_000, 256);
        tx.send(Command::Seek { tick: 0 }).unwrap();
        tx.send(Command::Play).unwrap();
        e.prepare();
        assert_hit(&mut e, "Stand");
    }
}

#[test]
fn a_lane_cannot_switch_the_latency() {
    let param = ParamDescriptor::new(ParamId(1), "Live", 0.0, 1.0, 0.0).unwrap();
    let mut plan = pair(0, &sine());
    plan.lanes = vec![PlanLane {
        id: 1,
        target: PlanTarget::Insert {
            track: 1,
            slot: 0,
            param: LIVE,
            kind: InsertKind::Rack(KIND),
        },
        points: vec![PlanPoint {
            sample: 0,
            value: 1.0,
            curve: PointCurve::Hold,
        }]
        .into(),
        scale: Some(ParamScale::new(Arc::new(param), 0.0)),
    }];
    let (mut e, _tx) = start(plan, TUNE, |_| ());
    let out = render(&mut e, 12_000, 256);
    assert_eq!(e.latency_samples(), base() + LATE);
    assert_in_place(&out, 0, base() + LATE, "Lane");
}

// Mithoeren bei der Aufnahme.

/// Spur 1 wird ueberwacht, nichts spielt.
fn monitored(
    more: impl Fn(&mut CommandSender),
) -> (Engine, CommandSender, MonitorInput, MonitorControl) {
    let (mut e, mut tx) = start(pair(0, &[0.0]), TUNE, more);
    let (input, ctl) = e.take_monitor().unwrap();
    tx.send(Command::Stop).unwrap();
    ctl.set_track(1, true);
    (e, tx, input, ctl)
}

/// Frames vom Eingang bis zum Ausgang rechts, ohne den Begrenzer am Ende der Engine und ohne den
/// Vorrat im Ring des Eingangs.
fn heard_after(e: &mut Engine, input: &mut MonitorInput) -> usize {
    const BLOCK: usize = 256;
    for _ in 0..40 {
        input.push(&[0.0; 2 * BLOCK], 2);
        render(e, BLOCK, BLOCK);
    }
    // Der Ring wartet anfangs auf zwei Bloecke, danach liegt einer auf Vorrat.
    let mut data = [0.0; 2 * BLOCK];
    data[..2].fill(0.5);
    let mut out = Vec::new();
    for _ in 0..40 {
        input.push(&data, 2);
        data.fill(0.0);
        out.extend(render(e, BLOCK, BLOCK));
    }
    out.iter().position(|f| f[1].abs() > 0.01).unwrap() - BLOCK - base()
}

#[test]
fn a_monitored_track_with_live_does_not_wait_for_other_tracks() {
    for others in [0, 1, 3] {
        let (mut e, mut tx, mut input, _ctl) = monitored(|tx| {
            for slot in 0..others {
                wait(tx, InsertTarget::Plan(0), slot);
            }
        });
        // Ohne "Live" gilt der Ausgleich wie immer.
        let normal = heard_after(&mut e, &mut input);
        assert_eq!(normal, LATE.max(others * WAIT), "{others}");
        live(&mut tx, TUNE, true);
        assert_eq!(heard_after(&mut e, &mut input), 0, "{others}");
        // Die Latenz des Ausgangs bleibt, die anderen Spuren liegen richtig.
        assert_eq!(e.latency_samples(), base() + others * WAIT);
    }
}

#[test]
fn a_monitored_track_with_live_still_waits_in_its_group() {
    let mut plan = pair(0, &[0.0]);
    plan.tracks.push(track(1.0, 2));
    plan.tracks[1].output = Some(2);
    let (mut e, mut tx) = start(plan, TUNE, |tx| wait(tx, InsertTarget::Plan(0), 0));
    let (mut input, ctl) = e.take_monitor().unwrap();
    ctl.set_track(1, true);
    live(&mut tx, TUNE, true);
    // Die Gruppe traegt auch andere Spuren, ihr Ausgang wartet weiter.
    assert_eq!(heard_after(&mut e, &mut input), WAIT);
}

/// Wer sich hoert, wartet auch nicht auf die Quelle seines Sidechains. Ohne "Live" schon.
#[test]
fn a_monitored_track_with_live_does_not_wait_for_its_key() {
    let mut plan = pair(0, &[0.0]);
    plan.keys = vec![rustdaw_engine::PlanKey {
        track: 1,
        slot: 1,
        source: 0,
    }];
    let (mut e, mut tx) = start(plan, TUNE, |tx| wait(tx, InsertTarget::Plan(0), 0));
    let (mut input, ctl) = e.take_monitor().unwrap();
    ctl.set_track(1, true);
    assert_eq!(heard_after(&mut e, &mut input), WAIT);
    live(&mut tx, TUNE, true);
    assert_eq!(heard_after(&mut e, &mut input), 0);
}

#[test]
fn a_monitored_track_with_live_still_waits_for_the_master_inserts() {
    let (mut e, mut tx, mut input, _ctl) = monitored(|tx| wait(tx, InsertTarget::Master, 0));
    live(&mut tx, TUNE, true);
    assert_eq!(heard_after(&mut e, &mut input), WAIT);
}

#[test]
fn the_end_of_monitoring_brings_the_compensation_back() {
    let more = |tx: &mut CommandSender| wait(tx, InsertTarget::Plan(0), 0);
    let (mut e, mut tx) = start(pair(0, &sine()), TUNE, more);
    let (mut input, ctl) = e.take_monitor().unwrap();
    live(&mut tx, TUNE, true);
    let mut out = render(&mut e, 12_000, 256);
    ctl.set_track(1, true);
    for _ in 0..40 {
        input.push(&[0.0; 512], 2);
        out.extend(render(&mut e, 256, 256));
    }
    // Beim Mithoeren wartet die ganze Spur nicht, also auch ihr Clip nicht: er liegt vorn.
    let ahead = &out[out.len() - 2_000..];
    assert!(ahead.iter().any(|f| (f[0] - f[1]).abs() > 0.01));
    ctl.set_track(1, false);
    let done = out.len();
    out.extend(render(&mut e, 12_000, 256));
    assert_in_place(&out[done..], done, base() + WAIT, "danach");
    let s = steepest(&out[6_000..], 1);
    assert!(s < 2.0 * STEP, "Knack: {s}");
}

// Kein Knacks, auch kein leiser.

/// Groesste Aenderung der Steigung je Seite. Ein Knacks steht darin weit ueber jedem Ton.
fn bend(out: &[[f32; 2]]) -> [f32; 2] {
    [0, 1].map(|side| {
        let turn = |w: &[[f32; 2]]| (w[2][side] - 2.0 * w[1][side] + w[0][side]).abs();
        out.windows(3).map(turn).fold(0.0, f32::max)
    })
}

/// Ob `out` staerker knickt als die ruhige Strecke `calm`.
fn clicks(calm: &[[f32; 2]], out: &[[f32; 2]]) -> bool {
    let (calm, out) = (bend(calm), bend(out));
    (0..2).any(|side| out[side] > 1.5 * calm[side])
}

/// 200 Hz: 240 Frames je Schwingung, Schleifen aus ganzen Schwingungen haben keine Naht.
fn held(phase: usize) -> Vec<f32> {
    let at = |i: usize| (std::f32::consts::TAU * ((i + phase) % 240) as f32 / 240.0).sin();
    (0..48_000).map(|i| 0.1 * at(i)).collect()
}

/// Drei Spuren, zwei davon mit Sends (vor und hinter dem Fader) in den Bus 3, eine laeuft durch die
/// Gruppe 4. Bus und Gruppe haben eigene Latenz, dazu eine Schleife.
fn busy_song() -> Box<Plan> {
    let send = |pre_fader| {
        Some(rustdaw_engine::PlanSend {
            target: 3,
            level: 0.5,
            pre_fader,
            pan: 0.3,
        })
    };
    let mut p = Plan::new(1, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = (0..5).map(|i| track(0.0, i)).collect();
    p.tracks[0].pan = -0.6;
    p.tracks[0].sends[0] = send(true);
    p.tracks[1].pan = 0.4;
    p.tracks[1].sends[0] = send(false);
    p.tracks[2].output = Some(4);
    p.regions = (0..3).map(|i| region(i, 0, held(50 * i))).collect();
    p.loop_range = Some((9_600, 33_600));
    Box::new(p)
}

#[test]
fn the_click_detector_hears_the_smallest_click() {
    let calm: Vec<[f32; 2]> = held(0).iter().map(|&v| [v, v]).collect();
    assert!(!clicks(&calm, &calm));
    // Ein Sprung um ein Prozent des Tons, ein fehlender Frame, ein Knick.
    let mut step = calm.clone();
    step[5_000..].iter_mut().for_each(|f| f[1] += 0.001);
    let mut gap = calm.clone();
    gap.remove(5_010);
    let mut kink = calm.clone();
    for (i, f) in kink[5_000..5_480].iter_mut().enumerate() {
        f[0] += 0.1 * i as f32 / 480.0;
    }
    for (what, broken) in [("Sprung", step), ("Luecke", gap), ("Knick", kink)] {
        assert!(clicks(&calm, &broken), "{what} nicht erkannt");
    }
}

#[test]
fn a_held_tone_on_every_path_survives_wild_switching() {
    for block in [32, 64, 128, 256, 512, 1024] {
        let more = |tx: &mut CommandSender| {
            tx.install(InsertTarget::Plan(4), 0, switched()).unwrap();
            tx.install(InsertTarget::Master, 0, switched()).unwrap();
            wait(tx, InsertTarget::Plan(3), 0);
            // Der Effekt klingt anders als das Trockensignal, ohne "Live" am lautesten.
            for target in [TUNE, InsertTarget::Plan(4), InsertTarget::Master] {
                set(tx, target, 0, LEVEL, 1.25);
            }
        };
        let (mut e, mut tx) = start(busy_song(), TUNE, more);
        let (mut input, ctl) = e.take_monitor().unwrap();
        tx.send(Command::SetLoop { on: true }).unwrap();
        // Der Eingang laeuft mit, wie bei einer Aufnahme mit Mithoeren.
        let tone = held(120);
        let mut fed = 0;
        let mut play = |e: &mut Engine, blocks: usize| {
            let mut out = Vec::new();
            for _ in 0..blocks {
                let data: Vec<f32> = (0..block)
                    .flat_map(|i| [tone[(fed + i) % 48_000]; 2])
                    .collect();
                fed += block;
                input.push(&data, 2);
                out.extend(render(e, block, block));
            }
            out
        };
        ctl.set_track(1, true);
        // Der Eingang beginnt mitten im Ton, erst danach zaehlt es.
        play(&mut e, 24_000 / block);
        let calm = play(&mut e, 24_000 / block);
        let mut out = vec![calm[calm.len() - 2], calm[calm.len() - 1]];
        let targets = [TUNE, InsertTarget::Plan(4), InsertTarget::Master];
        for k in 0..60usize {
            live(&mut tx, targets[k % 3], k % 2 == 0);
            if k % 5 == 0 {
                live(&mut tx, targets[(k + 1) % 3], k % 4 == 0);
            }
            out.extend(play(&mut e, (k * k * 37 % 4_000) / block + 1));
        }
        // Und zum Schluss in Ruhe hin und zurueck.
        for on in [true, false] {
            for target in targets {
                live(&mut tx, target, on);
            }
            out.extend(play(&mut e, 12_000 / block));
        }
        assert!(
            !clicks(&calm, &out),
            "Block {block}: {:?} statt {:?}",
            bend(&out),
            bend(&calm)
        );
        let stats = ctl.stats();
        assert_eq!((stats.dropped, stats.overflow), (0, 0), "{stats:?}");
    }
}

/// Zwei Spuren mit gehaltenem Ton, auf der zweiten der Pruef Effekt mit eigenem Pegel.
fn two_tones() -> (Engine, CommandSender) {
    let mut plan = pair(0, &[]);
    plan.regions = vec![region(0, 0, held(0)), region(1, 0, held(70))];
    plan.tracks[0].pan = 0.0;
    plan.loop_range = Some((0, 48_000));
    let (e, mut tx) = start(plan, TUNE, |tx| set(tx, TUNE, 0, LEVEL, 1.25));
    tx.send(Command::SetLoop { on: true }).unwrap();
    (e, tx)
}

fn kind(tx: &mut CommandSender, slot: usize, kind: Option<InsertKind>) {
    let target = TUNE;
    tx.send(Command::SetInsertKind { target, slot, kind })
        .unwrap();
}

fn put_switched(tx: &mut CommandSender) {
    tx.install(TUNE, 0, switched()).unwrap();
    set(tx, TUNE, 0, LEVEL, 1.25);
}

/// Bringt die Kette mit `before` in ihren Stand, laesst dann `steps` mit je `gap` Frames dazwischen
/// laufen und sucht Knackse, fuer viele Abstaende.
fn no_click_at_any_gap(
    what: &str,
    before: impl Fn(&mut CommandSender),
    steps: &[&dyn Fn(&mut CommandSender)],
) {
    for block in [32, 256, 1024] {
        for gap in (0..2_400usize).step_by(160) {
            let (mut e, mut tx) = two_tones();
            render(&mut e, 9_600, block);
            let calm = render(&mut e, 4_800, block);
            let mut out = calm[calm.len() - 2..].to_vec();
            before(&mut tx);
            out.extend(render(&mut e, 4_800, block));
            for step in steps {
                step(&mut tx);
                out.extend(render(&mut e, gap / block * block + block, block));
            }
            out.extend(render(&mut e, 9_600, block));
            assert!(
                !clicks(&calm, &out),
                "{what}, Block {block}, Abstand {gap}: {:?} statt {:?}",
                bend(&out),
                bend(&calm)
            );
        }
    }
}

#[test]
fn switching_while_an_effect_fades_in_or_out_never_clicks() {
    // Ein Nachbar mit und ohne Latenz kommt und geht, dazwischen schaltet "Live".
    for neighbour in [InsertKind::Eq, InsertKind::Denoise] {
        no_click_at_any_gap(
            &format!("{neighbour:?} kommt"),
            |_| {},
            &[&|tx| kind(tx, 1, Some(neighbour)), &|tx| {
                live(tx, TUNE, true)
            }],
        );
        no_click_at_any_gap(
            &format!("{neighbour:?} geht"),
            |tx| {
                kind(tx, 1, Some(neighbour));
                live(tx, TUNE, true);
            },
            &[&|tx| kind(tx, 1, None), &|tx| live(tx, TUNE, false)],
        );
    }
    // Der Effekt selbst blendet noch ein.
    no_click_at_any_gap(
        "selbst",
        |tx| kind(tx, 0, Some(InsertKind::Eq)),
        &[&|tx| put_switched(tx), &|tx| live(tx, TUNE, true), &|tx| {
            live(tx, TUNE, false)
        }],
    );
}

#[test]
fn replacing_or_removing_the_effect_while_it_switches_never_clicks() {
    for next in [None, Some(InsertKind::Eq), Some(InsertKind::Denoise)] {
        for on in [true, false] {
            no_click_at_any_gap(
                &format!("{next:?} statt Live {on}"),
                |tx| live(tx, TUNE, !on),
                &[&|tx| live(tx, TUNE, on), &|tx| kind(tx, 0, next)],
            );
        }
    }
}

/// Ein stark senkender Effekt wird durch einen ersetzt, der erst nach seiner Latenz etwas liefert.
/// Dazwischen darf das unbearbeitete, 20 dB lautere Signal nicht durchkommen.
#[test]
fn the_old_effect_works_until_the_latent_one_is_ready() {
    for block in [32, 256, 1024] {
        for back in [None, Some(3)] {
            let (mut e, mut tx) = two_tones();
            tx.send(Command::SetPlanTrack {
                track: 0,
                value: rustdaw_engine::PlanTrackValue::Mute(true),
            })
            .unwrap();
            // 20 dB weniger, ohne Latenz.
            let compressor = |tx: &mut CommandSender| {
                kind(tx, 0, Some(InsertKind::Compressor));
                for (param, value) in [(0, -80.0), (1, 1.0), (5, -20.0)] {
                    set(tx, TUNE, 0, param, value);
                }
            };
            compressor(&mut tx);
            render(&mut e, 24_000, block);
            let calm = render(&mut e, 4_800, block);
            let loudest = |out: &[[f32; 2]]| out.iter().map(|f| f[1].abs()).fold(0.0, f32::max);
            let want = loudest(&calm);
            tx.install(TUNE, 0, switched()).unwrap();
            set(&mut tx, TUNE, 0, LEVEL, 0.1);
            let mut out = calm[calm.len() - 2..].to_vec();
            if let Some(blocks) = back {
                // Zurueck, bevor der neue Effekt zu hoeren war.
                out.extend(render(&mut e, blocks * 32, 32));
                compressor(&mut tx);
            }
            out.extend(render(&mut e, 9_600, block));
            let got = loudest(&out);
            assert!(
                got < 1.1 * want,
                "Block {block}, {back:?}: {got} statt {want}"
            );
            let limit = 1.2 * bend(&calm)[1];
            let heard = bend(&out)[1];
            assert!(
                heard < limit,
                "Block {block}, {back:?}: {heard} statt {limit}"
            );
            // Gegenprobe an jeder Stelle des Wechsels: ein Sprung von -50 und einer von -80 dBFS.
            for jump in [3.2e-3, 1e-4] {
                for at in (10..2_000).step_by(97) {
                    let mut broken = out.clone();
                    broken[at..].iter_mut().for_each(|f| f[1] += jump);
                    let heard = bend(&broken)[1];
                    assert!(heard > 4.0 * limit, "Sprung {jump} bei {at}: {heard}");
                }
            }
        }
    }
}
