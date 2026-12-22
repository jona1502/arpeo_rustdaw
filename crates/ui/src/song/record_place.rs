//! Wo die Datei einer Aufnahme auf der Zeitleiste liegt (ADR 0027), ohne gpui und ohne
//! Dateizugriff. Dieselbe Rechnung gilt für den fertigen Clip und den wachsenden Clip.

use rustdaw_model::{Project, Tick};

use super::import::shift_earlier;

/// Wie die Datei einer Aufnahme zeitlich zur Wiedergabe lag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TakeTiming {
    /// Songposition, an der die Wiedergabe für die Aufnahme losging, ohne Latenzausgleich.
    pub start: Tick,
    /// Latenzausgleich in Mikrosekunden.
    pub lead_micros: u64,
    /// So viele Mikrosekunden der Datei entstanden, bevor die Position lief.
    pub wait_micros: u64,
}

/// Wo ein Clip der Datei liegt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// Beginn des Clips.
    pub start: Tick,
    /// So viele Sekunden am Anfang der Datei liegen vor dem Clip: sie bleiben in der Datei, der
    /// Clip beginnt per Offset dahinter.
    pub skip_seconds: f64,
}

impl From<Tick> for Placement {
    fn from(start: Tick) -> Self {
        Self {
            start,
            skip_seconds: 0.0,
        }
    }
}

/// Der Platz der Datei zu `timing`.
#[must_use]
pub fn place(project: &Project, timing: TakeTiming) -> Placement {
    Placement::from(shift_earlier(
        project,
        timing.start,
        timing.lead_micros as f64 / 1e6,
    ))
}
