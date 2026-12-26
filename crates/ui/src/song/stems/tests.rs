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

/// Die Nummern im Kern und ob es ein ganzer Song ist.
fn core(files: &[(&str, f64)]) -> (Vec<u32>, bool) {
    stem_core(&targets(files)).map_or((Vec::new(), false), |core| {
        (core.clips.iter().map(|c| c.0).collect(), core.song)
    })
}

/// Name, Länge, erkanntes Tempo und dessen Sicherheit.
type File<'a> = (&'a str, f64, Option<(f64, f32)>);

/// Die Gruppe aus `files`.
fn group(files: &[File]) -> Vec<u32> {
    let plain: Vec<(&str, f64)> = files.iter().map(|f| (f.0, f.1)).collect();
    let targets = targets(&plain);
    let Some(core) = stem_core(&targets) else {
        return Vec::new();
    };
    let targets = core.candidates(&targets, 4);
    let heard: Vec<Heard> = targets
        .into_iter()
        .map(|target| Heard {
            found: files[target.clip.0 as usize]
                .2
                .map(|(bpm, confidence)| Detected {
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
    let none = (Vec::new(), false);
    assert_eq!(core(&[("a.wav", 200.0), ("b.wav", 201.9)]).0, [1, 0]);
    assert_eq!(core(&[("a.wav", 200.0), ("b.wav", 202.1)]), none);
    assert_eq!(core(&[("a.wav", 200.0)]), none);
    assert_eq!(core(&[]), none);
    assert_eq!(core(&[("a.wav", 16.0), ("b.wav", 16.0)]), none);
    let named = [("a_90bpm.wav", 200.0), ("b_120bpm.wav", 201.0)];
    assert_eq!(core(&named), none);
    // Gleich lang, aber die eine beginnt an der Maus und die andere bei 0.
    assert_eq!(core(&[("a.wav", 59.9), ("b.wav", 60.2)]), none);
}

#[test]
fn files_of_exactly_the_same_length_are_a_song() {
    let files = [("a.wav", 200.0), ("b.wav", 200.0005), ("c.wav", 200.05)];
    assert_eq!(core(&files), (vec![1, 0], true));
    // Loops nicht, und ein anderes Tempo im Namen schließt nur diese eine aus.
    assert!(!core(&[("a.wav", 32.0), ("b.wav", 32.0)]).1);
    let files = [
        ("a_90bpm.wav", 200.0),
        ("b_120bpm.wav", 200.0),
        ("c_90bpm.wav", 200.0),
        ("d.wav", 200.0),
    ];
    let (mut clips, song) = core(&files);
    clips.sort_unstable();
    assert_eq!((clips, song), (vec![0, 2, 3], true));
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
        ("b.wav", 200.05, sure(100.0)),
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
fn a_whole_song_takes_short_files_along() {
    let files = |list: &[(&str, f64)]| -> Vec<String> {
        let files = list.iter().map(|(n, s)| (PathBuf::from(n), *s));
        let song = song_files(files.collect::<Vec<_>>(), 4);
        song.iter().map(|p| p.display().to_string()).collect()
    };
    let song = [("a_120bpm.wav", 180.0), ("b.wav", 180.0)];
    let short = [
        ("fx.wav", 12.3),
        ("chor_120bpm.wav", 45.1),
        // Sechs Takte, und ein anderes Tempo.
        ("loop.wav", 12.0),
        ("riff_90bpm.wav", 5.0),
    ];
    let all = [song.as_slice(), &short].concat();
    let want = ["a_120bpm.wav", "b.wav", "fx.wav", "chor_120bpm.wav"];
    assert_eq!(files(&all), want);
    // Ohne ganzen Song beginnt nichts gemeinsam bei 0.
    assert!(files(&[("a.wav", 180.0), ("b.wav", 181.0), ("c.wav", 32.0)]).is_empty());
    assert!(files(&[("a.wav", 32.0), ("b.wav", 32.0), ("c.wav", 3.0)]).is_empty());
}

#[test]
fn two_beats_say_nothing_about_a_song() {
    let song = targets(&[("a.wav", 200.0), ("b.wav", 200.0)]);
    let core = stem_core(&song).expect("Kern");
    let hear = |count: [u32; 2]| -> Vec<Heard> {
        let bpm = [100.0, 171.0];
        let files = song.iter().zip(count.into_iter().zip(bpm));
        files
            .map(|(target, (beat_count, bpm))| Heard {
                target: target.clone(),
                found: Some(Detected {
                    bpm,
                    name: String::new(),
                    path: target.path.clone(),
                    beats: Some(BeatInfo {
                        confidence: if beat_count < 16 { 1.0 } else { 0.7 },
                        beat_count,
                        ..beats(0.0)
                    }),
                }),
            })
            .collect()
    };
    let (group, found) = stem_group(&hear([100, 2]), &core, 4);
    assert_eq!((group.len(), found.map(|f| f.bpm)), (2, Some(100.0)));
    let (group, found) = stem_group(&hear([3, 2]), &core, 4);
    assert_eq!((group.len(), found), (2, None));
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
