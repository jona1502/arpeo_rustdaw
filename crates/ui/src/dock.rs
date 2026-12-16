//! Andockbereiche um den Hauptbereich: Zustand, Größengrenzen und Ziehen, ohne gpui.

use crate::layout::{
    BOTTOM_DOCK_HEIGHT, DOCK_MAX_FRACTION, DOCK_MIN_SIZE, MAIN_MIN_HEIGHT, MAIN_MIN_WIDTH,
    RIGHT_DOCK_WIDTH, SIDEBAR_WIDTH,
};

/// Seite, an der ein Dock sitzt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockSide {
    /// Linke Seitenleiste.
    Left,
    /// Rechte Seitenleiste.
    Right,
    /// Unterer Bereich.
    Bottom,
}

/// Zustand eines Docks: sichtbar oder nicht und die gewünschte Größe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockState {
    /// Ob das Dock eingeblendet ist.
    pub visible: bool,
    /// Gewünschte Breite (links, rechts) bzw. Höhe (unten) in logischen Pixeln.
    pub size: f32,
}

/// Die drei Docks um den Hauptbereich.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockLayout {
    /// Linke Seitenleiste.
    pub left: DockState,
    /// Rechte Seitenleiste.
    pub right: DockState,
    /// Unterer Bereich.
    pub bottom: DockState,
}

impl Default for DockLayout {
    /// Links sichtbar, rechts und unten ausgeblendet, jeweils mit Standardgröße.
    fn default() -> Self {
        Self {
            left: DockState {
                visible: true,
                size: SIDEBAR_WIDTH,
            },
            right: DockState {
                visible: false,
                size: RIGHT_DOCK_WIDTH,
            },
            bottom: DockState {
                visible: false,
                size: BOTTOM_DOCK_HEIGHT,
            },
        }
    }
}

impl DockLayout {
    /// Gespeicherter Zustand einer Seite.
    pub fn state(&self, side: DockSide) -> &DockState {
        match side {
            DockSide::Left => &self.left,
            DockSide::Right => &self.right,
            DockSide::Bottom => &self.bottom,
        }
    }

    fn state_mut(&mut self, side: DockSide) -> &mut DockState {
        match side {
            DockSide::Left => &mut self.left,
            DockSide::Right => &mut self.right,
            DockSide::Bottom => &mut self.bottom,
        }
    }

    /// Blendet das Dock ein oder aus. Die gespeicherte Größe bleibt erhalten.
    pub fn toggle(&mut self, side: DockSide) {
        let state = self.state_mut(side);
        state.visible = !state.visible;
    }

    /// Setzt die Größe des Docks auf den Standard zurück.
    pub fn reset_size(&mut self, side: DockSide) {
        self.state_mut(side).size = match side {
            DockSide::Left => SIDEBAR_WIDTH,
            DockSide::Right => RIGHT_DOCK_WIDTH,
            DockSide::Bottom => BOTTOM_DOCK_HEIGHT,
        };
    }

    /// Größe, mit der das Dock bei dieser Fenstergröße tatsächlich erscheint, 0 wenn
    /// ausgeblendet oder kein Platz ist.
    ///
    /// `window` ist die Fläche für Docks und Hauptbereich (Breite, Höhe) ohne obere Leiste und
    /// Statusleiste. Passen die Docks nicht neben den Hauptbereich, werden sie verkleinert. Wird
    /// dabei ein Dock kleiner als [`DOCK_MIN_SIZE`], fällt zuerst das rechte, dann das linke weg,
    /// denn ein zu schmaler Streifen ist unbrauchbar, und die gespeicherte Größe bleibt für später.
    pub fn visible_size(&self, side: DockSide, window: (f32, f32)) -> f32 {
        let (w, h) = sane_window(window);
        let (left, right) = fit_row(w, self.wanted(DockSide::Left), self.wanted(DockSide::Right));
        match side {
            DockSide::Left => left,
            DockSide::Right => right,
            DockSide::Bottom => fit_column(h, self.wanted(DockSide::Bottom)),
        }
    }

    /// Gewünschte Größe: 0 für ein ausgeblendetes Dock, sonst die gespeicherte Größe ohne
    /// nicht endliche Werte und mindestens [`DOCK_MIN_SIZE`].
    fn wanted(&self, side: DockSide) -> f32 {
        let state = self.state(side);
        if !state.visible {
            0.0
        } else if state.size.is_finite() {
            state.size.max(DOCK_MIN_SIZE)
        } else {
            DOCK_MIN_SIZE
        }
    }

    /// Ändert die Größe um `delta` (positiv vergrößert) und klemmt sie an die Grenzen.
    /// Ausgeblendete Docks, nicht endliche Werte und Fenster ohne Platz ändern nichts.
    pub fn resize(&mut self, side: DockSide, delta: f32, window: (f32, f32)) {
        if !delta.is_finite() {
            return;
        }
        let current = self.visible_size(side, window);
        if current <= 0.0 {
            return;
        }
        let (w, h) = sane_window(window);
        // Höchstgröße: Anteil des Fensters, und der Hauptbereich behält sein Minimum
        // neben dem sichtbaren Dock der Gegenseite.
        let max = match side {
            DockSide::Left | DockSide::Right => {
                let other = if side == DockSide::Left {
                    DockSide::Right
                } else {
                    DockSide::Left
                };
                (w * DOCK_MAX_FRACTION).min(w - MAIN_MIN_WIDTH - self.visible_size(other, window))
            }
            DockSide::Bottom => (h * DOCK_MAX_FRACTION).min(h - MAIN_MIN_HEIGHT),
        };
        self.state_mut(side).size = (current + delta).clamp(DOCK_MIN_SIZE, max.max(DOCK_MIN_SIZE));
    }

    /// Breite und Höhe des Hauptbereichs. Ausgeblendete Docks zählen nicht mit.
    pub fn main_area(&self, window: (f32, f32)) -> (f32, f32) {
        let (w, h) = sane_window(window);
        let width = w
            - self.visible_size(DockSide::Left, window)
            - self.visible_size(DockSide::Right, window);
        let height = h - self.visible_size(DockSide::Bottom, window);
        (width.max(0.0), height.max(0.0))
    }
}

/// Fenstermaße ohne NaN, Unendlich und negative Werte.
fn sane_window((w, h): (f32, f32)) -> (f32, f32) {
    let sane = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
    (sane(w), sane(h))
}

/// Verteilt die Breite `w` auf linkes und rechtes Dock. `left` und `right` sind die
/// gewünschten Größen, 0 für ausgeblendet.
fn fit_row(w: f32, left: f32, right: f32) -> (f32, f32) {
    let avail = w - MAIN_MIN_WIDTH;
    if avail < DOCK_MIN_SIZE {
        return (0.0, 0.0);
    }
    let cap = (w * DOCK_MAX_FRACTION).min(avail);
    let (left, right) = (left.min(cap), right.min(cap));
    let sum = left + right;
    if sum <= avail {
        return (left, right);
    }
    let scale = avail / sum;
    // Abrunden: ganze Pixel, und Rundungsfehler dürfen den Hauptbereich nicht unter sein Minimum drücken.
    let (scaled_left, scaled_right) = ((left * scale).floor(), (right * scale).floor());
    if scaled_left >= DOCK_MIN_SIZE && scaled_right >= DOCK_MIN_SIZE {
        (scaled_left, scaled_right)
    } else {
        // Zu schmal für beide: das rechte Dock fällt weg, das linke behält seine Größe.
        (left, 0.0)
    }
}

/// Höhe des unteren Docks bei Fensterhöhe `h`, 0 wenn es nicht passt oder ausgeblendet ist.
fn fit_column(h: f32, bottom: f32) -> f32 {
    let cap = (h * DOCK_MAX_FRACTION).min(h - MAIN_MIN_HEIGHT);
    if bottom <= 0.0 || cap < DOCK_MIN_SIZE {
        0.0
    } else {
        bottom.min(cap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Typische Fläche unter Leiste und über Statusleiste.
    const WIN: (f32, f32) = (1280.0, 728.0);

    fn all_visible() -> DockLayout {
        let mut l = DockLayout::default();
        l.right.visible = true;
        l.bottom.visible = true;
        l
    }

    #[test]
    fn default_shows_only_the_left_dock() {
        let l = DockLayout::default();
        assert!(l.left.visible && !l.right.visible && !l.bottom.visible);
        assert_eq!(l.visible_size(DockSide::Left, WIN), SIDEBAR_WIDTH);
        assert_eq!(l.visible_size(DockSide::Right, WIN), 0.0);
        assert_eq!(l.visible_size(DockSide::Bottom, WIN), 0.0);
    }

    #[test]
    fn toggle_flips_visibility_and_keeps_size() {
        let mut l = DockLayout::default();
        l.resize(DockSide::Left, 40.0, WIN);
        let size = l.left.size;
        l.toggle(DockSide::Left);
        assert!(!l.left.visible);
        l.toggle(DockSide::Left);
        assert!(l.left.visible);
        assert_eq!(l.left.size, size);
        l.toggle(DockSide::Bottom);
        assert!(l.bottom.visible);
    }

    #[test]
    fn resize_grows_and_shrinks() {
        let mut l = DockLayout::default();
        l.resize(DockSide::Left, 60.0, WIN);
        assert_eq!(l.left.size, SIDEBAR_WIDTH + 60.0);
        l.resize(DockSide::Left, -20.0, WIN);
        assert_eq!(l.left.size, SIDEBAR_WIDTH + 40.0);
    }

    #[test]
    fn resize_clamps_to_minimum() {
        let mut l = all_visible();
        for side in [DockSide::Left, DockSide::Right, DockSide::Bottom] {
            l.resize(side, -10_000.0, WIN);
            assert_eq!(l.state(side).size, DOCK_MIN_SIZE);
        }
    }

    #[test]
    fn resize_clamps_to_fraction_of_window() {
        let mut l = DockLayout::default();
        l.resize(DockSide::Left, 10_000.0, WIN);
        assert_eq!(l.left.size, WIN.0 * DOCK_MAX_FRACTION);
        let mut l = all_visible();
        l.resize(DockSide::Bottom, 10_000.0, WIN);
        assert_eq!(l.bottom.size, WIN.1 * DOCK_MAX_FRACTION);
    }

    #[test]
    fn main_area_keeps_its_minimum_when_both_side_docks_grow() {
        let mut l = all_visible();
        l.resize(DockSide::Left, 10_000.0, WIN);
        l.resize(DockSide::Right, 10_000.0, WIN);
        let (w, _) = l.main_area(WIN);
        assert!(w >= MAIN_MIN_WIDTH, "main width {w}");
        assert!(l.visible_size(DockSide::Right, WIN) >= DOCK_MIN_SIZE);
    }

    #[test]
    fn main_area_keeps_its_minimum_in_a_small_window() {
        let l = all_visible();
        for win in [
            (700.0, 400.0),
            (640.0, 300.0),
            (500.0, 250.0),
            (300.0, 100.0),
            (0.0, 0.0),
        ] {
            let (w, h) = l.main_area(win);
            assert!(w >= win.0.min(MAIN_MIN_WIDTH), "{win:?} -> {w}");
            assert!(h >= win.1.min(MAIN_MIN_HEIGHT), "{win:?} -> {h}");
            for side in [DockSide::Left, DockSide::Right, DockSide::Bottom] {
                let s = l.visible_size(side, win);
                assert!(s == 0.0 || s >= DOCK_MIN_SIZE, "{win:?} {side:?} {s}");
            }
        }
    }

    #[test]
    fn too_narrow_window_drops_the_right_dock_first() {
        let l = all_visible();
        // 320 Hauptbereich + 240 links lassen für rechts nur 40 px.
        let win = (600.0, 700.0);
        assert_eq!(l.visible_size(DockSide::Right, win), 0.0);
        assert!(l.visible_size(DockSide::Left, win) >= DOCK_MIN_SIZE);
    }

    #[test]
    fn small_window_does_not_lose_the_stored_size() {
        let mut l = all_visible();
        l.resize(DockSide::Right, 20.0, WIN);
        let size = l.right.size;
        let _ = l.visible_size(DockSide::Right, (500.0, 300.0));
        assert_eq!(l.right.size, size);
    }

    #[test]
    fn hidden_docks_do_not_take_space() {
        let mut l = DockLayout::default();
        assert_eq!(l.main_area(WIN), (WIN.0 - SIDEBAR_WIDTH, WIN.1));
        l.toggle(DockSide::Left);
        assert_eq!(l.main_area(WIN), WIN);
        l.toggle(DockSide::Bottom);
        assert_eq!(l.main_area(WIN), (WIN.0, WIN.1 - BOTTOM_DOCK_HEIGHT));
    }

    #[test]
    fn resizing_a_hidden_dock_changes_nothing() {
        let mut l = DockLayout::default();
        let before = l;
        l.resize(DockSide::Right, 50.0, WIN);
        assert_eq!(l, before);
    }

    #[test]
    fn non_finite_delta_changes_nothing() {
        let mut l = DockLayout::default();
        let before = l;
        l.resize(DockSide::Left, f32::NAN, WIN);
        l.resize(DockSide::Left, f32::INFINITY, WIN);
        l.resize(DockSide::Left, f32::NEG_INFINITY, WIN);
        assert_eq!(l, before);
    }

    #[test]
    fn nan_and_negative_window_sizes_are_safe() {
        let mut l = all_visible();
        for win in [
            (f32::NAN, f32::NAN),
            (-100.0, -100.0),
            (f32::INFINITY, 500.0),
            (f32::NAN, 600.0),
        ] {
            let (w, h) = l.main_area(win);
            assert!(w.is_finite() && w >= 0.0, "{win:?} -> {w}");
            assert!(h.is_finite() && h >= 0.0, "{win:?} -> {h}");
            let before = l;
            l.resize(DockSide::Left, 30.0, win);
            assert!(l.left.size.is_finite());
            let _ = before;
        }
    }

    #[test]
    fn non_finite_stored_size_falls_back_to_minimum() {
        let mut l = DockLayout::default();
        l.left.size = f32::NAN;
        assert_eq!(l.visible_size(DockSide::Left, WIN), DOCK_MIN_SIZE);
    }

    #[test]
    fn reset_restores_the_default_size() {
        let mut l = all_visible();
        l.resize(DockSide::Left, 80.0, WIN);
        l.resize(DockSide::Right, 30.0, WIN);
        l.resize(DockSide::Bottom, 30.0, WIN);
        for side in [DockSide::Left, DockSide::Right, DockSide::Bottom] {
            l.reset_size(side);
        }
        let d = DockLayout::default();
        assert_eq!(l.left.size, d.left.size);
        assert_eq!(l.right.size, d.right.size);
        assert_eq!(l.bottom.size, d.bottom.size);
    }
}
