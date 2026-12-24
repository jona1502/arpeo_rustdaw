//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::super::multiband::probe::{
        assert_no_clicks, assert_no_latency, gain_at, run, scaled, secs, tail_gain, tone,
    };
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise, rms, to_db};

    fn fader(amount: f32) -> NoiseFader {
        let mut n = NoiseFader::new(SR);
        n.set_param(AMOUNT, amount);
        n
    }

    fn hiss(db: f32, seconds: f32) -> Vec<f32> {
        scaled(&noise(secs(seconds), 9), db)
    }

    fn add(a: &[f32], b: &[f32]) -> Vec<f32> {
        a.iter().zip(b).map(|(a, b)| a + b).collect()
    }

    /// Klang einer Stimme: Obertoene auf 150 Hz bis etwa 3 kHz.
    fn voice(db: f32, len: usize) -> Vec<f32> {
        (1..=20).fold(vec![0.0; len], |sum, k| {
            let part = tone(150.0 * k as f32, db - 3.0 * (k as f32).log2(), len);
            add(&sum, &part)
        })
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(NoiseFader::new(sr)));
    }

    #[test]
    fn knobs_do_not_click_and_nothing_is_delayed() {
        assert_no_clicks(|| NoiseFader::new(SR));
        assert_no_latency(&mut NoiseFader::new(SR));
    }

    #[test]
    fn zero_amount_returns_the_input_bit_for_bit() {
        let input = noise(secs(0.3), 5);
        assert_eq!(run(&mut fader(0.0), &input), input);
    }

    #[test]
    fn all_bands_cut_alike_give_a_flat_response() {
        for f in [40.0, 150.0, 700.0, 3_000.0, 9_000.0, 16_000.0] {
            // Alles liegt unter dem gelernten Rauschen, die Tiefe ist ueberall 12 dB.
            let mut fx = fader(0.5);
            for band in &mut fx.bands {
                band.minima = [1.0; WINDOWS];
            }
            let input = tone(f, -70.0, secs(0.6));
            let db = tail_gain(&input, &run(&mut fx, &input));
            assert!((db + 12.0).abs() < 0.1, "{f}: {db}");
        }
    }

    #[test]
    fn steady_noise_falls_with_the_amount() {
        let input = hiss(-45.0, 1.0);
        let fall = |amount| tail_gain(&input, &run(&mut fader(amount), &input));
        let (little, some, much) = (fall(0.15), fall(0.4), fall(0.8));
        assert!(little < -3.0, "{little}");
        assert!(some < -9.0 && some < little, "{some}");
        assert!(much < -18.0 && much < some, "{much}");
    }

    #[test]
    fn the_voice_survives_and_noise_falls_between_the_words() {
        let mut fx = fader(0.5);
        let n = secs(0.6);
        run(&mut fx, &hiss(-50.0, 0.6));
        let word = add(&voice(-20.0, n), &hiss(-50.0, 0.6));
        let kept = tail_gain(&word, &run(&mut fx, &word));
        assert!(kept.abs() < 0.5, "{kept}");
        let pause = hiss(-50.0, 0.6);
        let fallen = tail_gain(&pause, &run(&mut fx, &pause));
        assert!(fallen < -10.0, "{fallen}");
    }

    #[test]
    fn noise_above_a_low_voice_is_reduced_while_it_sounds() {
        let mut fx = fader(0.5);
        run(&mut fx, &hiss(-50.0, 0.6));
        let low = tone(200.0, -16.0, secs(0.8));
        let input = add(&low, &hiss(-50.0, 0.8));
        let out = run(&mut fx, &input);
        assert!(gain_at(&input, &out, 200.0).abs() < 0.3);
        // Der Rest ohne den Ton ist das Rauschen.
        let from = secs(0.4);
        let high = |x: &[f32]| {
            let mut hp = [0, 1].map(|_| Biquad::new(SR, FilterKind::HighPass, 3_000.0, 0.7, 0.0));
            let mut x = x.to_vec();
            hp.iter_mut().for_each(|f| f.process(&mut x));
            rms(&x[from..])
        };
        let db = to_db(high(&out) / high(&input));
        assert!(db < -9.0, "{db}");
    }

    #[test]
    fn the_first_word_after_a_pause_is_not_cut() {
        let mut fx = fader(0.5);
        run(&mut fx, &hiss(-50.0, 0.6));
        let word = voice(-20.0, secs(0.02));
        let out = run(&mut fx, &word);
        let db = to_db(rms(&out) / rms(&word));
        assert!(db.abs() < 2.0, "{db}");
    }

    #[test]
    fn a_long_loud_tone_is_never_learned_as_noise() {
        let input = tone(500.0, -20.0, secs(4.0));
        let db = tail_gain(&input, &run(&mut fader(0.8), &input));
        assert!(db.abs() < 0.3, "{db}");
    }

    #[test]
    fn digital_silence_does_not_spoil_the_learned_noise() {
        let mut fx = fader(0.5);
        run(&mut fx, &vec![0.0; secs(1.0)]);
        let input = hiss(-50.0, 0.8);
        let db = tail_gain(&input, &run(&mut fx, &input));
        assert!(db < -10.0, "{db}");
    }
}
