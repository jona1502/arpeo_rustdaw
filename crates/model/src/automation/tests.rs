use super::*;

fn p(tick: u64, value: f32, curve: PointCurve) -> AutoPoint {
    AutoPoint {
        tick: Tick(tick),
        value,
        curve,
    }
}

fn lane() -> AutoLane {
    AutoLane::new(LaneId(0), AutoTarget::MasterVolume)
}

const ALL: [PointCurve; 8] = [
    PointCurve::Hold,
    PointCurve::Linear,
    PointCurve::EaseIn,
    PointCurve::EaseOut,
    PointCurve::SCurve,
    PointCurve::Bend(-1.0),
    PointCurve::Bend(0.0),
    PointCurve::Bend(1.0),
];

fn steps() -> impl Iterator<Item = f32> {
    (0..=100).map(|i| i as f32 / 100.0)
}

#[test]
fn every_shape_has_endpoints_zero_and_one() {
    for c in ALL {
        assert_eq!(c.shape(0.0), 0.0, "{c:?} at 0");
        assert_eq!(c.shape(1.0), 1.0, "{c:?} at 1");
    }
}

#[test]
fn every_shape_is_monotonic_and_in_range() {
    for c in ALL {
        let mut prev = 0.0;
        for t in steps() {
            let v = c.shape(t);
            assert!((0.0..=1.0).contains(&v), "{c:?} at {t}: {v}");
            assert!(v >= prev, "{c:?} falls at {t}");
            prev = v;
        }
    }
}

#[test]
fn shape_clamps_input_and_survives_nan() {
    for c in ALL {
        assert_eq!(c.shape(-5.0), 0.0);
        assert_eq!(c.shape(5.0), 1.0);
        assert_eq!(c.shape(f32::NAN), 0.0);
    }
}

#[test]
fn hold_stays_at_zero_until_the_end() {
    assert_eq!(PointCurve::Hold.shape(0.999), 0.0);
}

#[test]
fn fixed_shapes_match_their_formulas() {
    assert_eq!(PointCurve::Linear.shape(0.25), 0.25);
    assert_eq!(PointCurve::EaseIn.shape(0.5), 0.25);
    assert_eq!(PointCurve::EaseOut.shape(0.5), 0.75);
    assert!((PointCurve::SCurve.shape(0.25) - 0.15625).abs() < 1e-6);
    assert_eq!(PointCurve::SCurve.shape(0.5), 0.5);
}

#[test]
fn bend_zero_is_linear_and_sign_sets_direction() {
    for t in steps() {
        assert!((PointCurve::Bend(0.0).shape(t) - t).abs() < 1e-6);
    }
    assert!(PointCurve::Bend(1.0).shape(0.5) < 0.5);
    assert!(PointCurve::Bend(-1.0).shape(0.5) > 0.5);
    assert!((PointCurve::Bend(1.0).shape(0.5) - 0.5_f32.powi(4)).abs() < 1e-5);
}

#[test]
fn bend_clamps_out_of_range_and_nan_amount() {
    assert_eq!(
        PointCurve::Bend(7.0).shape(0.5),
        PointCurve::Bend(1.0).shape(0.5)
    );
    assert_eq!(
        PointCurve::Bend(-7.0).shape(0.5),
        PointCurve::Bend(-1.0).shape(0.5)
    );
    assert_eq!(PointCurve::Bend(f32::NAN).shape(0.5), 0.5);
}

#[test]
fn insert_keeps_points_sorted() {
    let mut l = lane();
    for t in [30, 10, 20] {
        l.insert_point(p(t, 0.5, PointCurve::Linear));
    }
    let ticks: Vec<_> = l.points.iter().map(|x| x.tick.0).collect();
    assert_eq!(ticks, [10, 20, 30]);
}

#[test]
fn insert_on_same_tick_replaces() {
    let mut l = lane();
    l.insert_point(p(10, 0.2, PointCurve::Linear));
    l.insert_point(p(10, 0.8, PointCurve::Hold));
    assert_eq!(l.points, [p(10, 0.8, PointCurve::Hold)]);
}

#[test]
fn insert_clamps_value_and_nan() {
    let mut l = lane();
    l.insert_point(p(1, 2.0, PointCurve::Linear));
    l.insert_point(p(2, -1.0, PointCurve::Linear));
    l.insert_point(p(3, f32::NAN, PointCurve::Linear));
    let v: Vec<_> = l.points.iter().map(|x| x.value).collect();
    assert_eq!(v, [1.0, 0.0, 0.0]);
}

#[test]
fn remove_point_returns_the_point() {
    let mut l = lane();
    l.insert_point(p(10, 0.5, PointCurve::Linear));
    assert_eq!(l.remove_point(Tick(5)), None);
    assert_eq!(
        l.remove_point(Tick(10)),
        Some(p(10, 0.5, PointCurve::Linear))
    );
    assert!(l.points.is_empty());
}

#[test]
fn move_point_changes_tick_and_value_and_keeps_order() {
    let mut l = lane();
    l.insert_point(p(10, 0.1, PointCurve::Linear));
    l.insert_point(p(20, 0.2, PointCurve::Hold));
    assert!(l.move_point(Tick(10), Tick(30), 0.9));
    let ticks: Vec<_> = l.points.iter().map(|x| x.tick.0).collect();
    assert_eq!(ticks, [20, 30]);
    assert_eq!(l.points[1], p(30, 0.9, PointCurve::Linear));
    assert!(!l.move_point(Tick(99), Tick(1), 0.0));
}

#[test]
fn move_point_onto_another_replaces_it() {
    let mut l = lane();
    l.insert_point(p(10, 0.1, PointCurve::Linear));
    l.insert_point(p(20, 0.2, PointCurve::Hold));
    assert!(l.move_point(Tick(10), Tick(20), 0.7));
    assert_eq!(l.points, [p(20, 0.7, PointCurve::Linear)]);
}

#[test]
fn value_at_empty_lane_is_none() {
    assert_eq!(lane().value_at(Tick(5)), None);
}

#[test]
fn value_at_before_between_after() {
    let mut l = lane();
    l.insert_point(p(100, 0.2, PointCurve::Linear));
    l.insert_point(p(200, 0.6, PointCurve::Hold));
    l.insert_point(p(300, 1.0, PointCurve::Linear));
    assert_eq!(l.value_at(Tick(0)), Some(0.2));
    assert_eq!(l.value_at(Tick(100)), Some(0.2));
    let mid = l.value_at(Tick(150)).unwrap();
    assert!((mid - 0.4).abs() < 1e-6);
    assert_eq!(l.value_at(Tick(200)), Some(0.6));
    assert_eq!(l.value_at(Tick(299)), Some(0.6)); // Hold
    assert_eq!(l.value_at(Tick(300)), Some(1.0));
    assert_eq!(l.value_at(Tick(9999)), Some(1.0));
}

#[test]
fn value_at_uses_the_curve_of_the_left_point() {
    let mut l = lane();
    l.insert_point(p(0, 0.0, PointCurve::EaseIn));
    l.insert_point(p(100, 1.0, PointCurve::Linear));
    assert!((l.value_at(Tick(50)).unwrap() - 0.25).abs() < 1e-6);
}

#[test]
fn value_at_single_point_is_constant() {
    let mut l = lane();
    l.insert_point(p(50, 0.3, PointCurve::Linear));
    assert_eq!(l.value_at(Tick(0)), Some(0.3));
    assert_eq!(l.value_at(Tick(500)), Some(0.3));
}

#[test]
fn modes_normalise_to_read() {
    use AutoMode::*;
    assert_eq!(Off.normalised(), Off);
    assert_eq!(Read.normalised(), Read);
    for m in [Touch, Latch, Write] {
        assert_eq!(m.normalised(), Read);
    }
}

#[test]
fn lane_normalise_modes_resets_recording_modes() {
    let mut l = lane();
    l.mode = AutoMode::Write;
    l.normalise_mode();
    assert_eq!(l.mode, AutoMode::Read);
}

#[test]
fn new_lane_is_read_and_empty() {
    let l = lane();
    assert_eq!(l.mode, AutoMode::Read);
    assert!(l.points.is_empty());
}
