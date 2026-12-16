//! Beschreibung von Parametern: Bereich, Einheit, Kurve, Standardwert.

use crate::ParamId;
use std::fmt;

/// Einheit eines Parameters, zur Anzeige und Eingabe in der Oberfläche.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Unit {
    /// Einheitenlos, zum Beispiel Schalter oder Stufen.
    None,
    /// Dezibel.
    Decibel,
    /// Hertz.
    Hertz,
    /// Prozent.
    Percent,
    /// Sekunden.
    Seconds,
    /// Millisekunden.
    Milliseconds,
    /// Halbtöne.
    Semitones,
    /// Stereo Position, links bis rechts.
    Pan,
    /// Schläge pro Minute.
    Bpm,
}

/// Abbildung zwischen dem Wertebereich und dem normalisierten Bereich 0 bis 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Curve {
    /// Gleichmäßig zwischen Minimum und Maximum.
    Linear,
    /// Gleiche Abstände im normalisierten Bereich entsprechen gleichen Verhältnissen.
    /// Gültig nur bei `min > 0`, gedacht für Frequenzen und Zeiten.
    Exponential,
    /// Der Wertebereich ist auf `steps` Werte quantisiert, gleichmäßig zwischen Minimum und
    /// Maximum verteilt. `steps` muss mindestens 2 sein.
    Stepped {
        /// Anzahl der Stufen, mindestens 2.
        steps: u32,
    },
}

/// Fehler beim Aufbau eines [`ParamDescriptor`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamError {
    /// Der Name ist leer oder besteht nur aus Leerraum.
    EmptyName,
    /// Minimum, Maximum oder Standardwert ist NaN oder unendlich.
    NotFinite,
    /// Das Minimum ist nicht kleiner als das Maximum.
    InvalidRange,
    /// Der Standardwert liegt außerhalb von `[min, max]`.
    DefaultOutOfRange,
    /// Eine exponentielle Kurve braucht `min > 0`.
    ExponentialNeedsPositiveMin,
    /// Eine gestufte Kurve braucht mindestens 2 Stufen.
    TooFewSteps,
}

impl fmt::Display for ParamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::EmptyName => "Der Name eines Parameters darf nicht leer sein",
            Self::NotFinite => "Minimum, Maximum und Standardwert müssen endliche Zahlen sein",
            Self::InvalidRange => "Das Minimum muss kleiner als das Maximum sein",
            Self::DefaultOutOfRange => "Der Standardwert muss zwischen Minimum und Maximum liegen",
            Self::ExponentialNeedsPositiveMin => {
                "Eine exponentielle Kurve braucht ein Minimum größer als 0"
            }
            Self::TooFewSteps => "Eine gestufte Kurve braucht mindestens 2 Stufen",
        };
        f.write_str(text)
    }
}

impl std::error::Error for ParamError {}

/// Beschreibung eines Parameters.
///
/// Der Deskriptor besitzt Strings und lebt deshalb nie im Audio Thread. Die Oberfläche nutzt
/// ihn für Anzeige und Eingabe, die Engine für das Klemmen eingehender Werte.
/// Aufgebaut wird er mit [`ParamDescriptor::new`] und den Builder Methoden, die Felder sind
/// privat, damit jeder Deskriptor gültig ist.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamDescriptor {
    id: ParamId,
    name: String,
    min: f32,
    max: f32,
    unit: Unit,
    curve: Curve,
    default: f32,
    automatable: bool,
    group: Option<String>,
}

impl ParamDescriptor {
    /// Legt einen Parameter an. Einheit ist [`Unit::None`], Kurve [`Curve::Linear`], er ist
    /// automatisierbar und gehört zu keiner Gruppe.
    ///
    /// # Errors
    ///
    /// Siehe [`ParamError`]: leerer Name, nicht endliche Werte, `min >= max` oder ein
    /// Standardwert außerhalb von `[min, max]`.
    pub fn new(
        id: ParamId,
        name: impl Into<String>,
        min: f32,
        max: f32,
        default: f32,
    ) -> Result<Self, ParamError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(ParamError::EmptyName);
        }
        if !(min.is_finite() && max.is_finite() && default.is_finite()) {
            return Err(ParamError::NotFinite);
        }
        if min >= max {
            return Err(ParamError::InvalidRange);
        }
        if default < min || default > max {
            return Err(ParamError::DefaultOutOfRange);
        }
        Ok(Self {
            id,
            name,
            min,
            max,
            unit: Unit::None,
            curve: Curve::Linear,
            default,
            automatable: true,
            group: None,
        })
    }

    /// Setzt die Einheit.
    #[must_use]
    pub fn with_unit(mut self, unit: Unit) -> Self {
        self.unit = unit;
        self
    }

    /// Setzt die Kurve.
    ///
    /// # Errors
    ///
    /// [`ParamError::ExponentialNeedsPositiveMin`] bei exponentieller Kurve und `min <= 0`,
    /// [`ParamError::TooFewSteps`] bei weniger als 2 Stufen.
    pub fn with_curve(mut self, curve: Curve) -> Result<Self, ParamError> {
        match curve {
            // min ist endlich, `<=` ist hier also eindeutig.
            Curve::Exponential if self.min <= 0.0 => {
                return Err(ParamError::ExponentialNeedsPositiveMin);
            }
            Curve::Stepped { steps } if steps < 2 => return Err(ParamError::TooFewSteps),
            _ => {}
        }
        self.curve = curve;
        Ok(self)
    }

    /// Legt fest, ob der Parameter automatisierbar ist.
    #[must_use]
    pub fn automatable(mut self, automatable: bool) -> Self {
        self.automatable = automatable;
        self
    }

    /// Ordnet den Parameter einer Gruppe zu, zum Beispiel "Filter".
    #[must_use]
    pub fn in_group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }

    /// Kennung des Parameters.
    pub fn id(&self) -> ParamId {
        self.id
    }

    /// Anzeigename.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Kleinster Wert.
    pub fn min(&self) -> f32 {
        self.min
    }

    /// Größter Wert.
    pub fn max(&self) -> f32 {
        self.max
    }

    /// Einheit.
    pub fn unit(&self) -> Unit {
        self.unit
    }

    /// Kurve.
    pub fn curve(&self) -> Curve {
        self.curve
    }

    /// Standardwert, immer in `[min, max]`.
    pub fn default_value(&self) -> f32 {
        self.default
    }

    /// Ob der Parameter automatisiert werden darf.
    pub fn is_automatable(&self) -> bool {
        self.automatable
    }

    /// Name der Gruppe, falls vorhanden.
    pub fn group(&self) -> Option<&str> {
        self.group.as_deref()
    }

    /// Begrenzt einen Wert auf `[min, max]`. NaN ergibt den Standardwert.
    ///
    /// Gestufte Kurven werden hier nicht quantisiert, nur der Bereich wird geklemmt.
    pub fn clamp(&self, value: f32) -> f32 {
        if value.is_nan() {
            return self.default;
        }
        // `f32::clamp` panict nur bei `min > max` oder NaN Grenzen. Beides schließen
        // `new` und die privaten Felder aus.
        value.clamp(self.min, self.max)
    }

    /// Bildet einen Wert gemäß der Kurve auf `[0, 1]` ab. Werte außerhalb des Bereichs werden
    /// vorher geklemmt, NaN wird wie der Standardwert behandelt. Bei gestuften Kurven ist das
    /// Ergebnis auf die nächste Stufe quantisiert.
    pub fn normalize(&self, value: f32) -> f32 {
        // Alle Rechnungen laufen in f64: Bereiche wie `-f32::MAX..f32::MAX` oder
        // `1e-30..1e30` würden in f32 überlaufen.
        let value = f64::from(self.clamp(value));
        let (min, max) = (f64::from(self.min), f64::from(self.max));
        let norm = match self.curve {
            Curve::Linear => (value - min) / (max - min),
            // Logarithmen einzeln, nicht `ln(value / min)`: das Verhältnis kann überlaufen.
            Curve::Exponential => (value.ln() - min.ln()) / (max.ln() - min.ln()),
            Curve::Stepped { steps } => quantize((value - min) / (max - min), steps),
        };
        // Feste Grenzen, `clamp` kann hier nicht panicken.
        norm.clamp(0.0, 1.0) as f32
    }

    /// Bildet einen normalisierten Wert gemäß der Kurve zurück auf den Wertebereich ab.
    /// `norm` wird auf `[0, 1]` begrenzt, NaN ergibt den Standardwert. Bei gestuften Kurven
    /// ist das Ergebnis auf die nächste Stufe quantisiert.
    pub fn denormalize(&self, norm: f32) -> f32 {
        if norm.is_nan() {
            return self.default;
        }
        let t = f64::from(norm).clamp(0.0, 1.0);
        let t = match self.curve {
            Curve::Stepped { steps } => quantize(t, steps),
            Curve::Linear | Curve::Exponential => t,
        };
        // Die Ränder exakt zurückgeben, damit Rundungsfehler sie nicht verschieben.
        if t <= 0.0 {
            return self.min;
        }
        if t >= 1.0 {
            return self.max;
        }
        let (min, max) = (f64::from(self.min), f64::from(self.max));
        let value = match self.curve {
            Curve::Exponential => (min.ln() + t * (max.ln() - min.ln())).exp(),
            Curve::Linear | Curve::Stepped { .. } => min + t * (max - min),
        };
        // Rundung nach f32 darf den Bereich nicht verlassen.
        (value as f32).clamp(self.min, self.max)
    }
}

/// Rastet `t` aus `[0, 1]` auf die nächste von `steps` gleichmäßig verteilten Stufen ein.
fn quantize(t: f64, steps: u32) -> f64 {
    // `steps >= 2` ist durch `with_curve` garantiert, die Absicherung hält die Rechnung
    // auch ohne diese Annahme frei von Division durch 0 und Unterlauf.
    let last = f64::from(steps.saturating_sub(1).max(1));
    (t * last).round() / last
}

#[cfg(test)]
mod tests;
