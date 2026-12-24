//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, max_step, noise, power_at, rms, run_with_change, sine, to_db};

    fn build(values: [f32; PARAMS.len()]) -> TapeEcho {
        let mut fx = TapeEcho::new(SR);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    /// Nur Echo, Filter offen, ohne Gleichlauf und Saettigung.
    fn plain(time: f32, feedback: f32) -> [f32; PARAMS.len()] {
        [time, feedback, 20.0, 18_000.0, 0.0, 0.0, 0.0, 1.0]
    }

    /// Kurzer Ton mit 1 kHz, danach Stille.
    fn blip(len: usize) -> Vec<f32> {
        let mut x: Vec<f32> = sine(1_000.0, 480).iter().map(|v| v * 0.5).collect();
        x.resize(len, 0.0);
        x
    }

    fn run(values: [f32; PARAMS.len()], l: &[f32], r: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (l.to_vec(), r.to_vec());
        build(values).process(&mut l, &mut r);
        (l, r)
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(TapeEcho::new(sr)));
    }

    #[test]
    fn mix_zero_is_the_dry_signal() {
        let input = noise(9_600, 1);
        let mut values = PARAMS.map(|p| p.default);
        values[7] = 0.0;
        assert_eq!(run(values, &input, &input).0, input);
    }

    #[test]
    fn echoes_arrive_at_the_set_time_and_fall_by_the_feedback() {
        let x = blip(24_000);
        let (l, _) = run(plain(100.0, 0.5), &x, &x);
        assert!(rms(&l[..4_700]) < 1e-6);
        let echo = |n: usize| rms(&l[n * 4_800..n * 4_800 + 600]);
        assert!((to_db(echo(1) / rms(&x[..600]))).abs() < 0.3);
        assert!((to_db(echo(2) / echo(1)) + 6.0).abs() < 0.3);
        assert!((to_db(echo(3) / echo(2)) + 6.0).abs() < 0.3);
    }

    #[test]
    fn the_longest_time_fits_into_its_line_and_the_silent_gap() {
        let x = blip(100_000);
        let (l, _) = run(plain(2_000.0, 0.0), &x, &x);
        let first = l.iter().position(|v| v.abs() > 0.01).unwrap();
        assert!((96_000..96_010).contains(&first), "{first}");
        let gap = build(plain(2_000.0, 0.0)).silent_gap_ms();
        assert!((2_000.0..2_010.0).contains(&gap), "{gap}");
    }

    #[test]
    fn high_feedback_oscillates_but_stays_bounded() {
        for saturation in [0.0, 1.0] {
            let mut values = plain(50.0, 1.2);
            (values[2], values[3], values[5]) = (120.0, 5_000.0, saturation);
            let mut fx = build(values);
            let (mut l, mut r) = (blip(96_000), blip(96_000));
            fx.process(&mut l, &mut r);
            let (mut l, mut r) = (vec![0.0; 96_000], vec![0.0; 96_000]);
            fx.process(&mut l, &mut r);
            let peak = l.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(rms(&l[48_000..]) > 0.1, "{}", rms(&l[48_000..]));
            assert!(peak < 2.0, "{peak}");
        }
    }

    #[test]
    fn repeats_lose_highs_and_lows() {
        let mut values = plain(100.0, 0.9);
        (values[2], values[3]) = (300.0, 3_000.0);
        let loss = |freq: f32| {
            let mut x = sine(freq, 2_400);
            x.resize(24_000, 0.0);
            let (l, _) = run(values, &x, &x);
            to_db(rms(&l[14_400..16_800]) / rms(&l[4_800..7_200]))
        };
        let middle = loss(1_000.0);
        assert!(loss(100.0) < middle - 12.0 && loss(9_000.0) < middle - 12.0);
    }

    #[test]
    fn ping_pong_alternates_the_sides() {
        let x = blip(24_000);
        let mut values = plain(100.0, 0.7);
        values[6] = 1.0;
        let (l, r) = run(values, &x, &x);
        let part = |x: &[f32], n: usize| rms(&x[n * 4_800..n * 4_800 + 600]);
        assert!(part(&l, 1) > 0.1 && part(&r, 1) < 1e-4);
        assert!(part(&r, 2) > 0.05 && part(&l, 2) < 1e-3);
        assert!(part(&l, 3) > 0.03 && part(&r, 3) < 1e-2);
    }

    #[test]
    fn saturation_adds_odd_harmonics_to_the_echo() {
        let third = |saturation: f32| {
            let mut values = plain(20.0, 0.0);
            values[5] = saturation;
            let x: Vec<f32> = sine(500.0, 24_000).iter().map(|v| v * 0.6).collect();
            let (l, _) = run(values, &x, &x);
            let l = &l[12_000..];
            to_db((power_at(l, 1_500.0) / power_at(l, 500.0)).sqrt())
        };
        assert!(third(0.0) < -70.0, "{}", third(0.0));
        assert!(third(1.0) > -25.0, "{}", third(1.0));
    }

    #[test]
    fn wow_bends_the_pitch_by_about_one_percent() {
        let mut values = plain(200.0, 0.0);
        values[4] = 1.0;
        let x = sine(1_000.0, 96_000);
        let (l, _) = run(values, &x, &x);
        // Tonhoehe aus den Nulldurchgaengen von je 100 ms.
        let pitch: Vec<f32> = l[14_400..]
            .chunks(4_800)
            .map(|c| {
                let zero: Vec<f32> = c
                    .windows(2)
                    .enumerate()
                    .filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0)
                    .map(|(i, w)| i as f32 - w[0] / (w[1] - w[0]))
                    .collect();
                let span = zero.last().unwrap() - zero.first().unwrap();
                SR * (zero.len() - 1) as f32 / span
            })
            .collect();
        let hi = pitch.iter().copied().fold(0.0, f32::max);
        let lo = pitch.iter().copied().fold(f32::MAX, f32::min);
        assert!((1_003.0..1_015.0).contains(&hi), "{hi}");
        assert!((985.0..997.0).contains(&lo), "{lo}");
    }

    #[test]
    fn defaults_keep_the_level() {
        let input: Vec<f32> = noise(96_000, 4).iter().map(|v| v * 0.3).collect();
        let (l, _) = run(PARAMS.map(|p| p.default), &input, &input);
        let change = to_db(rms(&l[48_000..]) / rms(&input[48_000..]));
        assert!((0.0..3.0).contains(&change), "{change}");
    }

    #[test]
    fn changes_do_not_click() {
        let input: Vec<f32> = sine(100.0, 48_000).iter().map(|v| v * 0.5).collect();
        let out = run_with_change(&mut build(plain(100.0, 0.3)), &input, 20_000, |fx| {
            fx.set_param(0, 300.0);
            fx.set_param(5, 1.0);
            fx.set_param(6, 1.0);
            fx.set_param(7, 0.5);
        });
        assert!(max_step(&out) < 0.03, "{}", max_step(&out));
    }
}
