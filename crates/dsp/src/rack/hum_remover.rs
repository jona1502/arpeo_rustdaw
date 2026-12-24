//! Netzbrummen und seine Obertoene entfernen.
//!
//! Verfahren: Eine Reihe schmaler Bandsperren beim Grundton (50 oder 60 Hz, fein verstellbar)
//! und seinen Vielfachen. Jede Sperre zieht ein Bandpass Signal mit Verstaerkung 1 in der
//! Bandmitte ab. Der abgezogene Anteil bestimmt die Tiefe, ohne die Breite zu aendern.
//!
//! Alle Sperren sind gleich viele Hertz breit (Grundton durch Guete). So bleiben auch bei
//! vielen Obertoenen die Bereiche dazwischen stehen. Die hohen Sperren brauchen dafuer eine
//! Guete weit ueber der Grenze von [`crate::biquad::Biquad`], deshalb steht hier ein eigenes
//! Zustandsfilter mit doppelter Genauigkeit, dessen Koeffizienten sich beide Kanaele teilen.
//!
//! Je hoeher die Guete, desto laenger schwingt eine Sperre ein und nach (bei 50 Hz und Guete 25
//! etwa 0,16 s Zeitkonstante). Sie laesst mehr vom Bass stehen und folgt schwankendem Netz
//! schlechter. Beim Drehen bleibt der Ausgang trotzdem in der Naehe des Brummens am Eingang.

use super::{Param, RackEffect, Unit};
use crate::effect::Effect;
use crate::sanitize::sanitize;
use crate::smooth::{Ramp, ramp_len};
use std::f64::consts::PI;

/// Groesste Zahl der Obertoene.
const MAX_HARMONICS: f32 = 15.0;

/// Regler, die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 5] = [
    Param::choice("Netz", &["50 Hz", "60 Hz"], 0),
    Param::linear("Fein", (-3.0, 3.0), 0.0, Unit::Hz),
    Param::linear("Obertöne", (0.0, MAX_HARMONICS), 7.0, Unit::None),
    Param::linear("Tiefe", (0.0, 60.0), 40.0, Unit::Db),
    Param::log("Güte", (5.0, 60.0), 25.0, Unit::None),
];

const GLIDE_SECS: f32 = 0.03;
/// So viele Samples gelten Koeffizienten, waehrend Frequenz oder Guete gleiten.
const UPDATE_EVERY: u32 = 4;
const INPUT_LIMIT: f32 = 1_000.0;

/// Eine Bandsperre fuer beide Kanaele.
#[derive(Clone, Copy)]
struct Notch {
    a1: f64,
    a2: f64,
    a3: f64,
    /// Pegel vor dem Filter, damit die Bandmitte Verstaerkung 1 hat. Steht er davor, haben die
    /// Zustaende die Groesse des Brummens, und eine neue Guete aendert daran nichts.
    k: f64,
    freq: f64,
    state: [[f64; 2]; 2],
    /// Abgezogener Anteil, 0 aus bis fast 1.
    depth: Ramp,
}

impl Notch {
    fn tune(&mut self, freq: f64, width: f64, sr: f64) {
        let freq = freq.clamp(1.0, sr * 0.45);
        // Was auf der alten Frequenz schwingt, passt zur neuen nicht mehr und wuerde sich zum
        // Brummen addieren. Es klingt ab, je weiter die Sperre gegen ihre Breite wandert.
        let keep = (-(freq - self.freq).abs() / width).exp();
        for v in self.state.iter_mut().flatten() {
            *v *= keep;
        }
        self.freq = freq;
        let g = (PI * freq / sr).tan();
        self.k = width / freq;
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    fn tick(&mut self, samples: &mut [f64; 2]) {
        let depth = f64::from(self.depth.tick());
        for (x, s) in samples.iter_mut().zip(&mut self.state) {
            let v3 = self.k * *x - s[1];
            let band = self.a1 * s[0] + self.a2 * v3;
            let low = s[1] + self.a2 * s[0] + self.a3 * v3;
            *s = [2.0 * band - s[0], 2.0 * low - s[1]].map(|v| {
                // Winzige Werte auf 0, damit nichts denormal ausklingt.
                if v.abs() < 1e-30 { 0.0 } else { v }
            });
            *x -= depth * band;
        }
    }
}

/// Brummfilter.
pub struct HumRemover {
    values: [f32; PARAMS.len()],
    sample_rate: f32,
    primed: bool,
    base: Ramp,
    width: Ramp,
    until_update: u32,
    notches: [Notch; MAX_HARMONICS as usize + 1],
}

impl HumRemover {
    /// Baut den Effekt mit den Vorgaben der Tabelle.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let ramp = Ramp::new(0.0, ramp_len(GLIDE_SECS, sample_rate));
        let notch = Notch {
            a1: 1.0,
            a2: 0.0,
            a3: 0.0,
            k: 1.0,
            freq: 0.0,
            state: [[0.0; 2]; 2],
            depth: ramp,
        };
        let mut fx = Self {
            values: PARAMS.map(|p| p.default),
            sample_rate: sample_rate.max(1_000.0),
            primed: false,
            base: ramp,
            width: ramp,
            until_update: 0,
            notches: [notch; MAX_HARMONICS as usize + 1],
        };
        fx.apply();
        fx
    }

    fn apply(&mut self) {
        let [mains, fine, harmonics, depth, q] = self.values;
        let base = if mains > 0.5 { 60.0 } else { 50.0 } + fine;
        self.base.set_target(base);
        self.width.set_target(base / q);
        let depth = 1.0 - 10.0f32.powf(-depth / 20.0);
        for (i, n) in self.notches.iter_mut().enumerate() {
            let on = i as f32 <= harmonics.round();
            n.depth.set_target(if on { depth } else { 0.0 });
        }
        if !self.primed {
            self.snap();
        }
    }

    fn tune(&mut self) {
        let (base, width) = (f64::from(self.base.get()), f64::from(self.width.get()));
        let sr = f64::from(self.sample_rate);
        for (i, n) in self.notches.iter_mut().enumerate() {
            n.tune(base * (i as f64 + 1.0), width, sr);
        }
    }

    fn snap(&mut self) {
        self.base.snap();
        self.width.snap();
        self.notches.iter_mut().for_each(|n| n.depth.snap());
        self.until_update = 0;
        self.tune();
    }
}

impl Effect for HumRemover {
    fn reset(&mut self) {
        self.primed = false;
        self.snap();
        for n in &mut self.notches {
            n.state = [[0.0; 2]; 2];
        }
    }

    fn set_sample_rate(&mut self, sr: f32) {
        if sr.is_finite() && sr >= 1_000.0 {
            let values = self.values;
            *self = Self::new(sr);
            self.values = values;
            self.apply();
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if !(self.base.is_settled() && self.width.is_settled()) || self.until_update > 0 {
                self.base.tick();
                self.width.tick();
                // Zaehlt auch nach dem letzten Schritt zu Ende, damit das Ziel genau gilt.
                if self.until_update == 0 {
                    self.until_update = UPDATE_EVERY;
                } else {
                    self.until_update -= 1;
                    if self.until_update == 0 {
                        self.tune();
                    }
                }
            }
            let mut v = [*l, *r].map(|x| f64::from(sanitize(x).clamp(-INPUT_LIMIT, INPUT_LIMIT)));
            for n in &mut self.notches {
                n.tick(&mut v);
            }
            *l = sanitize(v[0] as f32);
            *r = sanitize(v[1] as f32);
        }
    }
}

impl RackEffect for HumRemover {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        if let (Some(p), Some(slot)) = (PARAMS.get(index), self.values.get_mut(index))
            && let Some(value) = p.accept(value)
        {
            *slot = value;
            self.apply();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, max_step, noise, power_at, rms, run_with_change, sine, to_db};

    fn build(values: [f32; PARAMS.len()]) -> HumRemover {
        let mut fx = HumRemover::new(SR);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    const DEFAULT: [f32; PARAMS.len()] = [0.0, 0.0, 7.0, 40.0, 25.0];

    /// Verstaerkung in dB je Ton, alle in einem Lauf. Gemessen in den 0,2 s nach 1,3 s
    /// Einschwingen, darin gehen Vielfache von 5 Hz auf.
    fn gains_db(values: [f32; PARAMS.len()], freqs: &[f32]) -> Vec<f32> {
        let mut input = vec![0.0; 72_000];
        for f in freqs {
            for (v, s) in input.iter_mut().zip(sine(*f, 72_000)) {
                *v += 0.1 * s;
            }
        }
        let (mut l, mut r) = (input.clone(), input.clone());
        build(values).process(&mut l, &mut r);
        let db =
            |f: &f32| to_db((power_at(&l[62_400..], *f) / power_at(&input[62_400..], *f)).sqrt());
        freqs.iter().map(db).collect()
    }

    fn gain_db(values: [f32; PARAMS.len()], freq: f32) -> f32 {
        gains_db(values, &[freq])[0]
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(HumRemover::new(sr)));
    }

    #[test]
    fn hum_and_its_harmonics_fall_by_the_chosen_depth() {
        let hum: Vec<f32> = (1..=8).map(|n| 50.0 * n as f32).collect();
        for (freq, gain) in hum.iter().zip(gains_db(DEFAULT, &hum)) {
            assert!((gain + 40.0).abs() < 1.0, "{freq}: {gain}");
        }
        let gain = gain_db([1.0, 0.0, 7.0, 20.0, 25.0], 120.0);
        assert!((gain + 20.0).abs() < 0.5, "{gain}");
    }

    #[test]
    fn tones_between_the_harmonics_and_above_stay() {
        let tones = [40.0, 75.0, 110.0, 440.0, 450.0, 1_000.0];
        for (freq, gain) in tones.iter().zip(gains_db(DEFAULT, &tones)) {
            assert!(gain.abs() < 0.3, "{freq}: {gain}");
        }
    }

    #[test]
    fn the_number_of_harmonics_limits_the_range() {
        let values = [0.0, 0.0, 2.0, 40.0, 25.0];
        let gains = gains_db(values, &[150.0, 200.0]);
        assert!(gains[0] < -39.0 && gains[1].abs() < 0.2, "{gains:?}");
    }

    #[test]
    fn fine_tuning_follows_a_shifted_mains_frequency() {
        assert!(gain_db([1.0, 0.0, 7.0, 40.0, 25.0], 57.0) > -3.0);
        assert!(gain_db([1.0, -3.0, 7.0, 40.0, 25.0], 57.0) < -39.0);
    }

    #[test]
    fn a_higher_q_narrows_the_notch() {
        let wide = gain_db([0.0, 0.0, 0.0, 40.0, 5.0], 55.0);
        let narrow = gain_db([0.0, 0.0, 0.0, 40.0, 50.0], 55.0);
        assert!(wide < -2.0 && narrow > -0.2, "{wide} {narrow}");
    }

    #[test]
    fn zero_depth_changes_nothing() {
        let input = noise(9_600, 1);
        let (mut l, mut r) = (input.clone(), input.clone());
        build([0.0, 0.0, 15.0, 0.0, 25.0]).process(&mut l, &mut r);
        assert_eq!(l, input);
    }

    #[test]
    fn defaults_keep_the_level() {
        let input = noise(24_000, 2);
        let (mut l, mut r) = (input.clone(), input.clone());
        HumRemover::new(SR).process(&mut l, &mut r);
        assert!(to_db(rms(&l) / rms(&input)).abs() < 0.5);
    }

    #[test]
    fn changes_glide_and_arrive_at_the_new_frequency() {
        let input = sine(60.0, 48_000);
        let out = run_with_change(&mut build(DEFAULT), &input, 9_720, |fx| {
            fx.set_param(0, 1.0);
            fx.set_param(4, 10.0);
        });
        assert!(max_step(&out) < 0.02, "{}", max_step(&out));
        assert!(to_db(rms(&out[43_200..])) < -40.0);
    }

    #[test]
    fn turning_knobs_on_top_of_hum_never_gets_louder_than_the_hum() {
        // Brummen genau auf der Sperre, lange genug eingeschwungen.
        for (freq, knob, from, to) in [
            (50.0, 4, 60.0, 5.0),
            (400.0, 4, 60.0, 5.0),
            (50.0, 4, 5.0, 60.0),
            (50.0, 0, 0.0, 1.0),
            (60.0, 0, 1.0, 0.0),
            (100.0, 1, 0.0, 3.0),
            (100.0, 1, 0.0, -3.0),
        ] {
            let mut fx = build([if freq == 60.0 { 1.0 } else { 0.0 }, 0.0, 7.0, 40.0, 25.0]);
            fx.set_param(knob, from);
            let input: Vec<f32> = sine(freq, 60_000).iter().map(|v| v * 0.3).collect();
            let out = run_with_change(&mut fx, &input, 48_000, |fx| fx.set_param(knob, to));
            let peak = out[47_000..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(
                peak < 0.36,
                "{freq} Hz, Regler {knob} {from} auf {to}: {peak}"
            );
        }
    }

    #[test]
    fn every_knob_turns_both_ways_without_a_click() {
        crate::rack::imager::turn_every_knob(|| Box::new(HumRemover::new(SR)));
    }
}
