//! Parameter Glaettung und Eingabepruefung fuer die Modulationseffekte.
//!
//! `Smoothed` ist eine Einpol Glaettung, die sich dem Ziel nur annaehert. `Ramp` ist eine
//! lineare Rampe mit fester Laenge in Samples: sie erreicht das Ziel genau und steht danach
//! still, ihr groesster Schritt ist die Aenderung geteilt durch die Laenge.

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

/// Lineare Rampe zu einem Ziel ueber eine feste Anzahl Samples.
///
/// Ein neues Ziel startet die Rampe vom aktuellen Wert aus neu, auch mitten in einer laufenden.
/// Nach `len` Schritten steht der Wert genau auf dem Ziel und bleibt dort, [`Ramp::is_settled`]
/// meldet das, damit der Aufrufer den Weg je Sample ganz ueberspringen kann.
#[derive(Clone, Copy, Debug)]
pub struct Ramp {
    cur: f32,
    target: f32,
    step: f32,
    left: u32,
    len: u32,
}

impl Ramp {
    /// Startet ruhend auf `value`, eine Aenderung dauert `len` Samples (mindestens 1).
    pub fn new(value: f32, len: u32) -> Self {
        Self {
            cur: value,
            target: value,
            step: 0.0,
            left: 0,
            len: len.max(1),
        }
    }

    /// Setzt ein neues Ziel. Nicht endliche Werte werden ignoriert, dasselbe Ziel noch einmal
    /// aendert nichts. Der Wert selbst springt nicht, erst [`Ramp::tick`] bewegt ihn.
    pub fn set_target(&mut self, value: f32) {
        if !value.is_finite() || value == self.target {
            return;
        }
        self.target = value;
        self.left = self.len;
        self.step = (value - self.cur) / self.len as f32;
    }

    /// Springt auf das Ziel.
    pub fn snap(&mut self) {
        self.cur = self.target;
        self.left = 0;
    }

    /// Aktueller Wert.
    pub fn get(&self) -> f32 {
        self.cur
    }

    /// Ziel der Rampe.
    pub fn target(&self) -> f32 {
        self.target
    }

    /// Ob der Wert auf dem Ziel steht.
    pub fn is_settled(&self) -> bool {
        self.left == 0
    }

    /// Ein Sample weiter, liefert den neuen Wert. Der letzte Schritt landet genau auf dem Ziel.
    pub fn tick(&mut self) -> f32 {
        if self.left > 0 {
            self.left -= 1;
            self.cur = if self.left == 0 {
                self.target
            } else {
                self.cur + self.step
            };
        }
        self.cur
    }
}

/// Ein Wahlwert, der nur bei ausgeblendetem Effekt wechselt, damit der Wechsel nicht knackt.
///
/// Der Aufrufer mischt den Effekt mit dem Anteil aus [`Switched::tick`] zum trockenen Signal und
/// rechnet mit [`Switched::get`]. Ein Wechsel blendet aus, tauscht den Wert und blendet ein, je
/// `len` Samples.
#[derive(Clone, Copy, Debug)]
pub struct Switched<T> {
    now: T,
    wanted: T,
    gain: Ramp,
}

impl<T: Copy + PartialEq> Switched<T> {
    /// Startet ruhend auf `value`.
    pub fn new(value: T, len: u32) -> Self {
        Self {
            now: value,
            wanted: value,
            gain: Ramp::new(1.0, len),
        }
    }

    /// Waehlt einen Wert. Mit `jump` gilt er sofort.
    pub fn set(&mut self, value: T, jump: bool) {
        self.wanted = value;
        if jump {
            self.snap();
        }
    }

    /// Uebernimmt den gewaehlten Wert ohne Blende.
    pub fn snap(&mut self) {
        self.now = self.wanted;
        self.gain.set_target(1.0);
        self.gain.snap();
    }

    /// Dauer einer Blende in Samples, ab dem naechsten Wechsel.
    pub fn set_len(&mut self, len: u32) {
        self.gain.len = len.max(1);
    }

    /// Der Wert, mit dem gerade gerechnet wird.
    pub fn get(&self) -> T {
        self.now
    }

    /// Der gewaehlte Wert, auch wenn er noch nicht gilt.
    pub fn wanted(&self) -> T {
        self.wanted
    }

    /// Ein Sample weiter: Anteil des Effekts und ob der Wert gerade gewechselt hat.
    pub fn tick(&mut self) -> (f32, bool) {
        let mut changed = false;
        if self.now != self.wanted {
            self.gain.set_target(0.0);
            if self.gain.is_settled() {
                self.now = self.wanted;
                changed = true;
            }
        }
        if self.now == self.wanted {
            self.gain.set_target(1.0);
        }
        if self.gain.is_settled() {
            return (self.gain.get(), changed);
        }
        let g = self.gain.tick();
        // Weich an beiden Enden.
        (g * g * (3.0 - 2.0 * g), changed)
    }
}

/// Laenge einer Rampe von `seconds` bei der Abtastrate `sr` in Samples, mindestens 1.
/// Nicht endliche Eingaben ergeben 1.
pub fn ramp_len(seconds: f32, sr: f32) -> u32 {
    let n = (seconds * sr).round();
    if n.is_finite() && n >= 1.0 {
        // `as` saettigt bei u32::MAX.
        n as u32
    } else if n.is_infinite() && n > 0.0 {
        u32::MAX
    } else {
        1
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
    fn ramp_reaches_the_target_after_its_length_and_stops() {
        let mut r = Ramp::new(0.0, 100);
        assert!(r.is_settled());
        r.set_target(1.0);
        assert!(!r.is_settled());
        assert_eq!(r.get(), 0.0, "set_target springt nicht");
        let mut prev = 0.0;
        for i in 1..100 {
            let v = r.tick();
            assert!(v > prev && v < 1.0, "Sample {i}: {v}");
            assert!(
                v - prev <= 1.0 / 100.0 + 1e-6,
                "Sample {i}: Schritt {}",
                v - prev
            );
            prev = v;
        }
        assert_eq!(r.tick(), 1.0, "genau auf dem Ziel");
        assert!(r.is_settled());
        assert_eq!(r.tick(), 1.0, "steht danach still");
        assert_eq!(r.target(), 1.0);
    }

    #[test]
    fn retarget_mid_ramp_continues_from_the_current_value() {
        let mut r = Ramp::new(0.0, 100);
        r.set_target(1.0);
        for _ in 0..50 {
            r.tick();
        }
        let mid = r.get();
        assert!((mid - 0.5).abs() < 1e-4, "{mid}");
        r.set_target(0.0);
        let first = r.tick();
        assert!(
            first < mid && mid - first <= mid / 100.0 + 1e-6,
            "{mid} -> {first}"
        );
        for _ in 1..99 {
            r.tick();
        }
        assert!(!r.is_settled());
        assert_eq!(r.tick(), 0.0);
        assert!(r.is_settled());
    }

    #[test]
    fn same_target_keeps_the_ramp_and_non_finite_is_ignored() {
        let mut r = Ramp::new(0.0, 10);
        r.set_target(1.0);
        for _ in 0..5 {
            r.tick();
        }
        // Dasselbe Ziel noch einmal startet die Rampe nicht neu.
        r.set_target(1.0);
        for _ in 0..4 {
            r.tick();
        }
        assert_eq!(r.tick(), 1.0);
        r.set_target(f32::NAN);
        r.set_target(f32::INFINITY);
        assert!(r.is_settled());
        assert_eq!((r.get(), r.target()), (1.0, 1.0));
    }

    #[test]
    fn snap_jumps_and_a_zero_length_still_moves() {
        let mut r = Ramp::new(0.2, 480);
        r.set_target(0.8);
        r.tick();
        r.snap();
        assert_eq!(r.get(), 0.8);
        assert!(r.is_settled());
        let mut r = Ramp::new(0.0, 0);
        r.set_target(1.0);
        assert_eq!(r.tick(), 1.0);
    }

    #[test]
    fn ramp_len_counts_samples_and_stays_positive() {
        assert_eq!(ramp_len(0.01, 48_000.0), 480);
        assert_eq!(ramp_len(0.01, 44_100.0), 441);
        assert_eq!(ramp_len(0.0, 48_000.0), 1);
        assert_eq!(ramp_len(f32::NAN, 48_000.0), 1);
        assert_eq!(ramp_len(0.01, f32::NAN), 1);
        assert_eq!(ramp_len(1e9, 1e9), u32::MAX);
    }

    #[test]
    fn coef_is_between_zero_and_one_and_faster_for_short_times() {
        let fast = coef(0.001, 48_000.0);
        let slow = coef(0.1, 48_000.0);
        assert!(0.0 < slow && slow < fast && fast < 1.0);
    }
}
