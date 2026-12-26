use std::path::Path;
use std::sync::Arc;

use rustdaw_io::{AudioBuffer, load_audio};
use rustdaw_model::{AssetId, Rgb, Tick, Track, TrackKind};
use rustdaw_ui::song::export::{ExportContent, ExportFormat};
use rustdaw_ui::song::publish::AssetSource;

use super::*;
use crate::plan_build::tests::{add_clip, add_midi_clip, project};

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

/// Wählt Song und Stems aller Spuren.
fn with_stems(r: &mut ExportRequest) {
    r.settings.content = ExportContent::SongAndStems;
    r.settings.stem_tracks = r.project.tracks.iter().map(|t| t.id).collect();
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
    with_stems(&mut r);
    let files = run(&r).unwrap();
    let out = dir.join("out");
    assert_eq!(names(&out), ["Lied 48kHz 32float.wav", "Lied Stems"]);
    let folder = out.join("Lied Stems");
    assert_eq!(names(&folder), ["01 a.wav", "02 Bass_Sub.wav"]);
    assert_eq!(
        files[1..],
        [folder.join("01 a.wav"), folder.join("02 Bass_Sub.wav")]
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
    with_stems(&mut r);
    r.settings.depth = ExportDepth::Pcm16;
    let wav = run(&r).unwrap();
    r.settings.format = ExportFormat::Flac;
    let flac = run(&r).unwrap();
    assert_eq!(flac.len(), 3);
    // Den Ordner der Stems gibt es schon, der ganze Satz bekommt dieselbe Nummer.
    assert_eq!(flac[0], dir.join("out/Lied 48kHz 16bit (2).flac"));
    for (w, f) in wav.iter().zip(&flac) {
        assert_eq!(f.extension().unwrap(), "flac");
        // Gleicher Startwert, also auch dasselbe Dither Rauschen.
        assert_eq!(load_audio(f, SR).unwrap(), load_audio(w, SR).unwrap());
    }
    r.settings.depth = ExportDepth::Float32;
    let err = run(&r).unwrap_err();
    assert!(err.contains("FLAC"), "{err}");
    let out = names(&dir.join("out"));
    assert_eq!(out.len(), 4, "{out:?}");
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
    with_stems(&mut r);
    r.settings.set_format(ExportFormat::Mp3);
    let progress = ExportProgress::new();
    let exporter = with_fake_lame(&dir, "cat > \"$out\"");
    assert_eq!(exporter.missing(ExportFormat::Mp3), None);
    let files = exporter.export(&r, &progress).unwrap();
    assert_eq!(progress.get(), 1.0);
    let out = dir.join("out");
    assert_eq!(names(&out), ["Lied 48kHz 320kbit.mp3", "Lied Stems"]);
    assert_eq!(
        names(&out.join("Lied Stems")),
        ["01 a.mp3", "02 Bass_Sub.mp3"]
    );
    // 24 Bit Stereo, eine Sekunde.
    assert_eq!(std::fs::metadata(&files[0]).unwrap().len(), 48_000 * 6);

    r.settings.dir = dir.join("fehler");
    let exporter = with_fake_lame(&dir, "echo halb > \"$out\"; echo Grund >&2; exit 1");
    let err = exporter.export(&r, &ExportProgress::new()).unwrap_err();
    assert!(err.contains("Grund"), "{err}");
    assert!(!dir.join("fehler").exists(), "auch der neue Ordner ist weg");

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
    assert!(!dir.join("abbruch").exists());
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
}

/// Statt still auf eine andere Rate auszuweichen.
#[test]
fn a_rate_that_is_not_offered_is_an_error() {
    let dir = tmp("rate");
    let mut r = request(&dir, tone);
    for (format, rate) in [(ExportFormat::Wav, 8_000), (ExportFormat::Mp3, 50_000)] {
        r.settings.set_format(format);
        r.settings.sample_rate = rate;
        let want = format!("Abtastrate {rate} wird nicht angeboten");
        assert_eq!(run(&r), Err(want));
    }
    assert!(!dir.join("out").exists());
}

/// Mit Ausklang klingt jede Spur anders lang aus, die Dateien sind trotzdem gleich lang.
#[test]
fn only_stems_with_tail_have_one_length_and_no_song_beside_them() {
    let dir = tmp("only-stems");
    let mut r = request(&dir, tone);
    with_stems(&mut r);
    r.settings.content = ExportContent::Stems;
    r.settings.tail = true;
    let mut p = (*r.project).clone();
    p.tracks[1].inserts[0] = Slot::built_in("Delay");
    // Zwei Spuren mit demselben Namen und eine stumme, die niemand gewählt hat.
    p.tracks[1].name = "a".into();
    let id = p.next_track_id();
    let mut third = Track::new(id, "stumm", Rgb(1, 1, 1), TrackKind::Audio);
    third.mute = true;
    p.tracks.insert(1, third);
    add_clip(&mut p, 1, 1, (0, 960, 0), 0.0);
    r.project = Arc::new(p);
    let progress = ExportProgress::new();
    let files = FileExporter::new(None).export(&r, &progress).unwrap();
    assert_eq!(progress.get(), 1.0);
    assert!(
        progress.step().contains("Stem 2 von 2: a"),
        "{}",
        progress.step()
    );
    assert_eq!(names(&dir.join("out")), ["Lied Stems"]);
    let folder = dir.join("out/Lied Stems");
    assert_eq!(names(&folder), ["01 a.wav", "02 a.wav"]);
    let [a, b] = [&files[0], &files[1]].map(|p| read(p));
    assert_eq!(a.left.len(), b.left.len());
    assert!(
        a.left.len() > 60_000,
        "Echo hinter dem Bereich: {}",
        a.left.len()
    );
    assert!(a.left[..24_000].iter().any(|s| s.abs() > 0.01));
    // Die zweite Spur beginnt nach einer halben Sekunde.
    assert!(b.left[..24_000].iter().all(|s| *s == 0.0));
    assert!(b.left[a.left.len() - 4_800..].iter().any(|s| *s != 0.0));

    // Noch einmal: ein neuer Ordner, der alte bleibt.
    let again = run(&r).unwrap();
    assert_eq!(again[0], dir.join("out/Lied Stems (2)/01 a.wav"));
    r.settings.stem_tracks.clear();
    assert!(run(&r).unwrap_err().contains("Keine Spur"));
}

/// Übersteuert ein Stem, werden alle um dasselbe leiser: nichts wird abgeschnitten, und das
/// Verhältnis bleibt. Der Song daneben und 32 Bit Fließkomma behalten ihren Pegel.
#[test]
fn one_loud_stem_lowers_all_stems_by_the_same_amount() {
    let dir = tmp("loud");
    let mut r = request(&dir, tone);
    with_stems(&mut r);
    r.settings.dry = true;
    let mut p = (*r.project).clone();
    // Aus 0,3 wird knapp 1,2, die zweite Spur bleibt bei 0,15.
    if let ClipContent::Audio { gain_db, .. } = &mut p.tracks[0].clips[0].content {
        *gain_db = 12.0;
    }
    r.project = Arc::new(p);
    let export = |r: &ExportRequest| {
        let progress = ExportProgress::new();
        let files = FileExporter::new(None).export(r, &progress).unwrap();
        let files: Vec<AudioBuffer> = files.iter().map(|f| read(f)).collect();
        (files, progress.stems_lowered())
    };
    let peak = |b: &AudioBuffer| b.left.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let (float, lowered) = export(&r);
    assert_eq!(lowered, 0.0);
    assert!(
        (peak(&float[1]) - 1.194).abs() < 0.01,
        "{}",
        peak(&float[1])
    );

    let ceiling = 10f32.powf(-0.1 / 20.0);
    let factor = ceiling / peak(&float[1]);
    for (format, depth, tail) in [
        (ExportFormat::Wav, ExportDepth::Pcm16, true),
        (ExportFormat::Wav, ExportDepth::Pcm24, false),
        (ExportFormat::Flac, ExportDepth::Pcm24, false),
    ] {
        r.settings.format = format;
        r.settings.depth = depth;
        r.settings.tail = tail;
        let (got, lowered) = export(&r);
        let db = -20.0 * factor.log10();
        assert!((lowered - db).abs() < 0.01, "{lowered} statt {db}");
        for (k, by) in [(0, 1.0), (1, factor), (2, factor)] {
            for (a, b) in float[k].left.iter().zip(&got[k].left) {
                assert!((a * by - b).abs() < 1e-4, "Datei {k}: {a} {b}");
            }
        }
        assert!((peak(&got[1]) - ceiling).abs() < 1e-4);
    }

    // Ein einzelner Stem und ein Stem mit Effekten.
    r.settings.content = ExportContent::Stems;
    r.settings.stem_tracks.truncate(1);
    let (got, _) = export(&r);
    assert!((peak(&got[0]) - ceiling).abs() < 1e-4);
    r.settings.dry = false;
    r.master_gain = 2.0;
    let (got, lowered) = export(&r);
    assert!(lowered > 0.0);
    assert!((peak(&got[0]) - ceiling).abs() < 1e-4);
}

/// Was gerade noch passt, bleibt, wie es ist.
#[test]
fn stems_that_fit_keep_their_level() {
    let dir = tmp("fits");
    let mut r = request(&dir, |i| if i % 100 < 50 { 1.0 } else { -1.0 });
    with_stems(&mut r);
    r.settings.depth = ExportDepth::Pcm24;
    r.settings.dry = true;
    let progress = ExportProgress::new();
    let files = FileExporter::new(None).export(&r, &progress).unwrap();
    assert_eq!(progress.stems_lowered(), 0.0);
    let peak = read(&files[1]).left[1_000..40_000]
        .iter()
        .fold(0.0f32, |m, s| m.max(s.abs()));
    assert!((peak - 1.0).abs() < 1e-3, "{peak}");
}

/// Ohne Effekte steht in der Datei der Clip, wie er importiert wurde.
#[test]
fn dry_stems_hold_the_clip_without_fader_and_effects() {
    let dir = tmp("dry");
    let mut r = request(&dir, tone);
    with_stems(&mut r);
    r.settings.content = ExportContent::Stems;
    r.settings.dry = true;
    let mut p = (*r.project).clone();
    p.tracks[0].volume_db = -24.0;
    p.tracks[0].mute = true;
    p.tracks[0].inserts[0] = Slot::built_in("Delay");
    let bus = p.next_track_id();
    p.tracks
        .push(Track::new(bus, "Bus", Rgb(1, 1, 1), TrackKind::Bus));
    p.tracks[1].output = Some(bus);
    r.project = Arc::new(p);
    r.settings.stem_tracks.push(bus);
    let files = run(&r).unwrap();
    assert_eq!(files.len(), 2, "der Bus hat nichts Eigenes: {files:?}");
    let got = read(&files[0]);
    for i in (100..47_000).step_by(37) {
        assert!((got.left[i] - tone(i as u32)).abs() < 1e-4, "{i}");
        assert!((got.right[i] + tone(i as u32)).abs() < 1e-4, "{i}");
    }
}

#[test]
fn the_choices_name_every_track_with_its_state() {
    let dir = tmp("choices");
    let mut r = request(&dir, tone);
    let mut p = (*r.project).clone();
    let bus = p.next_track_id();
    p.tracks
        .push(Track::new(bus, "Bus", Rgb(1, 1, 1), TrackKind::Bus));
    p.tracks[1].output = Some(bus);
    let empty = p.next_track_id();
    p.tracks
        .push(Track::new(empty, "leer", Rgb(1, 1, 1), TrackKind::Audio));
    p.tracks[0].mute = true;
    r.project = Arc::new(p.clone());
    let of = |r: &ExportRequest| -> Vec<(StemState, bool)> {
        let found = FileExporter::new(None).stem_choices(r);
        assert_eq!(found[2].name, "Bus");
        found.iter().map(|c| (c.state, c.own)).collect()
    };
    use StemState::{Empty, Heard, Muted, NotSolo};
    assert_eq!(
        of(&r),
        [(Muted, true), (Heard, true), (Heard, false), (Empty, false)]
    );
    p.tracks[0].mute = false;
    p.tracks[1].solo = true;
    r.project = Arc::new(p.clone());
    assert_eq!(
        of(&r)[..3],
        [(NotSolo, true), (Heard, true), (Heard, false)]
    );
    // Ein Bus außerhalb des Solos ist nicht leer und lässt sich wählen.
    p.tracks[0].solo = true;
    p.tracks[1].solo = false;
    r.project = Arc::new(p);
    assert_eq!(
        of(&r)[..3],
        [(Heard, true), (NotSolo, true), (NotSolo, false)]
    );
    let bus = &FileExporter::new(None).stem_choices(&r)[2];
    assert!(bus.possible(false));
    assert_eq!(bus.note(false, ExportRange::Song), Some("nicht im Solo"));
}

/// Ob eine Spur im Loop Bereich und im gewählten Scratch Pad klingt, ein Bus mit ihr.
#[test]
fn the_choices_tell_what_sounds_in_the_loop_and_in_the_pad() {
    use rustdaw_model::{PadId, PadItem, ScratchPad, Section, SectionId};
    let dir = tmp("range");
    let mut r = request(&dir, tone);
    let mut p = (*r.project).clone();
    // Die zweite Spur (Tick 960 bis 1920) läuft in einen Bus, die MIDI Spur hat einen langen
    // Clip mit einer Note am Anfang.
    let bus = p.next_track_id();
    p.tracks
        .push(Track::new(bus, "Bus", Rgb(1, 1, 1), TrackKind::Bus));
    p.tracks[1].output = Some(bus);
    let keys = p.next_track_id();
    p.tracks
        .push(Track::new(keys, "Keys", Rgb(1, 1, 1), TrackKind::Midi));
    add_midi_clip(&mut p, 3, (0, 7_680, 0), &[(0, 480, 60, 100)]);
    let of = |p: &Project, r: &mut ExportRequest| -> Vec<(bool, bool)> {
        r.project = Arc::new(p.clone());
        let found = FileExporter::new(None).stem_choices(r);
        assert!(found.iter().all(|c| c.possible(false)));
        found.iter().map(|c| (c.in_song, c.in_loop)).collect()
    };
    // Die Schleife endet genau, wo die zweite Spur beginnt.
    p.loop_range = Some((Tick(480), Tick(960)));
    assert_eq!(
        of(&p, &mut r),
        [(true, true), (true, false), (true, false), (true, false)]
    );
    p.loop_range = Some((Tick(1_440), Tick(3_840)));
    assert_eq!(
        of(&p, &mut r),
        [(true, true), (true, true), (true, true), (true, false)]
    );
    // Ein Pad über den zweiten Takt, dort klingt nichts mehr.
    p.sections = vec![Section {
        id: SectionId(1),
        name: "Leer".into(),
        start: Tick(3_840),
        length: Tick(3_840),
        color: Rgb(1, 1, 1),
    }];
    p.pads.push(ScratchPad {
        id: PadId(1),
        name: "Idee".into(),
        items: vec![PadItem {
            section: SectionId(1),
            repeat: 1,
        }],
    });
    p.active_pad = Some(PadId(1));
    assert!(of(&p, &mut r).iter().all(|c| !c.0));
    p.sections[0].start = Tick(0);
    assert!(of(&p, &mut r).iter().all(|c| c.0));
}

#[test]
fn a_cancelled_or_refused_export_leaves_nothing() {
    let dir = tmp("nothing");
    let mut r = request(&dir, tone);
    with_stems(&mut r);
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
