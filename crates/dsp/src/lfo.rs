//! Niederfrequenz Oszillator fuer Modulation, Ausgabe von -1 bis 1.

/// Form des LFO.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LfoShape {
    Sine,
    Triangle,
    Saw,
    Square,
    SampleHold,
}

/// LFO mit Rate in Hz oder zum Tempo synchron.
#[derive(Clone, Debug)]
pub struct Lfo {
    sample_rate: f32,
    shape: LfoShape,
    rate_hz: f32,
    phase: f32,
    reset_on_retrigger: bool,
    held: f32,
    rng: u32,
}

impl Lfo {
    /// Neuer LFO, Sinus, 1 Hz, Phase wird bei `retrigger` zurueckgesetzt.
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: if sample_rate > 1.0 {
                sample_rate
            } else {
                44_100.0
            },
            shape: LfoShape::Sine,
            rate_hz: 1.0,
            phase: 0.0,
            reset_on_retrigger: true,
            held: 0.0,
            rng: 0x9E37_79B9,
        }
    }

    /// Waehlt die Form.
    pub fn set_shape(&mut self, shape: LfoShape) {
        self.shape = shape;
    }

    /// Rate in Hz.
    pub fn set_rate_hz(&mut self, hz: f32) {
        self.rate_hz = if hz.is_finite() {
            hz.clamp(0.0, self.sample_rate * 0.25)
        } else {
            0.0
        };
    }

    /// Rate zum Tempo, ein Zyklus dauert `beats` Schlaege (1 = Viertel, 4 = Takt).
    pub fn set_rate_sync(&mut self, bpm: f32, beats: f32) {
        if bpm.is_finite() && beats.is_finite() && bpm > 0.0 && beats > 0.0 {
            self.set_rate_hz(bpm / 60.0 / beats);
        } else {
            self.rate_hz = 0.0;
        }
    }

    /// Aktuelle Rate in Hz.
    pub fn rate_hz(&self) -> f32 {
        self.rate_hz
    }

    /// Legt fest, ob [`Lfo::retrigger`] die Phase zuruecksetzt.
    pub fn set_phase_reset(&mut self, enabled: bool) {
        self.reset_on_retrigger = enabled;
    }

    /// Neue Note, setzt die Phase auf 0, wenn der Reset aktiv ist.
    pub fn retrigger(&mut self) {
        if self.reset_on_retrigger {
            self.phase = 0.0;
            self.held = self.random();
        }
    }

    /// Setzt die Phase unabhaengig vom Reset Schalter (0 bis 1).
    pub fn set_phase(&mut self, phase: f32) {
        self.phase = if phase.is_finite() {
            phase.rem_euclid(1.0)
        } else {
            0.0
        };
    }

    /// Aktuelle Phase (0 bis 1).
    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// Zufallswert von -1 bis 1 (xorshift).
    fn random(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    /// Berechnet ein Sample und schaltet weiter.
    pub fn next_sample(&mut self) -> f32 {
        let p = self.phase;
        let out = match self.shape {
            LfoShape::Sine => (p * std::f32::consts::TAU).sin(),
            LfoShape::Triangle => {
                if p < 0.25 {
                    4.0 * p
                } else if p < 0.75 {
                    2.0 - 4.0 * p
                } else {
                    4.0 * p - 4.0
                }
            }
            LfoShape::Saw => 2.0 * p - 1.0,
            LfoShape::Square => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            LfoShape::SampleHold => self.held,
        };
        self.phase += self.rate_hz / self.sample_rate;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
            // Bei sehr hohen Raten sicher unter 1 bleiben.
            self.phase = self.phase.rem_euclid(1.0);
            self.held = self.random();
        }
        out.clamp(-1.0, 1.0)
    }

    /// Fuellt einen Block.
    pub fn process(&mut self, out: &mut [f32]) {
        for s in out.iter_mut() {
            *s = self.next_sample();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn run(shape: LfoShape, hz: f32, n: usize) -> Vec<f32> {
        let mut l = Lfo::new(SR);
        l.set_shape(shape);
        l.set_rate_hz(hz);
        let mut out = vec![0.0; n];
        l.process(&mut out);
        out
    }

    #[test]
    fn rate_matches_by_zero_crossings() {
        for shape in [
            LfoShape::Sine,
            LfoShape::Triangle,
            LfoShape::Saw,
            LfoShape::Square,
        ] {
            let x = run(shape, 5.0, SR as usize * 2);
            let n = x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
            assert!((9..=11).contains(&n), "{shape:?}: {n}");
        }
    }

    #[test]
    fn all_shapes_stay_in_range() {
        for shape in [
            LfoShape::Sine,
            LfoShape::Triangle,
            LfoShape::Saw,
            LfoShape::Square,
            LfoShape::SampleHold,
        ] {
            let x = run(shape, 7.3, SR as usize);
            assert!(x.iter().all(|v| (-1.0..=1.0).contains(v)), "{shape:?}");
            let max = x.iter().cloned().fold(-2.0, f32::max);
            let min = x.iter().cloned().fold(2.0, f32::min);
            assert!(max > 0.5 && min < -0.5, "{shape:?} {min}..{max}");
        }
    }

    #[test]
    fn tempo_sync_sets_rate() {
        let mut l = Lfo::new(SR);
        l.set_rate_sync(120.0, 1.0);
        assert!((l.rate_hz() - 2.0).abs() < 1e-5);
        l.set_rate_sync(120.0, 4.0);
        assert!((l.rate_hz() - 0.5).abs() < 1e-5);
        l.set_rate_sync(90.0, 0.25);
        assert!((l.rate_hz() - 6.0).abs() < 1e-5);
    }

    #[test]
    fn retrigger_resets_phase_only_when_enabled() {
        let mut l = Lfo::new(SR);
        l.set_rate_hz(3.0);
        l.set_phase(0.4);
        l.set_phase_reset(false);
        l.retrigger();
        assert!((l.phase() - 0.4).abs() < 1e-6);
        l.set_phase_reset(true);
        l.retrigger();
        assert_eq!(l.phase(), 0.0);
    }

    #[test]
    fn sample_and_hold_holds_within_cycle_and_changes_between() {
        let x = run(LfoShape::SampleHold, 10.0, SR as usize / 2);
        let mut changes = 0;
        for w in x.windows(2) {
            if w[0] != w[1] {
                changes += 1;
            }
        }
        // 5 Zyklen in 0,5 s.
        assert!((4..=6).contains(&changes), "{changes}");
    }

    #[test]
    fn invalid_rate_is_safe() {
        let mut l = Lfo::new(SR);
        l.set_rate_hz(f32::NAN);
        assert!(l.next_sample().is_finite());
        l.set_rate_sync(0.0, 0.0);
        assert!(l.next_sample().is_finite());
        l.set_phase(f32::INFINITY);
        assert!((0.0..1.0).contains(&l.phase()));
    }
}
