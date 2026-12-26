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
    let min = grid.step().unwrap_or(PPQ);
    Tick(min.min(current.0).max(1))
}

/// Neue Clip Länge für den Zeigerstand `tick` (ungerundet, relativ zum Clipanfang): aufs Raster
/// gerastet, mindestens [`min_clip_length`]. Nicht endliche Werte lassen `current` stehen.
pub fn snap_clip_length(tick: f64, current: Tick, grid: Grid) -> Tick {
    if !tick.is_finite() {
        return current;
    }
    // `as` sättigt, negative Werte werden 0.
    let raw = Tick(tick.round().max(0.0) as u64);
    Tick(grid.snap(raw).0.max(min_clip_length(grid, current).0))
}

/// Ob der Zeiger den Griff am Clipende trifft. `x` ab dem linken Rand des Rasters, `y` ab dem
/// oberen.
pub fn handle_hit(viewport: &Viewport, clip_len: Tick, x: f32, y: f32) -> bool {
    let end = viewport.tick_to_x(clip_len) as f32;
    (0.0..HANDLE_H).contains(&y) && (x - end).abs() <= EDGE_PX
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
    fn min_length_is_one_step_or_one_beat_without_grid() {
        let g = grid(Snap::Div(4));
        let step = g.step().expect("Raster an");
        assert_eq!(min_clip_length(g, Tick(100_000)), Tick(step));
        assert_eq!(min_clip_length(grid(Snap::Off), Tick(100_000)), Tick(PPQ));
    }

    #[test]
    fn min_length_never_exceeds_a_shorter_clip() {
        assert_eq!(min_clip_length(grid(Snap::Off), Tick(100)), Tick(100));
        assert_eq!(min_clip_length(grid(Snap::Off), Tick(0)), Tick(1));
    }

    #[test]
    fn length_snaps_to_the_grid() {
        let g = grid(Snap::Div(4));
        let step = g.step().expect("Raster an");
        let len = snap_clip_length(step as f64 * 3.0 + 1.0, Tick(step * 8), g);
        assert_eq!(len, Tick(step * 3));
    }

    #[test]
    fn length_follows_the_pointer_without_grid() {
        let len = snap_clip_length(12_345.4, Tick(50_000), grid(Snap::Off));
        assert_eq!(len, Tick(12_345));
    }

    #[test]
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

    #[test]
    fn a_growing_clip_ends_on_a_bar_of_the_song_or_at_the_next_clip() {
        let bar = 4 * PPQ;
        let g = grid(Snap::Div(16));
        let grow = |end, limit: Option<u64>| {
            grown_length(Tick(bar), Tick(end), limit.map(Tick), Tick::ZERO, g.meter).0
        };
        assert_eq!(grow(bar, None), bar, "passt schon");
        assert_eq!(grow(bar + 1, None), 2 * bar);
        assert_eq!(grow(3 * bar, None), 3 * bar);
        assert_eq!(grow(bar + 1, Some(bar + 100)), bar + 100);
        // Ein Clip, der schon in den nächsten ragt, schrumpft nie.
        assert_eq!(grow(3 * bar, Some(100)), bar);
        // Beginnt der Clip mitten im Takt, zählt der Takt des Songs.
        let half = grown_length(Tick(bar), Tick(bar + 1), None, Tick(bar / 2), g.meter);
        assert_eq!(half.0, bar + bar / 2);
        let huge = grown_length(Tick(bar), Tick(u64::MAX), None, Tick(5), g.meter);
        assert!(huge.0 > bar);
    }

    #[test]
    fn the_hint_counts_the_notes_behind_the_limit() {
        let note = |start, length| rustdaw_model::Note {
            start: Tick(start),
            length: Tick(length),
            pitch: 60,
            velocity: 90,
        };
        let notes = [note(0, 100), note(100, 101), note(300, 10)];
        assert_eq!(over_limit(&notes, Some(Tick(200))), 2);
        assert_eq!(over_limit(&notes, None), 0);
        assert!(room_hint(1).starts_with("1 Note passt"));
        assert!(room_hint(2).starts_with("2 Noten passen"));
    }

    #[test]
    fn alt_sets_the_clip_length_to_the_exact_tick() {
        let g = grid(Snap::Div(4));
        let step = g.step().expect("Raster an");
        let free = g.for_drag(true);
        assert_eq!(
            snap_clip_length(step as f64 * 3.0 + 1.0, Tick(step * 8), free),
            Tick(step * 3 + 1)
        );
        // Ohne Raster bleibt die Mindestlänge eine Viertel.
        assert_eq!(snap_clip_length(5.0, Tick(step * 8), free), Tick(PPQ));
    }
}
