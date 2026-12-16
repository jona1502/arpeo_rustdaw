//! Parameter Glaettung und Eingabepruefung fuer die Modulationseffekte.

/// Einpol Glaettung eines Parameters mit direktem Sprung vor dem ersten Block.
#[derive(Clone, Copy, Debug)]
pub struct Smoothed {
    cur: f32,
    target: f32,
}

impl Smoothed {
    /// Startet auf `value`.
    pub fn new(value: f32) -> Self {
        Self {
            cur: value,
            target: value,
        }
    }

    /// Setzt ein neues Ziel. Nicht endliche Werte werden ignoriert, alle
    /// anderen auf `lo..=hi` begrenzt. Mit `jump` springt der Wert sofort.
    pub fn set(&mut self, value: f32, lo: f32, hi: f32, jump: bool) {
        self.target = clamp_finite(self.target, value, lo, hi);
        if jump {
            self.cur = self.target;
        }
    }

    /// Springt auf das Ziel.
    pub fn snap(&mut self) {
        self.cur = self.target;
    }

    /// Aktueller Wert.
    pub fn get(&self) -> f32 {
        self.cur
    }

    /// Ein Schritt zum Ziel mit Koeffizient `coef` (siehe [`coef`]).
    pub fn next(&mut self, coef: f32) -> f32 {
        let next = self.cur + (self.target - self.cur) * coef;
        // Bewegt sich der Wert nicht mehr (Rundung), direkt einrasten.
        self.cur = if next == self.cur { self.target } else { next };
        self.cur
    }
}

/// Koeffizient einer Einpol Glaettung mit Zeitkonstante `seconds`.
pub fn coef(seconds: f32, sr: f32) -> f32 {
    1.0 - (-1.0 / (seconds.max(1e-5) * sr.max(1.0))).exp()
}

/// Uebernimmt `value` begrenzt auf `lo..=hi`, bei NaN oder inf bleibt `old`.
pub fn clamp_finite(old: f32, value: f32, lo: f32, hi: f32) -> f32 {
    if value.is_finite() {
        value.clamp(lo, hi)
    } else {
        old
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_finite_ignores_non_finite_and_clamps() {
        assert_eq!(clamp_finite(0.5, f32::NAN, 0.0, 1.0), 0.5);
        assert_eq!(clamp_finite(0.5, f32::INFINITY, 0.0, 1.0), 0.5);
        assert_eq!(clamp_finite(0.5, 3.0, 0.0, 1.0), 1.0);
        assert_eq!(clamp_finite(0.5, -3.0, 0.0, 1.0), 0.0);
        assert_eq!(clamp_finite(0.5, 0.25, 0.0, 1.0), 0.25);
    }

    #[test]
    fn jump_sets_value_at_once_otherwise_glides() {
        let mut s = Smoothed::new(0.0);
        s.set(1.0, 0.0, 2.0, true);
        assert_eq!(s.get(), 1.0);
        s.set(2.0, 0.0, 2.0, false);
        let c = coef(0.01, 48_000.0);
        let first = s.next(c);
        assert!(first > 1.0 && first < 2.0);
        for _ in 0..48_000 {
            s.next(c);
        }
        assert_eq!(s.get(), 2.0);
    }

    #[test]
    fn set_ignores_nan_and_snap_reaches_target() {
        let mut s = Smoothed::new(0.3);
        s.set(f32::NAN, 0.0, 1.0, true);
        assert_eq!(s.get(), 0.3);
        s.set(0.9, 0.0, 1.0, false);
        s.snap();
        assert_eq!(s.get(), 0.9);
    }

    #[test]
    fn coef_is_between_zero_and_one_and_faster_for_short_times() {
        let fast = coef(0.001, 48_000.0);
        let slow = coef(0.1, 48_000.0);
        assert!(0.0 < slow && slow < fast && fast < 1.0);
    }
}
