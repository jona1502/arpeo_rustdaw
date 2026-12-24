//! Lautstaerke oder Panorama im Takt bewegen.
//!
//! Verfahren: Je Kanal ein langsamer Oszillator, der rechte um den Versatz verschoben. Im
//! Modus Lautstaerke senkt er den Pegel zwischen 0 dB und der Tiefe. Im Modus Panorama steuert er
//! eine Verteilung mit gleicher Leistung, die in der Mitte beide Kanaele unveraendert laesst. Dort
//! bewegen sich mit Versatz 0 beide Seiten gegenlaeufig, bei 180 Grad gemeinsam.
//!
//! Die fertige Verstaerkung laeuft durch eine kurze Glaettung. Sie rundet die Kanten von
//! Rechteck und Saegezahn ab und fuehrt auch Wechsel von Art und Form ohne Knacken durch.

use super::{Param, RackEffect, Unit};
use crate::effect::Effect;
use crate::lfo::{Lfo, LfoShape};
use crate::sanitize::sanitize;
use crate::smooth::{Ramp, coef, ramp_len};
use std::f32::consts::{FRAC_PI_4, SQRT_2};

/// Regler, die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 5] = [
    Param::choice("Art", &["Lautstärke", "Panorama"], 0),
    Param::log("Rate", (0.1, 20.0), 5.0, Unit::Hz),
    Param::percent("Tiefe", 0.5),
    Param::choice("Form", &["Sinus", "Dreieck", "Rechteck", "Sägezahn"], 0),
    // Grad zwischen links und rechts.
    Param::linear("Versatz", (0.0, 180.0), 0.0, Unit::None),
];

const GLIDE_SECS: f32 = 0.02;
/// Zeitkonstante der Glaettung der Verstaerkung in Sekunden.
const EDGE_SECS: f32 = 0.002;

/// Tremolo und Autopan.
pub struct Tremolo {
    values: [f32; PARAMS.len()],
    primed: bool,
    lfos: [Lfo; 2],
    rate: Ramp,
    depth: Ramp,
    offset: Ramp,
    edge: f32,
    /// Geglaettete Verstaerkung je Kanal, `None` vor dem ersten Sample.
    gains: Option<[f32; 2]>,
}

impl Tremolo {
    /// Baut den Effekt mit den Vorgaben der Tabelle.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let ramp = Ramp::new(0.0, ramp_len(GLIDE_SECS, sample_rate));
        let mut fx = Self {
            values: PARAMS.map(|p| p.default),
            primed: false,
            lfos: [0, 1].map(|_| Lfo::new(sample_rate)),
            rate: ramp,
            depth: ramp,
            offset: ramp,
            edge: coef(EDGE_SECS, sample_rate),
            gains: None,
        };
        fx.apply();
        fx
    }

    fn apply(&mut self) {
        let [_, rate, depth, shape, offset] = self.values;
        self.rate.set_target(rate);
        self.depth.set_target(depth);
        self.offset.set_target(offset / 360.0);
        let shape = match shape as u32 {
            0 => LfoShape::Sine,
            1 => LfoShape::Triangle,
            2 => LfoShape::Square,
            _ => LfoShape::Saw,
        };
        self.lfos.iter_mut().for_each(|l| l.set_shape(shape));
        if !self.primed {
            self.snap();
        }
    }

    fn snap(&mut self) {
        self.rate.snap();
        self.depth.snap();
        self.offset.snap();
    }
}

impl Effect for Tremolo {
    fn reset(&mut self) {
        self.primed = false;
        self.snap();
        self.lfos.iter_mut().for_each(|l| l.set_phase(0.0));
        self.gains = None;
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
        let pan = self.values[0] > 0.5;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let depth = self.depth.tick();
            let [a, b] = &mut self.lfos;
            a.set_rate_hz(self.rate.tick());
            b.set_phase(a.phase() + self.offset.tick());
            let (wave_l, wave_r) = (a.next_sample() * depth, b.next_sample() * depth);
            let target = if pan {
                [
                    SQRT_2 * ((wave_l + 1.0) * FRAC_PI_4).cos(),
                    SQRT_2 * ((wave_r + 1.0) * FRAC_PI_4).sin(),
                ]
            } else {
                [wave_l, wave_r].map(|w| 1.0 - 0.5 * depth + 0.5 * w)
            };
            let gains = self.gains.get_or_insert(target);
            for (g, t) in gains.iter_mut().zip(target) {
                *g += (t - *g) * self.edge;
            }
            *l = sanitize(sanitize(*l) * gains[0]);
            *r = sanitize(sanitize(*r) * gains[1]);
        }
    }
}

impl RackEffect for Tremolo {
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
    use crate::testutil::{SR, max_step, noise, rms, run_with_change, sine, to_db};

    /// Verstaerkung beider Kanaele ueber `len` Samples, gemessen an einem Gleichsignal.
    fn gains(values: [f32; PARAMS.len()], len: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![1.0; len], vec![1.0; len]);
        build(values).process(&mut l, &mut r);
        (l, r)
    }

    fn build(values: [f32; PARAMS.len()]) -> Tremolo {
        let mut fx = Tremolo::new(SR);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    fn range(x: &[f32]) -> (f32, f32) {
        x.iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)))
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(Tremolo::new(sr)));
    }

    #[test]
    fn zero_depth_changes_nothing() {
        let input = noise(4_800, 1);
        for kind in [0.0, 1.0] {
            let (mut l, mut r) = (input.clone(), input.clone());
            build([kind, 5.0, 0.0, 0.0, 90.0]).process(&mut l, &mut r);
            assert!(l.iter().zip(&input).all(|(a, b)| (a - b).abs() < 1e-6));
            assert!(r.iter().zip(&input).all(|(a, b)| (a - b).abs() < 1e-6));
        }
    }

    #[test]
    fn depth_sets_the_lowest_level_in_every_shape() {
        for shape in 0..4 {
            let (l, _) = gains([0.0, 4.0, 0.75, shape as f32, 0.0], 48_000);
            let (lo, hi) = range(&l);
            assert!(
                (lo - 0.25).abs() < 0.03 && (hi - 1.0).abs() < 0.03,
                "{lo} {hi}"
            );
        }
    }

    #[test]
    fn the_rate_counts_cycles_per_second() {
        let (l, _) = gains([0.0, 7.0, 1.0, 0.0, 0.0], 96_000);
        let rises = l.windows(2).filter(|w| w[0] < 0.5 && w[1] >= 0.5).count();
        assert!((13..=14).contains(&rises), "{rises}");
    }

    #[test]
    fn an_offset_of_180_degrees_alternates_the_channels() {
        let (l, r) = gains([0.0, 4.0, 1.0, 0.0, 180.0], 48_000);
        for (a, b) in l.iter().zip(&r) {
            assert!((a + b - 1.0).abs() < 0.01, "{a} {b}");
        }
    }

    #[test]
    fn panorama_moves_the_signal_and_keeps_its_power() {
        let (l, r) = gains([1.0, 2.0, 1.0, 0.0, 0.0], 48_000);
        for (a, b) in l.iter().zip(&r) {
            assert!((a * a + b * b - 2.0).abs() < 0.02, "{a} {b}");
        }
        assert!(range(&l).0 < 0.02 && range(&r).0 < 0.02);
    }

    #[test]
    fn defaults_keep_the_level() {
        let (l, _) = gains(PARAMS.map(|p| p.default), 48_000);
        assert!(to_db(rms(&l)).abs() < 3.0);
    }

    #[test]
    fn edges_and_changes_do_not_click() {
        let input = sine(100.0, 14_400);
        let out = run_with_change(
            &mut build([0.0, 10.0, 1.0, 2.0, 0.0]),
            &input,
            7_300,
            |fx| {
                fx.set_param(0, 1.0);
                fx.set_param(3, 3.0);
                fx.set_param(4, 90.0);
            },
        );
        assert!(max_step(&out) < 0.04, "{}", max_step(&out));
    }

    #[test]
    fn every_knob_turns_both_ways_without_a_click() {
        crate::rack::imager::turn_every_knob(|| Box::new(Tremolo::new(SR)));
    }
}
