//! Drehregler: Umrechnung zwischen Wert und Anteil, Ziehen mit Feinmodus, Mausrad, Text.
//!
//! Die Logik in [`KnobSpec`] und [`KnobState`] kennt kein gpui. Der Regler wird senkrecht
//! gezogen: nach oben wird der Wert größer. Der Wert liegt immer in seiner natürlichen
//! Einheit (Hz, dB, ms, Anteil 0 bis 1), die Kennlinie bestimmt nur, wie er auf den Weg
//! des Reglers verteilt wird.

/// Kennlinie vom Wert auf den Weg des Reglers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mapping {
    /// Gleiche Wertänderung je Weg. Passt zu dB und zu Anteilen.
    Linear,
    /// Gleiches Verhältnis je Weg. Passt zu Hz und ms. Liegt das Minimum bei 0 oder darunter,
    /// wird um den Betrag so verschoben, dass das Minimum bei 1 liegt.
    Log,
}

/// Einheit des Werts, sie bestimmt die Beschriftung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// Zahl ohne Einheit, etwa die Güte Q.
    None,
    /// Hertz, ab 1000 als kHz.
    Hz,
    /// Dezibel mit Vorzeichen.
    Db,
    /// Millisekunden, ab 1000 als Sekunden.
    Ms,
    /// Anteil 0 bis 1, angezeigt als Prozent.
    Percent,
}

/// Wegstrecke in Pixeln für den ganzen Bereich beim Ziehen.
pub const DRAG_PIXELS: f32 = 160.0;
/// Verhältnis von Mausweg zu Wertänderung im Feinmodus (Umschalt gedrückt).
pub const FINE_FACTOR: f32 = 0.1;
/// Anteil des Bereichs je Rastschritt des Mausrads.
pub const WHEEL_STEP: f32 = 0.02;

/// Bereich, Standard, Kennlinie und Einheit eines Reglers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KnobSpec {
    /// Kleinster Wert.
    pub min: f32,
    /// Größter Wert.
    pub max: f32,
    /// Wert nach Doppelklick und Zurücksetzen.
    pub default: f32,
    /// Kennlinie.
    pub mapping: Mapping,
    /// Einheit für die Beschriftung.
    pub unit: Unit,
}

impl KnobSpec {
    /// Neue Beschreibung. `min` muss unter `max` liegen.
    pub const fn new(min: f32, max: f32, default: f32, mapping: Mapping, unit: Unit) -> Self {
        Self {
            min,
            max,
            default,
            mapping,
            unit,
        }
    }

    /// Klemmt in den Bereich. NaN ergibt den Standard.
    pub fn clamp(&self, value: f32) -> f32 {
        if value.is_nan() {
            self.default
        } else {
            value.clamp(self.min, self.max)
        }
    }

    /// Verschiebung für die logarithmische Kennlinie, damit das Minimum bei 1 oder darüber liegt.
    fn log_shift(&self) -> f32 {
        if self.min > 0.0 { 0.0 } else { 1.0 - self.min }
    }

    /// Anteil 0 bis 1 des Werts auf dem Weg. Außerhalb wird geklemmt, NaN ergibt den Anteil
    /// des Standards.
    pub fn to_frac(&self, value: f32) -> f32 {
        let value = self.clamp(value);
        let span = self.max - self.min;
        if span.is_nan() || span <= 0.0 {
            return 0.0;
        }
        let frac = match self.mapping {
            Mapping::Linear => (value - self.min) / span,
            Mapping::Log => {
                let s = self.log_shift();
                let lo = (self.min + s).ln();
                let hi = (self.max + s).ln();
                ((value + s).ln() - lo) / (hi - lo)
            }
        };
        frac.clamp(0.0, 1.0)
    }

    /// Wert zum Anteil 0 bis 1. Anteile außerhalb werden geklemmt, NaN ergibt den Standard.
    pub fn from_frac(&self, frac: f32) -> f32 {
        if frac.is_nan() {
            return self.default;
        }
        let frac = frac.clamp(0.0, 1.0);
        let value = match self.mapping {
            Mapping::Linear => self.min + frac * (self.max - self.min),
            Mapping::Log => {
                let s = self.log_shift();
                let lo = (self.min + s).ln();
                let hi = (self.max + s).ln();
                (lo + frac * (hi - lo)).exp() - s
            }
        };
        self.clamp(value)
    }

    /// Text zum Wert mit Einheit, etwa "1,5 kHz", "-3,0 dB", "250 ms", "35 %".
    pub fn format(&self, value: f32) -> String {
        let v = self.clamp(value);
        match self.unit {
            Unit::Hz if v >= 1000.0 => format!("{} kHz", decimal(v / 1000.0, 1, true)),
            Unit::Hz => format!("{} Hz", decimal(v, 0, false)),
            Unit::Db => {
                let r = (v * 10.0).round() / 10.0;
                if r == 0.0 {
                    "0,0 dB".to_string()
                } else {
                    format!("{} dB", comma(&format!("{r:+.1}")))
                }
            }
            Unit::Ms if v >= 1000.0 => format!("{} s", decimal(v / 1000.0, 1, false)),
            Unit::Ms if v >= 100.0 => format!("{} ms", decimal(v, 0, false)),
            Unit::Ms => format!("{} ms", decimal(v, 1, true)),
            Unit::Percent => format!("{} %", decimal(v * 100.0, 0, false)),
            Unit::None if v.abs() >= 10.0 => decimal(v, 1, false),
            Unit::None => decimal(v, 2, false),
        }
    }
}

/// Zahl mit deutschem Komma. Mit `trim` entfällt eine Nachkommastelle 0 ("20,0" wird "20").
fn decimal(v: f32, places: usize, trim: bool) -> String {
    let text = comma(&format!("{v:.places$}"));
    if trim {
        text.strip_suffix(",0").map_or(text.clone(), str::to_string)
    } else {
        text
    }
}

/// Ersetzt den Dezimalpunkt durch ein Komma.
fn comma(text: &str) -> String {
    text.replace('.', ",")
}

/// Wert eines Reglers und laufende Ziehbewegung.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KnobState {
    spec: KnobSpec,
    value: f32,
    drag: Option<Drag>,
}

/// Bezugspunkt einer Ziehbewegung.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    anchor_y: f32,
    anchor_frac: f32,
    last_y: f32,
    fine: bool,
}

impl KnobState {
    /// Neuer Regler auf dem Standardwert.
    pub fn new(spec: KnobSpec) -> Self {
        Self {
            spec,
            value: spec.clamp(spec.default),
            drag: None,
        }
    }

    /// Die Beschreibung.
    pub fn spec(&self) -> &KnobSpec {
        &self.spec
    }

    /// Der aktuelle Wert.
    pub fn value(&self) -> f32 {
        self.value
    }

    /// Anteil 0 bis 1 des aktuellen Werts.
    pub fn frac(&self) -> f32 {
        self.spec.to_frac(self.value)
    }

    /// Setzt den Wert von außen (geklemmt). Während des Ziehens bleibt er unverändert.
    /// Liefert `true` bei Änderung.
    pub fn set_value(&mut self, value: f32) -> bool {
        if self.drag.is_some() {
            return false;
        }
        self.store(value)
    }

    /// Übernimmt `value` (geklemmt) und meldet, ob sich etwas geändert hat.
    fn store(&mut self, value: f32) -> bool {
        let value = self.spec.clamp(value);
        let changed = value != self.value;
        self.value = value;
        changed
    }

    /// Setzt auf den Standard zurück und beendet ein Ziehen. Liefert `true` bei Änderung.
    pub fn reset(&mut self) -> bool {
        self.drag = None;
        self.store(self.spec.default)
    }

    /// Beginnt ein Ziehen bei `y` (Pixel, nach unten wachsend). Der Wert springt nicht.
    pub fn begin_drag(&mut self, y: f32, fine: bool) {
        if !y.is_finite() {
            return;
        }
        self.drag = Some(Drag {
            anchor_y: y,
            anchor_frac: self.frac(),
            last_y: y,
            fine,
        });
    }

    /// Setzt das Ziehen bei `y` fort. Wechselt `fine` mitten im Ziehen, wird neu angesetzt,
    /// damit der Wert nicht springt. Liefert `true` bei Änderung.
    pub fn drag_to(&mut self, y: f32, fine: bool) -> bool {
        let Some(mut drag) = self.drag else {
            return false;
        };
        if !y.is_finite() {
            return false;
        }
        if drag.fine != fine {
            drag.anchor_y = drag.last_y;
            drag.anchor_frac = self.frac();
            drag.fine = fine;
        }
        drag.last_y = y;
        let factor = if fine { FINE_FACTOR } else { 1.0 };
        let frac = (drag.anchor_frac + (drag.anchor_y - y) / DRAG_PIXELS * factor).clamp(0.0, 1.0);
        self.drag = Some(drag);
        self.store(self.spec.from_frac(frac))
    }

    /// Beendet das Ziehen.
    pub fn end_drag(&mut self) {
        self.drag = None;
    }

    /// Läuft gerade ein Ziehen.
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Mausrad: `notches` Rastschritte, positiv erhöht den Wert. Mit `fine` ein Zehntel.
    /// Liefert `true` bei Änderung.
    pub fn wheel(&mut self, notches: f32, fine: bool) -> bool {
        if !notches.is_finite() || self.drag.is_some() {
            return false;
        }
        let factor = if fine { FINE_FACTOR } else { 1.0 };
        let frac = (self.frac() + notches * WHEEL_STEP * factor).clamp(0.0, 1.0);
        self.store(self.spec.from_frac(frac))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HZ: KnobSpec = KnobSpec::new(20.0, 20_000.0, 1000.0, Mapping::Log, Unit::Hz);
    const DB: KnobSpec = KnobSpec::new(-36.0, 36.0, 0.0, Mapping::Linear, Unit::Db);
    const MS: KnobSpec = KnobSpec::new(0.0, 2000.0, 250.0, Mapping::Log, Unit::Ms);
    const PCT: KnobSpec = KnobSpec::new(0.0, 1.0, 0.3, Mapping::Linear, Unit::Percent);

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3 * (1.0 + b.abs())
    }

    #[test]
    fn linear_maps_ends_and_middle() {
        assert!(close(DB.to_frac(-36.0), 0.0));
        assert!(close(DB.to_frac(36.0), 1.0));
        assert!(close(DB.to_frac(0.0), 0.5));
        assert!(close(DB.from_frac(0.25), -18.0));
    }

    #[test]
    fn log_gives_equal_frac_per_octave() {
        assert!(close(HZ.to_frac(20.0), 0.0));
        assert!(close(HZ.to_frac(20_000.0), 1.0));
        // 20 Hz bis 20 kHz sind drei Dekaden, 200 Hz liegt bei einem Drittel.
        assert!(close(HZ.to_frac(200.0), 1.0 / 3.0));
        assert!(close(HZ.to_frac(2000.0), 2.0 / 3.0));
        assert!(close(HZ.from_frac(0.5), 632.455_5));
    }

    #[test]
    fn log_with_zero_minimum_is_shifted() {
        assert!(close(MS.to_frac(0.0), 0.0));
        assert!(close(MS.to_frac(2000.0), 1.0));
        assert!(close(MS.from_frac(0.0), 0.0));
        assert!(close(MS.from_frac(1.0), 2000.0));
        // Die untere Hälfte des Wegs deckt weniger als ein Viertel des Bereichs ab.
        assert!(MS.from_frac(0.5) < 100.0);
        assert!(MS.from_frac(0.5) > 20.0);
    }

    #[test]
    fn round_trip_and_monotonic() {
        for spec in [HZ, DB, MS, PCT] {
            let mut last = spec.from_frac(0.0);
            for i in 1..=200 {
                let f = i as f32 / 200.0;
                let v = spec.from_frac(f);
                assert!(v > last, "{spec:?} {f}");
                assert!(close(spec.to_frac(v), f), "{spec:?} {f}");
                last = v;
            }
        }
    }

    #[test]
    fn out_of_range_and_nan_are_safe() {
        assert!(close(DB.clamp(99.0), 36.0));
        assert!(close(DB.clamp(-99.0), -36.0));
        assert!(close(DB.clamp(f32::NAN), 0.0));
        assert!(close(HZ.to_frac(1.0), 0.0));
        assert!(close(HZ.to_frac(1e9), 1.0));
        assert!(close(HZ.to_frac(f32::NAN), HZ.to_frac(1000.0)));
        assert!(close(HZ.from_frac(-3.0), 20.0));
        assert!(close(HZ.from_frac(7.0), 20_000.0));
        assert!(close(HZ.from_frac(f32::NAN), 1000.0));
    }

    #[test]
    fn format_uses_units() {
        assert_eq!(HZ.format(440.0), "440 Hz");
        assert_eq!(HZ.format(1500.0), "1,5 kHz");
        assert_eq!(HZ.format(20_000.0), "20 kHz");
        assert_eq!(DB.format(-3.0), "-3,0 dB");
        assert_eq!(DB.format(2.54), "+2,5 dB");
        assert_eq!(DB.format(0.0), "0,0 dB");
        assert_eq!(MS.format(250.0), "250 ms");
        assert_eq!(MS.format(12.5), "12,5 ms");
        assert_eq!(MS.format(2000.0), "2,0 s");
        assert_eq!(PCT.format(0.35), "35 %");
        let q = KnobSpec::new(0.1, 20.0, 1.0, Mapping::Log, Unit::None);
        assert_eq!(q.format(0.707), "0,71");
        assert_eq!(q.format(12.0), "12,0");
    }

    #[test]
    fn drag_up_raises_without_jumping() {
        let mut k = KnobState::new(DB);
        k.begin_drag(300.0, false);
        assert!(close(k.value(), 0.0));
        assert!(k.drag_to(300.0 - DRAG_PIXELS / 2.0, false));
        assert!(close(k.value(), 36.0));
        assert!(k.drag_to(300.0 + DRAG_PIXELS / 4.0, false));
        assert!(close(k.value(), -18.0));
        assert!(k.drag_to(-5000.0, false));
        assert!(close(k.value(), 36.0));
        k.end_drag();
        assert!(!k.is_dragging());
        assert!(!k.drag_to(0.0, false));
    }

    #[test]
    fn fine_drag_is_a_tenth_and_switching_does_not_jump() {
        let mut k = KnobState::new(PCT);
        k.begin_drag(100.0, true);
        k.drag_to(100.0 - DRAG_PIXELS, true);
        assert!(close(k.value(), 0.3 + 0.1));
        let before = k.value();
        // Wechsel auf grob an derselben Stelle ändert nichts.
        k.drag_to(100.0 - DRAG_PIXELS, false);
        assert!(close(k.value(), before));
        k.drag_to(100.0 - DRAG_PIXELS - 16.0, false);
        assert!(close(k.value(), before + 0.1));
    }

    #[test]
    fn reset_and_set_value() {
        let mut k = KnobState::new(HZ);
        assert!(close(k.value(), 1000.0));
        assert!(k.set_value(5000.0));
        assert!(!k.set_value(5000.0));
        assert!(k.set_value(1e9));
        assert!(close(k.value(), 20_000.0));
        assert!(k.reset());
        assert!(close(k.value(), 1000.0));
        assert!(!k.reset());
        k.begin_drag(0.0, false);
        assert!(!k.set_value(50.0), "während des Ziehens gesperrt");
        k.reset();
        assert!(!k.is_dragging());
    }

    #[test]
    fn wheel_steps_and_fine() {
        let mut k = KnobState::new(DB);
        assert!(k.wheel(1.0, false));
        assert!(close(k.value(), 0.0 + 72.0 * WHEEL_STEP));
        assert!(k.wheel(-2.0, false));
        assert!(close(k.value(), -72.0 * WHEEL_STEP));
        k.reset();
        assert!(k.wheel(1.0, true));
        assert!(close(k.value(), 72.0 * WHEEL_STEP * FINE_FACTOR));
        assert!(!k.wheel(0.0, false));
        assert!(!k.wheel(f32::NAN, false));
        k.set_value(36.0);
        assert!(!k.wheel(5.0, false), "am Anschlag keine Änderung");
    }
}
