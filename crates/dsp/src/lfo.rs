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
pub struct Lfo;

impl Lfo {
    /// Neuer LFO, Sinus, 1 Hz, Phase wird bei `retrigger` zurueckgesetzt.
    pub fn new(_sample_rate: f32) -> Self {
        Self
    }

    /// Waehlt die Form.
    pub fn set_shape(&mut self, _shape: LfoShape) {
        unimplemented!()
    }

    /// Rate in Hz.
    pub fn set_rate_hz(&mut self, _hz: f32) {
        unimplemented!()
    }

    /// Rate zum Tempo, ein Zyklus dauert `beats` Schlaege (1 = Viertel, 4 = Takt).
    pub fn set_rate_sync(&mut self, _bpm: f32, _beats: f32) {
        unimplemented!()
    }

    /// Aktuelle Rate in Hz.
    pub fn rate_hz(&self) -> f32 {
        unimplemented!()
    }

    /// Legt fest, ob [`Lfo::retrigger`] die Phase zuruecksetzt.
    pub fn set_phase_reset(&mut self, _enabled: bool) {
        unimplemented!()
    }

    /// Neue Note, setzt die Phase auf 0, wenn der Reset aktiv ist.
    pub fn retrigger(&mut self) {
        unimplemented!()
    }

    /// Setzt die Phase unabhaengig vom Reset Schalter (0 bis 1).
    pub fn set_phase(&mut self, _phase: f32) {
        unimplemented!()
    }

    /// Aktuelle Phase (0 bis 1).
    pub fn phase(&self) -> f32 {
        unimplemented!()
    }

    /// Berechnet ein Sample und schaltet weiter.
    pub fn next_sample(&mut self) -> f32 {
        unimplemented!()
    }

    /// Fuellt einen Block.
    pub fn process(&mut self, _out: &mut [f32]) {
        unimplemented!()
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
