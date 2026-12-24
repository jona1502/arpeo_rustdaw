//! Waerme und Uebersprechen eines Mischpults.
//!
//! Signalweg: leichte Klangfaerbung, Uebersprechen zwischen den Kanaelen, weiche Saettigung mit
//! zweifacher Abtastrate (`Colour`), Ausgang. Drei Charaktere: "Klar" bleibt fast sauber und
//! oeffnet die Hoehen leicht, "Warm" bringt gerade Obertoene, volle Tiefen und sanfte Hoehen,
//! "Dicht" vorwiegend ungerade Obertoene. Die Klangfaerbung waechst mit dem Drive, ohne Drive und
//! ohne Uebersprechen bleibt das Signal unveraendert.
//!
//! Uebersprechen entsteht im Pult vor allem kapazitiv. Hier gelangt deshalb ein kleiner Anteil
//! gerade in den anderen Kanal, dazu ab 2 kHz ein gleich grosser, hochpassgefilterter. Ist
//! "Rauschfrei" aus, kommt ein leises Grundrauschen dazu.

use super::amp::{
    FADE_SECS, SMOOTH_SECS, clean_input, db_to_lin, defaults, pick, store, valid_rate,
};
use super::preamp73::{Colour, GlidingShaper, dc_coef};
use super::{Param, RackEffect, Unit};
use crate::biquad::{FilterKind, StereoBiquad};
use crate::effect::Effect;
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Ramp, Smoothed, coef, ramp_len};
use std::f32::consts::{FRAC_1_SQRT_2, TAU};

/// Ein Charakter: Kennlinie und Klangfaerbung bei vollem Drive.
#[derive(Clone, Copy)]
struct Character {
    gain: f32,
    asymmetry: f32,
    low_db: f32,
    high_db: f32,
}

const CHARACTERS: [Character; 3] = [
    Character {
        gain: 1.5,
        asymmetry: 0.05,
        low_db: 0.0,
        high_db: 1.0,
    },
    Character {
        gain: 4.0,
        asymmetry: 0.6,
        low_db: 2.0,
        high_db: -2.0,
    },
    Character {
        gain: 7.0,
        asymmetry: 0.08,
        low_db: 1.0,
        high_db: 0.5,
    },
];
const LOW_HZ: f32 = 90.0;
const HIGH_HZ: f32 = 9_000.0;
/// Groesster Anteil des Uebersprechens, je gerade und hochpassgefiltert.
const MAX_CROSSTALK: f32 = 0.03;
const CROSSTALK_HZ: f32 = 2_000.0;
/// Spitze des Grundrauschens, -80 dB.
const NOISE_PEAK: f32 = 1e-4;
const NOISE_SEED: u32 = 0x1F12_3BB5;

pub const PARAMS: [Param; 5] = [
    Param::choice("Charakter", &["Klar", "Warm", "Dicht"], 1),
    Param::percent("Drive", 0.4),
    Param::percent("Übersprechen", 0.2),
    Param::toggle("Rauschfrei", true),
    Param::linear("Ausgang", (-24.0, 12.0), 0.0, Unit::Db),
];

/// Klang eines Mischpults, siehe Moduldoku.
pub struct Console {
    sr: f32,
    values: [f32; PARAMS.len()],
    primed: bool,
    smooth_k: f32,
    dc_k: f32,
    tint: [StereoBiquad; 2],
    crosstalk: Smoothed,
    crosstalk_k: f32,
    crosstalk_low: [f32; 2],
    noise: Ramp,
    rng: u32,
    shaper: GlidingShaper,
    colour: [Colour; 2],
    output: Smoothed,
}

impl Console {
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_rate(sample_rate).unwrap_or(48_000.0);
        let shelf = |kind, hz| StereoBiquad::new(sr, kind, hz, FRAC_1_SQRT_2, 0.0);
        let mut fx = Self {
            sr,
            values: defaults(&PARAMS),
            primed: false,
            smooth_k: 1.0,
            dc_k: 0.0,
            tint: [
                shelf(FilterKind::LowShelf, LOW_HZ),
                shelf(FilterKind::HighShelf, HIGH_HZ),
            ],
            crosstalk: Smoothed::new(0.0),
            crosstalk_k: 0.0,
            crosstalk_low: [0.0; 2],
            noise: Ramp::new(0.0, ramp_len(FADE_SECS, sr)),
            rng: NOISE_SEED,
            shaper: GlidingShaper::new(),
            colour: [Colour::new(), Colour::new()],
            output: Smoothed::new(1.0),
        };
        fx.update();
        fx
    }

    fn update(&mut self) {
        let [character, drive, crosstalk, quiet, output] = self.values;
        let c = pick(&CHARACTERS, character);
        let jump = !self.primed;
        self.smooth_k = coef(SMOOTH_SECS, self.sr);
        self.dc_k = dc_coef(self.sr);
        self.crosstalk_k = 1.0 - (-TAU * CROSSTALK_HZ / self.sr).exp();
        self.tint[0].set_params(LOW_HZ, FRAC_1_SQRT_2, c.low_db * drive);
        self.tint[1].set_params(HIGH_HZ, FRAC_1_SQRT_2, c.high_db * drive);
        self.crosstalk
            .set(crosstalk * MAX_CROSSTALK, 0.0, 1.0, jump);
        self.noise.set_target((1.0 - quiet) * NOISE_PEAK);
        self.shaper.set(c.gain * drive * drive, c.asymmetry, jump);
        self.output.set(db_to_lin(output), 0.0, 10.0, jump);
        if jump {
            self.snap();
        }
    }

    fn snap(&mut self) {
        self.tint.iter_mut().for_each(StereoBiquad::snap);
        self.crosstalk.snap();
        self.noise.snap();
        self.shaper.snap();
        self.output.snap();
    }

    /// Weisses Rauschen von -1 bis 1 (xorshift).
    fn random(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

impl Effect for Console {
    fn reset(&mut self) {
        self.tint.iter_mut().for_each(Effect::reset);
        self.crosstalk_low = [0.0; 2];
        self.rng = NOISE_SEED;
        self.colour.iter_mut().for_each(Colour::reset);
        self.primed = false;
        self.snap();
    }

    fn set_sample_rate(&mut self, sr: f32) {
        let Some(sr) = valid_rate(sr) else { return };
        self.sr = sr;
        self.tint.iter_mut().for_each(|f| f.set_sample_rate(sr));
        self.noise = Ramp::new(self.noise.target(), ramp_len(FADE_SECS, sr));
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
        for f in &mut self.tint {
            f.process(left, right);
        }
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let amount = self.crosstalk.next(self.smooth_k);
            let dry = [*l, *r];
            for (low, x) in self.crosstalk_low.iter_mut().zip(dry) {
                *low = flush_denormal(*low + self.crosstalk_k * (x - *low));
            }
            let [low_l, low_r] = self.crosstalk_low;
            let mut x = [
                dry[0] + amount * (2.0 * dry[1] - low_r),
                dry[1] + amount * (2.0 * dry[0] - low_l),
            ];
            let hiss = self.noise.tick();
            if hiss > 0.0 {
                x = x.map(|x| x + hiss * self.random());
            }
            let out = self.output.next(self.smooth_k);
            let shaper = self.shaper.next(self.smooth_k);
            let [a, b] = &mut self.colour;
            *l = sanitize(a.tick(x[0], shaper, self.dc_k) * out);
            *r = sanitize(b.tick(x[1], shaper, self.dc_k) * out);
        }
    }
}

impl RackEffect for Console {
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
    use crate::testutil::{SR, gain_db_at, noise, rms, sine, to_db};

    fn console(character: f32, drive: f32, crosstalk: f32) -> Console {
        let mut fx = Console::new(SR);
        fx.set_param(0, character);
        fx.set_param(1, drive);
        fx.set_param(2, crosstalk);
        fx
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(Console::new(sr)));
    }

    #[test]
    fn without_drive_and_crosstalk_only_the_latency_remains() {
        for character in [0.0, 1.0, 2.0] {
            let mut fx = console(character, 0.0, 0.0);
            let input = scaled(&noise(2_000, 5), 0.5);
            let out = render(&mut fx, &input);
            for (a, b) in input.iter().zip(&out[fx.latency_samples()..]) {
                assert!((a - b).abs() < 1e-6);
            }
        }
        let mut fx = Console::new(SR);
        assert_eq!(measured_latency(&mut fx), fx.latency_samples());
        assert_eq!(fx.latency_samples(), 31);
    }

    #[test]
    fn characters_differ_in_harmonics() {
        let level = |c, n| harmonic_db(&mut console(c, 0.8, 0.0), 500.0, 0.25, n);
        // Warm: der zweite Oberton fuehrt. Dicht: der dritte. Klar: beide am leisesten.
        assert!(level(1.0, 2) > level(1.0, 3) + 3.0);
        assert!(level(2.0, 3) > level(2.0, 2) + 3.0);
        assert!(level(0.0, 3) < level(2.0, 3) - 6.0);
        assert!(level(0.0, 2) < level(1.0, 2) - 6.0);
        assert!(level(1.0, 2) > -40.0, "{}", level(1.0, 2));
    }

    #[test]
    fn warm_tilts_the_response_gently() {
        let at = |f| gain_db_at(&mut console(1.0, 0.5, 0.0), f);
        let mid = at(900.0);
        assert!((0.3..2.0).contains(&(at(40.0) - mid)), "{}", at(40.0) - mid);
        assert!((-2.0..-0.3).contains(&(at(16_000.0) - mid)));
    }

    #[test]
    fn crosstalk_reaches_the_other_channel_and_rises_with_frequency() {
        let other = |freq, amount| {
            let mut fx = console(0.0, 0.0, amount);
            let mut l = sine(freq, 4_800);
            let mut r = vec![0.0; 4_800];
            fx.process(&mut l, &mut r);
            to_db(rms(&r[2_400..]) / rms(&l[2_400..]))
        };
        assert!(other(200.0, 0.0) < -100.0);
        let (low, high) = (other(200.0, 1.0), other(10_000.0, 1.0));
        assert!((low + 30.5).abs() < 1.0, "{low}");
        assert!((high - low - 5.5).abs() < 1.5, "{high}");
    }

    #[test]
    fn hiss_only_appears_when_noise_free_is_off() {
        let floor = |quiet| {
            let mut fx = Console::new(SR);
            fx.set_param(3, quiet);
            rms(&render(&mut fx, &vec![0.0; 4_800]))
        };
        assert_eq!(floor(1.0), 0.0);
        let hiss = to_db(floor(0.0));
        assert!((-95.0..-75.0).contains(&hiss), "{hiss}");
    }

    #[test]
    fn default_keeps_the_level() {
        let change = default_level_change(&mut Console::new(SR));
        assert!(change.abs() < 3.0, "{change}");
    }

    #[test]
    fn turning_controls_does_not_click() {
        assert_no_clicks(Console::new, 0.02);
    }
}
