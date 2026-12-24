//! Biquad Filter nach dem RBJ Audio EQ Cookbook (transponierte Direktform II).

use crate::effect::Effect;
use crate::sanitize::sanitize;
use std::f64::consts::TAU;

/// Filtertyp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterKind {
    LowPass,
    HighPass,
    BandPass,
    Notch,
    Peak,
    LowShelf,
    HighShelf,
    AllPass,
}

/// Zeitkonstante der Koeffizienten Glaettung in Sekunden.
const SMOOTH_SECS: f64 = 0.004;
const MIN_FREQ: f64 = 10.0;
const MIN_Q: f64 = 0.1;
const MAX_Q: f64 = 20.0;
const MAX_GAIN_DB: f64 = 36.0;

/// Normierte Koeffizienten (a0 = 1).
#[derive(Clone, Copy)]
struct Coeffs {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Coeffs {
    const PASS: Coeffs = Coeffs {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    };

    /// Berechnet die Koeffizienten. Alle Parameter werden vorher begrenzt,
    /// bei einem nicht endlichen Ergebnis bleibt es beim Durchreichen.
    fn design(kind: FilterKind, sr: f64, freq: f64, q: f64, gain_db: f64) -> Coeffs {
        let freq = freq.clamp(MIN_FREQ, sr * 0.45);
        let q = q.clamp(MIN_Q, MAX_Q);
        let gain_db = gain_db.clamp(-MAX_GAIN_DB, MAX_GAIN_DB);
        let w0 = TAU * freq / sr;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q);
        let a = 10.0f64.powf(gain_db / 40.0);
        let (b0, b1, b2, a0, a1, a2) = match kind {
            FilterKind::LowPass => (
                (1.0 - cos) / 2.0,
                1.0 - cos,
                (1.0 - cos) / 2.0,
                1.0 + alpha,
                -2.0 * cos,
                1.0 - alpha,
            ),
            FilterKind::HighPass => (
                (1.0 + cos) / 2.0,
                -(1.0 + cos),
                (1.0 + cos) / 2.0,
                1.0 + alpha,
                -2.0 * cos,
                1.0 - alpha,
            ),
            FilterKind::BandPass => (alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            FilterKind::Notch => (1.0, -2.0 * cos, 1.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            FilterKind::AllPass => (
                1.0 - alpha,
                -2.0 * cos,
                1.0 + alpha,
                1.0 + alpha,
                -2.0 * cos,
                1.0 - alpha,
            ),
            FilterKind::Peak => (
                1.0 + alpha * a,
                -2.0 * cos,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos,
                1.0 - alpha / a,
            ),
            FilterKind::LowShelf => {
                let beta = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos + beta),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                    a * ((a + 1.0) - (a - 1.0) * cos - beta),
                    (a + 1.0) + (a - 1.0) * cos + beta,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                    (a + 1.0) + (a - 1.0) * cos - beta,
                )
            }
            FilterKind::HighShelf => {
                let beta = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos + beta),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                    a * ((a + 1.0) + (a - 1.0) * cos - beta),
                    (a + 1.0) - (a - 1.0) * cos + beta,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos),
                    (a + 1.0) - (a - 1.0) * cos - beta,
                )
            }
        };
        if !(a0.is_finite() && a0 > 1e-9) {
            return Coeffs::PASS;
        }
        let c = Coeffs {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        };
        let ok = [c.b0, c.b1, c.b2, c.a1, c.a2].iter().all(|v| v.is_finite());
        if ok { c } else { Coeffs::PASS }
    }

    /// Ein Schritt Richtung `t`. Gibt true zurueck, wenn das Ziel erreicht ist.
    fn approach(&mut self, t: &Coeffs, k: f64) -> bool {
        let step = |c: &mut f64, t: f64| {
            *c += (t - *c) * k;
            (t - *c).abs()
        };
        let d = step(&mut self.b0, t.b0)
            .max(step(&mut self.b1, t.b1))
            .max(step(&mut self.b2, t.b2))
            .max(step(&mut self.a1, t.a1))
            .max(step(&mut self.a2, t.a2));
        if d < 1e-9 {
            *self = *t;
            true
        } else {
            false
        }
    }
}

fn valid_sr(sr: f32) -> bool {
    sr.is_finite() && sr >= 1000.0
}

/// Mono Biquad mit geglaetteten Koeffizienten.
///
/// Parameteraenderungen verschieben die Koeffizienten pro Sample mit einem
/// Einpol Filter (5 ms) zum Ziel. Das vermeidet Knackser und Instabilitaet
/// bei schnellen Automationen.
pub struct Biquad {
    kind: FilterKind,
    sr: f64,
    freq: f64,
    q: f64,
    gain_db: f64,
    current: Coeffs,
    /// Erste Stufe der Glaettung.
    middle: Coeffs,
    target: Coeffs,
    settled: bool,
    smooth_k: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    /// Neuer Filter, Koeffizienten stehen sofort auf dem Zielwert.
    pub fn new(sr: f32, kind: FilterKind, freq: f32, q: f32, gain_db: f32) -> Self {
        let sr = if valid_sr(sr) { sr as f64 } else { 48_000.0 };
        let mut f = Self {
            kind,
            sr,
            freq: 1000.0,
            q: std::f64::consts::FRAC_1_SQRT_2,
            gain_db: 0.0,
            current: Coeffs::PASS,
            middle: Coeffs::PASS,
            target: Coeffs::PASS,
            settled: true,
            smooth_k: 1.0 - (-1.0 / (SMOOTH_SECS * sr)).exp(),
            z1: 0.0,
            z2: 0.0,
        };
        f.set_params(freq, q, gain_db);
        f.snap();
        f
    }

    fn update_target(&mut self) {
        self.target = Coeffs::design(self.kind, self.sr, self.freq, self.q, self.gain_db);
        self.settled = false;
    }

    /// Wechselt den Typ, der Uebergang wird geglaettet.
    pub fn set_kind(&mut self, kind: FilterKind) {
        self.kind = kind;
        self.update_target();
    }

    /// Setzt Frequenz (Hz), Guete und Pegel (dB). Der Uebergang wird
    /// geglaettet. Nicht endliche Werte werden ignoriert, alle anderen auf
    /// einen sicheren Bereich begrenzt.
    pub fn set_params(&mut self, freq: f32, q: f32, gain_db: f32) {
        if freq.is_finite() {
            self.freq = freq as f64;
        }
        if q.is_finite() {
            self.q = q as f64;
        }
        if gain_db.is_finite() {
            self.gain_db = gain_db as f64;
        }
        self.update_target();
    }

    /// Springt ohne Glaettung auf die Zielkoeffizienten.
    pub fn snap(&mut self) {
        self.current = self.target;
        self.middle = self.target;
        self.settled = true;
    }

    /// Loescht den Filterspeicher.
    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    /// Setzt den Speicher so, als laege `x` schon immer an. Tiefe Toene beginnen dann ohne
    /// Einschwingen.
    pub fn settle(&mut self, x: f32) {
        let c = self.current;
        let x = f64::from(sanitize(x));
        let y = x * (c.b0 + c.b1 + c.b2) / (1.0 + c.a1 + c.a2);
        let (z1, z2) = (y - c.b0 * x, c.b2 * x - c.a2 * y);
        if z1.is_finite() && z2.is_finite() {
            (self.z1, self.z2) = (z1, z2);
        } else {
            self.reset();
        }
    }

    /// Ungueltige Abtastraten werden ignoriert. Die Koeffizienten springen.
    pub fn set_sample_rate(&mut self, sr: f32) {
        if valid_sr(sr) {
            self.sr = sr as f64;
            self.smooth_k = 1.0 - (-1.0 / (SMOOTH_SECS * self.sr)).exp();
            self.update_target();
            self.snap();
        }
    }

    /// Verarbeitet ein Sample.
    pub fn process_sample(&mut self, x: f32) -> f32 {
        if !self.settled {
            let t = self.target;
            // Zwei Stufen: so beginnt auch der Uebergang ohne Knick.
            let near = self.middle.approach(&t, self.smooth_k);
            let middle = self.middle;
            self.settled = self.current.approach(&middle, self.smooth_k) && near;
        }
        let c = self.current;
        let x = sanitize(x) as f64;
        let y = c.b0 * x + self.z1;
        let z1 = c.b1 * x - c.a1 * y + self.z2;
        let z2 = c.b2 * x - c.a2 * y;
        if y.is_finite() && z1.is_finite() && z2.is_finite() {
            // Winzige Zustandswerte auf 0, damit nichts denormal ausklingt.
            self.z1 = if z1.abs() < 1e-30 { 0.0 } else { z1 };
            self.z2 = if z2.abs() < 1e-30 { 0.0 } else { z2 };
            sanitize(y as f32)
        } else {
            self.reset();
            0.0
        }
    }

    /// Verarbeitet einen Puffer.
    pub fn process(&mut self, buf: &mut [f32]) {
        for s in buf.iter_mut() {
            *s = self.process_sample(*s);
        }
    }
}

/// Zwei Biquads mit gleichen Parametern fuer Links und Rechts.
pub struct StereoBiquad {
    left: Biquad,
    right: Biquad,
}

impl StereoBiquad {
    pub fn new(sr: f32, kind: FilterKind, freq: f32, q: f32, gain_db: f32) -> Self {
        Self {
            left: Biquad::new(sr, kind, freq, q, gain_db),
            right: Biquad::new(sr, kind, freq, q, gain_db),
        }
    }

    pub fn set_kind(&mut self, kind: FilterKind) {
        self.left.set_kind(kind);
        self.right.set_kind(kind);
    }

    pub fn set_params(&mut self, freq: f32, q: f32, gain_db: f32) {
        self.left.set_params(freq, q, gain_db);
        self.right.set_params(freq, q, gain_db);
    }

    pub fn snap(&mut self) {
        self.left.snap();
        self.right.snap();
    }

    /// Setzt die Speicher so, als laegen `left` und `right` schon immer an.
    pub fn settle(&mut self, left: f32, right: f32) {
        self.left.settle(left);
        self.right.settle(right);
    }
}

impl Effect for StereoBiquad {
    fn reset(&mut self) {
        self.left.reset();
        self.right.reset();
    }

    fn set_sample_rate(&mut self, sr: f32) {
        self.left.set_sample_rate(sr);
        self.right.set_sample_rate(sr);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        if let (Some(l), Some(r)) = (left.get_mut(..n), right.get_mut(..n)) {
            self.left.process(l);
            self.right.process(r);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, gain_db_at, rms, sine};

    const ALL: [FilterKind; 8] = [
        FilterKind::LowPass,
        FilterKind::HighPass,
        FilterKind::BandPass,
        FilterKind::Notch,
        FilterKind::Peak,
        FilterKind::LowShelf,
        FilterKind::HighShelf,
        FilterKind::AllPass,
    ];

    fn filter(kind: FilterKind, freq: f32, q: f32, gain_db: f32) -> StereoBiquad {
        StereoBiquad::new(SR, kind, freq, q, gain_db)
    }

    const BUTTER: f32 = std::f32::consts::FRAC_1_SQRT_2;

    #[test]
    fn lowpass_response() {
        let mut f = filter(FilterKind::LowPass, 1000.0, BUTTER, 0.0);
        assert!(gain_db_at(&mut f, 100.0).abs() < 0.5);
        assert!((gain_db_at(&mut f, 1000.0) + 3.0).abs() < 0.5);
        assert!(gain_db_at(&mut f, 10_000.0) < -20.0);
    }

    #[test]
    fn highpass_response() {
        let mut f = filter(FilterKind::HighPass, 1000.0, BUTTER, 0.0);
        assert!(gain_db_at(&mut f, 10_000.0).abs() < 0.5);
        assert!((gain_db_at(&mut f, 1000.0) + 3.0).abs() < 0.5);
        assert!(gain_db_at(&mut f, 100.0) < -20.0);
    }

    #[test]
    fn bandpass_response() {
        let mut f = filter(FilterKind::BandPass, 1000.0, 1.0, 0.0);
        assert!(gain_db_at(&mut f, 1000.0).abs() < 0.5);
        assert!(gain_db_at(&mut f, 100.0) < -15.0);
        assert!(gain_db_at(&mut f, 10_000.0) < -15.0);
    }

    #[test]
    fn notch_response() {
        let mut f = filter(FilterKind::Notch, 1000.0, 1.0, 0.0);
        assert!(gain_db_at(&mut f, 1000.0) < -30.0);
        assert!(gain_db_at(&mut f, 100.0).abs() < 1.0);
        assert!(gain_db_at(&mut f, 10_000.0).abs() < 1.0);
    }

    #[test]
    fn peak_boosts_and_cuts_at_center() {
        let mut f = filter(FilterKind::Peak, 1000.0, 4.0, 6.0);
        assert!((gain_db_at(&mut f, 1000.0) - 6.0).abs() < 0.3);
        assert!(gain_db_at(&mut f, 100.0).abs() < 0.5);
        assert!(gain_db_at(&mut f, 10_000.0).abs() < 0.5);
        let mut f = filter(FilterKind::Peak, 1000.0, 4.0, -6.0);
        assert!((gain_db_at(&mut f, 1000.0) + 6.0).abs() < 0.3);
    }

    #[test]
    fn low_shelf_response() {
        let mut f = filter(FilterKind::LowShelf, 1000.0, BUTTER, 6.0);
        assert!((gain_db_at(&mut f, 100.0) - 6.0).abs() < 0.7);
        assert!((gain_db_at(&mut f, 1000.0) - 3.0).abs() < 0.7);
        assert!(gain_db_at(&mut f, 10_000.0).abs() < 0.7);
    }

    #[test]
    fn high_shelf_response() {
        let mut f = filter(FilterKind::HighShelf, 1000.0, BUTTER, -6.0);
        assert!((gain_db_at(&mut f, 10_000.0) + 6.0).abs() < 0.7);
        assert!((gain_db_at(&mut f, 1000.0) + 3.0).abs() < 0.7);
        assert!(gain_db_at(&mut f, 100.0).abs() < 0.7);
    }

    #[test]
    fn allpass_keeps_level() {
        let mut f = filter(FilterKind::AllPass, 1000.0, 1.0, 0.0);
        for freq in [100.0, 1000.0, 10_000.0] {
            assert!(gain_db_at(&mut f, freq).abs() < 0.1, "freq {freq}");
        }
    }

    #[test]
    fn extreme_params_stay_finite_and_bounded() {
        let bad = [
            0.0,
            -1.0,
            1.0,
            1e9,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            1e-30,
        ];
        let noise = sine(997.0, 2400);
        for kind in ALL {
            for &freq in &bad {
                for &q in &bad {
                    for &g in &[1e6, -1e6, f32::NAN] {
                        let mut f = filter(kind, freq, q, g);
                        let mut l = noise.clone();
                        let mut r = noise.clone();
                        f.process(&mut l, &mut r);
                        assert!(
                            l.iter()
                                .chain(r.iter())
                                .all(|v| v.is_finite() && v.abs() < 1e4),
                            "{kind:?} f={freq} q={q} g={g}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn nan_input_gives_finite_output_and_recovers() {
        for kind in ALL {
            let mut f = filter(kind, 1000.0, 1.0, 6.0);
            let mut l = [0.5, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.1, 0.2];
            let mut r = l;
            f.process(&mut l, &mut r);
            assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()), "{kind:?}");
            let mut l = sine(1000.0, 4800);
            let mut r = l.clone();
            f.process(&mut l, &mut r);
            assert!(rms(&l) > 0.01 || kind == FilterKind::Notch, "{kind:?}");
        }
    }

    #[test]
    fn reset_clears_state() {
        let mut f = filter(FilterKind::LowPass, 200.0, 8.0, 0.0);
        let mut l = sine(200.0, 2000);
        let mut r = l.clone();
        f.process(&mut l, &mut r);
        assert!(rms(&l) > 0.1);
        f.reset();
        let mut l = [0.0; 256];
        let mut r = [0.0; 256];
        f.process(&mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|v| *v == 0.0));
    }

    #[test]
    fn parameter_change_settles_on_new_response() {
        let mut f = filter(FilterKind::LowPass, 1000.0, BUTTER, 0.0);
        let _ = gain_db_at(&mut f, 100.0);
        f.set_params(5000.0, BUTTER, 0.0);
        let mut fresh = filter(FilterKind::LowPass, 5000.0, BUTTER, 0.0);
        let _ = gain_db_at(&mut f, 100.0);
        let a = gain_db_at(&mut f, 5000.0);
        let b = gain_db_at(&mut fresh, 5000.0);
        assert!((a - b).abs() < 0.1, "{a} vs {b}");
    }

    #[test]
    fn parameter_change_is_smooth() {
        let mut f = Biquad::new(SR, FilterKind::LowPass, 8000.0, BUTTER, 0.0);
        let mut warm = sine(200.0, 4800);
        f.process(&mut warm);
        f.set_params(300.0, BUTTER, 0.0);
        let mut x = sine(200.0, 2400);
        f.process(&mut x);
        let max_step = x
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        // Sinus 200 Hz hat maximal 2*pi*200/48000 = 0.026 pro Sample.
        assert!(max_step < 0.05, "step {max_step}");
    }

    #[test]
    fn rapid_parameter_sweep_stays_stable() {
        for kind in ALL {
            let mut f = Biquad::new(SR, kind, 1000.0, 10.0, 12.0);
            let input = sine(440.0, 9600);
            let mut peak = 0.0f32;
            for (i, x) in input.iter().enumerate() {
                if i % 3 == 0 {
                    let fr = if i % 2 == 0 { 30.0 } else { 20_000.0 };
                    f.set_params(fr, 10.0, 12.0);
                }
                let y = f.process_sample(*x);
                assert!(y.is_finite(), "{kind:?}");
                peak = peak.max(y.abs());
            }
            assert!(peak < 100.0, "{kind:?} peak {peak}");
        }
    }

    #[test]
    fn channels_are_independent() {
        let mut f = filter(FilterKind::LowPass, 1000.0, BUTTER, 0.0);
        let mut l = sine(500.0, 1024);
        let mut r = [0.0; 1024];
        f.process(&mut l, &mut r);
        assert!(r.iter().all(|v| *v == 0.0));
        assert!(rms(&l) > 0.1);
    }

    #[test]
    fn unequal_lengths_do_not_panic() {
        let mut f = filter(FilterKind::Peak, 1000.0, 1.0, 3.0);
        let mut l = [0.1; 8];
        let mut r = [0.1; 3];
        f.process(&mut l, &mut r);
        f.process(&mut [], &mut r);
    }

    #[test]
    fn invalid_sample_rate_is_ignored() {
        let mut f = filter(FilterKind::LowPass, 1000.0, BUTTER, 0.0);
        f.set_sample_rate(f32::NAN);
        f.set_sample_rate(0.0);
        f.set_sample_rate(-1.0);
        assert!(gain_db_at(&mut f, 100.0).abs() < 0.5);
        assert!(gain_db_at(&mut f, 10_000.0) < -20.0);
    }
}
