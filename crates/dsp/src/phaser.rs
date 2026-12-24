//! Phaser aus 4, 6, 8 oder 12 Allpass Stufen mit Rueckkopplung.
//!
//! Jede Stufe ist ein Allpass erster Ordnung `(a + z^-1) / (1 + a z^-1)` mit
//! `a = (tan(pi f / sr) - 1) / (tan(pi f / sr) + 1)`. Dessen Phase faellt von
//! 0 auf -180 Grad, bei `f` sind es -90 Grad. Mischt man das Signal der
//! Kette zum Original, loeschen sich beide dort aus, wo die Gesamtphase ein
//! ungerades Vielfaches von 180 Grad ist: pro zwei Stufen entsteht eine
//! Kerbe. Ein Sinus LFO verschiebt `f` um bis zu zwei Oktaven um die
//! Mittenfrequenz. Die Rueckkopplung fuehrt den Ausgang der Kette (um ein
//! Sample verzoegert) auf den Eingang zurueck und betont die Kerben als
//! Resonanzen. Der rechte LFO ist um bis zu einen halben Zyklus versetzt.
//!
//! Alle Zustaende liegen im Konstruktor, danach gibt es keine Allokation.

use crate::effect::Effect;
use crate::sanitize::sanitize;
use crate::smooth::{Smoothed, Switched, clamp_finite, coef, ramp_len};
use std::f32::consts::{PI, TAU};

/// Groesste Stufenzahl.
const MAX_STAGES: usize = 12;
/// Erlaubte Stufenzahlen.
const STAGE_CHOICES: [usize; 4] = [4, 6, 8, 12];
/// Ausschlag des LFO in Oktaven bei Tiefe 1.
const SWING_OCTAVES: f32 = 2.0;
/// Obergrenze der Rueckkopplung (Betrag).
const MAX_FEEDBACK: f32 = 0.95;
/// Zeitkonstante der Parameterglaettung in Sekunden.
const SMOOTH_SECS: f32 = 0.02;
/// Dauer jeder Blende beim Wechsel eines Wahlwerts in Sekunden.
const SWITCH_SECS: f32 = 0.008;
const MIN_SR: f32 = 8_000.0;

/// Zustand eines Kanals: Speicher jeder Stufe und letzte Rueckkopplung.
#[derive(Clone, Copy)]
struct Channel {
    z: [f32; MAX_STAGES],
    last: f32,
}

impl Channel {
    const CLEAR: Self = Self {
        z: [0.0; MAX_STAGES],
        last: 0.0,
    };

    /// Ein Sample durch die Kette. `a` ist der Allpass Koeffizient.
    fn tick(&mut self, x: f32, a: f32, stages: usize, fb: f32) -> f32 {
        let mut v = sanitize(x + self.last * fb);
        for z in self.z.iter_mut().take(stages) {
            // Transponierte Form: y = a v + z, z' = v - a y.
            let y = a * v + *z;
            *z = sanitize(v - a * y);
            v = sanitize(y);
        }
        self.last = v;
        v
    }
}

/// Stereo Phaser mit LFO und Rueckkopplung.
pub struct Phaser {
    sample_rate: f32,
    max_sample_rate: f32,
    smooth_k: f32,
    primed: bool,
    phase: f32,
    stages: Switched<usize>,
    left: Channel,
    right: Channel,
    rate: Smoothed,
    depth: Smoothed,
    /// Mittenfrequenz als Zweierlogarithmus, so gleitet sie in jeder Lage gleich schnell.
    center: Smoothed,
    feedback: Smoothed,
    mix: Smoothed,
    offset: Smoothed,
}

impl Phaser {
    /// Legt den Phaser an. `max_sample_rate` begrenzt spaetere Aenderungen.
    pub fn new(sample_rate: f32, max_sample_rate: f32) -> Self {
        let max_sample_rate = clamp_finite(48_000.0, max_sample_rate, MIN_SR, 768_000.0);
        let mut fx = Self {
            sample_rate: 48_000.0,
            max_sample_rate,
            smooth_k: 0.0,
            primed: false,
            phase: 0.0,
            stages: Switched::new(STAGE_CHOICES[0], 1),
            left: Channel::CLEAR,
            right: Channel::CLEAR,
            rate: Smoothed::new(0.4),
            depth: Smoothed::new(0.7),
            center: Smoothed::new(1000.0f32.log2()),
            feedback: Smoothed::new(0.3),
            mix: Smoothed::new(0.5),
            offset: Smoothed::new(0.5),
        };
        fx.set_sample_rate(sample_rate);
        fx
    }

    /// LFO Rate in Hz, 0.01 bis 20.
    pub fn set_rate_hz(&mut self, hz: f32) {
        self.rate.set(hz, 0.01, 20.0, !self.primed);
    }

    /// Modulationstiefe, 0 bis 1 (bis zu zwei Oktaven Ausschlag).
    pub fn set_depth(&mut self, depth: f32) {
        self.depth.set(depth, 0.0, 1.0, !self.primed);
    }

    /// Mittenfrequenz der Kerben in Hz, 100 bis 8000.
    pub fn set_center_hz(&mut self, hz: f32) {
        if !hz.is_finite() {
            return;
        }
        let (lo, hi) = (100.0f32.log2(), 8_000.0f32.log2());
        let pitch = hz.clamp(100.0, 8_000.0).log2();
        self.center.set(pitch, lo, hi, !self.primed);
    }

    /// Rueckkopplung, -0.95 bis 0.95.
    pub fn set_feedback(&mut self, feedback: f32) {
        self.feedback
            .set(feedback, -MAX_FEEDBACK, MAX_FEEDBACK, !self.primed);
    }

    /// Mischung, 0 trocken bis 1 nur Effekt.
    pub fn set_mix(&mut self, mix: f32) {
        self.mix.set(mix, 0.0, 1.0, !self.primed);
    }

    /// Phasenversatz des rechten LFO, 0 bis 1 (1 entspricht einem halben Zyklus).
    pub fn set_stereo_offset(&mut self, offset: f32) {
        self.offset.set(offset, 0.0, 1.0, !self.primed);
    }

    /// Zahl der Stufen. Es gelten 4, 6, 8 und 12, andere Werte werden auf die
    /// naechste kleinere Auswahl gerundet (mindestens 4).
    pub fn set_stages(&mut self, stages: usize) {
        let stages = STAGE_CHOICES
            .iter()
            .rev()
            .copied()
            .find(|&s| s <= stages)
            .unwrap_or(STAGE_CHOICES[0]);
        self.stages.set(stages, !self.primed);
    }

    /// Aktuelle Zahl der Stufen.
    pub fn stages(&self) -> usize {
        self.stages.wanted()
    }

    fn snap_all(&mut self) {
        self.rate.snap();
        self.depth.snap();
        self.center.snap();
        self.feedback.snap();
        self.mix.snap();
        self.offset.snap();
        self.stages.snap();
    }
}

/// Allpass Koeffizient fuer die Frequenz `hz`.
fn allpass_coef(hz: f32, sr: f32) -> f32 {
    let t = (PI * hz.clamp(10.0, sr * 0.45) / sr).tan();
    (t - 1.0) / (t + 1.0)
}

impl Effect for Phaser {
    fn reset(&mut self) {
        self.left = Channel::CLEAR;
        self.right = Channel::CLEAR;
        self.phase = 0.0;
        self.primed = false;
        self.snap_all();
    }

    fn set_sample_rate(&mut self, sr: f32) {
        self.sample_rate = clamp_finite(self.sample_rate, sr, MIN_SR, self.max_sample_rate);
        self.smooth_k = coef(SMOOTH_SECS, self.sample_rate);
        self.stages.set_len(ramp_len(SWITCH_SECS, self.sample_rate));
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let in_l = sanitize(*l);
            let in_r = sanitize(*r);
            let k = self.smooth_k;
            let rate = self.rate.next(k);
            let depth = self.depth.next(k);
            let center = self.center.next(k);
            let fb = self.feedback.next(k);
            let (share, _) = self.stages.tick();
            let stages = self.stages.get();
            let mix = self.mix.next(k) * share;
            let offset = self.offset.next(k) * 0.5;

            let lfo_l = (self.phase * TAU).sin();
            let lfo_r = ((self.phase + offset).fract() * TAU).sin();
            self.phase = (self.phase + rate / self.sample_rate).fract();

            let f_l = (center + SWING_OCTAVES * depth * lfo_l).exp2();
            let f_r = (center + SWING_OCTAVES * depth * lfo_r).exp2();
            let a_l = allpass_coef(f_l, self.sample_rate);
            let a_r = allpass_coef(f_r, self.sample_rate);

            let wet_l = self.left.tick(in_l, a_l, stages, fb);
            let wet_r = self.right.tick(in_r, a_r, stages, fb);
            *l = sanitize(in_l * (1.0 - mix) + wet_l * mix);
            *r = sanitize(in_r * (1.0 - mix) + wet_r * mix);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, gain_db_at, noise, notch_freq, sine, turn_click};

    fn run(fx: &mut Phaser, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut l = input.to_vec();
        let mut r = input.to_vec();
        fx.process(&mut l, &mut r);
        (l, r)
    }

    fn static_phaser(stages: usize) -> Phaser {
        let mut fx = Phaser::new(SR, SR);
        fx.set_stages(stages);
        fx.set_depth(0.0);
        fx.set_feedback(0.0);
        fx.set_mix(0.5);
        fx.set_center_hz(1000.0);
        fx
    }

    #[test]
    fn mix_zero_is_dry() {
        let mut fx = Phaser::new(SR, SR);
        fx.set_mix(0.0);
        let input = noise(4800, 7);
        let (l, r) = run(&mut fx, &input);
        assert_eq!(l, input);
        assert_eq!(r, input);
    }

    #[test]
    fn stage_count_is_limited_to_allowed_values() {
        let mut fx = Phaser::new(SR, SR);
        for (asked, got) in [
            (4, 4),
            (6, 6),
            (8, 8),
            (12, 12),
            (1, 4),
            (5, 4),
            (7, 6),
            (99, 12),
        ] {
            fx.set_stages(asked);
            assert_eq!(fx.stages(), got, "asked {asked}");
        }
    }

    #[test]
    fn notches_appear_in_the_frequency_response() {
        for (stages, notches) in [(4, 2), (8, 4), (12, 6)] {
            let mut fx = static_phaser(stages);
            let mut dips = 0;
            let mut prev_below = false;
            let mut f = 40.0f32;
            while f < 12_000.0 {
                let below = gain_db_at(&mut fx, f) < -12.0;
                if below && !prev_below {
                    dips += 1;
                }
                prev_below = below;
                f *= 1.04;
            }
            assert_eq!(dips, notches, "{stages} stages");
            // Weit unterhalb der Kerben bleibt das Signal unveraendert.
            assert!(gain_db_at(&mut fx, 20.0).abs() < 1.0);
        }
    }

    #[test]
    fn centre_frequency_moves_the_notches() {
        let probe = |center: f32| {
            let mut fx = static_phaser(4);
            fx.set_center_hz(center);
            let input = noise(24_000, 5);
            let (out, _) = run(&mut fx, &input);
            notch_freq(&input[12_000..], &out[12_000..], 50.0, 20_000.0, 20.0)
        };
        let low = probe(500.0);
        let high = probe(2000.0);
        assert!(high > low * 2.0, "{low} Hz, {high} Hz");
    }

    #[test]
    fn notches_move_with_the_lfo() {
        let mut fx = Phaser::new(SR, SR);
        fx.set_stages(4);
        fx.set_feedback(0.0);
        fx.set_mix(0.5);
        fx.set_center_hz(1000.0);
        fx.set_depth(1.0);
        fx.set_rate_hz(1.0);
        let input = noise(48_000, 11);
        let (out, _) = run(&mut fx, &input);
        // Sinus Phase 0.25 (Sample 12000): Frequenz oben, Phase 0.75: unten.
        let win = |c: usize| c - 2048..c + 2048;
        let high = notch_freq(&input[win(12_000)], &out[win(12_000)], 50.0, 20_000.0, 20.0);
        let low = notch_freq(&input[win(36_000)], &out[win(36_000)], 50.0, 20_000.0, 20.0);
        assert!(high > low * 2.0, "low {low} Hz, high {high} Hz");
    }

    #[test]
    fn stereo_offset_decorrelates_the_channels() {
        let input = noise(24_000, 13);
        let diff = |offset: f32| {
            let mut fx = Phaser::new(SR, SR);
            fx.set_depth(1.0);
            fx.set_rate_hz(2.0);
            fx.set_stereo_offset(offset);
            let (l, r) = run(&mut fx, &input);
            l.iter().zip(&r).map(|(a, b)| (a - b).abs()).sum::<f32>() / l.len() as f32
        };
        assert_eq!(diff(0.0), 0.0);
        assert!(diff(0.5) > 0.05);
    }

    #[test]
    fn feedback_deepens_the_resonance() {
        let peak = |fb: f32| {
            let mut fx = static_phaser(4);
            fx.set_feedback(fb);
            let mut best = f32::MIN;
            let mut f = 100.0f32;
            while f < 8000.0 {
                best = best.max(gain_db_at(&mut fx, f));
                f *= 1.05;
            }
            best
        };
        assert!(peak(0.8) > peak(0.0) + 3.0);
    }

    #[test]
    fn output_is_finite_and_bounded() {
        for stages in [4, 12] {
            for fb in [-0.95, 0.95] {
                let mut fx = Phaser::new(SR, SR);
                fx.set_stages(stages);
                fx.set_feedback(fb);
                fx.set_depth(1.0);
                fx.set_rate_hz(8.0);
                let (l, r) = run(&mut fx, &sine(300.0, 48_000));
                assert!(l.iter().chain(&r).all(|v| v.is_finite()));
                let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
                assert!(peak < 25.0, "{stages} stages fb {fb}: {peak}");
            }
        }
    }

    #[test]
    fn nan_input_gives_finite_output() {
        let mut fx = Phaser::new(SR, SR);
        fx.set_feedback(0.9);
        let mut l = vec![f32::NAN; 512];
        let mut r = vec![f32::INFINITY; 512];
        fx.process(&mut l, &mut r);
        let (l2, r2) = run(&mut fx, &sine(440.0, 2048));
        assert!(
            l.iter()
                .chain(&r)
                .chain(&l2)
                .chain(&r2)
                .all(|v| v.is_finite())
        );
    }

    #[test]
    fn nan_params_are_ignored() {
        let input = noise(4800, 3);
        let mut a = Phaser::new(SR, SR);
        let mut b = Phaser::new(SR, SR);
        b.set_rate_hz(f32::NAN);
        b.set_depth(f32::INFINITY);
        b.set_center_hz(f32::NAN);
        b.set_feedback(f32::NAN);
        b.set_mix(f32::NAN);
        b.set_stereo_offset(f32::NAN);
        b.set_sample_rate(f32::NAN);
        assert_eq!(run(&mut a, &input), run(&mut b, &input));
    }

    #[test]
    fn reset_clears_state() {
        let mut fx = Phaser::new(SR, SR);
        fx.set_feedback(0.9);
        run(&mut fx, &noise(4800, 5));
        fx.reset();
        let (l, r) = run(&mut fx, &vec![0.0; 4800]);
        assert!(l.iter().chain(&r).all(|v| *v == 0.0));
    }

    #[test]
    fn jumping_the_center_does_not_click() {
        for hz in [41.3, 223.7] {
            let make = || {
                let mut fx = Phaser::new(SR, SR);
                fx.set_feedback(0.7);
                fx.set_stages(12);
                fx.set_mix(1.0);
                fx
            };
            let click = turn_click(make, |fx, t| fx.set_center_hz(100.0 * 80f32.powf(t)), hz);
            assert!(click < 1.0, "{hz} Hz: {click}");
        }
    }
}
