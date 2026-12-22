//! Messung fuer das Spurlimit (Issue #298): Speicher beim Anlegen und Laufzeit des Callbacks.
//!
//! Beides ist `#[ignore]`, die Zahlen haengen vom Rechner ab. Aufruf:
//! `cargo test -p rustdaw-engine --release --test track_limit_bench -- --ignored --nocapture
//! --test-threads=1`. Die Werte stehen in ADR 0053 und 0055.

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, InsertKind, InsertTarget,
    PLAN_MIX_TRACKS, Plan, PlanTrack, TempoTable, demo_engine,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

/// Zaehlt die Bytes, die gerade belegt sind, und den Hoechststand.
struct Tracking;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Tracking {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let now = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        PEAK.fetch_max(now, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // Wie ohne Zaehler: Nullen vom System, die Seiten entstehen erst beim Beschreiben.
        let now = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        PEAK.fetch_max(now, Ordering::Relaxed);
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if new_size >= layout.size() {
            let now = LIVE.fetch_add(new_size - layout.size(), Ordering::Relaxed) + new_size
                - layout.size();
            PEAK.fetch_max(now, Ordering::Relaxed);
        } else {
            LIVE.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
        }
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static A: Tracking = Tracking;

const SR: u32 = 48_000;
const BLOCK: usize = 128;
const LEN: usize = 2_000_000;

#[test]
#[ignore = "Messung, siehe Moduldoku"]
fn memory_reserved_by_the_engine() {
    let before = LIVE.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);
    let (engine, tx) = demo_engine(SR as f32);
    let after = LIVE.load(Ordering::Relaxed);
    let peak = PEAK.load(Ordering::Relaxed);
    eprintln!(
        "PLAN_MIX_TRACKS={PLAN_MIX_TRACKS}: Engine belegt {:.2} MiB, Spitze beim Anlegen {:.2} MiB",
        (after - before) as f64 / 1048576.0,
        (peak - before) as f64 / 1048576.0
    );
    drop((engine, tx));
}

fn send(e: &mut Engine, tx: &mut CommandSender, cmd: Command) {
    let mut scratch = vec![0.0f32; 2 * BLOCK];
    while tx.send(cmd).is_err() {
        e.render(&mut scratch);
    }
}

/// Engine mit `tracks` Spuren, einem Bereich je Spur und den Effekten `kinds` auf jeder Spur.
/// Mit `latent` bekommt die erste Spur dazu einen Begrenzer: alle anderen werden ausgeglichen
/// (ADR 0055).
fn setup(tracks: usize, kinds: &[InsertKind], latent: bool) -> (Engine, CommandSender) {
    let (mut e, mut tx) = demo_engine(SR as f32);
    let mut seed = 1u32;
    let noise: Vec<f32> = (0..LEN)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.1
        })
        .collect();
    let audio = Arc::new(ClipAudio::mono(noise));
    let mut p = Plan::new(1, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = (0..tracks)
        .map(|i| PlanTrack {
            inserts: (!kinds.is_empty() || (latent && i == 0)).then_some(i),
            ..PlanTrack::default()
        })
        .collect();
    p.regions = (0..tracks)
        .map(|track| AudioRegion {
            stream_slot: None,
            fade: Default::default(),
            start_sample: 0,
            len_samples: LEN as u64,
            source_offset_samples: 0,
            gain: 0.5,
            track,
            audio: Arc::clone(&audio),
        })
        .collect();
    for i in 0..tracks {
        for (slot, &kind) in kinds.iter().enumerate() {
            send(
                &mut e,
                &mut tx,
                Command::SetInsertKind {
                    target: InsertTarget::Plan(i),
                    slot,
                    kind: Some(kind),
                },
            );
        }
    }
    if latent {
        send(
            &mut e,
            &mut tx,
            Command::SetInsertKind {
                target: InsertTarget::Plan(0),
                slot: kinds.len(),
                kind: Some(InsertKind::Limiter),
            },
        );
    }
    tx.set_plan(Box::new(p)).unwrap();
    send(&mut e, &mut tx, Command::SetMaster(1.0));
    send(&mut e, &mut tx, Command::Play);
    (e, tx)
}

fn run(name: &str, tracks: usize, kinds: &[InsertKind], latent: bool) {
    if tracks > PLAN_MIX_TRACKS {
        eprintln!("{name}: uebersprungen ({tracks} Spuren > PLAN_MIX_TRACKS)");
        return;
    }
    let (mut e, _tx) = setup(tracks, kinds, latent);
    let mut out = vec![0.0f32; 2 * BLOCK];
    for _ in 0..200 {
        e.render(&mut out);
    }
    let budget = BLOCK as f64 / SR as f64 * 1e6;
    let blocks = 2_500;
    let mut best_mean = f64::MAX;
    let mut worst = (0.0f64, 0.0f64);
    for _ in 0..5 {
        let mut times = Vec::with_capacity(blocks);
        for _ in 0..blocks {
            let t = Instant::now();
            e.render(&mut out);
            times.push(t.elapsed().as_secs_f64() * 1e6);
        }
        let mean = times.iter().sum::<f64>() / blocks as f64;
        times.sort_by(f64::total_cmp);
        let p99 = times[blocks * 99 / 100];
        if mean < best_mean {
            best_mean = mean;
            worst = (p99, times[blocks - 1]);
        }
    }
    eprintln!(
        "{name}: {tracks} Spuren, Mittel {best_mean:.1} us ({:.2} %), p99 {:.1} us ({:.2} %), max {:.1} us, Budget {budget:.0} us",
        best_mean / budget * 100.0,
        worst.0,
        worst.0 / budget * 100.0,
        worst.1
    );
}

#[test]
#[ignore = "Messung, siehe Moduldoku"]
fn callback_cost_by_track_count() {
    eprintln!("PLAN_MIX_TRACKS={PLAN_MIX_TRACKS}");
    let fx = [InsertKind::Eq, InsertKind::Compressor];
    for tracks in [8, 64, 128] {
        run("nur Clips", tracks, &[], false);
        run("nur Clips, ein latenter Insert", tracks, &[], true);
    }
    for tracks in [8, 64, 100, 128] {
        run("EQ+Kompressor", tracks, &fx, false);
    }
    run("EQ+Kompressor, ein latenter Insert", 128, &fx, true);
}

/// Speicher des Prozesses, der wirklich belegt ist, in MiB (Linux).
fn resident_mib() -> f64 {
    let statm = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
    let pages: f64 = statm
        .split_whitespace()
        .nth(1)
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.0);
    pages * 4096.0 / 1048576.0
}

/// Die ersten Bloecke nach dem Einsetzen eines latenten Effekts beschreiben die Leitungen zum
/// ersten Mal: kommen dabei Seitenfehler im Callback zusammen (ADR 0055)?
#[test]
#[ignore = "Messung, siehe Moduldoku"]
fn first_blocks_after_inserting_a_latent_effect() {
    let before = resident_mib();
    let engine = demo_engine(SR as f32);
    eprintln!("Engine: {:.1} MiB resident", resident_mib() - before);
    drop(engine);
    for tracks in [16, 64, 128] {
        let mut worst = Vec::new();
        for _ in 0..7 {
            // Spur 0 hat eine Kette, noch ohne Effekt: die Leitungen sind unberuehrt.
            let (mut e, mut tx) = setup(tracks, &[], true);
            send(
                &mut e,
                &mut tx,
                Command::SetInsertKind {
                    target: InsertTarget::Plan(0),
                    slot: 0,
                    kind: None,
                },
            );
            let mut out = vec![0.0f32; 2 * BLOCK];
            for _ in 0..400 {
                e.render(&mut out);
            }
            let mut time = |e: &mut Engine, blocks: usize| {
                (0..blocks)
                    .map(|_| {
                        let t = Instant::now();
                        e.render(&mut out);
                        t.elapsed().as_secs_f64() * 1e6
                    })
                    .collect::<Vec<_>>()
            };
            send(
                &mut e,
                &mut tx,
                Command::SetInsertKind {
                    target: InsertTarget::Plan(0),
                    slot: 0,
                    kind: Some(InsertKind::Limiter),
                },
            );
            // 80 Bloecke beschreiben jede Leitung einmal ganz, danach ist alles da.
            let first = time(&mut e, 80);
            let mut later = time(&mut e, 80);
            later.sort_by(f64::total_cmp);
            worst.push((
                first[0],
                first.iter().copied().fold(0.0, f64::max),
                later[later.len() / 2],
            ));
        }
        worst.sort_by(|a, b| a.1.total_cmp(&b.1));
        let (first, max, median) = worst[worst.len() / 2];
        eprintln!(
            "{tracks} Spuren: erster Block {first:.0} us, schlechtester der ersten 80 {max:.0} us, danach Median {median:.0} us, Budget {:.0} us",
            BLOCK as f64 / SR as f64 * 1e6
        );
    }
}
