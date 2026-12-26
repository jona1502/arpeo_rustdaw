use std::path::Path;
use std::sync::Arc;

use rustdaw_io::{AudioBuffer, load_audio};
use rustdaw_model::{AssetId, Rgb, Tick, Track, TrackKind};
use rustdaw_ui::song::export::ExportFormat;
use rustdaw_ui::song::publish::AssetSource;

use super::*;
use crate::plan_build::tests::{add_clip, project};

const SR: u32 = 48_000;

fn tmp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("arpeo-exporter-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Eine Sekunde Stereo WAV mit dem Wert je Frame aus `wave`.
fn fixture(path: &Path, wave: impl Fn(u32) -> f32) {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: SR,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..SR {
        w.write_sample(wave(i)).unwrap();
        w.write_sample(-wave(i)).unwrap();
    }
    w.finalize().unwrap();
}

fn tone(i: u32) -> f32 {
    (i as f32 * 0.05).sin() * 0.3
}

/// Zwei Audio Spuren mit derselben Datei, Ausgabe nach `dir/out`.
fn request(dir: &Path, wave: impl Fn(u32) -> f32) -> ExportRequest {
    let wav = dir.join("in.wav");
    fixture(&wav, wave);
    let mut p = project(120.0);
    p.name = "Lied".into();
    add_clip(&mut p, 0, 1, (0, 1_920, 0), 0.0);
    let id = p.next_track_id();
    p.tracks
        .push(Track::new(id, "Bass/Sub", Rgb(1, 1, 1), TrackKind::Audio));
    add_clip(&mut p, 1, 1, (960, 960, 0), -6.0);
    let mut settings = ExportSettings::new(dir.join("out"), "Lied".into(), SR);
    settings.depth = ExportDepth::Float32;
    settings.tail = false;
    ExportRequest {
        project: Arc::new(p),
        assets: vec![AssetSource {
            id: AssetId(1),
            path: wav,
            duration_seconds: 1.0,
            nominal_ticks: Tick(1_920),
        }],
        params: Vec::new(),
        master_params: Vec::new(),
        master_gain: 0.5,
        settings,
    }
}

fn run(request: &ExportRequest) -> Result<Vec<PathBuf>, String> {
    FileExporter::new(None).export(request, &ExportProgress::new())
}

fn names(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<String> = entries
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    v.sort();
    v
}

/// Die Samples der Datei, unverändert.
fn read(path: &Path) -> AudioBuffer {
    load_audio(
        path,
        hound::WavReader::open(path).unwrap().spec().sample_rate,
    )
    .unwrap()
}

#[test]
fn the_file_holds_the_offline_render_sample_for_sample() {
    let dir = tmp("exact");
    let r = request(&dir, tone);
    let progress = ExportProgress::new();
    let files = FileExporter::new(None).export(&r, &progress).unwrap();
    assert_eq!(files, [dir.join("out/Lied 48kHz 32float.wav")]);
    assert_eq!(progress.get(), 1.0);
    assert_eq!(names(&dir.join("out")), ["Lied 48kHz 32float.wav"]);

    let loader = load(&r, &ExportProgress::new()).unwrap();
    let timings = [AssetTiming {
        id: AssetId(1),
        duration_seconds: 1.0,
        nominal_ticks: Tick(1_920),
    }];
    let job = ExportJob {
        project: &r.project,
        assets: &timings,
        sample_rate: SR,
        inserts: &[],
        master_inserts: &[],
        master_gain: 0.5,
        rack: None,
    };
    let want = render(
        &job,
        None,
        (0, 48_000),
        Length::Exact(48_000),
        &mut |a| loader.source(a),
        &|_| true,
    )
    .unwrap();
    assert!(want.left.iter().any(|s| s.abs() > 0.05));
    assert_eq!(read(&files[0]), want);

    // Noch einmal: nichts wird überschrieben.
    let again = run(&r).unwrap();
    assert_eq!(again, [dir.join("out/Lied 48kHz 32float (2).wav")]);
    assert_eq!(names(&dir.join("out")).len(), 2);
}

#[test]
fn stems_are_written_per_track_and_sum_to_the_mix() {
    let dir = tmp("stems");
    let mut r = request(&dir, tone);
    r.settings.stems = true;
    let files = run(&r).unwrap();
    assert_eq!(
        names(&dir.join("out")),
        [
            "Lied 48kHz 32float - 01 a.wav",
            "Lied 48kHz 32float - 02 Bass_Sub.wav",
            "Lied 48kHz 32float.wav",
        ]
    );
    let [mix, a, b] = [&files[0], &files[1], &files[2]].map(|p| read(p));
    assert_eq!(a.left.len(), mix.left.len());
    assert_eq!(b.left.len(), mix.left.len());
    for i in 0..mix.left.len() {
        assert!((a.left[i] + b.left[i] - mix.left[i]).abs() < 1e-5, "{i}");
        assert!((a.right[i] + b.right[i] - mix.right[i]).abs() < 1e-5, "{i}");
    }
}

#[test]
fn sixteen_bit_is_dithered_with_triangular_noise_unless_switched_off() {
    let dir = tmp("dither");
    let mut r = request(&dir, |_| 0.0);
    r.settings.depth = ExportDepth::Pcm16;
    let dithered = run(&r).unwrap();
    let spec = hound::WavReader::open(&dithered[0]).unwrap().spec();
    assert_eq!(spec.bits_per_sample, 16);
    let lsb = 1.0 / 32_768.0;
    let out = read(&dithered[0]);
    let all: Vec<f32> = out.left.iter().chain(&out.right).map(|s| s / lsb).collect();
    assert!(all.iter().all(|v| v.abs() <= 1.0), "höchstens 1 LSB");
    let n = all.len() as f32;
    let mean = all.iter().sum::<f32>() / n;
    let var = all.iter().map(|v| v * v).sum::<f32>() / n;
    assert!(mean.abs() < 0.02, "Mittelwert {mean}");
    // Stille plus TPDF, gerundet: je 1/8 der Werte bei -1 und +1.
    assert!((var - 0.25).abs() < 0.03, "Varianz {var}");

    r.settings.dither = false;
    let plain = run(&r).unwrap();
    let out = read(&plain[0]);
    assert!(out.left.iter().chain(&out.right).all(|&s| s == 0.0));
}

#[test]
fn rate_depth_and_range_shape_the_file() {
    let dir = tmp("shape");
    let mut r = request(&dir, tone);
    let mut p = (*r.project).clone();
    p.loop_range = Some((Tick(480), Tick(1_440)));
    r.project = Arc::new(p);
    r.settings.range = ExportRange::Loop;
    r.settings.sample_rate = 96_000;
    r.settings.depth = ExportDepth::Pcm24;
    let files = run(&r).unwrap();
    assert!(files[0].ends_with("Lied 96kHz 24bit.wav"));
    let reader = hound::WavReader::open(&files[0]).unwrap();
    assert_eq!(reader.spec().sample_rate, 96_000);
    assert_eq!(reader.spec().bits_per_sample, 24);
    // Eine halbe Sekunde Loop.
    assert_eq!(reader.duration(), 48_000);
}

#[test]
fn flac_files_hold_the_samples_of_the_wav_files() {
    let dir = tmp("flac");
    let mut r = request(&dir, tone);
    r.settings.stems = true;
    r.settings.depth = ExportDepth::Pcm16;
    let wav = run(&r).unwrap();
    r.settings.format = ExportFormat::Flac;
    let flac = run(&r).unwrap();
    assert_eq!(flac.len(), 3);
    assert_eq!(flac[0], dir.join("out/Lied 48kHz 16bit.flac"));
    for (w, f) in wav.iter().zip(&flac) {
        assert_eq!(f.extension().unwrap(), "flac");
        // Gleicher Startwert, also auch dasselbe Dither Rauschen.
        assert_eq!(load_audio(f, SR).unwrap(), load_audio(w, SR).unwrap());
    }
    r.settings.depth = ExportDepth::Float32;
    let err = run(&r).unwrap_err();
    assert!(err.contains("FLAC"), "{err}");
    assert_eq!(names(&dir.join("out")).len(), 6);
}

/// Ein gestelltes `lame` schreibt, was es bekommt, in die Datei.
#[cfg(unix)]
fn with_fake_lame(dir: &Path, script: &str) -> FileExporter {
    use std::os::unix::fs::PermissionsExt;
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let path = bin.join("lame");
    std::fs::write(&path, format!("#!/bin/sh\nfor out; do :; done\n{script}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    FileExporter::new(None).with_programs(bin.into())
}

#[cfg(unix)]
#[test]
fn mp3_files_and_stems_appear_under_their_names_or_not_at_all() {
    let dir = tmp("mp3");
    let mut r = request(&dir, tone);
    r.settings.stems = true;
    r.settings.set_format(ExportFormat::Mp3);
    let progress = ExportProgress::new();
    let exporter = with_fake_lame(&dir, "cat > \"$out\"");
    assert_eq!(exporter.missing(ExportFormat::Mp3), None);
    let files = exporter.export(&r, &progress).unwrap();
    assert_eq!(progress.get(), 1.0);
    let want = [
        "Lied 48kHz 320kbit - 01 a.mp3",
        "Lied 48kHz 320kbit - 02 Bass_Sub.mp3",
        "Lied 48kHz 320kbit.mp3",
    ];
    assert_eq!(names(&dir.join("out")), want);
    // 24 Bit Stereo, eine Sekunde.
    assert_eq!(std::fs::metadata(&files[0]).unwrap().len(), 48_000 * 6);

    r.settings.dir = dir.join("fehler");
    let exporter = with_fake_lame(&dir, "echo halb > \"$out\"; echo Grund >&2; exit 1");
    let err = exporter.export(&r, &ExportProgress::new()).unwrap_err();
    assert!(err.contains("Grund"), "{err}");
    assert!(names(&dir.join("fehler")).is_empty());

    // Abbruch, während das Programm läuft.
    r.settings.dir = dir.join("abbruch");
    let started = dir.join("los");
    let script = format!(
        "echo halb > \"$out\"; : > '{}'; exec sleep 60",
        started.display()
    );
    let exporter = with_fake_lame(&dir, &script);
    let progress = ExportProgress::new();
    let stop = progress.clone();
    let watch = std::thread::spawn(move || {
        while !started.exists() {
            std::thread::sleep(Duration::from_millis(5));
        }
        stop.cancel();
    });
    let err = exporter.export(&r, &progress).unwrap_err();
    watch.join().unwrap();
    assert_eq!(err, "Abgebrochen");
    assert!(names(&dir.join("abbruch")).is_empty());
}

#[test]
fn without_a_program_mp3_says_what_to_install() {
    let dir = tmp("no-mp3");
    let exporter = FileExporter::new(None).with_programs(dir.clone().into());
    let hint = exporter.missing(ExportFormat::Mp3).expect("Hinweis");
    assert_eq!(hint, "MP3 braucht das Paket lame: sudo pacman -S lame");
    assert_eq!(exporter.missing(ExportFormat::Wav), None);
    let mut r = request(&dir, tone);
    r.settings.set_format(ExportFormat::Mp3);
    assert_eq!(exporter.export(&r, &ExportProgress::new()), Err(hint));
    // Eine Rate, die kein Format kennt.
    r.settings.set_format(ExportFormat::Wav);
    r.settings.sample_rate = 8_000;
    let files = exporter.export(&r, &ExportProgress::new()).unwrap();
    assert!(files[0].ends_with("Lied 96kHz 32float.wav"), "{files:?}");
}

#[test]
fn a_cancelled_or_refused_export_leaves_nothing() {
    let dir = tmp("nothing");
    let mut r = request(&dir, tone);
    r.settings.stems = true;
    let progress = ExportProgress::new();
    progress.cancel();
    assert!(FileExporter::new(None).export(&r, &progress).is_err());
    assert!(names(&dir.join("out")).is_empty());

    let mut p = (*r.project).clone();
    p.tracks[0].inserts[0] = Slot::Plugin {
        name: "Surge XT".into(),
        bypass: false,
        external: None,
    };
    let bad = ExportRequest {
        project: Arc::new(p),
        ..r.clone()
    };
    let err = run(&bad).unwrap_err();
    assert!(err.contains("Surge XT"), "{err}");

    let mut gone = r.clone();
    gone.assets[0].path = dir.join("fehlt.wav");
    let err = run(&gone).unwrap_err();
    assert!(err.contains("fehlt.wav"), "{err}");
    assert!(names(&dir.join("out")).is_empty());

    // Das Ziel ist eine Datei statt eines Ordners.
    std::fs::write(dir.join("block"), "x").unwrap();
    r.settings.dir = dir.join("block");
    assert!(run(&r).is_err());
}

#[test]
fn the_suggestions_follow_adr_0051() {
    let exporter = FileExporter::new(Some("/s/Bounced Files".into()));
    assert_eq!(exporter.default_dir(), Some("/s/Bounced Files".into()));
    let name = exporter.default_name("a/b");
    assert!(name.starts_with("a_b 2"), "{name}");
    assert_eq!(name.len(), "a_b 2026-12-22".len(), "{name}");
    assert!(SAMPLE_RATES.contains(&exporter.default_rate()));
}

#[test]
fn the_suggested_folder_follows_the_project() {
    use crate::project_dirs::{CurrentProject, ProjectDirs};
    let current = CurrentProject::default();
    let exporter = FileExporter::following(current.clone(), Some("/global".into()));
    assert_eq!(exporter.default_dir(), Some("/global".into()));
    current.saved_at(ProjectDirs::new("/p/Song".into()));
    assert_eq!(
        exporter.default_dir(),
        Some("/p/Song/Bounced Files".into()),
        "nach dem Speichern der neue Ordner"
    );
}
