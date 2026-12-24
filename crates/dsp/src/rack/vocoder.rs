//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::rack::tuner::probe::{self, *};
    use crate::testutil::{SR, noise};
    use std::f64::consts::TAU;

    #[test]
    fn passes_the_shared_checks() {
        checks::check(|sr| Box::new(Vocoder::new(sr)));
    }

    #[test]
    fn vocoder_sings_the_chord_with_the_formants_of_the_voice() {
        let x = voice(SR, 1.2, |_| 131.7);
        let mut fx = Vocoder::new(SR);
        // Einklang A, mono, viele Baender.
        for (i, v) in [(0, 9.0), (1, 0.0), (2, 1.0), (3, 2.0), (7, 0.0)] {
            fx.set_param(i, v);
        }
        let (l, r) = run(&mut fx, &x);
        assert_eq!(l, r);
        let tail = &l[24_000..];
        // Die zwei Saegen liegen 6 Cent um den Ton, gemessen wird ihre Mitte.
        let off = cents_off(tail, SR, 110.0);
        println!("Vocoder: {off:.2} Cent");
        assert!(off.abs() < 8.0, "{off}");
        let gain = db(rms(tail) / rms(&x[24_000..]));
        println!("Vocoder Pegel gegen die Stimme: {gain:.1} dB");
        assert!(gain.abs() < 4.0, "{gain}");
        let old = level_at(tail, SR, 131.7) / level_at(tail, SR, 110.0);
        assert!(
            db(old) < -30.0,
            "Tonhoehe der Stimme bleibt hoerbar: {}",
            db(old)
        );
        // Umgekehrt zum Abfall der Saege ragt der Formant bei 700 Hz ueber beide Nachbarn.
        // Kurze Fenster, darin sind die beiden verstimmten Saegen noch eine Linie.
        let level = |k: f64| {
            let power = |w: &[f32]| level_at(w, SR, 110.0 * k).powi(2);
            0.5 * db(tail.chunks(2_400).map(power).sum())
        };
        println!(
            "Vocoder 330/660/1650 Hz: {:.0} {:.0} {:.0} dB",
            level(3.0),
            level(6.0),
            level(15.0)
        );
        assert!(level(6.0) > level(3.0) + 3.0 && level(6.0) > level(15.0) + 6.0);
    }

    #[test]
    fn vocoder_keeps_the_level_for_every_chord() {
        let mut range = (f64::MAX, f64::MIN);
        let x = voice(SR, 0.25, |_| 150.0);
        // Jeder Akkord in jeder Oktave, dazu die uebrigen Zahlen der Baender.
        let chords = (0..16).map(|i| [i / 4, i % 4, 1]);
        for [chord, octave, bands] in chords.chain([[1, 1, 0], [1, 1, 2]]) {
            let mut fx = Vocoder::new(SR);
            for (i, v) in [(1, chord), (2, octave), (3, bands)] {
                fx.set_param(i, v as f32);
            }
            let (l, _) = run(&mut fx, &x);
            let gain = db(rms(&l[4_800..]) / rms(&x[4_800..]));
            range = (range.0.min(gain), range.1.max(gain));
        }
        println!("Vocoder Pegel ueber alle Akkorde: {range:.1?} dB");
        assert!(range.0 > -5.0 && range.1 < 5.0, "{range:?}");
    }

    #[test]
    fn vocoder_is_silent_without_a_voice_and_passes_hiss() {
        let mut fx = Vocoder::new(SR);
        let (l, _) = run(&mut fx, &vec![0.0; 9_600]);
        assert!(l.iter().all(|v| v.abs() < 1e-6));
        // Zischen oberhalb von 5 kHz als dichte Folge von Toenen.
        let hiss: Vec<f32> = (0..24_000)
            .map(|i| {
                (0..40)
                    .map(|k| {
                        let f = 5_600.0 + 170.0 * f64::from(k);
                        (TAU * f * i as f64 / f64::from(SR) + f64::from(k * k)).sin()
                    })
                    .sum::<f64>() as f32
                    * 0.02
            })
            .collect();
        let top = |amount: f32| {
            let mut fx = Vocoder::new(SR);
            fx.set_param(6, amount);
            level_at(&run(&mut fx, &hiss).0[12_000..], SR, 9_510.0)
        };
        let (without, with) = (top(0.0), top(1.0));
        assert!(db(with / without) > 12.0, "{without} {with}");
    }

    #[test]
    fn factory_settings_keep_the_level() {
        let gain = factory_gain_db(Box::new(Vocoder::new(SR)));
        assert!(gain.abs() < 3.0, "{gain}");
    }

    #[test]
    fn without_mix_the_input_comes_back_bit_exact_after_the_latency() {
        let mut fx = Vocoder::new(SR);
        fx.set_param(9, 0.0);
        let x = noise(12_000, 3);
        let d = fx.latency_samples();
        assert_eq!(run(&mut fx, &x).0[d..], x[..x.len() - d]);
    }

    #[test]
    fn moving_a_knob_does_not_click() {
        check_knobs(|| Box::new(Vocoder::new(SR)));
    }

    #[test]
    #[ignore = "Messung, siehe probe::block_load"]
    fn block_load() {
        probe::block_load(|sr| {
            let mut fx = Vocoder::new(sr);
            fx.set_param(3, 2.0);
            Box::new(fx)
        });
    }
}
