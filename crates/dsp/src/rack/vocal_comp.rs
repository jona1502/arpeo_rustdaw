//! Kompressor fuer Stimmen mit einem Hauptregler.
//!
//! Kette: ein sanftes Gate (`Gate` als Expander mit hoechstens 18 dB Tiefe), dann der vorhandene
//! `Compressor` mit Effektivwert, Hochpass im Detektor und selbsttaetiger Rueckstellung. Der
//! Regler Staerke stellt Schwelle, Verhaeltnis und Ausgleich gemeinsam. Der Ausgleich ist genau
//! die Absenkung, die eine Stimme mit ueblichem Pegel (Spitzen um -14 dB) bekommt: sie bleibt gleich
//! laut, leisere Stellen kommen nach vorn und lautere treten zurueck.
//!
//! In den ersten Millisekunden eines lauten Einsatzes wirkt der Ausgleich schon, die Absenkung
//! noch nicht. Ein Schutz haelt die Spitzen dort unter 0 dB. Die Latenz ist 0.

use super::util::{Guard, Knobs, Steps, aim, compress_db, db_gain, linked_peak, valid_rate};
use super::{Param, RackEffect, Unit};
use crate::compressor::{Compressor, DetectorMode};
use crate::effect::Effect;
use crate::gate::Gate;
use crate::sanitize::sanitize;
use crate::smooth::Ramp;
use std::slice::from_mut;

const AMOUNT: usize = 0;
const GATE: usize = 1;
const OUTPUT: usize = 2;

/// Pegel einer ueblichen Stimme, dort gleicht der Ausgleich genau aus.
const NOMINAL_DB: f32 = -14.0;
const KNEE_DB: f32 = 10.0;
/// Schwelle bei Staerke 0 und 1.
const THRESHOLD_DB: (f32, f32) = (-14.0, -40.0);
/// Verhaeltnis bei Staerke 1.
const MAX_RATIO: f32 = 6.0;
/// Tiefe des Gates in dB.
const GATE_RANGE_DB: f32 = 18.0;
/// Ganz links ist das Gate aus.
const GATE_OFF_DB: f32 = -80.0;

/// Regler von [`VocalComp`].
pub const PARAMS: [Param; 3] = [
    Param::percent("Stärke", 0.4),
    Param::linear("Gate", (GATE_OFF_DB, -20.0), -55.0, Unit::Db),
    Param::linear("Output", (-12.0, 12.0), 0.0, Unit::Db),
];

/// Stimm Kompressor mit einem Hauptregler.
pub struct VocalComp {
    sr: f32,
    steps: Steps,
    knobs: Knobs<3>,
    gate: Gate,
    comp: Compressor,
    guard: Guard,
    output: Ramp,
}

impl VocalComp {
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_rate(sample_rate).unwrap_or(48_000.0);
        let steps = Steps::new(sr);
        let mut gate = Gate::new(sr);
        gate.set_ratio(2.0);
        gate.set_attack_ms(4.0);
        gate.set_hold_ms(80.0);
        gate.set_release_ms(800.0);
        gate.set_hysteresis_db(4.0);
        gate.set_sidechain_hpf_hz(90.0);
        let mut comp = Compressor::new(sr);
        comp.set_detector(DetectorMode::Rms);
        comp.set_knee_db(KNEE_DB);
        comp.set_attack_ms(3.0);
        comp.set_release_ms(120.0);
        comp.set_auto_release(true);
        comp.set_sidechain_hpf_hz(90.0);
        Self {
            sr,
            steps,
            knobs: Knobs::new(&PARAMS, steps.rate(sr)),
            gate,
            comp,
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
        let (moved, jump) = self.knobs.advance();
        if !moved {
            return;
        }
        let amount = self.knobs.get(AMOUNT);
        let threshold = THRESHOLD_DB.0 + (THRESHOLD_DB.1 - THRESHOLD_DB.0) * amount;
        let ratio = 1.0 + (MAX_RATIO - 1.0) * amount;
        self.comp.set_threshold_db(threshold);
        self.comp.set_ratio(ratio);
        let makeup = -compress_db(NOMINAL_DB - threshold, ratio, KNEE_DB);
        self.comp.set_makeup_db(makeup);
        let gate = self.knobs.get(GATE);
        self.gate.set_threshold_db(gate);
        // Auf den letzten 5 dB vor dem Anschlag blendet das Gate aus.
        let depth = ((gate - GATE_OFF_DB) / 5.0).clamp(0.0, 1.0);
        self.gate.set_range_db(GATE_RANGE_DB * depth);
        aim(&mut self.output, db_gain(self.knobs.get(OUTPUT)), jump);
        if jump {
            self.comp.snap();
            // Uebernimmt die neue Tiefe, das Gate startet sonst mit der alten.
            self.gate.reset();
        }
    }
}

impl Effect for VocalComp {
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
            let peak = linked_peak(x, y);
            self.gate.process(from_mut(&mut x), from_mut(&mut y));
            self.comp.process(from_mut(&mut x), from_mut(&mut y));
            let gain = self.guard.gain(peak, linked_peak(x, y)) * self.output.tick();
            (*l, *r) = (sanitize(x * gain), sanitize(y * gain));
        }
    }
}

impl RackEffect for VocalComp {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.knobs.set(index, value);
    }

    fn reduction_db(&self) -> Option<f32> {
        // Nur der Kompressor: das Gate stuende sonst in jeder Pause auf vollem Ausschlag.
        Some(self.comp.gain_reduction_db())
    }
}

#[cfg(test)]
mod tests {
    use super::super::util::probe::{
        assert_no_clicks, assert_no_clicks_on, assert_no_latency, run, scaled, secs, tail_gain,
        tone,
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
        // So leise, dass das Gate arbeitet.
        assert_no_clicks_on(&tone(330.0, -48.0, secs(0.4)), || comp(0.5, -45.0));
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
