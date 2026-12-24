//! Automation: Lanes mit Punkten und Kurven für Spur, Send, Master und Insert Parameter.
//!
//! Siehe ADR 0040. Werte sind **normalisiert** (0 bis 1, `ParamDescriptor::normalize`), die
//! Umrechnung in Einheiten macht der Plan Bau. Die Kurvenformeln in [`PointCurve::shape`] und
//! die Auswertung in [`AutoLane::value_at`] sind die Referenz, die die Engine gleich nachbaut.
//!
//! Die Engine begrenzt später die Zahl der ausgewerteten Lanes mit `PLAN_MAX_LANES` (256,
//! Überzählige entfallen mit Zähler). Das Modell selbst kennt keine Grenze.

use serde::{Deserialize, Serialize};

use crate::id::{ParamId, TrackId};
use crate::time::Tick;

/// Kennung einer Automation Lane, im Projekt eindeutig (`Project::next_lane_id`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct LaneId(pub u32);

/// Was eine Lane automatisiert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoTarget {
    /// Spurpegel.
    TrackVolume(TrackId),
    /// Spur Panorama.
    TrackPan(TrackId),
    /// Spur stumm, Stufen (0 oder 1), die Schwelle legt der Plan Bau fest.
    TrackMute(TrackId),
    /// Sendepegel.
    Send {
        /// Spur, die sendet.
        track: TrackId,
        /// Send Platz.
        slot: u8,
    },
    /// Parameter eines Inserts (Effekt oder Plugin).
    Insert {
        /// Spur mit dem Insert.
        track: TrackId,
        /// Insert Platz.
        slot: u8,
        /// Parameter.
        param: ParamId,
    },
    /// Master Pegel.
    MasterVolume,
    /// Parameter eines Master Inserts.
    MasterInsert {
        /// Insert Platz.
        slot: u8,
        /// Parameter.
        param: ParamId,
    },
}

/// Verlauf vom Punkt zum nächsten Punkt.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointCurve {
    /// Stufe: der Wert des Punkts bleibt bis zum nächsten Punkt.
    Hold,
    /// Gerade.
    #[default]
    Linear,
    /// Langsam hinein, quadratisch.
    EaseIn,
    /// Langsam hinaus, quadratisch.
    EaseOut,
    /// S Form (Smoothstep).
    SCurve,
    /// Krümmung von -1 bis 1, 0 ist linear.
    Bend(f32),
}

impl PointCurve {
    /// Der Verlauf als Anteil: bildet den Fortschritt `t` in 0..1 auf 0..1 ab. `shape(0)` ist
    /// 0 und `shape(1)` ist 1 für jede Form, alle Formen sind monoton steigend.
    ///
    /// `t` wird auf 0..1 begrenzt, `NaN` zählt als 0. Formeln:
    ///
    /// * `Hold`: 0 für `t < 1`, 1 bei `t = 1`
    /// * `Linear`: `t`
    /// * `EaseIn`: `t²`
    /// * `EaseOut`: `1 - (1 - t)²`
    /// * `SCurve`: `3t² - 2t³`
    /// * `Bend(b)`: `t^k` mit `k = 4^b`, `b` auf -1..1 begrenzt (`NaN` zählt als 0). Also
    ///   `b = 1` gibt `t⁴` (spät steigend), `b = -1` gibt `t^0,25` (früh steigend).
    #[must_use]
    pub fn shape(self, t: f32) -> f32 {
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        match self {
            Self::Hold => {
                if t >= 1.0 {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Linear => t,
            Self::EaseIn => t * t,
            Self::EaseOut => {
                let u = 1.0 - t;
                1.0 - u * u
            }
            Self::SCurve => t * t * (3.0 - 2.0 * t),
            Self::Bend(b) => {
                let b = if b.is_nan() { 0.0 } else { b.clamp(-1.0, 1.0) };
                // Endpunkte exakt, powf liefert sie, aber 0^k mit k>0 und 1^k sind sicher.
                t.powf(4.0_f32.powf(b)).clamp(0.0, 1.0)
            }
        }
    }
}

/// Ein Punkt einer Lane.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoPoint {
    /// Position.
    pub tick: Tick,
    /// Wert, normalisiert 0 bis 1.
    pub value: f32,
    /// Verlauf von diesem Punkt zum nächsten.
    pub curve: PointCurve,
}

/// Aufnahme Modus einer Lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoMode {
    /// Die Lane wirkt nicht.
    Off,
    /// Die Lane wird abgespielt.
    #[default]
    Read,
    /// Aufnahme, solange der Regler gehalten wird.
    Touch,
    /// Aufnahme ab der ersten Berührung bis zum Stopp.
    Latch,
    /// Aufnahme über den ganzen Lauf.
    Write,
}

impl AutoMode {
    /// Der Modus, mit dem ein Projekt startet: `Touch`, `Latch` und `Write` werden zu `Read`,
    /// damit ein Projekt nie schreibend startet. `Off` und `Read` bleiben.
    #[must_use]
    pub fn normalised(self) -> Self {
        match self {
            Self::Off => Self::Off,
            Self::Read | Self::Touch | Self::Latch | Self::Write => Self::Read,
        }
    }
}

/// Eine Automation Lane: ein Ziel und seine Punkte.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutoLane {
    /// Kennung, im Projekt eindeutig.
    pub id: LaneId,
    /// Was automatisiert wird.
    pub target: AutoTarget,
    /// Modus dieser Lane.
    #[serde(default)]
    pub mode: AutoMode,
    /// Punkte nach `tick` sortiert, Ticks eindeutig. Änderungen über die Methoden, die das
    /// halten.
    #[serde(default)]
    pub points: Vec<AutoPoint>,
}

impl AutoLane {
    /// Legt eine leere Lane im Modus `Read` an.
    #[must_use]
    pub fn new(id: LaneId, target: AutoTarget) -> Self {
        Self {
            id,
            target,
            mode: AutoMode::Read,
            points: Vec::new(),
        }
    }

    /// Setzt einen Punkt ein und hält die Sortierung. Ein Punkt auf demselben Tick wird
    /// ersetzt. Der Wert wird auf 0..1 begrenzt (`NaN` wird 0).
    pub fn insert_point(&mut self, mut point: AutoPoint) {
        point.value = clamp01(point.value);
        match self.points.binary_search_by_key(&point.tick, |p| p.tick) {
            Ok(i) => {
                if let Some(slot) = self.points.get_mut(i) {
                    *slot = point;
                }
            }
            Err(i) => self.points.insert(i, point),
        }
    }

    /// Entfernt den Punkt auf `tick` und gibt ihn zurück.
    pub fn remove_point(&mut self, tick: Tick) -> Option<AutoPoint> {
        let i = self.points.binary_search_by_key(&tick, |p| p.tick).ok()?;
        Some(self.points.remove(i))
    }

    /// Verschiebt den Punkt auf `from` nach `to` mit neuem Wert, Kurve bleibt. Liegt dort schon
    /// ein anderer Punkt, wird er ersetzt. Gibt `false` zurück, wenn bei `from` kein Punkt ist.
    pub fn move_point(&mut self, from: Tick, to: Tick, value: f32) -> bool {
        let Some(mut point) = self.remove_point(from) else {
            return false;
        };
        point.tick = to;
        point.value = value;
        self.insert_point(point);
        true
    }

    /// Referenz Auswertung: der normalisierte Wert bei `tick`, `None` bei einer leeren Lane.
    ///
    /// Vor dem ersten Punkt gilt dessen Wert, nach dem letzten der des letzten. Dazwischen
    /// gilt `a.value + (b.value - a.value) * a.curve.shape(t)` mit dem linken Punkt `a`, dem
    /// rechten `b` und `t = (tick - a.tick) / (b.tick - a.tick)`.
    #[must_use]
    pub fn value_at(&self, tick: Tick) -> Option<f32> {
        let first = self.points.first()?;
        let last = self.points.last()?;
        if tick <= first.tick {
            return Some(first.value);
        }
        if tick >= last.tick {
            return Some(last.value);
        }
        let right = self.points.partition_point(|p| p.tick <= tick);
        let a = self.points.get(right.checked_sub(1)?)?;
        let b = self.points.get(right)?;
        let span = b.tick.0 - a.tick.0; // b.tick > a.tick durch die Sortierung
        let t = (tick.0 - a.tick.0) as f32 / span as f32;
        Some(a.value + (b.value - a.value) * a.curve.shape(t))
    }

    /// Setzt einen Aufnahme Modus auf `Read` zurück, siehe [`AutoMode::normalised`].
    pub fn normalise_mode(&mut self) {
        self.mode = self.mode.normalised();
    }
}

fn clamp01(v: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }
}

#[cfg(test)]
mod tests;
