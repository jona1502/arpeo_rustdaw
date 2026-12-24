//! Aus Mono ein breites Stereosignal machen, das in Mono unveraendert bleibt.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise, power_at, rms, sine, to_db};

    fn build(sr: f32, values: [f32; PARAMS.len()]) -> StereoMaker {
        let mut fx = StereoMaker::new(sr);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    fn run(values: [f32; PARAMS.len()], input: &[f32]) -> [Vec<f32>; 2] {
        let mut x = [input.to_vec(), input.to_vec()];
        let [l, r] = &mut x;
        build(SR, values).process(l, r);
        x
    }

    /// Aehnlichkeit beider Seiten von -1 bis 1.
    fn similarity([l, r]: &[Vec<f32>; 2]) -> f32 {
        let product: f32 = l.iter().zip(r).map(|(a, b)| a * b).sum();
        product / (rms(l) * rms(r) * l.len() as f32)
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(StereoMaker::new(sr)));
    }

    #[test]
    fn every_knob_turns_both_ways_without_a_click() {
        checks::turn_every_knob(|| Box::new(StereoMaker::new(SR)));
        // Auch in den anderen Charakteren.
        for character in [1.0, 2.0] {
            checks::turn_every_knob(|| Box::new(build(SR, [0.6, 120.0, character, 0.0])));
        }
    }

    #[test]
    fn the_mono_sum_is_the_original() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for character in [0.0, 1.0, 2.0] {
                let (a, b) = (noise(9_600, 3), noise(9_600, 4));
                let (mut l, mut r) = (a.clone(), b.clone());
                build(sr, [1.0, 60.0, character, 0.0]).process(&mut l, &mut r);
                for i in 0..a.len() {
                    assert!((l[i] + r[i] - a[i] - b[i]).abs() < 2e-6, "{character} {i}");
                }
            }
        }
    }

    #[test]
    fn the_mono_sum_survives_a_change_of_character() {
        let input = noise(9_600, 5);
        let mut fx = StereoMaker::new(SR);
        let (mut l, mut r) = (input.clone(), input.clone());
        for (i, (l, r)) in l.chunks_mut(700).zip(r.chunks_mut(700)).enumerate() {
            fx.set_param(2, (i % 3) as f32);
            fx.set_param(0, (i % 2) as f32);
            fx.process(l, r);
        }
        for i in 0..input.len() {
            assert!((l[i] + r[i] - 2.0 * input[i]).abs() < 2e-6);
        }
    }

    #[test]
    fn full_width_makes_independent_sides_from_mono() {
        let input = noise(48_000, 6);
        for character in [0.0, 1.0, 2.0] {
            let at = |width: f32| similarity(&run([width, 20.0, character, 0.0], &input));
            assert!(at(0.0) > 0.999_9);
            // Aus der Breite b folgt (1 - b^2) / (1 + b^2).
            assert!((at(0.5) - 0.6).abs() < 0.05, "{character}: {}", at(0.5));
            assert!(at(1.0).abs() < 0.05, "{character}: {}", at(1.0));
        }
    }

    #[test]
    fn no_side_is_louder_and_no_octave_leans_far() {
        // Der Anteil beider Seiten in jeder Oktave bleibt nah beieinander.
        let input = noise(48_000, 7);
        for character in [0.0, 1.0, 2.0] {
            let [l, r] = run([0.6, 20.0, character, 0.0], &input);
            assert!(to_db(rms(&l) / rms(&r)).abs() < 0.5, "{character}");
            for hz in [250.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0] {
                let level = |x: &[f32]| {
                    let mut f = Biquad::new(SR, FilterKind::BandPass, hz, 1.4, 0.0);
                    rms(&x.iter().map(|v| f.process_sample(*v)).collect::<Vec<_>>())
                };
                let lean = to_db(level(&l) / level(&r));
                assert!(lean.abs() < 1.0, "{character} {hz}: {lean}");
            }
        }
    }

    #[test]
    fn the_artificial_side_has_every_frequency_at_the_same_level() {
        for character in [0.0, 1.0, 2.0] {
            for hz in [100.0, 330.0, 1_000.0, 3_300.0, 10_000.0] {
                let input = sine(hz, 24_000);
                let [l, r] = run([1.0, 20.0, character, 0.0], &input);
                let side: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a - b)).collect();
                let ratio = power_at(&side[14_400..], hz) / power_at(&input[14_400..], hz);
                assert!((10.0 * ratio.log10()).abs() < 0.1, "{character} {hz}");
            }
        }
    }

    #[test]
    fn below_the_mono_frequency_both_sides_are_equal() {
        let side = |hz: f32| {
            let input = sine(hz, 24_000);
            let [l, r] = run([1.0, 200.0, 0.0, 0.0], &input);
            let side: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a - b)).collect();
            to_db(rms(&side[12_000..]) / rms(&input[12_000..]))
        };
        assert!(side(60.0) < -40.0);
        assert!((side(200.0) + 3.0).abs() < 0.3);
        assert!(side(1_000.0).abs() < 0.1);
    }

    #[test]
    fn an_existing_side_stays() {
        let input = noise(9_600, 8);
        let (mut l, mut r) = (input.clone(), input.iter().map(|v| -v).collect::<Vec<_>>());
        build(SR, [1.0, 20.0, 1.0, 0.0]).process(&mut l, &mut r);
        assert_eq!(l, input);
    }

    #[test]
    fn the_centre_has_no_latency() {
        let mut input = vec![0.0; 2_000];
        input[1_000] = 1.0;
        for character in [0.0, 1.0, 2.0] {
            let [l, r] = run([0.6, 120.0, character, 0.0], &input);
            let sum: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect();
            assert!((sum[1_000] - 1.0).abs() < 1e-6);
            assert!(l[..1_000].iter().all(|v| *v == 0.0));
        }
        assert_eq!(StereoMaker::new(SR).latency_samples(), 0);
    }

    #[test]
    fn defaults_keep_the_level() {
        let input = noise(24_000, 9);
        let out = run(PARAMS.map(|p| p.default), &input);
        for x in out {
            let change = to_db(rms(&x) / rms(&input));
            assert!((0.0..2.0).contains(&change), "{change}");
        }
    }

    #[test]
    fn reset_and_block_sizes_leave_no_trace() {
        for character in [0.0, 1.0, 2.0] {
            let values = [0.8, 90.0, character, -2.0];
            let input = noise(9_600, 10);
            let whole = run(values, &input);
            let mut fx = build(SR, [0.2, 400.0, 2.0 - character, 3.0]);
            let (mut l, mut r) = (input.clone(), noise(9_600, 11));
            fx.process(&mut l[..5_000], &mut r[..5_000]);
            values
                .iter()
                .enumerate()
                .for_each(|(i, v)| fx.set_param(i, *v));
            fx.process(&mut l[5_000..5_300], &mut r[5_000..5_300]);
            fx.reset();
            let (mut l, mut r) = (input.clone(), input);
            let mut at = 0;
            for len in [0, 1, 7, 2_048].into_iter().cycle() {
                let end = (at + len).min(l.len());
                fx.process(&mut l[at..end], &mut r[at..end]);
                at = end;
                if at == l.len() {
                    break;
                }
            }
            assert!([l, r] == whole, "{character}");
        }
    }
}
