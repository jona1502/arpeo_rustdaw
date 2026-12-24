//! Formt Anschlag und Ausklang getrennt, unabhaengig vom Pegel.
//!
//! Ein kurz gehaltener Spitzenwert beschreibt den Verlauf der Lautstaerke. Daneben laufen zwei
//! traege Kopien: eine steigt langsamer, die andere faellt langsamer. Der Abstand zur ersten ist
//! nur waehrend eines Anschlags gross, der zur zweiten nur im Ausklang, bei einem stehenden Ton
//! sind beide 0 dB. Diese Abstaende in dB, mal den Reglern, ergeben die Verstaerkung. Weil nur
//! Abstaende zaehlen, wirkt der Effekt auf leise und laute Schlaege gleich.
//!
//! Der Schutz begrenzt eine Anhebung so, dass Spitzen nicht ueber knapp 0 dB steigen. War schon
//! der Eingang lauter, bleibt er, wie er ist. Die Latenz ist 0.

use super::util::{Guard, Knobs, Peak, Steps, aim, db_gain, level_db, linked_peak, valid_rate};
use super::{Param, RackEffect, Unit};
use crate::effect::Effect;
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Ramp, coef};

const ATTACK: usize = 0;
const SUSTAIN: usize = 1;
const SPEED: usize = 2;
const PROTECT: usize = 3;
const OUTPUT: usize = 4;
const MIX: usize = 5;

/// Halten und Abfall des Spitzenwerts in Sekunden. Das Halten ueberbrueckt die halbe Periode von
/// 25 Hz, sonst wellt der Spitzenwert im Takt tiefer Toene.
const HOLD_SECS: f32 = 0.021;
const FALL_SECS: f32 = 0.01;
/// Anstieg der einen und Abfall der anderen traegen Kopie bei Tempo 1.
const SLOW_ATTACK_SECS: f32 = 0.02;
const SLOW_RELEASE_SECS: f32 = 0.35;
/// Groesste Wirkung eines Reglers in dB.
const MAX_DB: f32 = 15.0;
/// Glaettung der Verstaerkung, damit ein Anschlag nicht knackst.
const GAIN_SECS: f32 = 0.000_5;
/// Darunter (-80 dB) ist nichts mehr zu formen.
const FLOOR: f32 = 1e-4;

/// Regler von [`TransientShaper`].
pub const PARAMS: [Param; 6] = [
    Param::linear("Anschlag", (-1.0, 1.0), 0.3, Unit::Percent),
    Param::linear("Ausklang", (-1.0, 1.0), 0.0, Unit::Percent),
    Param::log("Tempo", (0.25, 4.0), 1.0, Unit::None),
    Param::toggle("Schutz", true),
    Param::linear("Output", (-12.0, 12.0), 0.0, Unit::Db),
    Param::percent("Mix", 1.0),
];

/// Formt Einschwingen und Ausklang.
pub struct TransientShaper {
    sr: f32,
    steps: Steps,
    knobs: Knobs<6>,
    level: Peak,
    slow_attack: f32,
    slow_release: f32,
    attack_coef: f32,
    release_coef: f32,
    gain_coef: f32,
    /// Geglaettete Verstaerkung in dB.
    shape_db: f32,
    guard: Guard,
    output: Ramp,
    mix: Ramp,
    protect: Ramp,
}

impl TransientShaper {
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_rate(sample_rate).unwrap_or(48_000.0);
        let steps = Steps::new(sr);
        Self {
            sr,
            steps,
            knobs: Knobs::new(&PARAMS, steps.rate(sr)),
            level: Peak::new(HOLD_SECS, FALL_SECS, sr),
            slow_attack: 0.0,
            slow_release: 0.0,
            attack_coef: coef(SLOW_ATTACK_SECS, sr),
            release_coef: coef(SLOW_RELEASE_SECS, sr),
            gain_coef: coef(GAIN_SECS, sr),
            shape_db: 0.0,
            guard: Guard::new(sr),
            output: steps.ramp(1.0),
            mix: steps.ramp(1.0),
            protect: steps.ramp(1.0),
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
        let speed = self.knobs.get(SPEED).max(0.1);
        self.attack_coef = coef(SLOW_ATTACK_SECS / speed, self.sr);
        self.release_coef = coef(SLOW_RELEASE_SECS / speed, self.sr);
        aim(&mut self.output, db_gain(self.knobs.get(OUTPUT)), jump);
        aim(&mut self.mix, self.knobs.get(MIX), jump);
        aim(&mut self.protect, self.knobs.get(PROTECT), jump);
    }

    /// Verstaerkung in dB fuer die Spitze `peak`.
    fn shape(&mut self, peak: f32) -> f32 {
        let level = self.level.feed(peak);
        self.slow_attack += self.attack_coef * (level - self.slow_attack);
        self.slow_attack = flush_denormal(self.slow_attack.min(level));
        self.slow_release -= self.release_coef * self.slow_release;
        self.slow_release = flush_denormal(self.slow_release.max(level));
        let level = level_db(level.max(FLOOR));
        let rising = level - level_db(self.slow_attack.max(FLOOR));
        let falling = level_db(self.slow_release.max(FLOOR)) - level;
        let target = self.knobs.get(ATTACK) * rising.clamp(0.0, MAX_DB)
            + self.knobs.get(SUSTAIN) * falling.clamp(0.0, MAX_DB);
        self.shape_db = flush_denormal(self.shape_db + self.gain_coef * (target - self.shape_db));
        self.shape_db
    }
}

impl Effect for TransientShaper {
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
            let wet = db_gain(self.shape(peak)) * self.output.tick();
            let gain = 1.0 + self.mix.tick() * (wet - 1.0);
            let guard = self.guard.gain(peak, peak * gain);
            let gain = gain * (1.0 + self.protect.tick() * (guard - 1.0));
            (*l, *r) = (sanitize(x * gain), sanitize(y * gain));
        }
    }
}

impl RackEffect for TransientShaper {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.knobs.set(index, value);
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
        // Zwoelf Schlaege je Sekunde halten Anschlag und Ausklang in Bewegung.
        let mut beats = tone(330.0, -14.0, secs(0.5));
        for (i, v) in beats.iter_mut().enumerate() {
            *v *= 0.55 + 0.45 * (std::f32::consts::TAU * 12.0 * i as f32 / SR).sin();
        }
        assert_no_clicks_on(&beats, || shaper(1.0, 1.0));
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
        for f in [25.0, 41.0, 60.0, 440.0, 5_000.0] {
            let input = tone(f, -12.0, secs(1.0));
            let out = run(&mut shaper(1.0, 1.0), &input);
            let from = secs(0.8);
            let rest: Vec<f32> = out.iter().zip(&input).map(|(a, b)| a - b).collect();
            let db = to_db(rms(&rest[from..]) / rms(&input[from..]));
            assert!(db < -40.0, "{f}: {db}");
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
