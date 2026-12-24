//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::super::multiband::probe::{
        assert_no_clicks, assert_no_latency, run, scaled, secs, tail_gain, tone,
    };
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise};

    fn comp(amount: f32, gate: f32) -> VocalComp {
        let mut c = VocalComp::new(SR);
        c.set_param(AMOUNT, amount);
        c.set_param(GATE, gate);
        c
    }

    fn gain_for(amount: f32, db: f32) -> f32 {
        let input = tone(300.0, db, secs(1.2));
        tail_gain(&input, &run(&mut comp(amount, GATE_OFF_DB), &input))
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(VocalComp::new(sr)));
    }

    #[test]
    fn knobs_do_not_click_and_nothing_is_delayed() {
        assert_no_clicks(|| VocalComp::new(SR));
        assert_no_latency(&mut comp(0.0, GATE_OFF_DB));
    }

    #[test]
    fn neutral_returns_the_input_bit_for_bit() {
        let input = noise(4_000, 5);
        assert_eq!(run(&mut comp(0.0, GATE_OFF_DB), &input), input);
    }

    #[test]
    fn a_normal_voice_keeps_its_level_at_every_amount() {
        for amount in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let db = gain_for(amount, NOMINAL_DB);
            assert!(db.abs() < 0.7, "{amount}: {db}");
        }
    }

    #[test]
    fn more_amount_brings_quiet_and_loud_closer_together() {
        // Abstand am Ausgang zwischen einem Ton mit -6 dB und einem mit -30 dB.
        let spread = |amount| 24.0 + gain_for(amount, -6.0) - gain_for(amount, -30.0);
        let (none, some, full) = (spread(0.0), spread(0.4), spread(1.0));
        assert!((none - 24.0).abs() < 0.1, "{none}");
        assert!(some < 18.0 && some > full, "{some}");
        assert!(full < 7.0, "{full}");
    }

    #[test]
    fn the_gate_lowers_pauses_softly_and_spares_the_voice() {
        let hiss = scaled(&noise(secs(1.2), 9), -66.0);
        let open = tail_gain(&hiss, &run(&mut comp(0.4, GATE_OFF_DB), &hiss));
        let gated = tail_gain(&hiss, &run(&mut comp(0.4, -50.0), &hiss));
        assert!(gated < open - 12.0 && gated > open - 19.0, "{open} {gated}");
        let voice = tone(300.0, -14.0, secs(1.2));
        assert!(tail_gain(&voice, &run(&mut comp(0.4, -50.0), &voice)).abs() < 0.7);
    }

    #[test]
    fn a_loud_start_stays_below_full_scale() {
        let mut c = comp(1.0, GATE_OFF_DB);
        run(&mut c, &tone(300.0, -40.0, secs(0.5)));
        let out = run(&mut c, &tone(1_000.0, -0.5, secs(0.1)));
        assert!(out.iter().all(|v| v.abs() <= 0.967));
    }
}
