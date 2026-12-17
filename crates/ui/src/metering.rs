//! Metering Panel ohne gpui: Verlauf der Kurzzeit Lautheit in einem Ring fester Größe und die
//! Abbildung eines Werts auf die Höhe im Graphen.
//!
//! Der Ring hat eine feste Länge und nimmt nie Speicher nach, das Zeichnen liest ihn nur.

/// Länge des gezeigten Verlaufs in Sekunden.
pub const HISTORY_SECS: f32 = 60.0;
/// Abstand zweier Messpunkte im Verlauf in Sekunden.
pub const HISTORY_STEP_SECS: f32 = 0.5;
/// Zahl der Messpunkte im Ring.
pub const HISTORY_LEN: usize = (HISTORY_SECS / HISTORY_STEP_SECS) as usize;
/// Unteres Ende des Graphen in LUFS.
pub const GRAPH_FLOOR_LUFS: f32 = -60.0;
/// Oberes Ende des Graphen in LUFS.
pub const GRAPH_CEIL_LUFS: f32 = 0.0;
/// Zielpegel der EBU R 128 in LUFS, als Hilfslinie im Graphen.
pub const TARGET_LUFS: f32 = -23.0;

/// Die letzten [`HISTORY_SECS`] Sekunden der Kurzzeit Lautheit, ein Punkt je
/// [`HISTORY_STEP_SECS`]. `None` ist ein Punkt ohne Messwert.
#[derive(Clone, Debug, PartialEq)]
pub struct LoudnessHistory {
    samples: [Option<f32>; HISTORY_LEN],
    /// Platz, den der nächste Punkt belegt.
    head: usize,
    len: usize,
    /// Sekunden seit dem letzten Punkt.
    since: f32,
}

impl Default for LoudnessHistory {
    fn default() -> Self {
        Self::new()
    }
}

impl LoudnessHistory {
    /// Leerer Verlauf.
    pub fn new() -> Self {
        Self {
            samples: [None; HISTORY_LEN],
            head: 0,
            len: 0,
            since: 0.0,
        }
    }

    /// Zahl der Punkte, höchstens [`HISTORY_LEN`].
    pub fn len(&self) -> usize {
        self.len
    }

    /// Ob noch kein Punkt da ist.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Verwirft alle Punkte.
    pub fn clear(&mut self) {
        *self = Self::new();
    }

    /// Hängt einen Punkt an, der älteste fällt bei vollem Ring heraus. Nicht endliche Werte
    /// werden zu `None`.
    pub fn push(&mut self, value: Option<f32>) {
        self.samples[self.head] = value.filter(|v| v.is_finite());
        self.head = (self.head + 1) % HISTORY_LEN;
        self.len = (self.len + 1).min(HISTORY_LEN);
    }

    /// Ein Takt nach `dt` Sekunden mit dem aktuellen Wert. Hängt einen Punkt an, wenn
    /// [`HISTORY_STEP_SECS`] vergangen sind, und gibt dann `true` zurück.
    pub fn tick(&mut self, dt: f32, value: Option<f32>) -> bool {
        if dt.is_finite() {
            self.since += dt.max(0.0);
        }
        if self.since < HISTORY_STEP_SECS {
            return false;
        }
        // Nach einer langen Pause kein Schwall von Punkten: ein Punkt, der Rest bleibt gedeckelt.
        self.since = (self.since - HISTORY_STEP_SECS).min(HISTORY_STEP_SECS);
        self.push(value);
        true
    }

    /// Die Punkte vom ältesten zum neuesten.
    pub fn iter(&self) -> impl Iterator<Item = Option<f32>> + '_ {
        let start = (self.head + HISTORY_LEN - self.len) % HISTORY_LEN;
        (0..self.len).map(move |i| self.samples[(start + i) % HISTORY_LEN])
    }
}

/// Höhe eines LUFS Werts im Graphen, 0 (unten) bis 1 (oben), außerhalb geklemmt.
pub fn lufs_frac(lufs: f32) -> f32 {
    if !lufs.is_finite() {
        return 0.0;
    }
    ((lufs - GRAPH_FLOOR_LUFS) / (GRAPH_CEIL_LUFS - GRAPH_FLOOR_LUFS)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_covers_sixty_seconds() {
        assert_eq!(HISTORY_LEN, 120);
    }

    #[test]
    fn new_history_is_empty() {
        let h = LoudnessHistory::new();
        assert!(h.is_empty());
        assert_eq!(h.iter().count(), 0);
    }

    #[test]
    fn push_keeps_order_oldest_first() {
        let mut h = LoudnessHistory::new();
        for v in [-30.0, -20.0, -10.0] {
            h.push(Some(v));
        }
        assert_eq!(h.len(), 3);
        let got: Vec<_> = h.iter().collect();
        assert_eq!(got, [Some(-30.0), Some(-20.0), Some(-10.0)]);
    }

    #[test]
    fn full_ring_drops_the_oldest() {
        let mut h = LoudnessHistory::new();
        for i in 0..HISTORY_LEN + 5 {
            h.push(Some(i as f32));
        }
        assert_eq!(h.len(), HISTORY_LEN);
        let got: Vec<_> = h.iter().collect();
        assert_eq!(got.first(), Some(&Some(5.0)));
        assert_eq!(got.last(), Some(&Some((HISTORY_LEN + 4) as f32)));
    }

    #[test]
    fn unmeasured_and_non_finite_values_become_gaps() {
        let mut h = LoudnessHistory::new();
        h.push(None);
        h.push(Some(f32::NEG_INFINITY));
        h.push(Some(f32::NAN));
        h.push(Some(-20.0));
        let got: Vec<_> = h.iter().collect();
        assert_eq!(got, [None, None, None, Some(-20.0)]);
    }

    #[test]
    fn tick_adds_a_point_per_step() {
        let mut h = LoudnessHistory::new();
        assert!(!h.tick(0.2, Some(-20.0)));
        assert!(!h.tick(0.2, Some(-20.0)));
        assert!(h.tick(0.2, Some(-19.0)));
        assert_eq!(h.len(), 1);
        assert_eq!(h.iter().next(), Some(Some(-19.0)));
    }

    #[test]
    fn a_long_pause_adds_one_point_not_a_burst() {
        let mut h = LoudnessHistory::new();
        assert!(h.tick(30.0, Some(-20.0)));
        assert_eq!(h.len(), 1);
    }

    #[test]
    fn negative_or_nan_dt_adds_nothing() {
        let mut h = LoudnessHistory::new();
        assert!(!h.tick(-5.0, Some(-20.0)));
        assert!(!h.tick(f32::NAN, Some(-20.0)));
        assert!(h.is_empty());
    }

    #[test]
    fn clear_empties_the_ring() {
        let mut h = LoudnessHistory::new();
        h.push(Some(-20.0));
        h.clear();
        assert!(h.is_empty());
        assert_eq!(h.iter().count(), 0);
    }

    #[test]
    fn frac_maps_the_graph_range() {
        assert_eq!(lufs_frac(GRAPH_FLOOR_LUFS), 0.0);
        assert_eq!(lufs_frac(GRAPH_CEIL_LUFS), 1.0);
        assert!((lufs_frac(-30.0) - 0.5).abs() < 1e-6);
        assert_eq!(lufs_frac(-100.0), 0.0);
        assert_eq!(lufs_frac(6.0), 1.0);
        assert_eq!(lufs_frac(f32::NAN), 0.0);
        assert_eq!(lufs_frac(f32::NEG_INFINITY), 0.0);
    }
}
