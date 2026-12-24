//! Sanfter EQ, der im selben Bereich zugleich hebt und senkt.
//!
//! Heben und Senken der Tiefen sind zwei getrennte, flache Kuhschwaenze. Der senkende setzt
//! hoeher an als der hebende: beide zusammen ergeben volle Tiefen und darueber eine Senke, die
//! den Bass vom Rest trennt. Die Hoehen haben eine Glocke mit waehlbarer Breite und einen eigenen
//! senkenden Kuhschwanz. Dahinter sitzt eine Roehrenfarbe mit vorwiegend geraden Obertoenen
//! (`Colour`, zweifache Abtastrate) und der Ausgang.

use super::amp::{SMOOTH_SECS, clean_input, db_to_lin, defaults, pick, store, valid_rate};
use super::preamp73::{Colour, GlidingShaper, dc_coef};
use super::{Param, RackEffect, Unit};
use crate::biquad::{FilterKind, StereoBiquad};
use crate::effect::Effect;
use crate::sanitize::sanitize;
use crate::smooth::{Smoothed, coef};

const LOW_HZ: [f32; 4] = [20.0, 30.0, 60.0, 100.0];
const BOOST_HZ: [f32; 7] = [
    3_000.0, 4_000.0, 5_000.0, 8_000.0, 10_000.0, 12_000.0, 16_000.0,
];
const CUT_HZ: [f32; 3] = [5_000.0, 10_000.0, 20_000.0];
/// Ansatz der beiden Kuhschwaenze relativ zur gewaehlten Frequenz.
const LOW_BOOST_FACTOR: f32 = 2.0;
const LOW_CUT_FACTOR: f32 = 5.0;
const SHELF_Q: f32 = 0.5;
/// Guete der Glocke bei Breite 0 und 1.
const BELL_Q: (f32, f32) = (2.5, 0.4);
/// Verstaerkung vor der Kennlinie bei voller Roehrenfarbe.
const MAX_TUBE: f32 = 4.0;
const ASYMMETRY: f32 = 0.5;

pub const PARAMS: [Param; 10] = [
    Param::choice("Tiefen Freq", &["20 Hz", "30 Hz", "60 Hz", "100 Hz"], 2),
    Param::linear("Tiefen +", (0.0, 14.0), 2.0, Unit::Db),
    Param::linear("Tiefen -", (0.0, 12.0), 1.0, Unit::Db),
    Param::choice(
        "Höhen Freq",
        &[
            "3 kHz", "4 kHz", "5 kHz", "8 kHz", "10 kHz", "12 kHz", "16 kHz",
        ],
        5,
    ),
    Param::linear("Höhen +", (0.0, 16.0), 2.0, Unit::Db),
    Param::percent("Breite", 0.7),
    Param::choice("Senk. Freq", &["5 kHz", "10 kHz", "20 kHz"], 2),
    Param::linear("Höhen -", (0.0, 16.0), 0.0, Unit::Db),
    Param::percent("Röhre", 0.3),
    Param::linear("Ausgang", (-24.0, 12.0), 0.0, Unit::Db),
];

/// Passiver EQ mit Roehrenstufe, siehe Moduldoku.
pub struct PassiveEq {
    sr: f32,
    values: [f32; PARAMS.len()],
    primed: bool,
    smooth_k: f32,
    dc_k: f32,
    /// Tiefen heben, Tiefen senken, Hoehen heben, Hoehen senken.
    bands: [StereoBiquad; 4],
    shaper: GlidingShaper,
    colour: [Colour; 2],
    output: Smoothed,
}

impl PassiveEq {
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_rate(sample_rate).unwrap_or(48_000.0);
        let band = |kind| StereoBiquad::new(sr, kind, 1_000.0, SHELF_Q, 0.0);
        let mut fx = Self {
            sr,
            values: defaults(&PARAMS),
            primed: false,
            smooth_k: 1.0,
            dc_k: 0.0,
            bands: [
                band(FilterKind::LowShelf),
                band(FilterKind::LowShelf),
                band(FilterKind::Peak),
                band(FilterKind::HighShelf),
            ],
            shaper: GlidingShaper::new(),
            colour: [Colour::new(), Colour::new()],
            output: Smoothed::new(1.0),
        };
        fx.update();
        fx
    }

    fn update(&mut self) {
        let [
            low_hz,
            low_boost,
            low_cut,
            boost_hz,
            boost,
            width,
            cut_hz,
            cut,
            tube,
            output,
        ] = self.values;
        let jump = !self.primed;
        self.smooth_k = coef(SMOOTH_SECS, self.sr);
        self.dc_k = dc_coef(self.sr);
        let low_hz = pick(&LOW_HZ, low_hz);
        let (narrow, wide) = BELL_Q;
        let q = narrow * (wide / narrow).powf(width);
        let [a, b, c, d] = &mut self.bands;
        a.set_params(low_hz * LOW_BOOST_FACTOR, SHELF_Q, low_boost);
        b.set_params(low_hz * LOW_CUT_FACTOR, SHELF_Q, -low_cut);
        c.set_params(pick(&BOOST_HZ, boost_hz), q, boost);
        d.set_params(pick(&CUT_HZ, cut_hz), SHELF_Q, -cut);
        self.shaper.set(MAX_TUBE * tube * tube, ASYMMETRY, jump);
        self.output.set(db_to_lin(output), 0.0, 10.0, jump);
        if jump {
            self.snap();
        }
    }

    fn snap(&mut self) {
        self.bands.iter_mut().for_each(StereoBiquad::snap);
        self.shaper.snap();
        self.output.snap();
    }
}

impl Effect for PassiveEq {
    fn reset(&mut self) {
        self.bands.iter_mut().for_each(Effect::reset);
        self.colour.iter_mut().for_each(Colour::reset);
        self.primed = false;
        self.snap();
    }

    fn set_sample_rate(&mut self, sr: f32) {
        let Some(sr) = valid_rate(sr) else { return };
        self.sr = sr;
        self.bands.iter_mut().for_each(|f| f.set_sample_rate(sr));
        self.reset();
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        let n = left.len().min(right.len());
        let (left, right) = (&mut left[..n], &mut right[..n]);
        for x in left.iter_mut().chain(right.iter_mut()) {
            *x = clean_input(*x);
        }
        for f in &mut self.bands {
            f.process(left, right);
        }
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let out = self.output.next(self.smooth_k);
            let shaper = self.shaper.next(self.smooth_k);
            let [a, b] = &mut self.colour;
            *l = sanitize(a.tick(*l, shaper, self.dc_k) * out);
            *r = sanitize(b.tick(*r, shaper, self.dc_k) * out);
        }
    }
}

impl RackEffect for PassiveEq {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        if store(&PARAMS, &mut self.values, index, value) {
            self.update();
        }
    }

    fn latency_samples(&self) -> usize {
        self.colour[0].latency()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::amp::tests::{
        assert_no_clicks, default_level_change, harmonic_db, measured_latency, render, scaled,
    };
    use crate::rack::checks;
    use crate::testutil::{SR, gain_db_at, noise};

    /// Alles auf 0, dazu die genannten Regler.
    fn flat(settings: &[(usize, f32)]) -> PassiveEq {
        let mut fx = PassiveEq::new(SR);
        for i in [1, 2, 4, 7, 8] {
            fx.set_param(i, 0.0);
        }
        settings.iter().for_each(|(i, v)| fx.set_param(*i, *v));
        fx
    }

    fn at(settings: &[(usize, f32)], freq: f32) -> f32 {
        gain_db_at(&mut flat(settings), freq)
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(PassiveEq::new(sr)));
    }

    #[test]
    fn flat_settings_only_delay() {
        let mut fx = flat(&[]);
        let input = scaled(&noise(2_000, 5), 0.5);
        let out = render(&mut fx, &input);
        for (a, b) in input.iter().zip(&out[fx.latency_samples()..]) {
            assert!((a - b).abs() < 1e-6);
        }
        assert_eq!(measured_latency(&mut PassiveEq::new(SR)), 31);
        assert_eq!(fx.latency_samples(), 31);
    }

    #[test]
    fn boost_and_cut_together_keep_the_bass_and_carve_a_dip_above() {
        let both = |f| at(&[(1, 14.0), (2, 12.0)], f);
        assert!(both(30.0) > 1.0, "{}", both(30.0));
        assert!(both(300.0) < -3.0, "{}", both(300.0));
        assert!(both(6_000.0).abs() < 0.5);
        // Allein wirkt jeder Regler nur in seine Richtung.
        assert!(at(&[(1, 14.0)], 30.0) > 11.0);
        assert!(at(&[(2, 12.0)], 30.0) < -9.0);
    }

    #[test]
    fn width_changes_the_high_bell_but_not_its_peak() {
        let bell = |width, f| at(&[(3, 3.0), (4, 10.0), (5, width)], f);
        assert!((bell(0.0, 8_000.0) - 10.0).abs() < 0.3);
        assert!((bell(1.0, 8_000.0) - 10.0).abs() < 0.3);
        assert!(bell(1.0, 3_000.0) > bell(0.0, 3_000.0) + 3.0);
    }

    #[test]
    fn high_cut_works_apart_from_the_boost() {
        let cut = |f| at(&[(6, 0.0), (7, 12.0)], f);
        assert!(cut(15_000.0) < -8.0, "{}", cut(15_000.0));
        assert!(cut(200.0).abs() < 0.5);
    }

    #[test]
    fn tube_adds_mostly_even_harmonics() {
        let level = |tube, n| harmonic_db(&mut flat(&[(8, tube)]), 500.0, 0.25, n);
        assert!(level(0.0, 2) < -90.0);
        assert!((-40.0..-12.0).contains(&level(1.0, 2)), "{}", level(1.0, 2));
        assert!(level(1.0, 2) > level(1.0, 3) + 3.0);
    }

    #[test]
    fn default_keeps_the_level() {
        let change = default_level_change(&mut PassiveEq::new(SR));
        assert!(change.abs() < 3.0, "{change}");
    }

    #[test]
    fn turning_controls_does_not_click() {
        assert_no_clicks(PassiveEq::new, 0.02);
    }
}
