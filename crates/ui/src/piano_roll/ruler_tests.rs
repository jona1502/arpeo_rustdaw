use super::*;
use rustdaw_model::{PPQ, TimeSig};

const BAR: u64 = 4 * PPQ;

fn vp(scroll: f64) -> Viewport {
    let mut v = Viewport::new(1000.0, 0.1);
    v.set_scroll_ticks(scroll);
    v
}

fn map() -> TempoMap {
    TempoMap::new(120.0, TimeSig::COMMON)
}

fn bars(lines: &[RulerLine]) -> Vec<(u32, i64)> {
    lines
        .iter()
        .filter(|l| l.kind == GridKind::Bar)
        .map(|l| (l.bar, l.x.round() as i64))
        .collect()
}

#[test]
fn a_clip_at_bar_five_counts_from_five() {
    let lines = song_lines(&vp(0.0), Tick(4 * BAR), &map(), Snap::Div(16));
    assert_eq!(bars(&lines), vec![(5, 0), (6, 384), (7, 768)]);
    let first: Vec<GridKind> = lines.iter().take(5).map(|l| l.kind).collect();
    assert_eq!(first[0], GridKind::Bar);
    assert_eq!(first[1], GridKind::Subdivision);
    assert_eq!(first[4], GridKind::Beat);
}

#[test]
fn a_clip_inside_a_bar_shows_the_bars_of_the_song() {
    let lines = song_lines(&vp(0.0), Tick(BAR + PPQ), &map(), Snap::Beat);
    assert_eq!(bars(&lines), vec![(3, 288), (4, 672)]);
    // Und ein gescrollter Ausschnitt genauso.
    let lines = song_lines(&vp(960.0), Tick(BAR + PPQ), &map(), Snap::Beat);
    assert_eq!(bars(&lines), vec![(3, 192), (4, 576), (5, 960)]);
}

#[test]
fn a_new_time_signature_inside_the_clip_changes_the_bars() {
    let mut map = map();
    map.set_time_sig(2, TimeSig::new(3, 4).expect("3/4"));
    let lines = song_lines(&vp(0.0), Tick::ZERO, &map, Snap::Beat);
    assert_eq!(bars(&lines), vec![(1, 0), (2, 384), (3, 672), (4, 960)]);
    let beats = lines.iter().filter(|l| l.kind == GridKind::Beat).count();
    assert_eq!(beats, 3 + 2 + 2);
}

#[test]
fn only_as_many_numbers_as_fit() {
    let mut v = Viewport::new(1000.0, 0.005);
    v.set_scroll_ticks(0.0);
    let lines = song_lines(&v, Tick::ZERO, &map(), Snap::Div(16));
    let labels: Vec<f64> = lines.iter().filter(|l| l.labeled).map(|l| l.x).collect();
    assert!(labels.len() > 3);
    assert!(labels.windows(2).all(|w| w[1] - w[0] > 20.0), "{labels:?}");
}

#[test]
fn the_playhead_is_relative_to_the_clip() {
    assert_eq!(clip_position(Tick(100), Tick(40)), Some(Tick(60)));
    assert_eq!(clip_position(Tick(40), Tick(40)), Some(Tick::ZERO));
    assert_eq!(clip_position(Tick(39), Tick(40)), None);
}
