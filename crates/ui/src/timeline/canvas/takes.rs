//! Die Take Zeilen der Zeitleiste (ADR 0038): je Zeile ein Take mit seiner Wellenform über die
//! Gruppe, was davon im Comp liegt, ist umrandet, der Rest liegt blass. An den Grenzen des
//! Comps stehen Linien, oben daran der Griff der Überblendung.

use std::cell::RefCell;

use gpui::{App, BorderStyle, Corners, Edges, Window, fill, px, quad};
use rustdaw_model::{Clip, ClipContent, ClipId, Fades, TakeGroup, Track};

use super::{Frame, TimelineInput, hsla, paint_clip, rgb};
use crate::timeline::geometry::{Rect, clip_rect};
use crate::timeline::peaks::PeakCache;
use crate::timeline::takelane::FADE_STRIP_H;
use crate::timeline::viewport::Viewport;

/// Kennungen der gedachten Clips der Take Zeilen, hinter allen echten.
const TAKE_CLIP_ID_BASE: u32 = 0x8000_0000;
/// Deckkraft des Schleiers über dem, was nicht im Comp liegt.
const WASH: f32 = 0.6;

/// Zeichnet eine Take Zeile (`track` ist ihre Platzhalter Spur) auf `(top, row_h)`.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_take_row(
    track: &Track,
    (top, row_h): (f32, f32),
    input: &TimelineInput,
    viewport: &Viewport,
    peaks: &RefCell<PeakCache>,
    frame: &Frame,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(row) = track.take_groups.first() else {
        return;
    };
    // Die Fußzeile hat keinen Take, dort gibt es nichts zu zeichnen.
    let Some(take) = row.takes.first() else {
        return;
    };
    let t = &input.theme;
    // Während eines Zugs gilt das Comp der Vorschau.
    let group: &TakeGroup = input
        .comp_preview
        .as_deref()
        .filter(|g| g.id == row.id)
        .unwrap_or(row);
    let material = Clip {
        id: ClipId(TAKE_CLIP_ID_BASE | take.id.0),
        start: group.start.saturating_add(take.lead),
        length: rustdaw_model::Tick(take.length.0.saturating_sub(take.lead.0)),
        offset: take.offset,
        name: take.name.clone(),
        color: None,
        content: ClipContent::Audio {
            asset: take.asset,
            gain_db: take.gain_db,
            fades: Fades::NONE,
            warp: None,
        },
        comp_of: None,
    };
    if material.length.0 == 0 {
        return;
    }
    let body = clip_rect(&material, viewport, top, row_h);
    if body.w < 1.0 {
        return;
    }
    paint_clip(
        &material, track, body, false, None, viewport, peaks, t, frame, window, cx,
    );

    let x = |tick| viewport.tick_to_x(tick) as f32;
    let comp = group.playable_comp();
    let chosen: Vec<_> = comp.iter().filter(|s| s.take == take.id).collect();
    // Blass liegt, was zwischen den gewählten Stücken bleibt.
    let mut wash = hsla(t.background);
    wash.a = WASH;
    let mut from = body.x;
    for (left, right) in chosen
        .iter()
        .map(|s| (x(s.start), x(s.end())))
        .chain(std::iter::once((body.x + body.w, body.x + body.w)))
    {
        if left > from {
            window.paint_quad(fill(
                frame.bounds(Rect::new(from, body.y, left - from, body.h)),
                wash,
            ));
        }
        from = from.max(right);
    }
    let accent = hsla(rgb(track.color));
    for s in &chosen {
        let (left, right) = (x(s.start), x(s.end()));
        window.paint_quad(quad(
            frame.bounds(Rect::new(left, body.y, (right - left).max(1.0), body.h)),
            Corners::all(px(3.0)),
            gpui::transparent_black(),
            Edges::all(px(1.5)),
            accent,
            BorderStyle::Solid,
        ));
    }
    paint_boundaries(group, &comp, viewport, (body.y, body.h), t, frame, window);
}

/// Die Linien an den Grenzen des Comps und der Griff der Überblendung darüber.
fn paint_boundaries(
    group: &TakeGroup,
    comp: &[rustdaw_model::CompSegment],
    viewport: &Viewport,
    (y, h): (f32, f32),
    t: &crate::theme::Theme,
    frame: &Frame,
    window: &mut Window,
) {
    let x = |tick| viewport.tick_to_x(tick) as f32;
    let line = hsla(t.text_muted);
    for (i, s) in comp.iter().enumerate() {
        let touching = i
            .checked_sub(1)
            .and_then(|p| comp.get(p))
            .filter(|p| p.end() == s.start);
        for tick in [Some(s.start), Some(s.end())].into_iter().flatten() {
            if tick > group.start && tick < group.end() {
                window.paint_quad(fill(frame.bounds(Rect::new(x(tick), y, 1.0, h)), line));
            }
        }
        if touching.is_some() {
            let half = (s.fade_in.0 as f64 / 2.0 * viewport.px_per_tick()) as f32;
            let half = half.max(3.0);
            let mut handle = hsla(t.accent);
            handle.a = 0.8;
            window.paint_quad(fill(
                frame.bounds(Rect::new(
                    x(s.start) - half,
                    y,
                    2.0 * half,
                    FADE_STRIP_H / 3.0,
                )),
                handle,
            ));
        }
    }
}
