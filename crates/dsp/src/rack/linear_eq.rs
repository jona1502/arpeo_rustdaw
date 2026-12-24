//! Equalizer ohne Phasendrehung.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, max_step, noise, rms, sine, to_db};

    fn build(sr: f32, changes: &[(usize, f32)]) -> LinearEq {
        let mut fx = LinearEq::new(sr);
        changes.iter().for_each(|&(i, v)| fx.set_param(i, v));
        fx
    }

    /// Antwort auf einen Impuls. Er kommt spaet genug, dass das Filter fertig ist.
    fn answer(sr: f32, changes: &[(usize, f32)]) -> Vec<f32> {
        let mut fx = build(sr, changes);
        let latency = fx.latency_samples();
        let (mut l, mut r) = (vec![0.0; 4 * latency], vec![0.0; 4 * latency]);
        l[latency] = 1.0;
        fx.process(&mut l, &mut r);
        assert!(r.iter().all(|v| *v == 0.0));
        l.split_off(latency)
    }

    /// Real- und Imaginaerteil bei `hz`, bezogen auf die Zeit `centre`.
    fn response(x: &[f32], sr: f32, hz: f32, centre: usize) -> (f64, f64) {
        let w = std::f64::consts::TAU * f64::from(hz) / f64::from(sr);
        x.iter().enumerate().fold((0.0, 0.0), |(re, im), (i, v)| {
            let (sin, cos) = (w * (i as f64 - centre as f64)).sin_cos();
            (re + f64::from(*v) * cos, im - f64::from(*v) * sin)
        })
    }

    /// Alle Baender in Betrieb.
    const BUSY: [(usize, f32); 13] = [
        (0, 60.0),
        (1, 14_000.0),
        (2, 6.0),
        (3, 120.0),
        (4, -9.0),
        (5, 300.0),
        (6, 2.0),
        (7, 5.0),
        (9, 1.5),
        (10, -12.0),
        (12, 4.0),
        (13, 8.0),
        (14, 9_000.0),
    ];

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(LinearEq::new(sr)));
    }

    #[test]
    fn every_knob_turns_both_ways_without_a_click() {
        checks::turn_every_knob(|| Box::new(LinearEq::new(SR)));
    }

    #[test]
    fn neutral_is_the_input_after_the_latency() {
        let input = [noise(12_000, 1), noise(12_000, 2)];
        let [mut l, mut r] = input.clone();
        let mut fx = LinearEq::new(SR);
        fx.process(&mut l, &mut r);
        let latency = fx.latency_samples();
        for (out, x) in [l, r].iter().zip(&input) {
            assert!(out[..latency].iter().all(|v| v.abs() < 1e-5));
            for (a, b) in out[latency..].iter().zip(x) {
                assert!((a - b).abs() < 1e-5, "{a} {b}");
            }
        }
    }

    #[test]
    fn the_latency_is_between_40_and_60_ms_at_every_rate() {
        for sr in [44_100.0, 48_000.0, 88_200.0, 96_000.0, 176_400.0, 192_000.0] {
            let fx = LinearEq::new(sr);
            let ms = fx.latency_samples() as f32 * 1_000.0 / sr;
            assert!((40.0..60.0).contains(&ms), "{sr}: {ms}");
        }
    }

    #[test]
    fn the_answer_is_symmetric_so_the_phase_is_linear() {
        for sr in [44_100.0, 48_000.0, 192_000.0] {
            let x = answer(sr, &BUSY);
            let centre = build(sr, &[]).latency_samples();
            for i in 1..centre {
                let (a, b) = (x[centre - i], x[centre + i]);
                assert!((a - b).abs() < 1e-6, "{sr} {i}: {a} {b}");
            }
            for hz in [100.0, 300.0, 1_000.0, 4_000.0, 12_000.0] {
                let (re, im) = response(&x, sr, hz, centre);
                assert!(im.atan2(re).abs() < 1e-3, "{sr} {hz}");
            }
        }
    }

    #[test]
    fn the_level_follows_the_wanted_curve() {
        let mut values = PARAMS.map(|p| p.default);
        BUSY.iter().for_each(|&(i, v)| values[i] = v);
        let curve = Curve::new(&values);
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let x = answer(sr, &BUSY);
            for i in 0..60 {
                let hz = 45.0 * 1.106f32.powi(i);
                let (re, im) = response(&x, sr, hz, 0);
                let is = to_db(re.hypot(im) as f32);
                let goal = to_db(curve.gain(hz));
                assert!((is - goal).abs() < 0.3, "{sr} {hz}: {is} statt {goal}");
            }
        }
    }

    #[test]
    fn the_wanted_curve_is_what_the_knobs_say() {
        let at = |changes: &[(usize, f32)], hz: f32| {
            let mut values = PARAMS.map(|p| p.default);
            changes.iter().for_each(|&(i, v)| values[i] = v);
            to_db(Curve::new(&values).gain(hz))
        };
        for (changes, hz, goal) in [
            (vec![(0, 100.0)], 100.0, -3.01),
            (vec![(0, 100.0)], 50.0, -24.1),
            (vec![(1, 5_000.0)], 5_000.0, -3.01),
            (vec![(1, 5_000.0)], 10_000.0, -24.1),
            (vec![(2, 9.0)], 5.0, 9.0),
            (vec![(2, 9.0)], 100.0, 4.5),
            (vec![(2, 9.0)], 3_000.0, 0.0),
            (vec![(7, -12.0)], 1_000.0, -12.0),
            (vec![(7, -12.0), (9, 8.0)], 2_000.0, -0.1),
            (vec![(13, -9.0)], 20.0, 0.0),
            (vec![(13, -9.0)], 8_000.0, -4.5),
            (vec![(13, -9.0)], 90_000.0, -9.0),
        ] {
            let is = at(&changes, hz);
            assert!((is - goal).abs() < 0.12, "{changes:?} {hz}: {is}");
        }
    }

    #[test]
    fn lows_are_as_sharp_as_the_docs_say() {
        let level = |changes: &[(usize, f32)], hz: f32| {
            let (re, im) = response(&answer(SR, changes), SR, hz, 0);
            to_db(re.hypot(im) as f32)
        };
        // Hochpass bei 40 Hz: eine Oktave tiefer fehlen 24 dB.
        assert!((level(&[(0, 40.0)], 40.0) + 3.0).abs() < 0.5);
        assert!(level(&[(0, 40.0)], 20.0) < -20.0);
        assert!((level(&[(2, 12.0), (3, 50.0)], 50.0) - 6.0).abs() < 0.3);
        for (hz, q, loss) in [
            (60.0, 1.5, 0.0..0.5),
            (100.0, 3.0, 0.5..1.5),
            (100.0, 5.0, 2.0..3.5),
            (400.0, 8.0, 0.0..0.5),
        ] {
            let is = 12.0 - level(&[(4, 12.0), (5, hz), (6, q)], hz);
            assert!(loss.contains(&is), "{hz} Hz, Q {q}: {is}");
        }
    }

    #[test]
    fn a_change_ends_exactly_on_the_new_filter() {
        let input = noise(24_000, 3);
        let (mut l, mut r) = (input.clone(), input.clone());
        let mut fx = build(SR, &[(2, -6.0)]);
        fx.process(&mut l[..9_001], &mut r[..9_001]);
        BUSY.iter().for_each(|&(i, v)| fx.set_param(i, v));
        fx.process(&mut l[9_001..], &mut r[9_001..]);
        let (mut a, mut b) = (input.clone(), input);
        build(SR, &BUSY).process(&mut a, &mut b);
        // Neun Schritte Rechnung, acht Schritte Blende und bis zu zwei Bloecke Wartezeit.
        for i in 9_001 + 19 * 128..24_000 {
            assert!((l[i] - a[i]).abs() < 1e-5, "{i}");
        }
    }

    #[test]
    fn half_way_through_a_change_the_level_is_in_between() {
        // Beide Filter haben dieselbe Phase, es entsteht also keine Kerbe.
        let (mut l, mut r) = (sine(1_000.0, 14_400), sine(1_000.0, 14_400));
        let mut fx = build(SR, &[(7, 12.0)]);
        fx.process(&mut l[..7_200], &mut r[..7_200]);
        fx.set_param(7, -12.0);
        fx.process(&mut l[7_200..], &mut r[7_200..]);
        let peaks: Vec<f32> = l[7_200..12_000]
            .chunks(48)
            .map(|c| c.iter().fold(0.0f32, |m, v| m.max(v.abs())))
            .collect();
        assert!(peaks.windows(2).all(|p| p[1] < p[0] + 1e-3), "{peaks:?}");
        assert!((to_db(peaks[0]) - 12.0).abs() < 0.1);
        assert!((to_db(*peaks.last().unwrap()) + 12.0).abs() < 0.1);
    }

    #[test]
    fn reset_and_block_sizes_leave_no_trace() {
        let input = [noise(16_000, 7), noise(16_000, 8)];
        let [mut l, mut r] = input.clone();
        build(SR, &BUSY).process(&mut l, &mut r);

        let mut fx = build(SR, &[(13, 12.0)]);
        let [mut a, mut b] = input.clone();
        fx.process(&mut a[..5_000], &mut b[..5_000]);
        BUSY.iter().for_each(|&(i, v)| fx.set_param(i, v));
        // Mitten in der Blende.
        fx.process(&mut a[5_000..6_700], &mut b[5_000..6_700]);
        fx.reset();
        let [mut a, mut b] = input;
        let mut at = 0;
        for len in [0, 1, 7, 2_048, 64].into_iter().cycle() {
            let end = (at + len).min(a.len());
            fx.process(&mut a[at..end], &mut b[at..end]);
            at = end;
            if at == a.len() {
                break;
            }
        }
        assert!(a == l && b == r);
    }

    #[test]
    fn a_knob_in_constant_motion_stays_smooth() {
        let (mut l, mut r) = (sine(200.0, 28_800), sine(200.0, 28_800));
        let mut fx = build(SR, &[(4, 12.0), (6, 4.0)]);
        for (i, (l, r)) in l.chunks_mut(240).zip(r.chunks_mut(240)).enumerate() {
            fx.set_param(5, 60.0 * 1.02f32.powi(i as i32));
            fx.process(l, r);
        }
        // Mit 12 dB macht der Ton Schritte von hoechstens 0,105.
        assert!(max_step(&l) < 0.11, "{}", max_step(&l));
        assert!(rms(&l[4_800..]) > 0.7);
    }
}
