//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise, rms, sine, to_db};

    const LEN: usize = 48_000;

    fn build(values: [f32; PARAMS.len()]) -> Declick {
        let mut fx = Declick::new(SR);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    const DEFAULT: [f32; PARAMS.len()] = [0.5, 1.0, 1.0];

    /// Ausgang ohne die Latenz, so lang wie `input` ohne sie.
    fn run(values: [f32; PARAMS.len()], input: &[f32]) -> Vec<f32> {
        let mut fx = build(values);
        let latency = fx.latency_samples();
        let mut l = input.to_vec();
        l.resize(input.len() + latency, 0.0);
        let mut r = l.clone();
        fx.process(&mut l, &mut r);
        l.split_off(latency)
    }

    fn add(parts: &[Vec<f32>]) -> Vec<f32> {
        (0..LEN).map(|i| parts.iter().map(|p| p[i]).sum()).collect()
    }

    fn scaled(x: Vec<f32>, gain: f32) -> Vec<f32> {
        x.into_iter().map(|v| v * gain).collect()
    }

    /// Akkord mit Obertoenen und etwas Rauschen.
    fn chord() -> Vec<f32> {
        let mut parts = vec![scaled(noise(LEN, 5), 0.002)];
        for (n, f) in [220.0, 277.2, 329.6].into_iter().enumerate() {
            for h in 1..8 {
                parts.push(scaled(sine(f * h as f32, LEN), 0.12 / (h * h + n) as f32));
            }
        }
        add(&parts)
    }

    /// Abklingendes `x`, alle `every` Samples neu angeschlagen.
    fn struck(x: &[f32], every: usize, offset: usize, ms: f32) -> Vec<f32> {
        (0..LEN)
            .map(|i| {
                let t = (i + every - offset) % every;
                if i < offset {
                    0.0
                } else {
                    x[t] * (-(t as f32) / (ms * 48.0)).exp()
                }
            })
            .collect()
    }

    /// Bassdrum mit Anschlag, Snare und Hi-Hat.
    fn drums() -> Vec<f32> {
        let kick: Vec<f32> = (0..LEN)
            .map(|i| {
                let t = i as f32 / SR;
                (std::f32::consts::TAU * (50.0 * t + 6.0 * (1.0 - (-t * 40.0).exp()))).sin()
            })
            .collect();
        add(&[
            scaled(struck(&kick, 24_000, 0, 120.0), 0.8),
            scaled(struck(&noise(LEN, 11), 24_000, 0, 2.0), 0.2),
            scaled(struck(&noise(LEN, 12), 24_000, 12_000, 60.0), 0.5),
            scaled(struck(&noise(LEN, 13), 6_000, 3_000, 15.0), 0.25),
        ])
    }

    fn saw(freq: f32) -> Vec<f32> {
        (0..LEN)
            .map(|i| 0.5 - (i as f32 * freq / SR).fract())
            .collect()
    }

    /// Fehler gegen `clean` in dB, bezogen auf `clean`.
    fn error_db(out: &[f32], clean: &[f32]) -> f32 {
        let diff: Vec<f32> = out.iter().zip(clean).map(|(a, b)| a - b).collect();
        to_db(rms(&diff) / rms(clean))
    }

    /// Zwanzig Knackser verschiedener Hoehe und bis zu 0,3 ms Laenge.
    fn with_clicks(clean: &[f32]) -> Vec<f32> {
        let mut x = clean.to_vec();
        let shape = noise(400, 21);
        for n in 0..20 {
            let at = 1_500 + n * 2_200 + (n * n * 37) % 500;
            for i in 0..1 + n % 14 {
                x[at + i] += 0.9 * shape[n * 14 + i] + 0.2;
            }
        }
        x
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(Declick::new(sr)));
    }

    #[test]
    fn latency_is_fixed_and_the_dry_signal_is_aligned() {
        let input = noise(9_600, 1);
        for values in [[0.0, 0.1, 0.0], [1.0, 5.0, 0.0]] {
            let fx = build(values);
            assert_eq!(fx.latency_samples(), Declick::new(SR).latency_samples());
            assert!(run(values, &input) == input);
        }
        let ms = Declick::new(SR).latency_samples() as f32 / 48.0;
        assert!((12.0..15.0).contains(&ms), "{ms}");
    }

    #[test]
    fn clicks_vanish_from_music() {
        let clean = chord();
        let dirty = with_clicks(&clean);
        let out = run(DEFAULT, &dirty);
        let (before, after) = (error_db(&dirty, &clean), error_db(&out, &clean));
        assert!(after < before - 35.0, "{before} {after}");
        // Kein einzelner Knackser bleibt stehen.
        let worst = out
            .iter()
            .zip(&clean)
            .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(worst < 0.03, "{worst}");
    }

    #[test]
    fn clean_music_and_drums_stay_as_they_are() {
        for (name, x) in [
            ("Akkord", chord()),
            ("Schlagzeug", drums()),
            ("Schlagzeug und Akkord", add(&[drums(), chord()])),
            ("Saegezahn 41 Hz", saw(41.0)),
            ("Saegezahn 220 Hz", saw(220.0)),
            (
                "Rechteck",
                sine(55.0, LEN).iter().map(|v| 0.4 * v.signum()).collect(),
            ),
            ("Zupfen", struck(&saw(330.0), 12_000, 100, 90.0)),
            ("Rauschen", noise(LEN, 30)),
        ] {
            let error = error_db(&run(DEFAULT, &x), &x);
            assert!(error < -100.0, "{name}: {error}");
        }
    }

    #[test]
    fn the_length_limits_what_is_replaced() {
        // Ein 3 ms langer Aussetzer mit Rauschen.
        let clean = chord();
        let mut dirty = clean.clone();
        for (v, n) in dirty[20_000..20_144].iter_mut().zip(noise(144, 8)) {
            *v += n;
        }
        assert!(run([0.5, 1.0, 1.0], &dirty) == dirty);
        let out = run([0.5, 5.0, 1.0], &dirty);
        let part = 19_900..20_250;
        let gain = error_db(&dirty[part.clone()], &clean[part.clone()])
            - error_db(&out[part.clone()], &clean[part]);
        assert!(gain > 15.0, "{gain}");
    }

    #[test]
    fn sensitivity_decides_about_small_clicks() {
        let clean = chord();
        let mut dirty = clean.clone();
        dirty[20_000] += 0.03;
        assert!(run([0.0, 1.0, 1.0], &dirty) == dirty);
        let out = run([1.0, 1.0, 1.0], &dirty);
        assert!((out[20_000] - clean[20_000]).abs() < 0.01);
    }

    #[test]
    fn a_tone_of_narrow_pulses_survives() {
        let x: Vec<f32> = (0..LEN)
            .map(|i| if i % 480 < 3 { 0.6 } else { 0.0 })
            .collect();
        let out = run(DEFAULT, &x);
        assert!(out[1_500..] == x[1_500..]);
    }
}
