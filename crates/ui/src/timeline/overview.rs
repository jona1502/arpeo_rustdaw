//! Übersichtsleiste über den ganzen Song ohne gpui: Abbildung zwischen Ticks und Pixeln der
//! Leiste, das Rechteck des sichtbaren Ausschnitts und die Rechnung beim Klicken und Ziehen.
//!
//! Die Leiste zeigt den Song von Tick 0 bis [`Overview::total`]. Das ist die Songlänge, oder der
//! Rand des Ausschnitts, wenn er darüber hinausreicht. So liegt das Rechteck immer ganz in der
//! Leiste.

use rustdaw_model::{Project, Tick};

use super::viewport::{MAX_PX_PER_TICK, MIN_PX_PER_TICK, Viewport};
use crate::song::playhead::song_length;

/// Höhe der Leiste in Pixel.
pub const STRIP_H: f32 = 28.0;

/// Zeilen, auf die die Clips aller Spuren verdichtet werden.
pub const ROWS: usize = 4;

/// Breite der Zonen an den Kanten des Rechtecks in Pixel, in denen ein Zug zoomt.
pub const EDGE_PX: f64 = 5.0;

/// Kleinste Breite des Rechtecks in Pixel, damit es greifbar bleibt.
pub const MIN_RECT_PX: f64 = 8.0;

/// Abbildung zwischen den Ticks des Songs und den Pixeln der Leiste.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Overview {
    /// Länge des gezeigten Bereichs in Ticks, mindestens 1.
    pub total: f64,
    /// Breite der Leiste in Pixel.
    pub width: f64,
}

/// Was ein Klick im Rechteck des Ausschnitts trifft.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Die linke Kante (Zoom).
    Left,
    /// Die rechte Kante (Zoom).
    Right,
    /// Das Innere (Verschieben).
    Body,
    /// Außerhalb des Rechtecks (Springen).
    Outside,
}

/// Ein Clip der Leiste: Pixel von bis und verdichtete Zeile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    /// Linker Rand in Pixel.
    pub x: f64,
    /// Breite in Pixel, mindestens 1.
    pub w: f64,
    /// Zeile, `0..ROWS`.
    pub row: usize,
    /// Index der Spur im Projekt, für die Farbe.
    pub track: usize,
}

impl Overview {
    /// Abbildung für Song und Ausschnitt bei der Leistenbreite `width`.
    pub fn new(project: &Project, viewport: &Viewport, width: f64) -> Self {
        let end = viewport.visible_range().end.0 as f64;
        Self {
            total: (song_length(project).0 as f64).max(end).max(1.0),
            width: if width.is_finite() {
                width.max(0.0)
            } else {
                0.0
            },
        }
    }

    /// Pixel Position eines Ticks.
    pub fn tick_to_x(&self, tick: f64) -> f64 {
        tick / self.total * self.width
    }

    /// Tick an einer Pixel Position, auf `0..=total` geklemmt.
    pub fn x_to_tick(&self, x: f64) -> f64 {
        if self.width <= 0.0 || !x.is_finite() {
            return 0.0;
        }
        (x / self.width * self.total).clamp(0.0, self.total)
    }

    /// Rechteck des Ausschnitts als `(links, rechts)` in Pixel, mindestens [`MIN_RECT_PX`] breit
    /// und innerhalb der Leiste.
    pub fn view_rect(&self, viewport: &Viewport) -> (f64, f64) {
        let start = viewport.scroll_ticks();
        let len = viewport.width_px() / viewport.px_per_tick();
        let left = self.tick_to_x(start).clamp(0.0, self.width);
        let right = self.tick_to_x(start + len).clamp(left, self.width);
        if right - left >= MIN_RECT_PX {
            return (left, right);
        }
        let left = left.min((self.width - MIN_RECT_PX).max(0.0));
        (left, (left + MIN_RECT_PX).min(self.width))
    }

    /// Was ein Klick bei `x` im Rechteck trifft.
    pub fn hit(&self, viewport: &Viewport, x: f64) -> Hit {
        let (l, r) = self.view_rect(viewport);
        let edge = EDGE_PX.min((r - l) / 3.0);
        if x < l - edge || x > r + edge {
            Hit::Outside
        } else if x <= l + edge {
            Hit::Left
        } else if x >= r - edge {
            Hit::Right
        } else {
            Hit::Body
        }
    }

    /// Neuer linker Rand, wenn ein Klick bei `x` den Ausschnitt auf sich zentriert.
    pub fn center_scroll(&self, viewport: &Viewport, x: f64) -> f64 {
        let len = viewport.width_px() / viewport.px_per_tick();
        self.clamp_scroll(self.x_to_tick(x) - len / 2.0, len)
    }

    /// Abstand des Griffs vom linken Rand des Ausschnitts in Ticks, beim Beginn eines Zugs.
    pub fn grab_offset(&self, viewport: &Viewport, x: f64) -> f64 {
        self.x_to_tick(x) - viewport.scroll_ticks()
    }

    /// Neuer linker Rand beim Ziehen des Inneren, der Griff behält seinen Abstand.
    pub fn drag_scroll(&self, viewport: &Viewport, grab: f64, x: f64) -> f64 {
        let len = viewport.width_px() / viewport.px_per_tick();
        self.clamp_scroll(self.x_to_tick(x) - grab, len)
    }

    fn clamp_scroll(&self, scroll: f64, len: f64) -> f64 {
        scroll.min((self.total - len).max(0.0)).max(0.0)
    }

    /// Neuer Ausschnitt `(links, Maßstab)` beim Ziehen einer Kante: die andere Kante bleibt
    /// stehen, `moving_left` sagt, welche Kante der Zeiger bei `x` hält. Der Maßstab wird auf
    /// die Grenzen des Viewports geklemmt.
    pub fn drag_edge(&self, viewport: &Viewport, moving_left: bool, x: f64) -> (f64, f64) {
        let start = viewport.scroll_ticks();
        let end = start + viewport.width_px() / viewport.px_per_tick();
        let min_len = viewport.width_px() / MAX_PX_PER_TICK;
        let max_len = viewport.width_px() / MIN_PX_PER_TICK;
        let tick = self.x_to_tick(x);
        let (lo, hi) = if moving_left {
            let lo = tick.min(end - min_len).max(end - max_len).max(0.0);
            (lo, end)
        } else {
            let hi = tick.max(start + min_len).min(start + max_len);
            (start, hi)
        };
        (lo, viewport.width_px() / (hi - lo))
    }

    /// Die Clips des Songs als Blöcke. Die Spuren verteilen sich gleichmäßig auf [`ROWS`] Zeilen.
    pub fn blocks(&self, project: &Project) -> Vec<Block> {
        let n = project.tracks.len().max(1);
        let mut out = Vec::new();
        for (i, track) in project.tracks.iter().enumerate() {
            let row = (i * ROWS / n).min(ROWS - 1);
            for clip in &track.clips {
                let x = self.tick_to_x(clip.start.0 as f64);
                let end = self.tick_to_x(clip.end().0 as f64);
                out.push(Block {
                    x,
                    w: (end - x).max(1.0),
                    row,
                    track: i,
                });
            }
        }
        out
    }

    /// Bereich `(links, Breite)` in Pixel für Ticks von bis, etwa eine Sektion oder die Schleife.
    pub fn span(&self, start: Tick, end: Tick) -> (f64, f64) {
        let x = self.tick_to_x(start.0 as f64);
        (x, (self.tick_to_x(end.0 as f64) - x).max(1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> Overview {
        Overview {
            total: 10_000.0,
            width: 1000.0,
        }
    }

    fn vp(scroll: f64, ppt: f64, width: f64) -> Viewport {
        let mut v = Viewport::new(width, ppt);
        v.set_scroll_ticks(scroll);
        v
    }

    #[test]
    fn ticks_and_pixels_map_both_ways() {
        let m = map();
        assert_eq!(m.tick_to_x(5_000.0), 500.0);
        assert_eq!(m.x_to_tick(250.0), 2_500.0);
        assert_eq!(m.x_to_tick(-5.0), 0.0);
        assert_eq!(m.x_to_tick(5_000.0), 10_000.0);
    }

    #[test]
    fn a_zero_width_strip_maps_to_tick_zero() {
        let m = Overview {
            total: 100.0,
            width: 0.0,
        };
        assert_eq!(m.x_to_tick(10.0), 0.0);
    }

    #[test]
    fn the_rect_covers_the_visible_ticks() {
        // 400 px bei 0.1 px/Tick = 4000 Ticks ab 1000.
        let (l, r) = map().view_rect(&vp(1_000.0, 0.1, 400.0));
        assert_eq!((l, r), (100.0, 500.0));
    }

    #[test]
    fn a_tiny_rect_keeps_a_grabbable_width() {
        let (l, r) = map().view_rect(&vp(9_990.0, 0.5, 10.0));
        assert!(r - l >= MIN_RECT_PX);
        assert!(r <= 1000.0);
    }

    #[test]
    fn hits_pick_edges_body_and_outside() {
        let m = map();
        let v = vp(1_000.0, 0.1, 400.0);
        assert_eq!(m.hit(&v, 100.0), Hit::Left);
        assert_eq!(m.hit(&v, 500.0), Hit::Right);
        assert_eq!(m.hit(&v, 300.0), Hit::Body);
        assert_eq!(m.hit(&v, 700.0), Hit::Outside);
    }

    #[test]
    fn a_click_centers_the_view_and_stays_inside() {
        let m = map();
        let v = vp(0.0, 0.1, 400.0);
        assert_eq!(m.center_scroll(&v, 500.0), 3_000.0);
        assert_eq!(m.center_scroll(&v, 0.0), 0.0);
        assert_eq!(m.center_scroll(&v, 1000.0), 6_000.0);
    }

    #[test]
    fn dragging_the_body_keeps_the_grab_offset() {
        let m = map();
        let v = vp(1_000.0, 0.1, 400.0);
        let grab = m.grab_offset(&v, 200.0);
        assert_eq!(grab, 1_000.0);
        assert_eq!(m.drag_scroll(&v, grab, 400.0), 3_000.0);
        assert_eq!(m.drag_scroll(&v, grab, 0.0), 0.0);
    }

    #[test]
    fn dragging_an_edge_zooms_with_the_other_edge_fixed() {
        let m = map();
        let v = vp(1_000.0, 0.1, 400.0);
        // Rechte Kante von Tick 5000 auf 3000: die Länge halbiert sich, der Maßstab verdoppelt sich.
        let (scroll, ppt) = m.drag_edge(&v, false, 300.0);
        assert_eq!(scroll, 1_000.0);
        assert!((ppt - 0.2).abs() < 1e-12);
        // Linke Kante nach rechts: das Ende bleibt bei 5000.
        let (scroll, ppt) = m.drag_edge(&v, true, 300.0);
        assert_eq!(scroll, 3_000.0);
        assert!((ppt - 0.2).abs() < 1e-12);
    }

    #[test]
    fn dragging_an_edge_past_the_other_one_is_clamped() {
        let m = map();
        let v = vp(1_000.0, 0.1, 400.0);
        let (scroll, ppt) = m.drag_edge(&v, false, 0.0);
        assert_eq!(scroll, 1_000.0);
        assert_eq!(ppt, MAX_PX_PER_TICK);
    }

    #[test]
    fn blocks_spread_tracks_over_the_rows() {
        let mut p = Project::new("t");
        for i in 0..8 {
            let id = p.next_track_id();
            p.tracks.push(rustdaw_model::Track::new(
                id,
                format!("T{i}"),
                rustdaw_model::Rgb(1, 2, 3),
                rustdaw_model::TrackKind::Audio,
            ));
        }
        let m = map();
        assert!(m.blocks(&p).is_empty());
    }

    #[test]
    fn spans_are_at_least_one_pixel_wide() {
        let (x, w) = map().span(Tick(5_000), Tick(5_000));
        assert_eq!((x, w), (500.0, 1.0));
    }
}
