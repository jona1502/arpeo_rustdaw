use super::*;
use std::error::Error;

fn desc(min: f32, max: f32, default: f32) -> ParamDescriptor {
    ParamDescriptor::new(ParamId(1), "Test", min, max, default).unwrap()
}

fn freq() -> ParamDescriptor {
    desc(20.0, 20_000.0, 1_000.0)
        .with_unit(Unit::Hertz)
        .with_curve(Curve::Exponential)
        .unwrap()
}

fn stepped() -> ParamDescriptor {
    desc(0.0, 3.0, 1.0)
        .with_curve(Curve::Stepped { steps: 4 })
        .unwrap()
}

fn assert_close(actual: f32, expected: f32, tolerance: f32) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} weicht von {expected} um mehr als {tolerance} ab"
    );
}

// ---- new ----

#[test]
#[ignore = "implemented in next commit"]
fn new_sets_defaults() {
    let p = ParamDescriptor::new(ParamId(9), "Gain", -60.0, 12.0, 0.0).unwrap();
    assert_eq!(p.id(), ParamId(9));
    assert_eq!(p.name(), "Gain");
    assert_eq!(p.min(), -60.0);
    assert_eq!(p.max(), 12.0);
    assert_eq!(p.default_value(), 0.0);
    assert_eq!(p.unit(), Unit::None);
    assert_eq!(p.curve(), Curve::Linear);
    assert!(p.is_automatable());
    assert_eq!(p.group(), None);
}

#[test]
#[ignore = "implemented in next commit"]
fn new_accepts_default_on_the_bounds() {
    assert!(ParamDescriptor::new(ParamId(1), "a", 0.0, 1.0, 0.0).is_ok());
    assert!(ParamDescriptor::new(ParamId(1), "a", 0.0, 1.0, 1.0).is_ok());
}

#[test]
#[ignore = "implemented in next commit"]
fn new_rejects_empty_name() {
    let err = ParamDescriptor::new(ParamId(1), "", 0.0, 1.0, 0.5).unwrap_err();
    assert_eq!(err, ParamError::EmptyName);
    let err = ParamDescriptor::new(ParamId(1), "  \t", 0.0, 1.0, 0.5).unwrap_err();
    assert_eq!(err, ParamError::EmptyName);
}

#[test]
#[ignore = "implemented in next commit"]
fn new_rejects_non_finite_values() {
    for (min, max, default) in [
        (f32::NAN, 1.0, 0.5),
        (0.0, f32::NAN, 0.5),
        (0.0, 1.0, f32::NAN),
        (f32::NEG_INFINITY, 1.0, 0.5),
        (0.0, f32::INFINITY, 0.5),
        (0.0, 1.0, f32::INFINITY),
    ] {
        let err = ParamDescriptor::new(ParamId(1), "a", min, max, default).unwrap_err();
        assert_eq!(err, ParamError::NotFinite, "{min} {max} {default}");
    }
}

#[test]
#[ignore = "implemented in next commit"]
fn new_rejects_min_not_below_max() {
    let equal = ParamDescriptor::new(ParamId(1), "a", 1.0, 1.0, 1.0).unwrap_err();
    assert_eq!(equal, ParamError::InvalidRange);
    let inverted = ParamDescriptor::new(ParamId(1), "a", 2.0, 1.0, 1.5).unwrap_err();
    assert_eq!(inverted, ParamError::InvalidRange);
}

#[test]
#[ignore = "implemented in next commit"]
fn new_rejects_default_outside_range() {
    let below = ParamDescriptor::new(ParamId(1), "a", 0.0, 1.0, -0.1).unwrap_err();
    assert_eq!(below, ParamError::DefaultOutOfRange);
    let above = ParamDescriptor::new(ParamId(1), "a", 0.0, 1.0, 1.1).unwrap_err();
    assert_eq!(above, ParamError::DefaultOutOfRange);
}

// ---- Builder ----

#[test]
#[ignore = "implemented in next commit"]
fn builders_set_their_fields() {
    let p = desc(0.0, 1.0, 0.5)
        .with_unit(Unit::Percent)
        .automatable(false)
        .in_group("Filter");
    assert_eq!(p.unit(), Unit::Percent);
    assert!(!p.is_automatable());
    assert_eq!(p.group(), Some("Filter"));
}

#[test]
#[ignore = "implemented in next commit"]
fn with_curve_rejects_exponential_with_non_positive_min() {
    for min in [0.0, -1.0] {
        let err = desc(min, 10.0, 5.0)
            .with_curve(Curve::Exponential)
            .unwrap_err();
        assert_eq!(err, ParamError::ExponentialNeedsPositiveMin);
    }
}

#[test]
#[ignore = "implemented in next commit"]
fn with_curve_accepts_exponential_with_positive_min() {
    let p = desc(0.001, 10.0, 1.0)
        .with_curve(Curve::Exponential)
        .unwrap();
    assert_eq!(p.curve(), Curve::Exponential);
}

#[test]
#[ignore = "implemented in next commit"]
fn with_curve_rejects_fewer_than_two_steps() {
    for steps in [0, 1] {
        let err = desc(0.0, 1.0, 0.0)
            .with_curve(Curve::Stepped { steps })
            .unwrap_err();
        assert_eq!(err, ParamError::TooFewSteps);
    }
}

#[test]
#[ignore = "implemented in next commit"]
fn with_curve_accepts_two_steps() {
    let p = desc(0.0, 1.0, 0.0)
        .with_curve(Curve::Stepped { steps: 2 })
        .unwrap();
    assert_eq!(p.curve(), Curve::Stepped { steps: 2 });
}

// ---- Fehlertyp ----

#[test]
#[ignore = "implemented in next commit"]
fn errors_have_distinct_non_empty_messages() {
    let all = [
        ParamError::EmptyName,
        ParamError::NotFinite,
        ParamError::InvalidRange,
        ParamError::DefaultOutOfRange,
        ParamError::ExponentialNeedsPositiveMin,
        ParamError::TooFewSteps,
    ];
    let messages: Vec<String> = all.iter().map(ToString::to_string).collect();
    for (i, m) in messages.iter().enumerate() {
        assert!(!m.is_empty());
        assert!(!messages[..i].contains(m), "doppelte Meldung: {m}");
    }
}

#[test]
fn param_error_is_a_std_error() {
    let err: Box<dyn Error> = Box::new(ParamError::EmptyName);
    assert!(err.source().is_none());
}

// ---- clamp ----

#[test]
#[ignore = "implemented in next commit"]
fn clamp_limits_to_range() {
    let p = desc(-1.0, 1.0, 0.25);
    assert_eq!(p.clamp(0.5), 0.5);
    assert_eq!(p.clamp(-3.0), -1.0);
    assert_eq!(p.clamp(3.0), 1.0);
    assert_eq!(p.clamp(f32::INFINITY), 1.0);
    assert_eq!(p.clamp(f32::NEG_INFINITY), -1.0);
}

#[test]
#[ignore = "implemented in next commit"]
fn clamp_maps_nan_to_default() {
    assert_eq!(desc(-1.0, 1.0, 0.25).clamp(f32::NAN), 0.25);
}

#[test]
#[ignore = "implemented in next commit"]
fn clamp_does_not_quantize_stepped_values() {
    assert_eq!(stepped().clamp(1.4), 1.4);
}

// ---- linear ----

#[test]
#[ignore = "implemented in next commit"]
fn linear_endpoints_are_exact() {
    let p = desc(-60.0, 12.0, 0.0);
    assert_eq!(p.normalize(-60.0), 0.0);
    assert_eq!(p.normalize(12.0), 1.0);
    assert_eq!(p.denormalize(0.0), -60.0);
    assert_eq!(p.denormalize(1.0), 12.0);
}

#[test]
#[ignore = "implemented in next commit"]
fn linear_midpoint() {
    let p = desc(-1.0, 3.0, 0.0);
    assert_close(p.normalize(1.0), 0.5, 1e-6);
    assert_close(p.denormalize(0.5), 1.0, 1e-6);
}

#[test]
#[ignore = "implemented in next commit"]
fn linear_round_trip() {
    let p = desc(-60.0, 12.0, 0.0);
    for i in 0..=20 {
        let norm = i as f32 / 20.0;
        assert_close(p.normalize(p.denormalize(norm)), norm, 1e-5);
    }
}

#[test]
#[ignore = "implemented in next commit"]
fn linear_survives_the_full_f32_range() {
    let p = desc(-f32::MAX, f32::MAX, 0.0);
    assert!(p.denormalize(0.5).is_finite());
    assert_close(p.normalize(0.0), 0.5, 1e-6);
    assert_eq!(p.denormalize(1.0), f32::MAX);
}

// ---- exponential ----

#[test]
#[ignore = "implemented in next commit"]
fn exponential_endpoints_are_exact() {
    let p = freq();
    assert_eq!(p.normalize(20.0), 0.0);
    assert_eq!(p.normalize(20_000.0), 1.0);
    assert_eq!(p.denormalize(0.0), 20.0);
    assert_eq!(p.denormalize(1.0), 20_000.0);
}

#[test]
#[ignore = "implemented in next commit"]
fn exponential_midpoint_is_the_geometric_mean() {
    let p = freq();
    assert_close(p.denormalize(0.5), 632.455_5, 0.01);
    assert_close(p.normalize(632.455_5), 0.5, 1e-5);
}

#[test]
#[ignore = "implemented in next commit"]
fn exponential_round_trip() {
    let p = freq();
    for i in 0..=20 {
        let norm = i as f32 / 20.0;
        assert_close(p.normalize(p.denormalize(norm)), norm, 1e-5);
    }
    for hz in [20.0, 55.0, 440.0, 1_000.0, 12_000.0, 20_000.0] {
        let back = p.denormalize(p.normalize(hz));
        assert_close(back, hz, hz * 1e-4);
    }
}

#[test]
#[ignore = "implemented in next commit"]
fn exponential_survives_extreme_ratios() {
    let p = desc(1e-30, 1e30, 1.0)
        .with_curve(Curve::Exponential)
        .unwrap();
    assert_close(p.normalize(1.0), 0.5, 1e-5);
    assert!(p.denormalize(0.25).is_finite());
}

// ---- stepped ----

#[test]
#[ignore = "implemented in next commit"]
fn stepped_denormalize_yields_only_the_steps() {
    let p = stepped();
    for i in 0..=1000 {
        let v = p.denormalize(i as f32 / 1000.0);
        assert!([0.0, 1.0, 2.0, 3.0].contains(&v), "{v}");
    }
    assert_eq!(p.denormalize(0.0), 0.0);
    assert_eq!(p.denormalize(0.3), 1.0);
    assert_eq!(p.denormalize(0.7), 2.0);
    assert_eq!(p.denormalize(1.0), 3.0);
}

#[test]
#[ignore = "implemented in next commit"]
fn stepped_normalize_snaps_to_the_nearest_step() {
    let p = stepped();
    assert_eq!(p.normalize(0.0), 0.0);
    assert_eq!(p.normalize(3.0), 1.0);
    assert_close(p.normalize(1.0), 1.0 / 3.0, 1e-6);
    assert_close(p.normalize(1.4), 1.0 / 3.0, 1e-6);
    assert_close(p.normalize(1.6), 2.0 / 3.0, 1e-6);
}

#[test]
#[ignore = "implemented in next commit"]
fn stepped_with_two_steps_is_a_switch() {
    let p = desc(0.0, 1.0, 0.0)
        .with_curve(Curve::Stepped { steps: 2 })
        .unwrap();
    assert_eq!(p.denormalize(0.4), 0.0);
    assert_eq!(p.denormalize(0.6), 1.0);
    assert_eq!(p.normalize(0.2), 0.0);
    assert_eq!(p.normalize(0.8), 1.0);
}

#[test]
#[ignore = "implemented in next commit"]
fn stepped_survives_a_huge_step_count() {
    let p = desc(0.0, 1.0, 0.0)
        .with_curve(Curve::Stepped { steps: u32::MAX })
        .unwrap();
    assert_eq!(p.denormalize(1.0), 1.0);
    assert!(p.denormalize(0.5).is_finite());
}

// ---- Randfälle ----

#[test]
#[ignore = "implemented in next commit"]
fn denormalize_clamps_outside_unit_range() {
    for p in [desc(-5.0, 5.0, 0.0), freq(), stepped()] {
        assert_eq!(p.denormalize(-0.5), p.min());
        assert_eq!(p.denormalize(1.5), p.max());
        assert_eq!(p.denormalize(f32::NEG_INFINITY), p.min());
        assert_eq!(p.denormalize(f32::INFINITY), p.max());
    }
}

#[test]
#[ignore = "implemented in next commit"]
fn normalize_clamps_outside_the_range() {
    for p in [desc(-5.0, 5.0, 0.0), freq(), stepped()] {
        assert_eq!(p.normalize(p.min() - 100.0), 0.0);
        assert_eq!(p.normalize(p.max() + 100.0), 1.0);
        assert_eq!(p.normalize(f32::NEG_INFINITY), 0.0);
        assert_eq!(p.normalize(f32::INFINITY), 1.0);
    }
}

#[test]
#[ignore = "implemented in next commit"]
fn nan_maps_to_the_default() {
    for p in [desc(-5.0, 5.0, 2.0), freq(), stepped()] {
        assert_eq!(p.denormalize(f32::NAN), p.default_value());
        assert_eq!(p.normalize(f32::NAN), p.normalize(p.default_value()));
        assert!(p.normalize(f32::NAN).is_finite());
    }
}
