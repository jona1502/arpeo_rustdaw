//! Schere der Zeitleiste, ohne gpui: wo ein Klick einen Clip teilt und wo die Schnittlinie steht.
//!
//! Der Schnitt liegt am Tick unter dem Zeiger, auf das Snap Raster gerastet, mit Alt tick
//! genau (wie [`split_tick`]). Landet er am Rand des Clips, entstünde ein leerer Teil, dann gibt
//! es keinen Schnitt und keine Linie.

use rustdaw_model::{ClipId, Project, Tick, TrackId};

use super::geometry::{clip_rect, row_top};
use super::input::{Hit, hit_test_in};
use super::rows::RowHeights;
use super::split::{can_split, split_tick};
use super::viewport::{Snap, Viewport};

/// Ein möglicher Schnitt unter dem Zeiger.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    /// Spur des Clips.
    pub track: TrackId,
    /// Der Clip, der geteilt würde.
    pub clip: ClipId,
    /// Tick des Schnitts.
    pub tick: Tick,
    /// Linke Position der Schnittlinie, lokal zur Zeitleiste.
    pub x: f32,
    /// Obere Kante der Linie (Oberkante des Clips).
    pub y: f32,
    /// Höhe der Linie (Höhe des Clips).
    pub h: f32,
}

/// Der Schnitt, den ein Klick bei `(x, y)` (lokal zur Zeitleiste) macht, `None` wenn dort kein
/// Clip liegt oder der Schnitt nicht im Inneren des Clips läge.
#[allow(clippy::too_many_arguments)]
pub fn scissors_cut(
    project: &Project,
    viewport: &Viewport,
    snap: Snap,
    alt: bool,
    header_h: f32,
    row_h: impl RowHeights,
    scroll_y: f32,
    x: f32,
    y: f32,
) -> Option<Cut> {
    let Hit::Clip { track, clip } = hit_test_in(project, viewport, header_h, row_h, scroll_y, x, y)
    else {
        return None;
    };
    let tick = split_tick(project, snap, alt, viewport.x_to_tick(f64::from(x)));
    if !can_split(project, clip, tick) {
        return None;
    }
    let index = project.tracks.iter().position(|t| t.id == track)?;
    let found = project.track(track)?.clips.iter().find(|c| c.id == clip)?;
    let top = header_h + row_top(index, row_h, scroll_y);
    let rect = clip_rect(found, viewport, top, row_h.height(index));
    Some(Cut {
        track,
        clip,
        tick,
        x: viewport.tick_to_x(tick) as f32,
        y: rect.y,
        h: rect.h,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::{HEADER_H, TRACK_ROW_H};
    use rustdaw_model::{Clip, ClipContent, Rgb, Track, TrackKind};

    const ROW_H: f32 = TRACK_ROW_H;

    fn project() -> Project {
        let mut p = Project::new("T");
        let mut a = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Midi);
        a.clips = vec![Clip {
            comp_of: None,
            id: ClipId(1),
            start: Tick(3840),
            length: Tick(3840),
            offset: Tick::ZERO,
            name: String::new(),
            color: None,
            content: ClipContent::Midi { notes: Vec::new() },
        }];
        p.tracks = vec![a];
        p
    }

    fn cut(snap: Snap, alt: bool, x: f32, dy: f32) -> Option<Cut> {
        // 0.025 px je Tick: der Clip liegt bei x = 96..192.
        let vp = Viewport::new(960.0, 0.025);
        scissors_cut(
            &project(),
            &vp,
            snap,
            alt,
            HEADER_H,
            ROW_H,
            0.0,
            x,
            HEADER_H + dy,
        )
    }

    #[test]
    fn cut_snaps_to_the_grid() {
        // x = 130 sind Tick 5200, auf Viertel (960) gerastet: 4800.
        let c = cut(Snap::Div(4), false, 130.0, ROW_H / 2.0).expect("Schnitt");
        assert_eq!(
            (c.track, c.clip, c.tick),
            (TrackId(1), ClipId(1), Tick(4800))
        );
        assert_eq!(c.x, 120.0);
    }

    #[test]
    fn alt_cuts_exactly_under_the_pointer() {
        let c = cut(Snap::Div(4), true, 130.0, ROW_H / 2.0).expect("Schnitt");
        assert_eq!(c.tick, Tick(5200));
        assert_eq!(c.x, 130.0);
    }

    #[test]
    fn the_line_spans_the_clip_height() {
        let c = cut(Snap::Off, false, 130.0, ROW_H / 2.0).expect("Schnitt");
        let vp = Viewport::new(960.0, 0.025);
        let r = clip_rect(&project().tracks[0].clips[0], &vp, HEADER_H, ROW_H);
        assert_eq!((c.y, c.h), (r.y, r.h));
    }

    #[test]
    fn no_cut_outside_a_clip() {
        assert_eq!(cut(Snap::Off, false, 50.0, ROW_H / 2.0), None);
        assert_eq!(cut(Snap::Off, false, 130.0, ROW_H * 3.0), None);
        // Über dem Clip (Lineal).
        assert_eq!(cut(Snap::Off, false, 130.0, -HEADER_H + 5.0), None);
    }

    #[test]
    fn no_cut_when_the_snap_lands_on_the_clip_edge() {
        // x = 97 sind Tick 3880, auf Takte gerastet: 3840, der Anfang des Clips.
        assert_eq!(cut(Snap::Bar, false, 97.0, ROW_H / 2.0), None);
        // x = 191 sind Tick 7640, auf Takte gerastet: 7680, das Ende des Clips.
        assert_eq!(cut(Snap::Bar, false, 191.0, ROW_H / 2.0), None);
    }
}
