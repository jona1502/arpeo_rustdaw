use std::cell::Cell;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::*;

const SR: u32 = 48_000;

fn tmp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("arpeo-mp3-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Legt ein Programm `name` in `dir`, das `script` ausführt. Die letzte Angabe ist die Datei.
fn program(dir: &Path, name: &str, script: &str) {
    let path = dir.join(name);
    let text = format!("#!/bin/sh\nfor out; do :; done\nout=${{out#file:}}\n{script}\n");
    std::fs::write(&path, text).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn encoder(dir: &Path) -> Encoder {
    Encoder::find(dir.as_os_str()).expect("Programm gefunden")
}

fn tone(seconds: u32) -> AudioBuffer {
    let wave = |f: f32| {
        (0..seconds * SR)
            .map(|i| (i as f32 * f * std::f32::consts::TAU / SR as f32).sin() * 0.5)
            .collect::<Vec<_>>()
    };
    AudioBuffer {
        left: wave(440.0),
        right: wave(660.0),
        sample_rate: SR,
    }
}

#[test]
fn lame_comes_first_then_ffmpeg_and_only_real_programs_count() {
    let (a, b) = (tmp("find-a"), tmp("find-b"));
    let path = std::env::join_paths([&a, &b]).unwrap();
    assert!(Encoder::find(&path).is_none());
    // Nicht ausführbar und ein Ordner zählen nicht.
    std::fs::write(a.join("lame"), "").unwrap();
    std::fs::create_dir(b.join("lame")).unwrap();
    assert!(Encoder::find(&path).is_none());
    program(&a, "ffmpeg", "");
    assert_eq!(Encoder::find(&path).unwrap().program, a.join("ffmpeg"));
    std::fs::remove_dir(b.join("lame")).unwrap();
    program(&b, "lame", "");
    assert_eq!(Encoder::find(&path).unwrap().program, b.join("lame"));
    // Ein leerer oder relativer Eintrag hieße: der aktuelle Ordner.
    assert!(Encoder::find(std::ffi::OsStr::new(":.:")).is_none());
}

#[test]
fn the_program_gets_24_bit_samples_and_the_name_as_one_argument() {
    let dir = tmp("args");
    let out = dir.join("a $(touch böse) \"b'; -x\n.part");
    let mut buffer = tone(1);
    buffer.left[..4].copy_from_slice(&[0.0, 1.5, -1.5, f32::NAN]);
    for name in ["lame", "ffmpeg"] {
        program(
            &dir,
            name,
            &format!("echo $# > '{}/n'\ncat > \"$out\"", dir.display()),
        );
        let progress = Cell::new(0.0f32);
        let report = |f: f32| {
            assert!(f >= progress.get());
            progress.set(f);
            true
        };
        let found = encoder(&dir);
        // Mehr als ein MP3 dieser Länge: die Prüfung der Größe ist zufrieden.
        found.encode(&buffer, 320, &out, &report).unwrap();
        assert_eq!(progress.get(), 1.0);
        let raw = std::fs::read(&out).unwrap();
        assert_eq!(raw.len(), SR as usize * 6);
        let sample = |i: usize| {
            let b = &raw[i * 6..i * 6 + 3];
            i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8
        };
        let want = [0, 8_388_607, -8_388_607, 0];
        assert_eq!([0, 1, 2, 3].map(sample), want, "begrenzt wie WAV");
        assert!(dir.join("n").exists());
        std::fs::remove_file(dir.join(name)).unwrap();
    }
    assert!(!dir.join("böse").exists());
}

#[test]
fn an_error_names_the_program_and_its_last_words() {
    let dir = tmp("error");
    program(
        &dir,
        "lame",
        "cat > /dev/null\necho Start >&2\necho 'WARNING: libsndfile may ignore' >&2\necho 'kaputte Angabe' >&2\nexit 3",
    );
    let err = encoder(&dir)
        .encode(&tone(1), 320, &dir.join("x.part"), &|_| true)
        .unwrap_err();
    assert!(
        err.contains("lame") && err.contains("kaputte Angabe"),
        "{err}"
    );
    // Es endet, ohne etwas zu lesen oder zu sagen.
    program(&dir, "lame", "exit 1");
    let err = encoder(&dir)
        .encode(&tone(20), 320, &dir.join("x.part"), &|_| true)
        .unwrap_err();
    assert!(err.contains("lame"), "{err}");
}

#[test]
fn a_full_disk_and_a_short_file_are_errors() {
    let dir = tmp("full");
    program(
        &dir,
        "lame",
        "cat > /dev/null\necho 'x: No space left on device' >&2\nexit 1",
    );
    let err = encoder(&dir)
        .encode(&tone(1), 320, &dir.join("x.part"), &|_| true)
        .unwrap_err();
    assert!(err.contains("kein Platz"), "{err}");
    // Es meldet Erfolg, aber die Datei ist zu kurz oder fehlt.
    for script in ["cat > /dev/null; echo kurz > \"$out\"", "cat > /dev/null"] {
        program(&dir, "lame", script);
        let err = encoder(&dir)
            .encode(&tone(2), 320, &dir.join("y.part"), &|_| true)
            .unwrap_err();
        assert!(err.contains("unvollständig"), "{err}");
    }
}

#[test]
fn cancelling_ends_a_program_that_reads_nothing() {
    let dir = tmp("cancel");
    let pid = dir.join("pid");
    let script = format!("echo $$ > '{}'\nexec sleep 60", pid.display());
    program(&dir, "lame", &script);
    let begin = Instant::now();
    let err = encoder(&dir)
        .encode(&tone(20), 320, &dir.join("x.part"), &|_| {
            !std::fs::read_to_string(&pid).is_ok_and(|s| s.ends_with('\n'))
        })
        .unwrap_err();
    assert_eq!(err, "Abgebrochen");
    assert!(begin.elapsed() < Duration::from_secs(10));
    let id = std::fs::read_to_string(&pid).unwrap();
    assert!(
        !Path::new("/proc").join(id.trim()).exists(),
        "beendet und abgeholt"
    );
}

/// Eine wirklich volle Platte, wenn der Rechner `/dev/full` hat: `lame` nennt den Grund nicht.
#[test]
fn a_real_program_on_a_full_device_fails() {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    let (Some(found), true) = (Encoder::find(&paths), Path::new("/dev/full").exists()) else {
        return println!("nicht geprüft");
    };
    let err = found.encode(&tone(3), 320, Path::new("/dev/full"), &|_| true);
    assert!(err.is_err());
}

/// Mit den Programmen dieses Rechners, wenn es sie gibt.
#[test]
fn real_programs_write_a_file_that_plays_the_tone() {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    for name in ["lame", "ffmpeg"] {
        let Some(found) = std::env::split_paths(&paths)
            .map(|p| p.join(name))
            .find(|p| p.is_file())
        else {
            println!("{name} fehlt, nicht geprüft");
            continue;
        };
        let dir = tmp(&format!("real-{name}"));
        std::os::unix::fs::symlink(found, dir.join(name)).unwrap();
        let mut sizes = Vec::new();
        for kbit in [320, 128] {
            let part = dir.join(format!("{kbit}.part"));
            let buffer = tone(3);
            encoder(&dir)
                .encode(&buffer, kbit, &part, &|_| true)
                .unwrap();
            let out = dir.join(format!("{kbit}.mp3"));
            std::fs::rename(&part, &out).unwrap();
            sizes.push(std::fs::metadata(&out).unwrap().len());
            let back = rustdaw_io::load_audio(&out, SR).unwrap();
            let header = std::fs::read(&out).unwrap();
            let sync = header.windows(2).position(|w| w[0] == 0xff && w[1] == 0xfb);
            // MPEG 1, Layer 3: Kennung 01 sind 48 kHz.
            let rate = header[sync.expect("MP3 Frame") + 2] >> 2 & 3;
            assert_eq!(rate, 1, "{name} {kbit} behält die Abtastrate");
            let frames = back.left.len() as i64;
            assert!(
                (frames - i64::from(3 * SR)).abs() < 3_000,
                "{name}: {frames}"
            );
            let rms = |x: &[f32]| {
                let mid = &x[SR as usize..2 * SR as usize];
                (mid.iter().map(|v| v * v).sum::<f32>() / mid.len() as f32).sqrt()
            };
            for (side, want) in [(&back.left, &buffer.left), (&back.right, &buffer.right)] {
                let ratio = rms(side) / rms(want);
                // `lame` macht kleine Bitraten von sich aus knapp 0,5 dB leiser.
                assert!((0.94..1.02).contains(&ratio), "{name} {kbit}: {ratio}");
            }
        }
        assert!((110_000..130_000).contains(&sizes[0]), "{name}: {sizes:?}");
        assert!((45_000..52_000).contains(&sizes[1]), "{name}: {sizes:?}");
    }
}
