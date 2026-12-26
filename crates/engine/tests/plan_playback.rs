//! Offline Render Tests fuer die Wiedergabe eines Plans (ADR 0019 Schritt 2).
//!
//! Die Tempo Tabelle ist meist `constant(1.0)`: ein Tick ist dann genau ein Sample, so lassen
//! sich Position und Seek direkt in Samples pruefen. Die Quellen sind synthetisch, jedes Sample
//! hat einen anderen Wert, damit ein Versatz um ein Sample auffaellt. Alle Pegel bleiben unter
//! der Decke des Begrenzers, der Ausgang entspricht also nach dessen Latenz dem Signal.

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, PLAN_CAPACITY, PLAN_FADE_FRAMES, Plan,
    PlanTrack, PositionReader, SongPosition, TempoTable, demo_engine,
};
use std::f32::consts::{FRAC_PI_4, TAU};
use std::sync::Arc;

const SR: u32 = 48_000;
const FADE: usize = PLAN_FADE_FRAMES as usize;
const TOL: f32 = 1e-5;

/// Pseudozufaellige, aber feste Werte zwischen 0.05 und 0.25, Nachbarn liegen weit auseinander.
fn sig(i: usize) -> f32 {
    0.05 + 0.2 * ((i * 7919) % 1000) as f32 / 1000.0
}

/// Quelle mit `sig` links und `-sig / 2` rechts.
fn source(len: usize) -> Arc<ClipAudio> {
    Arc::new(ClipAudio::new(
        (0..len).map(sig).collect(),
        (0..len).map(|i| -0.5 * sig(i)).collect(),
    ))
}

/// Sinus mit 220 Hz und Amplitude 0.3 auf beiden Kanaelen.
fn sine(len: usize) -> Arc<ClipAudio> {
    Arc::new(ClipAudio::mono(
        (0..len)
            .map(|i| 0.3 * (TAU * 220.0 * i as f32 / SR as f32).sin())
            .collect(),
    ))
}

fn region(start: u64, len: u64, offset: u64, gain: f32, track: usize) -> AudioRegion {
    region_from(start, len, offset, gain, track, source(200_000))
}

fn region_from(
    start: u64,
    len: u64,
    offset: u64,
    gain: f32,
    track: usize,
    audio: Arc<ClipAudio>,
) -> AudioRegion {
    AudioRegion {
        stream_slot: None,
        fade: Default::default(),
        start_sample: start,
        len_samples: len,
        source_offset_samples: offset,
        gain,
        track,
        audio,
    }
}

/// Spur ganz links: Faktor 1 links, 0 rechts.
fn hard_left() -> PlanTrack {
    PlanTrack {
        pan: -1.0,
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

/// Demo Engine mit Master 1, Plan gesetzt, noch nicht gestartet.
fn setup(p: Box<Plan>) -> (Engine, CommandSender, PositionReader) {
    let (e, mut tx) = demo_engine(SR as f32);
    let pos = e.position();
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.set_plan(p).unwrap();
    (e, tx, pos)
}

fn render(e: &mut Engine, frames: usize, block: usize) -> Vec<[f32; 2]> {
    let mut out = vec![0.0f32; 2 * frames];
    for b in out.chunks_mut(2 * block) {
        e.render(b);
    }
    out.as_chunks::<2>().0.to_vec()
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= TOL
}

/// Groesster Sprung zwischen zwei Nachbarn im linken Kanal.
fn max_step(out: &[[f32; 2]]) -> f32 {
    out.windows(2)
        .map(|w| (w[1][0] - w[0][0]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn region_start_length_offset_and_gain_are_sample_exact() {
    let c = FRAC_PI_4.cos();
    for block in [1usize, 37, 256, 300, 4096] {
        let p = plan(
            1,
            vec![PlanTrack::default()],
            vec![region(1000, 500, 300, 0.5, 0)],
        );
        let (mut e, mut tx, _) = setup(p);
        tx.send(Command::Play).unwrap();
        let lat = e.latency_samples();
        let out = render(&mut e, 3000 + lat, block);
        for t in 0..3000 {
            let f = out[t + lat];
            if (1000..1500).contains(&t) {
                let s = 300 + t - 1000;
                let (el, er) = (sig(s) * (0.5 * c), -0.5 * sig(s) * (0.5 * c));
                assert!(
                    close(f[0], el),
                    "Block {block}, Frame {t}: {} statt {el}",
                    f[0]
                );
                assert!(
                    close(f[1], er),
                    "Block {block}, Frame {t}: {} statt {er}",
                    f[1]
                );
            } else {
                assert_eq!(f, [0.0, 0.0], "Block {block}, Frame {t} ausserhalb");
            }
        }
    }
}

#[test]
fn region_stops_at_the_end_of_its_source() {
    // Quelle mit 2000 Frames, Offset 1500: nur 500 Frames klingen, der Rest des Bereichs ist still.
    // Ein zweiter Bereich beginnt hinter dem Ende der Quelle und bleibt ganz still.
    let audio = source(2000);
    let p = plan(
        1,
        vec![hard_left()],
        vec![
            region_from(100, 1000, 1500, 1.0, 0, Arc::clone(&audio)),
            region_from(2000, 1000, 5000, 1.0, 0, audio),
        ],
    );
    let (mut e, mut tx, _) = setup(p);
    tx.send(Command::Play).unwrap();
    let lat = e.latency_samples();
    let out = render(&mut e, 4000 + lat, 512);
    for t in 0..4000 {
        let want = if (100..600).contains(&t) {
            sig(1500 + t - 100)
        } else {
            0.0
        };
        assert!(close(out[t + lat][0], want), "Frame {t}");
        assert_eq!(out[t + lat][1], 0.0, "Frame {t} rechts");
    }
}

#[test]
fn overlapping_regions_sum() {
    let p = plan(
        1,
        vec![hard_left()],
        vec![
            region(1500, 1000, 0, 0.25, 0),
            region(1000, 1000, 0, 1.0, 0),
        ],
    );
    let (mut e, mut tx, _) = setup(p);
    tx.send(Command::Play).unwrap();
    let lat = e.latency_samples();
    let out = render(&mut e, 3000 + lat, 333);
    for t in 0..3000 {
        let mut want = 0.0;
        if (1000..2000).contains(&t) {
            want += sig(t - 1000);
        }
        if (1500..2500).contains(&t) {
            want += sig(t - 1500) * 0.25;
        }
        assert!(close(out[t + lat][0], want), "Frame {t}");
    }
}

#[test]
fn mute_and_solo_from_the_plan() {
    // Spur 1 ist solo, Spur 2 solo und stumm, Spur 0 ohne Solo: nur Spur 1 klingt.
    let tracks = vec![
        hard_left(),
        PlanTrack {
            solo: true,
            gain: 0.5,
            ..hard_left()
        },
        PlanTrack {
            solo: true,
            mute: true,
            ..hard_left()
        },
    ];
    let p = plan(
        1,
        tracks,
        vec![
            region(0, 2000, 0, 1.0, 0),
            region(0, 2000, 100, 1.0, 1),
            region(0, 2000, 200, 1.0, 2),
        ],
    );
    let (mut e, mut tx, _) = setup(p);
    tx.send(Command::Play).unwrap();
    let lat = e.latency_samples();
    let out = render(&mut e, 2000, 512);
    for t in FADE..2000 - lat {
        assert!(close(out[t + lat][0], sig(100 + t) * 0.5), "Frame {t}");
    }
}

#[test]
fn seek_jumps_to_the_tick_after_a_short_crossfade() {
    for block in [37usize, 512] {
        let p = plan(1, vec![hard_left()], vec![region(0, 200_000, 0, 1.0, 0)]);
        let (mut e, mut tx, pos) = setup(p);
        tx.send(Command::Play).unwrap();
        let lat = e.latency_samples();
        let mut out = render(&mut e, 4096, block);
        assert_eq!(
            pos.read(),
            SongPosition {
                tick: 4096,
                plan: 1
            }
        );
        tx.send(Command::Seek { tick: 50_000 }).unwrap();
        out.extend(render(&mut e, 4096, block));
        assert_eq!(
            pos.read(),
            SongPosition {
                tick: 54_096,
                plan: 1
            }
        );
        for j in FADE..4096 - lat {
            assert!(
                close(out[j + lat][0], sig(j)),
                "Block {block}, vor dem Seek {j}"
            );
        }
        for j in 4096 + FADE..8192 - lat {
            let want = sig(50_000 + j - 4096);
            assert!(
                close(out[j + lat][0], want),
                "Block {block}, nach dem Seek {j}"
            );
        }
    }
}

#[test]
fn seek_does_not_click() {
    let p = plan(
        1,
        vec![hard_left()],
        vec![region_from(0, 400_000, 0, 1.0, 0, sine(400_000))],
    );
    let (mut e, mut tx, _) = setup(p);
    tx.send(Command::Play).unwrap();
    let mut out = render(&mut e, 1000, 128);
    // Hart geschnitten waere jeder dieser Spruenge bis zu 0.6 gross.
    for tick in [12_345u64, 777, 99_999, 3, 54_321] {
        tx.send(Command::Seek { tick }).unwrap();
        out.extend(render(&mut e, 1000, 128));
    }
    let step = max_step(&out);
    assert!(step < 0.03, "groesster Sprung {step}");
}

#[test]
fn loop_wraps_exactly_at_its_end() {
    for block in [37usize, 512, 4096] {
        let mut p = plan(1, vec![hard_left()], vec![region(0, 200_000, 0, 1.0, 0)]);
        p.loop_range = Some((1000, 5000));
        let (mut e, mut tx, pos) = setup(p);
        tx.send(Command::SetLoop { on: true }).unwrap();
        tx.send(Command::Play).unwrap();
        let lat = e.latency_samples();
        let out = render(&mut e, 6000 + lat, block);
        assert_eq!(
            pos.read().tick,
            1000 + (6000 + lat as u64 - 5000),
            "Block {block}"
        );
        for j in FADE..5000 {
            assert!(
                close(out[j + lat][0], sig(j)),
                "Block {block}, vor der Naht {j}"
            );
        }
        for j in 5000 + FADE..6000 {
            let want = sig(1000 + j - 5000);
            assert!(
                close(out[j + lat][0], want),
                "Block {block}, nach der Naht {j}"
            );
        }
    }
}

#[test]
fn loop_seam_does_not_click() {
    // 4321 Frames sind keine ganze Zahl Perioden von 220 Hz, die Naht trifft eine andere Phase.
    let mut p = plan(
        1,
        vec![hard_left()],
        vec![region_from(0, 400_000, 0, 1.0, 0, sine(400_000))],
    );
    p.loop_range = Some((1000, 5321));
    let (mut e, mut tx, _) = setup(p);
    tx.send(Command::SetLoop { on: true }).unwrap();
    tx.send(Command::Play).unwrap();
    let out = render(&mut e, 20_000, 256);
    let step = max_step(&out);
    assert!(step < 0.03, "groesster Sprung {step}");
}

#[test]
fn loop_off_or_behind_the_end_plays_on() {
    let mut p = plan(1, vec![hard_left()], vec![region(0, 200_000, 0, 1.0, 0)]);
    p.loop_range = Some((1000, 5000));
    let (mut e, mut tx, pos) = setup(p);
    tx.send(Command::Play).unwrap();
    render(&mut e, 6000, 512);
    assert_eq!(pos.read().tick, 6000, "Schleife aus");
    // Eingeschaltet hinter dem Ende: es laeuft weiter, erst ein Ueberqueren springt.
    tx.send(Command::SetLoop { on: true }).unwrap();
    render(&mut e, 1000, 512);
    assert_eq!(pos.read().tick, 7000);
    tx.send(Command::Seek { tick: 4000 }).unwrap();
    render(&mut e, 1500, 512);
    assert_eq!(pos.read().tick, 1500);
}

#[test]
fn plan_swap_mid_playback_crossfades_and_returns_the_old_plan() {
    let a = source(200_000);
    let b = source(200_000);
    let p = plan(
        1,
        vec![hard_left()],
        vec![region_from(0, 200_000, 0, 0.5, 0, Arc::clone(&a))],
    );
    let (mut e, mut tx, pos) = setup(p);
    tx.send(Command::Play).unwrap();
    let lat = e.latency_samples();
    let mut out = render(&mut e, 3000, 256);
    tx.set_plan(plan(
        2,
        vec![hard_left()],
        vec![region_from(0, 200_000, 0, 0.25, 0, Arc::clone(&b))],
    ))
    .unwrap();
    out.extend(render(&mut e, 3000, 256));
    assert_eq!(
        pos.read(),
        SongPosition {
            tick: 6000,
            plan: 2
        }
    );
    for j in FADE..3000 - lat {
        assert!(close(out[j + lat][0], sig(j) * 0.5), "Plan 1, Frame {j}");
    }
    for j in 3000 + FADE..6000 - lat {
        assert!(close(out[j + lat][0], sig(j) * 0.25), "Plan 2, Frame {j}");
    }
    // Der alte Plan kam ueber den Rueckgabe Ring zurueck und wird hier freigegeben.
    tx.reclaim();
    assert_eq!(Arc::strong_count(&a), 1);
    assert_eq!(Arc::strong_count(&b), 2);
}

#[test]
fn plan_swap_with_a_new_tempo_keeps_the_tick() {
    let p = plan(1, vec![hard_left()], vec![region(0, 200_000, 0, 1.0, 0)]);
    let (mut e, mut tx, pos) = setup(p);
    tx.send(Command::Play).unwrap();
    render(&mut e, 4000, 500);
    let mut slow = plan(2, vec![hard_left()], vec![region(0, 200_000, 0, 1.0, 0)]);
    slow.tempo = TempoTable::constant(2.0);
    tx.set_plan(slow).unwrap();
    e.render(&mut []);
    assert_eq!(
        pos.read(),
        SongPosition {
            tick: 4000,
            plan: 2
        }
    );
    render(&mut e, 100, 100);
    assert_eq!(pos.read().tick, 4050);
}

#[test]
fn only_the_newest_plan_is_taken_and_a_full_ring_returns_the_plan() {
    let (mut e, mut tx) = demo_engine(SR as f32);
    let pos = e.position();
    let sources: Vec<_> = (0..PLAN_CAPACITY).map(|_| source(100)).collect();
    for (i, s) in sources.iter().enumerate() {
        let p = plan(
            i as u32 + 1,
            vec![hard_left()],
            vec![region_from(0, 100, 0, 1.0, 0, Arc::clone(s))],
        );
        tx.set_plan(p).unwrap();
    }
    let rejected = tx.set_plan(plan(99, vec![], vec![])).unwrap_err();
    assert_eq!(rejected.id, 99);
    e.render(&mut [0.0; 64]);
    assert_eq!(pos.read().plan, PLAN_CAPACITY as u32);
    tx.reclaim();
    for s in &sources[..PLAN_CAPACITY - 1] {
        assert_eq!(Arc::strong_count(s), 1);
    }
    assert_eq!(Arc::strong_count(&sources[PLAN_CAPACITY - 1]), 2);
}

#[test]
fn many_swaps_while_playing_free_every_old_source() {
    let (mut e, mut tx) = demo_engine(SR as f32);
    tx.send(Command::Play).unwrap();
    let mut sources = Vec::new();
    for i in 0..200u32 {
        let s = source(1000);
        sources.push(Arc::clone(&s));
        tx.set_plan(plan(
            i + 1,
            vec![hard_left()],
            vec![region_from(0, 100_000, 0, 1.0, 0, s)],
        ))
        .unwrap();
        // Bloecke kuerzer als die Ueberblendung: Tausch waehrend eines Tauschs.
        render(&mut e, (i as usize % 3) * 40 + 1, 64);
    }
    render(&mut e, 1000, 256);
    tx.reclaim();
    let (last, old) = sources.split_last().unwrap();
    assert!(old.iter().all(|s| Arc::strong_count(s) == 1));
    assert_eq!(Arc::strong_count(last), 2);
}

#[test]
fn stop_keeps_the_position_and_play_continues() {
    let p = plan(1, vec![hard_left()], vec![region(0, 200_000, 0, 1.0, 0)]);
    let (mut e, mut tx, pos) = setup(p);
    tx.send(Command::Play).unwrap();
    render(&mut e, 3000, 512);
    tx.send(Command::Stop).unwrap();
    let lat = e.latency_samples();
    let out = render(&mut e, 2000, 512);
    assert_eq!(pos.read().tick, 3000);
    // Ausgeblendet, dann still.
    assert!(out[FADE + lat..].iter().all(|f| *f == [0.0, 0.0]));
    tx.send(Command::Play).unwrap();
    let out = render(&mut e, 1000, 512);
    assert_eq!(pos.read().tick, 4000);
    for j in FADE..1000 - lat {
        assert!(close(out[j + lat][0], sig(3000 + j)), "Frame {j}");
    }
}

#[test]
fn a_plan_with_regions_mutes_the_test_pattern() {
    // Der Bereich liegt weit hinten, bis dahin muss es ganz still sein.
    let p = plan(
        1,
        vec![hard_left()],
        vec![region(10_000_000, 100, 0, 1.0, 0)],
    );
    let (mut e, mut tx, _) = setup(p);
    tx.send(Command::Play).unwrap();
    let out = render(&mut e, 20_000, 512);
    assert!(out.iter().all(|f| *f == [0.0, 0.0]));
    // Ein leerer Plan gibt das Muster wieder frei.
    tx.set_plan(plan(2, vec![], vec![])).unwrap();
    let out = render(&mut e, 20_000, 512);
    assert!(out.iter().any(|f| f[0].abs() > 0.1));
}

#[test]
fn an_empty_plan_keeps_the_test_pattern_and_the_golden_hash() {
    // Gleicher Wert wie `render_matches_golden_hash` in engine.rs, dort ohne Plan.
    const GOLDEN: u64 = 0xdd6d_1767_6e0b_c01d;
    let (mut e, mut tx) = demo_engine(44_100.0);
    let pos = e.position();
    tx.set_plan(Box::new(Plan::new(5, 44_100))).unwrap();
    tx.send(Command::Play).unwrap();
    let mut out = vec![0.0f32; 2 * 88200];
    for block in out.chunks_mut(512) {
        e.render(block);
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for s in &out {
        for b in s.to_bits().to_le_bytes() {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    // Der Wert gilt für die Mathe Bibliothek von Linux. `sin` und `exp` runden anderswo in der
    // letzten Stelle anders, das ist nicht hörbar, ändert aber den Hash.
    if cfg!(target_os = "linux") {
        assert_eq!(hash, GOLDEN, "{hash:#018x}");
    }
    // Die Position laeuft trotzdem, im Standardtempo (25 Samples je Tick).
    assert_eq!(
        pos.read(),
        SongPosition {
            tick: 88_200 / 25,
            plan: 5
        }
    );
}

#[test]
fn a_plan_for_another_rate_plays_silence_but_moves_on() {
    let mut p = plan(1, vec![hard_left()], vec![region(0, 200_000, 0, 1.0, 0)]);
    p.sample_rate = 44_100;
    let (mut e, mut tx, pos) = setup(p);
    tx.send(Command::Play).unwrap();
    let out = render(&mut e, 5000, 512);
    assert!(out.iter().all(|f| *f == [0.0, 0.0]));
    assert_eq!(pos.read().tick, 5000);
}

#[test]
fn without_a_plan_seek_is_ignored_and_the_position_is_zero() {
    let (mut e, mut tx) = demo_engine(SR as f32);
    let pos = e.position();
    tx.send(Command::Play).unwrap();
    tx.send(Command::Seek { tick: 1234 }).unwrap();
    tx.send(Command::SetLoop { on: true }).unwrap();
    let out = render(&mut e, 5000, 512);
    assert_eq!(pos.read(), SongPosition::default());
    assert!(out.iter().any(|f| f[0].abs() > 0.1), "Testmuster spielt");
}

// --- Songende: ohne Schleife zurueck an den Anfang (ADR 0019, Nachtrag Songende) ---

#[test]
fn the_song_end_wraps_to_the_start_with_a_crossfade() {
    let f = FADE as f32;
    for block in [1usize, 37, 512, 4096] {
        // Der Bereich reicht ueber das Songende hinaus, damit auch der Schweif hoerbar ist.
        let mut p = plan(1, vec![hard_left()], vec![region(0, 200_000, 0, 1.0, 0)]);
        p.song_end = Some(5000);
        let (mut e, mut tx, pos) = setup(p);
        tx.send(Command::Play).unwrap();
        let lat = e.latency_samples();
        let out = render(&mut e, 6000 + lat, block);
        assert_eq!(pos.read().tick, 6000 + lat as u64 - 5000, "Block {block}");
        for j in FADE..5000 {
            assert!(close(out[j + lat][0], sig(j)), "Block {block}, vor {j}");
        }
        // In der Naht blendet der Strom hinter dem Ende aus und der vom Anfang ein.
        for i in 0..FADE {
            let want = sig(i) * (i + 1) as f32 / f + sig(5000 + i) * (FADE - 1 - i) as f32 / f;
            let got = out[5000 + i + lat][0];
            assert!(
                close(got, want),
                "Block {block}, Naht {i}: {got} statt {want}"
            );
        }
        for j in 5000 + FADE..6000 {
            assert!(
                close(out[j + lat][0], sig(j - 5000)),
                "Block {block}, nach {j}"
            );
        }
    }
}

#[test]
fn the_song_starts_again_at_tick_zero_not_at_the_first_clip() {
    // Erster Clip ab 1000, letzter endet bei 4000: nach dem Ende 1000 Samples Stille, dann
    // wieder der erste Clip, und das immer wieder.
    let mut p = plan(
        1,
        vec![hard_left()],
        vec![region(1000, 1000, 0, 1.0, 0), region(3000, 1000, 0, 1.0, 0)],
    );
    p.song_end = Some(4000);
    let (mut e, mut tx, pos) = setup(p);
    tx.send(Command::Play).unwrap();
    let lat = e.latency_samples();
    let out = render(&mut e, 3 * 4000 + 500 + lat, 256);
    assert_eq!(pos.read().tick, (3 * 4000 + 500 + lat as u64) % 4000);
    for lap in 0..3 {
        let base = lap * 4000 + lat;
        for j in FADE..1000 {
            assert_eq!(out[base + j][0], 0.0, "Runde {lap}, Stille {j}");
        }
        for j in 1000..2000 {
            assert!(close(out[base + j][0], sig(j - 1000)), "Runde {lap}, {j}");
        }
    }
}

#[test]
fn the_song_end_seam_does_not_click() {
    let mut p = plan(
        1,
        vec![hard_left()],
        vec![region_from(0, 400_000, 0, 1.0, 0, sine(400_000))],
    );
    p.song_end = Some(5321);
    let (mut e, mut tx, pos) = setup(p);
    tx.send(Command::Play).unwrap();
    let out = render(&mut e, 20_000, 256);
    assert!(pos.read().tick < 5321);
    let step = max_step(&out);
    assert!(step < 0.03, "groesster Sprung {step}");
}

#[test]
fn with_the_loop_on_the_loop_wins_over_the_song_end() {
    let mut p = plan(1, vec![hard_left()], vec![region(0, 200_000, 0, 1.0, 0)]);
    p.loop_range = Some((1000, 8000));
    p.song_end = Some(5000);
    let (mut e, mut tx, pos) = setup(p);
    tx.send(Command::SetLoop { on: true }).unwrap();
    tx.send(Command::Play).unwrap();
    render(&mut e, 6000, 512);
    assert_eq!(pos.read().tick, 6000, "ueber das Songende hinweg");
    render(&mut e, 3000, 512);
    assert_eq!(pos.read().tick, 1000 + 9000 - 8000, "Schleife springt");
    // Hinter dem Schleifenende mit eingeschalteter Schleife: kein Sprung am Songende.
    tx.send(Command::Seek { tick: 9000 }).unwrap();
    render(&mut e, 1000, 512);
    assert_eq!(pos.read().tick, 10_000);
    // Schleife aus: ab jetzt gilt das Songende, die Position liegt dahinter und springt sofort.
    tx.send(Command::SetLoop { on: false }).unwrap();
    render(&mut e, 700, 512);
    assert_eq!(pos.read().tick, 700);
    render(&mut e, 4800, 512);
    assert_eq!(pos.read().tick, 500, "Songende ohne Schleife");
}

#[test]
fn a_seek_behind_the_song_end_wraps_at_once_while_playing() {
    let mut p = plan(1, vec![hard_left()], vec![region(0, 5000, 0, 1.0, 0)]);
    p.song_end = Some(5000);
    let (mut e, mut tx, pos) = setup(p);
    tx.send(Command::Play).unwrap();
    render(&mut e, 1000, 512);
    tx.send(Command::Seek { tick: 7000 }).unwrap();
    render(&mut e, 300, 100);
    assert_eq!(pos.read().tick, 300);
    // Im Stillstand bleibt ein Seek dahinter stehen, Play beginnt dann am Anfang.
    tx.send(Command::Stop).unwrap();
    render(&mut e, 256, 256);
    tx.send(Command::Seek { tick: 9000 }).unwrap();
    render(&mut e, 256, 256);
    assert_eq!(pos.read().tick, 9000);
    tx.send(Command::Play).unwrap();
    render(&mut e, 200, 100);
    assert_eq!(pos.read().tick, 200);
}

#[test]
fn a_plan_without_song_end_runs_on() {
    let p = plan(1, vec![hard_left()], vec![region(0, 5000, 0, 1.0, 0)]);
    assert_eq!(p.song_end, None);
    let (mut e, mut tx, pos) = setup(p);
    tx.send(Command::Play).unwrap();
    render(&mut e, 12_000, 512);
    assert_eq!(pos.read().tick, 12_000);
}

#[test]
fn a_shorter_plan_behind_the_position_wraps_at_once_and_fades_out_the_old_one() {
    let f = FADE as f32;
    let a = source(200_000);
    let b = source(200_000);
    let mut p = plan(
        1,
        vec![hard_left()],
        vec![region_from(0, 200_000, 0, 0.5, 0, Arc::clone(&a))],
    );
    p.song_end = Some(10_000);
    let (mut e, mut tx, pos) = setup(p);
    tx.send(Command::Play).unwrap();
    let lat = e.latency_samples();
    let mut out = render(&mut e, 4000, 250);
    let mut short = plan(
        2,
        vec![hard_left()],
        vec![region_from(0, 200_000, 0, 0.25, 0, Arc::clone(&b))],
    );
    short.song_end = Some(2000);
    tx.set_plan(short).unwrap();
    out.extend(render(&mut e, 250, 250));
    assert_eq!(pos.read(), SongPosition { tick: 250, plan: 2 });
    out.extend(render(&mut e, 1000 + lat, 250));
    // Der alte Plan laeuft als Schweif an seiner Stelle aus, der neue blendet ab 0 ein.
    for i in 0..FADE {
        let want =
            0.5 * sig(4000 + i) * (FADE - 1 - i) as f32 / f + 0.25 * sig(i) * (i + 1) as f32 / f;
        let got = out[4000 + i + lat][0];
        assert!(close(got, want), "Naht {i}: {got} statt {want}");
    }
    for j in FADE..1000 {
        assert!(close(out[4000 + j + lat][0], 0.25 * sig(j)), "Plan 2, {j}");
    }
    tx.reclaim();
    assert_eq!(Arc::strong_count(&a), 1, "alter Plan zurueckgegeben");

    // Mit Sinus: kein Knacken beim Tausch hinter das neue Songende.
    let mut p = plan(
        1,
        vec![hard_left()],
        vec![region_from(0, 400_000, 0, 1.0, 0, sine(400_000))],
    );
    p.song_end = Some(10_000);
    let (mut e, mut tx, pos) = setup(p);
    tx.send(Command::Play).unwrap();
    let mut out = render(&mut e, 4321, 256);
    let mut short = plan(
        2,
        vec![hard_left()],
        vec![region_from(0, 400_000, 0, 1.0, 0, sine(400_000))],
    );
    short.song_end = Some(2000);
    tx.set_plan(short).unwrap();
    out.extend(render(&mut e, 256, 256));
    assert!(pos.read().tick < 2000);
    out.extend(render(&mut e, 5000, 256));
    let step = max_step(&out);
    assert!(step < 0.03, "groesster Sprung {step}");
}

#[test]
fn a_song_end_shorter_than_the_crossfade_is_ignored() {
    // Ein Songende unter der Ueberblendung liesse den Strom in winzigen Stuecken kaum hoerbar
    // haengen. Es wirkt nicht, die Position laeuft weiter. Ab der Ueberblendung gilt es.
    let mut p = plan(1, vec![hard_left()], vec![region(0, 30, 0, 1.0, 0)]);
    p.song_end = Some(PLAN_FADE_FRAMES as u64 - 1);
    let (mut e, mut tx, pos) = setup(p);
    tx.send(Command::Play).unwrap();
    render(&mut e, 1000, 256);
    assert_eq!(pos.read().tick, 1000);

    let mut p = plan(1, vec![hard_left()], vec![region(0, 30, 0, 1.0, 0)]);
    p.song_end = Some(PLAN_FADE_FRAMES as u64);
    let (mut e, mut tx, pos) = setup(p);
    tx.send(Command::Play).unwrap();
    render(&mut e, 1000, 256);
    assert_eq!(pos.read().tick, 1000 % PLAN_FADE_FRAMES as u64);
}
