use rustdaw_model::{PPQ, TimeSig};

use super::*;

fn target(clip: u32, name: &str, seconds: f64) -> WarpTarget {
    WarpTarget {
        clip: ClipId(clip),
        path: PathBuf::from("/m").join(name),
        duration_seconds: seconds,
    }
}

fn group(files: &[(&str, f64)]) -> Vec<u32> {
    let targets: Vec<WarpTarget> = files
        .iter()
        .enumerate()
        .map(|(i, (name, seconds))| target(i as u32, name, *seconds))
        .collect();
    stem_group(&targets).iter().map(|t| t.clip.0).collect()
}

fn beats(first_downbeat: f64) -> BeatInfo {
    BeatInfo {
        first_downbeat,
        first_audible: 0.0,
        bar_seconds: 2.0,
        confidence: 0.9,
        downbeat_confidence: 0.9,
    }
}

#[test]
fn long_files_of_almost_the_same_length_are_stems() {
    assert_eq!(group(&[("a.wav", 200.0), ("b.wav", 201.9)]), [0, 1]);
    assert!(group(&[("a.wav", 200.0), ("b.wav", 202.1)]).is_empty());
    assert!(group(&[("a.wav", 200.0)]).is_empty());
    assert!(group(&[]).is_empty());
}

#[test]
fn loops_of_the_same_length_are_not_stems() {
    assert!(group(&[("a.wav", 16.0), ("b.wav", 16.0)]).is_empty());
    assert!(group(&[("a.wav", 29.9), ("b.wav", 29.9), ("c.wav", 200.0)]).is_empty());
}

#[test]
fn a_trimmed_stem_belongs_to_the_others() {
    let files = [("a.wav", 200.0), ("fx.wav", 12.0), ("b.wav", 200.0)];
    assert_eq!(group(&files), [0, 1, 2]);
}

#[test]
fn another_tempo_in_the_name_is_no_stem() {
    let files = [("a.wav", 200.0), ("b.wav", 200.0), ("loop_90bpm.wav", 8.0)];
    assert_eq!(group(&files), [0, 1]);
    assert!(group(&[("a_90bpm.wav", 200.0), ("b_120bpm.wav", 200.0)]).is_empty());
    let named = [
        ("a_90bpm.wav", 200.0),
        ("b_90bpm.wav", 200.0),
        ("c_90bpm.wav", 9.0),
    ];
    assert_eq!(group(&named), [0, 1, 2]);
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
