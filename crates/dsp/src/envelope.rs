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

/// Kruemmung der exponentiellen Segmente: Anteil des Weges, den das Ziel
/// hinter dem Endpunkt liegt. Kleiner heisst staerker gekruemmt.
const EXP_OVERSHOOT: f32 = 0.05;

/// Glaettung, mit der Sustain Aenderungen im Haltebereich nachgefahren werden.
const SUSTAIN_SMOOTH: f32 = 0.01;

/// ADSR Huellkurve, ein Wert pro Sample.
#[derive(Clone, Debug)]
pub struct Adsr {
    sample_rate: f32,
    params: AdsrParams,
    curve: Curve,
    stage: Stage,
    level: f32,
    /// Endpunkt des laufenden Segments.
    goal: f32,
    rising: bool,
    /// Linear: Schritt pro Sample.
    step: f32,
    /// Exponentiell: Zielwert hinter dem Endpunkt und Faktor pro Sample.
    target: f32,
    coef: f32,
}

impl Adsr {
    /// Neue Huellkurve im Zustand `Idle`.
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: if sample_rate > 1.0 {
                sample_rate
            } else {
                44_100.0
            },
            params: AdsrParams::default(),
            curve: Curve::Exponential,
            stage: Stage::Idle,
            level: 0.0,
            goal: 0.0,
            rising: false,
            step: 0.0,
            target: 0.0,
            coef: 0.0,
        }
    }

    /// Setzt die Parameter, sie gelten ab dem naechsten Segmentstart.
    pub fn set_params(&mut self, params: AdsrParams) {
        let clean = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        self.params = AdsrParams {
            attack: clean(params.attack),
            decay: clean(params.decay),
            sustain: if params.sustain.is_finite() {
                params.sustain.clamp(0.0, 1.0)
            } else {
                0.0
            },
            release: clean(params.release),
        };
    }

    /// Waehlt die Segmentform.
    pub fn set_curve(&mut self, curve: Curve) {
        self.curve = curve;
    }

    /// Richtet das Segment von `self.level` nach `goal` in `seconds` ein.
    fn start_segment(&mut self, stage: Stage, goal: f32, seconds: f32) {
        self.stage = stage;
        self.goal = goal;
        self.rising = goal > self.level;
        let n = (seconds * self.sample_rate).max(1.0);
        let dist = goal - self.level;
        self.step = dist / n;
        self.target = goal + dist * EXP_OVERSHOOT;
        let ratio = EXP_OVERSHOOT / (1.0 + EXP_OVERSHOOT);
        self.coef = ratio.powf(1.0 / n);
    }

    /// Note an, startet den Attack vom aktuellen Pegel (kein Knacken).
    pub fn gate_on(&mut self) {
        self.start_segment(Stage::Attack, 1.0, self.params.attack);
    }

    /// Note aus, die Release Phase startet beim aktuellen Pegel.
    pub fn gate_off(&mut self) {
        if self.stage == Stage::Idle {
            return;
        }
        if self.level <= 0.0 {
            self.reset();
            return;
        }
        self.start_segment(Stage::Release, 0.0, self.params.release);
    }

    /// Wie [`Adsr::gate_off`], aber die Release Phase dauert `seconds` statt der eingestellten
    /// Zeit. Fuer kurzes Ausklingen ohne Knacken, etwa wenn eine Wiedergabe springt.
    ///
    /// Eine nicht endliche oder negative Zeit endet im naechsten Sample.
    pub fn release_in(&mut self, seconds: f32) {
        if self.stage == Stage::Idle {
            return;
        }
        if self.level <= 0.0 {
            self.reset();
            return;
        }
        let seconds = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            0.0
        };
        self.start_segment(Stage::Release, 0.0, seconds);
    }

    /// Setzt die Huellkurve sofort auf 0 zurueck.
    pub fn reset(&mut self) {
        self.stage = Stage::Idle;
        self.level = 0.0;
    }

    /// Aktuelles Segment.
    pub fn stage(&self) -> Stage {
        self.stage
    }

    /// Aktueller Pegel.
    pub fn level(&self) -> f32 {
        self.level
    }

    /// `true`, solange die Huellkurve nicht `Idle` ist.
    pub fn is_active(&self) -> bool {
        self.stage != Stage::Idle
    }

    /// Berechnet den naechsten Pegel.
    pub fn next_sample(&mut self) -> f32 {
        match self.stage {
            Stage::Idle => {}
            Stage::Sustain => {
                let s = self.params.sustain;
                self.level += (s - self.level) * SUSTAIN_SMOOTH;
                if (s - self.level).abs() < 1e-6 {
                    self.level = s;
                }
            }
            Stage::Attack | Stage::Decay | Stage::Release => {
                match self.curve {
                    Curve::Linear => self.level += self.step,
                    Curve::Exponential => {
                        self.level = self.target + (self.level - self.target) * self.coef;
                    }
                }
                let reached = if self.rising {
                    self.level >= self.goal
                } else {
                    self.level <= self.goal
                };
                if reached {
                    self.level = self.goal;
                    self.advance();
                }
            }
        }
        self.level
    }

    /// Wechselt nach dem Ende eines Segments in das naechste.
    fn advance(&mut self) {
        match self.stage {
            Stage::Attack => {
                let sustain = self.params.sustain;
                self.start_segment(Stage::Decay, sustain, self.params.decay);
                // Ohne Abfall (Sustain 1) direkt halten.
                if self.level <= sustain {
                    self.stage = Stage::Sustain;
                    self.level = sustain;
                }
            }
            Stage::Decay => self.stage = Stage::Sustain,
            Stage::Release => self.reset(),
            Stage::Idle | Stage::Sustain => {}
        }
    }

    /// Fuellt einen Block mit Pegeln.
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
    fn release_in_ends_in_the_given_time_from_the_current_level() {
        for curve in [Curve::Linear, Curve::Exponential] {
            let mut e = adsr(curve);
            e.gate_on();
            let mut last = 0.0;
            for _ in 0..(SR as usize / 2) {
                last = e.next_sample();
            }
            // 2 ms statt der eingestellten 100 ms Release.
            e.release_in(0.002);
            assert_eq!(e.stage(), Stage::Release);
            let limit = (0.002 * SR) as usize + 2;
            let mut n = 0;
            let mut prev = last;
            while e.is_active() && n <= limit {
                let v = e.next_sample();
                assert!(v <= prev && prev - v < 0.06, "{curve:?} {prev} -> {v}");
                prev = v;
                n += 1;
            }
            assert!(n <= limit, "{curve:?} dauert {n}");
            assert!(n > limit / 2, "{curve:?} zu schnell: {n}");
            assert_eq!(e.stage(), Stage::Idle);
            // Eine spaetere Release nutzt wieder die eingestellte Zeit.
            e.gate_on();
            for _ in 0..(SR as usize / 2) {
                e.next_sample();
            }
            e.gate_off();
            let mut n = 0;
            while e.is_active() && n < SR as usize {
                e.next_sample();
                n += 1;
            }
            assert!(n > (0.05 * SR) as usize, "{curve:?} {n}");
        }
    }

    #[test]
    fn release_in_while_idle_or_with_bad_time_does_not_hang() {
        let mut e = adsr(Curve::Exponential);
        e.release_in(0.001);
        assert_eq!(e.stage(), Stage::Idle);
        for bad in [f32::NAN, -1.0, f32::INFINITY] {
            e.gate_on();
            for _ in 0..1000 {
                e.next_sample();
            }
            e.release_in(bad);
            let mut out = [0.0; 4];
            e.process(&mut out);
            assert!(out.iter().all(|v| v.is_finite()), "{bad}");
            assert_eq!(e.stage(), Stage::Idle, "{bad}");
        }
    }

    #[test]
    fn gate_off_while_idle_stays_idle() {
        let mut e = adsr(Curve::Linear);
        e.gate_off();
        assert_eq!(e.stage(), Stage::Idle);
        assert_eq!(e.next_sample(), 0.0);
    }
}
