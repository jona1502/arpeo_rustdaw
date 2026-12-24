//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::biquad::{Biquad, FilterKind};
    use crate::rack::checks;
    use crate::testutil::{SR, max_step, noise, power_at, rms, run_with_change, sine, to_db};

    fn build(values: [f32; PARAMS.len()]) -> Maximizer {
        let mut fx = Maximizer::new(SR);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    fn run(values: [f32; PARAMS.len()], input: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (input.to_vec(), input.to_vec());
        build(values).process(&mut l, &mut r);
        l
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0, |m, v| m.max(v.abs()))
    }

    /// Echte Spitze mit 16 facher Rate und einem laengeren Filter als im Effekt.
    fn true_peak(x: &[f32]) -> f32 {
        const LEN: usize = 64;
        let mut top = peak(x);
        for phase in 1..16 {
            let taps: Vec<f32> = (0..LEN)
                .map(|i| {
                    let t = i as f64 - 31.0 - f64::from(phase) / 16.0;
                    let w = (PI * t / 65.0).cos().powi(2);
                    ((PI * t).sin() / (PI * t) * w) as f32
                })
                .collect();
            for w in x.windows(LEN) {
                let v: f32 = w.iter().zip(&taps).map(|(a, b)| a * b).sum();
                top = top.max(v.abs());
            }
        }
        top
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(Maximizer::new(sr)));
    }

    #[test]
    fn neutral_settings_only_delay_by_the_reported_latency() {
        let input: Vec<f32> = noise(9_600, 1).iter().map(|v| v * 0.4).collect();
        let latency = Maximizer::new(SR).latency_samples();
        assert_eq!(latency, 144 + 24);
        let out = run([0.0, 0.0, 80.0, 1.0, 0.0], &input);
        assert_eq!(out[latency..], input[..input.len() - latency]);
        assert!(out[..latency].iter().all(|v| *v == 0.0));
    }

    #[test]
    fn a_lower_threshold_raises_quiet_material() {
        let input: Vec<f32> = sine(500.0, 9_600).iter().map(|v| v * 0.05).collect();
        let out = run([-12.0, -1.0, 80.0, 1.0, 0.0], &input);
        let gain = to_db(rms(&out[4_800..]) / rms(&input[4_800..]));
        assert!((gain - 11.0).abs() < 0.05, "{gain}");
    }

    #[test]
    fn no_sample_ever_exceeds_the_ceiling() {
        for (seed, dither) in [(1, 0.0), (2, 1.0), (3, 2.0)] {
            let mut input: Vec<f32> = noise(8_000, seed).iter().map(|v| v * 3.0).collect();
            input[2_000] = 1e30;
            input[5_000..5_400].fill(0.0);
            let out = run([-18.0, -2.0, 1.0, 0.0, dither], &input);
            let ceiling = 10.0f32.powf(-0.1);
            assert!(peak(&out) <= ceiling, "{} {ceiling}", peak(&out));
            assert!(peak(&out) > ceiling * 0.95);
        }
    }

    #[test]
    fn peaks_between_the_samples_stay_within_a_small_tolerance() {
        let square: Vec<f32> = sine(1_730.0, 3_000).iter().map(|v| v.signum()).collect();
        // 12 kHz mit 45 Grad: jedes Sample liegt 3 dB unter der echten Spitze.
        let between: Vec<f32> = (0..3_000)
            .map(|i| (std::f32::consts::PI * (0.5 * (i % 4) as f32 + 0.25)).sin())
            .collect();
        let mut limited = noise(3_000, 9);
        for q in [0.51, 0.6, 0.9, 2.56] {
            Biquad::new(SR, FilterKind::LowPass, 19_000.0, q, 0.0).process(&mut limited);
        }
        for (name, input, limit) in [
            ("Rauschen", noise(3_000, 9), 0.2),
            ("Rauschen bis 19 kHz", limited, 0.0),
            ("Rechteck", square, 0.05),
            ("12 kHz", between, 0.0),
            ("16 kHz", sine(16_300.0, 3_000), 0.0),
        ] {
            let out = run([-9.0, -1.0, 20.0, 1.0, 0.0], &input);
            let over = to_db(true_peak(&out)) + 1.0;
            assert!(over < limit, "{name}: {over} dB darueber");
        }
    }

    #[test]
    fn automatic_release_recovers_fast_after_a_peak_and_slowly_after_a_loud_part() {
        // Leiser Ton, davor eine laute Stelle von `loud` Samples. Gemessen nach 50 bis 70 ms.
        let level = |loud: usize| {
            let x: Vec<f32> = sine(1_000.0, loud + 4_800)
                .iter()
                .enumerate()
                .map(|(i, v)| if i < loud { v * 2.0 } else { v * 0.1 })
                .collect();
            let out = run([0.0, 0.0, 20.0, 1.0, 0.0], &x);
            let from = loud + 168 + 2_400;
            to_db(rms(&out[from..from + 960]) / 0.070_71)
        };
        let (short, long) = (level(48), level(16_000));
        assert!(short > -0.6 && long < -2.0, "{short} {long}");
    }

    #[test]
    fn dither_rounds_to_the_grid_without_distortion_and_falls_silent() {
        // Ein Sinus unter einer Stufe von 16 Bit ueberlebt nur mit Dither.
        let input: Vec<f32> = sine(1_000.0, 14_400)
            .iter()
            .map(|v| v * 0.4 / 32_768.0)
            .collect();
        let out = run([0.0, 0.0, 80.0, 1.0, 1.0], &input);
        assert!(out.iter().all(|v| (v * 32_768.0).fract() == 0.0));
        let tone = to_db((4.0 * power_at(&out[2_400..12_000], 1_000.0)).sqrt() * 32_768.0 / 0.4);
        assert!(tone.abs() < 1.0, "{tone}");
        let still = run([0.0, 0.0, 80.0, 1.0, 1.0], &vec![0.0; 9_600]);
        assert!(still[4_900..].iter().all(|v| *v == 0.0));
    }

    #[test]
    fn defaults_raise_the_level_a_little() {
        let input: Vec<f32> = noise(9_600, 4).iter().map(|v| v * 0.3).collect();
        let out = run(PARAMS.map(|p| p.default), &input);
        let change = to_db(rms(&out) / rms(&input));
        assert!((0.5..3.0).contains(&change), "{change}");
    }

    #[test]
    fn changes_glide() {
        let input: Vec<f32> = sine(100.0, 9_600).iter().map(|v| v * 0.4).collect();
        let out = run_with_change(
            &mut build([0.0, 0.0, 80.0, 1.0, 0.0]),
            &input,
            4_920,
            |fx| {
                fx.set_param(0, -6.0);
                fx.set_param(1, -3.0);
            },
        );
        assert!(max_step(&out) < 0.02, "{}", max_step(&out));
    }
}
