//! Zeichnet die Automation Zeilen (ADR 0040) in den Spurzeilen der Zeitleiste: Linie in der
//! Farbe der Spur, Punkte, die Auswahl, der Rahmen der Rahmenauswahl und den Wert unter dem
//! Zeiger. Die Linie kommt aus [`polyline`], dieselbe Formel wie `AutoLane::value_at`.

use std::sync::Arc;

use gpui::{
    App, BorderStyle, ContentMask, Corners, Edges, FontWeight, PathBuilder, Window, fill, px, quad,
};
use rustdaw_model::{AutoLane, AutoMode, LaneId, Project, Tick, Track};

use super::{Frame, Rect, TimelineInput, Viewport, hsla, paint_text, paint_tooltip_with, rgb};
use crate::design::FONT_SMALL;
use crate::timeline::autolane::{EMPTY_HINT, POINT_R, polyline, value_y};
use crate::timeline::lane_target::{describe, fixed_value};
use crate::timeline::plugin_params::PluginParams;

/// Der Wert unter dem Zeiger oder am gezogenen Punkt.
#[derive(Clone, Debug, PartialEq)]
pub struct LaneTip {
    /// Ort, lokal zur Zeile.
    pub x: f32,
    /// Höhe, lokal zur Zeile.
    pub y: f32,
    /// Der Wert in seiner Einheit, etwa `-6.0 dB`.
    pub text: String,
}

/// Was die Zeilen zum Zeichnen brauchen, über das hinaus, was in den Platzhalter Spuren steht.
#[derive(Clone, Debug, Default)]
pub struct LaneInput {
    /// Die Lane, auf die sich `selected` bezieht.
    pub selected_lane: Option<LaneId>,
    /// Die gewählten Punkte (Ticks) dieser Lane.
    pub selected: Vec<Tick>,
    /// Die Lane, an der gerade gezogen wird oder die unter dem Zeiger liegt.
    pub active: Option<LaneId>,
    /// Vorschau der Lane beim Ziehen, sie gilt statt der des Projekts.
    pub preview: Option<AutoLane>,
    /// Lanes mit laufender Aufnahme samt der neuen Strecke darin (siehe
    /// [`crate::timeline::autorec`]). Sie gelten statt der Lane des Projekts, solange die Lane
    /// nicht gezogen wird.
    pub recording: Vec<AutoLane>,
    /// Der Punkt, der gerade gezogen wird.
    pub active_point: Option<Tick>,
    /// Rahmen der Rahmenauswahl `(links, oben, rechts, unten)`, lokal zur Zeile.
    pub marquee: Option<(f32, f32, f32, f32)>,
    /// Die Parameter der Plugins, für Namen und Bereich der Ziele.
    pub params: Arc<PluginParams>,
    /// Wert unter dem Zeiger.
    pub tip: Option<LaneTip>,
}

/// Länge eines Strichs der gestrichelten Linie einer leeren Lane und die Lücke dahinter.
const DASH: f32 = 5.0;
const DASH_GAP: f32 = 4.0;

/// Zeichnet die Zeile `track` (eine Platzhalter Spur mit höchstens einer Lane) bei `top`.
/// Die Zeile "+ Lane" hat keine Lane und bleibt leer. Fehlt das Ziel der Lane, ist sie gedimmt.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_lane_row(
    project: &Project,
    track: &Track,
    (top, row_h): (f32, f32),
    input: &TimelineInput,
    viewport: &Viewport,
    frame: &Frame,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(base) = track.lanes.first() else {
        return;
    };
    let t = &input.theme;
    let lanes = &input.lanes;
    let active = lanes.active == Some(base.id);
    let recording = lanes.recording.iter().find(|l| l.id == base.id);
    let lane = lanes
        .preview
        .as_ref()
        .filter(|_| active)
        .or(recording)
        .unwrap_or(base);
    let h = row_h;
    let area = Rect::new(0.0, top, frame.width, row_h - 1.0);
    window.paint_quad(fill(frame.bounds(area), hsla(t.surface).opacity(0.55)));
    let color = rgb(track.color);
    let info = describe(project, &lanes.params, lane.target);
    let dim = if lane.mode == AutoMode::Off || info.missing {
        0.35
    } else {
        1.0
    };
    window.with_content_mask(
        Some(ContentMask {
            bounds: frame.bounds(area),
        }),
        |window| {
            // Hilfslinie beim neutralen Wert: 0 dB beziehungsweise die Mitte.
            if let Some(v) = info.scale.neutral() {
                window.paint_quad(fill(
                    frame.bounds(Rect::new(0.0, top + value_y(v, h), frame.width, 1.0)),
                    hsla(t.grid_beat),
                ));
            }
            let fixed = fixed_value(project, &lanes.params, lane.target);
            let line = polyline(lane, viewport, h, frame.width, fixed);
            if lane.points.is_empty() {
                // Der feste Wert der Spur, gestrichelt, dazu der Hinweis.
                let y = line.first().map_or(0.0, |p| p.1);
                let mut x = 0.0;
                while x < frame.width {
                    window.paint_quad(fill(
                        frame.bounds(Rect::new(x, top + y - 0.5, DASH.min(frame.width - x), 1.0)),
                        hsla(color).opacity(0.7 * dim),
                    ));
                    x += DASH + DASH_GAP;
                }
                let hint_y = if y > h / 2.0 {
                    top + y - 12.0
                } else {
                    top + y + 12.0
                };
                paint_text(
                    &EMPTY_HINT.into(),
                    FONT_SMALL,
                    FontWeight::NORMAL,
                    hsla(t.text_muted),
                    frame.pt(10.0, hint_y),
                    window,
                    cx,
                );
            } else {
                let mut path = PathBuilder::stroke(px(1.5));
                let mut started = false;
                for &(x, y) in &line {
                    if !(x.is_finite() && y.is_finite()) {
                        continue;
                    }
                    let at = frame.pt(x.clamp(-1.0e6, 1.0e6), top + y);
                    if started {
                        path.line_to(at);
                    } else {
                        path.move_to(at);
                        started = true;
                    }
                }
                if started && let Ok(path) = path.build() {
                    window.paint_path(path, hsla(color).opacity(dim));
                }
                for p in &lane.points {
                    let x = viewport.tick_to_x(p.tick) as f32;
                    if !x.is_finite() || x < -20.0 || x > frame.width + 20.0 {
                        continue;
                    }
                    let y = top + value_y(p.value, h);
                    let selected =
                        lanes.selected_lane == Some(lane.id) && lanes.selected.contains(&p.tick);
                    let big = active && lanes.active_point == Some(p.tick);
                    let r = if big { POINT_R + 1.5 } else { POINT_R };
                    window.paint_quad(quad(
                        frame.bounds(Rect::new(x - r, y - r, 2.0 * r, 2.0 * r)),
                        Corners::all(px(r)),
                        if selected || big {
                            hsla(t.text)
                        } else {
                            hsla(t.surface)
                        },
                        Edges::all(px(1.5)),
                        hsla(color).opacity(dim),
                        BorderStyle::Solid,
                    ));
                }
            }
            if let Some((l, tp, r, b)) = lanes.marquee.filter(|_| active) {
                let rect = Rect::new(l, top + tp, r - l, b - tp);
                window.paint_quad(quad(
                    frame.bounds(rect),
                    Corners::all(px(0.0)),
                    hsla(t.accent).opacity(0.12),
                    Edges::all(px(1.0)),
                    hsla(t.accent),
                    BorderStyle::Solid,
                ));
            }
        },
    );
    if active && let Some(tip) = &lanes.tip {
        let at = frame.pt(
            (tip.x + 12.0).clamp(0.0, (frame.width - 70.0).max(0.0)),
            (top + tip.y - 16.0).max(top + 8.0),
        );
        paint_tooltip_with(&tip.text.clone().into(), t, t.border_strong, at, window, cx);
    }
}
