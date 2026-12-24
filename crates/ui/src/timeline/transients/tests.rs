use super::*;
use crate::history::Edit;
use rustdaw_model::{AssetId, ClipContent, Fades, Note, Rgb, Track, TrackId, TrackKind};

const RATE: u32 = 48_000;
/// Ticks einer Sekunde bei 120 BPM.
const SEC: u64 = 1920;

fn audio(id: u32, start: u64, length: u64, offset: u64) -> Clip {
    Clip {
        comp_of: None,
        id: ClipId(id),
        start: Tick(start),
        length: Tick(length),
        offset: Tick(offset),
        name: format!("Take {id}"),
        color: None,
        content: ClipContent::Audio {
            warp: None,
            asset: AssetId(7),
            gain_db: 0.0,
            fades: Fades::NONE,
        },
    }
}

fn midi(id: u32, start: u64, length: u64) -> Clip {
    Clip {
        content: ClipContent::Midi {
            notes: vec![Note {
                start: Tick(0),
                length: Tick(100),
                pitch: 60,
                velocity: 100,
            }],
        },
        ..audio(id, start, length, 0)
    }
}

fn project_with(tracks: Vec<(TrackKind, Vec<Clip>)>) -> Project {
    let mut p = Project::new("T");
    for (i, (kind, clips)) in tracks.into_iter().enumerate() {
        let mut t = Track::new(TrackId(i as u32 + 1), "T", Rgb(1, 2, 3), kind);
        t.clips = clips;
        p.tracks.push(t);
    }
    p
}

fn frames_at(seconds: &[f64]) -> Vec<u64> {
    seconds
        .iter()
        .map(|s| (s * f64::from(RATE)).round() as u64)
        .collect()
}

fn find(p: &Project, id: u32) -> &Clip {
    p.tracks
        .iter()
        .flat_map(|t| &t.clips)
        .find(|c| c.id == ClipId(id))
        .expect("Clip")
}

fn ticks(values: &[u64]) -> Vec<Tick> {
    values.iter().map(|v| Tick(*v)).collect()
}

// Abbildung auf die Zeitleiste

#[test]
fn the_test_tempo_is_120_bpm() {
    let p = Project::new("T");
    assert_eq!(p.tempo_map.seconds_to_tick(1.0), Tick(SEC));
}

#[test]
fn transients_map_to_the_timeline_from_the_clip_start() {
    let p = project_with(vec![(TrackKind::Audio, vec![audio(1, SEC, 2 * SEC, 0)])]);
    let clip = find(&p, 1);
    let got = clip_transient_ticks(&p, clip, None, RATE, &frames_at(&[0.0, 0.5, 1.0]));
    // Die Datei beginnt mit dem Clip bei 1 s.
    assert_eq!(got, ticks(&[SEC, SEC + SEC / 2, 2 * SEC]));
}

#[test]
fn the_clip_offset_shifts_transients_and_drops_earlier_ones() {
    // Offset eine halbe Sekunde (960 Ticks), der Clip steht bei 1 s.
    let p = project_with(vec![(
        TrackKind::Audio,
        vec![audio(1, SEC, 2 * SEC, SEC / 2)],
    )]);
    let clip = find(&p, 1);
    let got = clip_transient_ticks(&p, clip, None, RATE, &frames_at(&[0.25, 0.5, 1.0, 2.0]));
    // 0,25 s liegt vor dem sichtbaren Material, 0,5 s genau am Clip Beginn.
    assert_eq!(got, ticks(&[SEC, SEC + SEC / 2, SEC + 3 * SEC / 2]));
}

#[test]
fn transients_at_or_after_the_clip_end_are_dropped() {
    let p = project_with(vec![(TrackKind::Audio, vec![audio(1, 0, SEC, 0)])]);
    let clip = find(&p, 1);
    let got = clip_transient_ticks(&p, clip, None, RATE, &frames_at(&[0.5, 1.0, 1.5]));
    assert_eq!(got, ticks(&[SEC / 2]));
}

#[test]
fn the_offset_uses_the_files_nominal_length_when_known() {
    // Datei von 2 s, beim Import 4 s auf der Zeitleiste (7680 Ticks): 1920 Ticks Offset sind
    // ein Viertel, also 0,5 s im Material.
    let clock = AssetClock {
        duration_seconds: 2.0,
        nominal_ticks: Tick(4 * SEC),
    };
    let p = Project::new("T");
    assert!((offset_seconds(&p, Some(clock), Tick(SEC)) - 0.5).abs() < 1e-9);
    assert!((offset_seconds(&p, None, Tick(SEC)) - 1.0).abs() < 1e-9);
    assert_eq!(offset_seconds(&p, Some(clock), Tick::ZERO), 0.0);
    let bad = AssetClock {
        duration_seconds: f64::NAN,
        nominal_ticks: Tick(4 * SEC),
    };
    assert!((offset_seconds(&p, Some(bad), Tick(SEC)) - 1.0).abs() < 1e-9);
}

#[test]
fn a_clock_changes_where_transients_land() {
    let p = project_with(vec![(TrackKind::Audio, vec![audio(1, 0, 4 * SEC, SEC)])]);
    let clip = find(&p, 1);
    let clock = AssetClock {
        duration_seconds: 2.0,
        nominal_ticks: Tick(4 * SEC),
    };
    // Offset 0,5 s im Material: der Einsatz bei 0,5 s liegt am Clip Beginn, der bei 1 s 0,5 s
    // danach.
    let got = clip_transient_ticks(&p, clip, Some(clock), RATE, &frames_at(&[0.5, 1.0]));
    assert_eq!(got, ticks(&[0, SEC / 2]));
}

#[test]
fn a_zero_sample_rate_or_no_frames_give_nothing() {
    let p = project_with(vec![(TrackKind::Audio, vec![audio(1, 0, SEC, 0)])]);
    let clip = find(&p, 1);
    assert!(clip_transient_ticks(&p, clip, None, 0, &[10, 20]).is_empty());
    assert!(clip_transient_ticks(&p, clip, None, RATE, &[]).is_empty());
}

// Karte und Magnete

#[test]
fn the_map_serves_clips_and_a_merged_sorted_list() {
    let mut by_clip = HashMap::new();
    by_clip.insert(ClipId(1), ticks(&[300, 100]));
    by_clip.insert(ClipId(2), ticks(&[100, 200]));
    let map = TransientMap::from_clips(by_clip);
    assert!(!map.is_empty());
    assert_eq!(map.clip(ClipId(2)), ticks(&[100, 200]).as_slice());
    assert!(map.clip(ClipId(9)).is_empty());
    let magnets = map.magnets(0);
    assert_eq!(magnets.nearest(Tick(100)), Some(Tick(100)));
    assert_eq!(magnets.nearest(Tick(200)), Some(Tick(200)));
    assert_eq!(magnets.nearest(Tick(300)), Some(Tick(300)));
    assert_eq!(magnets.nearest(Tick(250)), None);
    assert!(TransientMap::default().is_empty());
}

#[test]
fn magnets_pick_the_nearest_within_the_radius() {
    let map = TransientMap::from_clips(HashMap::from([(ClipId(1), ticks(&[100, 200, 205]))]));
    let m = map.magnets(10);
    assert_eq!(m.nearest(Tick(203)), Some(Tick(205)));
    assert_eq!(m.nearest(Tick(190)), Some(Tick(200)));
    assert_eq!(m.nearest(Tick(150)), None);
    assert_eq!(m.nearest(Tick(0)), None);
    assert_eq!(m.nearest(Tick(215)), Some(Tick(205)));
    assert_eq!(m.nearest(Tick(216)), None);
}

#[test]
fn magnets_prefer_the_earlier_one_on_a_tie() {
    let map = TransientMap::from_clips(HashMap::from([(ClipId(1), ticks(&[100, 110]))]));
    assert_eq!(map.magnets(10).nearest(Tick(105)), Some(Tick(100)));
}

#[test]
fn no_magnets_never_snap() {
    assert_eq!(Magnets::NONE.nearest(Tick(5)), None);
}

#[test]
fn the_magnet_radius_follows_the_zoom() {
    assert_eq!(magnet_radius(0.1), 80);
    assert_eq!(magnet_radius(100.0), 1);
    assert_eq!(magnet_radius(0.0), 1);
    assert_eq!(magnet_radius(f64::NAN), 1);
    assert_eq!(magnet_radius(f64::INFINITY), 1);
}

// Teilen

#[test]
fn split_points_are_strictly_inside_sorted_and_unique() {
    let clip = audio(1, 1920, 3840, 0);
    let got = split_ticks(&clip, &ticks(&[1000, 1920, 3000, 2000, 2000, 5760, 6000]));
    assert_eq!(got, ticks(&[2000, 3000]));
    assert!(split_ticks(&clip, &[]).is_empty());
}

#[test]
fn splitting_at_transients_cuts_into_contiguous_slices() {
    let mut p = project_with(vec![(TrackKind::Audio, vec![audio(1, 1000, 3000, 500)])]);
    let mut next = 100;
    let edit = split_at_transients_edit(&p, ClipId(1), &ticks(&[2500, 1800, 3400]), || {
        next += 1;
        ClipId(next - 1)
    })
    .expect("Edit");
    let before = p.clone();
    edit.reserve_ids(&mut p);
    edit.apply_project(&mut p);
    let clips = &p.tracks[0].clips;
    assert_eq!(clips.len(), 4);
    let layout: Vec<(u32, u64, u64, u64)> = clips
        .iter()
        .map(|c| (c.id.0, c.start.0, c.length.0, c.offset.0))
        .collect();
    assert_eq!(
        layout,
        vec![
            (1, 1000, 800, 500),
            (100, 1800, 700, 1300),
            (101, 2500, 900, 2000),
            (102, 3400, 600, 2900),
        ]
    );
    assert_eq!(clips.last().expect("Clip").end(), Tick(4000));
    // Ein Undo Schritt stellt alles wieder her.
    edit.revert_project(&mut p);
    assert_eq!(p.tracks, before.tracks);
    assert_eq!(edit.label(), "Clip an Transienten teilen");
    assert_eq!(
        edit.new_clip_ids(),
        vec![ClipId(100), ClipId(101), ClipId(102)]
    );
}

#[test]
fn splitting_without_inner_points_or_clip_does_nothing() {
    let p = project_with(vec![(TrackKind::Audio, vec![audio(1, 1000, 3000, 0)])]);
    let id = || ClipId(50);
    assert!(split_at_transients_edit(&p, ClipId(1), &[], id).is_none());
    assert!(split_at_transients_edit(&p, ClipId(1), &ticks(&[1000, 4000, 9000]), id).is_none());
    assert!(split_at_transients_edit(&p, ClipId(9), &ticks(&[2000]), id).is_none());
}

#[test]
fn the_slices_keep_the_outer_fades_only() {
    let mut clip = audio(1, 0, 4000, 0);
    clip.content = ClipContent::Audio {
        warp: None,
        asset: AssetId(7),
        gain_db: 0.0,
        fades: Fades {
            fade_in: Tick(100),
            fade_out: Tick(200),
            ..Fades::NONE
        },
    };
    let mut p = project_with(vec![(TrackKind::Audio, vec![clip])]);
    let mut next = 10;
    let edit = split_at_transients_edit(&p, ClipId(1), &ticks(&[1000, 2000]), || {
        next += 1;
        ClipId(next)
    })
    .expect("Edit");
    edit.apply_project(&mut p);
    let fades = |c: &Clip| match &c.content {
        ClipContent::Audio { fades, .. } => (fades.fade_in.0, fades.fade_out.0),
        ClipContent::Midi { .. } => (0, 0),
    };
    let got: Vec<(u64, u64)> = p.tracks[0].clips.iter().map(fades).collect();
    assert_eq!(got, vec![(100, 0), (0, 0), (0, 200)]);
}

// Quantisieren, Mathematik

fn slice(id: u32, start: u64, length: u64) -> Slice {
    Slice {
        clip: ClipId(id),
        start: Tick(start),
        length: Tick(length),
    }
}

fn to_grid(t: Tick) -> Tick {
    Tick((t.0 + 480) / 960 * 960)
}

fn layout(slices: &[Slice]) -> Vec<(u64, u64)> {
    slices.iter().map(|s| (s.start.0, s.length.0)).collect()
}

#[test]
fn full_strength_moves_each_start_onto_the_grid_and_closes_the_seams() {
    let got = quantize_slices(
        &[
            slice(1, 0, 1000),
            slice(2, 1000, 1000),
            slice(3, 2000, 1000),
        ],
        to_grid,
        1.0,
    );
    // Lückenlos aneinander: der Vorgänger reicht bis zum neuen Beginn, der letzte behält seine
    // Länge.
    assert_eq!(layout(&got), vec![(0, 960), (960, 960), (1920, 1000)]);
    assert_eq!(got[1].clip, ClipId(2));
}

#[test]
fn partial_strength_moves_partway() {
    let input = [
        slice(1, 0, 1000),
        slice(2, 1000, 1000),
        slice(3, 2000, 1000),
    ];
    let got = quantize_slices(&input, to_grid, 0.5);
    // 1000 -> 960: 20 Ticks von 40, 2000 -> 1920: 40 Ticks von 80.
    assert_eq!(layout(&got), vec![(0, 980), (980, 980), (1960, 1000)]);
}

#[test]
fn zero_strength_changes_nothing() {
    let input = [slice(1, 0, 1000), slice(2, 1000, 1000)];
    assert_eq!(quantize_slices(&input, to_grid, 0.0), input.to_vec());
    // Ungültige Stärken: NaN zählt als 0, mehr als 1 als 1.
    assert_eq!(quantize_slices(&input, to_grid, f64::NAN), input.to_vec());
    assert_eq!(
        quantize_slices(&input, to_grid, 7.0),
        quantize_slices(&input, to_grid, 1.0)
    );
}

#[test]
fn a_late_slice_stretches_the_previous_end_over_the_gap() {
    // 1500 liegt näher an 1920 als an 960.
    let got = quantize_slices(&[slice(1, 0, 1500), slice(2, 1500, 500)], to_grid, 1.0);
    assert_eq!(layout(&got), vec![(0, 1920), (1920, 500)]);
}

#[test]
fn separate_slices_keep_their_length_unless_they_would_overlap() {
    // Lücke im Original (900 bis 1000): der Vorgänger bleibt 900 lang.
    let apart = quantize_slices(&[slice(1, 0, 900), slice(2, 1000, 500)], to_grid, 1.0);
    assert_eq!(layout(&apart), vec![(0, 900), (960, 500)]);
    // Der Nachfolger rückt auf 960, der Vorgänger (bis 990) wird gekürzt.
    let overlap = quantize_slices(&[slice(1, 0, 990), slice(2, 1000, 500)], to_grid, 1.0);
    assert_eq!(layout(&overlap), vec![(0, 960), (960, 500)]);
}

#[test]
fn slices_never_collapse_when_the_grid_pulls_them_together() {
    let got = quantize_slices(&[slice(1, 1, 1), slice(2, 2, 1)], |_| Tick(0), 1.0);
    assert_eq!(layout(&got), vec![(0, 1), (1, 1)]);
}

#[test]
fn nothing_to_quantize_gives_nothing() {
    assert!(quantize_slices(&[], to_grid, 1.0).is_empty());
}

// Quantisieren, Edit

fn sliced_project() -> Project {
    project_with(vec![(
        TrackKind::Audio,
        vec![
            audio(10, 0, 1000, 0),
            audio(11, 1000, 1000, 1000),
            audio(12, 2000, 1000, 2000),
        ],
    )])
}

#[test]
fn the_quantize_edit_is_one_undo_step() {
    let mut p = sliced_project();
    let before = p.clone();
    // Reihenfolge der Auswahl spielt keine Rolle.
    let edit =
        quantize_edit(&p, &[ClipId(12), ClipId(10), ClipId(11)], Snap::Div(4), 100).expect("Edit");
    edit.apply_project(&mut p);
    let got: Vec<(u64, u64, u64)> = p.tracks[0]
        .clips
        .iter()
        .map(|c| (c.start.0, c.length.0, c.offset.0))
        .collect();
    // Der Offset bleibt: der Inhalt wandert mit dem Beginn.
    assert_eq!(got, vec![(0, 960, 0), (960, 960, 1000), (1920, 1000, 2000)]);
    assert_eq!(edit.label(), "3 Clips quantisieren");
    edit.revert_project(&mut p);
    assert_eq!(p, before);
}

#[test]
fn the_quantize_strength_is_in_percent() {
    let mut p = sliced_project();
    let edit =
        quantize_edit(&p, &[ClipId(10), ClipId(11), ClipId(12)], Snap::Div(4), 50).expect("Edit");
    edit.apply_project(&mut p);
    let starts: Vec<u64> = p.tracks[0].clips.iter().map(|c| c.start.0).collect();
    assert_eq!(starts, vec![0, 980, 1960]);
}

#[test]
fn quantizing_without_effect_gives_none() {
    let p = sliced_project();
    let all = [ClipId(10), ClipId(11), ClipId(12)];
    assert!(quantize_edit(&p, &all, Snap::Off, 100).is_none());
    assert!(quantize_edit(&p, &all, Snap::Div(4), 0).is_none());
    assert!(quantize_edit(&p, &[], Snap::Div(4), 100).is_none());
    assert!(quantize_edit(&p, &[ClipId(99)], Snap::Div(4), 100).is_none());
    // Schon auf dem Raster: ein einzelner Clip bei 0.
    assert!(quantize_edit(&p, &[ClipId(10)], Snap::Div(4), 100).is_none());
}

#[test]
fn quantizing_skips_midi_and_handles_tracks_separately() {
    let mut p = project_with(vec![
        (TrackKind::Audio, vec![audio(10, 1000, 1000, 0)]),
        (TrackKind::Audio, vec![audio(20, 1100, 500, 0)]),
        (TrackKind::Midi, vec![midi(30, 1000, 1000)]),
    ]);
    let edit =
        quantize_edit(&p, &[ClipId(10), ClipId(20), ClipId(30)], Snap::Div(4), 100).expect("Edit");
    edit.apply_project(&mut p);
    assert_eq!(find(&p, 10).start, Tick(960));
    assert_eq!(find(&p, 20).start, Tick(960));
    assert_eq!(find(&p, 30).start, Tick(1000));
    // Jeder Clip ist letzter seiner Spur: die Länge bleibt.
    assert_eq!(find(&p, 10).length, Tick(1000));
}

#[test]
fn a_single_quantized_clip_is_labelled_by_name() {
    let p = project_with(vec![(TrackKind::Audio, vec![audio(10, 1000, 1000, 0)])]);
    let edit = quantize_edit(&p, &[ClipId(10)], Snap::Div(4), 100).expect("Edit");
    assert_eq!(edit.label(), "Clip Take 10 quantisieren");
}

// Teilen mehrerer Clips, Menü

fn map_of(entries: &[(u32, &[u64])]) -> TransientMap {
    TransientMap::from_clips(
        entries
            .iter()
            .map(|(id, t)| (ClipId(*id), ticks(t)))
            .collect(),
    )
}

#[test]
fn splitting_several_clips_of_one_track_undoes_in_one_step() {
    let mut p = project_with(vec![(
        TrackKind::Audio,
        vec![audio(1, 0, 1000, 0), audio(2, 2000, 1000, 0)],
    )]);
    let before = p.clone();
    let map = map_of(&[(1, &[400, 700]), (2, &[2500])]);
    let mut next = 50;
    let edit = split_selected_edit(&p, &[ClipId(1), ClipId(2)], &map, || {
        next += 1;
        ClipId(next)
    })
    .expect("Edit");
    edit.reserve_ids(&mut p);
    edit.apply_project(&mut p);
    let starts: Vec<u64> = p.tracks[0].clips.iter().map(|c| c.start.0).collect();
    assert_eq!(starts, vec![0, 400, 700, 2000, 2500]);
    assert_eq!(edit.new_clip_ids().len(), 3);
    edit.revert_project(&mut p);
    assert_eq!(p.tracks, before.tracks);
}

#[test]
fn splitting_skips_midi_and_clips_without_inner_transients() {
    let p = project_with(vec![
        (TrackKind::Audio, vec![audio(1, 0, 1000, 0)]),
        (TrackKind::Midi, vec![midi(2, 0, 1000)]),
    ]);
    let map = map_of(&[(1, &[0]), (2, &[500])]);
    let id = || ClipId(70);
    assert!(split_selected_edit(&p, &[ClipId(1), ClipId(2)], &map, id).is_none());
    assert!(split_selected_edit(&p, &[], &map, id).is_none());
}

#[test]
fn the_menu_extras_follow_what_is_possible() {
    use ClipMenuItem::*;
    assert_eq!(menu_extras(false, false, false), vec![ToggleTransients]);
    assert_eq!(
        menu_extras(true, true, true),
        vec![ToggleTransients, SplitAtTransients, Quantize]
    );
    assert_eq!(
        menu_extras(true, false, true),
        vec![ToggleTransients, Quantize]
    );
    assert_eq!(
        menu_extras(true, true, false),
        vec![ToggleTransients, SplitAtTransients]
    );
}
