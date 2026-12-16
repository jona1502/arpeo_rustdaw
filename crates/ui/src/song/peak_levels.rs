//! Feine Wellenform einer Audio Datei: Minimum und Maximum je Block in mehreren Auflösungen.
//!
//! `ui` kennt laut TECHSTACK nur `protocol` und `model`, nie `analysis`. Deshalb definiert die
//! Oberfläche diesen kleinen Typ selbst, und die app wandelt ihre `PeakPyramid` aus
//! `rustdaw-analysis` beim Import hinein. Das Lesen und Rechnen bleibt in der app (Hintergrund
//! Task), hier wird nur ausgewählt und auf Spalten abgebildet.
//!
//! Ebene 0 hat Blöcke von `base_bucket` Frames, jede weitere Ebene fasst je zwei Blöcke der
//! vorigen zusammen. Je nach Zoom (Frames pro Spalte) wird die gröbste Ebene gewählt, deren
//! Blöcke nicht größer als eine Spalte sind, so bleibt jede Spalte bei wenigen Blöcken.

/// Mehrstufige Min/Max Spitzenwerte über eine ganze Datei, alles in `-1.0..=1.0`.
#[derive(Clone, Debug, PartialEq)]
pub struct PeakLevels {
    base_bucket: usize,
    frames: u64,
    levels: Vec<Vec<(f32, f32)>>,
}

impl PeakLevels {
    /// Legt die Ebenen an. `frames` ist die Länge der Datei in Frames. Ungültige Werte (NaN,
    /// unendlich) werden 0, alles andere wird auf `-1.0..=1.0` begrenzt, `lo` und `hi` je Block
    /// bleiben in der Reihenfolge `lo <= hi`.
    pub fn new(base_bucket: usize, frames: u64, levels: Vec<Vec<(f32, f32)>>) -> Self {
        let clean = |v: f32| {
            if v.is_finite() {
                v.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        };
        let levels = levels
            .into_iter()
            .map(|level| {
                level
                    .into_iter()
                    .map(|(a, b)| {
                        let (a, b) = (clean(a), clean(b));
                        (a.min(b), a.max(b))
                    })
                    .collect()
            })
            .collect();
        Self {
            base_bucket: base_bucket.max(1),
            frames,
            levels,
        }
    }

    /// Länge der Datei in Frames.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Anzahl der Ebenen.
    pub fn level_count(&self) -> usize {
        self.levels.len()
    }

    /// Blöcke der Ebene `level`, `None` hinter der letzten Ebene.
    pub fn level(&self, level: usize) -> Option<&[(f32, f32)]> {
        self.levels.get(level).map(Vec::as_slice)
    }

    /// Frames je Block auf Ebene `level`.
    pub fn bucket_size(&self, level: usize) -> usize {
        self.base_bucket.saturating_mul(1 << level.min(63))
    }

    /// Speicher der Blöcke in Bytes, für die Obergrenze je Datei.
    pub fn byte_size(&self) -> usize {
        self.levels.iter().map(Vec::len).sum::<usize>() * std::mem::size_of::<(f32, f32)>()
    }

    /// Gröbste Ebene, deren Blöcke höchstens `frames_per_column` Frames umfassen, sonst Ebene 0.
    /// `None` ohne Ebenen. Ungültige Werte (NaN, negativ) wählen Ebene 0.
    pub fn level_for(&self, frames_per_column: f64) -> Option<usize> {
        if self.levels.is_empty() {
            return None;
        }
        if !frames_per_column.is_finite() {
            return Some(0);
        }
        let level = (0..self.levels.len())
            .rev()
            .find(|&level| self.bucket_size(level) as f64 <= frames_per_column);
        Some(level.unwrap_or(0))
    }

    /// Bildet den Ausschnitt `from..to` (Anteile der Datei, `0.0..=1.0` ist die ganze Datei) auf
    /// genau `columns` Spalten ab, jede mit dem echten Minimum und Maximum ihrer Frames. Anteile
    /// dürfen über die Datei hinausreichen, dort ist der Wert `(0.0, 0.0)`. Vertauschte Grenzen
    /// werden getauscht. Bei `columns == 0` oder ohne Ebenen bleibt `out` leer.
    pub fn columns(&self, from: f64, to: f64, columns: usize, out: &mut Vec<(f32, f32)>) {
        out.clear();
        if columns == 0 {
            return;
        }
        let unit = |v: f64| if v.is_finite() { v } else { 0.0 };
        let (a, b) = (unit(from), unit(to));
        let (from, to) = if a <= b { (a, b) } else { (b, a) };
        let frames = self.frames as f64;
        // Frames je Spalte bestimmen die Ebene, nie weniger als ein Frame.
        let width = ((to - from) * frames / columns as f64).max(1.0);
        let Some(level) = self.level_for(width) else {
            return;
        };
        let blocks = &self.levels[level];
        let bucket = self.bucket_size(level) as f64;
        out.reserve(columns);
        for c in 0..columns {
            let start = from * frames + c as f64 * width;
            let end = start + width;
            if end <= 0.0 || start >= frames {
                out.push((0.0, 0.0));
                continue;
            }
            // `as usize` sättigt, `min` hält die Indizes im Bereich.
            let lo = ((start.max(0.0) / bucket).floor() as usize).min(blocks.len());
            let hi = ((end.min(frames) / bucket).ceil() as usize)
                .max(lo + 1)
                .min(blocks.len());
            let range =
                blocks
                    .get(lo..hi)
                    .filter(|part| !part.is_empty())
                    .map_or((0.0, 0.0), |part| {
                        part.iter()
                            .fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), &(a, b)| {
                                (l.min(a), h.max(b))
                            })
                    });
            out.push(range);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ebenen aus Ebene 0 von Hand gebaut, wie es die app aus der `PeakPyramid` macht.
    fn levels_of(base_bucket: usize, frames: u64, base: Vec<(f32, f32)>) -> PeakLevels {
        let mut levels = vec![base];
        while levels.last().is_some_and(|l| l.len() > 1) {
            let next = levels
                .last()
                .unwrap()
                .chunks(2)
                .map(|p| {
                    p.iter()
                        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &(a, b)| {
                            (lo.min(a), hi.max(b))
                        })
                })
                .collect();
            levels.push(next);
        }
        PeakLevels::new(base_bucket, frames, levels)
    }

    fn four_blocks() -> PeakLevels {
        levels_of(
            256,
            1024,
            vec![(-0.5, 0.5), (-1.0, 0.2), (-0.1, 0.9), (0.0, 0.3)],
        )
    }

    fn run(p: &PeakLevels, from: f64, to: f64, columns: usize) -> Vec<(f32, f32)> {
        let mut out = vec![(9.0, 9.0)];
        p.columns(from, to, columns, &mut out);
        out
    }

    #[test]
    fn level_choice_follows_the_zoom() {
        let p = four_blocks();
        assert_eq!(p.level_count(), 3);
        assert_eq!(p.level_for(1.0), Some(0));
        assert_eq!(p.level_for(255.0), Some(0));
        assert_eq!(p.level_for(256.0), Some(0));
        assert_eq!(p.level_for(512.0), Some(1));
        assert_eq!(p.level_for(1023.0), Some(1));
        assert_eq!(p.level_for(1024.0), Some(2));
        assert_eq!(p.level_for(1e9), Some(2));
        assert_eq!(p.level_for(f64::NAN), Some(0));
        assert_eq!(p.level_for(-5.0), Some(0));
    }

    #[test]
    fn without_levels_there_is_nothing_to_choose_or_draw() {
        let p = PeakLevels::new(256, 0, Vec::new());
        assert_eq!(p.level_for(10.0), None);
        assert!(run(&p, 0.0, 1.0, 4).is_empty());
    }

    #[test]
    fn whole_file_maps_block_by_block() {
        let p = four_blocks();
        assert_eq!(
            run(&p, 0.0, 1.0, 4),
            [(-0.5, 0.5), (-1.0, 0.2), (-0.1, 0.9), (0.0, 0.3)]
        );
    }

    #[test]
    fn coarser_columns_take_the_true_min_and_max() {
        let p = four_blocks();
        // Zwei Spalten: Ebene 1, Minimum und Maximum beider Blöcke, kein Mittelwert.
        assert_eq!(run(&p, 0.0, 1.0, 2), [(-1.0, 0.5), (-0.1, 0.9)]);
        assert_eq!(run(&p, 0.0, 1.0, 1), [(-1.0, 0.9)]);
    }

    #[test]
    fn offset_and_length_select_the_part() {
        let p = four_blocks();
        // Zweite Hälfte der Datei.
        assert_eq!(run(&p, 0.5, 1.0, 2), [(-0.1, 0.9), (0.0, 0.3)]);
        // Mittlere zwei Blöcke.
        assert_eq!(run(&p, 0.25, 0.75, 2), [(-1.0, 0.2), (-0.1, 0.9)]);
        // Vertauschte Grenzen.
        assert_eq!(run(&p, 0.75, 0.25, 2), run(&p, 0.25, 0.75, 2));
    }

    #[test]
    fn more_columns_than_blocks_repeat_blocks() {
        let p = four_blocks();
        let out = run(&p, 0.0, 0.25, 4);
        assert_eq!(out, [(-0.5, 0.5); 4]);
    }

    #[test]
    fn columns_past_the_end_are_silent() {
        let p = four_blocks();
        let out = run(&p, 0.5, 1.5, 4);
        assert_eq!(out, [(-0.1, 0.9), (0.0, 0.3), (0.0, 0.0), (0.0, 0.0)]);
    }

    #[test]
    fn zero_columns_and_bad_input_stay_safe() {
        let p = four_blocks();
        assert!(run(&p, 0.0, 1.0, 0).is_empty());
        assert_eq!(run(&p, f64::NAN, f64::NAN, 3).len(), 3);
    }

    #[test]
    fn invalid_values_are_cleaned_on_construction() {
        let p = PeakLevels::new(256, 256, vec![vec![(f32::NAN, 5.0)], vec![(0.5, -0.5)]]);
        assert_eq!(p.level(0).unwrap(), [(0.0, 1.0)]);
        assert_eq!(p.level(1).unwrap(), [(-0.5, 0.5)]);
    }

    #[test]
    fn byte_size_counts_all_levels() {
        let p = four_blocks();
        assert_eq!(p.byte_size(), (4 + 2 + 1) * 8);
        assert_eq!(p.frames(), 1024);
        assert_eq!(p.bucket_size(2), 1024);
    }
}
