use rustdaw_model::{PPQ, TimeSig};

use super::*;

fn target(clip: u32, name: &str, seconds: f64) -> WarpTarget {
    WarpTarget {
        clip: ClipId(clip),
        path: PathBuf::from("/m").join(name),
        duration_seconds: seconds,
    }
}

fn targets(files: &[(&str, f64)]) -> Vec<WarpTarget> {
    let clips = (0..).zip(files);
    clips.map(|(i, (n, s))| target(i, n, *s)).collect()
}

fn core(files: &[(&str, f64)]) -> Vec<u32> {
    let core = stem_core(&targets(files));
    core.iter().map(|t| t.clip.0).collect()
}

/// Name, Länge, erkanntes Tempo und dessen Sicherheit.
type File<'a> = (&'a str, f64, Option<(f64, f32)>);

/// Die Gruppe aus `files`.
fn group(files: &[File]) -> Vec<u32> {
    let plain: Vec<(&str, f64)> = files.iter().map(|f| (f.0, f.1)).collect();
    let targets = targets(&plain);
    let core: Vec<ClipId> = stem_core(&targets).iter().map(|t| t.clip).collect();
    let heard: Vec<Heard> = targets
        .into_iter()
        .zip(files)
        .map(|(target, file)| Heard {
            found: file.2.map(|(bpm, confidence)| Detected {
                bpm,
                name: String::new(),
                path: target.path.clone(),
                beats: Some(BeatInfo {
                    confidence,
                    ..beats(0.0)
                }),
            }),
            target,
        })
        .collect();
    let (group, _) = stem_group(&heard, &core, 4);
    group.iter().map(|t| t.clip.0).collect()
}

fn beats(first_downbeat: f64) -> BeatInfo {
    BeatInfo {
        first_downbeat,
        first_audible: 0.0,
        bar_seconds: 2.0,
        confidence: 0.9,
        downbeat_confidence: 0.9,
        beat_count: 100,
    }
}

#[test]
fn long_files_of_almost_the_same_length_may_be_stems() {
    assert_eq!(core(&[("a.wav", 200.0), ("b.wav", 201.9)]), [0, 1]);
    assert!(core(&[("a.wav", 200.0), ("b.wav", 202.1)]).is_empty());
    assert!(core(&[("a.wav", 200.0)]).is_empty());
    assert!(core(&[]).is_empty());
    assert!(core(&[("a.wav", 16.0), ("b.wav", 16.0)]).is_empty());
    assert!(core(&[("a_90bpm.wav", 200.0), ("b_120bpm.wav", 200.0)]).is_empty());
}

#[test]
fn a_surely_different_tempo_is_never_a_stem() {
    let sure = |bpm| Some((bpm, 0.95));
    // Zwei Songs, zufällig ähnlich lang.
    assert!(group(&[("a.wav", 200.0, sure(100.0)), ("b.wav", 201.0, sure(130.0))]).is_empty());
    // Zwei Stems und ein fremder Song.
    let files = [
        ("fremd.wav", 201.0, sure(130.0)),
        ("a.wav", 200.0, sure(100.0)),
        ("b.wav", 200.0, sure(100.0)),
    ];
    assert_eq!(group(&files), [1, 2]);
}

#[test]
fn an_unsure_or_miscounted_tempo_does_not_split_the_stems() {
    let files = [
        ("drums.wav", 200.0, Some((100.0, 0.95))),
        ("flaeche.wav", 200.0, Some((87.0, 0.6))),
        ("halb.wav", 200.0, Some((50.0, 0.9))),
        ("gitarre.wav", 200.05, Some((133.3, 0.9))),
        ("still.wav", 200.0, None),
    ];
    assert_eq!(group(&files), [0, 1, 2, 3, 4]);
    // Dasselbe verzählte Tempo bei nur ähnlicher Länge ist ein anderer Song.
    let files = [
        ("a.wav", 200.0, Some((100.0, 0.95))),
        ("b.wav", 200.0, Some((100.0, 0.95))),
        ("c.wav", 201.5, Some((133.3, 0.9))),
    ];
    assert_eq!(group(&files), [0, 1]);
}

#[test]
fn a_trimmed_stem_belongs_to_the_others_and_a_loop_does_not() {
    let song = [
        ("a.wav", 200.0, Some((120.0, 0.95))),
        ("b.wav", 200.0, Some((120.0, 0.9))),
    ];
    for (file, belongs) in [
        (("kurz.wav", 140.3, Some((120.0, 0.9))), true),
        (("kurz.wav", 140.3, None), true),
        (("kurz.wav", 140.3, Some((97.0, 0.9))), false),
        // Genau 16 Takte: ein Loop.
        (("loop.wav", 32.0, Some((120.0, 0.9))), false),
    ] {
        let files = [song[0], song[1], file];
        assert_eq!(group(&files).contains(&2), belongs, "{file:?}");
    }
}

#[test]
fn only_a_whole_song_moves_its_stems_to_the_beginning() {
    let files = |seconds: &[f64]| {
        let named = seconds.iter().map(|s| (PathBuf::from("/m/a.wav"), *s));
        has_song_stems(named.collect::<Vec<_>>())
    };
    assert!(files(&[180.0, 180.0, 45.0]));
    assert!(!files(&[32.0, 32.0]));
    assert!(!files(&[180.0, 45.0]));
}

#[test]
fn the_place_never_cuts_audible_material() {
    let map = TempoMap::new(120.0, TimeSig::COMMON);
    let bar = 4 * PPQ;
    let at = |start: u64, audible: f64, down: f64| {
        stem_place(&map, Tick(start), audible, Some(&beats(down)))
            .map(|p| (p.start.0, (p.cut * 1000.0).round()))
    };
    // Schon auf dem Takt.
    assert_eq!(at(0, 0.0, 0.0), Some((0, 0.0)));
    assert_eq!(at(bar, 0.0, 4.002), Some((bar, 0.0)));
    // Nach links ist Platz, auch für Hörbares.
    assert_eq!(at(bar, 0.0, 0.5), Some((bar - PPQ, 0.0)));
    // Am Anfang des Songs fällt nur Stille weg, der Beginn bleibt bei 0.
    assert_eq!(at(0, 0.5, 0.5), Some((0, 500.0)));
    assert_eq!(at(0, 1.7, 1.7), Some((0, 1700.0)));
    assert_eq!(at(0, 0.2, 0.5), None);
    assert_eq!(at(0, 0.0, 15.75), None);
    // Kurz dahinter reicht der Platz nicht: einen Takt weiter nach rechts.
    assert_eq!(at(PPQ / 4, 0.0, 0.5), Some((3 * PPQ, 0.0)));
    assert_eq!(stem_place(&map, Tick(77), 0.0, None), None);
}

#[test]
fn silence_is_read_from_the_peaks() {
    let asset = |peaks: Vec<f32>| AssetInfo {
        path: PathBuf::from("/m/a.wav"),
        duration_seconds: 10.0,
        nominal_ticks: Tick(20 * PPQ),
        peaks,
        detail: None,
    };
    assert_eq!(audible_from(&asset(vec![0.0, 0.0005, 0.2, 0.0])), 5.0);
    assert_eq!(audible_from(&asset(vec![0.0; 4])), 10.0);
    assert_eq!(audible_from(&asset(Vec::new())), 0.0);
}
