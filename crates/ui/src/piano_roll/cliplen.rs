//! Länge des offenen Clips aus der Piano Roll ändern, reine Logik ohne gpui.
//!
//! Der Griff am Clipende sitzt in einem schmalen Streifen oben im Raster. Gezogen wird das Ende
//! relativ zum Clipanfang, das Raster rastet wie bei den Noten relativ dazu ein.

use rustdaw_model::{PPQ, Tick};

use super::geometry::EDGE_PX;
use super::notes::Grid;
use crate::timeline::viewport::Viewport;

/// Höhe des Streifens mit dem Griff am Clipende, in Pixel ab dem oberen Rand des Rasters.
pub const HANDLE_H: f32 = 14.0;

/// Kürzeste Clip Länge: ein Rasterschritt, ohne Raster eine Viertel. Nie mehr als die
/// aktuelle Länge `current`, ein kürzerer Clip wird beim Ziehen nicht plötzlich länger.
pub fn min_clip_length(grid: Grid, current: Tick) -> Tick {
    let _ = (grid, current, PPQ);
    Tick(0)
}

/// Neue Clip Länge für den Zeigerstand `tick` (ungerundet, relativ zum Clipanfang): aufs Raster
/// gerastet, mindestens [`min_clip_length`]. Nicht endliche Werte lassen `current` stehen.
pub fn snap_clip_length(tick: f64, current: Tick, grid: Grid) -> Tick {
    let _ = (tick, grid);
    current
}

/// Ob der Zeiger den Griff am Clipende trifft. `x` ab dem linken Rand des Rasters, `y` ab dem
/// oberen.
pub fn handle_hit(viewport: &Viewport, clip_len: Tick, x: f32, y: f32) -> bool {
    let _ = (viewport, clip_len, x, y, EDGE_PX, HANDLE_H);
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::viewport::Snap;
    use rustdaw_model::TimeSig;

    fn grid(snap: Snap) -> Grid {
        Grid {
            snap,
            meter: TimeSig::COMMON,
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn min_length_is_one_step_or_one_beat_without_grid() {
        // Div(4): Sechzehntel = 480 Ticks bei PPQ 1920? Der Schritt kommt aus dem Raster.
        let g = grid(Snap::Div(4));
        let step = g.step().expect("Raster an");
        assert_eq!(min_clip_length(g, Tick(100_000)), Tick(step));
        assert_eq!(min_clip_length(grid(Snap::Off), Tick(100_000)), Tick(PPQ));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn min_length_never_exceeds_a_shorter_clip() {
        assert_eq!(min_clip_length(grid(Snap::Off), Tick(100)), Tick(100));
        assert_eq!(min_clip_length(grid(Snap::Off), Tick(0)), Tick(1));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn length_snaps_to_the_grid() {
        let g = grid(Snap::Div(4));
        let step = g.step().expect("Raster an");
        let len = snap_clip_length(step as f64 * 3.0 + 1.0, Tick(step * 8), g);
        assert_eq!(len, Tick(step * 3));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn length_follows_the_pointer_without_grid() {
        let len = snap_clip_length(12_345.4, Tick(50_000), grid(Snap::Off));
        assert_eq!(len, Tick(12_345));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn length_has_a_minimum_and_ignores_garbage() {
        let g = grid(Snap::Div(4));
        let step = g.step().expect("Raster an");
        assert_eq!(snap_clip_length(-500.0, Tick(step * 8), g), Tick(step));
        assert_eq!(snap_clip_length(0.0, Tick(step * 8), g), Tick(step));
        assert_eq!(snap_clip_length(f64::NAN, Tick(777), g), Tick(777));
        assert_eq!(
            snap_clip_length(f64::INFINITY, Tick(777), g),
            Tick(777),
            "unendlich ist kein Zeigerstand"
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn handle_sits_at_the_clip_end_in_the_top_strip() {
        let vp = Viewport::new(800.0, 0.1);
        let end_x = vp.tick_to_x(Tick(3840)) as f32;
        assert!(handle_hit(&vp, Tick(3840), end_x, 2.0));
        assert!(handle_hit(
            &vp,
            Tick(3840),
            end_x - EDGE_PX + 1.0,
            HANDLE_H - 1.0
        ));
        assert!(!handle_hit(&vp, Tick(3840), end_x + EDGE_PX + 1.0, 2.0));
        assert!(
            !handle_hit(&vp, Tick(3840), end_x, HANDLE_H + 1.0),
            "unter dem Streifen"
        );
        assert!(!handle_hit(&vp, Tick(3840), end_x, -1.0));
    }
}
