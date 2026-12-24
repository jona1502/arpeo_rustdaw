//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::super::multiband::probe::{
        assert_no_clicks, assert_no_latency, run, scaled, secs, tail_gain, tone,
    };
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise, rms, to_db};

    fn shaper(attack: f32, sustain: f32) -> TransientShaper {
        let mut t = TransientShaper::new(SR);
        t.set_param(ATTACK, attack);
        t.set_param(SUSTAIN, sustain);
        t
    }

    /// Vier Schlaege, je 0,25 s, mit 150 ms Abfallzeit und der Spitze `db`.
    fn hits(db: f32) -> Vec<f32> {
        let beat = secs(0.25);
        tone(200.0, db, beat * 4)
            .iter()
            .enumerate()
            .map(|(i, v)| v * (-((i % beat) as f32) / (0.05 * SR)).exp())
            .collect()
    }

    /// Aenderung der ersten 8 ms und des Rests ab 60 ms, gemessen am letzten Schlag.
    fn change(t: &mut TransientShaper, input: &[f32]) -> (f32, f32) {
        let out = run(t, input);
        let part = |from: f32, to: f32| {
            let r = secs(0.75 + from)..secs(0.75 + to);
            to_db(rms(&out[r.clone()]) / rms(&input[r]))
        };
        (part(0.0, 0.008), part(0.06, 0.2))
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(TransientShaper::new(sr)));
    }

    #[test]
    fn knobs_do_not_click_and_nothing_is_delayed() {
        assert_no_clicks(|| TransientShaper::new(SR));
        assert_no_latency(&mut TransientShaper::new(SR));
    }

    #[test]
    fn neutral_returns_the_input_bit_for_bit() {
        let input = noise(4_000, 5);
        assert_eq!(run(&mut shaper(0.0, 0.0), &input), input);
    }

    #[test]
    fn attack_moves_the_onset_and_leaves_the_tail() {
        for (amount, sign) in [(0.8, 1.0), (-0.8, -1.0)] {
            let (onset, tail) = change(&mut shaper(amount, 0.0), &hits(-20.0));
            assert!(onset * sign > 4.0, "{amount}: {onset}");
            assert!(tail.abs() < 1.0, "{amount}: {tail}");
        }
    }

    #[test]
    fn sustain_moves_the_tail_and_leaves_the_onset() {
        for (amount, sign) in [(0.8, 1.0), (-0.8, -1.0)] {
            let (onset, tail) = change(&mut shaper(0.0, amount), &hits(-20.0));
            assert!(tail * sign > 4.0, "{amount}: {tail}");
            assert!(onset.abs() < 1.5, "{amount}: {onset}");
        }
    }

    #[test]
    fn quiet_and_loud_hits_are_shaped_alike() {
        let (loud, _) = change(&mut shaper(0.5, 0.0), &hits(-16.0));
        let (quiet, _) = change(&mut shaper(0.5, 0.0), &hits(-40.0));
        assert!((loud - quiet).abs() < 0.3, "{loud} {quiet}");
    }

    #[test]
    fn a_steady_tone_is_left_alone() {
        for f in [60.0, 440.0, 5_000.0] {
            let input = tone(f, -12.0, secs(0.5));
            let db = tail_gain(&input, &run(&mut shaper(1.0, 1.0), &input));
            assert!(db.abs() < 0.3, "{f}: {db}");
        }
    }

    #[test]
    fn protection_stops_peaks_at_full_scale() {
        let peak = |protect| {
            let mut t = shaper(1.0, 1.0);
            t.set_param(PROTECT, protect);
            let out = run(&mut t, &hits(-3.0));
            out.iter().fold(0.0f32, |m, v| m.max(v.abs()))
        };
        assert!(peak(0.0) > 1.2, "{}", peak(0.0));
        assert!(peak(1.0) <= 0.967, "{}", peak(1.0));
    }

    #[test]
    fn mix_zero_is_dry_and_default_keeps_the_level() {
        let mut dry = shaper(1.0, 1.0);
        dry.set_param(MIX, 0.0);
        let input = hits(-12.0);
        assert_eq!(run(&mut dry, &input), input);
        let out = run(&mut TransientShaper::new(SR), &input);
        assert!(to_db(rms(&out) / rms(&input)).abs() < 3.0);
        let loud = scaled(&noise(secs(0.5), 3), -8.0);
        assert!(tail_gain(&loud, &run(&mut TransientShaper::new(SR), &loud)).abs() < 1.0);
    }
}
