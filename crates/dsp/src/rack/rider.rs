//! Haelt eine Stimme auf gleichem Pegel, wie eine Hand am Fader.
//!
//! Ein Hochpass nimmt Trittschall aus der Messung, dann misst ein Mittelwert ueber 50 ms, ob
//! gerade jemand singt oder spricht. Nur solche Stellen gehen in den langen Mittelwert ein, der
//! die Fahrt bestimmt: sie zaehlen, wenn sie ueber dem Regler Ruhe liegen und hoechstens 15 dB
//! unter dem lauten Teil der letzten Sekunden. Der Abstand zum Ziel ist die gewuenschte
//! Verstaerkung, begrenzt durch die Regler Hoch und Runter, und wird langsam angefahren.
//!
//! In Pausen bleibt der Fader kurz stehen und nimmt dann eine Anhebung zurueck, damit Atem und
//! Rauschen nicht hochgezogen werden. Ein Schutz haelt angehobene Spitzen unter 0 dB. Die Latenz
//! ist 0, die Fahrt folgt also und sieht nicht voraus.

use super::util::{Guard, Knobs, Steps, aim, db_gain, follow, linked_peak, valid_rate};
use super::{Param, RackEffect, Unit};
use crate::biquad::{Biquad, FilterKind};
use crate::effect::Effect;
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Ramp, coef, ramp_len};

const TARGET: usize = 0;
const UP: usize = 1;
const DOWN: usize = 2;
const SPEED: usize = 3;
const SILENCE: usize = 4;
const OUTPUT: usize = 5;

/// Hochpass der Messung in Hz.
const KEY_HZ: f32 = 90.0;
/// Fenster fuer die Frage, ob Stimme da ist, und fuer den Pegel der Fahrt.
const SHORT_SECS: f32 = 0.05;
const LONG_SECS: f32 = 0.3;
/// Fahrt nach unten und nach oben bei Tempo 1.
const FALL_SECS: f32 = 0.15;
const RISE_SECS: f32 = 0.35;
/// So lange steht der Fader in einer Pause still, dann geht eine Anhebung zurueck.
const HOLD_SECS: f32 = 0.4;
const RETURN_SECS: f32 = 0.5;
/// Stellen, die so weit unter dem lauten Teil liegen, sind Ausklang oder Raum.
const RELATIVE_DB: f32 = 15.0;
/// So schnell darf der laute Teil steigen, in dB je Sekunde. Ein kurzer Knall hebt ihn kaum.
const LOUDER_DB: f32 = 60.0;
/// So weit ueber dem Punkt, an dem der Regler Runter ausgereizt ist, zaehlt ein Pegel noch.
const EXCESS_DB: f32 = 3.0;
/// So schnell vergisst die Messung den lauten Teil, in dB je Sekunde.
const FORGET_DB: f32 = 6.0;

/// Regler von [`Rider`].
pub const PARAMS: [Param; 6] = [
    Param::linear("Ziel", (-40.0, -6.0), -20.0, Unit::Db),
    Param::linear("Hoch", (0.0, 12.0), 6.0, Unit::Db),
    Param::linear("Runter", (0.0, 12.0), 6.0, Unit::Db),
    Param::log("Tempo", (0.25, 4.0), 1.0, Unit::None),
    Param::linear("Ruhe", (-70.0, -30.0), -50.0, Unit::Db),
    Param::linear("Output", (-12.0, 12.0), 0.0, Unit::Db),
];

/// Pegelfahrt fuer Stimmen.
pub struct Rider {
    sr: f32,
    steps: Steps,
    knobs: Knobs<6>,
    key: [Biquad; 2],
    /// Quadratsumme seit dem letzten Schritt und Zahl der Samples.
    sum: f32,
    count: u32,
    short: f32,
    /// Langer Mittelwert, `None` bis zur ersten Stimme.
    long: Option<f32>,
    /// Lauter Teil der letzten Sekunden in dB.
    loud_db: f32,
    pause: u32,
    /// Stellung des Faders in dB.
    ride: f32,
    gain: Ramp,
    guard: Guard,
    output: Ramp,
}

/// Effektivwert in dB aus einem mittleren Quadrat.
fn power_db(power: f32) -> f32 {
    10.0 * power.max(1e-12).log10()
}

impl Rider {
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_rate(sample_rate).unwrap_or(48_000.0);
        let steps = Steps::new(sr);
        let key = || Biquad::new(sr, FilterKind::HighPass, KEY_HZ, 0.7, 0.0);
        Self {
            sr,
            steps,
            knobs: Knobs::new(&PARAMS, steps.rate(sr)),
            key: [key(), key()],
            sum: 0.0,
            count: 0,
            short: 0.0,
            long: None,
            loud_db: -120.0,
            pause: 0,
            ride: 0.0,
            gain: steps.ramp(1.0),
            guard: Guard::new(sr),
            output: steps.ramp(1.0),
        }
    }

    fn restart(&mut self, sr: f32) {
        let mut next = Self::new(sr);
        next.knobs.restart(&self.knobs);
        *self = next;
    }

    fn step(&mut self) {
        let (_, jump) = self.knobs.advance();
        let rate = self.steps.rate(self.sr);
        let speed = self.knobs.get(SPEED).max(0.1);
        let power = std::mem::take(&mut self.sum) / std::mem::take(&mut self.count).max(1) as f32;
        // Lauter aendert die Fahrt nicht mehr, wuerde sie nach einem Knall aber lange festhalten.
        let most = self.knobs.get(TARGET) + self.knobs.get(DOWN) + EXCESS_DB;
        let power = power.min(db_gain(2.0 * most));
        self.short = flush_denormal(self.short + coef(SHORT_SECS, rate) * (power - self.short));
        let short_db = power_db(self.short);
        let louder = match self.long {
            Some(_) => short_db.min(self.loud_db + LOUDER_DB / rate),
            None => short_db,
        };
        self.loud_db = louder.max(self.loud_db - FORGET_DB / rate);

        let voice = short_db > self.knobs.get(SILENCE) && short_db > self.loud_db - RELATIVE_DB;
        if voice {
            self.pause = 0;
            // Der erste Ton startet am Ziel, die Fahrt beginnt also bei 0 dB.
            let start = db_gain(2.0 * self.knobs.get(TARGET));
            let long = self.long.unwrap_or(start);
            let long = long + coef(LONG_SECS / speed, rate) * (power - long);
            self.long = Some(long);
            let want = (self.knobs.get(TARGET) - power_db(long))
                .clamp(-self.knobs.get(DOWN), self.knobs.get(UP));
            let (fall, rise) = (coef(FALL_SECS / speed, rate), coef(RISE_SECS / speed, rate));
            follow(&mut self.ride, want, fall, rise);
        } else {
            self.pause = self.pause.saturating_add(1);
            if self.pause > ramp_len(HOLD_SECS, rate) {
                let back = self.ride.min(0.0);
                follow(&mut self.ride, back, coef(RETURN_SECS, rate), 0.0);
            }
        }
        aim(&mut self.gain, db_gain(self.ride), jump);
        aim(&mut self.output, db_gain(self.knobs.get(OUTPUT)), jump);
    }
}

impl Effect for Rider {
    fn reset(&mut self) {
        self.restart(self.sr);
    }

    fn set_sample_rate(&mut self, sr: f32) {
        if let Some(sr) = valid_rate(sr) {
            self.restart(sr);
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            if self.steps.tick() {
                self.step();
            }
            let (x, y) = (sanitize(*l), sanitize(*r));
            let [key_l, key_r] = &mut self.key;
            let key = linked_peak(key_l.process_sample(x), key_r.process_sample(y));
            self.sum += key * key;
            self.count = self.count.saturating_add(1);
            let gain = self.gain.tick();
            let peak = linked_peak(x, y);
            let gain = gain * self.guard.gain(peak, peak * gain) * self.output.tick();
            (*l, *r) = (sanitize(x * gain), sanitize(y * gain));
        }
    }
}

impl RackEffect for Rider {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.knobs.set(index, value);
    }

    fn reduction_db(&self) -> Option<f32> {
        Some((-self.ride).max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::super::util::probe::{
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
    fn a_short_bang_does_not_hold_the_fader_down() {
        for db in [0.0, 20.0, 60.0] {
            let mut rider = Rider::new(SR);
            let quiet = voice(-24.0, 2.0);
            run(&mut rider, &quiet);
            run(&mut rider, &tone(300.0, db, secs(0.01)));
            let after = voice(-24.0, 1.5);
            let out = run(&mut rider, &after);
            let got = tail_gain(&after, &out);
            assert!((got - 4.0).abs() < 0.5, "{db}: {got}");
        }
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
