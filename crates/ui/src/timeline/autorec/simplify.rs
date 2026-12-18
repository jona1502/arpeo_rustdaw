//! Vereinfachung einer aufgenommenen Reglerbewegung (ADR 0040, Aufnahme): Ramer Douglas Peucker
//! im Tick/Wert Raum.
//!
//! Die Oberfläche sammelt je Bild einen Messwert, also einige Tausend Punkte je Minute. Beim
//! Abschluss der Geste bleiben nur die Punkte, ohne die die Kurve um mehr als [`RDP_EPSILON`]
//! abweicht.

use rustdaw_model::{PPQ, Tick};

/// Toleranz der Vereinfachung im Tick/Wert Raum. Der Raum ist so skaliert, dass ein Takt
/// (4/4, [`RDP_BAR_TICKS`] Ticks) auf der Zeitachse eine Einheit lang ist und der Wert von 0 bis 1
/// läuft. Eine Toleranz von 0,01 heißt: höchstens ein Hundertstel des Wertebereichs
/// (bei einer Pegel Lane etwa 0,6 dB bis 1 dB) oder ein Hundertstel Takt (bei 4/4 und 120 BPM
/// 20 ms) Abweichung. Das ist unter dem, was eine Hand am Regler gleichmäßig führt.
pub const RDP_EPSILON: f64 = 0.01;

/// Ticks eines Takts (4/4), eine Einheit der Zeitachse im Raum der Vereinfachung.
pub const RDP_BAR_TICKS: f64 = (4 * PPQ) as f64;

/// Vereinfacht die Messpunkte mit [`RDP_EPSILON`], siehe [`simplify_with`].
#[must_use]
pub fn simplify(points: &[(Tick, f32)]) -> Vec<(Tick, f32)> {
    simplify_with(points, RDP_EPSILON)
}

/// Ramer Douglas Peucker: Anfang und Ende bleiben, dazwischen bleibt ein Punkt, wenn er mehr
/// als `epsilon` von der Linie zwischen den Nachbarn abweicht (Abstand im Raum aus
/// [`RDP_EPSILON`]). Die Reihenfolge bleibt, Punkte mit gleichem Tick sind nicht zu erwarten.
#[must_use]
pub fn simplify_with(points: &[(Tick, f32)], epsilon: f64) -> Vec<(Tick, f32)> {
    let n = points.len();
    if n <= 2 {
        return points.to_vec();
    }
    let xy: Vec<(f64, f64)> = points
        .iter()
        .map(|&(tick, value)| (tick.0 as f64 / RDP_BAR_TICKS, f64::from(value)))
        .collect();
    let mut keep = vec![false; n];
    if let Some(first) = keep.first_mut() {
        *first = true;
    }
    if let Some(last) = keep.last_mut() {
        *last = true;
    }
    // Ohne Rekursion, damit eine lange Strecke den Stapel nicht füllt.
    let mut stack = vec![(0, n - 1)];
    while let Some((a, b)) = stack.pop() {
        let mut far = None;
        let mut widest = epsilon;
        for i in (a + 1)..b {
            let d = distance(xy[i], xy[a], xy[b]);
            if d > widest {
                widest = d;
                far = Some(i);
            }
        }
        if let Some(i) = far {
            keep[i] = true;
            stack.push((a, i));
            stack.push((i, b));
        }
    }
    points
        .iter()
        .zip(&keep)
        .filter_map(|(point, &kept)| kept.then_some(*point))
        .collect()
}

/// Abstand des Punkts `p` von der Geraden durch `a` und `b`, bei `a == b` vom Punkt.
fn distance(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx.hypot(dy);
    if len == 0.0 {
        return (p.0 - a.0).hypot(p.1 - a.1);
    }
    (dx * (a.1 - p.1) - (a.0 - p.0) * dy).abs() / len
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pts(list: &[(u64, f32)]) -> Vec<(Tick, f32)> {
        list.iter().map(|&(t, v)| (Tick(t), v)).collect()
    }

    #[test]
    fn up_to_two_points_stay_as_they_are() {
        assert!(simplify(&[]).is_empty());
        let one = pts(&[(10, 0.5)]);
        assert_eq!(simplify(&one), one);
        let two = pts(&[(0, 0.0), (960, 1.0)]);
        assert_eq!(simplify(&two), two);
    }

    #[test]
    fn a_straight_ramp_collapses_to_its_ends() {
        let ramp: Vec<(u64, f32)> = (0..=100).map(|i| (i * 10, i as f32 / 100.0)).collect();
        let out = simplify(&pts(&ramp));
        assert_eq!(out, pts(&[(0, 0.0), (1000, 1.0)]));
    }

    #[test]
    fn a_flat_line_collapses_to_its_ends() {
        let flat: Vec<(u64, f32)> = (0..50).map(|i| (i * 20, 0.4)).collect();
        let out = simplify(&pts(&flat));
        assert_eq!(out, pts(&[(0, 0.4), (980, 0.4)]));
    }

    #[test]
    fn a_corner_stays() {
        // Rauf bis 1000, dann waagrecht: der Knick ist der einzige innere Punkt.
        let mut list: Vec<(u64, f32)> = (0..=10).map(|i| (i * 100, i as f32 / 10.0)).collect();
        list.extend((1..=10).map(|i| (1000 + i * 100, 1.0)));
        let out = simplify(&pts(&list));
        assert_eq!(out, pts(&[(0, 0.0), (1000, 1.0), (2000, 1.0)]));
    }

    #[test]
    fn small_wobble_goes_and_a_real_bump_stays() {
        let mut list: Vec<(u64, f32)> = (0..=20).map(|i| (i * 48, 0.5)).collect();
        // Ein Zittern von 0,002 liegt unter der Toleranz.
        list[5].1 = 0.502;
        list[6].1 = 0.498;
        // Ein Ausschlag von 0,2 nicht.
        list[14].1 = 0.7;
        let out = simplify(&pts(&list));
        assert!(out.iter().any(|&(t, _)| t == Tick(14 * 48)), "{out:?}");
        assert!(!out.iter().any(|&(t, _)| t == Tick(5 * 48)), "{out:?}");
        assert!(!out.iter().any(|&(t, _)| t == Tick(6 * 48)), "{out:?}");
    }

    #[test]
    fn the_result_stays_within_the_tolerance_of_the_input() {
        // Eine Sinuskurve über zwei Takte: jeder Messpunkt liegt nahe an der Linie des Ergebnisses.
        let list: Vec<(Tick, f32)> = (0..=400)
            .map(|i| {
                let t = i as f64 * 20.0;
                let v = 0.5 + 0.4 * (t / 1200.0).sin();
                (Tick(t as u64), v as f32)
            })
            .collect();
        let out = simplify(&list);
        assert!(out.len() < list.len() / 4, "{} Punkte", out.len());
        assert_eq!(out.first(), list.first());
        assert_eq!(out.last(), list.last());
        for &(tick, value) in &list {
            let i = out.partition_point(|p| p.0 <= tick).clamp(1, out.len() - 1);
            let (a, b) = (out[i - 1], out[i]);
            let t = (tick.0 - a.0.0) as f32 / (b.0.0 - a.0.0) as f32;
            let on_line = a.1 + (b.1 - a.1) * t;
            assert!(
                (on_line - value).abs() < 0.03,
                "bei {tick:?}: {on_line} gegen {value}"
            );
        }
    }

    #[test]
    fn ticks_stay_ascending() {
        let list: Vec<(u64, f32)> = (0..200)
            .map(|i| (i * 7, ((i * 37) % 11) as f32 / 10.0))
            .collect();
        let out = simplify(&pts(&list));
        assert!(out.windows(2).all(|w| w[0].0 < w[1].0));
    }

    #[test]
    fn a_larger_tolerance_keeps_fewer_points() {
        let list: Vec<(Tick, f32)> = (0..=200)
            .map(|i| (Tick(i * 10), 0.5 + 0.2 * (i as f32 / 20.0).sin()))
            .collect();
        let fine = simplify_with(&list, 0.001);
        let coarse = simplify_with(&list, 0.05);
        assert!(
            coarse.len() < fine.len(),
            "{} gegen {}",
            coarse.len(),
            fine.len()
        );
    }
}
