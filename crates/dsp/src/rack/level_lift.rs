//! Hebt Leises an und senkt Lautes, mit je einem Regler.
//!
//! Aus dem Spitzenpegel des lauteren Kanals liest eine feste Kennlinie zwei Anteile: Leise waechst
//! unter -20 dB sanft bis zum eingestellten Wert, Laut nimmt ueber -24 dB so viel weg, dass bei
//! 0 dB der eingestellte Wert erreicht ist. Die Kennlinie steigt ueberall an, leise Stellen werden
//! also nie lauter als laute. Zwischen -65 und -85 dB blendet die Anhebung aus, damit Stille
//! still bleibt.
//!
//! Nach unten folgt die Verstaerkung in 3 ms, nach oben in 150 ms. Setzt ein lauter Ton in eine
//! angehobene Stelle ein, haelt ein Schutz die Spitze unter 0 dB. Die Latenz ist 0.

use super::util::{
    Guard, Knobs, Peak, Steps, aim, compress_db, db_gain, follow, level_db, linked_peak,
    smoothstep, valid_rate,
};
use super::{Param, RackEffect, Unit};
use crate::effect::Effect;
use crate::sanitize::sanitize;
use crate::smooth::{Ramp, coef};

const QUIET: usize = 0;
const LOUD: usize = 1;
const OUTPUT: usize = 2;

/// Unter diesem Pegel beginnt die Anhebung.
const LIFT_BELOW_DB: f32 = -20.0;
/// Weg bis zur vollen Anhebung, mindestens und je dB Anhebung. Mit 1,6 bleibt die Steigung der
/// Kennlinie ueber 0, denn der Uebergang ist hoechstens 1,5 mal so steil wie im Mittel.
const LIFT_SPAN_DB: f32 = 20.0;
const LIFT_SPAN_PER_DB: f32 = 1.6;
/// Hier ist die Anhebung ganz ausgeblendet, 20 dB darueber noch voll da.
const SILENCE_DB: f32 = -85.0;
const SILENCE_SPAN_DB: f32 = 20.0;
/// Ab diesem Pegel wird gesenkt, mit weichem Knie.
const LOUD_ABOVE_DB: f32 = -24.0;
const KNEE_DB: f32 = 8.0;
const FALL_SECS: f32 = 0.003;
const RISE_SECS: f32 = 0.15;

/// Regler von [`LevelLift`].
pub const PARAMS: [Param; 3] = [
    Param::linear("Leise", (0.0, 20.0), 6.0, Unit::Db),
    Param::linear("Laut", (0.0, 20.0), 5.0, Unit::Db),
    Param::linear("Output", (-12.0, 12.0), 0.0, Unit::Db),
];

/// Hebt leise Signale an und senkt laute.
pub struct LevelLift {
    sr: f32,
    steps: Steps,
    knobs: Knobs<3>,
    level: Peak,
    env: f32,
    gain_db: f32,
    gain: Ramp,
    guard: Guard,
    output: Ramp,
}

/// Verstaerkung in dB fuer einen Pegel in dB.
fn curve(level: f32, quiet: f32, loud: f32) -> f32 {
    let span = LIFT_SPAN_DB.max(quiet * LIFT_SPAN_PER_DB);
    let lift = quiet
        * smoothstep((LIFT_BELOW_DB - level) / span)
        * smoothstep((level - SILENCE_DB) / SILENCE_SPAN_DB);
    // Verhaeltnis, das bei 0 dB genau `loud` ergibt.
    let ratio = 1.0 / (1.0 + loud.max(0.0) / LOUD_ABOVE_DB).max(0.05);
    lift + compress_db(level - LOUD_ABOVE_DB, ratio, KNEE_DB)
}

impl LevelLift {
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_rate(sample_rate).unwrap_or(48_000.0);
        let steps = Steps::new(sr);
        Self {
            sr,
            steps,
            knobs: Knobs::new(&PARAMS, steps.rate(sr)),
            level: Peak::new(0.01, 0.02, sr),
            env: 0.0,
            gain_db: 0.0,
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
        let level = level_db(self.env);
        let want = curve(level, self.knobs.get(QUIET), self.knobs.get(LOUD));
        let (fall, rise) = (coef(FALL_SECS, rate), coef(RISE_SECS, rate));
        follow(&mut self.gain_db, want, fall, rise);
        aim(&mut self.gain, db_gain(self.gain_db), jump);
        aim(&mut self.output, db_gain(self.knobs.get(OUTPUT)), jump);
    }
}

impl Effect for LevelLift {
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
            let peak = linked_peak(x, y);
            self.env = self.level.feed(peak);
            let gain = self.gain.tick();
            let gain = gain * self.guard.gain(peak, peak * gain) * self.output.tick();
            (*l, *r) = (sanitize(x * gain), sanitize(y * gain));
        }
    }
}

impl RackEffect for LevelLift {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.knobs.set(index, value);
    }

    fn reduction_db(&self) -> Option<f32> {
        Some((-self.gain_db).max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::super::util::probe::{
        assert_no_clicks, assert_no_clicks_on, assert_no_latency, run, secs, tail_gain, tone,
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
        // So leise, dass die Anhebung arbeitet.
        assert_no_clicks_on(&tone(330.0, -45.0, secs(0.4)), || LevelLift::new(SR));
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
