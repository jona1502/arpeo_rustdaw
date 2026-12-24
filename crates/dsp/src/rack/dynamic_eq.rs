//! Equalizer mit vier Glocken, die auf den Pegel in ihrem Bereich reagieren.
//!
//! Jedes Band misst mit einem Bandpass, wie laut es um seine Frequenz ist. Ueber der Schwelle
//! kommt zum festen Gain ein beweglicher Anteil hinzu, der sich dem Bereich weich naehert:
//! negativ senkt laute Stellen, positiv hebt sie weiter an.
//!
//! Die Glocke entsteht aus demselben Bandpass: `aus = ein + (g - 1) * band`. In der Mitte ist die
//! Verstaerkung genau `g`, weit daneben 1. Dadurch aendert sich im Lauf nur ein Faktor und kein
//! Filter, die Bewegung ist ohne neue Koeffizienten glatt, und bei 0 dB kommt der Eingang
//! unveraendert heraus. Eine Absenkung ist so schmaler als die gespiegelte Anhebung. Die Baender
//! liegen hintereinander, die Latenz ist 0.

use super::util::{
    Knobs, Steps, aim, db_gain, follow, level_db, linked_peak, smoothstep, valid_rate,
};
use super::{Param, RackEffect, Unit};
use crate::biquad::{Biquad, FilterKind};
use crate::effect::Effect;
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Ramp, coef};

const BANDS: usize = 4;
/// Regler je Band: Frequenz, Guete, Gain, Schwelle, Bereich.
const PER_BAND: usize = 5;
const ATTACK: usize = BANDS * PER_BAND;
const RELEASE: usize = ATTACK + 1;
const OUTPUT: usize = ATTACK + 2;
/// Abfallzeit der Detektoren in Sekunden.
const DETECTOR_SECS: f32 = 0.015;
/// So weit ueber der Schwelle ist der ganze Bereich erreicht, mindestens und je dB Bereich.
const SPAN_DB: f32 = 12.0;
const SPAN_PER_DB: f32 = 1.6;

const fn freq(name: &'static str, default: f32) -> Param {
    Param::log(name, (20.0, 20_000.0), default, Unit::Hz)
}

const fn quality(name: &'static str, default: f32) -> Param {
    Param::log(name, (0.3, 10.0), default, Unit::None)
}

const fn gain(name: &'static str) -> Param {
    Param::linear(name, (-18.0, 18.0), 0.0, Unit::Db)
}

const fn threshold(name: &'static str, default: f32) -> Param {
    Param::linear(name, (-60.0, 0.0), default, Unit::Db)
}

const fn range(name: &'static str, default: f32) -> Param {
    Param::linear(name, (-18.0, 18.0), default, Unit::Db)
}

/// Regler von [`DynamicEq`].
pub const PARAMS: [Param; 23] = [
    freq("1 Freq", 120.0),
    quality("1 Q", 1.0),
    gain("1 Gain"),
    threshold("1 Schwelle", -24.0),
    range("1 Bereich", -4.0),
    freq("2 Freq", 400.0),
    quality("2 Q", 1.4),
    gain("2 Gain"),
    threshold("2 Schwelle", -24.0),
    range("2 Bereich", -4.0),
    freq("3 Freq", 3_000.0),
    quality("3 Q", 1.6),
    gain("3 Gain"),
    threshold("3 Schwelle", -30.0),
    range("3 Bereich", -5.0),
    freq("4 Freq", 7_500.0),
    quality("4 Q", 1.4),
    gain("4 Gain"),
    threshold("4 Schwelle", -34.0),
    range("4 Bereich", -6.0),
    Param::log("Attack", (1.0, 200.0), 8.0, Unit::Ms),
    Param::log("Release", (20.0, 1_000.0), 150.0, Unit::Ms),
    Param::linear("Output", (-12.0, 12.0), 0.0, Unit::Db),
];

struct Band {
    /// Bandpass je Kanal, zugleich Detektor und Glocke.
    filters: [Biquad; 2],
    peak: f32,
    env: f32,
    /// Beweglicher Anteil in dB.
    dynamic: f32,
    /// Verstaerkung in der Mitte minus 1.
    boost: Ramp,
}

/// Dynamischer Equalizer mit vier Baendern.
pub struct DynamicEq {
    sr: f32,
    steps: Steps,
    knobs: Knobs<23>,
    bands: [Band; BANDS],
    output: Ramp,
}

impl DynamicEq {
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_rate(sample_rate).unwrap_or(48_000.0);
        let steps = Steps::new(sr);
        let filter = || Biquad::new(sr, FilterKind::BandPass, 1_000.0, 1.0, 0.0);
        Self {
            sr,
            steps,
            knobs: Knobs::new(&PARAMS, steps.rate(sr)),
            bands: std::array::from_fn(|_| Band {
                filters: [filter(), filter()],
                peak: 0.0,
                env: 0.0,
                dynamic: 0.0,
                boost: steps.ramp(0.0),
            }),
            output: steps.ramp(1.0),
        }
    }

    fn restart(&mut self, sr: f32) {
        let mut next = Self::new(sr);
        next.knobs.restart(&self.knobs);
        *self = next;
    }

    fn step(&mut self) {
        let (moved, jump) = self.knobs.advance();
        let knobs = &self.knobs;
        let rate = self.steps.rate(self.sr);
        let attack = coef(knobs.get(ATTACK) * 0.001, rate);
        let release = coef(knobs.get(RELEASE) * 0.001, rate);
        let decay = 1.0 - coef(DETECTOR_SECS, rate);
        for (i, band) in self.bands.iter_mut().enumerate() {
            let knob = |k: usize| knobs.get(i * PER_BAND + k);
            if moved {
                for f in &mut band.filters {
                    f.set_params(knob(0), knob(1), 0.0);
                    if jump {
                        f.snap();
                    }
                }
            }
            band.env = std::mem::take(&mut band.peak).max(flush_denormal(band.env * decay));
            let range = knob(4);
            let span = SPAN_DB.max(range.abs() * SPAN_PER_DB);
            let target = range * smoothstep((level_db(band.env) - knob(3)) / span);
            // Weiter weg von 0 heisst Attack, zurueck Release, egal in welche Richtung.
            if target.abs() > band.dynamic.abs() {
                follow(&mut band.dynamic, target, attack, attack);
            } else {
                follow(&mut band.dynamic, target, release, release);
            }
            aim(&mut band.boost, db_gain(knob(2) + band.dynamic) - 1.0, jump);
        }
        aim(&mut self.output, db_gain(knobs.get(OUTPUT)), jump);
    }
}

impl Effect for DynamicEq {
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
            let (mut x, mut y) = (sanitize(*l), sanitize(*r));
            for band in &mut self.bands {
                let [left, right] = &mut band.filters;
                let (bl, br) = (left.process_sample(x), right.process_sample(y));
                band.peak = band.peak.max(linked_peak(bl, br));
                let boost = band.boost.tick();
                x += bl * boost;
                y += br * boost;
            }
            let output = self.output.tick();
            (*l, *r) = (sanitize(x * output), sanitize(y * output));
        }
    }
}

impl RackEffect for DynamicEq {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.knobs.set(index, value);
    }

    fn reduction_db(&self) -> Option<f32> {
        let deepest = self.bands.iter().fold(0.0f32, |m, b| m.min(b.dynamic));
        Some(-deepest)
    }
}

#[cfg(test)]
mod tests {
    use super::super::util::probe::{
        assert_no_clicks, assert_no_latency, gain_at, run, scaled, secs, tail_gain, tone,
    };
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, gain_db_at, noise};

    /// Alle Bereiche auf 0, die Gains stehen schon dort.
    fn neutral() -> DynamicEq {
        let mut eq = DynamicEq::new(SR);
        for band in 0..BANDS {
            eq.set_param(band * PER_BAND + 4, 0.0);
        }
        eq
    }

    /// Nur Band 3 bei 3 kHz bewegt sich, Schwelle -30 dB.
    fn one_band(range: f32) -> DynamicEq {
        let mut eq = neutral();
        eq.set_param(2 * PER_BAND + 4, range);
        eq
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(DynamicEq::new(sr)));
    }

    #[test]
    fn knobs_do_not_click() {
        assert_no_clicks(|| DynamicEq::new(SR));
    }

    #[test]
    fn neutral_returns_the_input_bit_for_bit() {
        let input = noise(4_000, 5);
        assert_eq!(run(&mut neutral(), &input), input);
        assert_no_latency(&mut neutral());
    }

    #[test]
    fn static_gain_is_exact_in_the_middle_and_gone_far_away() {
        for db in [12.0, -12.0] {
            let build = || {
                let mut eq = neutral();
                eq.set_param(2 * PER_BAND + 2, db);
                eq
            };
            assert!((gain_db_at(&mut build(), 3_000.0) - db).abs() < 0.2);
            assert!(gain_db_at(&mut build(), 150.0).abs() < 0.3);
        }
    }

    #[test]
    fn loud_tones_move_the_band_and_quiet_ones_do_not() {
        for range in [-10.0, 10.0] {
            let quiet = tone(3_000.0, -36.0, secs(0.6));
            let loud = tone(3_000.0, -8.0, secs(0.6));
            let q = tail_gain(&quiet, &run(&mut one_band(range), &quiet));
            let l = tail_gain(&loud, &run(&mut one_band(range), &loud));
            assert!(q.abs() < 0.1, "{range}: {q}");
            assert!((l - range).abs() < 0.3, "{range}: {l}");
        }
    }

    #[test]
    fn a_loud_neighbour_outside_the_band_is_ignored() {
        let n = secs(0.6);
        let input: Vec<f32> = tone(100.0, -6.0, n)
            .iter()
            .zip(tone(3_000.0, -40.0, n))
            .map(|(a, b)| a + b)
            .collect();
        let db = gain_at(&input, &run(&mut one_band(-12.0), &input), 3_000.0);
        assert!(db.abs() < 1.0, "{db}");
    }

    #[test]
    fn attack_and_release_set_the_pace() {
        let start = |ms| {
            let mut eq = one_band(-12.0);
            eq.set_param(ATTACK, ms);
            let input = tone(3_000.0, -6.0, secs(0.02));
            tail_gain(&input, &run(&mut eq, &input))
        };
        assert!(start(1.0) < -9.0 && start(200.0) > -2.5);
        let after = |ms| {
            let mut eq = one_band(-12.0);
            eq.set_param(RELEASE, ms);
            run(&mut eq, &tone(3_000.0, -6.0, secs(0.4)));
            let quiet = tone(3_000.0, -50.0, secs(0.2));
            tail_gain(&quiet, &run(&mut eq, &quiet))
        };
        assert!(after(20.0) > -0.5 && after(1_000.0) < -7.0);
    }

    #[test]
    fn default_keeps_the_level() {
        let input = scaled(&noise(secs(0.6), 3), -8.0);
        let db = tail_gain(&input, &run(&mut DynamicEq::new(SR), &input));
        assert!(db.abs() < 3.0, "{db}");
    }
}
