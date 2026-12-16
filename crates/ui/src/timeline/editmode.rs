//! Edit Modi der Zeitleiste, ohne gpui: Grid, Slip, Shuffle und Spot (wie in Pro Tools).
//!
//! Der Modus gilt nur für Clips. Sektionen, Marker, Schleifenbereich und Lineal behalten ihre
//! eigenen Regeln.
//!
//! * [`EditMode::Grid`] ist der Standard und das bisherige Verhalten: Ziehen, Kürzen und
//!   Schneiden rasten auf das Snap Raster, Alt macht den Zug frei.
//! * [`EditMode::Slip`] legt Clips frei ab, ohne Raster, wie Grid mit gehaltenem Alt.
//! * [`EditMode::Shuffle`] rastet wie Grid. Verschieben, Löschen, Duplizieren und Kürzen eines
//!   einzelnen Clips schließen oder öffnen Lücken, indem die späteren Clips derselben Spur
//!   nachrücken (siehe [`super::shuffle`]).
//! * [`EditMode::Spot`] rastet wie Grid. Ein Klick ohne Zug auf einen Clip öffnet die Eingabe
//!   für eine genaue Startposition (siehe [`super::spot`]).

use super::viewport::{Snap, drag_snap};

/// Edit Modus für Clips.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditMode {
    /// Auf das Raster, mit Alt frei. Der Standard.
    #[default]
    Grid,
    /// Frei, ohne Raster.
    Slip,
    /// Wie Grid, spätere Clips der Spur rücken nach.
    Shuffle,
    /// Wie Grid, ein Klick auf einen Clip fragt nach der genauen Position.
    Spot,
}

impl EditMode {
    /// Alle Modi in der Reihenfolge der Werkzeugleiste und der Tasten 1 bis 4.
    pub const ALL: [EditMode; 4] = [
        EditMode::Grid,
        EditMode::Slip,
        EditMode::Shuffle,
        EditMode::Spot,
    ];

    /// Name in der Werkzeugleiste.
    pub fn label(self) -> &'static str {
        ""
    }

    /// Kurze Erklärung für den Hinweis der Werkzeugleiste.
    pub fn hint(self) -> &'static str {
        ""
    }

    /// Ob Clips in diesem Modus frei (ohne Raster) gezogen werden, `alt` ist die Alt Taste.
    pub fn free(self, _alt: bool) -> bool {
        false
    }

    /// Das Raster, das beim Ziehen, Kürzen und Schneiden von Clips gilt.
    pub fn clip_snap(self, snap: Snap, alt: bool) -> Snap {
        drag_snap(snap, self.free(alt))
    }

    /// Ob spätere Clips der Spur nachrücken.
    pub fn ripples(self) -> bool {
        false
    }

    /// Ob ein Klick ohne Zug auf einen Clip die Positionseingabe öffnet.
    pub fn spots_on_click(self) -> bool {
        false
    }
}

/// Ob ein Zug am Inneren eines Clips den Inhalt verschiebt (`offset`) statt des Clips: Strg und
/// Alt zusammen, ohne Umschalt.
pub fn is_content_slip(_ctrl: bool, _alt: bool, _shift: bool) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::TimeSig;

    #[test]
    fn grid_is_the_default_and_first() {
        assert_eq!(EditMode::default(), EditMode::Grid);
        assert_eq!(EditMode::ALL[0], EditMode::Grid);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn modes_have_distinct_labels_and_hints() {
        let labels: Vec<&str> = EditMode::ALL.iter().map(|m| m.label()).collect();
        assert_eq!(labels, vec!["Grid", "Slip", "Shuffle", "Spot"]);
        for m in EditMode::ALL {
            assert!(!m.hint().is_empty(), "{m:?}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn grid_snaps_and_alt_frees() {
        let snap = Snap::Div(16);
        assert_eq!(EditMode::Grid.clip_snap(snap, false), snap);
        assert_eq!(EditMode::Grid.clip_snap(snap, true), Snap::Off);
        assert!(!EditMode::Grid.free(false));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn slip_is_always_free() {
        assert_eq!(EditMode::Slip.clip_snap(Snap::Bar, false), Snap::Off);
        assert_eq!(EditMode::Slip.clip_snap(Snap::Bar, true), Snap::Off);
        assert!(EditMode::Slip.free(false));
        // Frei heißt Tick genau.
        let tick = rustdaw_model::Tick(1234);
        assert_eq!(
            EditMode::Slip
                .clip_snap(Snap::Bar, false)
                .snap(tick, TimeSig::COMMON),
            tick
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn shuffle_and_spot_snap_like_grid() {
        for m in [EditMode::Shuffle, EditMode::Spot] {
            assert_eq!(m.clip_snap(Snap::Beat, false), Snap::Beat, "{m:?}");
            assert_eq!(m.clip_snap(Snap::Beat, true), Snap::Off, "{m:?}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn only_shuffle_ripples_and_only_spot_asks_on_click() {
        for m in EditMode::ALL {
            assert_eq!(m.ripples(), m == EditMode::Shuffle, "{m:?}");
            assert_eq!(m.spots_on_click(), m == EditMode::Spot, "{m:?}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn content_slip_needs_ctrl_and_alt_without_shift() {
        assert!(is_content_slip(true, true, false));
        assert!(!is_content_slip(true, false, false));
        assert!(!is_content_slip(false, true, false));
        assert!(!is_content_slip(true, true, true));
        assert!(!is_content_slip(false, false, false));
    }
}
