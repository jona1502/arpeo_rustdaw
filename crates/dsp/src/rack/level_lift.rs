//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::super::multiband::probe::{
        assert_no_clicks, assert_no_latency, run, secs, tail_gain, tone,
    };
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise};

    fn gain_for(quiet: f32, loud: f32, db: f32) -> f32 {
        let mut fx = LevelLift::new(SR);
        fx.set_param(QUIET, quiet);
        fx.set_param(LOUD, loud);
        let input = tone(400.0, db, secs(1.0));
        tail_gain(&input, &run(&mut fx, &input))
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(LevelLift::new(sr)));
    }

    #[test]
    fn knobs_do_not_click_and_nothing_is_delayed() {
        assert_no_clicks(|| LevelLift::new(SR));
        assert_no_latency(&mut LevelLift::new(SR));
    }

    #[test]
    fn neutral_returns_the_input_bit_for_bit() {
        let mut fx = LevelLift::new(SR);
        fx.set_param(QUIET, 0.0);
        fx.set_param(LOUD, 0.0);
        let input = noise(4_000, 5);
        assert_eq!(run(&mut fx, &input), input);
    }

    #[test]
    fn quiet_lifts_only_quiet_and_loud_lowers_only_loud() {
        assert!((gain_for(12.0, 0.0, -45.0) - 12.0).abs() < 0.3);
        assert!(gain_for(12.0, 0.0, -10.0).abs() < 0.1);
        assert!((gain_for(0.0, 12.0, 0.0) + 12.0).abs() < 0.3);
        assert!((gain_for(0.0, 12.0, -12.0) + 6.0).abs() < 0.3);
        assert!(gain_for(0.0, 12.0, -40.0).abs() < 0.1);
    }

    #[test]
    fn silence_is_not_lifted() {
        assert!(gain_for(20.0, 0.0, -90.0).abs() < 0.1);
    }

    #[test]
    fn louder_input_never_comes_out_quieter() {
        for quiet in [0.0, 6.0, 12.0, 20.0] {
            for loud in [0.0, 5.0, 12.0, 20.0] {
                let mut last = f32::MIN;
                for i in 0..=1_000 {
                    let level = -100.0 + i as f32 * 0.1;
                    let out = level + curve(level, quiet, loud);
                    assert!(out > last, "{quiet} {loud} {level}");
                    last = out;
                }
            }
        }
    }

    #[test]
    fn a_loud_start_after_a_lifted_passage_stays_below_full_scale() {
        let mut fx = LevelLift::new(SR);
        fx.set_param(QUIET, 20.0);
        fx.set_param(LOUD, 0.0);
        run(&mut fx, &tone(400.0, -55.0, secs(1.0)));
        let out = run(&mut fx, &tone(1_000.0, -0.5, secs(0.1)));
        assert!(out.iter().all(|v| v.abs() <= 0.967));
    }

    #[test]
    fn default_keeps_a_normal_level() {
        for db in [-24.0, -18.0, -12.0] {
            let gain = gain_for(PARAMS[QUIET].default, PARAMS[LOUD].default, db);
            assert!(gain.abs() < 3.0, "{db}: {gain}");
        }
    }
}
