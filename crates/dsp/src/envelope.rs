//! ADSR Huellkurve, unabhaengig vom Synth, damit auch ein Sampler sie nutzen kann.

/// Zeiten in Sekunden, Sustain als Pegel von 0 bis 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AdsrParams {
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
}

impl Default for AdsrParams {
    fn default() -> Self {
        Self {
            attack: 0.005,
            decay: 0.2,
            sustain: 0.7,
            release: 0.2,
        }
    }
}

/// Form der Segmente.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Curve {
    Linear,
    Exponential,
}

/// Aktuelles Segment der Huellkurve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

/// ADSR Huellkurve, ein Wert pro Sample.
#[derive(Clone, Debug)]
pub struct Adsr;

impl Adsr {
    /// Neue Huellkurve im Zustand `Idle`.
    pub fn new(_sample_rate: f32) -> Self {
        Self
    }

    /// Setzt die Parameter, sie gelten ab dem naechsten Segmentstart.
    pub fn set_params(&mut self, _params: AdsrParams) {
        unimplemented!()
    }

    /// Waehlt die Segmentform.
    pub fn set_curve(&mut self, _curve: Curve) {
        unimplemented!()
    }

    /// Note an, startet den Attack vom aktuellen Pegel (kein Knacken).
    pub fn gate_on(&mut self) {
        unimplemented!()
    }

    /// Note aus, die Release Phase startet beim aktuellen Pegel.
    pub fn gate_off(&mut self) {
        unimplemented!()
    }

    /// Setzt die Huellkurve sofort auf 0 zurueck.
    pub fn reset(&mut self) {
        unimplemented!()
    }

    /// Aktuelles Segment.
    pub fn stage(&self) -> Stage {
        unimplemented!()
    }

    /// Aktueller Pegel.
    pub fn level(&self) -> f32 {
        unimplemented!()
    }

    /// `true`, solange die Huellkurve nicht `Idle` ist.
    pub fn is_active(&self) -> bool {
        unimplemented!()
    }

    /// Berechnet den naechsten Pegel.
    pub fn next_sample(&mut self) -> f32 {
        unimplemented!()
    }

    /// Fuellt einen Block mit Pegeln.
    pub fn process(&mut self, _out: &mut [f32]) {
        unimplemented!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn adsr(curve: Curve) -> Adsr {
        let mut e = Adsr::new(SR);
        e.set_curve(curve);
        e.set_params(AdsrParams {
            attack: 0.01,
            decay: 0.05,
            sustain: 0.6,
            release: 0.1,
        });
        e
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn reaches_sustain_and_holds() {
        for curve in [Curve::Linear, Curve::Exponential] {
            let mut e = adsr(curve);
            assert_eq!(e.stage(), Stage::Idle);
            e.gate_on();
            let mut peak = 0.0f32;
            for _ in 0..(SR as usize / 2) {
                peak = peak.max(e.next_sample());
            }
            assert!(peak >= 0.999, "{curve:?} peak {peak}");
            assert_eq!(e.stage(), Stage::Sustain);
            assert!((e.level() - 0.6).abs() < 1e-4, "{curve:?} {}", e.level());
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn attack_takes_about_attack_time() {
        for curve in [Curve::Linear, Curve::Exponential] {
            let mut e = adsr(curve);
            e.gate_on();
            let mut n = 0;
            while e.stage() == Stage::Attack && n < 10_000 {
                e.next_sample();
                n += 1;
            }
            assert!((n as f32 - 480.0).abs() <= 2.0, "{curve:?} {n}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn releases_to_zero_within_release_time() {
        for curve in [Curve::Linear, Curve::Exponential] {
            let mut e = adsr(curve);
            e.gate_on();
            for _ in 0..(SR as usize / 2) {
                e.next_sample();
            }
            e.gate_off();
            assert_eq!(e.stage(), Stage::Release);
            let limit = (0.1 * SR) as usize + 2;
            let mut n = 0;
            while e.is_active() && n <= limit {
                e.next_sample();
                n += 1;
            }
            assert!(n <= limit, "{curve:?} release dauert {n}");
            assert_eq!(e.level(), 0.0);
            assert_eq!(e.stage(), Stage::Idle);
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn release_starts_from_current_level_without_jump() {
        for curve in [Curve::Linear, Curve::Exponential] {
            let mut e = adsr(curve);
            e.gate_on();
            let mut last = 0.0;
            for _ in 0..200 {
                last = e.next_sample();
            }
            assert!(last > 0.0 && last < 1.0);
            e.gate_off();
            let mut prev = last;
            for _ in 0..100 {
                let v = e.next_sample();
                assert!(v <= prev && prev - v < 0.01, "{curve:?} {prev} -> {v}");
                prev = v;
            }
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn retrigger_continues_from_current_level() {
        for curve in [Curve::Linear, Curve::Exponential] {
            let mut e = adsr(curve);
            e.gate_on();
            for _ in 0..(SR as usize / 2) {
                e.next_sample();
            }
            e.gate_off();
            let mut before = 0.0;
            for _ in 0..1000 {
                before = e.next_sample();
            }
            assert!(before > 0.0);
            e.gate_on();
            assert_eq!(e.stage(), Stage::Attack);
            let after = e.next_sample();
            assert!(
                after >= before && after - before < 0.01,
                "{curve:?} {before} -> {after}"
            );
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn zero_times_do_not_hang_or_produce_nan() {
        let mut e = Adsr::new(SR);
        e.set_params(AdsrParams {
            attack: 0.0,
            decay: 0.0,
            sustain: 1.0,
            release: 0.0,
        });
        e.gate_on();
        let mut out = [0.0; 8];
        e.process(&mut out);
        assert!(out.iter().all(|v| v.is_finite() && *v <= 1.0));
        e.gate_off();
        e.process(&mut out);
        assert_eq!(e.stage(), Stage::Idle);
        assert_eq!(out[7], 0.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn gate_off_while_idle_stays_idle() {
        let mut e = adsr(Curve::Linear);
        e.gate_off();
        assert_eq!(e.stage(), Stage::Idle);
        assert_eq!(e.next_sample(), 0.0);
    }
}
