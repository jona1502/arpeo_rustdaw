//! Flanger: kurze, modulierte Verzoegerung mit Rueckkopplung (auch negativ).
//!
//! Jeder Kanal hat eine eigene Verzoegerungsleitung mit linear interpolierter
//! Lesestelle. Ein Sinus LFO verschiebt die Verzoegerung um die einstellbare
//! Mitte (`delay_ms * (1 +- 0.9 * depth)`). Bei Mischung 0.5 und ohne
//! Rueckkopplung entsteht ein Kammfilter, dessen erste Kerbe bei
//! `1 / (2 * Verzoegerung)` liegt und mit dem LFO wandert. Positive
//! Rueckkopplung betont die Kammspitzen bei `k / Verzoegerung`, negative die
//! dazwischen. Die LFO Rate ist frei oder zum Tempo synchron.
//!
//! Der Puffer wird im Konstruktor fuer 20 ms bei der maximalen Abtastrate
//! angelegt, danach allokiert nichts mehr. Parameter werden geglaettet.

use crate::effect::{Effect, prefaulted_line};
use crate::sanitize::sanitize;
use crate::smooth::{Smoothed, clamp_finite, coef};
use std::f32::consts::TAU;

/// Laenge der Leitung in Millisekunden (reicht fuer 8 ms * 1.9).
const BUFFER_MS: f32 = 20.0;
/// Groesster Wert der Mittenverzoegerung in Millisekunden.
const MAX_DELAY_MS: f32 = 8.0;
/// Anteil der Mittenverzoegerung, um den der LFO bei Tiefe 1 ausschlaegt.
const SWING: f32 = 0.9;
/// Obergrenze der Rueckkopplung (Betrag).
const MAX_FEEDBACK: f32 = 0.95;
/// Zeitkonstante der Parameterglaettung in Sekunden.
const SMOOTH_SECS: f32 = 0.02;
const MIN_SR: f32 = 8_000.0;

/// Stereo Flanger mit optionalem Tempo Sync der LFO Rate.
pub struct Flanger {
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write: usize,
    sample_rate: f32,
    max_sample_rate: f32,
    smooth_k: f32,
    primed: bool,
    phase: f32,
    free_rate_hz: f32,
    sync: Option<(f32, f32)>,
    rate: Smoothed,
    depth: Smoothed,
    delay_ms: Smoothed,
    feedback: Smoothed,
    mix: Smoothed,
    offset: Smoothed,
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

impl Flanger {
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
            free_rate_hz: 0.3,
            sync: None,
            rate: Smoothed::new(0.3),
            depth: Smoothed::new(0.7),
            delay_ms: Smoothed::new(2.0),
            feedback: Smoothed::new(0.5),
            mix: Smoothed::new(0.5),
            offset: Smoothed::new(0.5),
        };
        fx.set_sample_rate(sample_rate);
        fx
    }

    /// LFO Rate in Hz, 0.01 bis 20. Wirkt nur ohne Tempo Sync.
    pub fn set_rate_hz(&mut self, hz: f32) {
        self.free_rate_hz = clamp_finite(self.free_rate_hz, hz, 0.01, 20.0);
        self.update_rate();
    }

    /// Modulationstiefe, 0 bis 1.
    pub fn set_depth(&mut self, depth: f32) {
        self.depth.set(depth, 0.0, 1.0, !self.primed);
    }

    /// Mittlere Verzoegerung in Millisekunden, 0.2 bis 8.
    pub fn set_delay_ms(&mut self, ms: f32) {
        self.delay_ms.set(ms, 0.2, MAX_DELAY_MS, !self.primed);
    }

    /// Rueckkopplung, -0.95 bis 0.95. Negative Werte kehren die Kammspitzen um.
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

    /// LFO Rate zum Tempo: ein Zyklus dauert `beats` Schlaege bei `bpm`.
    /// Ungueltige Werte werden ignoriert.
    pub fn set_sync(&mut self, bpm: f32, beats: f32) {
        if bpm.is_finite() && beats.is_finite() && bpm > 0.0 && beats > 0.0 {
            self.sync = Some((bpm.clamp(20.0, 400.0), beats.clamp(0.0625, 64.0)));
            self.update_rate();
        }
    }

    /// Schaltet das Tempo Sync ab, die freie Rate gilt wieder.
    pub fn clear_sync(&mut self) {
        self.sync = None;
        self.update_rate();
    }

    /// Wirksame LFO Rate in Hz (Ziel der Glaettung).
    pub fn rate_hz(&self) -> f32 {
        match self.sync {
            Some((bpm, beats)) => (bpm / 60.0 / beats).clamp(0.01, 20.0),
            None => self.free_rate_hz,
        }
    }

    fn update_rate(&mut self) {
        let hz = self.rate_hz();
        self.rate.set(hz, 0.01, 20.0, !self.primed);
    }

    fn snap_all(&mut self) {
        self.rate.snap();
        self.depth.snap();
        self.delay_ms.snap();
        self.feedback.snap();
        self.mix.snap();
        self.offset.snap();
    }
}

impl Effect for Flanger {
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
            let depth = self.depth.next(k);
            let base = self.delay_ms.next(k);
            let fb = self.feedback.next(k);
            let mix = self.mix.next(k);
            let offset = self.offset.next(k) * 0.5;

            let lfo_l = (self.phase * TAU).sin();
            let lfo_r = ((self.phase + offset).fract() * TAU).sin();
            self.phase = (self.phase + rate / self.sample_rate).fract();

            let d_l = (base * (1.0 + SWING * depth * lfo_l) * ms_to_samples).clamp(1.0, max_delay);
            let d_r = (base * (1.0 + SWING * depth * lfo_r) * ms_to_samples).clamp(1.0, max_delay);
            let wet_l = read_frac(&self.buf_l, self.write, d_l);
            let wet_r = read_frac(&self.buf_r, self.write, d_r);

            if let Some(slot) = self.buf_l.get_mut(self.write) {
                *slot = sanitize(in_l + wet_l * fb);
            }
            if let Some(slot) = self.buf_r.get_mut(self.write) {
                *slot = sanitize(in_r + wet_r * fb);
            }
            self.write = (self.write + 1) % len;

            *l = sanitize(in_l * (1.0 - mix) + wet_l * mix);
            *r = sanitize(in_r * (1.0 - mix) + wet_r * mix);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, gain_db_at, noise, notch_freq, sine};

    fn run(fx: &mut Flanger, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut l = input.to_vec();
        let mut r = input.to_vec();
        fx.process(&mut l, &mut r);
        (l, r)
    }

    #[test]
    fn mix_zero_is_dry() {
        let mut fx = Flanger::new(SR, SR);
        fx.set_mix(0.0);
        let input = noise(4800, 7);
        let (l, r) = run(&mut fx, &input);
        assert_eq!(l, input);
        assert_eq!(r, input);
    }

    #[test]
    fn output_is_finite_and_bounded() {
        for fb in [-0.95, -0.5, 0.5, 0.95] {
            let mut fx = Flanger::new(SR, SR);
            fx.set_feedback(fb);
            fx.set_depth(1.0);
            fx.set_rate_hz(3.0);
            let (l, r) = run(&mut fx, &sine(440.0, 48_000));
            let peak = l.iter().chain(r.iter()).fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
            assert!(peak < 10.0, "fb {fb}: peak {peak}");
        }
    }

    #[test]
    fn moderate_feedback_stays_below_two() {
        let mut fx = Flanger::new(SR, SR);
        fx.set_feedback(0.5);
        let input: Vec<f32> = sine(300.0, 48_000).iter().map(|v| v * 0.8).collect();
        let (l, _) = run(&mut fx, &input);
        assert!(l.iter().all(|v| v.abs() <= 2.0));
    }

    #[test]
    fn nan_input_gives_finite_output() {
        let mut fx = Flanger::new(SR, SR);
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
        let mut a = Flanger::new(SR, SR);
        let mut b = Flanger::new(SR, SR);
        b.set_rate_hz(f32::NAN);
        b.set_depth(f32::INFINITY);
        b.set_delay_ms(f32::NAN);
        b.set_feedback(f32::NAN);
        b.set_mix(f32::NAN);
        b.set_stereo_offset(f32::NAN);
        b.set_sync(f32::NAN, 1.0);
        b.set_sample_rate(f32::NAN);
        assert_eq!(run(&mut a, &input), run(&mut b, &input));
    }

    #[test]
    fn comb_notch_moves_with_the_lfo() {
        let mut fx = Flanger::new(SR, SR);
        fx.set_mix(0.5);
        fx.set_feedback(0.0);
        fx.set_delay_ms(3.0);
        fx.set_depth(0.5);
        fx.set_rate_hz(1.0);
        let input = noise(48_000, 11);
        let (out, _) = run(&mut fx, &input);
        // Die Sinus Phase 0.25 (Sample 12000) hat die laengste Verzoegerung,
        // Phase 0.75 (Sample 36000) die kuerzeste. Erwartet: erste Kerbe bei
        // 1/(2*4.35 ms) = 115 Hz und 1/(2*1.65 ms) = 303 Hz.
        let win = |c: usize| c - 2048..c + 2048;
        let slow = notch_freq(&input[win(12_000)], &out[win(12_000)], 60.0, 200.0, 2.0);
        let fast = notch_freq(&input[win(36_000)], &out[win(36_000)], 200.0, 450.0, 2.0);
        assert!(fast > slow * 1.5, "slow {slow} Hz, fast {fast} Hz");
    }

    #[test]
    fn feedback_sign_swaps_comb_peaks() {
        // Feste Verzoegerung 2 ms: Spitzen bei 500 Hz (positiv) oder 250 Hz (negativ).
        for (fb, peak_at_500) in [(0.7, true), (-0.7, false)] {
            let mut fx = Flanger::new(SR, SR);
            fx.set_depth(0.0);
            fx.set_delay_ms(2.0);
            fx.set_mix(1.0);
            fx.set_feedback(fb);
            let g500 = gain_db_at(&mut fx, 500.0);
            let g250 = gain_db_at(&mut fx, 250.0);
            if peak_at_500 {
                assert!(g500 - g250 > 6.0, "fb {fb}: {g500} vs {g250}");
            } else {
                assert!(g250 - g500 > 6.0, "fb {fb}: {g500} vs {g250}");
            }
        }
    }

    #[test]
    fn tempo_sync_sets_rate() {
        let mut fx = Flanger::new(SR, SR);
        fx.set_rate_hz(0.5);
        assert!((fx.rate_hz() - 0.5).abs() < 1e-6);
        fx.set_sync(120.0, 2.0);
        assert!((fx.rate_hz() - 1.0).abs() < 1e-6);
        fx.set_sync(60.0, 4.0);
        assert!((fx.rate_hz() - 0.25).abs() < 1e-6);
        fx.clear_sync();
        assert!((fx.rate_hz() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn reset_clears_state() {
        let mut fx = Flanger::new(SR, SR);
        fx.set_feedback(0.9);
        run(&mut fx, &noise(4800, 5));
        fx.reset();
        let (l, r) = run(&mut fx, &vec![0.0; 4800]);
        assert!(l.iter().chain(&r).all(|v| *v == 0.0));
    }
}
