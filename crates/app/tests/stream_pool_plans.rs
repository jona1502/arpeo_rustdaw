//! Gestreamte Pläne teilen sich den Pool der Lese Threads (Issue #299, #300, #302): viele Bereiche
//! und viele Plan Wechsel belegen keine zusätzlichen Threads, laufende Bereiche klingen nach dem
//! Tausch weiter wie im Speicher, auch hinter Index 64. Eigener Prozess, damit die Thread Zahl
//! stimmt.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use rustdaw_app::clip_loader::Source;
use rustdaw_app::plan_build::build_plan;
use rustdaw_app::stream_source::StreamInfo;
use rustdaw_engine::{ClipAudio, Command, demo_engine};
use rustdaw_io::{AudioBuffer, WavFormat, load_audio, write_wav};
use rustdaw_model::{AssetId, Clip, ClipContent, Fades, Project, Rgb, Tick, Track, TrackKind};

/// Niedrige Rate, damit 70 Ringe von 2 s schnell gefüllt sind.
const SR: u32 = 8_000;
const FILE_FRAMES: usize = 4 * SR as usize;
/// Mehr als die 64 Zellen, die die alte Übergabe schaffte.
const REGIONS: usize = 70;

fn fixture() -> (PathBuf, PathBuf) {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "arpeo-poolplans-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let left: Vec<f32> = (0..FILE_FRAMES)
        .map(|i| 0.02 * (((i * 31) % 211) as f32 / 211.0 - 0.5))
        .collect();
    let right = left.iter().map(|v| v * -0.7).collect();
    let buf = AudioBuffer {
        sample_rate: SR,
        left,
        right,
    };
    let path = dir.join("long.wav");
    write_wav(&path, &buf, WavFormat::Float32).unwrap();
    (dir, path)
}

/// `n` Clips, die alle zugleich spielen, jeder mit eigenem Offset (also eigenem Strom).
fn project(n: usize) -> Project {
    let mut p = Project::new("pool");
    p.tempo_map.set_tempo(Tick::ZERO, 120.0);
    let id = p.next_track_id();
    p.tracks
        .push(Track::new(id, "a", Rgb(1, 2, 3), TrackKind::Audio));
    for i in 0..n {
        let id = p.next_clip_id();
        p.tracks[0].clips.push(Clip {
            comp_of: None,
            id,
            start: Tick(0),
            length: Tick(4800),
            offset: Tick(i as u64 * 5),
            name: "c".into(),
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset: AssetId(1),
                gain_db: -30.0,
                fades: Fades::NONE,
            },
        });
    }
    p
}

/// Zahl der Threads dieses Prozesses, deren Name mit `arpeo-diskstream` beginnt (der Kernel kürzt
/// ihn auf 15 Zeichen).
#[cfg(target_os = "linux")]
fn stream_threads() -> usize {
    std::fs::read_dir("/proc/self/task")
        .unwrap()
        .filter_map(Result::ok)
        .filter(|t| {
            std::fs::read_to_string(t.path().join("comm"))
                .is_ok_and(|n| n.starts_with("arpeo-diskstrea"))
        })
        .count()
}

/// Ohne `/proc` zählt hier niemand, der Rest der Tests gilt trotzdem.
#[cfg(not(target_os = "linux"))]
fn stream_threads() -> usize {
    0
}

/// Rendert wie eine Soundkarte im Takt: Stücke von 500 Frames mit Pause dazwischen, damit der
/// Pool die Ringe nachfüllen kann, wie er es bei Echtzeit täte (ein Offline Lauf ohne Pause
/// überholte ihn).
fn render(e: &mut rustdaw_engine::Engine, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; 2 * frames];
    for b in out.chunks_mut(2 * 500) {
        e.render(b);
        std::thread::sleep(Duration::from_millis(30));
    }
    out
}

/// Index des ersten Unterschieds (in Frames), `None` wenn beide gleich sind.
fn first_diff(a: &[f32], b: &[f32]) -> Option<usize> {
    a.iter().zip(b).position(|(x, y)| x != y).map(|i| i / 2)
}

/// Spielt, tauscht den Plan mitten im Lauf, springt, und liefert alles Gerenderte.
fn session(path: &PathBuf, streamed: bool, swaps: usize) -> Vec<f32> {
    let p = project(REGIONS);
    let source = if streamed {
        Source::Stream(StreamInfo {
            path: path.clone(),
            frames: FILE_FRAMES as u64,
            rate: SR,
        })
    } else {
        let b = load_audio(path, SR).unwrap();
        Source::Memory(Arc::new(ClipAudio::new(b.left, b.right)))
    };
    let plan = |id| Box::new(build_plan(id, SR, &p, &[], |_| Some(source.clone())));
    let (mut e, mut tx) = demo_engine(SR as f32);
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.set_plan(plan(1)).unwrap();
    e.render(&mut [0.0; 2]);
    // Die Pool Threads füllen die Ringe.
    std::thread::sleep(Duration::from_millis(1500));
    tx.send(Command::Play).unwrap();
    let mut out = render(&mut e, 4_000);
    for k in 0..swaps {
        tx.set_plan(plan(2 + k as u32)).unwrap();
        out.extend(render(&mut e, 4_000));
        tx.reclaim();
        if streamed {
            assert!(stream_threads() <= 4, "{} Lese Threads", stream_threads());
        }
    }
    tx.send(Command::Seek { tick: 480 }).unwrap();
    out.extend(render(&mut e, 1_000));
    std::thread::sleep(Duration::from_millis(300));
    out.extend(render(&mut e, 6_000));
    out
}

#[test]
fn swaps_keep_running_regions_going_and_threads_constant() {
    let (dir, path) = fixture();
    let mem = session(&path, false, 3);
    let streamed = session(&path, true, 3);
    assert_eq!(mem.len(), streamed.len());
    assert!(mem.iter().map(|v| v.abs()).sum::<f32>() > 10.0);
    // Vor dem ersten Tausch, nach jedem Tausch (Überblendung ausgenommen) und nach dem Sprung
    // (Suche und Aufholen ausgenommen) klingt der Strom wie der Speicher.
    let swap = |k: usize| (4_000 + k * 4_000) * 2;
    assert_eq!(
        first_diff(&mem[..swap(0)], &streamed[..swap(0)]),
        None,
        "vor dem Tausch"
    );
    for k in 0..3 {
        let (from, to) = (swap(k) + 2 * 400, swap(k + 1));
        assert_eq!(
            first_diff(&mem[from..to], &streamed[from..to]).map(|i| i + from / 2),
            None,
            "nach Tausch {k}"
        );
    }
    let after_seek = swap(3) + 2 * 1_000 + 2 * 2_000;
    assert_eq!(
        first_diff(&mem[after_seek..], &streamed[after_seek..]).map(|i| i + after_seek / 2),
        None,
        "nach dem Sprung"
    );
    assert!(stream_threads() <= 4);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn building_and_dropping_many_plans_leaves_no_threads_behind() {
    let (dir, path) = fixture();
    let p = project(300);
    let source = Source::Stream(StreamInfo {
        path,
        frames: FILE_FRAMES as u64,
        rate: SR,
    });
    let t = Instant::now();
    let plans: Vec<_> = (0..5)
        .map(|id| build_plan(id, SR, &p, &[], |_| Some(source.clone())))
        .collect();
    let built = t.elapsed();
    assert!(plans.iter().all(|p| p.regions.len() == 300));
    assert!(stream_threads() <= 4, "{} Lese Threads", stream_threads());
    let t = Instant::now();
    drop(plans);
    assert!(
        t.elapsed() < Duration::from_millis(50),
        "Drop von 1500 Strömen: {:?} (Bau {built:?})",
        t.elapsed()
    );
    assert!(stream_threads() <= 4);
    std::fs::remove_dir_all(dir).ok();
}
