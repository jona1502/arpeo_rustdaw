//! Atemgeraeusche zwischen den Worten einer Stimme senken.

#[cfg(test)]
mod tests {
    use super::super::tuner::probe;
    use super::super::util::probe::scaled;
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise, rms, to_db};

    fn breath(settings: &[(usize, f32)]) -> Breath {
        let mut fx = Breath::new(SR);
        for (i, v) in settings {
            fx.set_param(*i, *v);
        }
        fx
    }

    /// Rauschen durch Filter, mit weichen Raendern und dem Effektivwert `db`.
    fn hiss(sr: f32, secs: f32, db: f32, seed: u32, shape: &[(FilterKind, f32, f32)]) -> Vec<f32> {
        let n = (secs * sr) as usize;
        let mut x = noise(n, seed);
        for (kind, hz, q) in shape {
            Biquad::new(sr, *kind, *hz, *q, 0.0).process(&mut x);
        }
        let x = scaled(&x, db - to_db(rms(&x)));
        let edge = 0.012 * sr;
        let fade = |i: usize| smoothstep(i as f32 / edge);
        x.iter()
            .enumerate()
            .map(|(i, v)| v * fade(i) * fade(n - 1 - i))
            .collect()
    }

    /// Einatmen: gefaerbtes Rauschen mit der Resonanz des Mundraums.
    fn inhale(sr: f32, secs: f32, db: f32) -> Vec<f32> {
        use FilterKind::{HighPass, LowPass};
        let shape = [(HighPass, 400.0, 0.7), (LowPass, 2_200.0, 1.2)];
        hiss(sr, secs, db, 11, &shape)
    }

    fn sound_s(sr: f32, secs: f32, db: f32) -> Vec<f32> {
        use FilterKind::HighPass;
        let shape = [(HighPass, 4_500.0, 1.0), (HighPass, 3_500.0, 0.7)];
        hiss(sr, secs, db, 21, &shape)
    }

    /// Ein f: schwaches, fast weisses Rauschen.
    fn sound_f(sr: f32, secs: f32, db: f32) -> Vec<f32> {
        hiss(sr, secs, db, 31, &[(FilterKind::HighPass, 1_000.0, 0.7)])
    }

    fn vowel(sr: f32, secs: f32, db: f32) -> Vec<f32> {
        let x = probe::voice(sr, secs, |t| 170.0 + 25.0 * t);
        scaled(&x, db - to_db(rms(&x)))
    }

    /// Spielt `parts` hintereinander und liefert je Teil die Aenderung des Pegels in dB.
    fn changes(mut fx: Breath, sr: f32, parts: &[Vec<f32>]) -> Vec<f32> {
        fx.set_sample_rate(sr);
        let delay = fx.latency_samples();
        let mut x = parts.concat();
        let whole = x.clone();
        x.extend(vec![0.0; delay]);
        let (y, _) = probe::run(&mut fx, &x);
        let mut at = 0;
        parts
            .iter()
            .map(|p| {
                let span = at..at + p.len();
                at = span.end;
                to_db(rms(&y[span.start + delay..span.end + delay]) / rms(&whole[span]))
            })
            .collect()
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(Breath::new(sr)));
    }

    #[test]
    fn no_knob_clicks() {
        checks::turn_every_knob(|| Box::new(Breath::new(SR)));
    }

    #[test]
    fn reset_equals_a_new_instance() {
        probe::check_reset(|| breath(&[(DEPTH, 30.0), (SENSITIVITY, 1.0)]));
    }

    #[test]
    fn voice_passes_bit_for_bit_after_the_latency_in_any_block() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut fx = Breath::new(sr);
            let d = fx.latency_samples();
            assert_eq!(d, (0.030 * sr).round() as usize);
            let x = vowel(sr, 0.2, -18.0);
            let (mut l, mut r) = (x.clone(), x.clone());
            let mut at = 0;
            for len in [0, 1, 7, 2_048, x.len() - 2_056] {
                fx.process(&mut l[at..at + len], &mut r[at..at + len]);
                at += len;
            }
            assert!(l[..d].iter().all(|v| *v == 0.0));
            assert!(l[d..] == x[..x.len() - d] && l == r, "{sr}");
        }
    }

    #[test]
    fn breath_between_words_falls_and_the_words_stay() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let parts = [
                vowel(sr, 0.3, -18.0),
                inhale(sr, 0.3, -42.0),
                vowel(sr, 0.3, -18.0),
            ];
            let db = changes(Breath::new(sr), sr, &parts);
            println!("{sr}: {db:.1?}");
            assert!(db[0].abs() < 0.1 && db[2].abs() < 0.1, "{sr}: {db:?}");
            assert!((-14.1..-8.0).contains(&db[1]), "{sr}: {db:?}");
        }
    }

    #[test]
    fn consonants_stay_untouched() {
        let parts = [
            vowel(SR, 0.3, -18.0),
            sound_s(SR, 0.12, -32.0),
            vowel(SR, 0.2, -18.0),
            sound_f(SR, 0.10, -42.0),
            vowel(SR, 0.2, -18.0),
            // Ein gehauchtes h: klingt wie Atem, ist aber kurz.
            inhale(SR, 0.045, -36.0),
            vowel(SR, 0.2, -18.0),
        ];
        let db = changes(breath(&[(DEPTH, 40.0)]), SR, &parts);
        println!("{db:.2?}");
        assert!(db.iter().all(|db| db.abs() < 0.5), "{db:?}");
    }

    #[test]
    fn a_consonant_right_after_a_breath_keeps_its_start() {
        for sound in [sound_s(SR, 0.12, -30.0), sound_f(SR, 0.12, -38.0)] {
            let start = sound[..2_400].to_vec();
            let parts = [
                vowel(SR, 0.3, -18.0),
                inhale(SR, 0.3, -42.0),
                start,
                sound[2_400..].to_vec(),
                vowel(SR, 0.2, -18.0),
            ];
            let db = changes(breath(&[(DEPTH, 30.0)]), SR, &parts);
            println!("{db:.1?}");
            assert!(db[1] < -8.0, "{db:?}");
            assert!(db[2..].iter().all(|db| db.abs() < 1.0), "{db:?}");
        }
    }

    #[test]
    fn knobs_do_what_they_say() {
        let fall = |settings: &[(usize, f32)], db| {
            let parts = [vowel(SR, 0.3, -18.0), inhale(SR, 0.4, db)];
            changes(breath(settings), SR, &parts)[1]
        };
        // Mehr Tiefe senkt weiter, 0 dB gar nicht.
        assert!(fall(&[(DEPTH, 30.0)], -42.0) < fall(&[(DEPTH, 6.0)], -42.0) - 4.0);
        assert_eq!(fall(&[(DEPTH, 0.0)], -42.0), 0.0);
        // Lauter und sehr leiser Atem braucht mehr Empfindlichkeit.
        for db in [-30.0, -62.0] {
            let (low, high) = (
                fall(&[(SENSITIVITY, 0.0)], db),
                fall(&[(SENSITIVITY, 1.0)], db),
            );
            assert!(low > -1.0 && high < -7.0, "{db}: {low} {high}");
        }
        // Ein langer Fade laesst mehr vom Anfang stehen.
        assert!(fall(&[(FADE, 100.0)], -42.0) > fall(&[(FADE, 5.0)], -42.0) + 1.0);
    }

    #[test]
    fn listening_gives_only_what_is_removed() {
        let parts = [
            vowel(SR, 0.3, -18.0),
            inhale(SR, 0.3, -42.0),
            vowel(SR, 0.3, -18.0),
        ];
        let db = changes(breath(&[(DEPTH, 40.0), (LISTEN, 1.0)]), SR, &parts);
        assert!(db[0] < -60.0 && db[2] < -25.0, "{db:?}");
        assert!(db[1] > -3.0, "{db:?}");
    }

    #[test]
    fn a_breath_before_the_first_word_falls_too() {
        let parts = [inhale(SR, 0.4, -44.0), vowel(SR, 0.2, -18.0)];
        let db = changes(Breath::new(SR), SR, &parts);
        assert!(db[0] < -8.0 && db[1].abs() < 0.2, "{db:?}");
    }

    #[test]
    #[ignore = "Messung, siehe probe::block_load"]
    fn block_load() {
        probe::block_load(|sr| Box::new(Breath::new(sr)));
    }
}
