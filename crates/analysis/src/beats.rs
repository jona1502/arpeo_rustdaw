//! Beat Tracking mit Phase: Lage der Schläge und des ersten Taktanfangs bei bekanntem Tempo.
//!
//! Offline, allokiert frei, nie im Audio Thread. Siehe
//! [0047-takt-ausrichtung.md](../../../docs/decisions/0047-takt-ausrichtung.md).

/// Ergebnis des Beat Trackings.
#[derive(Debug, Clone, PartialEq)]
pub struct BeatGrid {
    /// Zeit des ersten Taktanfangs (Zählzeit 1) in Sekunden ab Dateianfang.
    pub first_downbeat: f64,
    /// Zeit des ersten hörbaren Signals in Sekunden ab Dateianfang.
    pub first_audible: f64,
    /// Abstand zweier Schläge in Sekunden (aus dem Tempo).
    pub beat_period: f64,
    /// Zeiten aller Schläge ab dem ersten hörbaren, aufsteigend, in Sekunden.
    pub beats: Vec<f64>,
    /// Wie viele der Schläge auf einen Einsatz fallen, in `0..=1`.
    pub confidence: f32,
    /// Wie klar die Wahl der Zählzeit 1 ist, in `0..=1` (0 bei gleich starken Phasen).
    pub downbeat_confidence: f32,
}

/// Verfolgt die Schläge in Mono Samples bei bekanntem Tempo `bpm` und wählt unter den
/// `beats_per_bar` Phasen die mit den stärksten tiefen Einsätzen als Taktanfang. `None` bei
/// Stille, zu kurzer Eingabe, Abtastrate 0 oder ungültigem Tempo.
pub fn track_beats(
    samples: &[f32],
    sample_rate: u32,
    bpm: f64,
    beats_per_bar: u32,
) -> Option<BeatGrid> {
    let _ = (samples, sample_rate, bpm, beats_per_bar);
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44_100;

    /// Addiert einen kurzen Klick (abklingender Sinus) mit `gain` bei Sekunde `at`.
    fn click(out: &mut [f32], at: f64, hz: f32, decay: f32, gain: f32) {
        let start = (at * f64::from(RATE)) as usize;
        for i in 0..4000 {
            if let Some(s) = out.get_mut(start + i) {
                let t = i as f32 / RATE as f32;
                *s += (std::f32::consts::TAU * hz * t).sin() * (-t * decay).exp() * gain;
            }
        }
    }

    /// Klickfolge: `count` Schläge ab `first` im Abstand von `60 / bpm`, `gain(k)` je Schlag.
    fn train(bpm: f64, first: f64, count: usize, gain: impl Fn(usize) -> f32) -> Vec<f32> {
        let period = 60.0 / bpm;
        let len = ((first + count as f64 * period + 1.0) * f64::from(RATE)) as usize;
        let mut out = vec![0.0; len];
        for k in 0..count {
            click(&mut out, first + k as f64 * period, 3000.0, 900.0, gain(k));
        }
        out
    }

    #[test]
    fn the_first_downbeat_follows_the_lead_in_at_every_tempo() {
        for bpm in [80.0, 100.0, 120.0, 150.0, 180.0] {
            for first in [0.0, 0.137, 0.41, 0.9] {
                let x = train(bpm, first, 24, |_| 1.0);
                let grid = track_beats(&x, RATE, bpm, 4).expect("grid");
                assert!(
                    (grid.first_downbeat - first).abs() < 0.005,
                    "{bpm} bpm, lead-in {first}: {grid:?}"
                );
                assert!(grid.confidence > 0.8, "{grid:?}");
                assert!((grid.beat_period - 60.0 / bpm).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn an_accented_beat_one_decides_the_phase() {
        for (bpm, pickup) in [(100.0, 1usize), (120.0, 2), (140.0, 3)] {
            let first = 0.33;
            let x = train(bpm, first, 28, |k| {
                if k >= pickup && (k - pickup) % 4 == 0 {
                    1.0
                } else {
                    0.35
                }
            });
            let grid = track_beats(&x, RATE, bpm, 4).expect("grid");
            let want = first + pickup as f64 * 60.0 / bpm;
            assert!(
                (grid.first_downbeat - want).abs() < 0.005,
                "{bpm} bpm, pickup {pickup}: {grid:?} want {want}"
            );
            assert!(grid.downbeat_confidence > 0.3, "{grid:?}");
        }
    }

    #[test]
    fn a_low_kick_on_one_beats_high_hats_for_the_downbeat() {
        let bpm = 128.0;
        let first = 0.21;
        let period = 60.0 / bpm;
        let mut x = vec![0.0f32; (12.0 * f64::from(RATE)) as usize];
        for k in 0..20 {
            let t = first + k as f64 * period;
            if k % 4 == 1 {
                click(&mut x, t, 55.0, 18.0, 1.0);
            } else {
                click(&mut x, t, 7000.0, 600.0, 0.5);
            }
        }
        let grid = track_beats(&x, RATE, bpm, 4).expect("grid");
        let want = first + period;
        assert!((grid.first_downbeat - want).abs() < 0.008, "{grid:?}");
    }

    #[test]
    fn equal_beats_default_to_the_first_beat() {
        let x = train(120.0, 0.5, 20, |_| 1.0);
        let grid = track_beats(&x, RATE, 120.0, 4).expect("grid");
        assert!((grid.first_downbeat - 0.5).abs() < 0.005, "{grid:?}");
    }

    #[test]
    fn a_slightly_wrong_tempo_still_finds_the_beats() {
        let x = train(120.0, 0.25, 24, |_| 1.0);
        let grid = track_beats(&x, RATE, 120.4, 4).expect("grid");
        assert!((grid.first_downbeat - 0.25).abs() < 0.008, "{grid:?}");
    }

    #[test]
    fn the_first_audible_time_is_reported() {
        let x = train(120.0, 0.6, 16, |_| 1.0);
        let grid = track_beats(&x, RATE, 120.0, 4).expect("grid");
        assert!((grid.first_audible - 0.6).abs() < 0.005, "{grid:?}");
    }

    #[test]
    fn beats_are_listed_from_the_first_audible_one() {
        let x = train(120.0, 0.6, 16, |_| 1.0);
        let grid = track_beats(&x, RATE, 120.0, 4).expect("grid");
        assert!(grid.beats.len() >= 14, "{}", grid.beats.len());
        for pair in grid.beats.windows(2) {
            assert!((pair[1] - pair[0] - 0.5).abs() < 0.02, "{pair:?}");
        }
    }

    #[test]
    fn silence_short_input_and_bad_arguments_give_none() {
        assert_eq!(track_beats(&vec![0.0; 441_000], RATE, 120.0, 4), None);
        assert_eq!(track_beats(&[], RATE, 120.0, 4), None);
        assert_eq!(track_beats(&[0.5; 1000], RATE, 120.0, 4), None);
        let x = train(120.0, 0.0, 16, |_| 1.0);
        assert_eq!(track_beats(&x, 0, 120.0, 4), None);
        for bpm in [0.0, -5.0, f64::NAN, f64::INFINITY] {
            assert_eq!(track_beats(&x, RATE, bpm, 4), None, "{bpm}");
        }
        assert!(track_beats(&x, RATE, 120.0, 0).is_some(), "0 counts as 1");
    }
}
