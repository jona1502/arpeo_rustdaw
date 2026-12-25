//! Viele Datenströme teilen sich wenige Lese Threads (Issue #299) und das Verwerfen eines Stroms
//! wartet auf keinen Thread (Issue #300). Eigener Prozess, damit die Thread Zahl stimmt.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rustdaw_io::{DiskStream, StreamReader, load_audio};

const RATE: u32 = 44_100;
const FRAMES: usize = 30_000;
/// Obergrenze der Lese Threads des Pools.
const MAX_THREADS: usize = 4;

fn temp_wav() -> PathBuf {
    let path = std::env::temp_dir().join(format!("arpeo-streampool-{}.wav", std::process::id()));
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(&path, spec).unwrap();
    for i in 0..FRAMES {
        w.write_sample(((i * 7) % 2000) as f32 / 1000.0 - 1.0)
            .unwrap();
        w.write_sample(((i * 3) % 2000) as f32 / 1000.0 - 1.0)
            .unwrap();
    }
    w.finalize().unwrap();
    path
}

/// Die Tests zählen Threads des ganzen Prozesses und laufen darum nacheinander.
static SERIAL: Mutex<()> = Mutex::new(());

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

fn read_all(r: &mut StreamReader, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0; frames * 2];
    let mut got = 0;
    let end = Instant::now() + Duration::from_secs(20);
    while got < frames && Instant::now() < end {
        let n = r.read(&mut out[got * 2..]);
        got += n;
        if n == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    out.truncate(got * 2);
    out
}

fn reference(path: &Path) -> Vec<f32> {
    let b = load_audio(path, RATE).unwrap();
    b.left
        .iter()
        .zip(&b.right)
        .flat_map(|(l, r)| [*l, *r])
        .collect()
}

#[test]
fn many_streams_share_a_few_threads_and_deliver_their_data() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let path = temp_wav();
    let expect = reference(&path);
    let mut streams = Vec::new();
    for _ in 0..80 {
        streams.push(DiskStream::open(&path, 0.1).unwrap());
    }
    assert!(
        stream_threads() <= MAX_THREADS,
        "{} Lese Threads für 80 Ströme",
        stream_threads()
    );
    for (_, reader) in &mut streams {
        assert_eq!(read_all(reader, FRAMES), expect);
    }
    // Wiederholtes Öffnen und Verwerfen lässt keine Threads zurück.
    for _ in 0..10 {
        let round: Vec<_> = (0..40)
            .map(|_| DiskStream::open(&path, 0.1).unwrap())
            .collect();
        drop(round);
    }
    drop(streams);
    assert!(
        stream_threads() <= MAX_THREADS,
        "{} Threads",
        stream_threads()
    );
    std::fs::remove_file(path).ok();
}

#[test]
fn dropping_many_streams_does_not_wait_for_threads() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let path = temp_wav();
    let streams: Vec<_> = (0..200)
        .map(|_| DiskStream::open(&path, 0.1).unwrap())
        .collect();
    let t = Instant::now();
    drop(streams);
    let took = t.elapsed();
    assert!(
        took < Duration::from_millis(5),
        "Drop von 200 Strömen: {took:?}"
    );
    std::fs::remove_file(path).ok();
}
