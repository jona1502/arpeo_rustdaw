//! Bandbegrenzte Oszillatoren fuer den Synth.
//!
//! Saege und Rechteck nutzen PolyBLEP, das Dreieck entsteht durch Integration
//! des bandbegrenzten Rechtecks. Alles arbeitet ohne Allokation.

use std::f32::consts::TAU;

/// Wellenform eines [`Oscillator`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waveform {
    Sine,
    Saw,
    Square,
    Triangle,
}

/// Oszillator mit Phasenakkumulator.
#[derive(Clone, Debug)]
pub struct Oscillator {
    sample_rate: f32,
    freq: f32,
    /// Phasenschritt pro Sample, 0 bis 0.5.
    dt: f32,
    phase: f32,
    width: f32,
    waveform: Waveform,
    /// Zustand des Integrators fuer das Dreieck.
    tri: f32,
}

/// PolyBLEP Korrektur, `t` ist die Phase, `dt` der Phasenschritt.
fn poly_blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// Dreieck passend zur Phase, Minimum bei Phase 0 (Integral des Rechtecks).
fn tri_at(phase: f32) -> f32 {
    if phase < 0.5 {
        -1.0 + 4.0 * phase
    } else {
        3.0 - 4.0 * phase
    }
}

impl Oscillator {
    /// Neuer Oszillator, Sinus, 440 Hz, Phase 0.
    pub fn new(sample_rate: f32) -> Self {
        let mut o = Self {
            sample_rate: if sample_rate > 1.0 {
                sample_rate
            } else {
                44_100.0
            },
            freq: 440.0,
            dt: 0.0,
            phase: 0.0,
            width: 0.5,
            waveform: Waveform::Sine,
            tri: -1.0,
        };
        o.set_frequency(440.0);
        o
    }

    /// Setzt die Abtastrate und behaelt die Frequenz bei.
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        if sample_rate > 1.0 {
            self.sample_rate = sample_rate;
            self.set_frequency(self.freq);
        }
    }

    /// Waehlt die Wellenform.
    pub fn set_waveform(&mut self, waveform: Waveform) {
        if self.waveform != waveform {
            self.waveform = waveform;
            self.tri = tri_at(self.phase);
        }
    }

    /// Setzt die Frequenz in Hz, darf pro Sample aufgerufen werden.
    pub fn set_frequency(&mut self, hz: f32) {
        let hz = if hz.is_finite() { hz.max(0.0) } else { 0.0 };
        self.freq = hz;
        self.dt = (hz / self.sample_rate).min(0.5);
    }

    /// Setzt die Pulsbreite (0.01 bis 0.99) fuer das Rechteck.
    pub fn set_pulse_width(&mut self, width: f32) {
        self.width = if width.is_finite() {
            width.clamp(0.01, 0.99)
        } else {
            0.5
        };
    }

    /// Setzt die Phase (0 bis 1).
    pub fn reset_phase(&mut self, phase: f32) {
        self.phase = if phase.is_finite() {
            phase.rem_euclid(1.0)
        } else {
            0.0
        };
        self.tri = tri_at(self.phase);
    }

    /// Aktuelle Phase (0 bis 1).
    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// Bandbegrenztes Rechteck bei der aktuellen Phase.
    fn square(&self, width: f32) -> f32 {
        let p = self.phase;
        let mut v = if p < width { 1.0 } else { -1.0 };
        v += poly_blep(p, self.dt);
        v -= poly_blep((p - width).rem_euclid(1.0), self.dt);
        v
    }

    /// Berechnet ein Sample und schaltet die Phase weiter.
    pub fn next_sample(&mut self) -> f32 {
        let p = self.phase;
        let out = match self.waveform {
            Waveform::Sine => (p * TAU).sin(),
            Waveform::Saw => 2.0 * p - 1.0 - poly_blep(p, self.dt),
            Waveform::Square => self.square(self.width),
            Waveform::Triangle => {
                let out = self.tri;
                let sq = self.square(0.5);
                // Leichtes Leck gegen Gleichanteil Drift ueber lange Zeit.
                self.tri = self.tri * (1.0 - self.dt * 0.002) + 4.0 * self.dt * sq;
                // Nahe Nyquist schwingt der Integrator leicht ueber.
                out.clamp(-1.0, 1.0)
            }
        };
        self.phase += self.dt;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        out
    }

    /// Fuellt einen Block bei konstanter Frequenz.
    pub fn process(&mut self, out: &mut [f32]) {
        for s in out.iter_mut() {
            *s = self.next_sample();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    const SR: f32 = 48_000.0;

    fn render(wave: Waveform, hz: f32, n: usize) -> Vec<f32> {
        let mut o = Oscillator::new(SR);
        o.set_waveform(wave);
        o.set_frequency(hz);
        let mut out = vec![0.0; n];
        o.process(&mut out);
        out
    }

    fn upward_crossings(x: &[f32]) -> usize {
        x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count()
    }

    #[test]
    fn frequency_matches_by_zero_crossings() {
        for wave in [
            Waveform::Sine,
            Waveform::Saw,
            Waveform::Square,
            Waveform::Triangle,
        ] {
            let x = render(wave, 1000.0, SR as usize);
            let n = upward_crossings(&x);
            assert!((999..=1001).contains(&n), "{wave:?}: {n} Nulldurchgaenge");
        }
    }

    #[test]
    fn output_is_bounded_and_finite() {
        for wave in [
            Waveform::Sine,
            Waveform::Saw,
            Waveform::Square,
            Waveform::Triangle,
        ] {
            for hz in [20.0, 440.0, 5000.0, 20_000.0, 30_000.0] {
                let x = render(wave, hz, 4800);
                let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                assert!(peak <= 1.3, "{wave:?} {hz} {peak}");
            }
        }
    }

    #[test]
    fn polyblep_saw_aliases_less_than_naive_saw() {
        let hz = 5003.0f64;
        let n = 4096usize;
        let saw = render(Waveform::Saw, hz as f32, n);
        // Referenz: additive Saege mit allen Obertoenen unter Nyquist.
        let harmonics = ((SR as f64 / 2.0) / hz) as usize;
        let mut err_naive = 0.0f64;
        let mut err_blep = 0.0f64;
        for (i, &s) in saw.iter().enumerate() {
            let ph = (i as f64 * hz / SR as f64).fract();
            let reference: f64 = (1..=harmonics)
                .map(|k| (2.0 * PI * k as f64 * ph).sin() / k as f64)
                .sum::<f64>()
                * (-2.0 / PI);
            let naive = 2.0 * ph - 1.0;
            err_naive += (naive - reference).powi(2);
            err_blep += (s as f64 - reference).powi(2);
        }
        assert!(
            err_blep < err_naive * 0.5,
            "blep {err_blep} naive {err_naive}"
        );
    }

    #[test]
    fn pulse_width_changes_duty_cycle() {
        let mut o = Oscillator::new(SR);
        o.set_waveform(Waveform::Square);
        o.set_frequency(100.0);
        o.set_pulse_width(0.25);
        let mut x = vec![0.0; SR as usize];
        o.process(&mut x);
        let high = x.iter().filter(|v| **v > 0.0).count() as f32 / x.len() as f32;
        assert!((high - 0.25).abs() < 0.01, "{high}");
    }

    #[test]
    fn triangle_has_no_dc_drift() {
        let x = render(Waveform::Triangle, 55.0, SR as usize * 2);
        let mean = x.iter().sum::<f32>() / x.len() as f32;
        let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(mean.abs() < 0.02, "{mean}");
        assert!(peak > 0.9 && peak < 1.1, "{peak}");
    }

    #[test]
    fn frequency_per_sample_and_reset_phase() {
        let mut o = Oscillator::new(SR);
        o.set_waveform(Waveform::Saw);
        o.reset_phase(0.5);
        assert!((o.phase() - 0.5).abs() < 1e-6);
        for i in 0..1000 {
            o.set_frequency(100.0 + i as f32);
            assert!(o.next_sample().is_finite());
        }
        assert!((0.0..1.0).contains(&o.phase()));
    }
}
