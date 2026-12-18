//! Auswertung einer Automation Lane des Plans an einem Sample (ADR 0040, Schritt 2).
//!
//! Dieselbe Formel wie die Referenz `rustdaw_model::AutoLane::value_at`, nur auf Samples und
//! den Werten in der Einheit des Ziels. Reine Funktion, keine Allokation, keine Panics.

use crate::plan::PlanPoint;

/// So viele Punkte schiebt der Cursor vorwaerts, bevor die Binaersuche uebernimmt. Im Normalfall
/// (Wiedergabe von Block zu Block) reicht ein Schritt.
const CURSOR_STEPS: usize = 4;

/// Wert der Lane `points` (nach Sample sortiert, eindeutige Samples) an `sample`, `None` ohne
/// Punkte.
///
/// Vor dem ersten Punkt gilt dessen Wert, nach dem letzten der des letzten. Dazwischen
/// `a.value + (b.value - a.value) * a.curve.shape(t)` mit `t = (sample - a.sample) /
/// (b.sample - a.sample)`.
///
/// `cursor` ist der Index des linken Punkts der letzten Auswertung. Er ist nur ein Hinweis: passt
/// er nicht (Seek, Schleifen Sprung, Plan Wechsel, anderer Plan mit anderer Lane), sucht die
/// Funktion von vorn per Binaersuche, ohne dass der Aufrufer etwas melden muss.
pub(crate) fn lane_value(points: &[PlanPoint], cursor: &mut usize, sample: u64) -> Option<f32> {
    let first = points.first()?;
    let last = points.last()?;
    if sample <= first.sample {
        *cursor = 0;
        return Some(first.value);
    }
    if sample >= last.sample {
        *cursor = points.len().saturating_sub(1);
        return Some(last.value);
    }
    // `a` ist der letzte Punkt mit `a.sample <= sample`, `b` der naechste, `b.sample > sample`.
    let fits = |i: usize| {
        points.get(i).is_some_and(|a| a.sample <= sample)
            && points.get(i + 1).is_some_and(|b| b.sample > sample)
    };
    let mut i = (*cursor).min(points.len() - 1);
    if !fits(i) {
        let mut found = false;
        for _ in 0..CURSOR_STEPS {
            i += 1;
            if fits(i) {
                found = true;
                break;
            }
        }
        if !found {
            i = points
                .partition_point(|p| p.sample <= sample)
                .saturating_sub(1);
        }
    }
    *cursor = i;
    let a = points.get(i)?;
    let b = points.get(i + 1)?;
    let span = b.sample.saturating_sub(a.sample);
    if span == 0 {
        return Some(a.value); // kann nicht vorkommen, `b.sample > sample >= a.sample`
    }
    let t = sample.saturating_sub(a.sample) as f32 / span as f32;
    Some(a.value + (b.value - a.value) * a.curve.shape(t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::PointCurve;

    fn p(sample: u64, value: f32, curve: PointCurve) -> PlanPoint {
        PlanPoint {
            sample,
            value,
            curve,
        }
    }

    fn lane() -> Vec<PlanPoint> {
        vec![
            p(100, 1.0, PointCurve::Linear),
            p(200, 3.0, PointCurve::Hold),
            p(300, 2.0, PointCurve::SCurve),
            p(400, 0.0, PointCurve::Linear),
        ]
    }

    #[test]
    fn empty_lane_has_no_value() {
        let mut c = 0;
        assert_eq!(lane_value(&[], &mut c, 10), None);
    }

    #[test]
    fn holds_the_edge_values_outside_the_points() {
        let pts = lane();
        let mut c = 0;
        assert_eq!(lane_value(&pts, &mut c, 0), Some(1.0));
        assert_eq!(lane_value(&pts, &mut c, 100), Some(1.0));
        assert_eq!(lane_value(&pts, &mut c, 400), Some(0.0));
        assert_eq!(lane_value(&pts, &mut c, u64::MAX), Some(0.0));
    }

    #[test]
    fn single_point_is_constant() {
        let pts = [p(50, 0.7, PointCurve::EaseIn)];
        let mut c = 5;
        for s in [0, 50, 51, 9999] {
            assert_eq!(lane_value(&pts, &mut c, s), Some(0.7));
        }
    }

    #[test]
    fn follows_the_curve_of_the_left_point() {
        let pts = lane();
        let mut c = 0;
        assert_eq!(lane_value(&pts, &mut c, 150), Some(2.0)); // linear 1 -> 3
        assert_eq!(lane_value(&pts, &mut c, 250), Some(3.0)); // Hold
        assert_eq!(lane_value(&pts, &mut c, 300), Some(2.0));
        assert_eq!(lane_value(&pts, &mut c, 350), Some(2.0 + (0.0 - 2.0) * 0.5)); // SCurve(0.5)
    }

    #[test]
    fn any_cursor_gives_the_same_value() {
        let pts = lane();
        for s in 0..450u64 {
            let mut fresh = 0;
            let want = lane_value(&pts, &mut fresh, s);
            for start in 0..8 {
                let mut c = start;
                assert_eq!(lane_value(&pts, &mut c, s), want, "{s} cursor {start}");
            }
        }
    }

    #[test]
    fn cursor_follows_forward_and_survives_jumps_back() {
        let pts = lane();
        let mut c = 0;
        lane_value(&pts, &mut c, 250);
        assert_eq!(c, 1);
        lane_value(&pts, &mut c, 350);
        assert_eq!(c, 2);
        lane_value(&pts, &mut c, 120);
        assert_eq!(c, 0);
    }
}
