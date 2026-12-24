//! Fuenf Baender mit Obertoenen und Breite auffrischen.

#[cfg(test)]
mod tests {
    use super::super::amp::tests::{default_level_change, render, scaled, tone_db};
    use super::super::tuner::probe;
    use super::super::util::probe::{assert_no_clicks, gain_at, tail_gain, tone};
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise, rms, sine, to_db};
    use std::f32::consts::FRAC_1_SQRT_2;

    /// Alle Baender auf `amount`, Breite neutral.
    fn vital(sr: f32, amount: f32) -> Vital {
        let mut fx = Vital::new(sr);
        (0..BANDS).for_each(|i| fx.set_param(i, amount));
        fx.set_param(WIDTH, 1.0);
        fx
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(Vital::new(sr)));
    }

    #[test]
    fn no_knob_clicks() {
        checks::turn_every_knob(|| Box::new(Vital::new(SR)));
        assert_no_clicks(|| vital(SR, 0.0));
    }

    #[test]
    fn reset_equals_a_new_instance() {
        probe::check_reset(|| vital(SR, 0.8));
    }

    #[test]
    fn neutral_returns_the_input_bit_for_bit_in_any_block() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut fx = vital(sr, 0.0);
            let (x, y) = (noise(6_000, 5), noise(6_000, 8));
            let (mut l, mut r) = (x.clone(), y.clone());
            let mut at = 0;
            for len in [0, 1, 7, 2_048, 3_944] {
                fx.process(&mut l[at..at + len], &mut r[at..at + len]);
                at += len;
            }
            assert!(l == x && r == y, "{sr}");
        }
    }

    #[test]
    fn all_knobs_alike_stay_flat_over_every_edge() {
        // Dichtes Signal, alle Baender arbeiten zugleich. Kein Oberton faellt auf einen Ton.
        let hz = [
            40.0, 92.0, 124.0, 164.0, 252.0, 388.0, 508.0, 708.0, 1_028.0, 1_532.0, 2_012.0,
            2_836.0, 4_052.0, 6_044.0, 8_596.0, 13_148.0,
        ];
        let mut x = vec![0.0; 24_000];
        for (i, f) in hz.into_iter().enumerate() {
            for (n, v) in x.iter_mut().enumerate() {
                *v += 0.002 * (TAU * ((f * n as f32 / SR) % 1.0) + i as f32).sin();
            }
        }
        let y = render(&mut vital(SR, 1.0), &x);
        let gains = hz.map(|f| gain_at(&x, &y, f));
        println!("{gains:.1?}");
        let (low, high) = gains
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), g| (a.min(*g), b.max(*g)));
        assert!(high - low < 2.0 && low > 5.0, "{gains:?}");
    }

    #[test]
    fn quiet_tones_come_up_evenly_and_loud_ones_hardly() {
        for hz in [50.0, 250.0, 1_000.0, 3_500.0, 9_000.0] {
            let lift = |db| {
                let x = tone(hz, db, 24_000);
                tail_gain(&x, &render(&mut vital(SR, 1.0), &x))
            };
            let (quiet, loud) = (lift(-45.0), lift(-6.0));
            println!("{hz}: {quiet:.1} dB leise, {loud:.1} dB laut");
            assert!((7.0..10.5).contains(&quiet), "{hz}: {quiet}");
            assert!((1.5..5.5).contains(&loud), "{hz}: {loud}");
        }
        // Grundrauschen bleibt unten.
        let x = scaled(&noise(24_000, 3), 3e-5);
        assert!(tail_gain(&x, &render(&mut vital(SR, 1.0), &x)) < 1.0);
    }

    #[test]
    fn each_knob_works_in_its_own_band() {
        let centers = [50.0, 250.0, 1_000.0, 3_500.0, 12_000.0];
        for (i, own) in centers.into_iter().enumerate() {
            let lift = |hz| {
                let mut fx = vital(SR, 0.0);
                fx.set_param(i, 1.0);
                let x = tone(hz, -30.0, 19_200);
                tail_gain(&x, &render(&mut fx, &x))
            };
            assert!(lift(own) > 5.0, "{i}: {}", lift(own));
            for (k, other) in centers.into_iter().enumerate() {
                if k.abs_diff(i) >= 2 {
                    assert!(lift(other).abs() < 1.0, "{i} {other}: {}", lift(other));
                }
            }
        }
    }

    #[test]
    fn knobs_add_harmonics_at_any_level() {
        for (i, hz) in [50.0, 250.0, 1_000.0, 3_500.0].into_iter().enumerate() {
            let harmonics = |amount, level| {
                let mut fx = vital(SR, 0.0);
                fx.set_param(i, amount);
                let out = render(&mut fx, &scaled(&sine(hz, 9_600), level));
                [2.0, 3.0].map(|n| tone_db(&out, n * hz, hz))
            };
            assert!(harmonics(0.0, 0.3).iter().all(|db| *db < -90.0));
            for (loud, quiet) in harmonics(1.0, 0.3).into_iter().zip(harmonics(1.0, 0.01)) {
                assert!((-35.0..-8.0).contains(&loud), "{hz}: {loud}");
                assert!((loud - quiet).abs() < 8.0, "{hz}: {loud} {quiet}");
            }
        }
    }

    #[test]
    fn harmonics_do_not_alias() {
        for hz in [7_300.0, 9_700.0, 13_300.0] {
            let out = render(&mut vital(SR, 1.0), &scaled(&sine(hz, 14_400), 0.25));
            let worst = (1..180)
                .map(|k| k as f32 * 100.0)
                .filter(|f| f % hz != 0.0)
                .map(|f| tone_db(&out, f, hz))
                .fold(f32::MIN, f32::max);
            println!("{hz}: {worst:.1} dB");
            assert!(worst < -55.0, "{hz}: {worst}");
        }
    }

    #[test]
    fn width_keeps_the_mono_sum_and_leaves_the_bass_centered() {
        let run = |width, hz| {
            let mut fx = vital(SR, 0.0);
            fx.set_param(WIDTH, width);
            let mut l = scaled(&sine(hz, 9_600), 0.3);
            let mut r = scaled(&l, 0.4);
            let mono: Vec<f32> = l.iter().zip(&r).map(|(a, b)| a + b).collect();
            fx.process(&mut l, &mut r);
            for ((a, b), m) in l.iter().zip(&r).zip(&mono) {
                assert!((a + b - m).abs() < 1e-6);
            }
            let side: Vec<f32> = l.iter().zip(&r).map(|(a, b)| a - b).collect();
            to_db(rms(&side[4_800..]) / (0.18 * FRAC_1_SQRT_2))
        };
        assert!((run(2.0, 2_000.0) - 6.0).abs() < 0.2);
        assert!(run(2.0, 40.0) < 1.0);
        assert!(run(0.0, 40.0) < -80.0 && run(0.0, 2_000.0) < -80.0);
    }

    #[test]
    fn the_default_is_fresh_but_not_much_louder() {
        let change = default_level_change(&mut Vital::new(SR));
        println!("{change:.1} dB");
        assert!((0.0..3.0).contains(&change), "{change}");
    }

    #[test]
    fn nothing_is_delayed() {
        super::super::util::probe::assert_no_latency(&mut Vital::new(SR));
    }

    #[test]
    #[ignore = "Messung, siehe probe::block_load"]
    fn block_load() {
        probe::block_load(|sr| Box::new(Vital::new(sr)));
    }
}
