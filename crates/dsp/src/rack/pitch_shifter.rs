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
        checks::check(|sr| Box::new(PitchShifter::new(sr)));
    }

    #[test]
    fn without_a_shift_the_signal_comes_back_after_the_latency() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut fx = PitchShifter::new(sr);
            let x: Vec<f32> = noise(12_000 + 5 * fx.size, 9)
                .iter()
                .map(|v| v * 0.3)
                .collect();
            let (mut l, mut r) = (x.clone(), x.clone());
            fx.process(&mut l, &mut r);
            let d = fx.latency_samples();
            let error: Vec<f32> = l[d..].iter().zip(&x).map(|(a, b)| a - b).collect();
            let error = rms(&error[fx.size..]) / rms(&x);
            assert!(error < 0.01, "{sr}: {error}");
        }
    }

    fn check_shift(sr: f32, note: f64, shifts: [f32; 2]) {
        let x = voice(sr, 0.8, |_| note_hz(note));
        for shift in shifts {
            let mut fx = PitchShifter::new(sr);
            fx.set_param(0, shift);
            fx.set_param(1, 30.0);
            let (l, _) = run(&mut fx, &x);
            let tail = &l[l.len() / 2..];
            let target = note_hz(note + f64::from(shift) + 0.3);
            let off = cents_off(tail, sr, target);
            let gain = db(rms(tail) / rms(&x));
            let dirt = off_grid_db(tail, sr, target);
            println!("{sr} {note} {shift:+}: {off:.2} Cent, {gain:.1} dB, Reste {dirt:.1} dB");
            // Weniger Teiltoene unter derselben Huellkurve sind leiser, mehr lauter.
            assert!(off.abs() < 1.0 && gain.abs() < 7.0 && dirt < -30.0);
        }
    }

    #[test]
    fn shifter_hits_the_pitch_of_a_low_voice() {
        check_shift(SR, 45.0, [-5.0, 12.0]);
    }

    #[test]
    fn shifter_hits_the_pitch_of_a_middle_voice() {
        check_shift(SR, 57.0, [-12.0, 7.0]);
    }

    #[test]
    fn shifter_hits_the_pitch_of_a_high_voice() {
        check_shift(SR, 69.0, [-1.0, 3.0]);
    }

    #[test]
    fn shifter_hits_the_pitch_at_another_rate() {
        check_shift(44_100.0, 57.0, [-4.0, 5.0]);
    }

    #[test]
    fn shifter_formants_move_only_with_their_own_knob() {
        let f0 = note_hz(45.0);
        let x = voice(SR, 1.2, |_| f0);
        let before = first_formant(&x[28_800..], SR, f0, (350.0, 1_000.0));
        for (semis, formant) in [(7.0, 0.0), (-5.0, 0.0), (0.0, 4.0), (0.0, -4.0), (5.0, 4.0)] {
            let mut fx = PitchShifter::new(SR);
            fx.set_param(0, semis);
            fx.set_param(2, formant);
            let (l, _) = run(&mut fx, &x);
            let f = f0 * (f64::from(semis) / 12.0).exp2();
            let want = (f64::from(formant) / 12.0).exp2();
            let range = (350.0 * want, 1_000.0 * want);
            let after = first_formant(&l[28_800..], SR, f, range);
            let moved = after / before;
            println!("Halbtoene {semis:+} Formant {formant:+}: {moved:.3}, Soll {want:.3}");
            assert!((moved / want - 1.0).abs() < 0.08, "{semis} {formant}");
        }
    }

    /// Grenze des Verfahrens, nur zur Ansicht: tiefe enge Toene liegen in derselben Spitze.
    #[test]
    #[ignore = "Messung, siehe Moduldoku"]
    fn shifter_with_low_intervals() {
        for (low, gap) in [
            (40.0, 7.0),
            (45.0, 4.0),
            (52.0, 3.0),
            (52.0, 4.0),
            (57.0, 3.0),
        ] {
            let x: Vec<f32> = (0..57_600)
                .map(|i| {
                    let t = TAU * i as f64 / f64::from(SR);
                    (0.2 * ((t * note_hz(low)).sin() + (t * note_hz(low + gap)).sin())) as f32
                })
                .collect();
            let mut fx = PitchShifter::new(SR);
            fx.set_param(0, 4.0);
            let (l, _) = run(&mut fx, &x);
            let off = [low, low + gap].map(|n| cents_off(&l[24_000..], SR, note_hz(n + 4.0)));
            println!("{low} und {gap} Halbtoene darueber: {off:.1?} Cent");
        }
    }

    #[test]
    fn shifter_moves_every_note_of_a_chord() {
        let notes = [60.0, 64.0, 67.0, 72.0];
        let mut x = vec![0.0f32; 57_600];
        for n in notes {
            for (i, v) in x.iter_mut().enumerate() {
                for k in 1..5 {
                    let f = note_hz(n) * f64::from(k);
                    *v += (0.1 / f64::from(k) * (TAU * f * i as f64 / f64::from(SR)).sin()) as f32;
                }
            }
        }
        for shift in [-5.0, 4.0] {
            let mut fx = PitchShifter::new(SR);
            fx.set_param(0, shift);
            let (l, _) = run(&mut fx, &x);
            for n in notes {
                let off = cents_off(&l[24_000..], SR, note_hz(n + f64::from(shift)));
                println!("Akkord {n} {shift:+}: {off:.2} Cent");
                assert!(off.abs() < 6.0, "{n} {shift}: {off}");
            }
        }
    }

    /// Ein Anschlag wandert um hoechstens 10 ms, die Stimme bleibt also im Takt.
    /// Vibrato und Schleifer: die Zwischenraeume der Teiltoene bleiben leer, nichts klingt hallig.
    #[test]
    fn shifter_stays_clean_while_the_voice_moves() {
        let sung = |t: f64| note_hz(57.0 + 0.4 * (TAU * 5.5 * t).sin());
        let x = voice(SR, 1.0, sung);
        for shift in [-4.0, 4.0] {
            let mut fx = PitchShifter::new(SR);
            fx.set_param(0, shift);
            let (l, _) = run(&mut fx, &x);
            let ideal = voice(SR, 1.0, |t| sung(t) * (f64::from(shift) / 12.0).exp2());
            // Der Scheitelfaktor zeigt, ob aus den Pulsen der Stimme ein Brei wird.
            let crest = |x: &[f32]| {
                let peak = x.iter().fold(0.0f32, |a, v| a.max(v.abs()));
                db(f64::from(peak) / rms(x))
            };
            let (got, want) = (crest(&l[24_000..]), crest(&ideal[24_000..]));
            println!("Vibrato {shift:+}: Scheitel {got:.1} dB, Soll {want:.1} dB");
            assert!((got - want).abs() < 2.5);
        }
    }

    #[test]
    fn shifter_keeps_the_timing_of_a_voice() {
        let tone = voice(SR, 0.3, |_| 180.0);
        let mut x = vec![0.0; 12_000];
        x.extend(&tone);
        x.extend([0.0; 12_000]);
        for shift in [-7.0, 7.0] {
            let mut fx = PitchShifter::new(SR);
            fx.set_param(0, shift);
            let (l, _) = run(&mut fx, &x);
            let start = l.iter().position(|v| v.abs() > 0.05).unwrap_or(0);
            let late = start as f64 - (12_000 + fx.latency_samples()) as f64;
            println!("Einsatz {shift:+}: {:.1} ms", late / 48.0);
            assert!(late.abs() < 480.0, "{late}");
        }
    }

    #[test]
    fn shifter_leaves_a_click_in_place() {
        let mut fx = PitchShifter::new(SR);
        fx.set_param(0, 5.0);
        let mut x = vec![0.0; 24_000];
        x[9_000] = 0.9;
        let (l, _) = run(&mut fx, &x);
        let at = 9_000 + fx.latency_samples();
        let near = rms(&l[at - 96..at + 96]).powi(2) * 192.0;
        let all = rms(&l).powi(2) * l.len() as f64;
        println!("Klick: {:.0} % der Energie in 4 ms", 100.0 * near / all);
        assert!(near / all > 0.4);
    }

    #[test]
    fn factory_settings_keep_the_level() {
        let gain = factory_gain_db(Box::new(PitchShifter::new(SR)));
        assert!(gain.abs() < 3.0, "{gain}");
    }

    #[test]
    fn without_mix_the_input_comes_back_bit_exact_after_the_latency() {
        let mut fx = PitchShifter::new(SR);
        fx.set_param(3, 0.0);
        let x = noise(12_000, 3);
        let d = fx.latency_samples();
        assert_eq!(run(&mut fx, &x).0[d..], x[..x.len() - d]);
    }

    #[test]
    fn moving_a_knob_does_not_click() {
        check_knobs(|| Box::new(PitchShifter::new(SR)));
    }

    #[test]
    #[ignore = "Messung, siehe probe::block_load"]
    fn block_load() {
        probe::block_load(|sr| {
            let mut fx = PitchShifter::new(sr);
            fx.set_param(0, 7.0);
            Box::new(fx)
        });
    }
}
