//! Schreibt eine aufgenommene Strecke in eine Lane (ADR 0040, Aufnahme): die Punkte der Strecke
//! ersetzen die alten im Bereich der Geste, an den Rändern entstehen Übergangspunkte, damit die
//! Kurve außerhalb unverändert bleibt.

use rustdaw_model::{AutoLane, AutoPoint, PointCurve, Tick};

/// Schreibt `points` (mindestens zwei, streng aufsteigende Ticks) in `lane`.
///
/// * Alle alten Punkte im Bereich `[Start, Ende]` der Strecke entfallen, die neuen Punkte
///   treten an ihre Stelle (Verlauf `Linear`, der letzte `Hold`).
/// * **Links** liegt ein Übergangspunkt einen Tick vor dem Start (`Hold`, Wert der alten Kurve
///   dort). Die Kurve davor bleibt gleich, danach hält sie den alten Wert bis zum Start.
///   Beginnt die Strecke bei Tick 0, braucht es ihn nicht.
/// * **Rechts** liegt ein Übergangspunkt einen Tick nach dem Ende mit dem Wert der alten Kurve
///   dort und dem Verlauf des alten Segments. Die Kurve danach bleibt gleich.
/// * Ein alter Punkt auf einem dieser Ticks bleibt, der links wird zu `Hold`.
/// * Eine leere Lane bekommt nur die neuen Punkte, es gibt nichts zu erhalten.
///
/// Bei `Linear` und `Hold` Segmenten ist die Kurve außerhalb des Bereichs genau die alte. Bei
/// gekrümmten Segmenten (Ease, S Kurve, Bend), die der Bereich anschneidet, ändert sich die Form
/// des angeschnittenen Rests leicht (er läuft als Linie vom Übergangspunkt aus weiter).
///
/// Weniger als zwei Punkte oder nicht aufsteigende Ticks ändern nichts.
#[must_use]
pub fn punch(lane: &AutoLane, points: &[(Tick, f32)]) -> AutoLane {
    let (Some(&(start, _)), Some(&(end, _))) = (points.first(), points.last()) else {
        return lane.clone();
    };
    if points.len() < 2 || points.windows(2).any(|w| w[0].0 >= w[1].0) {
        return lane.clone();
    }
    let mut out = lane.clone();
    if !lane.points.is_empty() {
        out.points.retain(|p| p.tick < start || p.tick > end);
        if let Some(left) = start.0.checked_sub(1).map(Tick) {
            let value = lane.value_at(left).unwrap_or(0.0);
            match out.points.iter_mut().find(|p| p.tick == left) {
                Some(existing) => existing.curve = PointCurve::Hold,
                None => out.insert_point(AutoPoint {
                    tick: left,
                    value,
                    curve: PointCurve::Hold,
                }),
            }
        }
        let right = Tick(end.0.saturating_add(1));
        if !out.points.iter().any(|p| p.tick == right) {
            out.insert_point(AutoPoint {
                tick: right,
                value: lane.value_at(right).unwrap_or(0.0),
                curve: curve_at(lane, right),
            });
        }
    }
    let last = points.len() - 1;
    for (i, &(tick, value)) in points.iter().enumerate() {
        out.insert_point(AutoPoint {
            tick,
            value,
            curve: if i == last {
                PointCurve::Hold
            } else {
                PointCurve::Linear
            },
        });
    }
    out
}

/// Der Verlauf des alten Segments, in dem `tick` liegt: der des letzten Punkts bis dahin.
/// Vor dem ersten Punkt ist die Kurve waagrecht, `Linear` genügt.
fn curve_at(lane: &AutoLane, tick: Tick) -> PointCurve {
    let after = lane.points.partition_point(|p| p.tick <= tick);
    after
        .checked_sub(1)
        .and_then(|i| lane.points.get(i))
        .map_or(PointCurve::Linear, |p| p.curve)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{AutoMode, AutoPoint, AutoTarget, LaneId, PointCurve, TrackId};

    fn lane(points: &[(u64, f32)]) -> AutoLane {
        curved(points, PointCurve::Linear)
    }

    fn curved(points: &[(u64, f32)], curve: PointCurve) -> AutoLane {
        let mut l = AutoLane::new(LaneId(7), AutoTarget::TrackVolume(TrackId(1)));
        for &(tick, value) in points {
            l.insert_point(AutoPoint {
                tick: Tick(tick),
                value,
                curve,
            });
        }
        l
    }

    fn written(list: &[(u64, f32)]) -> Vec<(Tick, f32)> {
        list.iter().map(|&(t, v)| (Tick(t), v)).collect()
    }

    fn at(lane: &AutoLane, tick: u64) -> f32 {
        lane.value_at(Tick(tick)).expect("nicht leer")
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1.0e-4
    }

    fn ticks(l: &AutoLane) -> Vec<u64> {
        l.points.iter().map(|p| p.tick.0).collect()
    }

    #[test]
    fn an_empty_lane_gets_just_the_written_points() {
        let out = punch(&lane(&[]), &written(&[(100, 0.2), (200, 0.8)]));
        assert_eq!(ticks(&out), vec![100, 200]);
        assert!(close(out.points[0].value, 0.2));
        assert!(close(out.points[1].value, 0.8));
    }

    #[test]
    fn old_points_inside_the_range_are_replaced() {
        let old = lane(&[(0, 0.0), (500, 1.0), (1000, 0.0), (2000, 1.0)]);
        let out = punch(&old, &written(&[(400, 0.2), (600, 0.4)]));
        assert!(!ticks(&out).contains(&500));
        assert!(ticks(&out).contains(&400) && ticks(&out).contains(&600));
        assert!(ticks(&out).contains(&0) && ticks(&out).contains(&1000));
        assert!(ticks(&out).windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn inside_the_range_the_curve_is_what_was_written() {
        let old = lane(&[(0, 0.0), (1000, 1.0)]);
        let out = punch(&old, &written(&[(300, 0.1), (500, 0.9), (700, 0.3)]));
        assert!(close(at(&out, 300), 0.1));
        assert!(close(at(&out, 400), 0.5));
        assert!(close(at(&out, 500), 0.9));
        assert!(close(at(&out, 600), 0.6));
        assert!(close(at(&out, 700), 0.3));
    }

    #[test]
    fn the_curve_outside_the_range_stays_for_linear_lanes() {
        let old = lane(&[(0, 0.2), (800, 0.9), (1600, 0.1), (2400, 0.6)]);
        let out = punch(&old, &written(&[(1000, 0.5), (1200, 0.7)]));
        for tick in (0..3000).step_by(13) {
            if (999..=1201).contains(&tick) {
                continue;
            }
            assert!(
                close(at(&out, tick), at(&old, tick)),
                "bei {tick}: {} gegen {}",
                at(&out, tick),
                at(&old, tick)
            );
        }
    }

    #[test]
    fn the_steps_of_a_hold_lane_stay() {
        let old = curved(
            &[(0, 0.0), (500, 1.0), (1000, 0.0), (1500, 1.0)],
            PointCurve::Hold,
        );
        let out = punch(&old, &written(&[(700, 0.4), (900, 0.4)]));
        for tick in (0..2000).step_by(7) {
            if (699..=901).contains(&tick) {
                continue;
            }
            assert!(
                close(at(&out, tick), at(&old, tick)),
                "bei {tick}: {} gegen {}",
                at(&out, tick),
                at(&old, tick)
            );
        }
    }

    #[test]
    fn the_transition_points_sit_one_tick_outside() {
        let old = lane(&[(0, 0.0), (2000, 1.0)]);
        let out = punch(&old, &written(&[(500, 0.9), (800, 0.9)]));
        let left = out
            .points
            .iter()
            .find(|p| p.tick == Tick(499))
            .expect("links");
        assert!(close(left.value, 0.2495), "{}", left.value);
        assert_eq!(left.curve, PointCurve::Hold);
        let right = out
            .points
            .iter()
            .find(|p| p.tick == Tick(801))
            .expect("rechts");
        assert!(close(right.value, 0.4005), "{}", right.value);
        assert_eq!(right.curve, PointCurve::Linear);
        assert_eq!(out.points.last().map(|p| p.tick), Some(Tick(2000)));
    }

    #[test]
    fn a_range_before_the_first_point_keeps_the_flat_part() {
        let old = lane(&[(2000, 0.7), (3000, 0.1)]);
        let out = punch(&old, &written(&[(500, 0.2), (900, 0.4)]));
        for tick in [0, 100, 498, 499, 1500, 1999, 2000, 2500, 3000, 4000] {
            assert!(close(at(&out, tick), at(&old, tick)), "bei {tick}");
        }
    }

    #[test]
    fn a_range_after_the_last_point_keeps_the_flat_part() {
        let old = lane(&[(0, 0.3), (1000, 0.8)]);
        let out = punch(&old, &written(&[(2000, 0.1), (2400, 0.6)]));
        for tick in [0, 500, 1000, 1500, 1999, 2401, 3000] {
            assert!(close(at(&out, tick), at(&old, tick)), "bei {tick}");
        }
        assert!(close(at(&out, 2000), 0.1));
        assert!(close(at(&out, 2400), 0.6));
    }

    #[test]
    fn an_old_point_on_a_transition_tick_stays() {
        let old = lane(&[(0, 0.0), (499, 0.5), (801, 0.25), (2000, 1.0)]);
        let out = punch(&old, &written(&[(500, 0.9), (800, 0.9)]));
        let left = out
            .points
            .iter()
            .find(|p| p.tick == Tick(499))
            .expect("links");
        assert!(close(left.value, 0.5));
        assert_eq!(left.curve, PointCurve::Hold);
        let right = out
            .points
            .iter()
            .find(|p| p.tick == Tick(801))
            .expect("rechts");
        assert!(close(right.value, 0.25));
        assert_eq!(right.curve, PointCurve::Linear);
    }

    #[test]
    fn a_range_from_tick_zero_needs_no_left_point() {
        let old = lane(&[(0, 0.5), (1000, 0.5)]);
        let out = punch(&old, &written(&[(0, 0.1), (400, 0.9)]));
        assert_eq!(ticks(&out), vec![0, 400, 401, 1000]);
        assert!(close(at(&out, 0), 0.1));
        assert!(close(at(&out, 1000), 0.5));
    }

    #[test]
    fn target_mode_and_id_stay() {
        let mut old = lane(&[(0, 0.5), (1000, 0.5)]);
        old.mode = AutoMode::Touch;
        let out = punch(&old, &written(&[(100, 0.1), (200, 0.2)]));
        assert_eq!(out.id, old.id);
        assert_eq!(out.target, old.target);
        assert_eq!(out.mode, AutoMode::Touch);
    }

    #[test]
    fn too_few_or_unsorted_points_change_nothing() {
        let old = lane(&[(0, 0.5), (1000, 0.5)]);
        assert_eq!(punch(&old, &[]), old);
        assert_eq!(punch(&old, &written(&[(100, 0.1)])), old);
        assert_eq!(punch(&old, &written(&[(300, 0.1), (200, 0.2)])), old);
        assert_eq!(punch(&old, &written(&[(300, 0.1), (300, 0.2)])), old);
    }

    #[test]
    fn values_are_clamped_to_the_unit_range() {
        let out = punch(&lane(&[]), &written(&[(100, -0.5), (200, 1.5)]));
        assert!(close(out.points[0].value, 0.0));
        assert!(close(out.points[1].value, 1.0));
    }
}
