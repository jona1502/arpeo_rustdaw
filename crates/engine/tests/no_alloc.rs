//! `render` darf im Audio Thread nicht allokieren. Ein zaehlender Allokator prueft das.
//!
//! Gezaehlt wird je Thread: der Testrahmen allokiert in seinen eigenen Threads (Threads starten,
//! Ergebnisse ausgeben), waehrend ein Test misst. Ein globaler Zaehler sah das als Allokation
//! des Tests.

mod note_probe;
mod switched;

use rustdaw_engine::{Command, demo_engine};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Mutex;

struct Counting;

thread_local! {
    /// Allokationen dieses Threads.
    static ALLOCS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Freigaben dieses Threads. Der Audio Thread darf auch nichts freigeben (Plaene, Quellen).
    static FREES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Solange gesetzt, zaehlt der Allokator nicht: die Sendeseite (Oberflaeche) darf allokieren,
    /// sie baut die Effekt Instanzen. Gemessen wird nur, was `render` tut.
    static UNMEASURED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Fuehrt `f` aus, ohne dass die Allokationen zaehlen (Sendeseite).
fn unmeasured<T>(f: impl FnOnce() -> T) -> T {
    UNMEASURED.with(|u| u.set(true));
    let out = f();
    UNMEASURED.with(|u| u.set(false));
    out
}

fn count() {
    if !UNMEASURED.with(std::cell::Cell::get) {
        ALLOCS.with(|a| a.set(a.get() + 1));
    }
}

fn count_free() {
    if !UNMEASURED.with(std::cell::Cell::get) {
        FREES.with(|a| a.set(a.get() + 1));
    }
}

/// Bisherige Freigaben des aufrufenden Threads.
fn frees() -> usize {
    FREES.with(std::cell::Cell::get)
}

/// Bisherige Allokationen des aufrufenden Threads.
fn allocs() -> usize {
    ALLOCS.with(std::cell::Cell::get)
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count_free();
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static A: Counting = Counting;

/// Die Tests laufen nacheinander, damit ein Lauf nicht von der Last der anderen abhaengt.
static SERIAL: Mutex<()> = Mutex::new(());

#[test]
fn render_with_commands_does_not_allocate() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    let mut buf = vec![0.0f32; 2 * 512];
    // Warmlauf, falls beim ersten Aufruf etwas lazy angelegt wird.
    engine.render(&mut buf);

    tx.send(Command::Play).unwrap();
    tx.send(Command::SetBpm(140.0)).unwrap();
    tx.send(Command::ToggleStep { track: 0, step: 1 }).unwrap();
    let before = allocs();
    for _ in 0..200 {
        engine.render(&mut buf);
    }
    assert_eq!(allocs(), before);
}

#[test]
fn render_with_firing_steps_does_not_allocate() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // Alle Steps aktiv, schnelles Tempo, Blockgroessen unter und ueber dem internen Stueck.
    let (mut engine, mut tx) = demo_engine(48_000.0);
    tx.send(Command::SetBpm(400.0)).unwrap();
    for track in 0..3 {
        for step in 0..16 {
            tx.send(Command::SetStep {
                track,
                step,
                on: true,
            })
            .unwrap();
        }
    }
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let before = allocs();
    for _ in 0..400 {
        engine.render(&mut small);
        engine.render(&mut large);
    }
    assert_eq!(allocs(), before);
}

#[test]
fn render_with_swing_does_not_allocate() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // Alle Steps aktiv, volles Swing, langsames und schnelles Tempo, Versatz ueber Stuecke hinweg.
    let (mut engine, mut tx) = demo_engine(48_000.0);
    tx.send(Command::SetSwing(1.0)).unwrap();
    for track in 0..3 {
        for step in 0..16 {
            tx.send(Command::SetStep {
                track,
                step,
                on: true,
            })
            .unwrap();
        }
    }
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let before = allocs();
    for i in 0..400 {
        if i == 200 {
            tx.send(Command::SetBpm(30.0)).unwrap();
        }
        engine.render(&mut small);
        engine.render(&mut large);
    }
    assert_eq!(allocs(), before);
}

#[test]
fn render_with_inserts_and_kind_switches_does_not_allocate() {
    use rustdaw_engine::{InsertKind, InsertTarget};
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    tx.send(Command::SetBpm(400.0)).unwrap();
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let kinds = [
        Some(InsertKind::Eq),
        Some(InsertKind::Delay),
        Some(InsertKind::Reverb),
        Some(InsertKind::Limiter),
        None,
    ];
    let before = allocs();
    for i in 0..200usize {
        // Alle Ketten und alle Arten durchschalten, mit Parametern, Bypass und Master.
        for target in [
            InsertTarget::Track(0),
            InsertTarget::Track(1),
            InsertTarget::Track(2),
            InsertTarget::Master,
        ] {
            let slot = i % 4;
            unmeasured(|| {
                tx.send(Command::SetInsertKind {
                    target,
                    slot,
                    kind: kinds[(i + slot) % kinds.len()],
                })
            })
            .unwrap();
            unmeasured(|| {
                tx.send(Command::SetInsertParam {
                    target,
                    slot,
                    param: (i % 7) as u8,
                    value: (i % 5) as f32 * 0.2,
                })
            })
            .unwrap();
            unmeasured(|| {
                tx.send(Command::SetInsertBypass {
                    target,
                    slot: (i + 1) % 4,
                    bypass: i % 3 == 0,
                })
            })
            .unwrap();
        }
        engine.render(&mut small);
        engine.render(&mut large);
    }
    assert_eq!(allocs(), before);
}

#[test]
fn render_with_sidechain_and_all_kinds_does_not_allocate() {
    use rustdaw_engine::{InsertKind, InsertTarget};
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    tx.send(Command::SetBpm(400.0)).unwrap();
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let kinds = [
        Some(InsertKind::Compressor),
        Some(InsertKind::Chorus),
        Some(InsertKind::Flanger),
        Some(InsertKind::Phaser),
        Some(InsertKind::Saturation),
        Some(InsertKind::Bitcrusher),
        Some(InsertKind::Gate),
        Some(InsertKind::DeEsser),
        Some(InsertKind::Denoise),
        Some(InsertKind::Eq),
        Some(InsertKind::Delay),
        Some(InsertKind::Reverb),
        Some(InsertKind::Limiter),
        None,
    ];
    let mut measured = 0;
    for i in 0..220usize {
        for target in [
            InsertTarget::Track(0),
            InsertTarget::Track(1),
            InsertTarget::Track(2),
            InsertTarget::Master,
        ] {
            let slot = i % 4;
            unmeasured(|| {
                tx.send(Command::SetInsertKind {
                    target,
                    slot,
                    kind: kinds[(i + slot) % kinds.len()],
                })
                .unwrap();
                tx.send(Command::SetInsertSidechain {
                    target,
                    slot,
                    source: Some(i % 3),
                })
                .unwrap();
                tx.send(Command::SetInsertParam {
                    target,
                    slot,
                    param: (i % 12) as u8,
                    value: (i % 7) as f32 * 0.3,
                })
                .unwrap();
            });
        }
        let before = allocs();
        engine.render(&mut small);
        engine.render(&mut large);
        measured += allocs() - before;
    }
    assert_eq!(measured, 0);
}

#[test]
fn studio_effects_do_not_allocate() {
    use rustdaw_dsp::rack::RackKind;
    use rustdaw_engine::{InsertChain, InsertFx, InsertKind};
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for &kind in RackKind::ALL {
        let mut chain = InsertChain::new(48_000.0);
        chain.install(0, Box::new(InsertFx::new(InsertKind::Rack(kind), 48_000.0)));
        let mut left: Vec<f32> = (0..24_000)
            .map(|i| ((i % 109) as f32 / 54.5 - 1.0) * 0.5)
            .collect();
        let mut right = left.clone();
        let count = InsertKind::Rack(kind).param_count();
        let before = allocs();
        for (i, (l, r)) in left.chunks_mut(512).zip(right.chunks_mut(512)).enumerate() {
            let p = i % kind.params().len();
            let range = kind.params()[p];
            let value = range.min + (range.max - range.min) * (i % 5) as f32 / 4.0;
            chain.set_param(0, (p as u8).min(count), value);
            chain.set_bypass(0, i % 17 == 16);
            chain.process(l, r);
        }
        chain.reset_light();
        chain.reset_buffers();
        assert_eq!(allocs(), before, "{kind:?}");
    }
}

#[test]
fn graph_process_does_not_allocate() {
    use rustdaw_engine::graph::{Edge, Graph, GraphProcessor, Node, Ports, Sidechain};

    /// Saegezahn als Quelle.
    struct Saw(f32);
    impl Node for Saw {
        fn process(&mut self, l: &mut [f32], r: &mut [f32], _: Option<Sidechain<'_>>) {
            for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                self.0 = (self.0 + 0.01) % 1.0;
                *a = self.0;
                *b = -self.0;
            }
        }
    }
    /// Halbiert, mit Schluessel zusaetzlich mal Schluessel.
    struct Duck;
    impl Node for Duck {
        fn process(&mut self, l: &mut [f32], r: &mut [f32], sc: Option<Sidechain<'_>>) {
            l.iter_mut().chain(r.iter_mut()).for_each(|x| *x *= 0.5);
            if let Some(sc) = sc {
                l.iter_mut().zip(sc.left).for_each(|(x, k)| *x *= k);
                r.iter_mut().zip(sc.right).for_each(|(x, k)| *x *= k);
            }
        }
    }

    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // Bauen und Uebersetzen gehoert auf die Seite ausserhalb des Audio Threads.
    let mut p = unmeasured(|| {
        let mut g = Graph::new();
        let kick = g.add_node(Ports::SOURCE).unwrap();
        let pad = g.add_node(Ports::SOURCE).unwrap();
        let mix = g.add_node(Ports::EFFECT).unwrap();
        let mut prev = pad;
        for _ in 0..6 {
            let fx = g.add_node(Ports::KEYED).unwrap();
            g.add_edge(Edge::main(prev, fx)).unwrap();
            g.add_edge(Edge::sidechain(kick, fx)).unwrap();
            prev = fx;
        }
        g.add_edge(Edge::main(prev, mix)).unwrap();
        g.add_edge(Edge::main(kick, mix)).unwrap();
        g.set_output(mix).unwrap();
        let schedule = g.compile(128).unwrap();
        GraphProcessor::new(schedule, |id| -> Box<dyn Node> {
            if id == kick || id == pad {
                Box::new(Saw(0.0))
            } else {
                Box::new(Duck)
            }
        })
    });
    let mut small = (vec![0.0f32; 37], vec![0.0f32; 37]);
    let mut large = (vec![0.0f32; 1500], vec![0.0f32; 1500]);
    let mut uneven = (vec![0.0f32; 64], vec![0.0f32; 100]);
    p.process(&mut small.0, &mut small.1);
    let before = allocs();
    for _ in 0..400 {
        p.process(&mut small.0, &mut small.1);
        p.process(&mut large.0, &mut large.1);
        p.process(&mut uneven.0, &mut uneven.1);
    }
    assert_eq!(allocs(), before);
    assert!(large.0.iter().all(|x| x.is_finite()));
    assert!(large.0.iter().any(|&x| x != 0.0));
}

#[test]
fn render_with_metering_does_not_allocate() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // Laut genug fuer Clip auf den Spuren, alle Steps aktiv, Blockgroessen unter und ueber dem
    // internen Stueck. Gelesen wird zwischen den Bloecken wie vom Poll der Oberflaeche.
    let (mut engine, mut tx) = demo_engine(48_000.0);
    let meters = engine.meters();
    tx.send(Command::SetBpm(400.0)).unwrap();
    tx.send(Command::SetMaster(1.5)).unwrap();
    for track in 0..3 {
        tx.send(Command::SetGain { track, gain: 2.0 }).unwrap();
        for step in 0..16 {
            tx.send(Command::SetStep {
                track,
                step,
                on: true,
            })
            .unwrap();
        }
    }
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let before = allocs();
    let mut seen = 0.0f32;
    for i in 0..400 {
        engine.render(&mut small);
        engine.render(&mut large);
        if i % 3 == 0 {
            for t in 0..meters.track_count() {
                seen = seen.max(meters.take_track(t).map_or(0.0, |r| r.peak_l));
            }
            seen = seen.max(meters.take_master().rms_l);
        }
    }
    assert_eq!(allocs(), before);
    std::hint::black_box(seen);
}

#[test]
fn render_with_fader_ramps_and_bypass_fades_does_not_allocate() {
    use rustdaw_engine::{InsertKind, InsertTarget};
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // Gain, Pan, Mute und Master aendern sich staendig, auch mitten in laufenden Rampen, und
    // Bypass Ueberblendungen laufen ueber Bloecke unter und ueber dem internen Stueck.
    let (mut engine, mut tx) = demo_engine(48_000.0);
    tx.send(Command::SetBpm(400.0)).unwrap();
    for target in [InsertTarget::Track(0), InsertTarget::Master] {
        unmeasured(|| {
            tx.send(Command::SetInsertKind {
                target,
                slot: 0,
                kind: Some(InsertKind::Delay),
            })
        })
        .unwrap();
    }
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let before = allocs();
    for i in 0..400usize {
        let track = i % 3;
        let x = (i % 7) as f32 / 6.0;
        tx.send(Command::SetGain {
            track,
            gain: 2.0 * x,
        })
        .unwrap();
        tx.send(Command::SetPan {
            track,
            pan: 2.0 * x - 1.0,
        })
        .unwrap();
        tx.send(Command::SetMute {
            track,
            mute: i % 5 == 0,
        })
        .unwrap();
        tx.send(Command::SetMaster(1.5 * x)).unwrap();
        for target in [InsertTarget::Track(0), InsertTarget::Master] {
            tx.send(Command::SetInsertBypass {
                target,
                slot: 0,
                bypass: i % 4 < 2,
            })
            .unwrap();
        }
        engine.render(&mut small);
        engine.render(&mut large);
    }
    assert_eq!(allocs(), before);
}

/// Plan mit einem Bereich je Spur ueber die ganze Laenge, Schleife ueber `loop_range`.
fn song_plan(id: u32, len: usize) -> Box<rustdaw_engine::Plan> {
    use rustdaw_engine::{
        AudioRegion, ClipAudio, FadeShape, Plan, PlanTrack, RegionFade, TempoTable,
    };
    use std::sync::Arc;
    let audio = Arc::new(ClipAudio::new(
        (0..len).map(|i| (i % 100) as f32 * 0.002).collect(),
        (0..len).map(|i| (i % 77) as f32 * 0.002).collect(),
    ));
    let mut p = Plan::new(id, 48_000);
    p.tempo = TempoTable::from_bpm(48_000, 960, &[(0, 120.0), (1920, 90.0)]);
    p.tracks = vec![PlanTrack::default(); 3];
    p.regions = (0..12)
        .map(|i| AudioRegion {
            stream_slot: None,
            fade: RegionFade {
                in_len: 500,
                out_len: 700,
                out_from: 19_300,
                shape: if i % 2 == 0 {
                    FadeShape::Linear
                } else {
                    FadeShape::EqualPower
                },
            },
            start_sample: i as u64 * 3000,
            len_samples: 20_000,
            source_offset_samples: i as u64 * 17,
            gain: 0.3,
            track: i % 3,
            audio: Arc::clone(&audio),
        })
        .collect();
    p.loop_range = Some((2000, 9000));
    Box::new(p)
}

#[test]
fn render_with_plan_seek_loop_and_swaps_neither_allocates_nor_frees() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    let pos = engine.position();
    unmeasured(|| tx.set_plan(song_plan(1, 30_000))).unwrap();
    tx.send(Command::SetLoop { on: true }).unwrap();
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let mut allocated = 0;
    let mut freed = 0;
    let mut seen = 0;
    for i in 0..400u32 {
        // Plan Tausch (der alte kommt ueber den Rueckgabe Ring), Seek, Schleife an und aus,
        // Stop und Play, auch mitten in laufenden Ueberblendungen.
        unmeasured(|| {
            if i % 7 == 0 {
                tx.set_plan(song_plan(i + 2, 30_000)).unwrap();
            }
            if i % 5 == 0 {
                tx.send(Command::Seek {
                    tick: u64::from(i * 131 % 3000),
                })
                .unwrap();
            }
            if i % 11 == 0 {
                tx.send(Command::SetLoop { on: i % 22 == 0 }).unwrap();
            }
            if i % 13 == 0 {
                tx.send(Command::Stop).unwrap();
            }
            if i % 13 == 2 {
                tx.send(Command::Play).unwrap();
            }
        });
        let (a, f) = (allocs(), frees());
        engine.render(&mut small);
        engine.render(&mut large);
        seen ^= pos.read().tick;
        allocated += allocs() - a;
        freed += frees() - f;
    }
    assert_eq!(allocated, 0);
    assert_eq!(freed, 0);
    std::hint::black_box(seen);
    unmeasured(|| tx.reclaim());
}

/// `song_plan` mit Lanes fuer Pegel und Pan aller Spuren (Hold, Kurven, Bend), dazu eine Lane auf
/// eine Spur ohne Bus und je eine ohne Punkte.
fn lane_plan(id: u32) -> Box<rustdaw_engine::Plan> {
    use rustdaw_engine::{PLAN_MIX_TRACKS, PlanLane, PlanPoint, PlanTarget, PlanTrack};
    use rustdaw_model::PointCurve;
    let mut p = song_plan(id, 30_000);
    p.tracks = vec![PlanTrack::default(); PLAN_MIX_TRACKS + 2];
    let curves = [
        PointCurve::Hold,
        PointCurve::Linear,
        PointCurve::EaseIn,
        PointCurve::EaseOut,
        PointCurve::SCurve,
        PointCurve::Bend(0.7),
        PointCurve::Bend(-0.9),
    ];
    for track in [0usize, 1, 2, PLAN_MIX_TRACKS + 1] {
        for (k, target) in [PlanTarget::TrackVolume(track), PlanTarget::TrackPan(track)]
            .into_iter()
            .enumerate()
        {
            let points: Vec<PlanPoint> = (0..24)
                .map(|n| PlanPoint {
                    sample: n * 1300 + (track as u64) * 7,
                    value: if k == 0 {
                        -20.0 + (n % 5) as f32 * 8.0
                    } else {
                        (n % 3) as f32 - 1.0
                    },
                    curve: curves[(n as usize + track) % curves.len()],
                })
                .collect();
            p.lanes.push(PlanLane {
                id: (track * 2 + k) as u32,
                target,
                points: points.into_boxed_slice(),
                scale: None,
            });
        }
    }
    p.lanes.push(PlanLane {
        id: 99,
        target: PlanTarget::TrackPan(5),
        points: Box::new([]),
        scale: None,
    });
    add_target_lanes(&mut p);
    p
}

/// Lanes fuer Mute (Stufen), Sends, Master Lautstaerke und Insert Parameter (Spur und Master),
/// dazu Stufen (`Hold`) in Send und Master. Spur 0 hat die Insert Kette 0 und einen Send auf
/// Spur 3, Spur 1 einen auf Spur 3 ohne Lane, Spur 2 einen freien Platz mit Lane.
fn add_target_lanes(p: &mut rustdaw_engine::Plan) {
    use rustdaw_engine::{InsertKind, ParamScale, PlanLane, PlanPoint, PlanSend, PlanTarget};
    use rustdaw_model::{ParamDescriptor, ParamId, PointCurve};
    use std::sync::Arc;
    p.tracks[0].inserts = Some(0);
    for (t, track) in p.tracks.iter_mut().enumerate().take(2) {
        track.sends[0] = Some(PlanSend {
            target: 3,
            level: 0.5,
            pre_fader: t == 1,
            pan: 0.0,
        });
    }
    let scale = || {
        let d = ParamDescriptor::new(ParamId(0), "Ceiling", -60.0, 0.0, 0.0).unwrap();
        Some(ParamScale::new(Arc::new(d), 0.0))
    };
    let curves = [PointCurve::Hold, PointCurve::Linear, PointCurve::SCurve];
    let mut id = 200;
    let mut add = |target: PlanTarget, scale: Option<ParamScale>, lo: f32, hi: f32, hold: bool| {
        let points: Vec<PlanPoint> = (0..30u64)
            .map(|n| PlanPoint {
                sample: n * 1000 + 11 * (id as u64 % 7),
                value: if n % 2 == 0 { lo } else { hi },
                curve: if hold {
                    PointCurve::Hold
                } else {
                    curves[n as usize % curves.len()]
                },
            })
            .collect();
        p.lanes.push(PlanLane {
            id,
            target,
            points: points.into_boxed_slice(),
            scale,
        });
        id += 1;
    };
    // Mute: jeder Punkt ist eine Stufe, auch auf Spuren, die ein Pegel Lane fuehrt.
    for t in [0usize, 1, 2, 3] {
        add(PlanTarget::TrackMute(t), None, 0.0, 1.0, true);
    }
    for (track, slot) in [(0usize, 0u8), (1, 0), (2, 0), (0, 3)] {
        add(
            PlanTarget::Send { track, slot },
            None,
            -40.0,
            0.0,
            track == 1,
        );
    }
    add(PlanTarget::MasterVolume, None, -30.0, 3.0, false);
    let limiter = |track: Option<usize>| match track {
        Some(track) => PlanTarget::Insert {
            track,
            slot: 0,
            param: 0,
            kind: InsertKind::Limiter,
        },
        None => PlanTarget::MasterInsert {
            slot: 1,
            param: 0,
            kind: InsertKind::Limiter,
        },
    };
    add(limiter(Some(0)), scale(), 0.2, 1.0, false);
    add(limiter(None), scale(), 0.4, 1.0, true);
    // Eine Insert Lane auf einen Platz ohne diese Art und eine auf eine Spur ohne Kette.
    add(
        PlanTarget::Insert {
            track: 0,
            slot: 5,
            param: 1,
            kind: InsertKind::Reverb,
        },
        scale(),
        0.0,
        1.0,
        false,
    );
    add(
        PlanTarget::Insert {
            track: 2,
            slot: 0,
            param: 0,
            kind: InsertKind::Limiter,
        },
        scale(),
        0.0,
        1.0,
        false,
    );
}

/// Baut die Effekte, auf die `add_target_lanes` zielt (Sendeseite, allokiert).
fn install_lane_effects(tx: &mut rustdaw_engine::CommandSender) {
    use rustdaw_engine::{InsertKind, InsertTarget};
    for (target, slot) in [(InsertTarget::Plan(0), 0), (InsertTarget::Master, 1)] {
        tx.send(Command::SetInsertKind {
            target,
            slot,
            kind: Some(InsertKind::Limiter),
        })
        .unwrap();
    }
}

#[test]
fn render_with_lanes_seek_loop_and_swaps_neither_allocates_nor_frees() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    unmeasured(|| tx.set_plan(lane_plan(1))).unwrap();
    unmeasured(|| install_lane_effects(&mut tx));
    tx.send(Command::SetLoop { on: true }).unwrap();
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let mut allocated = 0;
    let mut freed = 0;
    let mut sum = 0.0f32;
    for i in 0..400u32 {
        // Plan Tausch, Seek (Cursor springt), Schleife an und aus, Stop und Play, Befehle an die
        // Ketten (die Lane sendet ihre Werte danach neu).
        unmeasured(|| {
            if i % 9 == 0 {
                for target in [
                    rustdaw_engine::InsertTarget::Plan(0),
                    rustdaw_engine::InsertTarget::Master,
                ] {
                    tx.send(Command::SetInsertParam {
                        target,
                        slot: if matches!(target, rustdaw_engine::InsertTarget::Master) {
                            1
                        } else {
                            0
                        },
                        param: 0,
                        value: -10.0,
                    })
                    .unwrap();
                }
            }
            // Override (ADR 0040, Schritt 4): an, aus und Rueckgleiten ueber Plan Tausch, Seek und
            // Stop hinweg, auf Lanes aller Ziele (Kennungen aus `lane_plan`), dazu Live Werte.
            let lane = if i % 2 == 0 { i % 6 } else { 200 + i % 40 };
            tx.send(Command::SetLaneOverride {
                lane,
                on: i % 3 != 0,
            })
            .unwrap();
            tx.send(Command::SetLaneOverride {
                lane: 200 + (i * 7) % 40,
                on: i % 4 == 0,
            })
            .unwrap();
            tx.send(Command::SetMasterLive(0.1 + (i % 7) as f32 * 0.3))
                .unwrap();
            if i % 4 == 1 {
                tx.send(Command::SetPlanTrack {
                    track: (i % 3) as usize,
                    value: rustdaw_engine::PlanTrackValue::Gain(0.3 + (i % 5) as f32 * 0.2),
                })
                .unwrap();
            }
            // Alle Plaetze der Tabelle fuellen und ein Ueberzaehliger, dann wieder leeren.
            if i == 50 || i == 150 {
                for k in 0..300u32 {
                    tx.send(Command::SetLaneOverride {
                        lane: 1_000 + k,
                        on: i == 50,
                    })
                    .unwrap();
                }
            }
            if i % 7 == 0 {
                tx.set_plan(lane_plan(i + 2)).unwrap();
            }
            if i % 5 == 0 {
                tx.send(Command::Seek {
                    tick: u64::from(i * 1311 % 30_000),
                })
                .unwrap();
            }
            if i % 11 == 0 {
                tx.send(Command::SetLoop { on: i % 22 == 0 }).unwrap();
            }
            if i % 13 == 0 {
                tx.send(Command::Stop).unwrap();
            }
            if i % 13 == 2 {
                tx.send(Command::Play).unwrap();
            }
        });
        let (a, f) = (allocs(), frees());
        engine.render(&mut small);
        engine.render(&mut large);
        allocated += allocs() - a;
        freed += frees() - f;
        sum += large.iter().map(|x| x.abs()).sum::<f32>();
    }
    assert_eq!(allocated, 0);
    assert_eq!(freed, 0);
    assert!(sum > 0.0 && sum.is_finite(), "es klingt: {sum}");
    unmeasured(|| tx.reclaim());
}

#[test]
fn render_with_song_end_wraps_neither_allocates_nor_frees() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    let pos = engine.position();
    // Kurze Songs, damit viele Spruenge an den Anfang in die Messung fallen. Bei 120 BPM sind
    // 25 Samples ein Tick: Songenden bei 4100, 3100 und 2100 Samples liegen bei 164, 124 und
    // 84 Ticks, die Schleife (2000, 9000) bei 80 bis 360 Ticks.
    const LOOP_END_TICK: u64 = 360;
    let end_samples = |i: u32| 4100 - u64::from(i % 3) * 1000;
    let with_end = |id: u32| {
        let mut p = song_plan(id, 30_000);
        p.song_end = Some(end_samples(id));
        p
    };
    unmeasured(|| tx.set_plan(with_end(1))).unwrap();
    let mut end_tick = end_samples(1).div_ceil(25);
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let mut allocated = 0;
    let mut freed = 0;
    let mut loop_on = false;
    let mut checked = 0;
    for i in 0..400u32 {
        // Spruenge am Songende, auch mitten in Ueberblendungen, Seeks hinter das Ende, Schleife
        // an und aus, Plan Tausch, Stop und Play.
        unmeasured(|| {
            if i % 7 == 0 {
                // Tausch auf laengere und kuerzere Songs, auch hinter die laufende Position.
                tx.set_plan(with_end(i + 2)).unwrap();
                end_tick = end_samples(i + 2).div_ceil(25);
            }
            if i % 5 == 0 {
                // Auch hinter das Songende, aber nie hinter das Schleifenende.
                tx.send(Command::Seek {
                    tick: u64::from(i * 37 % 350),
                })
                .unwrap();
            }
            if i % 11 == 0 {
                loop_on = i % 22 == 0;
                tx.send(Command::SetLoop { on: loop_on }).unwrap();
            }
            if i % 13 == 0 {
                tx.send(Command::Stop).unwrap();
            }
            if i % 13 == 2 {
                tx.send(Command::Play).unwrap();
            }
        });
        let (a, f) = (allocs(), frees());
        engine.render(&mut small);
        engine.render(&mut large);
        allocated += allocs() - a;
        freed += frees() - f;
        let tick = pos.read().tick;
        if loop_on {
            // Die Schleife hat Vorrang: die Position bleibt vor ihrem Ende, auch ueber das
            // Songende hinweg.
            assert!(tick < LOOP_END_TICK, "Runde {i}: Tick {tick} mit Schleife");
            checked += 1;
        } else if i % 13 >= 2 {
            // Ohne Schleife bleibt die laufende Wiedergabe immer vor dem Songende.
            assert!(tick < end_tick, "Runde {i}: Tick {tick}, Ende {end_tick}");
            checked += 1;
        }
    }
    assert_eq!(allocated, 0);
    assert_eq!(freed, 0);
    assert!(checked > 300, "nur {checked} Pruefungen");
    unmeasured(|| tx.reclaim());
}

#[test]
fn plan_swaps_and_seeks_mid_fade_neither_allocate_nor_free() {
    use rustdaw_engine::PLAN_FADE_FRAMES;
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // Bloecke kuerzer als die Ueberblendung, damit Tausch und Seek mitten in einer laufenden
    // Ueberblendung ankommen. So laufen in `begin_fade` beide Zweige mit Schweif Plan (der
    // laufende Strom ist lauter, der alte Schweif ist lauter) und in `take_plans` der Zweig, der
    // mehrere Plaene in einem Block verwirft.
    const SHORT: usize = 10;
    const LATE: usize = 60;
    const { assert!(SHORT < LATE && LATE < PLAN_FADE_FRAMES as usize) };
    let (mut engine, mut tx) = demo_engine(48_000.0);
    let pos = engine.position();
    unmeasured(|| tx.set_plan(song_plan(1, 30_000))).unwrap();
    tx.send(Command::Play).unwrap();
    let mut short = vec![0.0f32; 2 * SHORT];
    let mut late = vec![0.0f32; 2 * LATE];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut large);
    let mut allocated = 0;
    let mut freed = 0;
    let mut seen = 0;
    let mut id = 2;
    let mut next_plan = || {
        id += 1;
        song_plan(id, 30_000)
    };
    let mut measure = |engine: &mut rustdaw_engine::Engine, buf: &mut [f32]| {
        let (a, f) = (allocs(), frees());
        engine.render(buf);
        allocated += allocs() - a;
        freed += frees() - f;
    };
    for i in 0..200u64 {
        // Tausch im eingeschwungenen Zustand, dann ein kurzer Block: die Ueberblendung laeuft.
        unmeasured(|| tx.set_plan(next_plan())).unwrap();
        measure(&mut engine, &mut short);
        // Der alte Schweif ist lauter: der neue Tausch geht ungespielt zurueck, der Seek
        // startet die Ueberblendung neu.
        unmeasured(|| {
            tx.set_plan(next_plan()).unwrap();
            tx.send(Command::Seek {
                tick: i * 97 % 3000,
            })
            .unwrap();
        });
        measure(&mut engine, &mut short);
        // Tausch, dann fast bis zum Ende der Ueberblendung: der laufende Strom ist lauter und
        // loest den alten Schweif samt Plan ab. Zwei Plaene im selben Block.
        unmeasured(|| tx.set_plan(next_plan())).unwrap();
        measure(&mut engine, &mut late);
        unmeasured(|| {
            tx.set_plan(next_plan()).unwrap();
            tx.set_plan(next_plan()).unwrap();
        });
        measure(&mut engine, &mut short);
        measure(&mut engine, &mut large);
        seen ^= pos.read().tick;
    }
    assert_eq!(allocated, 0);
    assert_eq!(freed, 0);
    std::hint::black_box(seen);
    unmeasured(|| tx.reclaim());
}

/// Wie `song_plan`, dazu Noten auf allen Spuren, auch ueber die Schleife hinweg.
fn note_plan(id: u32) -> Box<rustdaw_engine::Plan> {
    use rustdaw_engine::NoteEvent;
    let mut p = song_plan(id, 30_000);
    for i in 0..400u64 {
        let track = (i % 3) as usize;
        let pitch = 40 + (i % 37) as u8;
        let sample = i * 97;
        p.notes.push(NoteEvent {
            sample,
            on: true,
            pitch,
            velocity: 0.8,
            track,
        });
        p.notes.push(NoteEvent {
            sample: sample + 1500 + (i % 7) * 300,
            on: false,
            pitch,
            velocity: 0.0,
            track,
        });
    }
    p
}

#[test]
fn render_with_plan_notes_neither_allocates_nor_frees() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    unmeasured(|| tx.set_plan(note_plan(1))).unwrap();
    tx.send(Command::SetLoop { on: true }).unwrap();
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let mut allocated = 0;
    let mut freed = 0;
    let mut sum = 0.0f32;
    for i in 0..400u32 {
        // Noten mit Tausch, Seek, Schleife, Stop und Play, auch mitten in Ueberblendungen.
        unmeasured(|| {
            if i % 7 == 0 {
                tx.set_plan(note_plan(i + 2)).unwrap();
            }
            if i % 5 == 0 {
                tx.send(Command::Seek {
                    tick: u64::from(i * 131 % 3000),
                })
                .unwrap();
            }
            if i % 11 == 0 {
                tx.send(Command::SetLoop { on: i % 22 == 0 }).unwrap();
            }
            if i % 13 == 0 {
                tx.send(Command::Stop).unwrap();
            }
            if i % 13 == 2 {
                tx.send(Command::Play).unwrap();
            }
        });
        let (a, f) = (allocs(), frees());
        engine.render(&mut small);
        engine.render(&mut large);
        allocated += allocs() - a;
        freed += frees() - f;
        sum += large.iter().map(|s| s.abs()).sum::<f32>();
    }
    assert_eq!(allocated, 0);
    assert_eq!(freed, 0);
    assert!(sum > 0.0, "die Noten klingen");
    unmeasured(|| tx.reclaim());
}

#[test]
fn live_plan_track_values_neither_allocate_nor_free() {
    use rustdaw_dsp::synth_table::synth_params;
    use rustdaw_engine::{PLAN_MIX_TRACKS, PlanInstrument, PlanTrack, PlanTrackValue};
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    let meters = engine.meters();
    // Mehr Spuren als der Mixer fasst, damit auch der Weg ohne Fader laeuft.
    let wide = |id: u32| {
        let mut p = note_plan(id);
        p.tracks = vec![PlanTrack::default(); PLAN_MIX_TRACKS + 2];
        for (i, r) in p.regions.iter_mut().enumerate() {
            r.track = [0, 1, 2, PLAN_MIX_TRACKS + 1][i % 4];
        }
        p
    };
    unmeasured(|| tx.set_plan(wide(1))).unwrap();
    tx.send(Command::SetLoop { on: true }).unwrap();
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let mut allocated = 0;
    let mut freed = 0;
    let mut seen = 0.0f32;
    for i in 0..300u32 {
        // Pegel, Pan, Mute und Solo live auf allen Spuren, auch unbekannten, mit Tausch.
        unmeasured(|| {
            let track = (i / 5 % 5) as usize;
            let x = (i % 17) as f32 / 16.0;
            let value = match i % 5 {
                4 => PlanTrackValue::Instrument((i % 3 > 0).then(|| {
                    // Stetige Werte und Wechsel, die ausblenden.
                    let wave = (i % 4) as f32;
                    PlanInstrument::Synth(synth_params(&[wave, 0.0, x, 7.0, 5.0, 0.4, x]))
                })),
                0 => PlanTrackValue::Gain(2.0 * x),
                1 => PlanTrackValue::Pan(2.0 * x - 1.0),
                2 => PlanTrackValue::Mute(i % 8 == 2),
                _ => PlanTrackValue::Solo(i % 12 == 3),
            };
            tx.send(Command::SetPlanTrack { track, value }).unwrap();
            tx.send(Command::SetPlanTrack {
                track: PLAN_MIX_TRACKS + 1,
                value,
            })
            .unwrap();
            if i % 9 == 0 {
                tx.set_plan(wide(i + 2)).unwrap();
            }
            if i % 13 == 0 {
                tx.send(Command::Seek {
                    tick: u64::from(i * 131 % 3000),
                })
                .unwrap();
            }
        });
        let (a, f) = (allocs(), frees());
        engine.render(&mut small);
        engine.render(&mut large);
        allocated += allocs() - a;
        freed += frees() - f;
        seen += meters.plan_track(0).map_or(0.0, |m| m.rms_l);
    }
    assert_eq!(allocated, 0);
    assert_eq!(freed, 0);
    std::hint::black_box(seen);
    unmeasured(|| tx.reclaim());
}

#[test]
fn routed_buses_and_master_inserts_neither_allocate_nor_free() {
    use rustdaw_engine::{InsertKind, InsertTarget, PLAN_MIX_TRACKS, PlanTrack, PlanTrackValue};
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    // Spuren in Busse und Bus in Bus, mit jedem Plan anders verdrahtet, dazu Spuren hinter dem
    // Mixer mit Ausgang (fallen weg), ein Kreis (bricht in `normalize`) und Insert Ketten auf
    // Quellen und Bussen.
    let routed = |id: u32| {
        let mut p = note_plan(id);
        p.tracks = vec![PlanTrack::default(); PLAN_MIX_TRACKS + 2];
        let shift = id as usize % 3;
        p.tracks[0].output = Some(3 + shift);
        p.tracks[1].output = Some(3);
        p.tracks[2].output = Some(4);
        p.tracks[3].output = Some(5);
        p.tracks[4].output = Some(5);
        p.tracks[6].output = Some(7);
        p.tracks[7].output = Some(6);
        p.tracks[PLAN_MIX_TRACKS + 1].output = Some(3);
        // Busse mit Insert Kette (eine Quelle mit Kette, ein Bus ohne eigenen Inhalt).
        p.tracks[0].inserts = Some(1);
        p.tracks[3].inserts = Some(2);
        p.tracks[5].inserts = Some(3 + shift);
        for (i, r) in p.regions.iter_mut().enumerate() {
            r.track = [0, 1, 2, 5, PLAN_MIX_TRACKS + 1][i % 5];
        }
        p
    };
    unmeasured(|| tx.set_plan(routed(1))).unwrap();
    for (chain, kind) in [
        (1, InsertKind::Compressor),
        (2, InsertKind::Delay),
        (3, InsertKind::Reverb),
        (4, InsertKind::Saturation),
        (5, InsertKind::Limiter),
    ] {
        unmeasured(|| {
            tx.send(Command::SetInsertKind {
                target: InsertTarget::Plan(chain),
                slot: 0,
                kind: Some(kind),
            })
        })
        .unwrap();
    }
    for (slot, kind) in [(0, InsertKind::Eq), (9, InsertKind::Limiter)] {
        unmeasured(|| {
            tx.send(Command::SetInsertKind {
                target: InsertTarget::Master,
                slot,
                kind: Some(kind),
            })
        })
        .unwrap();
    }
    tx.send(Command::SetLoop { on: true }).unwrap();
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let mut allocated = 0;
    let mut freed = 0;
    for i in 0..300u32 {
        unmeasured(|| {
            let track = (i % 6) as usize;
            let value = match i % 3 {
                0 => PlanTrackValue::Solo(i % 7 == 0),
                1 => PlanTrackValue::Mute(i % 11 == 1),
                _ => PlanTrackValue::Gain((i % 5) as f32 / 4.0),
            };
            tx.send(Command::SetPlanTrack { track, value }).unwrap();
            if i % 9 == 0 {
                tx.set_plan(routed(i + 2)).unwrap();
            }
            if i % 23 == 0 {
                tx.send(Command::SetInsertBypass {
                    target: InsertTarget::Master,
                    slot: 9,
                    bypass: i % 2 == 0,
                })
                .unwrap();
            }
        });
        let (a, f) = (allocs(), frees());
        engine.render(&mut small);
        engine.render(&mut large);
        allocated += allocs() - a;
        freed += frees() - f;
    }
    assert_eq!(allocated, 0);
    assert_eq!(freed, 0);
    unmeasured(|| tx.reclaim());
}

#[test]
fn sends_with_live_level_changes_and_plan_swaps_neither_allocate_nor_free() {
    use rustdaw_engine::{
        InsertKind, InsertTarget, PLAN_MIX_TRACKS, PlanSend, PlanTrack, PlanTrackValue,
    };
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    // Quellen 0 bis 2 senden vor und hinter dem Fader auf die Busse 3 (mit Hall) und 4, dazu
    // ein Send auf sich selbst, ein Kreis, ein fehlendes Ziel und ein Ziel hinter dem Mixer
    // (fallen in `normalize` weg). Jeder Plan verdrahtet anders.
    let wired = |id: u32| {
        let mut p = note_plan(id);
        p.tracks = vec![PlanTrack::default(); PLAN_MIX_TRACKS + 1];
        let shift = id as usize % 2;
        let send = |target, level, pre_fader| {
            Some(PlanSend {
                target,
                level,
                pre_fader,
                pan: 0.0,
            })
        };
        p.tracks[0].sends[0] = send(3, 0.5, false);
        p.tracks[0].sends[1] = send(4 - shift, 0.3, true);
        p.tracks[1].sends[0] = send(3, 1.0, true);
        p.tracks[1].sends[1] = send(1, 1.0, false);
        p.tracks[2].sends[0] = send(4, 0.7, false);
        p.tracks[2].sends[1] = send(PLAN_MIX_TRACKS, 1.0, false);
        p.tracks[2].sends[2] = send(500, 1.0, false);
        p.tracks[4].output = Some(3);
        p.tracks[3].sends[0] = send(0, 1.0, false);
        p.tracks[3].inserts = Some(1);
        p.tracks[PLAN_MIX_TRACKS].sends[0] = send(3, 1.0, false);
        for (i, r) in p.regions.iter_mut().enumerate() {
            r.track = [0, 1, 2, 3][i % 4];
        }
        p
    };
    unmeasured(|| tx.set_plan(wired(1))).unwrap();
    unmeasured(|| {
        tx.send(Command::SetInsertKind {
            target: InsertTarget::Plan(1),
            slot: 0,
            kind: Some(InsertKind::Reverb),
        })
    })
    .unwrap();
    tx.send(Command::SetLoop { on: true }).unwrap();
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let mut allocated = 0;
    let mut freed = 0;
    for i in 0..300u32 {
        unmeasured(|| {
            let track = (i % 4) as usize;
            let value = match i % 4 {
                0 => PlanTrackValue::SendLevel((i % 3) as usize, (i % 5) as f32 / 4.0),
                1 => PlanTrackValue::Mute(i % 7 == 1),
                2 => PlanTrackValue::Solo(i % 11 == 2),
                _ => PlanTrackValue::SendLevel(0, 0.0),
            };
            tx.send(Command::SetPlanTrack { track, value }).unwrap();
            if i % 9 == 0 {
                tx.set_plan(wired(i + 2)).unwrap();
            }
        });
        let (a, f) = (allocs(), frees());
        engine.render(&mut small);
        engine.render(&mut large);
        allocated += allocs() - a;
        freed += frees() - f;
    }
    assert_eq!(allocated, 0);
    assert_eq!(freed, 0);
    unmeasured(|| tx.reclaim());
}

#[test]
fn latency_compensation_with_changing_inserts_neither_allocates_nor_frees() {
    use rustdaw_engine::{InsertKind, InsertTarget, PlanSend, PlanTrack, PlanTrackValue};
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    // Quellen 0 bis 2 auf Bus 3 (Ausgang und Sends), Effekte mit Latenz kommen und gehen auf den
    // Quellen, dem Bus und dem Master, dazu Bypass, Plan Tausche und Live Werte.
    let wired = |id: u32| {
        let mut p = note_plan(id);
        p.tracks = vec![PlanTrack::default(); 5];
        for (i, t) in p.tracks.iter_mut().enumerate() {
            t.inserts = Some((i + id as usize) % 5);
        }
        p.tracks[1].output = Some(3);
        for (i, pre) in [(0, false), (2, true)] {
            p.tracks[i].sends[0] = Some(PlanSend {
                target: 3,
                level: 0.5,
                pre_fader: pre,
                pan: 0.25,
            });
        }
        for (i, r) in p.regions.iter_mut().enumerate() {
            r.track = [0, 1, 2, 3][i % 4];
        }
        p
    };
    unmeasured(|| tx.set_plan(wired(1))).unwrap();
    tx.send(Command::SetLoop { on: true }).unwrap();
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let mut allocated = 0;
    let mut freed = 0;
    for i in 0..400u32 {
        unmeasured(|| {
            let chain = (i / 3 % 5) as usize;
            let target = if i % 13 == 0 {
                InsertTarget::Master
            } else {
                InsertTarget::Plan(chain)
            };
            let slot = (i % 2) as usize;
            let kind = match i % 5 {
                0 => Some(InsertKind::Denoise),
                1 => Some(InsertKind::Limiter),
                2 => None,
                _ => Some(InsertKind::Eq),
            };
            if i % 3 == 0 {
                tx.send(Command::SetInsertKind { target, slot, kind })
                    .unwrap();
            }
            tx.send(Command::SetInsertBypass {
                target,
                slot,
                bypass: i % 7 < 3,
            })
            .unwrap();
            tx.send(Command::SetPlanTrack {
                track: (i % 3) as usize,
                value: PlanTrackValue::SendLevel(0, (i % 4) as f32 / 4.0),
            })
            .unwrap();
            if i % 29 == 0 {
                tx.set_plan(wired(i + 2)).unwrap();
            }
            tx.reclaim();
        });
        let (a, f) = (allocs(), frees());
        engine.render(&mut small);
        engine.render(&mut large);
        allocated += allocs() - a;
        freed += frees() - f;
    }
    assert_eq!(allocated, 0);
    assert_eq!(freed, 0);
    assert!(engine.latency_samples() > 0);
    unmeasured(|| tx.reclaim());
}

#[test]
fn render_into_the_master_tap_neither_allocates_nor_frees() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // Der Abgriff laeuft voll (Ueberlauf wird gezaehlt), wird zwischendurch geleert und am Ende
    // verworfen, ohne dass `render` allokiert oder freigibt.
    let (mut engine, mut tx) = demo_engine(48_000.0);
    let mut tap = engine.take_master_tap().unwrap();
    // Der zweite Ring (Mitschnitt) laeuft nebenher, nur einer der beiden wird gelesen.
    let capture = engine.take_capture_tap().unwrap();
    tx.send(Command::SetBpm(400.0)).unwrap();
    for track in 0..3 {
        for step in 0..16 {
            tx.send(Command::SetStep {
                track,
                step,
                on: true,
            })
            .unwrap();
        }
    }
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    let mut read = vec![0.0f32; 2 * 4096];
    engine.render(&mut small);
    let (before, freed) = (allocs(), frees());
    let mut got = 0;
    for i in 0..400 {
        engine.render(&mut small);
        engine.render(&mut large);
        // Erst nach dem Ueberlauf regelmaessig lesen.
        if i > 100 && i % 2 == 0 {
            got += tap.read(&mut read);
        }
    }
    assert_eq!(allocs(), before);
    assert_eq!(frees(), freed);
    assert!(got > 0);
    assert!(tap.dropped_frames() > 0);
    assert!(capture.dropped_frames() > tap.dropped_frames());
    unmeasured(|| drop((tap, capture)));
    let before = allocs();
    for _ in 0..50 {
        engine.render(&mut large);
    }
    assert_eq!(allocs(), before);
}

#[test]
fn inserts_on_plan_tracks_neither_allocate_nor_free() {
    use rustdaw_engine::{INSERT_SLOTS, InsertKind, InsertTarget, PLAN_MIX_TRACKS, PlanTrack};
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    // Jede Spur mit einer Kette, die sich mit jedem Tausch verschiebt (andere Spur, andere
    // Kette), dazu Spuren ohne Kette und hinter dem Mixer.
    let chained = |id: u32| {
        let mut p = note_plan(id);
        p.tracks = (0..PLAN_MIX_TRACKS + 2)
            .map(|i| PlanTrack {
                inserts: (i % 5 != 4).then_some((i + id as usize) % (PLAN_MIX_TRACKS + 1)),
                ..PlanTrack::default()
            })
            .collect();
        for (i, r) in p.regions.iter_mut().enumerate() {
            r.track = [0, 1, 2, 4, PLAN_MIX_TRACKS + 1][i % 5];
        }
        p
    };
    unmeasured(|| tx.set_plan(chained(1))).unwrap();
    tx.send(Command::SetLoop { on: true }).unwrap();
    tx.send(Command::Play).unwrap();
    let kinds = [
        Some(InsertKind::Eq),
        Some(InsertKind::Delay),
        Some(InsertKind::Reverb),
        Some(InsertKind::Limiter),
        Some(InsertKind::Compressor),
        Some(InsertKind::Chorus),
        Some(InsertKind::Flanger),
        Some(InsertKind::Phaser),
        Some(InsertKind::Saturation),
        Some(InsertKind::Bitcrusher),
        Some(InsertKind::Gate),
        Some(InsertKind::DeEsser),
        Some(InsertKind::Denoise),
        Some(InsertKind::External(5)),
        None,
    ];
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let mut allocated = 0;
    let mut freed = 0;
    let mut sum = 0.0f32;
    for i in 0..300usize {
        // Alle Arten auf allen Plaetzen, Parameter, Bypass und Plan Tausch mit neuen Ketten.
        unmeasured(|| {
            for chain in [i % PLAN_MIX_TRACKS, (i * 7 + 3) % PLAN_MIX_TRACKS] {
                let target = InsertTarget::Plan(chain);
                let slot = i % INSERT_SLOTS;
                tx.send(Command::SetInsertKind {
                    target,
                    slot,
                    kind: kinds[(i + chain) % kinds.len()],
                })
                .unwrap();
                tx.send(Command::SetInsertParam {
                    target,
                    slot,
                    param: (i % 9) as u8,
                    value: (i % 5) as f32 * 0.2,
                })
                .unwrap();
                tx.send(Command::SetInsertBypass {
                    target,
                    slot: (i + 1) % INSERT_SLOTS,
                    bypass: i % 3 == 0,
                })
                .unwrap();
            }
            if i % 9 == 0 {
                tx.set_plan(chained(i as u32 + 2)).unwrap();
            }
            if i % 13 == 0 {
                tx.send(Command::Seek {
                    tick: (i * 131 % 3000) as u64,
                })
                .unwrap();
            }
            tx.reclaim();
        });
        let (a, f) = (allocs(), frees());
        engine.render(&mut small);
        engine.render(&mut large);
        allocated += allocs() - a;
        freed += frees() - f;
        sum += large.iter().map(|s| s.abs()).sum::<f32>();
    }
    assert_eq!(allocated, 0);
    assert_eq!(freed, 0);
    assert!(sum > 0.0, "die Spuren klingen");
    // Im Stop klingen die Fahnen aus, die Ketten rechnen ohne Eingang weiter, bis sie verklungen
    // sind. Auch das allokiert nicht und gibt nichts frei.
    // Danach schlafen sie ein (Zuruecksetzen der Effekte inklusive) und wachen ueber einen
    // Befehl und neues Signal wieder auf.
    unmeasured(|| tx.send(Command::Stop)).unwrap();
    let running_at = |engine: &rustdaw_engine::Engine| -> Vec<bool> {
        (0..PLAN_MIX_TRACKS)
            .map(|c| engine.insert_running(InsertTarget::Plan(c)))
            .collect()
    };
    let before = running_at(&engine);
    for _ in 0..200 {
        let (a, f) = (allocs(), frees());
        engine.render(&mut large);
        allocated += allocs() - a;
        freed += frees() - f;
    }
    let after = running_at(&engine);
    let slept: Vec<usize> = (0..PLAN_MIX_TRACKS)
        .filter(|&c| before[c] && !after[c])
        .collect();
    assert!(
        before.iter().any(|&r| r),
        "mindestens eine Fahne lief im Stop"
    );
    assert!(!slept.is_empty(), "mindestens eine Kette schlief ein");
    let woken = slept[0];
    unmeasured(|| {
        tx.send(Command::SetInsertParam {
            target: InsertTarget::Plan(woken),
            slot: 0,
            param: 0,
            value: 0.5,
        })
        .unwrap();
        tx.send(Command::Play).unwrap();
    });
    for _ in 0..40 {
        let (a, f) = (allocs(), frees());
        engine.render(&mut large);
        allocated += allocs() - a;
        freed += frees() - f;
    }
    assert!(running_at(&engine).iter().any(|&r| r), "wieder wach");
    assert_eq!(allocated, 0);
    assert_eq!(freed, 0);
    unmeasured(|| tx.reclaim());
}

#[test]
fn render_with_metronome_clicks_does_not_allocate() {
    use rustdaw_engine::{AudioRegion, ClipAudio, Plan, PlanTrack, TempoTable};
    use std::sync::Arc;
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    let click = Arc::new(ClipAudio::mono(vec![0.5; 1_440]));
    let mut plan = Plan::new(1, 48_000);
    plan.tempo = TempoTable::constant(25.0);
    plan.tracks = vec![PlanTrack::default()];
    // Klicks dicht gesetzt, damit jeder Block welche trifft.
    plan.clicks = (0..400)
        .map(|i| AudioRegion {
            stream_slot: None,
            fade: Default::default(),
            start_sample: i * 1_000,
            len_samples: 1_440,
            source_offset_samples: 0,
            gain: 0.25,
            track: 0,
            audio: Arc::clone(&click),
        })
        .collect();
    tx.set_plan(Box::new(plan)).unwrap();
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let before = allocs();
    for _ in 0..400 {
        engine.render(&mut small);
        engine.render(&mut large);
    }
    assert_eq!(allocs(), before);
}

#[test]
fn switching_the_latency_neither_allocates_nor_frees() {
    use rustdaw_engine::{InsertKind, InsertTarget, Plan, PlanTrack, TempoTable};
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    let (mut input, ctl) = engine.take_monitor().unwrap();
    let mut plan = Plan::new(1, 48_000);
    plan.tempo = TempoTable::constant(1.0);
    plan.tracks = vec![PlanTrack::default(); 2];
    for (i, t) in plan.tracks.iter_mut().enumerate() {
        t.inserts = Some(i);
    }
    tx.set_plan(Box::new(plan)).unwrap();
    tx.send(Command::SetInsertKind {
        target: InsertTarget::Plan(0),
        slot: 0,
        kind: Some(InsertKind::Denoise),
    })
    .unwrap();
    let target = InsertTarget::Plan(1);
    tx.install(target, 0, switched::switched()).unwrap();
    let mut out = vec![0.0f32; 2 * 300];
    engine.render(&mut out);
    let (before, freed) = (allocs(), frees());
    for i in 0..300 {
        ctl.set_track(1, i % 40 < 20);
        input.push(&out, 2);
        if i % 7 == 0 {
            tx.send(Command::SetInsertParam {
                target,
                slot: 0,
                param: switched::LIVE,
                value: f32::from(i % 2 == 0),
            })
            .unwrap();
        }
        engine.render(&mut out);
    }
    assert_eq!((allocs(), frees()), (before, freed));
    unmeasured(|| tx.reclaim());
}

/// Tune folgt einer Spur: Schleife, Spruenge, Tempo und Verlust der Spur mitten im Lauf.
#[test]
fn following_a_melody_neither_allocates_nor_frees() {
    use rustdaw_dsp::rack::RackKind;
    use rustdaw_engine::{Guide, InsertFx, InsertKind, InsertTarget, Plan, PlanTrack, TempoTable};
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    let (mut input, ctl) = engine.take_monitor().unwrap();
    let plan = |id: u32| {
        let mut plan = Plan::new(id, 48_000);
        plan.tempo = TempoTable::constant(1.0 + f64::from(id % 2));
        plan.tracks = vec![PlanTrack::default(); 2];
        for (i, t) in plan.tracks.iter_mut().enumerate() {
            t.inserts = Some(i);
        }
        plan.loop_range = Some((1_000, 21_000 + u64::from(id)));
        let notes = (0..200u64).map(|i| (i * 3_000, i * 3_000 + 2_500, 50 + (i * 5 % 17) as u8));
        if !id.is_multiple_of(3) {
            plan.guides = vec![Guide::new(note_probe::SOURCE, 48_000, notes.collect())];
        }
        Box::new(plan)
    };
    tx.set_plan(plan(1)).unwrap();
    for track in 0..2 {
        let target = InsertTarget::Plan(track);
        let kind = InsertKind::Rack(RackKind::Tuner);
        tx.install(target, 0, InsertFx::new(kind, 48_000.0))
            .unwrap();
        tx.install(target, 1, note_probe::probe(64)).unwrap();
        let source = (note_probe::SOURCE + 1) as f32;
        // Live auf der ersten Spur, dazu Ziel, Oktave und Quelle.
        for (name, value) in [
            ("Live", 1.0 - track as f32),
            ("Ziel", 1.0),
            ("Oktave", 0.0),
            ("Quelle", source),
        ] {
            let params = RackKind::Tuner.params();
            let param = params.iter().position(|p| p.name == name).unwrap() as u8;
            tx.send(Command::SetInsertParam {
                target,
                slot: 0,
                param,
                value,
            })
            .unwrap();
        }
    }
    tx.send(Command::SetLoop { on: true }).unwrap();
    tx.send(Command::Play).unwrap();
    ctl.set_track(0, true);
    ctl.set_track(1, true);
    let mut out = vec![0.0f32; 2 * 300];
    let voice: Vec<f32> = (0..300)
        .map(|i| 0.3 * ((i % 150) as f32 / 75.0 - 1.0))
        .collect();
    engine.render(&mut out);
    let (before, freed) = (allocs(), frees());
    for i in 0..600u32 {
        input.push(&voice, 1);
        if i % 37 == 0 {
            // Die Sendeseite gibt dabei alte Plaene frei.
            let tick = u64::from(i) * 71;
            unmeasured(|| tx.send(Command::Seek { tick }).unwrap());
        }
        if i % 50 == 49 {
            unmeasured(|| tx.set_plan(plan(i / 50 + 2)).unwrap());
        }
        engine.render(&mut out);
    }
    assert_eq!((allocs(), frees()), (before, freed));
    unmeasured(|| tx.reclaim());
}

#[test]
fn input_monitoring_neither_allocates_nor_frees_in_push_or_render() {
    use rustdaw_engine::{Plan, PlanTrack, TempoTable};
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    let (mut input, ctl) = engine.take_monitor().unwrap();
    let mut plan = Plan::new(1, 48_000);
    plan.tempo = TempoTable::constant(1.0);
    plan.tracks = vec![PlanTrack::default(), PlanTrack::default()];
    tx.set_plan(Box::new(plan)).unwrap();
    ctl.set_track(1, true);
    let block = vec![0.2f32; 2 * 300];
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let (before, freed) = (allocs(), frees());
    // Mal zu viel, mal zu wenig Eingang: Ueberlauf, Drift Verwerfen und Halten kommen vor.
    for i in 0..300 {
        input.push(&block, 2);
        if i % 3 == 0 {
            input.push(&block, 2);
            input.push(&block, 1);
        }
        engine.render(&mut small);
        if i % 5 == 0 {
            engine.render(&mut large);
        }
    }
    ctl.set_track(1, false);
    engine.render(&mut large);
    assert_eq!(allocs(), before);
    assert_eq!(frees(), freed);
    let stats = ctl.stats();
    assert!(
        stats.overflow + stats.underrun + stats.dropped > 0,
        "{stats:?}"
    );
}

#[test]
fn live_notes_neither_allocate_nor_free_in_push_or_render() {
    use rustdaw_engine::{LiveNote, Plan, PlanTrack, TempoTable};
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    let mut input = engine.take_live_notes().unwrap();
    let mut plan = Plan::new(1, 48_000);
    plan.tempo = TempoTable::constant(1.0);
    plan.tracks = vec![PlanTrack::default(), PlanTrack::default()];
    tx.set_plan(Box::new(plan)).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let (before, freed) = (allocs(), frees());
    // Mehr Stimmen als der Synth hat, volle Ringe, Aus ohne Ein, Spuren ohne Plan Eintrag.
    for i in 0..200u8 {
        for p in 0..24 {
            input.push(LiveNote::on(usize::from(i % 3), 40 + p, 100));
        }
        engine.render(&mut small);
        for p in 0..24 {
            input.push(LiveNote::off(usize::from(i % 3), 40 + p));
        }
        input.push(LiveNote::off(1, 3));
        input.push(LiveNote::control(0, 129, 8192));
        if i % 7 == 0 {
            input.push(LiveNote::all_off(usize::from(i % 2)));
        }
        engine.render(&mut large);
    }
    assert_eq!(allocs(), before);
    assert_eq!(frees(), freed);
}

#[test]
fn render_with_a_count_in_does_not_allocate() {
    use rustdaw_engine::{AudioRegion, ClipAudio, Plan, PlanTrack, TempoTable};
    use std::sync::Arc;
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    let click = Arc::new(ClipAudio::mono(vec![0.5; 1_440]));
    let mut plan = Plan::new(1, 48_000);
    plan.tempo = TempoTable::constant(25.0);
    plan.tracks = vec![PlanTrack::default()];
    plan.count_in = (0..40)
        .map(|i| AudioRegion {
            stream_slot: None,
            fade: Default::default(),
            start_sample: i * 1_000,
            len_samples: 1_440,
            source_offset_samples: 0,
            gain: 0.25,
            track: 0,
            audio: Arc::clone(&click),
        })
        .collect();
    plan.count_in_frames = 40_000;
    plan.regions = vec![AudioRegion {
        stream_slot: None,
        fade: Default::default(),
        start_sample: 0,
        len_samples: 1_440,
        source_offset_samples: 0,
        gain: 0.25,
        track: 0,
        audio: click,
    }];
    tx.set_plan(Box::new(plan)).unwrap();
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let before = allocs();
    for _ in 0..40 {
        engine.render(&mut small);
        engine.render(&mut large);
    }
    assert_eq!(allocs(), before);
}

/// Quelle aus dem Speicher, die Suchen nach zwei Abfragen quittiert (wie der echte Strom).
struct RamSource {
    frames: Vec<f32>,
    pos: u64,
    want: Option<(u64, u32)>,
}

impl rustdaw_engine::FrameSource for RamSource {
    fn position(&mut self) -> u64 {
        self.pos
    }
    fn ready(&mut self) -> bool {
        if let Some((target, polls)) = &mut self.want {
            if *polls < 2 {
                *polls += 1;
                return false;
            }
            self.pos = *target;
            self.want = None;
        }
        true
    }
    fn seek(&mut self, frame: u64) {
        self.want = Some((frame, 0));
    }
    fn read(&mut self, out: &mut [f32]) -> usize {
        let at = (self.pos as usize * 2).min(self.frames.len());
        let n = (out.len() / 2 * 2).min(self.frames.len() - at);
        out[..n].copy_from_slice(&self.frames[at..at + n]);
        self.pos += (n / 2) as u64;
        n / 2
    }
}

/// Wie `song_plan`, dazu gestreamte Bereiche mit Blenden und Offset.
fn streamed_song_plan(id: u32, len: usize) -> Box<rustdaw_engine::Plan> {
    use rustdaw_engine::{AudioRegion, ClipAudio, FadeShape, RegionFade};
    use std::sync::Arc;
    let mut p = song_plan(id, len);
    for k in 0..3usize {
        let frames: Vec<f32> = (0..len * 2).map(|i| (i % 91) as f32 * 0.003).collect();
        let audio = Arc::new(ClipAudio::streamed(len));
        p.regions.push(AudioRegion {
            stream_slot: None,
            fade: RegionFade {
                in_len: 400,
                out_len: 600,
                out_from: 14_400,
                shape: FadeShape::EqualPower,
            },
            start_sample: k as u64 * 4_000,
            len_samples: 15_000,
            source_offset_samples: 123,
            gain: 0.4,
            track: k,
            audio,
        });
        p.streams.push(
            rustdaw_engine::StreamCell::new(
                &p.regions.last().unwrap().audio,
                // Gleicher Schluessel in jedem Plan: der Tausch uebergibt die laufenden Stroeme.
                rustdaw_engine::StreamKey {
                    file: 7,
                    offset: 123,
                },
                Box::new(RamSource {
                    frames,
                    pos: 123,
                    want: None,
                }),
                Box::new(()),
            )
            .unwrap(),
        );
    }
    p.regions.sort_by_key(|r| r.start_sample);
    // Schleife mit Kopf im Speicher (ADR 0031): Bereich 0 enthaelt den Schleifenanfang, die
    // anderen beginnen dahinter.
    p.loop_range = Some((2_000, 12_000));
    for (k, cell) in p.streams.iter_mut().enumerate() {
        let from = if k == 0 { 2_123 } else { 123 };
        let head: Vec<f32> = (0..6_000).map(|i| (i % 53) as f32 * 0.004).collect();
        cell.set_head(from, head.clone(), head);
    }
    p
}

#[test]
fn streamed_regions_with_seek_loop_and_swaps_neither_allocate_nor_free() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    unmeasured(|| tx.set_plan(streamed_song_plan(1, 30_000))).unwrap();
    tx.send(Command::SetLoop { on: true }).unwrap();
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let mut allocated = 0;
    let mut freed = 0;
    for i in 0..400u32 {
        unmeasured(|| {
            if i % 9 == 0 {
                tx.set_plan(streamed_song_plan(i + 2, 30_000)).unwrap();
            }
            if i % 5 == 0 {
                tx.send(Command::Seek {
                    tick: u64::from(i * 131 % 3000),
                })
                .unwrap();
            }
            if i % 11 == 0 {
                tx.send(Command::SetLoop { on: i % 22 == 0 }).unwrap();
            }
            if i % 13 == 0 {
                tx.send(Command::Stop).unwrap();
            }
            if i % 13 == 2 {
                tx.send(Command::Play).unwrap();
            }
        });
        let (a, f) = (allocs(), frees());
        engine.render(&mut small);
        engine.render(&mut large);
        allocated += allocs() - a;
        freed += frees() - f;
    }
    assert_eq!(allocated, 0);
    assert_eq!(freed, 0);
    unmeasured(|| tx.reclaim());
}

/// Plan mit `n` gestreamten Bereichen, die alle gleichzeitig spielen: Strom `i` hat den Schluessel
/// `(5, 10 * (i + shift))`, so ueberlappen zwei Plaene mit verschobenem `shift` zum Teil.
fn many_streams_plan(id: u32, n: usize, shift: usize) -> Box<rustdaw_engine::Plan> {
    use rustdaw_engine::{AudioRegion, ClipAudio, RegionFade, StreamCell, StreamKey};
    use std::sync::Arc;
    let mut p = song_plan(id, 20_000);
    for i in 0..n {
        let offset = 10 * (i + shift) as u64;
        let audio = Arc::new(ClipAudio::streamed(20_000));
        p.regions.push(AudioRegion {
            stream_slot: None,
            fade: RegionFade::NONE,
            start_sample: 0,
            len_samples: 15_000,
            source_offset_samples: offset,
            gain: 0.01,
            track: 0,
            audio: Arc::clone(&audio),
        });
        p.streams.push(
            StreamCell::new(
                &audio,
                StreamKey { file: 5, offset },
                Box::new(RamSource {
                    frames: (0..40_000).map(|i| (i % 91) as f32 * 0.003).collect(),
                    pos: 0,
                    want: None,
                }),
                Box::new(()),
            )
            .unwrap(),
        );
    }
    p
}

#[test]
fn swapping_hundreds_of_streams_neither_allocates_nor_frees() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    unmeasured(|| tx.set_plan(many_streams_plan(1, 300, 0))).unwrap();
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let mut allocated = 0;
    let mut freed = 0;
    for i in 0..60u32 {
        unmeasured(|| {
            // Jeder dritte Plan verschiebt die Schluessel: ein Teil wird uebergeben, der Rest
            // frisch gestartet.
            let shift = if i % 3 == 0 { 40 } else { 0 };
            tx.set_plan(many_streams_plan(i + 2, 300, shift)).unwrap();
        });
        let (a, f) = (allocs(), frees());
        engine.render(&mut small);
        engine.render(&mut large);
        engine.render(&mut large);
        allocated += allocs() - a;
        freed += frees() - f;
        unmeasured(|| tx.reclaim());
    }
    assert_eq!(allocated, 0);
    assert_eq!(freed, 0);
}

/// Seek, Sprung am Schleifenende und `SetLoop` mit tausend gestreamten Bereichen, deren Zellen
/// in umgekehrter Schluesselreihenfolge im Plan liegen (`Plan::normalize` ordnet sie, die
/// Bereiche finden ihre Zelle ueber `stream_slot`).
#[test]
fn seek_and_loop_with_many_streamed_regions_neither_allocate_nor_free() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    let mut plan = many_streams_plan(1, 1000, 0);
    plan.streams.reverse();
    plan.regions.reverse();
    plan.loop_range = Some((4_000, 9_000));
    unmeasured(|| tx.set_plan(plan)).unwrap();
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let mut allocated = 0;
    let mut freed = 0;
    for i in 0..120u32 {
        unmeasured(|| {
            if i % 2 == 0 {
                tx.send(Command::Seek {
                    tick: u64::from(i * 97 % 4000),
                })
                .unwrap();
            }
            if i % 5 == 0 {
                tx.send(Command::SetLoop { on: i % 10 == 0 }).unwrap();
            }
        });
        let (a, f) = (allocs(), frees());
        engine.render(&mut small);
        engine.render(&mut large);
        allocated += allocs() - a;
        freed += frees() - f;
    }
    assert_eq!(allocated, 0);
    assert_eq!(freed, 0);
    unmeasured(|| tx.reclaim());
}

#[test]
fn the_analysis_tap_neither_allocates_nor_frees_while_moving_and_overflowing() {
    use rustdaw_engine::{InsertKind, InsertTarget};
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    let mut tap = engine.take_analysis_tap().unwrap();
    tx.send(Command::SetBpm(400.0)).unwrap();
    for step in 0..16 {
        tx.send(Command::SetStep {
            track: 0,
            step,
            on: true,
        })
        .unwrap();
    }
    for (target, slot) in [(InsertTarget::Master, 0), (InsertTarget::Track(0), 1)] {
        tx.send(Command::SetInsertKind {
            target,
            slot,
            kind: Some(InsertKind::Eq),
        })
        .unwrap();
    }
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    let mut read = vec![0.0f32; 2 * 4096];
    engine.render(&mut small);
    let (before, freed) = (allocs(), frees());
    let mut got = 0;
    for i in 0..300 {
        // Das Ziel wechselt, der Ring laeuft zwischendurch voll und wird nur selten gelesen.
        tap.set_request(match i % 7 {
            0 => None,
            1..=3 => Some((InsertTarget::Master, 0)),
            _ => Some((InsertTarget::Track(0), 1)),
        });
        engine.render(&mut small);
        engine.render(&mut large);
        if i % 40 == 39 {
            got += tap.read(&mut read);
        }
    }
    assert_eq!(allocs(), before);
    assert_eq!(frees(), freed);
    assert!(got > 0);
    unmeasured(|| drop(tap));
    let before = allocs();
    for _ in 0..20 {
        engine.render(&mut large);
    }
    assert_eq!(allocs(), before);
}

#[test]
fn reporting_the_reduction_neither_allocates_nor_frees() {
    use rustdaw_dsp::rack::RackKind;
    use rustdaw_engine::{InsertKind, InsertTarget};
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    let reader = engine.reductions();
    let kinds = [
        InsertKind::Compressor,
        InsertKind::Limiter,
        InsertKind::Gate,
        InsertKind::DeEsser,
        InsertKind::Denoise,
        InsertKind::Rack(RackKind::Multiband),
        InsertKind::Rack(RackKind::Maximizer),
        InsertKind::Rack(RackKind::DynamicEq),
    ];
    let target = InsertTarget::Track(0);
    for (slot, kind) in kinds.into_iter().enumerate() {
        tx.send(Command::SetInsertKind {
            target,
            slot,
            kind: Some(kind),
        })
        .unwrap();
    }
    for step in 0..16 {
        tx.send(Command::SetStep {
            track: 0,
            step,
            on: true,
        })
        .unwrap();
    }
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let (before, freed) = (allocs(), frees());
    let mut most = 0.0f32;
    for i in 0..300 {
        if i % 20 == 0 {
            tx.send(Command::SetInsertBypass {
                target,
                slot: i / 20 % kinds.len(),
                bypass: i % 40 == 0,
            })
            .unwrap();
        }
        engine.render(&mut small);
        engine.render(&mut large);
        for slot in 0..kinds.len() {
            most = most.max(reader.read(target, slot));
        }
    }
    assert_eq!(allocs(), before);
    assert_eq!(frees(), freed);
    assert!(most > 1.0, "{most}");
}

/// Plan mit `tracks` Spuren, je einem Bereich und einer Kette (Nummer = Index), ein Teil der
/// Spuren in Busse an den letzten Plaetzen und mit Sends.
fn full_mixer_plan(id: u32, tracks: usize) -> Box<rustdaw_engine::Plan> {
    use rustdaw_engine::{AudioRegion, ClipAudio, PLAN_MIX_TRACKS, Plan, PlanSend, PlanTrack};
    use std::sync::Arc;
    let audio = Arc::new(ClipAudio::mono(
        (0..30_000).map(|i| (i % 100) as f32 * 0.0002).collect(),
    ));
    let mut p = Plan::new(id, 48_000);
    p.tempo = rustdaw_engine::TempoTable::constant(1.0);
    let bus = tracks.min(PLAN_MIX_TRACKS).saturating_sub(1);
    p.tracks = (0..tracks)
        .map(|i| {
            let mut t = PlanTrack {
                gain: 0.5 + (i % 3) as f32 * 0.25,
                pan: (i % 5) as f32 * 0.5 - 1.0,
                inserts: (i < PLAN_MIX_TRACKS).then_some(i),
                mute: i % 17 == 5,
                ..PlanTrack::default()
            };
            if i + 1 < bus && i % 4 == 0 {
                t.output = Some(bus);
            }
            if i + 2 < bus && i % 4 == 1 {
                t.sends[0] = Some(PlanSend {
                    target: bus,
                    level: 0.5,
                    pre_fader: i % 8 == 1,
                    pan: 0.0,
                });
            }
            t
        })
        .collect();
    p.regions = (0..tracks)
        .map(|track| AudioRegion {
            stream_slot: None,
            fade: Default::default(),
            start_sample: (track as u64 % 7) * 500,
            len_samples: 25_000,
            source_offset_samples: 0,
            gain: 0.1,
            track,
            audio: Arc::clone(&audio),
        })
        .collect();
    Box::new(p)
}

#[test]
fn a_full_mixer_of_every_plan_track_neither_allocates_nor_frees() {
    use rustdaw_engine::{INSERT_SLOTS, InsertKind, InsertTarget, PLAN_MIX_TRACKS, PlanTrackValue};
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    let (mut input, ctl) = engine.take_monitor().unwrap();
    let meters = engine.meters();
    unmeasured(|| {
        tx.set_plan(full_mixer_plan(1, PLAN_MIX_TRACKS)).unwrap();
        // Jede Kette bekommt zwei Effekte.
        for chain in 0..PLAN_MIX_TRACKS {
            for (slot, kind) in [InsertKind::Eq, InsertKind::Compressor]
                .into_iter()
                .enumerate()
            {
                let cmd = Command::SetInsertKind {
                    target: InsertTarget::Plan(chain),
                    slot: slot % INSERT_SLOTS,
                    kind: Some(kind),
                };
                while tx.send(cmd).is_err() {
                    engine.render(&mut vec![0.0f32; 2 * 64]);
                }
            }
        }
    });
    for track in [0, 63, 64, 100, PLAN_MIX_TRACKS - 1] {
        ctl.set_track(track, true);
    }
    tx.send(Command::SetLoop { on: true }).unwrap();
    tx.send(Command::Play).unwrap();
    let block = vec![0.1f32; 2 * 300];
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let mut allocated = 0;
    let mut freed = 0;
    let mut sum = 0.0f32;
    for i in 0..300usize {
        unmeasured(|| {
            // Live Werte auf den hohen Spuren, Plan Tausch auf wenige und zurueck auf alle Spuren
            // (die verlorenen werden aufgeraeumt), Monitor an und aus, Seek.
            let track = PLAN_MIX_TRACKS - 1 - i % 5;
            for value in [
                PlanTrackValue::Gain(0.2 + (i % 7) as f32 * 0.1),
                PlanTrackValue::Pan((i % 9) as f32 / 4.0 - 1.0),
                PlanTrackValue::Mute(i % 6 == 0),
                PlanTrackValue::Solo(i % 23 == 0),
            ] {
                tx.send(Command::SetPlanTrack { track, value }).unwrap();
            }
            match i % 40 {
                10 => tx.set_plan(full_mixer_plan(i as u32 + 2, 8)).unwrap(),
                30 => tx
                    .set_plan(full_mixer_plan(i as u32 + 2, PLAN_MIX_TRACKS + 3))
                    .unwrap(),
                _ => {}
            }
            if i % 13 == 0 {
                ctl.set_track(PLAN_MIX_TRACKS - 1 - i % 3, i % 2 == 0);
            }
            if i % 11 == 0 {
                tx.send(Command::Seek {
                    tick: (i * 131 % 3000) as u64,
                })
                .unwrap();
            }
            tx.reclaim();
        });
        input.push(&block, 2);
        let (a, f) = (allocs(), frees());
        engine.render(&mut small);
        engine.render(&mut large);
        allocated += allocs() - a;
        freed += frees() - f;
        sum += large.iter().map(|s| s.abs()).sum::<f32>();
        for t in [0, 64, PLAN_MIX_TRACKS - 1] {
            std::hint::black_box(meters.plan_track(t));
        }
    }
    assert_eq!(allocated, 0);
    assert_eq!(freed, 0);
    assert!(sum > 0.0, "die Spuren klingen");
    unmeasured(|| tx.reclaim());
}

/// `song_plan` mit dichten Stufen (Issue #304): auf jeder der `PLAN_MIX_TRACKS` Spuren eine
/// `Hold` Lane fuer den Pegel und eine Mute Lane, ein Punkt alle 7 beziehungsweise 11 Samples,
/// je Spur versetzt. Dazu auf Spur 0 eine Hold Lane fuer Pan und einen Send, damit auch die
/// anderen Ziele dicht teilen.
fn dense_step_plan(id: u32) -> Box<rustdaw_engine::Plan> {
    use rustdaw_engine::{PLAN_MIX_TRACKS, PlanLane, PlanPoint, PlanTarget, PlanTrack};
    use rustdaw_model::PointCurve;
    let mut p = song_plan(id, 30_000);
    p.tracks = vec![PlanTrack::default(); PLAN_MIX_TRACKS];
    let lane = |id: u32, target: PlanTarget, step: u64, offset: u64, f: fn(u64) -> f32| PlanLane {
        id,
        target,
        points: (0..30_000 / step)
            .map(|n| PlanPoint {
                sample: n * step + offset,
                value: f(n),
                curve: PointCurve::Hold,
            })
            .collect(),
        scale: None,
    };
    for t in 0..PLAN_MIX_TRACKS {
        p.lanes.push(lane(
            2 * t as u32,
            PlanTarget::TrackVolume(t),
            7,
            (t as u64 * 3) % 7,
            |n| -18.0 + (n % 4) as f32 * 6.0,
        ));
        p.lanes.push(lane(
            2 * t as u32 + 1,
            PlanTarget::TrackMute(t),
            11,
            (t as u64 * 5) % 11 + 1,
            |n| (n % 2) as f32,
        ));
    }
    p.lanes
        .push(lane(1_000, PlanTarget::TrackPan(0), 5, 2, |n| {
            (n % 3) as f32 - 1.0
        }));
    p
}

#[test]
fn render_with_dense_hold_and_mute_lanes_neither_allocates_nor_frees() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    unmeasured(|| tx.set_plan(dense_step_plan(1))).unwrap();
    tx.send(Command::SetLoop { on: true }).unwrap();
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let mut allocated = 0;
    let mut freed = 0;
    let mut sum = 0.0f32;
    for i in 0..300u32 {
        // Plan Tausch, Seek, Schleife an und aus, Stop und Play zwischen den dichten Stufen.
        unmeasured(|| {
            if i % 8 == 0 {
                tx.set_plan(dense_step_plan(i + 2)).unwrap();
            }
            if i % 5 == 0 {
                tx.send(Command::Seek {
                    tick: u64::from(i * 1311 % 30_000),
                })
                .unwrap();
            }
            if i % 11 == 0 {
                tx.send(Command::SetLoop { on: i % 22 == 0 }).unwrap();
            }
            if i % 13 == 0 {
                tx.send(Command::Stop).unwrap();
            }
            if i % 13 == 2 {
                tx.send(Command::Play).unwrap();
            }
        });
        let (a, f) = (allocs(), frees());
        engine.render(&mut small);
        engine.render(&mut large);
        allocated += allocs() - a;
        freed += frees() - f;
        sum += large.iter().map(|x| x.abs()).sum::<f32>();
    }
    assert_eq!(allocated, 0);
    assert_eq!(freed, 0);
    assert!(sum > 0.0 && sum.is_finite(), "es klingt: {sum}");
    unmeasured(|| tx.reclaim());
}

/// Ein fremdes Instrument in der Kette einer Spur: Noten, Transport, Loslassen und Wechsel der
/// Instanz.
#[test]
fn external_instruments_neither_allocate_nor_free() {
    use rustdaw_engine::{
        ExternalFx, ExternalNote, ExternalTransport, InsertTarget, PlanKey, PlanLane, PlanPoint,
        PlanTap, PlanTarget, PlanTrack,
    };
    use rustdaw_model::PointCurve;
    struct Tone {
        token: u64,
        level: f32,
    }
    impl ExternalFx for Tone {
        fn token(&self) -> u64 {
            self.token
        }
        fn latency_samples(&self) -> usize {
            64
        }
        fn takes_notes(&self) -> bool {
            true
        }
        fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
            left.fill(self.level);
            right.fill(self.level);
        }
        fn process_keyed(
            &mut self,
            left: &mut [f32],
            right: &mut [f32],
            key: Option<(&[f32], &[f32])>,
        ) {
            self.process(left, right);
            if let Some((l, _)) = key {
                left.copy_from_slice(l);
            }
        }
        fn tap(&mut self, _output: usize, left: &mut [f32], right: &mut [f32]) {
            left.fill(self.level);
            right.fill(self.level);
        }
        fn note(&mut self, note: ExternalNote) {
            self.level = if note.on { 0.1 } else { 0.0 };
        }
        fn all_notes_off(&mut self) {
            self.level = 0.0;
        }
        fn set_param(&mut self, _id: u32, value: f32) -> bool {
            self.level *= 1.0 - value * 0.01;
            true
        }
        fn set_transport(&mut self, _transport: ExternalTransport) {}
    }
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    let plan = |id: u32| {
        let mut p = note_plan(id);
        p.tracks = (0..3)
            .map(|i| PlanTrack {
                inserts: Some(i),
                ..PlanTrack::default()
            })
            .collect();
        // Die Kabel wechseln mit jedem Plan.
        let other = 1 + id as usize % 2;
        p.keys = vec![PlanKey {
            track: other,
            slot: 1,
            source: 0,
        }];
        p.taps = vec![PlanTap {
            track: 0,
            slot: 1,
            output: 2,
            target: other,
        }];
        p.lanes = (0..3)
            .map(|track| PlanLane {
                id: track as u32,
                target: PlanTarget::External {
                    track,
                    slot: 1,
                    param: 5,
                },
                points: Box::new([0, 9000].map(|sample| PlanPoint {
                    sample,
                    value: sample as f32 / 9000.0,
                    curve: PointCurve::Linear,
                })),
                scale: None,
            })
            .collect();
        p
    };
    unmeasured(|| tx.set_plan(plan(1))).unwrap();
    tx.send(Command::SetLoop { on: true }).unwrap();
    tx.send(Command::Play).unwrap();
    let mut buf = vec![0.0f32; 2 * 700];
    engine.render(&mut buf);
    let (mut allocated, mut freed, mut sum) = (0, 0, 0.0f32);
    for i in 0..200u32 {
        unmeasured(|| {
            if i % 9 == 0 {
                let fx = Box::new(Tone {
                    token: u64::from(i),
                    level: 0.0,
                });
                let chain = InsertTarget::Plan(i as usize % 3);
                tx.install_external(chain, 1, fx).unwrap();
            }
            if i % 7 == 0 {
                tx.set_plan(plan(i + 2)).unwrap();
            }
            if i % 13 == 0 {
                tx.send(Command::Stop).unwrap();
                tx.send(Command::Play).unwrap();
            }
        });
        let (a, f) = (allocs(), frees());
        engine.render(&mut buf);
        allocated += allocs() - a;
        freed += frees() - f;
        sum += buf.iter().map(|s| s.abs()).sum::<f32>();
    }
    assert_eq!((allocated, freed), (0, 0));
    assert!(sum > 0.0);
    unmeasured(|| tx.reclaim());
}

/// Sampler mit Noten, Werten im Betrieb und Plaenen, die ein anderes Sample bringen.
#[test]
fn samplers_neither_allocate_nor_free() {
    use rustdaw_dsp::player_table::player_params;
    use rustdaw_dsp::sample_player::Sample;
    use rustdaw_engine::{PlanInstrument, PlanTrackValue};
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    let files: Vec<_> = (1..4)
        .map(|k| {
            let x: Vec<f32> = (0..9_000)
                .map(|i| (i as f32 * 0.02 * k as f32).sin())
                .collect();
            std::sync::Arc::new(Sample::new(&x, &x, 1.0, x.len()))
        })
        .collect();
    let next = |id: u32| {
        let mut p = note_plan(id);
        for (i, t) in p.tracks.iter_mut().enumerate() {
            let mode = (i % 3) as f32;
            t.instrument = Some(PlanInstrument::Sampler(player_params(&[mode])));
            // Mal ein neues, mal dasselbe, mal keines.
            let file = files.get((id as usize + i) % 5).cloned();
            p.samples.push(file);
        }
        p
    };
    unmeasured(|| tx.set_plan(next(1))).unwrap();
    tx.send(Command::SetLoop { on: true }).unwrap();
    tx.send(Command::Play).unwrap();
    let mut out = vec![0.0f32; 2 * 700];
    engine.render(&mut out);
    let (mut allocated, mut freed, mut sum) = (0, 0, 0.0);
    for i in 0..300u32 {
        unmeasured(|| {
            if i % 3 == 0 {
                tx.set_plan(next(i / 2 + 2)).unwrap();
            }
            let x = (i % 7) as f32 / 7.0;
            let knobs = player_params(&[(i % 3) as f32, 50.0, 0.0, x * 0.5, 1.0 - x * 0.4]);
            let sampler = Some(PlanInstrument::Sampler(knobs));
            let value = PlanTrackValue::Instrument(sampler.filter(|_| i % 5 > 0));
            let track = (i % 4) as usize;
            tx.send(Command::SetPlanTrack { track, value }).unwrap();
        });
        let (a, f) = (allocs(), frees());
        engine.render(&mut out);
        allocated += allocs() - a;
        freed += frees() - f;
        sum += out.iter().map(|s| s.abs()).sum::<f32>();
        unmeasured(|| tx.reclaim());
    }
    assert_eq!(allocated, 0);
    assert_eq!(freed, 0);
    assert!(sum > 0.0, "die Sampler klingen");
}
