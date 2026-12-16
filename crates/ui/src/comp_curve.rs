//! Kennlinie des Kompressors für das Fenster, mit Schwelle, Verhältnis und Knie.
//!
//! Reine Rechnung ohne gpui, nach der statischen Kennlinie der Engine (`dsp::compressor`,
//! `static_gr_db`): unter der Schwelle minus halbes Knie unverändert, im Knie ein quadratischer
//! Übergang, darüber 1 zu Verhältnis. Ein Verhältnis ab 100 gilt als unendlich (Begrenzer).
//! Der Ausgleich (Makeup) ist nicht Teil der Kurve, sie zeigt nur die Absenkung.

/// Kleinster Pegel der Kurve in dB, auf beiden Achsen.
pub const CURVE_MIN_DB: f32 = -60.0;
/// Größter Pegel der Kurve in dB, auf beiden Achsen.
pub const CURVE_MAX_DB: f32 = 0.0;

/// Ab diesem Verhältnis rechnet die Engine mit unendlich.
const RATIO_INF: f32 = 100.0;
/// Grenzen der Engine für Verhältnis und Knie.
const MIN_RATIO: f32 = 1.0;
const MAX_KNEE_DB: f32 = 48.0;

/// Einstellungen, die die Kennlinie bestimmen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompShape {
    /// Schwelle in dB.
    pub threshold_db: f32,
    /// Verhältnis, 1 bis 100 (100 und mehr gilt als unendlich).
    pub ratio: f32,
    /// Kniebreite in dB, 0 bis 48.
    pub knee_db: f32,
}

/// Absenkung in dB (0 oder negativ) für den Eingangspegel `level_db`.
pub fn gain_reduction_db(shape: CompShape, level_db: f32) -> f32 {
    let threshold = if shape.threshold_db.is_nan() {
        -18.0
    } else {
        shape.threshold_db
    };
    let ratio = if shape.ratio.is_nan() {
        MIN_RATIO
    } else {
        shape.ratio.clamp(MIN_RATIO, RATIO_INF)
    };
    let knee = if shape.knee_db.is_nan() {
        0.0
    } else {
        shape.knee_db.clamp(0.0, MAX_KNEE_DB)
    };
    let slope = if ratio >= RATIO_INF {
        -1.0
    } else {
        1.0 / ratio - 1.0
    };
    let level = if level_db.is_nan() {
        CURVE_MIN_DB
    } else {
        level_db
    };
    let over = level - threshold;
    if 2.0 * over < -knee {
        0.0
    } else if knee > 0.0 && 2.0 * over <= knee {
        let x = over + knee * 0.5;
        slope * x * x / (2.0 * knee)
    } else {
        slope * over
    }
}

/// Ausgangspegel in dB für den Eingangspegel `level_db`, ohne Ausgleich.
pub fn output_db(shape: CompShape, level_db: f32) -> f32 {
    let level = if level_db.is_nan() {
        CURVE_MIN_DB
    } else {
        level_db
    };
    level + gain_reduction_db(shape, level)
}

/// `count` Punkte der Kennlinie (Eingang, Ausgang) in dB, gleichmäßig verteilt von
/// [`CURVE_MIN_DB`] bis [`CURVE_MAX_DB`]. Bei weniger als 2 Punkten wird 2 genommen.
pub fn curve(shape: CompShape, count: usize) -> Vec<(f32, f32)> {
    let count = count.max(2);
    (0..count)
        .map(|i| {
            let level =
                CURVE_MIN_DB + (CURVE_MAX_DB - CURVE_MIN_DB) * i as f32 / (count - 1) as f32;
            (level, output_db(shape, level))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(threshold_db: f32, ratio: f32, knee_db: f32) -> CompShape {
        CompShape {
            threshold_db,
            ratio,
            knee_db,
        }
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn below_the_threshold_nothing_changes() {
        let s = shape(-20.0, 4.0, 0.0);
        for level in [-60.0, -40.0, -20.5] {
            assert_eq!(gain_reduction_db(s, level), 0.0, "{level}");
            assert!(close(output_db(s, level), level));
        }
    }

    #[test]
    fn hard_knee_follows_one_to_ratio_above_the_threshold() {
        let s = shape(-20.0, 4.0, 0.0);
        assert!(close(output_db(s, -20.0), -20.0));
        assert!(close(output_db(s, 0.0), -15.0));
        assert!(close(gain_reduction_db(s, 0.0), -15.0));
        assert!(close(output_db(s, -12.0), -18.0));
    }

    #[test]
    fn soft_knee_matches_the_engine_formula() {
        // Engine: slope * (over + knee/2)^2 / (2 knee), slope = 1/ratio - 1.
        let s = shape(-20.0, 4.0, 10.0);
        let want = |level: f32| {
            let over = level + 20.0;
            -0.75 * (over + 5.0).powi(2) / 20.0
        };
        for level in [-25.0, -22.0, -20.0, -18.0, -15.0] {
            assert!(close(gain_reduction_db(s, level), want(level)), "{level}");
        }
        assert_eq!(gain_reduction_db(s, -25.5), 0.0);
        assert!(
            close(gain_reduction_db(s, -10.0), -0.75 * 10.0),
            "ab Kniemitte oben"
        );
        let at_knee_top = gain_reduction_db(s, -15.0);
        assert!(close(at_knee_top, -0.75 * 5.0), "Knie schließt stetig an");
    }

    #[test]
    fn ratio_one_is_a_straight_line_and_high_ratio_limits() {
        let flat = shape(-30.0, 1.0, 6.0);
        for level in [-60.0, -30.0, 0.0] {
            assert!(close(output_db(flat, level), level), "{level}");
        }
        let limit = shape(-10.0, 100.0, 0.0);
        assert!(close(output_db(limit, 0.0), -10.0));
        assert!(close(output_db(shape(-10.0, 500.0, 0.0), 0.0), -10.0));
    }

    #[test]
    fn output_never_exceeds_the_input_and_rises_with_it() {
        for s in [
            shape(-18.0, 2.0, 6.0),
            shape(-40.0, 10.0, 48.0),
            shape(0.0, 100.0, 0.0),
        ] {
            let mut last = f32::NEG_INFINITY;
            for i in 0..=120 {
                let level = -60.0 + i as f32 * 0.5;
                let out = output_db(s, level);
                assert!(out <= level + 1e-4, "{s:?} {level}");
                assert!(out >= last - 1e-4, "{s:?} {level}");
                last = out;
            }
        }
    }

    #[test]
    fn curve_spans_the_axis_with_the_requested_points() {
        let pts = curve(shape(-18.0, 2.0, 6.0), 61);
        assert_eq!(pts.len(), 61);
        assert!(close(pts[0].0, CURVE_MIN_DB));
        assert!(close(pts[60].0, CURVE_MAX_DB));
        assert!(close(pts[30].0, -30.0));
        assert_eq!(curve(shape(-18.0, 2.0, 6.0), 0).len(), 2);
    }

    #[test]
    fn out_of_range_settings_are_clamped_and_nan_is_harmless() {
        let wild = shape(-18.0, 0.2, 500.0);
        let tame = shape(-18.0, 1.0, 48.0);
        assert!(close(output_db(wild, -5.0), output_db(tame, -5.0)));
        let nan = shape(f32::NAN, f32::NAN, f32::NAN);
        for level in [-60.0, -10.0, 0.0] {
            assert!(output_db(nan, level).is_finite());
        }
        assert!(output_db(shape(-18.0, 2.0, 6.0), f32::NAN).is_finite());
    }
}
