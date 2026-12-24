//! Stereo Chorus: zwei oder drei modulierte Verzoegerungen pro Seite.
//!
//! Jeder Kanal hat eine Leitung mit mehreren Abgriffen. Jeder Abgriff wird
//! von einem Sinus LFO moduliert, die Phasen der Stimmen sind gleichmaessig
//! verteilt, jede Stimme hat eine leicht andere Grundverzoegerung. Die Phase
//! der rechten Seite liegt je nach Breite bis zu einen halben Zyklus hinter
//! der linken. Die Breite mischt ausserdem die Seiten: bei 0 bekommen beide
//! Ausgaenge das gleiche Wetsignal, bei 1 jede Seite nur ihr eigenes.
//!
//! Das Wetsignal ist der Mittelwert der Abgriffe, nur dieser laeuft in die
//! Rueckkopplung. Der Puffer wird im Konstruktor fuer 50 ms bei der maximalen
//! Abtastrate angelegt, danach allokiert nichts mehr. Die Lesestelle ist linear
//! interpoliert, das daempft bei hohen Frequenzen leicht.

use crate::effect::{Effect, prefaulted_line};
use crate::sanitize::sanitize;
use crate::smooth::{Smoothed, Switched, clamp_finite, coef, ramp_len};
use std::f32::consts::TAU;

/// Laenge der Leitungen in Millisekunden.
const BUFFER_MS: f32 = 50.0;
/// Groesste mittlere Verzoegerung in Millisekunden.
const MAX_DELAY_MS: f32 = 30.0;
/// Ausschlag des LFO in Millisekunden bei Tiefe 1.
const MAX_DEPTH_MS: f32 = 6.0;
/// Obergrenze der Rueckkopplung (Betrag).
const MAX_FEEDBACK: f32 = 0.8;
/// Faktor auf die Grundverzoegerung pro Stimme.
const VOICE_SCALE: [f32; 3] = [1.0, 1.17, 0.87];
/// Zeitkonstante der Parameterglaettung in Sekunden.
const SMOOTH_SECS: f32 = 0.02;
/// Dauer jeder Blende beim Wechsel eines Wahlwerts in Sekunden.
const SWITCH_SECS: f32 = 0.008;
const MIN_SR: f32 = 8_000.0;

/// Stereo Chorus mit zwei oder drei Stimmen pro Seite.
pub struct Chorus {
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write: usize,
    sample_rate: f32,
    max_sample_rate: f32,
    smooth_k: f32,
    primed: bool,
    phase: f32,
    voices: Switched<usize>,
    rate: Smoothed,
    depth: Smoothed,
    delay_ms: Smoothed,
    feedback: Smoothed,
    mix: Smoothed,
    spread: Smoothed,
}

/// Liest `delay` Samples zurueck mit linearer Interpolation.
fn read_frac(buf: &[f32], write: usize, delay: f32) -> f32 {
    let len = buf.len();
    let whole = delay as usize;
    let frac = delay - whole as f32;
    let at = |back: usize| {
        buf.get((write + len - back % len) % len)
            .copied()
            .unwrap_or(0.0)
    };
    let a = at(whole);
    let b = at(whole + 1);
    a + (b - a) * frac
}

impl Chorus {
    /// Legt die Puffer fuer `max_sample_rate` an.
    pub fn new(sample_rate: f32, max_sample_rate: f32) -> Self {
        let max_sample_rate = clamp_finite(48_000.0, max_sample_rate, MIN_SR, 768_000.0);
        let len = (BUFFER_MS * max_sample_rate / 1000.0).ceil() as usize + 4;
        let mut fx = Self {
            buf_l: prefaulted_line(len),
            buf_r: prefaulted_line(len),
            write: 0,
            sample_rate: 48_000.0,
            max_sample_rate,
            smooth_k: 0.0,
            primed: false,
            phase: 0.0,
            voices: Switched::new(3, 1),
            rate: Smoothed::new(0.8),
            depth: Smoothed::new(0.5),
            delay_ms: Smoothed::new(12.0),
            feedback: Smoothed::new(0.0),
            mix: Smoothed::new(0.5),
            spread: Smoothed::new(1.0),
        };
        fx.set_sample_rate(sample_rate);
        fx
    }

    /// LFO Rate in Hz, 0.05 bis 10.
    pub fn set_rate_hz(&mut self, hz: f32) {
        self.rate.set(hz, 0.05, 10.0, !self.primed);
    }

    /// Modulationstiefe, 0 bis 1.
    pub fn set_depth(&mut self, depth: f32) {
        self.depth.set(depth, 0.0, 1.0, !self.primed);
    }

    /// Mittlere Verzoegerung in Millisekunden, 5 bis 30.
    pub fn set_delay_ms(&mut self, ms: f32) {
        self.delay_ms.set(ms, 5.0, MAX_DELAY_MS, !self.primed);
    }

    /// Rueckkopplung, -0.8 bis 0.8.
    pub fn set_feedback(&mut self, feedback: f32) {
        self.feedback
            .set(feedback, -MAX_FEEDBACK, MAX_FEEDBACK, !self.primed);
    }

    /// Mischung, 0 trocken bis 1 nur Effekt.
    pub fn set_mix(&mut self, mix: f32) {
        self.mix.set(mix, 0.0, 1.0, !self.primed);
    }

    /// Stereo Breite, 0 mono bis 1 voll gespreizt.
    pub fn set_spread(&mut self, spread: f32) {
        self.spread.set(spread, 0.0, 1.0, !self.primed);
    }

    /// Stimmen pro Seite, begrenzt auf 2 oder 3.
    pub fn set_voices(&mut self, voices: usize) {
        self.voices.set(voices.clamp(2, 3), !self.primed);
    }

    /// Aktuelle Zahl der Stimmen pro Seite.
    pub fn voices(&self) -> usize {
        self.voices.wanted()
    }

    fn snap_all(&mut self) {
        self.rate.snap();
        self.depth.snap();
        self.delay_ms.snap();
        self.feedback.snap();
        self.mix.snap();
        self.spread.snap();
        self.voices.snap();
    }
}

impl Effect for Chorus {
    fn reset(&mut self) {
        self.buf_l.fill(0.0);
        self.buf_r.fill(0.0);
        self.write = 0;
        self.phase = 0.0;
        self.primed = false;
        self.snap_all();
    }

    fn set_sample_rate(&mut self, sr: f32) {
        self.sample_rate = clamp_finite(self.sample_rate, sr, MIN_SR, self.max_sample_rate);
        self.smooth_k = coef(SMOOTH_SECS, self.sample_rate);
        self.voices.set_len(ramp_len(SWITCH_SECS, self.sample_rate));
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        let len = self.buf_l.len();
        let max_delay = (len - 3) as f32;
        let ms_to_samples = self.sample_rate / 1000.0;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let in_l = sanitize(*l);
            let in_r = sanitize(*r);
            let k = self.smooth_k;
            let rate = self.rate.next(k);
            let depth_ms = self.depth.next(k) * MAX_DEPTH_MS;
            let base = self.delay_ms.next(k);
            let fb = self.feedback.next(k);
            let (share, _) = self.voices.tick();
            let voices = self.voices.get();
            let inv_voices = 1.0 / voices as f32;
            let mix = self.mix.next(k) * share;
            let spread = self.spread.next(k);

            let side_offset = 0.5 * spread;
            let (mut wet_l, mut wet_r) = (0.0f32, 0.0f32);
            for (v, scale) in VOICE_SCALE.iter().take(voices).enumerate() {
                let p = self.phase + v as f32 * inv_voices;
                let lfo_l = ((p).fract() * TAU).sin();
                let lfo_r = ((p + side_offset).fract() * TAU).sin();
                let centre = base * scale;
                let d_l = ((centre + depth_ms * lfo_l) * ms_to_samples).clamp(1.0, max_delay);
                let d_r = ((centre + depth_ms * lfo_r) * ms_to_samples).clamp(1.0, max_delay);
                wet_l += read_frac(&self.buf_l, self.write, d_l);
                wet_r += read_frac(&self.buf_r, self.write, d_r);
            }
            wet_l *= inv_voices;
            wet_r *= inv_voices;
            self.phase = (self.phase + rate / self.sample_rate).fract();

            if let Some(slot) = self.buf_l.get_mut(self.write) {
                *slot = sanitize(in_l + wet_l * fb * share);
            }
            if let Some(slot) = self.buf_r.get_mut(self.write) {
                *slot = sanitize(in_r + wet_r * fb * share);
            }
            self.write = (self.write + 1) % len;

            // Breite: bei 0 hoeren beide Seiten die Summe, bei 1 jede ihre eigene.
            let own = 0.5 + 0.5 * spread;
            let out_l = wet_l * own + wet_r * (1.0 - own);
            let out_r = wet_r * own + wet_l * (1.0 - own);
            *l = sanitize(in_l * (1.0 - mix) + out_l * mix);
            *r = sanitize(in_r * (1.0 - mix) + out_r * mix);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, noise, rms, sine};

    fn run(fx: &mut Chorus, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut l = input.to_vec();
        let mut r = input.to_vec();
        fx.process(&mut l, &mut r);
        (l, r)
    }

    /// Effektivwert in aufeinanderfolgenden 20 ms Fenstern nach dem Einschwingen.
    fn windowed_rms(x: &[f32]) -> Vec<f32> {
        x[9600..].chunks(960).map(rms).collect()
    }

    #[test]
    fn mix_zero_is_dry() {
        let mut fx = Chorus::new(SR, SR);
        fx.set_mix(0.0);
        let input = noise(4800, 7);
        let (l, r) = run(&mut fx, &input);
        assert_eq!(l, input);
        assert_eq!(r, input);
    }

    #[test]
    fn output_is_finite_and_bounded() {
        for voices in [2, 3] {
            for fb in [-0.8, 0.0, 0.8] {
                let mut fx = Chorus::new(SR, SR);
                fx.set_voices(voices);
                fx.set_feedback(fb);
                fx.set_depth(1.0);
                fx.set_rate_hz(5.0);
                let (l, r) = run(&mut fx, &sine(440.0, 48_000));
                assert!(l.iter().chain(&r).all(|v| v.is_finite()));
                let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
                assert!(peak < 6.0, "voices {voices} fb {fb}: peak {peak}");
            }
        }
    }

    #[test]
    fn without_feedback_output_stays_below_input_peak_times_two() {
        let mut fx = Chorus::new(SR, SR);
        fx.set_feedback(0.0);
        let (l, r) = run(&mut fx, &noise(48_000, 9));
        assert!(l.iter().chain(&r).all(|v| v.abs() <= 2.0));
    }

    #[test]
    fn nan_input_gives_finite_output() {
        let mut fx = Chorus::new(SR, SR);
        let mut l = vec![f32::NAN; 512];
        let mut r = vec![f32::NEG_INFINITY; 512];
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
        let mut a = Chorus::new(SR, SR);
        let mut b = Chorus::new(SR, SR);
        b.set_rate_hz(f32::NAN);
        b.set_depth(f32::INFINITY);
        b.set_delay_ms(f32::NAN);
        b.set_feedback(f32::NAN);
        b.set_mix(f32::NAN);
        b.set_spread(f32::NAN);
        b.set_sample_rate(f32::NAN);
        assert_eq!(run(&mut a, &input), run(&mut b, &input));
    }

    #[test]
    fn modulation_varies_the_delay() {
        let input = sine(1500.0, 48_000);
        let spread = |depth: f32| {
            let mut fx = Chorus::new(SR, SR);
            fx.set_voices(2);
            fx.set_mix(1.0);
            fx.set_feedback(0.0);
            fx.set_spread(0.0);
            fx.set_rate_hz(2.0);
            fx.set_depth(depth);
            let (l, _) = run(&mut fx, &input);
            let w = windowed_rms(&l);
            let max = w.iter().cloned().fold(f32::MIN, f32::max);
            let min = w.iter().cloned().fold(f32::MAX, f32::min);
            max - min
        };
        assert!(spread(0.0) < 0.01, "static: {}", spread(0.0));
        assert!(spread(1.0) > 0.1, "modulated: {}", spread(1.0));
    }

    #[test]
    fn spread_widens_the_stereo_image() {
        let input = sine(440.0, 24_000);
        let diff = |spread: f32| {
            let mut fx = Chorus::new(SR, SR);
            fx.set_mix(1.0);
            fx.set_spread(spread);
            let (l, r) = run(&mut fx, &input);
            l.iter().zip(&r).map(|(a, b)| (a - b).abs()).sum::<f32>() / l.len() as f32
        };
        assert_eq!(diff(0.0), 0.0);
        assert!(diff(1.0) > 0.01);
    }

    #[test]
    fn voices_are_limited_to_two_or_three() {
        let mut fx = Chorus::new(SR, SR);
        fx.set_voices(1);
        assert_eq!(fx.voices(), 2);
        fx.set_voices(9);
        assert_eq!(fx.voices(), 3);
        fx.set_voices(2);
        assert_eq!(fx.voices(), 2);
    }

    #[test]
    fn reset_clears_state() {
        let mut fx = Chorus::new(SR, SR);
        fx.set_feedback(0.8);
        run(&mut fx, &noise(4800, 5));
        fx.reset();
        let (l, r) = run(&mut fx, &vec![0.0; 4800]);
        assert!(l.iter().chain(&r).all(|v| *v == 0.0));
    }
}
