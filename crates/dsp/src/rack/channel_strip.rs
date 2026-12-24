//! Hochpass, Gate, EQ und Kompressor in einem.
//!
//! Signalweg: Hochpass und Tiefpass (je 12 dB je Oktave), Gate mit 40 dB Tiefe, vier EQ Baender
//! (Tiefen und Hoehen Kuhschwanz, zwei Mitten Glocken), Kompressor mit fester Anstiegszeit und
//! weichem Knie, Ausgang. Der Kanalzug setzt die vorhandenen Bausteine `Gate`, `Compressor`
//! und `StereoBiquad` zusammen und hat keine Latenz.
//!
//! Hochpass am unteren, Tiefpass am oberen und Gate am unteren Anschlag sind aus.

use super::amp::{FADE_SECS, SMOOTH_SECS, clean_input, db_to_lin, defaults, store, valid_rate};
use super::tape_echo::{Sweep, tune_now};
use super::{Param, RackEffect, Unit};
use crate::biquad::{Biquad, FilterKind, StereoBiquad};
use crate::compressor::Compressor;
use crate::effect::Effect;
use crate::gate::Gate;
use crate::sanitize::sanitize;
use crate::smooth::{Ramp, Smoothed, coef, ramp_len};
use std::f32::consts::FRAC_1_SQRT_2;

const LOW_CUT_HZ: (f32, f32) = (16.0, 400.0);
const HIGH_CUT_HZ: (f32, f32) = (2_000.0, 22_000.0);
const GATE_DB: (f32, f32) = (-80.0, 0.0);
/// Laenge der Stuecke, in denen das Gate rechnet.
const BLOCK: usize = 64;
/// Tiefe des Gates, laesst einen Rest stehen und klingt so weniger abgehackt.
const GATE_RANGE_DB: f32 = 40.0;
const MID_Q: f32 = 0.9;
const COMP_ATTACK_MS: f32 = 5.0;
const COMP_KNEE_DB: f32 = 6.0;

pub const PARAMS: [Param; 15] = [
    Param::log("Hochpass", LOW_CUT_HZ, 30.0, Unit::Hz),
    Param::log("Tiefpass", HIGH_CUT_HZ, HIGH_CUT_HZ.1, Unit::Hz),
    Param::linear("Gate", GATE_DB, GATE_DB.0, Unit::Db),
    Param::linear("Tiefen", (-15.0, 15.0), 0.0, Unit::Db),
    Param::log("Tiefen Freq", (30.0, 450.0), 100.0, Unit::Hz),
    Param::linear("Mitten 1", (-15.0, 15.0), 0.0, Unit::Db),
    Param::log("Mitten 1 Fq", (200.0, 2_500.0), 500.0, Unit::Hz),
    Param::linear("Mitten 2", (-15.0, 15.0), 0.0, Unit::Db),
    Param::log("Mitten 2 Fq", (600.0, 7_000.0), 3_000.0, Unit::Hz),
    Param::linear("Höhen", (-15.0, 15.0), 0.0, Unit::Db),
    Param::log("Höhen Freq", (1_500.0, 16_000.0), 8_000.0, Unit::Hz),
    Param::linear("Schwelle", (-48.0, 0.0), -18.0, Unit::Db),
    Param::log("Ratio", (1.0, 20.0), 3.0, Unit::None),
    Param::log("Release", (30.0, 2_000.0), 150.0, Unit::Ms),
    Param::linear("Ausgang", (-24.0, 12.0), 2.0, Unit::Db),
];

/// Filter, das sich weich zu und wegschalten laesst. Seine Frequenz gleitet, siehe [`Sweep`].
struct Switched {
    filters: [Biquad; 2],
    freq: Sweep,
    amount: Ramp,
}

impl Switched {
    fn new(sr: f32, kind: FilterKind) -> Self {
        Self {
            filters: [0, 1].map(|_| Biquad::new(sr, kind, 1_000.0, FRAC_1_SQRT_2, 0.0)),
            freq: Sweep::new(1_000.0, sr),
            amount: Ramp::new(0.0, ramp_len(FADE_SECS, sr)),
        }
    }

    fn set(&mut self, hz: f32, on: bool) {
        self.freq.set(hz);
        self.amount.set_target(if on { 1.0 } else { 0.0 });
    }

    fn tune(&mut self, hz: f32) {
        for f in &mut self.filters {
            tune_now(f, hz, FRAC_1_SQRT_2);
        }
    }

    fn snap(&mut self) {
        let hz = self.freq.snap();
        self.tune(hz);
        self.amount.snap();
    }

    fn reset(&mut self) {
        self.filters.iter_mut().for_each(Biquad::reset);
    }

    fn set_sample_rate(&mut self, sr: f32) {
        self.filters.iter_mut().for_each(|f| f.set_sample_rate(sr));
        let hz = self.freq.snap();
        self.freq = Sweep::new(hz, sr);
        self.tune(hz);
        self.amount = Ramp::new(self.amount.target(), ramp_len(FADE_SECS, sr));
    }

    fn tick(&mut self, x: [f32; 2]) -> [f32; 2] {
        if let Some(hz) = self.freq.tick() {
            self.tune(hz);
        }
        let amount = self.amount.tick();
        let [a, b] = &mut self.filters;
        let wet = [a.process_sample(x[0]), b.process_sample(x[1])];
        [0, 1].map(|i| x[i] + amount * (wet[i] - x[i]))
    }
}

/// Kanalzug, siehe Moduldoku.
pub struct ChannelStrip {
    sr: f32,
    values: [f32; PARAMS.len()],
    primed: bool,
    smooth_k: f32,
    low_cut: Switched,
    high_cut: Switched,
    gate: Gate,
    /// Anteil des Gates, 0 ist ausgeschaltet. Es blendet, statt schlagartig zu oeffnen.
    gate_mix: Smoothed,
    /// Tiefen, zwei Mitten, Hoehen.
    eq: [StereoBiquad; 4],
    comp: Compressor,
    output: Smoothed,
}

impl ChannelStrip {
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_rate(sample_rate).unwrap_or(48_000.0);
        let band = |kind| StereoBiquad::new(sr, kind, 1_000.0, FRAC_1_SQRT_2, 0.0);
        let mut gate = Gate::new(sr);
        gate.set_attack_ms(0.5);
        gate.set_hold_ms(40.0);
        gate.set_release_ms(200.0);
        gate.set_range_db(GATE_RANGE_DB);
        let mut comp = Compressor::new(sr);
        comp.set_attack_ms(COMP_ATTACK_MS);
        comp.set_knee_db(COMP_KNEE_DB);
        let mut fx = Self {
            sr,
            values: defaults(&PARAMS),
            primed: false,
            smooth_k: 1.0,
            low_cut: Switched::new(sr, FilterKind::HighPass),
            high_cut: Switched::new(sr, FilterKind::LowPass),
            gate,
            gate_mix: Smoothed::new(0.0),
            eq: [
                band(FilterKind::LowShelf),
                band(FilterKind::Peak),
                band(FilterKind::Peak),
                band(FilterKind::HighShelf),
            ],
            comp,
            output: Smoothed::new(1.0),
        };
        fx.update();
        fx
    }

    fn update(&mut self) {
        let [
            low_cut,
            high_cut,
            gate,
            low,
            low_hz,
            mid1,
            mid1_hz,
            mid2,
            mid2_hz,
            high,
            high_hz,
            threshold,
            ratio,
            release,
            output,
        ] = self.values;
        let jump = !self.primed;
        self.smooth_k = coef(SMOOTH_SECS, self.sr);
        self.low_cut.set(low_cut, low_cut > LOW_CUT_HZ.0);
        self.high_cut.set(high_cut, high_cut < HIGH_CUT_HZ.1);
        let gated = gate > GATE_DB.0;
        if gated {
            self.gate.set_threshold_db(gate);
        }
        self.gate_mix
            .set(if gated { 1.0 } else { 0.0 }, 0.0, 1.0, jump);
        let [a, b, c, d] = &mut self.eq;
        a.set_params(low_hz, FRAC_1_SQRT_2, low);
        b.set_params(mid1_hz, MID_Q, mid1);
        c.set_params(mid2_hz, MID_Q, mid2);
        d.set_params(high_hz, FRAC_1_SQRT_2, high);
        self.comp.set_threshold_db(threshold);
        self.comp.set_ratio(ratio);
        self.comp.set_release_ms(release);
        self.output.set(db_to_lin(output), 0.0, 10.0, jump);
        if jump {
            self.snap();
        }
    }

    fn snap(&mut self) {
        self.low_cut.snap();
        self.high_cut.snap();
        self.eq.iter_mut().for_each(StereoBiquad::snap);
        self.gate.reset();
        self.gate_mix.snap();
        self.output.snap();
    }
}

impl Effect for ChannelStrip {
    fn reset(&mut self) {
        self.low_cut.reset();
        self.high_cut.reset();
        self.eq.iter_mut().for_each(Effect::reset);
        self.comp.reset();
        self.primed = false;
        self.snap();
    }

    fn set_sample_rate(&mut self, sr: f32) {
        let Some(sr) = valid_rate(sr) else { return };
        self.sr = sr;
        self.low_cut.set_sample_rate(sr);
        self.high_cut.set_sample_rate(sr);
        self.gate.set_sample_rate(sr);
        self.eq.iter_mut().for_each(|f| f.set_sample_rate(sr));
        self.comp.set_sample_rate(sr);
        self.reset();
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        let n = left.len().min(right.len());
        let (left, right) = (&mut left[..n], &mut right[..n]);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let x = self.low_cut.tick([clean_input(*l), clean_input(*r)]);
            [*l, *r] = self.high_cut.tick(x);
        }
        for (l, r) in left.chunks_mut(BLOCK).zip(right.chunks_mut(BLOCK)) {
            let (mut gl, mut gr) = ([0.0; BLOCK], [0.0; BLOCK]);
            let (gl, gr) = (&mut gl[..l.len()], &mut gr[..r.len()]);
            gl.copy_from_slice(l);
            gr.copy_from_slice(r);
            self.gate.process(gl, gr);
            let wet = gl.iter().zip(gr.iter());
            for ((l, r), (gl, gr)) in l.iter_mut().zip(r.iter_mut()).zip(wet) {
                let mix = self.gate_mix.next(self.smooth_k);
                *l += mix * (gl - *l);
                *r += mix * (gr - *r);
            }
        }
        for f in &mut self.eq {
            f.process(left, right);
        }
        self.comp.process(left, right);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let out = self.output.next(self.smooth_k);
            *l = sanitize(*l * out);
            *r = sanitize(*r * out);
        }
    }
}

impl RackEffect for ChannelStrip {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        if store(&PARAMS, &mut self.values, index, value) {
            self.update();
        }
    }

    fn reduction_db(&self) -> Option<f32> {
        // Nur der Kompressor: das Gate stuende sonst in jeder Pause auf vollem Ausschlag.
        Some(self.comp.gain_reduction_db())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::amp::tests::{assert_no_clicks, default_level_change, render, scaled};
    use crate::rack::checks;
    use crate::testutil::{SR, gain_db_at, noise, rms, sine, to_db};

    /// Alles aus, dazu die genannten Regler.
    fn open(settings: &[(usize, f32)]) -> ChannelStrip {
        let mut fx = ChannelStrip::new(SR);
        fx.set_param(0, LOW_CUT_HZ.0);
        fx.set_param(12, 1.0);
        fx.set_param(14, 0.0);
        settings.iter().for_each(|(i, v)| fx.set_param(*i, *v));
        fx
    }

    fn at(settings: &[(usize, f32)], freq: f32) -> f32 {
        gain_db_at(&mut open(settings), freq)
    }

    /// Pegel am Ende eines Sinus mit `db` Spitze, gegen den Eingang.
    fn change_db(fx: &mut ChannelStrip, db: f32) -> f32 {
        let input = scaled(&sine(1_000.0, 24_000), db_to_lin(db));
        let out = render(fx, &input);
        to_db(rms(&out[19_200..]) / rms(&input[19_200..]))
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(ChannelStrip::new(sr)));
    }

    #[test]
    fn everything_off_is_transparent_and_without_latency() {
        let input = scaled(&noise(2_000, 5), 0.9);
        let out = render(&mut open(&[]), &input);
        for (a, b) in input.iter().zip(&out) {
            assert!((a - b).abs() < 1e-6);
        }
        assert_eq!(ChannelStrip::new(SR).latency_samples(), 0);
    }

    #[test]
    fn cut_filters_fall_by_12_db_per_octave() {
        let low = |f| at(&[(0, 200.0)], f);
        assert!((low(200.0) + 3.0).abs() < 0.3);
        assert!((low(50.0) - low(25.0) - 12.0).abs() < 1.0);
        let high = |f| at(&[(1, 3_000.0)], f);
        assert!((high(3_000.0) + 3.0).abs() < 0.3);
        assert!(high(12_000.0) < -23.0);
    }

    #[test]
    fn each_band_moves_its_own_range() {
        for (gain, freq, hz, probe) in [
            (3, 4, 150.0, 30.0),
            (5, 6, 800.0, 800.0),
            (7, 8, 4_000.0, 4_000.0),
            (9, 10, 5_000.0, 18_000.0),
        ] {
            let boosted = at(&[(gain, 10.0), (freq, hz)], probe);
            assert!((boosted - 10.0).abs() < 0.7, "{gain}: {boosted}");
            let far = if hz < 1_000.0 { 15_000.0 } else { 100.0 };
            assert!(at(&[(gain, 10.0), (freq, hz)], far).abs() < 0.5);
        }
    }

    #[test]
    fn gate_closes_below_its_threshold_only() {
        let gated = |db| change_db(&mut open(&[(2, -40.0)]), db);
        assert!(gated(-20.0).abs() < 0.1);
        assert!(
            (gated(-60.0) + GATE_RANGE_DB).abs() < 1.0,
            "{}",
            gated(-60.0)
        );
        assert!(change_db(&mut open(&[]), -90.0).abs() < 0.1);
    }

    #[test]
    fn compressor_follows_threshold_and_ratio() {
        let squeezed = |db| change_db(&mut open(&[(11, -30.0), (12, 4.0)]), db);
        // 20 dB ueber der Schwelle bei 4:1 sind 15 dB weniger, die Rueckstellung nimmt etwas weg.
        assert!((squeezed(-10.0) + 15.0).abs() < 1.5, "{}", squeezed(-10.0));
        assert!(squeezed(-40.0).abs() < 0.1);
    }

    #[test]
    fn default_keeps_the_level() {
        let change = default_level_change(&mut ChannelStrip::new(SR));
        assert!(change.abs() < 3.0, "{change}");
    }

    #[test]
    fn turning_controls_does_not_click() {
        assert_no_clicks(ChannelStrip::new, 0.02);
    }
}
