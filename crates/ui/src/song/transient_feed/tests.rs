use super::*;
use crate::song::import::AssetInfo;
use crate::transients::TransientSet;
use rustdaw_model::{
    AssetId, Clip, ClipContent, ClipId, Fades, Note, Rgb, Tick, Track, TrackId, TrackKind,
};
use std::path::PathBuf;

const RATE: u32 = 48_000;

fn clip(id: u32, asset: AssetId, start: u64, length: u64, offset: u64) -> Clip {
    Clip {
        comp_of: None,
        id: ClipId(id),
        start: Tick(start),
        length: Tick(length),
        offset: Tick(offset),
        name: String::new(),
        color: None,
        content: ClipContent::Audio {
            warp: None,
            asset,
            gain_db: 0.0,
            fades: Fades::NONE,
        },
    }
}

fn info(path: &str) -> AssetInfo {
    AssetInfo {
        path: PathBuf::from(path),
        duration_seconds: 4.0,
        nominal_ticks: Tick(7680),
        peaks: Vec::new(),
        detail: None,
    }
}

/// Zwei Clips derselben Datei, ein Clip einer zweiten, ein Clip ohne Eintrag, ein MIDI Clip.
fn setup() -> (Project, AssetTable, AssetId, AssetId) {
    let mut assets = AssetTable::new();
    let a = assets.register(info("/m/a.wav"));
    let b = assets.register(info("/m/b.wav"));
    let mut t = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Audio);
    t.clips = vec![
        clip(1, a, 0, 3840, 0),
        clip(2, a, 10_000, 1920, 960),
        clip(3, b, 20_000, 3840, 0),
        clip(4, AssetId(99), 30_000, 3840, 0),
    ];
    let mut m = Track::new(TrackId(2), "M", Rgb(1, 2, 3), TrackKind::Midi);
    m.clips = vec![Clip {
        content: ClipContent::Midi {
            notes: vec![Note {
                start: Tick(0),
                length: Tick(10),
                pitch: 60,
                velocity: 100,
            }],
        },
        ..clip(5, a, 0, 100, 0)
    }];
    let mut p = Project::new("T");
    p.tracks = vec![t, m];
    (p, assets, a, b)
}

fn set_at(seconds: &[f64]) -> TransientSet {
    TransientSet {
        sample_rate: RATE,
        frames: seconds
            .iter()
            .map(|s| (s * f64::from(RATE)).round() as u64)
            .collect(),
    }
}

#[test]
fn every_file_is_wanted_once_at_the_given_sensitivity() {
    let (p, assets, _, _) = setup();
    let keys = wanted_keys(&p, &assets, 0.5);
    let paths: Vec<&str> = keys
        .iter()
        .map(|k| k.path.to_str().expect("Pfad"))
        .collect();
    assert_eq!(paths, vec!["/m/a.wav", "/m/b.wav"]);
    assert!(keys.iter().all(|k| k.step == 10));
    assert_eq!(wanted_keys(&p, &assets, 1.0)[0].step, 20);
}

#[test]
fn no_clips_want_nothing() {
    let (_, assets, _, _) = setup();
    assert!(wanted_keys(&Project::new("T"), &assets, 0.5).is_empty());
}

#[test]
fn the_map_places_each_clip_by_its_own_offset() {
    let (p, assets, _, _) = setup();
    let mut cache = TransientCache::default();
    let key_a = TransientKey::new(std::path::Path::new("/m/a.wav"), 0.5);
    cache.request(&key_a);
    // Einsätze der Datei bei 0, 0,5 und 1,5 s.
    cache.finish(&key_a, Ok(set_at(&[0.0, 0.5, 1.5])));
    let map = build_map(&p, &assets, &cache, 0.5);
    // Clip 1 beginnt bei 0, ohne Offset: 120 BPM, eine Sekunde sind 1920 Ticks.
    assert_eq!(map.clip(ClipId(1)), &[Tick(0), Tick(960), Tick(2880)]);
    // Clip 2 steht bei 10 000, Offset 960 Ticks von 7680 bei 4 s Dauer sind 0,5 s im Material:
    // der Einsatz bei 0,5 s liegt am Beginn, der bei 1,5 s 1920 Ticks später (Ende bei 11 920).
    assert_eq!(map.clip(ClipId(2)), &[Tick(10_000)]);
}

#[test]
fn clips_without_a_ready_result_or_audio_have_no_transients() {
    let (p, assets, _, _) = setup();
    let mut cache = TransientCache::default();
    let key_a = TransientKey::new(std::path::Path::new("/m/a.wav"), 0.5);
    let key_b = TransientKey::new(std::path::Path::new("/m/b.wav"), 0.5);
    cache.request(&key_a);
    cache.finish(&key_a, Ok(set_at(&[0.5])));
    cache.request(&key_b);
    cache.finish(&key_b, Err("kaputt".to_string()));
    let map = build_map(&p, &assets, &cache, 0.5);
    assert!(!map.clip(ClipId(1)).is_empty());
    for id in [3, 4, 5] {
        assert!(map.clip(ClipId(id)).is_empty(), "Clip {id}");
    }
    // Ein anderer Empfindlichkeitsschritt findet nichts im Cache.
    assert!(build_map(&p, &assets, &cache, 0.9).is_empty());
}
