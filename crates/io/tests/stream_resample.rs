//! Resampling im Lese Thread (ADR 0026, Nachtrag "Resampling im Strom"): eine Datei, deren Rate
//! von der Zielrate abweicht, wird gestreamt und dabei gewandelt. Der Strom liefert dieselben
//! Frames wie der Lader im Speicher (`load_audio`), auch nach Suchen und über `read_span_resampled`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use rustdaw_io::{DiskStream, StreamReader, load_audio, read_span_resampled, resampled_frames};

/// Größte erlaubte Abweichung zwischen Strom und Speicher Lader (Betrag je Sample). Der Strom
/// rechnet mit demselben FFT Resampler und denselben Einheiten, die Abweichung ist 0.
const TOLERANCE: f32 = 0.0;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Eine WAV Datei mit zwei verschiedenen, mehrstimmigen Signalen (Float, `channels` Kanäle).
fn temp_wav(frames: usize, rate: u32, channels: u16) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let path = std::env::temp_dir().join(format!(
        "rustdaw-streamresample-{}-{}.wav",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let spec = hound::WavSpec {
        channels,
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(&path, spec).unwrap();
    for i in 0..frames {
        let t = i as f32 / rate as f32;
        for c in 0..channels {
            let f = 220.0 * (1.0 + c as f32 * 0.37);
            let v = 0.4 * (std::f32::consts::TAU * f * t).sin()
                + 0.2 * (std::f32::consts::TAU * f * 5.3 * t).sin()
                + 0.1 * (((i * 7919 + c as usize * 31) % 2000) as f32 / 1000.0 - 1.0);
            w.write_sample(v).unwrap();
        }
    }
    w.finalize().unwrap();
    path
}

/// Was der Lader im Speicher liefert, verschränkt.
fn reference(path: &Path, rate: u32) -> Vec<f32> {
    let b = load_audio(path, rate).unwrap();
    b.left
        .iter()
        .zip(&b.right)
        .flat_map(|(l, r)| [*l, *r])
        .collect()
}

fn read_frames(r: &mut StreamReader, frames: usize) -> Vec<f32> {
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

/// Größte Abweichung, `f32::INFINITY` bei ungleicher Länge.
fn max_err(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() {
        return f32::INFINITY;
    }
    a.iter()
        .zip(b)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max)
}

fn assert_close(got: &[f32], expect: &[f32], what: &str) {
    assert_eq!(got.len(), expect.len(), "{what}: Länge");
    let e = max_err(got, expect);
    assert!(e <= TOLERANCE, "{what}: Abweichung {e}");
}

/// Alle Formate in 44,1 kHz (Fixtures: vier Sekunden Stereo) und eine WAV Datei dazu.
fn sources() -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = ["s.flac", "s.mp3", "s.ogg"]
        .iter()
        .map(|n| (n.to_string(), fixture(n)))
        .collect();
    v.push(("wav".into(), temp_wav(60_001, 44_100, 2)));
    v
}

#[test]
fn length_equals_the_memory_loader_for_many_lengths_and_rates() {
    for (from, to) in [
        (44_100, 48_000),
        (48_000, 44_100),
        (44_100, 96_000),
        (22_050, 48_000),
    ] {
        for frames in [
            1usize, 2, 100, 293, 294, 295, 1023, 1024, 1025, 5_000, 44_100, 100_003,
        ] {
            let path = temp_wav(frames, from, 2);
            let expect = load_audio(&path, to).unwrap().left.len() as u64;
            assert_eq!(
                resampled_frames(frames as u64, from, to).unwrap(),
                expect,
                "{from}->{to}, {frames} Frames"
            );
            let (rate, n) = DiskStream::probe_resampled(&path, to).unwrap();
            assert_eq!((rate, n), (from, expect), "{from}->{to}, {frames} Frames");
            let (stream, _r) = DiskStream::open_resampled(&path, 0.2, to).unwrap();
            assert_eq!(stream.frames(), expect);
            assert_eq!(stream.sample_rate(), to);
            std::fs::remove_file(path).ok();
        }
    }
}

#[test]
fn equal_rate_is_unchanged() {
    let path = fixture("s.flac");
    assert_eq!(resampled_frames(1234, 44_100, 44_100).unwrap(), 1234);
    let expect = reference(&path, 44_100);
    let (stream, mut r) = DiskStream::open_resampled(&path, 0.2, 44_100).unwrap();
    assert_eq!(stream.frames(), expect.len() as u64 / 2);
    assert_eq!(read_frames(&mut r, expect.len() / 2), expect);
}

#[test]
fn full_stream_44k_at_48k_equals_the_memory_loader() {
    for (name, path) in sources() {
        let expect = reference(&path, 48_000);
        let (stream, mut r) = DiskStream::open_resampled(&path, 0.2, 48_000).unwrap();
        assert_eq!(stream.frames(), expect.len() as u64 / 2, "{name}");
        let got = read_frames(&mut r, expect.len() / 2);
        assert_close(&got, &expect, &name);
        // Dateiende: nichts mehr, und kein Unterlauf dafür.
        let before = stream.underruns();
        assert_eq!(r.read(&mut [0.0; 64]), 0, "{name}");
        assert_eq!(
            stream.underruns(),
            before,
            "{name}: Ende ist kein Unterlauf"
        );
    }
}

#[test]
fn downsampling_mono_and_surplus_rates_equal_the_memory_loader() {
    for (frames, from, to, ch) in [
        (90_000usize, 48_000u32, 44_100u32, 2u16),
        (40_000, 44_100, 48_000, 1),
        (30_000, 44_100, 96_000, 2),
        (30_000, 96_000, 44_100, 2),
        (20_000, 22_050, 48_000, 1),
    ] {
        let path = temp_wav(frames, from, ch);
        let expect = reference(&path, to);
        let (_s, mut r) = DiskStream::open_resampled(&path, 0.2, to).unwrap();
        let got = read_frames(&mut r, expect.len() / 2);
        assert_close(&got, &expect, &format!("{from}->{to} ch{ch}"));
        std::fs::remove_file(path).ok();
    }
}

#[test]
fn short_files_equal_the_memory_loader() {
    for frames in [1usize, 2, 50, 293, 294, 1000, 1025] {
        let path = temp_wav(frames, 44_100, 2);
        let expect = reference(&path, 48_000);
        let (_s, mut r) = DiskStream::open_resampled(&path, 0.2, 48_000).unwrap();
        let got = read_frames(&mut r, expect.len() / 2);
        assert_eq!(r.read(&mut [0.0; 8]), 0, "{frames} Frames: Ende");
        assert_close(&got, &expect, &format!("{frames} Frames"));
        std::fs::remove_file(path).ok();
    }
}

#[test]
fn seek_is_accurate_after_resampling() {
    for (name, path) in sources() {
        let expect = reference(&path, 48_000);
        let total = expect.len() / 2;
        let (stream, mut r) = DiskStream::open_resampled(&path, 0.2, 48_000).unwrap();
        assert_close(&read_frames(&mut r, 100), &expect[..200], &name);
        // Vorwärts, rückwärts, über Einheiten (320 Frames) und Blöcke (2 048) und kurz vor dem
        // Ende.
        for target in [
            0usize,
            1,
            159,
            160,
            319,
            320,
            321,
            639,
            640,
            2047,
            2048,
            9_999,
            48_000,
            5_000,
            333,
            total - 900,
            total - 1,
        ] {
            stream.seek(target as u64);
            let end = (target + 3_000).min(total);
            let got = read_frames(&mut r, end - target);
            assert_close(
                &got,
                &expect[target * 2..end * 2],
                &format!("{name} @ {target}"),
            );
        }
        stream.seek(total as u64);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(r.read(&mut [0.0; 64]), 0, "{name}");
        stream.seek(total as u64 + 100_000);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(r.read(&mut [0.0; 64]), 0, "{name}");
        // Danach lässt sich wieder zurückspringen.
        stream.seek(10);
        assert_close(&read_frames(&mut r, 50), &expect[20..120], &name);
    }
}

#[test]
fn dense_seek_grid_equals_the_memory_loader() {
    let path = temp_wav(60_000, 44_100, 2);
    let expect = reference(&path, 48_000);
    let total = expect.len() / 2;
    let (stream, mut r) = DiskStream::open_resampled(&path, 0.1, 48_000).unwrap();
    let mut worst = 0.0f32;
    for target in (0..total).step_by(4_999) {
        stream.seek(target as u64);
        let end = (target + 400).min(total);
        let got = read_frames(&mut r, end - target);
        worst = worst.max(max_err(&got, &expect[target * 2..end * 2]));
    }
    assert!(worst <= TOLERANCE, "größte Abweichung {worst}");
    std::fs::remove_file(path).ok();
}

#[test]
fn reader_seek_without_wake_reaches_the_position() {
    for (name, path) in sources() {
        let expect = reference(&path, 48_000);
        let (_s, mut r) = DiskStream::open_resampled(&path, 0.2, 48_000).unwrap();
        assert_close(&read_frames(&mut r, 50), &expect[..100], &name);
        r.seek(30_001);
        let end = Instant::now() + Duration::from_secs(20);
        while !r.poll() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(r.position(), 30_001, "{name}");
        assert_close(&read_frames(&mut r, 400), &expect[60_002..60_802], &name);
    }
}

#[test]
fn read_span_equals_the_memory_loader_and_the_stream() {
    for (name, path) in sources() {
        let expect = reference(&path, 48_000);
        let total = expect.len() / 2;
        for (start, frames) in [
            (0usize, 500usize),
            (1_000, 12_000),
            (47_999, 3_000),
            (319, 2),
        ] {
            let (l, r) = read_span_resampled(&path, 48_000, start as u64, frames).unwrap();
            assert_eq!(l.len(), frames, "{name} @ {start}");
            let inter: Vec<f32> = l.iter().zip(&r).flat_map(|(l, r)| [*l, *r]).collect();
            assert_close(
                &inter,
                &expect[start * 2..(start + frames) * 2],
                &format!("{name} @ {start}"),
            );
        }
        // Am Ende gekürzt, dahinter leer.
        let (l, r) = read_span_resampled(&path, 48_000, total as u64 - 100, 500).unwrap();
        assert_eq!((l.len(), r.len()), (100, 100), "{name}");
        assert!(
            read_span_resampled(&path, 48_000, total as u64 + 10, 500)
                .unwrap()
                .0
                .is_empty()
        );
    }
}

#[test]
fn rejects_missing_file_and_zero_rate() {
    assert!(DiskStream::open_resampled("/nonexistent/x.wav", 0.1, 48_000).is_err());
    let path = temp_wav(1_000, 44_100, 2);
    assert!(DiskStream::open_resampled(&path, 0.1, 0).is_err());
    assert!(DiskStream::probe_resampled(&path, 0).is_none());
    assert!(read_span_resampled(&path, 0, 0, 10).is_err());
    assert!(resampled_frames(10, 0, 48_000).is_err());
    std::fs::remove_file(path).ok();
}
