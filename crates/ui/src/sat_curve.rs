//! Kennlinie der Sättigung für das Fenster, mit der gewählten Form und dem Drive.
//!
//! Reine Rechnung ohne gpui, nach `dsp::saturation` (`shape`): weich (tanh), hart (Begrenzung
//! bei plus/minus 1), Röhre (unsymmetrisch mit Vorspannung 0,25) und Faltung (Dreieckswelle).
//! Die Kurve zeigt den Eingang von -1 bis 1, mit dem Drive multipliziert, vor Filter und
//! Ausgangspegel.

/// Vorspannung der Röhrenkennlinie, wie `TUBE_BIAS` in der Engine.
const TUBE_BIAS: f32 = 0.25;
/// Grenzen des Drives in dB, wie in der Engine.
const MAX_DRIVE_DB: f32 = 40.0;

/// Form der Kennlinie, entspricht `SaturationMode` der Engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SatShape {
    /// Weiches Begrenzen.
    Soft,
    /// Hartes Begrenzen.
    Hard,
    /// Röhre, unsymmetrisch.
    Tube,
    /// Faltung am Rand.
    Fold,
}

impl SatShape {
    /// Die Form zum Wert des Parameters 0, gerundet wie in der Engine: bis 0 weich, 1 hart,
    /// 2 Röhre, ab 3 Faltung. Nicht endliche Werte ergeben weich.
    pub fn from_value(value: f32) -> Self {
        if !value.is_finite() {
            return Self::Soft;
        }
        match value.round() as i32 {
            ..=0 => Self::Soft,
            1 => Self::Hard,
            2 => Self::Tube,
            _ => Self::Fold,
        }
    }
}

/// Ausgang der Kennlinie `shape` für den Eingang `x` (schon mit dem Drive multipliziert).
pub fn shape(shape: SatShape, x: f32) -> f32 {
    match shape {
        SatShape::Soft => x.tanh(),
        SatShape::Hard => x.clamp(-1.0, 1.0),
        SatShape::Tube => {
            let b = TUBE_BIAS;
            let slope = 1.0 - b.tanh() * b.tanh();
            ((x + b).tanh() - b.tanh()) / slope
        }
        SatShape::Fold => {
            let t = (x + 1.0).rem_euclid(4.0);
            if t < 2.0 { t - 1.0 } else { 3.0 - t }
        }
    }
}

/// `count` Punkte (Eingang, Ausgang) für den Eingang -1 bis 1 mit `drive_db` (0 bis 40, sonst
/// geklemmt). Bei weniger als 2 Punkten wird 2 genommen.
pub fn curve(shape: SatShape, drive_db: f32, count: usize) -> Vec<(f32, f32)> {
    let drive = if drive_db.is_nan() {
        0.0
    } else {
        drive_db.clamp(0.0, MAX_DRIVE_DB)
    };
    let gain = 10f32.powf(drive / 20.0);
    let count = count.max(2);
    (0..count)
        .map(|i| {
            let x = -1.0 + 2.0 * i as f32 / (count - 1) as f32;
            (x, self::shape(shape, x * gain))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn value_selects_the_shape_like_the_engine() {
        assert_eq!(SatShape::from_value(-3.0), SatShape::Soft);
        assert_eq!(SatShape::from_value(0.0), SatShape::Soft);
        assert_eq!(SatShape::from_value(0.4), SatShape::Soft);
        assert_eq!(SatShape::from_value(1.0), SatShape::Hard);
        assert_eq!(SatShape::from_value(1.6), SatShape::Tube);
        assert_eq!(SatShape::from_value(2.0), SatShape::Tube);
        assert_eq!(SatShape::from_value(3.0), SatShape::Fold);
        assert_eq!(SatShape::from_value(9.0), SatShape::Fold);
        assert_eq!(SatShape::from_value(f32::NAN), SatShape::Soft);
    }

    #[test]
    fn soft_and_hard_match_the_engine() {
        assert!(close(shape(SatShape::Soft, 0.01), 0.01));
        assert!(close(shape(SatShape::Soft, 100.0), 1.0));
        assert!(close(shape(SatShape::Soft, -0.5), -0.5f32.tanh()));
        assert_eq!(shape(SatShape::Hard, 3.0), 1.0);
        assert_eq!(shape(SatShape::Hard, -3.0), -1.0);
        assert_eq!(shape(SatShape::Hard, 0.25), 0.25);
    }

    #[test]
    fn tube_is_asymmetric_with_unit_slope_at_zero() {
        assert_eq!(shape(SatShape::Tube, 0.0), 0.0);
        assert!(close(shape(SatShape::Tube, 0.001), 0.001));
        assert!(shape(SatShape::Tube, 2.0).abs() < shape(SatShape::Tube, -2.0).abs());
    }

    #[test]
    fn fold_reflects_at_the_edges_like_the_engine() {
        assert!(close(shape(SatShape::Fold, 0.5), 0.5));
        assert!(close(shape(SatShape::Fold, 1.5), 0.5));
        assert!(close(shape(SatShape::Fold, -1.5), -0.5));
        assert!(close(shape(SatShape::Fold, 2.0), 0.0));
        assert!(close(shape(SatShape::Fold, 3.0), -1.0));
    }

    #[test]
    fn curve_scales_the_input_by_the_drive() {
        let pts = curve(SatShape::Hard, 0.0, 5);
        assert_eq!(pts.len(), 5);
        assert!(close(pts[0].0, -1.0) && close(pts[4].0, 1.0));
        assert!(close(pts[2].0, 0.0));
        for (x, y) in &pts {
            assert!(
                close(*y, *x),
                "ohne Drive bleibt die harte Kennlinie gerade"
            );
        }
        // 20 dB sind Faktor 10: schon bei 0,5 wird hart begrenzt.
        let driven = curve(SatShape::Hard, 20.0, 5);
        assert!(close(driven[3].1, 1.0));
        assert!(close(driven[1].1, -1.0));
        assert!(close(driven[2].1, 0.0));
    }

    #[test]
    fn curve_clamps_the_drive_and_survives_nan() {
        assert_eq!(curve(SatShape::Soft, 5.0, 0).len(), 2);
        assert_eq!(
            curve(SatShape::Soft, 500.0, 9),
            curve(SatShape::Soft, 40.0, 9)
        );
        assert_eq!(
            curve(SatShape::Soft, -9.0, 9),
            curve(SatShape::Soft, 0.0, 9)
        );
        for (x, y) in curve(SatShape::Tube, f32::NAN, 9) {
            assert!(x.is_finite() && y.is_finite());
        }
    }

    #[test]
    fn every_shape_stays_in_a_bounded_range() {
        for s in [SatShape::Soft, SatShape::Hard, SatShape::Fold] {
            for (_, y) in curve(s, 40.0, 101) {
                assert!(y.abs() <= 1.0 + 1e-4, "{s:?}");
            }
        }
        for (_, y) in curve(SatShape::Tube, 40.0, 101) {
            assert!(y.abs() < 2.0, "Röhre bleibt beschränkt");
        }
    }
}
