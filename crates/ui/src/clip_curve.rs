//! Kennlinie des weichen Clippers für das Fenster.
//!
//! Reine Rechnung ohne gpui, nach `dsp::rack::soft_clip`: unter der Schwelle gerade, darüber
//! nähert sich die Kurve mit stetiger Steigung 0 dBFS. Beide Achsen sind linear, weil der Bogen
//! nur so zu sehen ist. Ein Test in `app` vergleicht die Kurve mit dem Effekt.

/// Größter gezeigter Eingang, 1 ist 0 dBFS.
pub const CLIP_MAX_IN: f32 = 1.6;

/// Die Schwelle als Faktor, höchstens 1. Nicht endlich zählt als 0 dB.
pub fn linear(threshold_db: f32) -> f32 {
    if threshold_db.is_finite() {
        10f32.powf(threshold_db.min(0.0) / 20.0)
    } else {
        1.0
    }
}

/// Der Regler Eingang als Faktor, nicht endlich zählt als 0 dB.
pub fn gain(input_db: f32) -> f32 {
    if input_db.is_finite() {
        10f32.powf(input_db / 20.0)
    } else {
        1.0
    }
}

/// Ausgang für den Eingang `x` ab 0.
fn shape(x: f32, threshold: f32) -> f32 {
    let over = x - threshold;
    if over > 0.0 {
        let room = 1.0 - threshold;
        threshold + room * over / (room + over)
    } else {
        x
    }
}

/// `count` Punkte (Eingang, Ausgang) mit dem Regler Eingang `input_db`, der Eingang läuft von 0 bis [`CLIP_MAX_IN`], mindestens 2.
pub fn curve(input_db: f32, threshold_db: f32, count: usize) -> Vec<(f32, f32)> {
    let gain = gain(input_db);
    let threshold = linear(threshold_db);
    let last = count.max(2) - 1;
    (0..=last)
        .map(|i| CLIP_MAX_IN * i as f32 / last as f32)
        .map(|x| (x, shape(x * gain, threshold)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_up_to_the_threshold_then_below_the_ceiling() {
        let points = curve(0.0, -6.0, 161);
        assert_eq!(points.len(), 161);
        for &(x, y) in &points {
            assert!(if x <= 0.5 { y == x } else { y < x && y < 1.0 }, "{x} {y}");
        }
        assert!(points.windows(2).all(|w| w[0].1 < w[1].1));
    }

    #[test]
    fn without_room_it_is_a_hard_limit_and_broken_values_are_safe() {
        for db in [0.0, 6.0, f32::NAN, f32::INFINITY] {
            let points = curve(0.0, db, 0);
            assert_eq!(points, [(0.0, 0.0), (CLIP_MAX_IN, 1.0)], "{db}");
        }
    }

    #[test]
    fn the_input_makes_the_curve_steeper_but_keeps_the_ceiling() {
        let (calm, driven) = (curve(0.0, -6.0, 81), curve(6.0, -6.0, 81));
        assert!((driven[10].1 / calm[10].1 - linear(-6.0).recip()).abs() < 1e-3);
        assert!(driven.iter().all(|p| p.1 < 1.0));
        assert!(driven.iter().zip(&calm).skip(1).all(|(d, c)| d.1 > c.1));
        assert_eq!(curve(f32::NAN, -6.0, 81), calm);
    }
}
