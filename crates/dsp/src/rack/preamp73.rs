//! Vorverstaerker mit drei EQ Baendern nach Art der Konsolen aus den Siebzigern.
//!
//! Signalweg: Hochpass 3. Ordnung (Butterworth aus Biquad und Einpol, 18 dB je Oktave), Tiefen
//! Kuhschwanz, breite Mitten Glocke, Hoehen Kuhschwanz bei 12 kHz, Saettigung, Ausgang. Vor der
//! Kennlinie hebt ein Kuhschwanz die Tiefen an, dahinter senkt sein genaues Gegenstueck sie
//! wieder ab. So saettigen Tiefen frueher, wie im Eisenkern eines Uebertragers, der Frequenzgang
//! leiser Signale bleibt aber gerade.
//!
//! `Colour` rechnet mit zweifacher Abtastrate nur den Unterschied zwischen Kennlinie und Gerade
//! und addiert ihn zum verzoegerten Eingang. Ohne Drive kommt der Eingang daher unveraendert
//! heraus, nur um die feste Latenz spaeter. Konsole, EQ und Kompressor nutzen den Baustein mit.

use super::amp::{
    FADE_SECS, REFERENCE, SMOOTH_SECS, clean_input, db_to_lin, defaults, pick, soft_clip, store,
    valid_rate,
};
use super::oversample::First;
use super::{Param, RackEffect, Unit};
use crate::biquad::{Biquad, FilterKind, StereoBiquad};
use crate::effect::Effect;
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Ramp, Smoothed, coef, ramp_len};
use std::f32::consts::TAU;

/// Unter dieser Verstaerkung gilt die Kennlinie als gerade.
const MIN_GAIN: f32 = 1e-3;
/// Gleichanteil Sperre in Hz.
const DC_HZ: f32 = 5.0;

/// Weiche Kennlinie mit waehlbarer Unsymmetrie, bei -12 dB pegelneutral.
#[derive(Clone, Copy)]
pub(crate) struct Shaper {
    gain: f32,
    bias: f32,
    offset: f32,
    level: f32,
}

impl Shaper {
    /// `gain` bestimmt die Staerke, 0 ist gerade. `asymmetry` bringt gerade Obertoene.
    pub(crate) fn new(gain: f32, asymmetry: f32) -> Self {
        let bias = asymmetry * gain / (1.0 + gain);
        let peak = gain * REFERENCE;
        let span = soft_clip(peak + bias) - soft_clip(bias - peak);
        Self {
            gain,
            bias,
            offset: soft_clip(bias),
            level: 2.0 * REFERENCE / span.max(1e-6),
        }
    }

    /// Kennlinie minus Gerade.
    fn excess(&self, x: f32) -> f32 {
        if self.gain < MIN_GAIN {
            return 0.0;
        }
        (soft_clip(x * self.gain + self.bias) - self.offset) * self.level - x
    }
}

/// Saettigung eines Kanals, siehe Moduldoku.
pub(crate) struct Colour {
    os: First,
    dc: f32,
}

impl Colour {
    pub(crate) fn new() -> Self {
        Self {
            os: First::first(),
            dc: 0.0,
        }
    }

    pub(crate) fn latency(&self) -> usize {
        self.os.latency()
    }

    pub(crate) fn reset(&mut self) {
        self.os.reset();
        self.dc = 0.0;
    }

    /// `dc_k` stammt aus [`dc_coef`].
    pub(crate) fn tick(&mut self, x: f32, shaper: &Shaper, dc_k: f32) -> f32 {
        let excess = self.os.up(x).map(|x| shaper.excess(x));
        let added = self.os.down(excess);
        self.dc = flush_denormal(self.dc + dc_k * (added - self.dc));
        self.os.dry() + (added - self.dc)
    }
}

/// Koeffizient der Gleichanteil Sperre von [`Colour`].
pub(crate) fn dc_coef(sr: f32) -> f32 {
    1.0 - (-TAU * DC_HZ / sr).exp()
}

/// Kennlinie, deren Staerke und Unsymmetrie gleiten.
pub(crate) struct GlidingShaper {
    gain: Smoothed,
    asymmetry: Smoothed,
    last: (f32, f32),
    shaper: Shaper,
}

impl GlidingShaper {
    pub(crate) fn new() -> Self {
        Self {
            gain: Smoothed::new(0.0),
            asymmetry: Smoothed::new(0.0),
            last: (0.0, 0.0),
            shaper: Shaper::new(0.0, 0.0),
        }
    }

    pub(crate) fn set(&mut self, gain: f32, asymmetry: f32, jump: bool) {
        self.gain.set(gain, 0.0, 100.0, jump);
        self.asymmetry.set(asymmetry, 0.0, 1.0, jump);
    }

    pub(crate) fn snap(&mut self) {
        self.gain.snap();
        self.asymmetry.snap();
    }

    /// Die Kennlinie fuer das naechste Sample.
    pub(crate) fn next(&mut self, k: f32) -> &Shaper {
        let next = (self.gain.next(k), self.asymmetry.next(k));
        if next != self.last {
            self.last = next;
            self.shaper = Shaper::new(next.0, next.1);
        }
        &self.shaper
    }
}

const CUT_HZ: [f32; 4] = [50.0, 80.0, 160.0, 300.0];
const LOW_HZ: [f32; 4] = [35.0, 60.0, 110.0, 220.0];
const MID_HZ: [f32; 6] = [360.0, 700.0, 1_600.0, 3_200.0, 4_800.0, 7_200.0];
const HIGH_HZ: f32 = 12_000.0;
const SHELF_Q: f32 = 0.8;
const MID_Q: f32 = 0.8;
/// Betonung der Tiefen vor der Kennlinie.
const CORE: (f32, f32) = (120.0, 10.0);
/// Verstaerkung vor der Kennlinie bei vollem Drive.
const MAX_DRIVE: f32 = 8.0;
/// Kleine Unsymmetrie: vorwiegend ungerade, etwas gerade Obertoene.
const ASYMMETRY: f32 = 0.12;

pub const PARAMS: [Param; 8] = [
    Param::choice(
        "Hochpass",
        &["Aus", "50 Hz", "80 Hz", "160 Hz", "300 Hz"],
        0,
    ),
    Param::choice("Tiefen Freq", &["35 Hz", "60 Hz", "110 Hz", "220 Hz"], 1),
    Param::linear("Tiefen", (-16.0, 16.0), 0.0, Unit::Db),
    Param::choice(
        "Mitten Freq",
        &[
            "360 Hz", "700 Hz", "1,6 kHz", "3,2 kHz", "4,8 kHz", "7,2 kHz",
        ],
        2,
    ),
    Param::linear("Mitten", (-18.0, 18.0), 0.0, Unit::Db),
    Param::linear("Höhen", (-16.0, 16.0), 0.0, Unit::Db),
    Param::percent("Drive", 0.35),
    Param::linear("Ausgang", (-24.0, 12.0), 0.0, Unit::Db),
];

/// Vorverstaerker mit EQ und Saettigung, siehe Moduldoku.
pub struct Preamp73 {
    sr: f32,
    values: [f32; PARAMS.len()],
    primed: bool,
    smooth_k: f32,
    dc_k: f32,
    /// Einpol Anteil des Hochpasses.
    cut_k: Smoothed,
    cut_low: [f32; 2],
    /// Anteil des Hochpasses, 0 ist aus.
    cut_mix: Ramp,
    cut: [Biquad; 2],
    /// Tiefen, Mitten, Hoehen, Betonung vor der Kennlinie.
    eq: [StereoBiquad; 4],
    /// Gegenstueck der Betonung.
    core_out: StereoBiquad,
    shaper: GlidingShaper,
    colour: [Colour; 2],
    output: Smoothed,
}

impl Preamp73 {
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_rate(sample_rate).unwrap_or(48_000.0);
        let band = |kind, hz, q, db| StereoBiquad::new(sr, kind, hz, q, db);
        let (core_hz, core_db) = CORE;
        let mut fx = Self {
            sr,
            values: defaults(&PARAMS),
            primed: false,
            smooth_k: 1.0,
            dc_k: 0.0,
            cut_k: Smoothed::new(0.0),
            cut_low: [0.0; 2],
            cut_mix: Ramp::new(0.0, ramp_len(FADE_SECS, sr)),
            cut: [0, 1].map(|_| Biquad::new(sr, FilterKind::HighPass, 50.0, 1.0, 0.0)),
            eq: [
                band(FilterKind::LowShelf, 60.0, SHELF_Q, 0.0),
                band(FilterKind::Peak, 1_600.0, MID_Q, 0.0),
                band(FilterKind::HighShelf, HIGH_HZ, SHELF_Q, 0.0),
                band(FilterKind::LowShelf, core_hz, SHELF_Q, core_db),
            ],
            core_out: band(FilterKind::LowShelf, core_hz, SHELF_Q, -core_db),
            shaper: GlidingShaper::new(),
            colour: [Colour::new(), Colour::new()],
            output: Smoothed::new(1.0),
        };
        fx.update();
        fx
    }

    fn update(&mut self) {
        let [cut, low_hz, low, mid_hz, mid, high, drive, output] = self.values;
        let jump = !self.primed;
        self.smooth_k = coef(SMOOTH_SECS, self.sr);
        self.dc_k = dc_coef(self.sr);
        if cut >= 1.0 {
            let hz = pick(&CUT_HZ, cut - 1.0);
            for f in &mut self.cut {
                f.set_params(hz, 1.0, 0.0);
            }
            self.cut_k
                .set(1.0 - (-TAU * hz / self.sr).exp(), 0.0, 1.0, jump);
        }
        self.cut_mix.set_target(cut.min(1.0));
        self.eq[0].set_params(pick(&LOW_HZ, low_hz), SHELF_Q, low);
        self.eq[1].set_params(pick(&MID_HZ, mid_hz), MID_Q, mid);
        self.eq[2].set_params(HIGH_HZ, SHELF_Q, high);
        self.shaper.set(MAX_DRIVE * drive * drive, ASYMMETRY, jump);
        self.output.set(db_to_lin(output), 0.0, 10.0, jump);
        if jump {
            self.snap();
        }
    }

    fn snap(&mut self) {
        self.cut_k.snap();
        self.cut_mix.snap();
        self.cut.iter_mut().for_each(Biquad::snap);
        self.eq.iter_mut().for_each(StereoBiquad::snap);
        self.shaper.snap();
        self.output.snap();
    }
}

impl Effect for Preamp73 {
    fn reset(&mut self) {
        self.cut_low = [0.0; 2];
        self.cut.iter_mut().for_each(Biquad::reset);
        self.eq.iter_mut().for_each(Effect::reset);
        self.core_out.reset();
        self.colour.iter_mut().for_each(Colour::reset);
        self.primed = false;
        self.snap();
    }

    fn set_sample_rate(&mut self, sr: f32) {
        let Some(sr) = valid_rate(sr) else { return };
        self.sr = sr;
        self.cut.iter_mut().for_each(|f| f.set_sample_rate(sr));
        self.eq.iter_mut().for_each(|f| f.set_sample_rate(sr));
        self.core_out.set_sample_rate(sr);
        self.cut_mix = Ramp::new(self.cut_mix.target(), ramp_len(FADE_SECS, sr));
        self.reset();
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        let n = left.len().min(right.len());
        let (left, right) = (&mut left[..n], &mut right[..n]);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let k = self.cut_k.next(self.smooth_k);
            let mix = self.cut_mix.tick();
            for ((x, cut), low) in [l, r].into_iter().zip(&mut self.cut).zip(&mut self.cut_low) {
                let dry = clean_input(*x);
                let wet = cut.process_sample(dry);
                *low = flush_denormal(*low + k * (wet - *low));
                *x = dry + mix * (wet - *low - dry);
            }
        }
        for f in &mut self.eq {
            f.process(left, right);
        }
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let shaper = self.shaper.next(self.smooth_k);
            let [a, b] = &mut self.colour;
            *l = a.tick(*l, shaper, self.dc_k);
            *r = b.tick(*r, shaper, self.dc_k);
        }
        self.core_out.process(left, right);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let out = self.output.next(self.smooth_k);
            *l = sanitize(*l * out);
            *r = sanitize(*r * out);
        }
    }
}

impl RackEffect for Preamp73 {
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

    /// Ohne Drive, dazu die genannten Regler.
    fn clean(settings: &[(usize, f32)]) -> Preamp73 {
        let mut fx = Preamp73::new(SR);
        fx.set_param(6, 0.0);
        settings.iter().for_each(|(i, v)| fx.set_param(*i, *v));
        fx
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(Preamp73::new(sr)));
    }

    #[test]
    fn without_drive_the_input_comes_back_after_the_latency() {
        let mut fx = clean(&[]);
        let input = scaled(&noise(3_000, 5), 0.5);
        let out = render(&mut fx, &input);
        let lag = fx.latency_samples();
        assert_eq!(lag, 8);
        for (a, b) in input.iter().zip(&out[lag..]) {
            assert!((a - b).abs() < 1e-5, "{a} {b}");
        }
        assert_eq!(measured_latency(&mut Preamp73::new(SR)), lag);
    }

    #[test]
    fn high_pass_falls_by_18_db_per_octave() {
        for (choice, hz) in [(2.0, 80.0), (3.0, 160.0), (4.0, 300.0)] {
            let at = |f| gain_db_at(&mut clean(&[(0, choice)]), f);
            assert!((at(hz) + 3.0).abs() < 0.7, "{hz}: {}", at(hz));
            let slope = at(hz / 2.0) - at(hz / 4.0);
            assert!((slope - 18.0).abs() < 1.5, "{hz}: {slope}");
            assert!(at(hz * 8.0).abs() < 0.3);
        }
    }

    #[test]
    fn bands_boost_and_cut_at_their_frequencies() {
        let at = |s: &[(usize, f32)], f| gain_db_at(&mut clean(s), f);
        assert!((at(&[(1, 2.0), (2, 12.0)], 30.0) - 12.0).abs() < 1.0);
        assert!(at(&[(1, 2.0), (2, 12.0)], 2_000.0).abs() < 0.5);
        for (choice, hz) in MID_HZ.into_iter().enumerate() {
            let gain = at(&[(3, choice as f32), (4, -9.0)], hz);
            assert!((gain + 9.0).abs() < 0.3, "{hz}: {gain}");
        }
        assert!((at(&[(5, 10.0)], 20_000.0) - 10.0).abs() < 2.0);
        assert!(at(&[(5, 10.0)], 1_000.0).abs() < 0.5);
    }

    #[test]
    fn drive_adds_mostly_odd_harmonics_and_hits_lows_first() {
        let level = |f, n, drive| harmonic_db(&mut clean(&[(6, drive)]), f, 0.25, n);
        assert!(level(1_000.0, 3, 0.0) < -90.0);
        let (second, third) = (level(1_000.0, 2, 0.8), level(1_000.0, 3, 0.8));
        assert!((-40.0..-15.0).contains(&third), "{third}");
        assert!(second < third - 3.0 && second > -60.0, "{second} {third}");
        assert!(level(50.0, 3, 0.4) > level(1_000.0, 3, 0.4) + 6.0);
    }

    #[test]
    fn default_keeps_the_level() {
        let change = default_level_change(&mut Preamp73::new(SR));
        assert!(change.abs() < 3.0, "{change}");
    }

    #[test]
    fn turning_controls_does_not_click() {
        assert_no_clicks(Preamp73::new, 0.02);
    }
}
