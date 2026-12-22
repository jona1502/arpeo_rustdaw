//! Reine Eingabelogik der Zeitleiste ohne gpui: Treffertest, Mausrad, Klick ins Lineal.
//!
//! Die Ansicht übersetzt gpui Ereignisse in diese Typen und wendet das Ergebnis an. So sind
//! Treffer und Rad Verhalten ohne Fenster testbar.

use rustdaw_model::{ClipId, Project, Tick, TrackId};

use super::geometry::{clamp_scroll_y, clip_rect, row_at, row_top};
use super::rows::RowHeights;
use super::viewport::{Snap, Viewport};
use crate::design::{HEADER_H, SECTION_TOP};

/// Pixel, die eine Rastung des Mausrads (eine Zeile) bewegt.
pub const WHEEL_LINE_PX: f32 = 28.0;

/// Zoomfaktor je Rastung des Mausrads bei gedrückter Strg Taste.
pub const ZOOM_PER_NOTCH: f64 = 1.15;

/// Was unter dem Mauszeiger liegt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Im Lineal, ein Klick setzt den Abspielkopf.
    Ruler,
    /// In der Sektionsleiste.
    Header,
    /// Auf einem Clip.
    Clip {
        /// Spur des Clips.
        track: TrackId,
        /// Der Clip.
        clip: ClipId,
    },
    /// In einer Spurzeile, aber nicht auf einem Clip.
    Row(TrackId),
    /// Unterhalb der letzten Spur oder außerhalb.
    Empty,
}

/// Findet, was bei `(x, y)` liegt (lokal zur Zeitleiste). Bei überlappenden Clips gewinnt der
/// später in der Liste, wie beim Zeichnen.
pub fn hit_test(
    project: &Project,
    viewport: &Viewport,
    row_h: impl RowHeights,
    scroll_y: f32,
    x: f32,
    y: f32,
) -> Hit {
    hit_test_in(project, viewport, HEADER_H, row_h, scroll_y, x, y)
}

/// Wie [`hit_test`] für einen Kopfbereich der Höhe `header_h`.
pub fn hit_test_in(
    project: &Project,
    viewport: &Viewport,
    header_h: f32,
    row_h: impl RowHeights,
    scroll_y: f32,
    x: f32,
    y: f32,
) -> Hit {
    if !(x.is_finite() && y.is_finite()) || y < 0.0 {
        return Hit::Empty;
    }
    if y < SECTION_TOP {
        return Hit::Ruler;
    }
    if y < header_h {
        return Hit::Header;
    }
    let Some(index) = row_at(y - header_h, project.tracks.len(), row_h, scroll_y) else {
        return Hit::Empty;
    };
    let Some(track) = project.tracks.get(index) else {
        return Hit::Empty;
    };
    let top = header_h + row_top(index, row_h, scroll_y);
    match track
        .clips
        .iter()
        .rev()
        .find(|c| clip_rect(c, viewport, top, row_h.height(index)).contains(x, y))
    {
        Some(clip) => Hit::Clip {
            track: track.id,
            clip: clip.id,
        },
        None => Hit::Row(track.id),
    }
}

/// Ein Schritt des Mausrads in Pixeln, `dy` positiv beim Drehen vom Nutzer weg (nach oben).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wheel {
    /// Waagrechter Anteil, positiv schiebt den Inhalt nach rechts.
    pub dx: f32,
    /// Senkrechter Anteil, positiv schiebt den Inhalt nach unten.
    pub dy: f32,
    /// Strg gedrückt.
    pub ctrl: bool,
    /// Umschalt gedrückt.
    pub shift: bool,
    /// Position des Zeigers in der Zeitleiste, Anker beim Zoomen.
    pub x: f32,
}

/// Wirkung eines Radschritts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WheelAction {
    /// Verschiebung des Ausschnitts nach rechts in Pixeln, negativ nach links.
    pub scroll_x: f32,
    /// Verschiebung der Zeilen nach unten in Pixeln, negativ nach oben.
    pub scroll_y: f32,
    /// Zoom: Faktor (größer 1 vergrößert) und Anker in Pixeln.
    pub zoom: Option<(f64, f32)>,
}

/// Rad vertikal: senkrecht scrollen. Umschalt mit Rad: waagrecht scrollen. Strg mit Rad: am
/// Mauszeiger zoomen. Ein waagrechtes Rad oder Touchpad scrollt immer waagrecht.
pub fn wheel_action(wheel: Wheel) -> WheelAction {
    let primary = if wheel.dy != 0.0 { wheel.dy } else { wheel.dx };
    if wheel.ctrl {
        let zoom = (primary.is_finite() && primary != 0.0).then(|| {
            (
                ZOOM_PER_NOTCH.powf(f64::from(primary / WHEEL_LINE_PX)),
                wheel.x,
            )
        });
        return WheelAction {
            zoom,
            ..WheelAction::default()
        };
    }
    if wheel.shift {
        return WheelAction {
            scroll_x: -primary,
            ..WheelAction::default()
        };
    }
    WheelAction {
        scroll_x: -wheel.dx,
        scroll_y: -wheel.dy,
        zoom: None,
    }
}

/// Wendet eine Radwirkung an und liefert die neue senkrechte Scroll Position. Der
/// Viewport ändert sich direkt, `scroll_y` wird auf den Inhalt geklemmt.
pub fn apply_wheel(
    viewport: &mut Viewport,
    scroll_y: f32,
    action: WheelAction,
    count: usize,
    row_h: impl RowHeights,
    view_h: f32,
) -> f32 {
    if let Some((factor, anchor)) = action.zoom {
        viewport.zoom_at(factor, f64::from(anchor));
    }
    viewport.scroll_by_px(f64::from(action.scroll_x));
    let wanted = scroll_y + action.scroll_y;
    clamp_scroll_y(wanted, count, row_h, view_h)
}

/// Tick, auf den ein Klick bei `x` im Lineal den Abspielkopf setzt: gerundet, nie negativ und
/// auf das gewählte Raster eingerastet (mit der Taktart an dieser Stelle).
pub fn seek_tick(project: &Project, viewport: &Viewport, snap: Snap, x: f32) -> Tick {
    let raw = viewport.x_to_tick(f64::from(x));
    let map = &project.tempo_map;
    let meter = map.time_sig_at_bar(map.tick_to_barbeat(raw).bar);
    snap.snap(raw, meter)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::{HEADER_H, RULER_H, SECTION_TOP, TRACK_ROW_H};
    use crate::timeline::geometry::{clip_rect, row_top};
    use rustdaw_model::{Clip, ClipContent, Rgb, TimeSig, Track, TrackKind};

    const ROW_H: f32 = TRACK_ROW_H;

    fn viewport() -> Viewport {
        Viewport::new(960.0, 0.025)
    }

    fn clip(id: u32, start: u64, length: u64) -> Clip {
        Clip {
            comp_of: None,
            id: ClipId(id),
            start: Tick(start),
            length: Tick(length),
            offset: Tick::ZERO,
            name: String::new(),
            color: None,
            content: ClipContent::Midi { notes: Vec::new() },
        }
    }

    /// Zwei Spuren: Spur 1 mit Clips 10 (0..3840) und 11 (7680..11520), Spur 2 mit Clip 20
    /// (1000..5000) und dem überlappenden 21 (3000..8000).
    fn project() -> Project {
        let mut p = Project::new("T");
        let mut a = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Audio);
        a.clips = vec![clip(10, 0, 3840), clip(11, 7680, 3840)];
        let mut b = Track::new(TrackId(2), "B", Rgb(1, 2, 3), TrackKind::Audio);
        b.clips = vec![clip(20, 1000, 4000), clip(21, 3000, 5000)];
        p.tracks = vec![a, b];
        p
    }

    fn at_row(row: usize, dy: f32) -> f32 {
        HEADER_H + row_top(row, ROW_H, 0.0) + dy
    }

    #[test]
    fn click_in_the_ruler_and_header_bands() {
        let (p, vp) = (project(), viewport());
        assert_eq!(hit_test(&p, &vp, ROW_H, 0.0, 100.0, 5.0), Hit::Ruler);
        assert_eq!(
            hit_test(&p, &vp, ROW_H, 0.0, 100.0, SECTION_TOP - 0.5),
            Hit::Ruler
        );
        assert_eq!(
            hit_test(&p, &vp, ROW_H, 0.0, 100.0, SECTION_TOP + 1.0),
            Hit::Header
        );
        assert_eq!(
            hit_test(&p, &vp, ROW_H, 0.0, 100.0, HEADER_H - 0.5),
            Hit::Header
        );
        const { assert!(RULER_H > SECTION_TOP) };
    }

    #[test]
    fn hit_test_in_moves_the_rows_with_the_header() {
        let (p, vp) = (project(), viewport());
        let h = HEADER_H - 10.0;
        assert_eq!(
            hit_test_in(&p, &vp, h, ROW_H, 0.0, 100.0, h - 0.5),
            Hit::Header
        );
        // Die erste Zeile beginnt jetzt bei `h`, Clip 11 liegt bei x = 192.
        assert_eq!(
            hit_test_in(&p, &vp, h, ROW_H, 0.0, 200.0, h + ROW_H / 2.0),
            Hit::Clip {
                track: TrackId(1),
                clip: ClipId(11)
            }
        );
        assert_eq!(
            hit_test_in(&p, &vp, HEADER_H, ROW_H, 0.0, 200.0, at_row(0, ROW_H / 2.0)),
            hit_test(&p, &vp, ROW_H, 0.0, 200.0, at_row(0, ROW_H / 2.0))
        );
    }

    #[test]
    fn click_on_a_clip_returns_track_and_clip() {
        let (p, vp) = (project(), viewport());
        // Clip 11 auf Spur 1 beginnt bei Tick 7680, also x = 192.
        let y = at_row(0, ROW_H / 2.0);
        assert_eq!(
            hit_test(&p, &vp, ROW_H, 0.0, 200.0, y),
            Hit::Clip {
                track: TrackId(1),
                clip: ClipId(11)
            }
        );
        // Lücke zwischen den Clips: nur die Zeile.
        assert_eq!(
            hit_test(&p, &vp, ROW_H, 0.0, 150.0, y),
            Hit::Row(TrackId(1))
        );
    }

    #[test]
    fn click_on_the_inset_above_a_clip_is_the_row() {
        let (p, vp) = (project(), viewport());
        let r = clip_rect(&p.tracks[0].clips[0], &vp, HEADER_H, ROW_H);
        assert_eq!(
            hit_test(&p, &vp, ROW_H, 0.0, r.x + 5.0, r.y - 1.0),
            Hit::Row(TrackId(1))
        );
        assert!(matches!(
            hit_test(&p, &vp, ROW_H, 0.0, r.x + 5.0, r.y + 1.0),
            Hit::Clip { .. }
        ));
    }

    #[test]
    fn overlapping_clips_pick_the_one_painted_on_top() {
        let (p, vp) = (project(), viewport());
        // Tick 4000 liegt in Clip 20 (1000..5000) und 21 (3000..8000), x = 100.
        assert_eq!(
            hit_test(&p, &vp, ROW_H, 0.0, 100.0, at_row(1, ROW_H / 2.0)),
            Hit::Clip {
                track: TrackId(2),
                clip: ClipId(21)
            }
        );
    }

    #[test]
    fn hit_test_respects_vertical_scroll() {
        let (p, vp) = (project(), viewport());
        // Um eine Zeile gescrollt liegt Spur 2 direkt unter dem Kopf.
        let y = HEADER_H + ROW_H / 2.0;
        assert_eq!(
            hit_test(&p, &vp, ROW_H, ROW_H, 100.0, y),
            Hit::Clip {
                track: TrackId(2),
                clip: ClipId(21)
            }
        );
    }

    #[test]
    fn below_the_last_track_is_empty() {
        let (p, vp) = (project(), viewport());
        assert_eq!(
            hit_test(&p, &vp, ROW_H, 0.0, 100.0, at_row(2, 10.0)),
            Hit::Empty
        );
        assert_eq!(hit_test(&p, &vp, ROW_H, 0.0, 100.0, -3.0), Hit::Empty);
    }

    #[test]
    fn wheel_scrolls_vertically_by_default() {
        let a = wheel_action(Wheel {
            dy: -28.0,
            ..Wheel::default()
        });
        assert_eq!(a.scroll_y, 28.0);
        assert_eq!(a.scroll_x, 0.0);
        assert!(a.zoom.is_none());
    }

    #[test]
    fn shift_wheel_scrolls_horizontally() {
        let a = wheel_action(Wheel {
            dy: -28.0,
            shift: true,
            ..Wheel::default()
        });
        assert_eq!(a.scroll_x, 28.0);
        assert_eq!(a.scroll_y, 0.0);
        assert!(a.zoom.is_none());
    }

    #[test]
    fn horizontal_wheel_scrolls_horizontally_without_shift() {
        let a = wheel_action(Wheel {
            dx: 10.0,
            ..Wheel::default()
        });
        assert_eq!(a.scroll_x, -10.0);
        assert_eq!(a.scroll_y, 0.0);
    }

    #[test]
    fn ctrl_wheel_zooms_and_does_not_scroll() {
        let up = wheel_action(Wheel {
            dy: WHEEL_LINE_PX,
            ctrl: true,
            x: 300.0,
            ..Wheel::default()
        });
        assert_eq!(up.scroll_x, 0.0);
        assert_eq!(up.scroll_y, 0.0);
        let (factor, anchor) = up.zoom.expect("Zoom");
        assert!((factor - ZOOM_PER_NOTCH).abs() < 1e-9);
        assert_eq!(anchor, 300.0);
        let down = wheel_action(Wheel {
            dy: -WHEEL_LINE_PX,
            ctrl: true,
            ..Wheel::default()
        });
        assert!(down.zoom.expect("Zoom").0 < 1.0);
    }

    #[test]
    fn no_wheel_movement_does_nothing() {
        assert_eq!(wheel_action(Wheel::default()), WheelAction::default());
        let ctrl = wheel_action(Wheel {
            ctrl: true,
            ..Wheel::default()
        });
        assert!(ctrl.zoom.is_none());
    }

    #[test]
    fn ctrl_wheel_keeps_the_tick_under_the_pointer() {
        let mut vp = viewport();
        vp.set_scroll_ticks(5000.0);
        let anchor = 300.0f32;
        let before = vp.x_to_tick_f64(f64::from(anchor));
        let action = wheel_action(Wheel {
            dy: 3.0 * WHEEL_LINE_PX,
            ctrl: true,
            x: anchor,
            ..Wheel::default()
        });
        let y = apply_wheel(&mut vp, 0.0, action, 8, ROW_H, 300.0);
        assert_eq!(y, 0.0);
        assert!(vp.px_per_tick() > 0.025);
        let after = vp.x_to_tick_f64(f64::from(anchor));
        assert!((after - before).abs() < 1e-6, "{before} {after}");
    }

    #[test]
    fn apply_wheel_scrolls_and_clamps() {
        let mut vp = viewport();
        let down = WheelAction {
            scroll_y: 40.0,
            scroll_x: 96.0,
            zoom: None,
        };
        let y = apply_wheel(&mut vp, 0.0, down, 8, ROW_H, 300.0);
        assert_eq!(y, 40.0);
        assert!((vp.scroll_ticks() - 3840.0).abs() < 1e-6);
        // Weit über das Ende hinaus: auf Inhalt minus Sicht geklemmt.
        let far = WheelAction {
            scroll_y: 1e6,
            ..WheelAction::default()
        };
        let y = apply_wheel(&mut vp, y, far, 8, ROW_H, 300.0);
        assert_eq!(y, 8.0 * ROW_H - 300.0);
        // Nach links über den Anfang hinaus: Tick 0.
        let left = WheelAction {
            scroll_x: -1e9,
            ..WheelAction::default()
        };
        apply_wheel(&mut vp, y, left, 8, ROW_H, 300.0);
        assert_eq!(vp.scroll_ticks(), 0.0);
    }

    #[test]
    fn seek_rounds_and_snaps() {
        let (p, vp) = (project(), viewport());
        // x = 25 px sind 1000 Ticks.
        assert_eq!(seek_tick(&p, &vp, Snap::Off, 25.0), Tick(1000));
        assert_eq!(seek_tick(&p, &vp, Snap::Div(4), 25.0), Tick(960));
        assert_eq!(seek_tick(&p, &vp, Snap::Bar, 25.0), Tick(0));
        assert_eq!(seek_tick(&p, &vp, Snap::Bar, 80.0), Tick(3840));
        assert_eq!(seek_tick(&p, &vp, Snap::Div(4), -50.0), Tick(0));
    }

    #[test]
    fn seek_uses_the_time_signature_at_the_click() {
        let mut p = project();
        let waltz = TimeSig::new(3, 4).expect("3/4 ist gültig");
        p.tempo_map.set_time_sig(1, waltz);
        let vp = viewport();
        // Ein 3/4 Takt hat 2880 Ticks, 100 px sind 4000 Ticks, also gleich nach Takt 2.
        assert_eq!(seek_tick(&p, &vp, Snap::Bar, 100.0), Tick(2880));
    }
}
