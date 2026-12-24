//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::super::multiband::probe::{
        assert_no_clicks, assert_no_latency, run, scaled, secs, tail_gain, tone,
    };
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, max_step, noise, rms, to_db};

    /// Ton mit dem Effektivwert `db`.
    fn voice(db: f32, seconds: f32) -> Vec<f32> {
        tone(300.0, db + 3.01, secs(seconds))
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(Rider::new(sr)));
    }

    #[test]
    fn knobs_do_not_click_and_nothing_is_delayed() {
        assert_no_clicks(|| Rider::new(SR));
        assert_no_latency(&mut Rider::new(SR));
    }

    #[test]
    fn quiet_and_loud_voices_reach_the_target() {
        for db in [-25.0, -20.0, -15.0] {
            let out = run(&mut Rider::new(SR), &voice(db, 4.0));
            let level = to_db(rms(&out[secs(3.0)..]));
            assert!((level + 20.0).abs() < 0.3, "{db}: {level}");
        }
    }

    #[test]
    fn the_ride_stays_inside_its_range() {
        for (db, range) in [(-36.0, 6.0), (-4.0, -6.0)] {
            let input = voice(db, 4.0);
            let got = tail_gain(&input, &run(&mut Rider::new(SR), &input));
            assert!((got - range).abs() < 0.2, "{db}: {got}");
        }
        let mut still = Rider::new(SR);
        still.set_param(UP, 0.0);
        still.set_param(DOWN, 0.0);
        let input = voice(-30.0, 0.5);
        assert_eq!(run(&mut still, &input), input);
    }

    #[test]
    fn silence_and_room_are_not_raised() {
        let mut rider = Rider::new(SR);
        let hiss = scaled(&noise(secs(2.0), 9), -56.0);
        assert!(tail_gain(&hiss, &run(&mut rider, &hiss)).abs() < 0.01);
        // Nach einer angehobenen Stimme geht die Anhebung in der Pause zurueck.
        let quiet = voice(-26.0, 3.0);
        assert!(tail_gain(&quiet, &run(&mut rider, &quiet)) > 5.0);
        let hiss = scaled(&noise(secs(4.0), 9), -56.0);
        assert!(tail_gain(&hiss, &run(&mut rider, &hiss)) < 0.2);
    }

    #[test]
    fn a_fading_tail_does_not_pull_the_fader_up() {
        let mut rider = Rider::new(SR);
        run(&mut rider, &voice(-20.0, 1.0));
        // Ausklang mit 60 dB je Sekunde, bis er unter der Ruhe liegt.
        let tail: Vec<f32> = voice(-20.0, 0.5)
            .iter()
            .enumerate()
            .map(|(i, v)| v * db_gain(-60.0 * i as f32 / SR))
            .collect();
        let out = run(&mut rider, &tail);
        let end = secs(0.45);
        let db = to_db(rms(&out[end..]) / rms(&tail[end..]));
        assert!(db < 2.5, "{db}");
    }

    #[test]
    fn a_higher_speed_arrives_earlier_and_the_ride_is_smooth() {
        let at = |speed| {
            let mut rider = Rider::new(SR);
            rider.set_param(SPEED, speed);
            let input = voice(-26.0, 0.4);
            let out = run(&mut rider, &input);
            assert!(max_step(&out) < max_step(&input) * 2.05);
            tail_gain(&input, &out)
        };
        assert!(at(4.0) > at(0.5) + 2.0);
    }

    #[test]
    fn raised_peaks_stay_below_full_scale() {
        let mut rider = Rider::new(SR);
        run(&mut rider, &voice(-30.0, 3.0));
        let out = run(&mut rider, &tone(300.0, -0.5, secs(0.2)));
        assert!(out.iter().all(|v| v.abs() <= 0.967));
    }
}
