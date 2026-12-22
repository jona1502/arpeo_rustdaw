//! Dauertest nach TECHSTACK: 64 Spuren mit Clips, Inserts, Sends und Automation rendern offline
//! ueber eine einstellbare Dauer (Issue #312). Er ist `#[ignore]` und laeuft in der naechtlichen CI
//! (`.github/workflows/nightly.yml`, dort `ARPEO_SOAK_SECS=1800`).
//!
//! Aufruf: `ARPEO_SOAK_SECS=20 cargo test -p rustdaw-engine --release --test soak -- --ignored`.
//! Ohne die Variable laufen 60 Sekunden Audio.
//!
//! Geprueft wird: keine Allokation im Render (zaehlender Allokator wie in `no_alloc`), keine NaN
//! oder Inf Werte, der Pegel bleibt begrenzt, und der Speicher (RSS aus `/proc/self/statm`)
//! waechst nach dem Aufwaermen um hoechstens 10 Prozent.

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, INSERT_SLOTS, InsertKind, InsertTarget,
    LANE_SILENT_DB, Plan, PlanLane, PlanPoint, PlanSend, PlanTarget, PlanTrack, TempoTable,
    demo_engine,
};
use rustdaw_model::PointCurve;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Arc;

struct Counting;

thread_local! {
    static ALLOCS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn allocs() -> usize {
    ALLOCS.with(std::cell::Cell::get)
}

fn count() {
    ALLOCS.with(|a| a.set(a.get() + 1));
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static A: Counting = Counting;

const SR: u32 = 48_000;
const TRACKS: usize = 64;
/// Laenge der Schleife in Sekunden: der Plan wiederholt sie, die Quellen bleiben klein.
const LOOP_SECS: u64 = 8;
const BLOCK: usize = 512;
/// Obergrenze des Pegels: 64 Quellen zu je 0,05 ergaeben ungebremst 3,2, der Master begrenzt.
const PEAK_LIMIT: f32 = 4.0;
const WARMUP_SECS: u64 = 5;

/// Resident Set Size in Bytes aus `/proc/self/statm`.
fn rss_bytes() -> u64 {
    let s = std::fs::read_to_string("/proc/self/statm").expect("/proc/self/statm");
    let pages: u64 = s
        .split_whitespace()
        .nth(1)
        .and_then(|p| p.parse().ok())
        .expect("RSS Seiten");
    pages * 4096
}

fn soak_secs() -> u64 {
    std::env::var("ARPEO_SOAK_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|&s| s > 0)
        .unwrap_or(60)
}

/// Ein Rauschen aus einem kleinen Zufallsgenerator, je Spur ein anderer Startwert.
fn source(seed: u32) -> Arc<ClipAudio> {
    let mut x = seed.wrapping_mul(2_654_435_761) | 1;
    let len = (LOOP_SECS * u64::from(SR)) as usize;
    let data = (0..len)
        .map(|i| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let noise = (x as f32 / u32::MAX as f32) * 2.0 - 1.0;
            let tone = (i as f32 * 0.01 * (1 + seed % 5) as f32).sin();
            0.03 * (0.5 * noise + tone)
        })
        .collect();
    Arc::new(ClipAudio::mono(data))
}

fn point(sample: u64, value: f32) -> PlanPoint {
    PlanPoint {
        sample,
        value,
        curve: PointCurve::Linear,
    }
}

fn lane(id: u32, target: PlanTarget, lo: f32, hi: f32) -> PlanLane {
    let end = LOOP_SECS * u64::from(SR);
    PlanLane {
        id,
        target,
        points: vec![point(0, lo), point(end / 2, hi), point(end, lo)].into_boxed_slice(),
        scale: None,
    }
}

fn plan() -> Box<Plan> {
    let end = LOOP_SECS * u64::from(SR);
    let mut p = Plan::new(1, SR);
    p.tempo = TempoTable::constant(1.0);
    // Die Spuren 56 bis 63 sind Busse, in die die ersten 56 Spuren senden.
    p.tracks = (0..TRACKS)
        .map(|i| {
            let mut t = PlanTrack {
                gain: 0.5,
                pan: ((i % 9) as f32 - 4.0) / 4.0,
                inserts: Some(i),
                ..PlanTrack::default()
            };
            if i < 56 {
                t.sends[0] = Some(PlanSend {
                    target: 56 + i % 8,
                    level: 0.3,
                    pre_fader: i % 2 == 0,
                    pan: 0.0,
                });
            }
            t
        })
        .collect();
    // Vier verschiedene Quellen, von den Spuren geteilt (je Spur ein eigener Bereich).
    let sources: Vec<_> = (0..4).map(|s| source(s + 1)).collect();
    p.regions = (0..TRACKS)
        .map(|i| AudioRegion {
            fade: Default::default(),
            start_sample: 0,
            len_samples: end,
            source_offset_samples: 0,
            gain: 1.0,
            track: i,
            audio: Arc::clone(&sources[i % 4]),
            stream_slot: None,
        })
        .collect();
    p.loop_range = Some((0, end));
    let mut lanes = Vec::new();
    for i in 0..16usize {
        lanes.push(lane(
            1 + i as u32,
            PlanTarget::TrackVolume(i),
            LANE_SILENT_DB / 2.0,
            -3.0,
        ));
    }
    for i in 16..32usize {
        lanes.push(lane(1 + i as u32, PlanTarget::TrackPan(i), -1.0, 1.0));
    }
    lanes.push(lane(
        100,
        PlanTarget::Send { track: 0, slot: 0 },
        -30.0,
        -6.0,
    ));
    lanes.push(lane(101, PlanTarget::MasterVolume, -6.0, 0.0));
    p.lanes = lanes;
    Box::new(p)
}

fn setup() -> (Engine, CommandSender) {
    let (mut e, mut tx) = demo_engine(SR as f32);
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.set_plan(plan()).unwrap();
    // Inserts auf jeder Spur: ein Limiter und jede dritte Spur zusaetzlich ein Kompressor.
    let mut scratch = vec![0.0f32; 2 * BLOCK];
    let kinds = [InsertKind::Limiter, InsertKind::Compressor];
    for track in 0..TRACKS {
        let used = if track % 3 == 0 { 2 } else { 1 };
        for (slot, kind) in kinds
            .iter()
            .copied()
            .enumerate()
            .take(used.min(INSERT_SLOTS))
        {
            let cmd = Command::SetInsertKind {
                target: InsertTarget::Plan(track),
                slot,
                kind: Some(kind),
            };
            while tx.send(cmd).is_err() {
                e.render(&mut scratch);
            }
        }
    }
    tx.send(Command::Play).unwrap();
    (e, tx)
}

#[test]
#[ignore = "Dauertest, siehe ARPEO_SOAK_SECS"]
fn sixty_four_tracks_render_without_alloc_nan_or_leak() {
    let secs = soak_secs();
    let (mut engine, _tx) = setup();
    let mut buf = vec![0.0f32; 2 * BLOCK];
    let blocks_per_sec = u64::from(SR) as usize / BLOCK;

    // Aufwaermen: Plan uebernehmen, Effekte anlegen, Seiten anfassen.
    for _ in 0..WARMUP_SECS as usize * blocks_per_sec {
        engine.render(&mut buf);
    }
    let rss_start = rss_bytes();
    let mut render_allocs = 0usize;
    let mut peak = 0.0f32;
    let mut rendered = 0u64;
    let mut next_report = 0u64;

    let total_blocks = secs * blocks_per_sec as u64;
    for _ in 0..total_blocks {
        let before = allocs();
        engine.render(&mut buf);
        render_allocs += allocs() - before;
        rendered += 1;
        let mut block_peak = 0.0f32;
        let mut finite = true;
        for &s in &buf {
            finite &= s.is_finite();
            block_peak = block_peak.max(s.abs());
        }
        assert!(finite, "NaN oder Inf im Block {rendered}");
        peak = peak.max(block_peak);
        assert!(
            block_peak <= PEAK_LIMIT,
            "Pegel {block_peak} im Block {rendered}"
        );
        if rendered >= next_report {
            next_report += 60 * blocks_per_sec as u64;
            eprintln!(
                "soak: {} s von {secs} s, Spitze {peak:.3}, RSS {} MiB",
                rendered / blocks_per_sec as u64,
                rss_bytes() >> 20
            );
        }
    }

    let rss_end = rss_bytes();
    eprintln!(
        "soak fertig: {secs} s, Spitze {peak:.3}, RSS {} -> {} MiB",
        rss_start >> 20,
        rss_end >> 20
    );
    assert!(peak > 0.0, "der Plan war still");
    assert_eq!(render_allocs, 0, "Allokation im Render");
    assert!(
        rss_end as f64 <= rss_start as f64 * 1.10,
        "Speicher waechst: {rss_start} -> {rss_end} Bytes"
    );
}
