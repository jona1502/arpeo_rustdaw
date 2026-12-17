//! Streaming von FLAC, MP3 und OGG (ADR 0026, Nachtrag "Weitere Formate"): der Strom liefert
//! dieselben Frames wie der Lader im Speicher (`load_audio`), auch nach Suchen und über
//! `read_span`. Die Fixtures sind vier Sekunden Stereo mit je einem Sweep links und rechts.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rustdaw_io::{DiskStream, StreamReader, load_audio, read_span};

const RATE: u32 = 44_100;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Was der Lader im Speicher liefert, verschränkt.
fn reference(path: &Path) -> Vec<f32> {
    let b = load_audio(path, RATE).unwrap();
    b.left
        .iter()
        .zip(&b.right)
        .flat_map(|(l, r)| [*l, *r])
        .collect()
}

/// Liest bis `frames` Frames da sind, das Dateiende kommt oder die Zeit abläuft.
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

const ALL: [&str; 3] = ["s.flac", "s.mp3", "s.ogg"];

#[test]
fn probe_reports_rate_and_the_length_of_the_memory_loader() {
    for name in ALL {
        let path = fixture(name);
        let expect = reference(&path).len() as u64 / 2;
        let (rate, frames) = DiskStream::probe(&path).unwrap_or_else(|| panic!("{name}: probe"));
        assert_eq!(rate, RATE, "{name}");
        assert_eq!(frames, expect, "{name}: Länge");
        let (stream, _r) = DiskStream::open(&path, 0.5).unwrap();
        assert_eq!(stream.sample_rate(), RATE, "{name}");
        assert_eq!(stream.frames(), expect, "{name}");
    }
}

#[test]
fn full_stream_equals_the_memory_loader() {
    for name in ALL {
        let path = fixture(name);
        let expect = reference(&path);
        let (stream, mut r) = DiskStream::open(&path, 0.2).unwrap();
        let got = read_frames(&mut r, expect.len() / 2);
        assert_eq!(got.len(), expect.len(), "{name}: Frames bis zum Ende");
        assert_eq!(got, expect, "{name}");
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
fn seek_is_frame_exact() {
    for name in ALL {
        let path = fixture(name);
        let expect = reference(&path);
        let total = expect.len() / 2;
        let (stream, mut r) = DiskStream::open(&path, 0.2).unwrap();
        assert_eq!(read_frames(&mut r, 100), expect[..200], "{name}");
        // Vorwärts, rückwärts, über Paketgrenzen (576, 1152, 2048) und kurz vor dem Ende.
        for target in [
            0, 1, 575, 576, 1151, 1152, 2047, 2048, 9_999, 44_100, 100_000, 5_000,
        ] {
            stream.seek(target);
            let got = read_frames(&mut r, 3_000);
            let end = (target as usize + 3_000).min(total);
            assert_eq!(
                got,
                expect[target as usize * 2..end * 2],
                "{name} @ {target}"
            );
        }
        let near_end = total as u64 - 700;
        stream.seek(near_end);
        let got = read_frames(&mut r, 700);
        assert_eq!(got, expect[near_end as usize * 2..], "{name} nahe Ende");
        assert_eq!(r.read(&mut [0.0; 8]), 0, "{name}");
    }
}

#[test]
fn seek_to_the_end_and_beyond_ends_the_stream() {
    for name in ALL {
        let path = fixture(name);
        let total = reference(&path).len() as u64 / 2;
        let (stream, mut r) = DiskStream::open(&path, 0.2).unwrap();
        stream.seek(total + 50_000);
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(r.read(&mut [0.0; 64]), 0, "{name}");
        // Danach lässt sich wieder zurückspringen.
        stream.seek(10);
        assert_eq!(read_frames(&mut r, 10).len(), 20, "{name}");
    }
}

#[test]
fn reader_seek_without_wake_reaches_the_position() {
    for name in ALL {
        let path = fixture(name);
        let expect = reference(&path);
        let (_s, mut r) = DiskStream::open(&path, 0.2).unwrap();
        assert_eq!(read_frames(&mut r, 50), expect[..100], "{name}");
        r.seek(30_000);
        let end = Instant::now() + Duration::from_secs(20);
        while !r.poll() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(r.position(), 30_000, "{name}");
        assert_eq!(read_frames(&mut r, 400), expect[60_000..60_800], "{name}");
    }
}

#[test]
fn read_span_equals_the_memory_loader() {
    for name in ALL {
        let path = fixture(name);
        let expect = reference(&path);
        let total = expect.len() / 2;
        for (start, frames) in [(0usize, 500usize), (1_000, 12_000), (44_099, 3_000)] {
            let (l, r) = read_span(&path, start as u64, frames).unwrap();
            assert_eq!(l.len(), frames, "{name} @ {start}");
            let inter: Vec<f32> = l.iter().zip(&r).flat_map(|(l, r)| [*l, *r]).collect();
            assert_eq!(
                inter,
                expect[start * 2..(start + frames) * 2],
                "{name} @ {start}"
            );
        }
        // Am Ende gekürzt, dahinter leer.
        let (l, r) = read_span(&path, total as u64 - 100, 500).unwrap();
        assert_eq!((l.len(), r.len()), (100, 100), "{name}");
        assert!(
            read_span(&path, total as u64 + 10, 500)
                .unwrap()
                .0
                .is_empty()
        );
    }
}

#[test]
fn mono_is_doubled_like_the_memory_loader() {
    // Die Fixtures der app: eine Sekunde Mono bei 8 kHz (MP3 ohne LAME Kopf streamt nicht).
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../app/tests/fixtures");
    for name in ["t.flac", "t.ogg"] {
        let path = dir.join(name);
        let b = load_audio(&path, 8_000).unwrap();
        let expect: Vec<f32> = b.left.iter().flat_map(|v| [*v, *v]).collect();
        let (_s, mut r) = DiskStream::open(&path, 0.2).unwrap();
        let got = read_frames(&mut r, b.left.len());
        assert_eq!(got, expect, "{name}");
    }
}

#[test]
fn mp3_without_a_lame_header_is_not_streamed() {
    // Ohne Xing/LAME Kopf ist die Länge aus der Bitrate geschätzt und stimmt nicht mit dem
    // Lader überein: kein Strom, die Datei bleibt im Speicher.
    let path = fixture("s_noxing.mp3");
    assert!(DiskStream::probe(&path).is_none());
    assert!(DiskStream::open(&path, 0.1).is_err());
    assert!(load_audio(&path, 16_000).is_ok());
}

#[test]
fn rejects_garbage_with_audio_extension() {
    let path = std::env::temp_dir().join(format!("rustdaw-stream-{}.mp3", std::process::id()));
    std::fs::write(&path, b"das ist kein Audio, nur Text").unwrap();
    assert!(DiskStream::probe(&path).is_none());
    assert!(DiskStream::open(&path, 0.1).is_err());
    assert!(read_span(&path, 0, 10).is_err());
    std::fs::remove_file(path).ok();
}
