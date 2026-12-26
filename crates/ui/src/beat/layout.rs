//! Maße und Aufteilung der Beat Seite: Werkzeugleiste, Seitenleiste, Anordnung oben und Editor
//! unten, dazu Takt Raster und Zoom der Anordnung.

use crate::timeline::toolstrip::ZoomDir;

/// Breite der Seitenleiste mit Samples und Pattern Pool.
pub const SIDEBAR_W: f32 = 212.0;
/// Höhe der Werkzeugleiste über Seitenleiste und Anordnung.
pub const TOOLBAR_H: f32 = 48.0;
/// Höhe des Lineals über den Zeilen der Anordnung.
pub const RULER_H: f32 = 34.0;
/// Höhe einer Zeile der Anordnung.
pub const ARRANGE_ROW_H: f32 = 46.0;
/// Breite der Spalte TRACK links in der Anordnung.
pub const TRACK_COL_W: f32 = 232.0;
/// Höhe der Zeitleiste im kleinsten Fenster: Werkzeugleiste, Kopf, Übersicht und eine Spurzeile.
/// Mehr Platz teilt sie sich zur Hälfte mit dem Editor, bei weniger schrumpfen beide.
pub const TIMELINE_H: f32 = 280.0;
/// Höhe des Editors im kleinsten Fenster, siehe [`TIMELINE_H`].
pub const EDITOR_H: f32 = 190.0;
/// Höhe der Reiterleiste des Editors (Steps, Piano Roll, Clips, Devices).
pub const EDITOR_TABS_H: f32 = 44.0;
/// Größter Anteil der Anordnung an der Höhe unter der Werkzeugleiste.
pub const MAX_ARRANGE_SHARE: f32 = 0.45;
/// Die Anordnung zeigt mindestens das Lineal und zwei Zeilen.
pub const MIN_ARRANGE_H: f32 = RULER_H + 2.0 * ARRANGE_ROW_H;
/// Anzahl der Takte, die die Anordnung zeigt.
pub const BARS: usize = 16;
/// Breite eines Takts in der Anordnung beim Start.
pub const BAR_W_DEFAULT: f32 = 76.0;
/// Kleinste Taktbreite beim Herauszoomen.
pub const BAR_W_MIN: f32 = 40.0;
/// Größte Taktbreite beim Hineinzoomen.
pub const BAR_W_MAX: f32 = 320.0;
/// Faktor eines Zoom Klicks, Zoom aus teilt durch denselben Wert.
pub const ZOOM_FACTOR: f32 = 1.25;

/// Teilt die Höhe unter der Werkzeugleiste in Anordnung und Editor, Ergebnis `(oben, unten)`.
///
/// Die Anordnung ist so hoch wie Lineal und Zeilen, mindestens [`MIN_ARRANGE_H`] und höchstens
/// [`MAX_ARRANGE_SHARE`] der Höhe, nie mehr als die ganze Höhe. Der Editor bekommt den Rest.
/// Maximiert bekommt der Editor alles. Eine negative oder ungültige Höhe gilt als 0.
pub fn split(body_h: f32, rows: usize, maximized: bool) -> (f32, f32) {
    let body = if body_h.is_finite() {
        body_h.max(0.0)
    } else {
        0.0
    };
    if maximized {
        return (0.0, body);
    }
    let wanted = RULER_H + rows as f32 * ARRANGE_ROW_H;
    let top = wanted
        .min(body * MAX_ARRANGE_SHARE)
        .max(MIN_ARRANGE_H)
        .min(body);
    (top, body - top)
}

/// Linke Kante des Takts `bar` (von 0 an) in der Anordnung.
pub fn bar_x(bar: usize, bar_w: f32) -> f32 {
    bar as f32 * bar_w
}

/// Lage des Abspielkopfs in der Anordnung für den Step `step` einer Schleife mit
/// `steps_per_bar` Steps im ersten Takt. Ohne Steps steht er am Anfang.
pub fn playhead_x(step: u16, steps_per_bar: usize, bar_w: f32) -> f32 {
    if steps_per_bar == 0 {
        return 0.0;
    }
    f32::from(step) * bar_w / steps_per_bar as f32
}

/// Taktbreite nach einem Zoom Klick, geklemmt auf [`BAR_W_MIN`] bis [`BAR_W_MAX`]. Eine
/// ungültige Breite fällt auf [`BAR_W_DEFAULT`] zurück.
pub fn zoom(bar_w: f32, dir: ZoomDir) -> f32 {
    if !bar_w.is_finite() || bar_w <= 0.0 {
        return BAR_W_DEFAULT;
    }
    let next = match dir {
        ZoomDir::In => bar_w * ZOOM_FACTOR,
        ZoomDir::Out => bar_w / ZOOM_FACTOR,
    };
    next.clamp(BAR_W_MIN, BAR_W_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_fits_the_arrangement_to_its_rows() {
        let (top, bottom) = split(800.0, 4, false);
        assert_eq!(top, RULER_H + 4.0 * ARRANGE_ROW_H);
        assert_eq!(top + bottom, 800.0);
    }

    #[test]
    fn split_keeps_a_minimum_and_a_maximum_share() {
        let (top, _) = split(800.0, 0, false);
        assert_eq!(top, MIN_ARRANGE_H);
        let (top, bottom) = split(800.0, 40, false);
        assert_eq!(top, 800.0 * MAX_ARRANGE_SHARE);
        assert_eq!(bottom, 800.0 - top);
    }

    #[test]
    fn split_never_exceeds_the_height() {
        let (top, bottom) = split(100.0, 6, false);
        assert!(top <= 100.0);
        assert!(bottom >= 0.0);
        assert_eq!(top + bottom, 100.0);
        assert_eq!(split(-5.0, 3, false), (0.0, 0.0));
        assert_eq!(split(f32::NAN, 3, false), (0.0, 0.0));
    }

    #[test]
    fn maximized_editor_takes_everything() {
        assert_eq!(split(700.0, 6, true), (0.0, 700.0));
    }

    #[test]
    fn bars_and_playhead_follow_the_bar_width() {
        assert_eq!(bar_x(0, 80.0), 0.0);
        assert_eq!(bar_x(3, 80.0), 240.0);
        assert_eq!(playhead_x(0, 16, 80.0), 0.0);
        assert_eq!(playhead_x(4, 16, 80.0), 20.0);
        assert_eq!(playhead_x(15, 16, 80.0), 75.0);
        assert_eq!(playhead_x(3, 0, 80.0), 0.0);
    }

    #[test]
    fn zoom_steps_and_clamps() {
        assert_eq!(zoom(80.0, ZoomDir::In), 100.0);
        assert_eq!(zoom(100.0, ZoomDir::Out), 80.0);
        assert_eq!(zoom(BAR_W_MAX, ZoomDir::In), BAR_W_MAX);
        assert_eq!(zoom(BAR_W_MIN, ZoomDir::Out), BAR_W_MIN);
        assert_eq!(zoom(f32::NAN, ZoomDir::In), BAR_W_DEFAULT);
    }
}
