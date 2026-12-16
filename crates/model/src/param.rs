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
    fn fmt(&self, _f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Ok(())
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
        _id: ParamId,
        _name: impl Into<String>,
        _min: f32,
        _max: f32,
        _default: f32,
    ) -> Result<Self, ParamError> {
        Err(ParamError::EmptyName)
    }

    /// Setzt die Einheit.
    #[must_use]
    pub fn with_unit(self, _unit: Unit) -> Self {
        self
    }

    /// Setzt die Kurve.
    ///
    /// # Errors
    ///
    /// [`ParamError::ExponentialNeedsPositiveMin`] bei exponentieller Kurve und `min <= 0`,
    /// [`ParamError::TooFewSteps`] bei weniger als 2 Stufen.
    pub fn with_curve(self, _curve: Curve) -> Result<Self, ParamError> {
        Ok(self)
    }

    /// Legt fest, ob der Parameter automatisierbar ist.
    #[must_use]
    pub fn automatable(self, _automatable: bool) -> Self {
        self
    }

    /// Ordnet den Parameter einer Gruppe zu, zum Beispiel "Filter".
    #[must_use]
    pub fn in_group(self, _group: impl Into<String>) -> Self {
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
    pub fn clamp(&self, _value: f32) -> f32 {
        _value
    }

    /// Bildet einen Wert gemäß der Kurve auf `[0, 1]` ab. Werte außerhalb des Bereichs werden
    /// vorher geklemmt, NaN wird wie der Standardwert behandelt. Bei gestuften Kurven ist das
    /// Ergebnis auf die nächste Stufe quantisiert.
    pub fn normalize(&self, _value: f32) -> f32 {
        0.0
    }

    /// Bildet einen normalisierten Wert gemäß der Kurve zurück auf den Wertebereich ab.
    /// `norm` wird auf `[0, 1]` begrenzt, NaN ergibt den Standardwert. Bei gestuften Kurven
    /// ist das Ergebnis auf die nächste Stufe quantisiert.
    pub fn denormalize(&self, _norm: f32) -> f32 {
        0.0
    }
}

#[cfg(test)]
mod tests;
