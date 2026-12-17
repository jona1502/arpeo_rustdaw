//! Zeilenhöhen der Spurzeilen ohne gpui, geteilt von Spurliste und Zeitleiste.
//!
//! Bisher hatten alle Zeilen dieselbe Höhe. Eingeklappte Spuren sind niedriger, deshalb rechnen
//! die Funktionen in [`super::geometry`] über [`RowHeights`]: eine Zahl (`f32`) steht für lauter
//! gleich hohe Zeilen, ein [`RowLayout`] für beliebige Höhen. Spurliste und Zeitleiste bauen
//! dasselbe [`RowLayout`], so bleiben ihre Zeilen bündig.

use crate::design::TRACK_ROW_H;

/// Höhe der Trennlinie am unteren Rand einer Spurzeile.
pub const ROW_SEPARATOR_H: f32 = 1.0;
/// Höhe der Trennlinie am Ende einer Gruppe (hinter "+ Spur" und "+ Send Spur").
pub const GROUP_SEPARATOR_H: f32 = 2.0;

/// Indizes der Zeilen, die eine Gruppe beenden: "+ Spur" hinter den `normal` normalen Spuren
/// und "+ Send Spur" als letzte Zeile hinter `total` Spuren (Reihenfolge wie in der Spurliste).
pub fn group_end_rows(normal: usize, total: usize) -> [usize; 2] {
    [normal, total + 1]
}

/// Höhe der Trennlinie unter der Zeile `index`.
pub fn separator_height(index: usize, group_ends: [usize; 2]) -> f32 {
    if group_ends.contains(&index) {
        GROUP_SEPARATOR_H
    } else {
        ROW_SEPARATOR_H
    }
}

/// Höhe und Lage von Zeilen, von oben nach unten ohne Lücken. Alle Werte sind Pixel ab der
/// Oberkante der ersten Zeile, ohne Scroll.
pub trait RowHeights: Copy {
    /// Höhe der Zeile `index`.
    fn height(self, index: usize) -> f32;
    /// Obere Kante der Zeile `index`.
    fn top(self, index: usize) -> f32;
    /// Index der Zeile, die die Höhe `y` enthält. Negative und ungültige `y` ergeben 0.
    fn index_at(self, y: f32) -> usize;
}

/// Macht aus einer Länge einen brauchbaren Wert: endlich und nicht negativ, sonst 0.
fn positive(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

/// Lauter gleich hohe Zeilen.
impl RowHeights for f32 {
    fn height(self, _index: usize) -> f32 {
        positive(self)
    }
    fn top(self, index: usize) -> f32 {
        index as f32 * positive(self)
    }
    fn index_at(self, y: f32) -> usize {
        let h = positive(self);
        if h == 0.0 || !y.is_finite() || y < 0.0 {
            return 0;
        }
        // `as usize` sättigt.
        (y / h).floor() as usize
    }
}

/// Die Höhen aller Zeilen. Hinter der letzten bekannten Zeile geht es mit `fallback` weiter.
#[derive(Clone, Debug, PartialEq)]
pub struct RowLayout {
    heights: Vec<f32>,
    tops: Vec<f32>,
    fallback: f32,
}

impl Default for RowLayout {
    fn default() -> Self {
        Self::uniform(0, TRACK_ROW_H)
    }
}

impl RowLayout {
    /// Zeilen mit den gegebenen Höhen. Unbrauchbare Höhen (nicht endlich, nicht positiv)
    /// werden `fallback`, der auch für alle Zeilen dahinter gilt.
    pub fn new(heights: Vec<f32>, fallback: f32) -> Self {
        let fallback = if fallback.is_finite() && fallback > 0.0 {
            fallback
        } else {
            TRACK_ROW_H
        };
        let heights: Vec<f32> = heights
            .into_iter()
            .map(|h| {
                if h.is_finite() && h > 0.0 {
                    h
                } else {
                    fallback
                }
            })
            .collect();
        let mut tops = Vec::with_capacity(heights.len() + 1);
        let mut top = 0.0;
        tops.push(top);
        for h in &heights {
            top += h;
            tops.push(top);
        }
        Self {
            heights,
            tops,
            fallback,
        }
    }

    /// `count` gleich hohe Zeilen.
    pub fn uniform(count: usize, height: f32) -> Self {
        Self::new(vec![height; count], height)
    }

    /// Anzahl der Zeilen mit eigener Höhe.
    pub fn len(&self) -> usize {
        self.heights.len()
    }

    /// Ob es keine Zeile mit eigener Höhe gibt.
    pub fn is_empty(&self) -> bool {
        self.heights.is_empty()
    }

    /// Gesamthöhe der Zeilen mit eigener Höhe.
    pub fn total(&self) -> f32 {
        self.tops.last().copied().unwrap_or(0.0)
    }
}

impl RowHeights for &RowLayout {
    fn height(self, index: usize) -> f32 {
        self.heights.get(index).copied().unwrap_or(self.fallback)
    }
    fn top(self, index: usize) -> f32 {
        match self.tops.get(index) {
            Some(top) => *top,
            None => self.total() + (index - self.heights.len()) as f32 * self.fallback,
        }
    }
    fn index_at(self, y: f32) -> usize {
        if !y.is_finite() || y < 0.0 {
            return 0;
        }
        let total = self.total();
        if y >= total {
            return self.heights.len() + ((y - total) / self.fallback).floor() as usize;
        }
        // Die Oberkanten wachsen streng, die letzte ist `total` und liegt über `y`.
        self.tops.partition_point(|top| *top <= y).saturating_sub(1)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn group_ends_are_the_add_rows_and_get_the_thick_separator() {
        let ends = group_end_rows(3, 4);
        assert_eq!(ends, [3, 5]);
        assert_eq!(separator_height(3, ends), GROUP_SEPARATOR_H);
        assert_eq!(separator_height(5, ends), GROUP_SEPARATOR_H);
        assert_eq!(separator_height(0, ends), ROW_SEPARATOR_H);
        assert_eq!(separator_height(4, ends), ROW_SEPARATOR_H);
    }

    use super::*;

    fn mixed() -> RowLayout {
        // Zeile 1 ist eingeklappt.
        RowLayout::new(vec![54.0, 28.0, 54.0], 54.0)
    }

    #[test]
    fn tops_and_heights_follow_the_given_heights() {
        let l = mixed();
        assert_eq!(l.len(), 3);
        assert_eq!((&l).height(1), 28.0);
        assert_eq!((&l).top(0), 0.0);
        assert_eq!((&l).top(1), 54.0);
        assert_eq!((&l).top(2), 82.0);
        assert_eq!(l.total(), 136.0);
        assert_eq!((&l).top(3), 136.0);
    }

    #[test]
    fn rows_behind_the_end_use_the_fallback_height() {
        let l = mixed();
        assert_eq!((&l).height(7), 54.0);
        assert_eq!((&l).top(4), 136.0 + 54.0);
        assert_eq!((&l).index_at(136.0 + 54.0 + 1.0), 4);
    }

    #[test]
    fn index_at_maps_heights_to_rows_with_unequal_heights() {
        let l = mixed();
        assert_eq!((&l).index_at(0.0), 0);
        assert_eq!((&l).index_at(53.9), 0);
        assert_eq!((&l).index_at(54.0), 1);
        assert_eq!((&l).index_at(81.9), 1);
        assert_eq!((&l).index_at(82.0), 2);
        assert_eq!((&l).index_at(135.9), 2);
        assert_eq!((&l).index_at(136.0), 3);
        assert_eq!((&l).index_at(-5.0), 0);
        assert_eq!((&l).index_at(f32::NAN), 0);
    }

    #[test]
    fn a_uniform_layout_matches_a_plain_height() {
        let l = RowLayout::uniform(8, 50.0);
        for i in 0..10 {
            assert_eq!((&l).top(i), 50.0.top(i));
            assert_eq!((&l).height(i), 50.0.height(i));
        }
        for y in [0.0, 49.9, 50.0, 123.0, 399.9, 400.0, 1000.0] {
            assert_eq!((&l).index_at(y), 50.0.index_at(y));
        }
    }

    #[test]
    fn bad_heights_become_the_fallback() {
        let l = RowLayout::new(vec![f32::NAN, -3.0, 0.0, f32::INFINITY, 30.0], 40.0);
        assert_eq!((&l).height(0), 40.0);
        assert_eq!((&l).height(1), 40.0);
        assert_eq!((&l).height(2), 40.0);
        assert_eq!((&l).height(3), 40.0);
        assert_eq!((&l).height(4), 30.0);
        assert!(l.total().is_finite());
    }

    #[test]
    fn an_empty_layout_still_answers() {
        let l = RowLayout::default();
        assert!(l.is_empty());
        assert_eq!(l.total(), 0.0);
        assert_eq!((&l).index_at(10.0), 0);
        assert_eq!((&l).top(2), 2.0 * TRACK_ROW_H);
    }
}
