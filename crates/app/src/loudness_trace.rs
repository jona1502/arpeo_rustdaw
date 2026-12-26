//! Verlauf der Lautheit über dem Song (ADR 0076): zu jeder Stelle die letzte Kurzzeit und
//! Momentan Lautheit und der größte True Peak samt seiner Stelle.
//!
//! Der Verlauf hängt an der Songposition, nicht an der Zeit seit dem Start. Läuft eine Stelle noch
//! einmal (Schleife), ersetzt der neue Wert die Lautheit, der True Peak behält das Maximum.

use rustdaw_analysis::LiveStep;

/// Breite eines Punkts in Ticks, ein Zweiunddreißigstel (62 ms bei 120 BPM).
pub const TRACE_TICKS: u64 = rustdaw_model::PPQ / 8;
/// Mehr Punkte hebt der Verlauf nicht auf, das sind über 2000 Takte im 4/4.
const MAX_POINTS: usize = 1 << 16;

/// Ein Punkt des Verlaufs, ohne Messung `-inf`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TracePoint {
    /// Momentan Lautheit in LUFS.
    pub momentary: f32,
    /// Kurzzeit Lautheit in LUFS.
    pub short: f32,
    /// Größter True Peak in dBTP.
    pub peak: f32,
    /// Seine Stelle in Ticks.
    pub peak_tick: u32,
}

impl TracePoint {
    /// Nichts gemessen.
    pub const NONE: Self = Self {
        momentary: f32::NEG_INFINITY,
        short: f32::NEG_INFINITY,
        peak: f32::NEG_INFINITY,
        peak_tick: 0,
    };
}

/// Der Verlauf, Punkt `i` beginnt bei `i * TRACE_TICKS`.
#[derive(Clone, Debug, Default)]
pub struct Trace {
    points: Vec<TracePoint>,
    /// Größter True Peak und seine Stelle, auch außerhalb des Songs (dann ohne Stelle).
    top: Option<(f64, Option<f64>)>,
}

impl Trace {
    /// Nimmt einen Schritt der Messung auf, `tick` ist seine Stelle im Song, `None` im Stillstand.
    pub fn add(&mut self, step: &LiveStep, tick: Option<f64>) {
        if step.true_peak_dbtp > self.top.map_or(f64::NEG_INFINITY, |(db, _)| db) {
            self.top = Some((step.true_peak_dbtp, tick));
        }
        let Some(tick) = tick else {
            return;
        };
        let index = (tick / TRACE_TICKS as f64) as usize;
        if index >= MAX_POINTS {
            return;
        }
        if self.points.len() <= index {
            self.points.resize(index + 1, TracePoint::NONE);
        }
        let point = &mut self.points[index];
        point.momentary = step.momentary_lufs as f32;
        point.short = step.short_term_lufs as f32;
        let peak = step.true_peak_dbtp as f32;
        if peak > point.peak {
            (point.peak, point.peak_tick) = (peak, tick as u32);
        }
    }

    /// Vergisst alles.
    pub fn clear(&mut self) {
        self.points.clear();
        self.top = None;
    }

    /// Die Punkte ab dem Songanfang.
    pub fn points(&self) -> &[TracePoint] {
        &self.points
    }

    /// Stelle des größten True Peaks in Ticks, `None`, wenn der Song dabei stand.
    pub fn top_tick(&self) -> Option<f64> {
        self.top.and_then(|(_, tick)| tick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(lufs: f64, peak: f64) -> LiveStep {
        LiveStep {
            end: 0,
            momentary_lufs: lufs,
            short_term_lufs: lufs - 1.0,
            true_peak_dbtp: peak,
        }
    }

    #[test]
    fn a_second_pass_replaces_the_loudness_and_keeps_the_loudest_peak() {
        let mut trace = Trace::default();
        trace.add(&step(-20.0, -3.0), Some(250.0));
        trace.add(&step(-14.0, -6.0), Some(260.0));
        assert_eq!(trace.points().len(), 3);
        assert_eq!(trace.points()[0], TracePoint::NONE);
        let point = trace.points()[2];
        assert_eq!((point.momentary, point.short), (-14.0, -15.0));
        assert_eq!((point.peak, point.peak_tick), (-3.0, 250));
        assert_eq!(trace.top_tick(), Some(250.0));
        trace.clear();
        assert!(trace.points().is_empty() && trace.top_tick().is_none());
    }

    #[test]
    fn a_peak_outside_the_song_has_no_place_and_the_length_is_bounded() {
        let mut trace = Trace::default();
        trace.add(&step(-20.0, -3.0), Some(0.0));
        trace.add(&step(-20.0, -1.0), None);
        assert_eq!(trace.top_tick(), None);
        trace.add(&step(-20.0, 0.0), Some(1e15));
        assert_eq!(trace.points().len(), 1);
        assert_eq!(trace.top_tick(), Some(1e15));
    }
}
