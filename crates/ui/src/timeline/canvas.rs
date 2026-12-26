//! Zeichnet die Zeitleiste in einem Durchgang mit `paint_quad` und `paint_path`.
//!
//! Von oben nach unten: Lineal, Sektionsleiste, dann die Spurzeilen mit Raster
//! und Clips, zuletzt der Abspielkopf über allem. Gezeichnet wird aus einem schlanken Struct
//! ([`TimelineInput`]), die Ansicht baut es pro Frame aus ihrem Zustand.
//!
//! # Leistung
//!
//! Pro Frame gilt:
//!
//! * Raster und Lineal laufen über den Iterator des Viewports, kein `Vec`.
//! * Nur sichtbare Zeilen und Clips werden gezeichnet, ein Clip nur im sichtbaren
//!   Spaltenbereich seiner Wellenform.
//! * Spitzenwerte kommen aus dem [`PeakCache`], ohne Neuberechnung bei gleicher Zoomstufe.
//! * Fertige Wellenform Formen liegen im [`WaveCache`](super::wave_cache::WaveCache) und werden
//!   nur neu gebaut, wenn sich Clip, Ausschnitt, Zoom, Lage oder Gain ändern.
//!
//! Was noch allokiert:
//!
//! * Eine Wellenform baut nur bei einem Fehlschlag im Form Cache einen `PathBuilder` und einen
//!   `Path`. gpui zerlegt jeden gezeichneten Pfad trotzdem in jedem Frame in Kacheln, und einen
//!   gebauten Pfad zu verschieben ist in gpui 0.3.0 nicht möglich: beim Scrollen trifft der
//!   Cache nicht, die Form wird dort wie vorher pro Frame gebaut.
//! * Jeder Text (Taktzahlen, Sektionsnamen) legt einen `SharedString` an, das
//!   Satzergebnis selbst cached gpui.
//! * Das Dreieck der Sektionen und der Abspielkopf bauen je einen kleinen Pfad.
//! * Ein gescheiterter Audio Clip legt seine Beschriftung als `String` an (nur solange es ihn
//!   gibt), ladende Clips nutzen einen festen Text.
//! * [`TimelineInput`] hält das Projekt als `Arc`, ein Frame kopiert nur den Zeiger.

mod lanes;
mod takes;

pub use lanes::{LaneInput, LaneTip};

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use crate::assets::Icon;
use gpui::{
    App, BorderStyle, Bounds, ContentMask, Corners, Edges, FontWeight, Hsla, IntoElement,
    PathBuilder, Pixels, Point, SharedString, Styled, TextAlign, TextRun, TransformationMatrix,
    Window, canvas, fill, font, point, px, quad, size, transparent_black,
};
use rustdaw_model::{
    Clip, ClipContent, ClipId, Fades, Project, Rgb, TakeGroup, TempoCurve, TempoMap, Tick, TimeSig,
    Track, TrackId, TrackKind,
};

use super::arrange::ArrangePreview;
use super::edit::Preview;
use super::fade::{
    FadeEdge, HANDLE_SIZE as FADE_HANDLE, MIN_CLIP_W as FADE_MIN_W, curve_gain, handle_center,
};
use super::gain::{
    HANDLE_W, clip_gain_db, db_to_linear, format_gain, handle_rect, handle_y, scale_peak,
    scale_range,
};
use super::geometry::{
    Rect, clip_rect, row_top, rows_view_h_in, visible_clips, visible_columns, visible_rows,
    visible_sections,
};
use super::livetake::{LiveFeed, LiveRecording, live_rect};
use super::loading::{LOADING_LABEL, failed_label, load_bar};
use super::looprange::{LOOP_STRIP_H, LoopRange};
use super::markers::{FLAG_H, FLAG_PAD_X, Marker, flag_spans};
use super::peaks::{COLUMN_PX, DetailWindow, PeakCache, detail_window, zoom_level};
use super::rows::{ROW_SEPARATOR_H, RowHeights, RowLayout, group_end_rows, separator_height};
use super::scissors::Cut;
use super::sectionedit::section_fill;
use super::tempolane::{EMPTY_HINT, POINT_R, Scale as TempoScale, sig_strip_top};
use super::transients::TransientMap;
use super::viewport::{GridKind, Snap, Viewport};
use super::wave_cache::{WaveKey, WaveShape};
use crate::assets::FONT_FAMILY;
use crate::chords::ChordBlock;
use crate::design::{
    CHORD_LANE_H, CLIP_RADIUS, CLIP_SELECTED_BORDER, FONT_LABEL, FONT_RULER, FONT_SMALL, HEADER_H,
    MARKER_LANE_H, MARKER_LANE_TOP, NOTE_H, PLAYHEAD_TRI_H, PLAYHEAD_TRI_TOP, PLAYHEAD_TRI_W,
    PLAYHEAD_W, RULER_H, RULER_LABEL_CY, RULER_TICK_H, RULER_TICK_TOP, SECTION_H, SECTION_RADIUS,
    SECTION_TEXT_X, SECTION_TOP, SECTION_TRI_H, SECTION_TRI_W, SECTION_TRI_X, TEMPO_LANE_H,
    TEMPO_SIG_H,
};
use crate::song::clip_load::{ClipLoad, ClipLoads};
use crate::song::import::armed_audio_tracks;
use crate::song::take_rows::is_take_row;
use crate::song::wiring::{GAP_TRACK_ID, is_lane_row};
use crate::theme::{Color, Theme};
use crate::timeline::chordtrack::{KEY_FLAG_W, KEY_STRIP_H};

/// Abstand der Wellenform vom oberen und unteren Clip Rand in Pixel.
const WAVE_PAD: f32 = 5.0;
/// Abstand der Notenstriche vom oberen und unteren Clip Rand in Pixel.
const NOTE_PAD: f32 = 7.0;

/// Alles, was zum Zeichnen der Zeitleiste nötig ist.
#[derive(Clone)]
pub struct TimelineInput {
    /// Das Projekt, nur lesend. Der `Arc` macht den Klon pro Frame billig.
    pub project: Arc<Project>,
    /// Sichtbarer Ausschnitt. Die Breite setzt der Zeichner aus der echten Breite.
    pub viewport: Viewport,
    /// Farben.
    pub theme: Theme,
    /// Position des Abspielkopfs.
    pub playhead: Tick,
    /// Gewählte Clips.
    pub selected: Vec<ClipId>,
    /// Senkrechte Scroll Position der Zeilen in Pixel.
    pub scroll_y: f32,
    /// Leere Zeilen hinter der letzten Spur, nur mit Trennlinie (Gegenstück zu Zeilen der
    /// Spurliste ohne Spur).
    pub extra_rows: usize,
    /// Höhen der Spurzeilen (eingeklappte Spuren sind niedriger).
    pub rows: Arc<RowLayout>,
    /// Snap Raster, bestimmt die feinen Rasterlinien.
    pub snap: Snap,
    /// Höhe des Kopfbereichs über den Zeilen, siehe `super::arrange::header_h`.
    pub header_h: f32,
    /// Höhe der leeren Master Spur am Ende des Kopfbereichs, 0 wenn aus.
    pub master_lane_h: f32,
    /// Sektionen während des Ziehens, sonst die des Projekts.
    pub arrange: Option<ArrangePreview>,
    /// Vorschauen der gezogenen Clips (einer, bei einer Gruppe alle gewählten). Ein Clip steht
    /// dann an seinem Ziel statt am alten Platz (bei einer Kopie bleibt auch das Original stehen).
    pub previews: Vec<Preview>,
    /// Rahmen der Rahmenauswahl, lokal zur Zeitleiste.
    pub marquee: Option<Rect>,
    /// Clips, die der laufende Radierzug berührt hat, sie werden rot hervorgehoben.
    pub erasing: Vec<ClipId>,
    /// Schnittlinie der Schere unter dem Zeiger.
    pub cut: Option<Cut>,
    /// Clip unter dem Zeiger, er zeigt seinen Gain Griff.
    pub hover: Option<ClipId>,
    /// Werte des laufenden Zugs am Gain Griff (Clip, dB), sie gelten statt der des Projekts.
    pub gain_preview: Vec<(ClipId, f32)>,
    /// Clip, an dessen Griff gerade gezogen wird, er zeigt den Wert als Beschriftung.
    pub gain_label: Option<ClipId>,
    /// Blenden des laufenden Zugs an einem Blendengriff (Clip, Blenden), sie gelten statt der
    /// des Projekts.
    pub fade_preview: Option<(ClipId, Fades)>,
    /// Schleifenbereich, auch bei ausgeschalteter Schleife (dann gedämpft).
    pub loop_range: Option<LoopRange>,
    /// Die Schleife ist eingeschaltet.
    pub looping: bool,
    /// Punch In und Out ist an: der Schleifenbereich wird zusätzlich als Punch Bereich gezeigt.
    pub punch: bool,
    /// Der wachsende Clip einer laufenden Aufnahme, er liegt auf jeder scharfen Audio Spur.
    pub live: LiveFeed,
    /// Marker, nach Tick sortiert.
    pub markers: Vec<Marker>,
    /// Ladezustand der Audio Quellen: ladende Clips liegen gedämpft mit Balken, gescheiterte
    /// rot gerahmt. Der `Arc` macht den Klon pro Frame billig.
    pub loads: Arc<ClipLoads>,
    /// Stelle der Ladeanimation zwischen 0 und 1, siehe [`load_phase`](super::loading::load_phase).
    pub load_phase: f32,
    /// Einsätze der Clips auf der Zeitleiste, wenn die Anzeige an ist.
    pub transients: Option<Arc<TransientMap>>,
    /// Eingefrorene Spuren (ADR 0043): ihre Clips liegen eisblau getönt.
    pub frozen: Arc<HashSet<TrackId>>,
    /// Die Akkord Spur, wenn sie an ist.
    pub chords: Option<ChordLaneInput>,
    /// Die Tempo Spur, wenn sie an ist.
    pub tempo: Option<TempoLaneInput>,
    /// Zustand der Automation Zeilen: Auswahl, Vorschau beim Ziehen, Wert unter dem Zeiger.
    pub lanes: LaneInput,
    /// Das Comp während eines Zugs in einer Take Zeile, es gilt statt dem der Gruppe.
    pub comp_preview: Option<Arc<TakeGroup>>,
}

/// Was die Tempo Spur zum Zeichnen braucht.
#[derive(Clone)]
pub struct TempoLaneInput {
    /// Die Tempo Karte, bei einem Zug die Vorschau.
    pub map: TempoMap,
    /// Maßstab der Tempo Linie.
    pub scale: TempoScale,
    /// Der Punkt, der gerade gezogen wird (sein aktueller Tick).
    pub active: Option<Tick>,
    /// Obere Kante der Spur im Kopfbereich.
    pub top: f32,
}

/// Was die Akkord Spur zum Zeichnen braucht.
#[derive(Clone)]
pub struct ChordLaneInput {
    /// Die erkannten Blöcke, nach Beginn sortiert.
    pub blocks: Arc<Vec<ChordBlock>>,
    /// Name der Bezugsspur, `None` ohne Audio Spur.
    pub reference: Option<String>,
    /// Der Block unter dem Zeiger.
    pub hover: Option<usize>,
    /// Die Akkorde des Projekts, beim Zug die Vorschau.
    pub events: Vec<ChordDraw>,
    /// Die Tonart Wechsel des Projekts mit Namen.
    pub keys: Vec<(Tick, String)>,
}

/// Ein Akkord des Projekts zum Zeichnen.
#[derive(Clone)]
pub struct ChordDraw {
    /// Beginn.
    pub start: Tick,
    /// Ende, exklusiv.
    pub end: Tick,
    /// Name, `None` ist "kein Akkord".
    pub label: Option<String>,
    /// Gewählt.
    pub selected: bool,
}

/// Was beim Zeichnen eines Audio Clips zum Gain gehört.
#[derive(Clone, Copy)]
struct GainView {
    db: f32,
    handle: bool,
    label: bool,
    /// Blenden des Clips (oder des laufenden Zugs).
    fades: Fades,
    /// Die Blendengriffe zeigen sich, wie der Gain Griff.
    fade_handles: bool,
}

/// Der Gain Zustand für `clip`, `None` bei MIDI. Der Griff zeigt sich bei gewähltem Clip, unter
/// dem Zeiger und während des Ziehens.
fn gain_view(input: &TimelineInput, clip: &Clip, selected: bool) -> Option<GainView> {
    let own = clip_gain_db(clip)?;
    let preview = input
        .gain_preview
        .iter()
        .find(|(id, _)| *id == clip.id)
        .map(|(_, db)| *db);
    let fade = input.fade_preview.filter(|(id, _)| *id == clip.id);
    let shown = selected || input.hover == Some(clip.id);
    Some(GainView {
        db: preview.unwrap_or(own),
        handle: selected || preview.is_some() || input.hover == Some(clip.id),
        label: input.gain_label == Some(clip.id),
        fades: fade.map_or_else(|| clip.fades().unwrap_or_default(), |(_, f)| f),
        fade_handles: shown || fade.is_some(),
    })
}

/// Taktart am linken Rand des Ausschnitts, sie bestimmt das Raster. Taktart Wechsel im
/// sichtbaren Bereich zeigt das Raster nicht (der Viewport rechnet mit einer Taktart).
pub fn meter_at_left(project: &Project, viewport: &Viewport) -> TimeSig {
    let map = &project.tempo_map;
    let left = Tick(viewport.scroll_ticks().max(0.0) as u64);
    map.time_sig_at_bar(map.tick_to_barbeat(left).bar)
}

/// Das Element der Zeitleiste. `bounds_out` bekommt die Fläche des Elements im Fenster, damit
/// die Ansicht Mausposition und Breite umrechnen kann.
pub fn timeline_canvas(
    input: TimelineInput,
    peaks: Rc<RefCell<PeakCache>>,
    bounds_out: Rc<Cell<Bounds<Pixels>>>,
) -> impl IntoElement {
    canvas(
        move |bounds, _window, _cx| bounds_out.set(bounds),
        move |bounds, (), window, cx| paint_timeline(&input, &peaks, bounds, window, cx),
    )
    .size_full()
}

fn hsla(c: Color) -> Hsla {
    Hsla::from(c)
}

fn rgb(c: Rgb) -> Color {
    Color {
        r: c.0,
        g: c.1,
        b: c.2,
    }
}

/// Rechtecke in lokalen Pixeln auf das Fenster umrechnen.
#[derive(Clone, Copy)]
struct Frame {
    origin: Point<Pixels>,
    width: f32,
    height: f32,
}

impl Frame {
    fn bounds(&self, r: Rect) -> Bounds<Pixels> {
        Bounds::new(
            point(self.origin.x + px(r.x), self.origin.y + px(r.y)),
            size(px(r.w), px(r.h)),
        )
    }

    fn pt(&self, x: f32, y: f32) -> Point<Pixels> {
        point(self.origin.x + px(x), self.origin.y + px(y))
    }
}

/// Zeichnet die ganze Zeitleiste in `bounds`.
fn paint_timeline(
    input: &TimelineInput,
    peaks: &RefCell<PeakCache>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let frame = Frame {
        origin: bounds.origin,
        width: bounds.size.width.as_f32(),
        height: bounds.size.height.as_f32(),
    };
    let mut viewport = input.viewport;
    viewport.set_width_px(f64::from(frame.width));
    let t = &input.theme;

    window.paint_quad(fill(bounds, hsla(t.background)));

    let rows_bounds = frame.bounds(Rect::new(
        0.0,
        input.header_h,
        frame.width,
        rows_view_h_in(frame.height, input.header_h),
    ));
    window.with_content_mask(
        Some(ContentMask {
            bounds: rows_bounds,
        }),
        |window| {
            paint_rows(input, &viewport, peaks, &frame, window, cx);
            paint_loop_shade(input, &viewport, &frame, window);
            paint_tool_overlays(input, &frame, window);
        },
    );
    paint_header(input, &viewport, &frame, window, cx);
    paint_playhead(input, &viewport, &frame, window);
}

fn paint_rows(
    input: &TimelineInput,
    viewport: &Viewport,
    peaks: &RefCell<PeakCache>,
    frame: &Frame,
    window: &mut Window,
    cx: &mut App,
) {
    let t = &input.theme;
    let project = &*input.project;
    let rows_h = rows_view_h_in(frame.height, input.header_h);
    let header_h = input.header_h;

    // Raster über die ganze Höhe, auch unterhalb der letzten Spur.
    let meter = meter_at_left(project, viewport);
    for line in viewport.grid_lines(meter, input.snap) {
        let color = match line.kind {
            GridKind::Bar => t.grid_bar,
            GridKind::Beat | GridKind::Subdivision => t.grid_beat,
        };
        let x = (line.x as f32).round();
        window.paint_quad(fill(
            frame.bounds(Rect::new(x, header_h, 1.0, rows_h)),
            hsla(color),
        ));
    }

    let ghosts: Vec<(Preview, Clip)> = input
        .previews
        .iter()
        .filter_map(|pv| preview_clip(project, *pv))
        .collect();
    let count = project.tracks.len() + input.extra_rows;
    let rows = &*input.rows;
    // "+ Spur" ist die Platzhalter Zeile, die die Gruppen trennt. Automation Zeilen sind auch
    // Platzhalter, deshalb zählt ihre Lage und nicht die Art der Spuren.
    let normal = project
        .tracks
        .iter()
        .position(|t| t.id == GAP_TRACK_ID)
        .unwrap_or_else(|| {
            project
                .tracks
                .iter()
                .filter(|t| t.kind != TrackKind::Bus)
                .count()
        });
    let group_ends = group_end_rows(normal, project.tracks.len());
    let range = visible_rows(count, rows, input.scroll_y, rows_h);
    // Der Grund eines gescheiterten Clips unter dem Zeiger, zuletzt gezeichnet, damit kein
    // späterer Clip ihn verdeckt.
    let mut tooltip = None;
    let armed = if input.live.is_active() {
        armed_audio_tracks(project)
    } else {
        Vec::new()
    };
    for index in range {
        let top = header_h + row_top(index, rows, input.scroll_y);
        let row_h = rows.height(index);
        // Trennlinie am unteren Rand der Zeile, auch bei leeren Zeilen hinter den Spuren. Am
        // Ende einer Gruppe ist sie dicker und stärker, wie in der Spurliste.
        let sep_h = separator_height(index, group_ends);
        let color = if sep_h > ROW_SEPARATOR_H {
            t.border_strong
        } else {
            t.row_separator
        };
        window.paint_quad(fill(
            frame.bounds(Rect::new(0.0, top + row_h - sep_h, frame.width, sep_h)),
            hsla(color),
        ));
        let Some(track) = project.tracks.get(index) else {
            continue;
        };
        // Take Zeilen sind Platzhalter Spuren ohne Clips, sie tragen ihre Gruppe.
        if is_take_row(track.id) {
            takes::paint_take_row(
                track,
                (top, row_h),
                input,
                viewport,
                peaks,
                frame,
                window,
                cx,
            );
            continue;
        }
        // Automation Zeilen sind Platzhalter Spuren ohne Clips, sie tragen ihre Lane.
        if is_lane_row(track.id) {
            lanes::paint_lane_row(
                project,
                track,
                (top, row_h),
                input,
                viewport,
                frame,
                window,
                cx,
            );
            continue;
        }
        for clip in visible_clips(track, viewport) {
            // Ein gezogener Clip wird nur an seinem Ziel gezeichnet.
            if input
                .previews
                .iter()
                .any(|pv| !pv.copy && pv.clip == clip.id)
            {
                continue;
            }
            let rect = clip_rect(clip, viewport, top, row_h);
            if rect.w < 1.0 {
                continue;
            }
            let selected = input.selected.contains(&clip.id);
            let gain = gain_view(input, clip, selected);
            paint_clip(
                clip, track, rect, selected, gain, viewport, peaks, t, frame, window, cx,
            );
            if input.erasing.contains(&clip.id) {
                paint_erasing(rect, t, frame, window);
            }
            if let Some(map) = &input.transients {
                paint_transients(map.clip(clip.id), rect, viewport, t, frame, window);
            }
            tooltip = paint_load_state(input, clip, rect, frame, window, cx).or(tooltip);
            if input.frozen.contains(&track.id) {
                paint_frozen(rect, t, frame, window, cx);
            }
        }
        if let Some(live) = input.live.on_track(track.id, armed.contains(&track.id)) {
            paint_live_clip(&live, project, viewport, (top, row_h), t, frame, window, cx);
        }
        // Die Vorschau liegt als oberster Clip auf ihrer Zielspur.
        for (_, clip) in ghosts.iter().filter(|(pv, _)| pv.track == track.id) {
            let rect = clip_rect(clip, viewport, top, row_h);
            if rect.w >= 1.0 {
                let gain = gain_view(input, clip, true);
                paint_clip(
                    clip, track, rect, true, gain, viewport, peaks, t, frame, window, cx,
                );
                tooltip = paint_load_state(input, clip, rect, frame, window, cx).or(tooltip);
            }
        }
    }
    if let Some((text, at)) = tooltip {
        paint_tooltip(&text, t, at, window, cx);
    }
}

/// Beschriftung des wachsenden Clips.
const LIVE_LABEL: &str = "Aufnahme…";
/// Deckkraft des Teils der Aufnahme außerhalb des Punch Bereichs.
const LIVE_FAINT: f32 = 0.35;
/// Breite einer Spalte der Live Wellenform in Pixel.
const LIVE_COLUMN_PX: f32 = 2.0;

/// Zeichnet den wachsenden Clip einer laufenden Aufnahme auf eine Zeile: Fläche und Rand in der
/// Farbe der Aufnahme, die Wellenform aus den Spitzen, die bisher ankamen, und die Beschriftung.
/// Mit Punch ist alles blass, nur der Teil im Bereich (er bleibt nach dem Stopp) kräftig.
#[allow(clippy::too_many_arguments)]
fn paint_live_clip(
    live: &LiveRecording,
    project: &Project,
    viewport: &Viewport,
    (top, row_h): (f32, f32),
    t: &Theme,
    frame: &Frame,
    window: &mut Window,
    cx: &mut App,
) {
    let span = live.span(project);
    let rect = live_rect(span, viewport, top, row_h);
    if rect.w < 1.0 || rect.x > frame.width || rect.x + rect.w < 0.0 {
        return;
    }
    let color = t.rec;
    let punch_part = live.punch_part(project);
    let strong = |r: Rect| (r, 1.0);
    // Teile mit Deckkraft: mit Punch erst alles blass, dann der Punch Teil kräftig.
    let mut parts = vec![(
        rect,
        if live.punch.is_some() {
            LIVE_FAINT
        } else {
            1.0
        },
    )];
    if let Some(part) = punch_part {
        parts.push(strong(live_rect(part, viewport, top, row_h)));
    }
    let columns = live.columns(
        project,
        viewport,
        (rect.x.max(0.0), (rect.x + rect.w).min(frame.width)),
        LIVE_COLUMN_PX,
    );
    let cy = rect.y + rect.h / 2.0;
    let amp = (rect.h / 2.0 - WAVE_PAD).max(1.0);
    for (part, alpha) in parts {
        let bounds = frame.bounds(part);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.paint_quad(quad(
                frame.bounds(rect),
                Corners::all(px(CLIP_RADIUS)),
                hsla(t.clip_fill(color)).opacity(alpha),
                Edges::all(px(1.0)),
                hsla(t.clip_border(color)).opacity(alpha),
                BorderStyle::Solid,
            ));
            paint_live_columns(&columns, cy, amp, hsla(color).opacity(alpha), frame, window);
            paint_text(
                &SharedString::from(LIVE_LABEL),
                FONT_LABEL,
                FontWeight::MEDIUM,
                hsla(t.text).opacity(alpha),
                frame.pt(rect.x + 8.0, rect.y + 10.0),
                window,
                cx,
            );
        });
    }
}

/// Füllt die Spalten der Live Wellenform als Polygon, jede mindestens ein Pixel dick.
fn paint_live_columns(
    columns: &[(f32, f32, f32)],
    cy: f32,
    amp: f32,
    color: Hsla,
    frame: &Frame,
    window: &mut Window,
) {
    if columns.len() < 2 {
        return;
    }
    let edges: Vec<(f32, f32, f32)> = columns
        .iter()
        .map(|&(x, lo, hi)| {
            let (top, bottom) = (cy - hi.min(1.0) * amp, cy - lo.max(-1.0) * amp);
            let mid = (top + bottom) / 2.0;
            let half = ((bottom - top) / 2.0).max(0.5);
            (x + LIVE_COLUMN_PX / 2.0, mid - half, mid + half)
        })
        .collect();
    let mut path = PathBuilder::fill();
    path.move_to(frame.pt(edges[0].0, edges[0].1));
    for e in edges.iter().skip(1) {
        path.line_to(frame.pt(e.0, e.1));
    }
    for e in edges.iter().rev() {
        path.line_to(frame.pt(e.0, e.2));
    }
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// Der gezogene Clip mit den Werten der Vorschau, `None` wenn es ihn nicht mehr gibt.
fn preview_clip(project: &Project, pv: Preview) -> Option<(Preview, Clip)> {
    let origin = project
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .find(|c| c.id == pv.clip)?;
    Some((
        pv,
        Clip {
            start: pv.start,
            length: pv.length,
            offset: pv.offset,
            ..origin.clone()
        },
    ))
}

#[allow(clippy::too_many_arguments)]
fn paint_clip(
    clip: &Clip,
    track: &Track,
    rect: Rect,
    selected: bool,
    gain: Option<GainView>,
    viewport: &Viewport,
    peaks: &RefCell<PeakCache>,
    t: &Theme,
    frame: &Frame,
    window: &mut Window,
    cx: &mut App,
) {
    let color = rgb(clip.color.unwrap_or(track.color));
    let bounds = frame.bounds(rect);
    window.paint_quad(quad(
        bounds,
        Corners::all(px(CLIP_RADIUS)),
        hsla(t.clip_fill(color)),
        Edges::all(px(1.0)),
        hsla(t.clip_border(color)),
        BorderStyle::Solid,
    ));

    let mask = ContentMask { bounds };
    window.with_content_mask(Some(mask), |window| match &clip.content {
        ClipContent::Audio { .. } => {
            let mut cache = peaks.borrow_mut();
            let linear = gain.map_or(1.0, |g| db_to_linear(g.db));
            let view_w = viewport.width_px() as f32;
            let Some(grid) = detail_window(rect.x, rect.w, view_w) else {
                return;
            };
            // Fertige Form wiederverwenden: im Stillstand und bei laufender Wiedergabe ohne
            // Scrollen ändert sich nichts, dann sparen wir Spalten holen und Pfad bauen.
            let level = zoom_level(viewport.px_per_tick());
            let origin = (frame.origin.x.as_f32(), frame.origin.y.as_f32());
            let key = WaveKey::new(clip, rect, origin, view_w, level, linear);
            let shape = if let Some(shape) = cache.waves.get(&key) {
                shape
            } else {
                // Mit Feindaten (importierte Datei) zeichnet der Clip echte Min/Max Spalten nur
                // für den sichtbaren Ausschnitt, bei jedem Zoom. Sonst bleibt die grobe Hüllkurve.
                let mut ranges = Vec::new();
                let built = if cache.detail(clip, &grid, &mut ranges) {
                    range_shape(&ranges, &grid, rect, linear, frame)
                } else {
                    let columns = cache.get(clip, viewport.px_per_tick());
                    coarse_shape(columns, rect, linear, view_w, frame)
                };
                let built = Rc::new(built);
                cache.waves.insert(key, built.clone());
                built
            };
            drop(cache);
            paint_shape(&shape, color, t, window);
        }
        ClipContent::Midi { notes } => {
            paint_notes(notes, rect, color, viewport, frame, window);
        }
    });

    if let Some(g) = gain {
        window.with_content_mask(Some(mask), |window| {
            paint_fades(rect, g, viewport.px_per_tick(), t, frame, window);
        });
    }
    if selected {
        window.paint_quad(quad(
            bounds,
            Corners::all(px(CLIP_RADIUS + 1.0)),
            transparent_black(),
            Edges::all(px(CLIP_SELECTED_BORDER)),
            hsla(t.accent),
            BorderStyle::Solid,
        ));
    }
    if let Some(gain) = gain.filter(|g| g.handle) {
        window.with_content_mask(Some(mask), |window| {
            paint_gain_handle(rect, gain, t, frame, window, cx);
        });
    }
}

/// Deckkraft der Hervorhebung eines Clips, den der Radierer berührt hat.
const ERASING_ALPHA: f32 = 0.45;

/// Legt über einen vom Radierer berührten Clip eine rote Fläche mit Rand.
fn paint_erasing(rect: Rect, t: &Theme, frame: &Frame, window: &mut Window) {
    let red = hsla(t.rec);
    window.paint_quad(quad(
        frame.bounds(rect),
        Corners::all(px(CLIP_RADIUS)),
        red.opacity(ERASING_ALPHA),
        Edges::all(px(1.0)),
        red,
        BorderStyle::Solid,
    ));
}

/// Breite einer Transienten Marke in Pixel.
const TRANSIENT_W: f32 = 1.0;
/// Deckkraft der Transienten Marken.
const TRANSIENT_ALPHA: f32 = 0.8;

/// Zeichnet dünne senkrechte Marken an den Einsätzen `ticks` über die Höhe des Clips `rect`.
fn paint_transients(
    ticks: &[Tick],
    rect: Rect,
    viewport: &Viewport,
    t: &Theme,
    frame: &Frame,
    window: &mut Window,
) {
    let mut color = hsla(t.accent);
    color.a = TRANSIENT_ALPHA;
    let mask = ContentMask {
        bounds: frame.bounds(rect),
    };
    window.with_content_mask(Some(mask), |window| {
        for tick in ticks {
            let x = (viewport.tick_to_x(*tick) as f32).round();
            if x + TRANSIENT_W < rect.x || x > rect.right() || x > frame.width {
                continue;
            }
            window.paint_quad(fill(
                frame.bounds(Rect::new(x, rect.y + 1.0, TRANSIENT_W, rect.h - 2.0)),
                color,
            ));
        }
    });
}

/// Deckkraft der Abdeckung über einem ladenden Clip.
const LOADING_SHADE_ALPHA: f32 = 0.55;
/// Deckkraft der roten Tönung eines gescheiterten Clips.
const FAILED_TINT_ALPHA: f32 = 0.18;
/// Abstand der Beschriftung vom linken und oberen Clip Rand in Pixel.
const LOAD_LABEL_PAD: f32 = 6.0;

/// Ladeanzeige über einem Audio Clip, dessen Quelle noch lädt oder gescheitert ist (siehe
/// [`super::loading`]). Bereite Clips und MIDI Clips bleiben unberührt. Gibt für einen
/// gescheiterten Clip unter dem Zeiger den Text und die Stelle des Tooltips zurück.
fn paint_load_state(
    input: &TimelineInput,
    clip: &Clip,
    rect: Rect,
    frame: &Frame,
    window: &mut Window,
    cx: &mut App,
) -> Option<(SharedString, Point<Pixels>)> {
    let ClipContent::Audio { asset, .. } = clip.content else {
        return None;
    };
    let state = input.loads.state(asset)?;
    let t = &input.theme;
    let bounds = frame.bounds(rect);
    let label_at = frame.pt(
        rect.x + LOAD_LABEL_PAD,
        rect.y + LOAD_LABEL_PAD + FONT_LABEL / 2.0,
    );
    match state {
        ClipLoad::Loading => {
            window.paint_quad(quad(
                bounds,
                Corners::all(px(CLIP_RADIUS)),
                hsla(t.background).opacity(LOADING_SHADE_ALPHA),
                Edges::default(),
                transparent_black(),
                BorderStyle::Solid,
            ));
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                paint_text(
                    &SharedString::new_static(LOADING_LABEL),
                    FONT_LABEL,
                    FontWeight::MEDIUM,
                    hsla(t.text),
                    label_at,
                    window,
                    cx,
                );
                if let Some((bar, segment)) = load_bar(rect, input.load_phase) {
                    window.paint_quad(fill(frame.bounds(bar), hsla(t.border)));
                    window.paint_quad(fill(frame.bounds(segment), hsla(t.accent)));
                }
            });
        }
        ClipLoad::Failed(reason) => {
            window.paint_quad(quad(
                bounds,
                Corners::all(px(CLIP_RADIUS)),
                hsla(t.rec).opacity(FAILED_TINT_ALPHA),
                Edges::all(px(CLIP_SELECTED_BORDER)),
                hsla(t.rec),
                BorderStyle::Solid,
            ));
            // Unter dem Zeiger steht der Grund dabei, wie ein Tooltip, auch über den Clip hinaus.
            let hovered = input.hover == Some(clip.id);
            let text = SharedString::from(failed_label(reason, hovered));
            if hovered {
                return Some((text, label_at));
            }
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                paint_text(
                    &text,
                    FONT_LABEL,
                    FontWeight::MEDIUM,
                    hsla(t.rec),
                    label_at,
                    window,
                    cx,
                );
            });
        }
    }
    None
}

/// Deckkraft der Tönung über dem Clip einer eingefrorenen Spur.
const FROZEN_TINT_ALPHA: f32 = 0.16;

/// Tönung und Schneeflocke über einem Clip einer eingefrorenen Spur (ADR 0043).
fn paint_frozen(rect: Rect, t: &Theme, frame: &Frame, window: &mut Window, cx: &mut App) {
    let bounds = frame.bounds(rect);
    window.paint_quad(quad(
        bounds,
        Corners::all(px(CLIP_RADIUS)),
        hsla(t.accent).opacity(FROZEN_TINT_ALPHA),
        Edges::default(),
        transparent_black(),
        BorderStyle::Solid,
    ));
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        let mark = Bounds::new(
            frame.pt(
                rect.right() - LOAD_LABEL_PAD - FONT_LABEL,
                rect.y + LOAD_LABEL_PAD,
            ),
            size(px(FONT_LABEL), px(FONT_LABEL)),
        );
        // Ohne die Flocke bleibt die Tönung als Zeichen.
        let _ = window.paint_svg(
            mark,
            Icon::Snowflake.path().into(),
            None,
            TransformationMatrix::unit(),
            hsla(t.accent),
            cx,
        );
    });
}

/// Innenabstand des Tooltips in Pixel.
const TOOLTIP_PAD: f32 = 4.0;

/// Text auf einer Fläche mit Rahmen, `origin.y` ist die senkrechte Mitte der Zeile.
fn paint_tooltip(
    text: &SharedString,
    t: &Theme,
    origin: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    paint_tooltip_with(text, t, t.rec, origin, window, cx);
}

/// Wie [`paint_tooltip`] mit der Farbe des Rahmens nach Wahl.
fn paint_tooltip_with(
    text: &SharedString,
    t: &Theme,
    border: Color,
    origin: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let run = text_run(text.len(), FontWeight::MEDIUM, hsla(t.text));
    let line = window
        .text_system()
        .shape_line(text.clone(), px(FONT_LABEL), &[run], None);
    let line_h = px(FONT_LABEL * 1.3);
    let top = point(origin.x, origin.y - line_h / 2.0);
    let pad = px(TOOLTIP_PAD);
    let back = Bounds::new(
        point(top.x - pad, top.y - pad / 2.0),
        size(line.width + pad * 2.0, line_h + pad),
    );
    window.paint_quad(quad(
        back,
        Corners::all(px(CLIP_RADIUS)),
        hsla(t.panel),
        Edges::all(px(1.0)),
        hsla(border),
        BorderStyle::Solid,
    ));
    // Ein Fehler beim Zeichnen eines Textes ist nicht zu beheben, die Zeitleiste bleibt
    // benutzbar.
    let _ = line.paint(top, line_h, TextAlign::Left, None, window, cx);
}

/// Stützstellen je Blende für die gezeichnete Kurve.
const FADE_SEGMENTS: usize = 24;

/// Zeichnet Ein und Ausblendung eines Audio Clips: die abgedunkelte Fläche über der Kurve, die
/// Kurve als Linie und, wenn gewünscht, die Griffe an den oberen Ecken.
fn paint_fades(
    rect: Rect,
    gain: GainView,
    px_per_tick: f64,
    t: &Theme,
    frame: &Frame,
    window: &mut Window,
) {
    let f = gain.fades;
    for edge in [FadeEdge::In, FadeEdge::Out] {
        let ticks = if edge == FadeEdge::In {
            f.fade_in
        } else {
            f.fade_out
        };
        let w = ((ticks.0 as f64 * px_per_tick) as f32).clamp(0.0, rect.w);
        if w >= 1.0 {
            let x0 = if edge == FadeEdge::In {
                rect.x
            } else {
                rect.right() - w
            };
            // Punkte der Kurve von links nach rechts: Höhe nach Gain.
            let point_at = |i: usize| {
                let u = i as f32 / FADE_SEGMENTS as f32;
                let g = if edge == FadeEdge::In {
                    curve_gain(f.curve, u)
                } else {
                    curve_gain(f.curve, 1.0 - u)
                };
                (x0 + u * w, rect.bottom() - g * rect.h)
            };
            let mut shade = PathBuilder::fill();
            let corner_y = rect.y;
            shade.move_to(frame.pt(x0, corner_y));
            for i in 0..=FADE_SEGMENTS {
                let (x, y) = point_at(i);
                shade.line_to(frame.pt(x, y));
            }
            shade.line_to(frame.pt(x0 + w, corner_y));
            shade.close();
            if let Ok(path) = shade.build() {
                let mut c = hsla(t.background);
                c.a = 0.45;
                window.paint_path(path, c);
            }
            let mut line = PathBuilder::stroke(px(1.5));
            let (x, y) = point_at(0);
            line.move_to(frame.pt(x, y));
            for i in 1..=FADE_SEGMENTS {
                let (x, y) = point_at(i);
                line.line_to(frame.pt(x, y));
            }
            if let Ok(path) = line.build() {
                let mut c = hsla(t.text);
                c.a = 0.85;
                window.paint_path(path, c);
            }
        }
        if gain.fade_handles && rect.w >= FADE_MIN_W {
            let (cx, _) = handle_center(rect, f, px_per_tick, edge);
            let half = FADE_HANDLE / 2.0 - 1.0;
            let x = (cx - half).clamp(rect.x, rect.right() - 2.0 * half);
            let mut c = hsla(t.text);
            c.a = 0.9;
            window.paint_quad(quad(
                frame.bounds(Rect::new(x, rect.y + 1.0, 2.0 * half, 2.0 * half)),
                Corners::all(px(1.5)),
                c,
                Edges::all(px(0.0)),
                transparent_black(),
                BorderStyle::Solid,
            ));
        }
    }
}

/// Der Gain Griff: eine kurze Linie in der Clip Mitte, auf ihrer Höhe eine blasse Linie über
/// die ganze Breite, beim Ziehen der Wert daneben.
fn paint_gain_handle(
    rect: Rect,
    gain: GainView,
    t: &Theme,
    frame: &Frame,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(grip) = handle_rect(rect, gain.db) else {
        return;
    };
    let cy = handle_y(rect, gain.db);
    let mut faint = hsla(t.text);
    faint.a = 0.22;
    window.paint_quad(fill(
        frame.bounds(Rect::new(rect.x, cy - 0.5, rect.w, 1.0)),
        faint,
    ));
    let mut pill = hsla(t.text);
    pill.a = 0.95;
    window.paint_quad(quad(
        frame.bounds(Rect::new(grip.x, cy - 1.5, HANDLE_W, 3.0)),
        Corners::all(px(1.5)),
        pill,
        Edges::all(px(0.0)),
        transparent_black(),
        BorderStyle::Solid,
    ));
    if gain.label {
        let text = SharedString::from(format_gain(gain.db));
        let w = text.len() as f32 * FONT_LABEL * 0.62 + 10.0;
        let h = FONT_LABEL + 8.0;
        let x = (grip.right() + 6.0)
            .min(rect.right() - w - 2.0)
            .max(rect.x + 2.0);
        let y = (cy - h / 2.0).clamp(rect.y + 1.0, (rect.bottom() - h - 1.0).max(rect.y + 1.0));
        window.paint_quad(quad(
            frame.bounds(Rect::new(x, y, w, h)),
            Corners::all(px(3.0)),
            hsla(t.panel),
            Edges::all(px(1.0)),
            hsla(t.border_strong),
            BorderStyle::Solid,
        ));
        paint_text(
            &text,
            FONT_LABEL,
            FontWeight::MEDIUM,
            hsla(t.text),
            frame.pt(x + 5.0, y + h / 2.0),
            window,
            cx,
        );
    }
}

/// Baut den echten Verlauf aus Minimum und Maximum je Spalte als Polygon. Die Spalten liegen
/// auf dem Raster von `grid`, der Clip Gain skaliert beide Ränder.
fn range_shape(
    ranges: &[(f32, f32)],
    grid: &DetailWindow,
    rect: Rect,
    linear: f32,
    frame: &Frame,
) -> WaveShape {
    if ranges.len() < 2 {
        return WaveShape::new(None, Vec::new(), 0);
    }
    let cy = rect.y + rect.h / 2.0;
    let amp = (rect.h / 2.0 - WAVE_PAD).max(1.0);
    let x_of = |i: usize| grid.x + (i as f32 + 0.5) * COLUMN_PX;
    // Oberer und unterer Rand je Spalte, mindestens ein Pixel dick, damit Stille sichtbar bleibt.
    let edges: Vec<(f32, f32, bool)> = ranges
        .iter()
        .map(|&r| {
            let ((lo, hi), clipped) = scale_range(r, linear);
            let (top, bottom) = (cy - hi * amp, cy - lo * amp);
            let mid = (top + bottom) / 2.0;
            let half = ((bottom - top) / 2.0).max(0.5);
            (mid - half, mid + half, clipped)
        })
        .collect();
    let mut path = PathBuilder::fill();
    path.move_to(frame.pt(x_of(0), edges[0].0));
    for (i, e) in edges.iter().enumerate().skip(1) {
        path.line_to(frame.pt(x_of(i), e.0));
    }
    for (i, e) in edges.iter().enumerate().rev() {
        path.line_to(frame.pt(x_of(i), e.1));
    }
    path.close();
    let mut marks = Vec::new();
    if linear > 1.0 {
        for (i, _) in edges.iter().enumerate().filter(|(_, e)| e.2) {
            let x = x_of(i) - COLUMN_PX / 2.0;
            for y in [cy - amp, cy + amp - 2.0] {
                marks.push(frame.bounds(Rect::new(x, y, COLUMN_PX, 2.0)));
            }
        }
    }
    WaveShape::new(path.build().ok(), marks, edges.len() * 2)
}

/// Baut die Hüllkurve der Spitzenwerte als gespiegeltes Polygon.
fn coarse_shape(peaks: &[f32], rect: Rect, linear: f32, view_w: f32, frame: &Frame) -> WaveShape {
    let range = visible_columns(rect.x, rect.w, peaks.len(), 0.0, view_w);
    let Some(visible) = peaks.get(range.clone()).filter(|v| v.len() >= 2) else {
        return WaveShape::new(None, Vec::new(), 0);
    };
    let col_w = rect.w / peaks.len() as f32;
    let cy = rect.y + rect.h / 2.0;
    let amp = (rect.h / 2.0 - WAVE_PAD).max(1.0);
    let x_of = |i: usize| rect.x + (i as f32 + 0.5) * col_w;
    // Die Hüllkurve wächst mit dem Clip Gain und stößt am Clip Rand an.
    let half = |p: f32| (scale_peak(p, linear).0 * amp).max(0.5);

    let mut path = PathBuilder::fill();
    let first = range.start;
    path.move_to(frame.pt(x_of(first), cy - half(visible[0])));
    for (k, p) in visible.iter().enumerate().skip(1) {
        path.line_to(frame.pt(x_of(first + k), cy - half(*p)));
    }
    for (k, p) in visible.iter().enumerate().rev() {
        path.line_to(frame.pt(x_of(first + k), cy + half(*p)));
    }
    path.close();
    // Wo die Spitze über Vollaussteuerung läge, markiert ein blasser roter Strich den Rand.
    let mut marks = Vec::new();
    if linear > 1.0 {
        for (k, p) in visible.iter().enumerate() {
            if !scale_peak(*p, linear).1 {
                continue;
            }
            let x = x_of(first + k) - col_w.max(1.0) / 2.0;
            for y in [cy - amp, cy + amp - 2.0] {
                marks.push(frame.bounds(Rect::new(x, y, col_w.max(1.0), 2.0)));
            }
        }
    }
    WaveShape::new(path.build().ok(), marks, visible.len() * 2)
}

/// Zeichnet eine fertige Wellenform: das Polygon, dann die Marker der übersteuerten Spalten.
fn paint_shape(shape: &WaveShape, color: Color, t: &Theme, window: &mut Window) {
    if let Some(path) = &shape.path {
        window.paint_path(path.clone(), hsla(color));
    }
    if !shape.marks.is_empty() {
        let mut warn = hsla(t.meter_clip);
        warn.a = 0.7;
        for bounds in &shape.marks {
            window.paint_quad(fill(*bounds, warn));
        }
    }
}

/// Kurze waagrechte Striche je Note, Tonhöhe von oben nach unten.
fn paint_notes(
    notes: &[rustdaw_model::Note],
    rect: Rect,
    color: Color,
    viewport: &Viewport,
    frame: &Frame,
    window: &mut Window,
) {
    let (lo, hi) = notes.iter().fold((u8::MAX, u8::MIN), |(lo, hi), n| {
        (lo.min(n.pitch), hi.max(n.pitch))
    });
    if lo > hi {
        return;
    }
    let ppt = viewport.px_per_tick();
    let top = rect.y + NOTE_PAD;
    let span = (rect.h - 2.0 * NOTE_PAD - NOTE_H).max(0.0);
    let view_w = viewport.width_px() as f32;
    for n in notes {
        let x = rect.x + (n.start.0 as f64 * ppt) as f32;
        let w = ((n.length.0 as f64 * ppt) as f32).max(2.0);
        if x + w < 0.0 || x > view_w {
            continue;
        }
        let y = if hi == lo {
            top + span / 2.0
        } else {
            top + span * f32::from(hi - n.pitch) / f32::from(hi - lo)
        };
        window.paint_quad(quad(
            frame.bounds(Rect::new(x, y, w, NOTE_H)),
            Corners::all(px(NOTE_H / 2.0)),
            hsla(color),
            Edges::all(px(0.0)),
            transparent_black(),
            BorderStyle::Solid,
        ));
    }
}

fn paint_header(
    input: &TimelineInput,
    viewport: &Viewport,
    frame: &Frame,
    window: &mut Window,
    cx: &mut App,
) {
    let t = &input.theme;
    let project = &*input.project;
    let w = frame.width;

    // Lineal mit Taktstrichen und Taktzahlen.
    window.paint_quad(fill(
        frame.bounds(Rect::new(0.0, 0.0, w, RULER_H)),
        hsla(t.ruler),
    ));
    paint_loop_band(input, viewport, frame, window);
    paint_punch_band(input, viewport, frame, window);
    let meter = meter_at_left(project, viewport);
    for line in viewport
        .grid_lines(meter, input.snap)
        .filter(|l| l.kind == GridKind::Bar)
    {
        let x = (line.x as f32).round();
        window.paint_quad(fill(
            frame.bounds(Rect::new(x, RULER_TICK_TOP, 1.0, RULER_TICK_H)),
            hsla(t.border),
        ));
        if line.labeled {
            let label = SharedString::from(line.bar.to_string());
            paint_text(
                &label,
                FONT_RULER,
                FontWeight::NORMAL,
                hsla(t.text),
                frame.pt((x - 2.0).max(3.0), RULER_LABEL_CY),
                window,
                cx,
            );
        }
    }

    paint_markers(input, viewport, frame, window, cx);

    // Sektionsleiste. Die Lücken zwischen den Blöcken zeigen den Hintergrund.
    window.paint_quad(fill(
        frame.bounds(Rect::new(0.0, SECTION_TOP, w, SECTION_H)),
        hsla(t.background),
    ));
    let cy = SECTION_TOP + SECTION_H / 2.0;
    let sections = input
        .arrange
        .as_ref()
        .map_or(project.sections.as_slice(), |a| a.sections.as_slice());
    for (section, rect) in visible_sections(sections, viewport) {
        let bounds = frame.bounds(rect);
        window.paint_quad(quad(
            bounds,
            Corners::all(px(SECTION_RADIUS)),
            hsla(section_fill(t, section.color)),
            Edges::all(px(0.0)),
            transparent_black(),
            BorderStyle::Solid,
        ));
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let mut tri = PathBuilder::fill();
            let x = rect.x + SECTION_TRI_X;
            tri.add_polygon(
                &[
                    frame.pt(x, cy - SECTION_TRI_H / 2.0),
                    frame.pt(x + SECTION_TRI_W, cy),
                    frame.pt(x, cy + SECTION_TRI_H / 2.0),
                ],
                true,
            );
            if let Ok(tri) = tri.build() {
                window.paint_path(tri, hsla(t.text));
            }
            let name = SharedString::from(section.name.clone());
            paint_text(
                &name,
                FONT_LABEL,
                FontWeight::MEDIUM,
                hsla(t.text),
                frame.pt(rect.x + SECTION_TEXT_X, cy),
                window,
                cx,
            );
        });
    }

    if let Some(chords) = &input.chords {
        paint_chord_lane(chords, input, viewport, frame, window, cx);
    }
    if let Some(tempo) = &input.tempo {
        paint_tempo_lane(tempo, input, viewport, frame, window, cx);
    }
    if input.master_lane_h > 0.0 {
        // Leere Spur der Master Zeile: nur Fläche und Trennlinie, es liegen keine Clips darin.
        let top = input.header_h - input.master_lane_h;
        window.paint_quad(fill(
            frame.bounds(Rect::new(0.0, top, w, input.master_lane_h)),
            hsla(t.surface),
        ));
        window.paint_quad(fill(
            frame.bounds(Rect::new(0.0, input.header_h - 1.0, w, 1.0)),
            hsla(t.border),
        ));
    }
}

/// Die Tempo Spur: die Tempo Linie (waagrecht mit Sprung bei Step, schräg bei Linear), die Punkte
/// mit ihrer Zahl und unten der Streifen der Taktart Wechsel.
fn paint_tempo_lane(
    tempo: &TempoLaneInput,
    input: &TimelineInput,
    viewport: &Viewport,
    frame: &Frame,
    window: &mut Window,
    cx: &mut App,
) {
    let t = &input.theme;
    let top = tempo.top;
    let lane = frame.bounds(Rect::new(0.0, top, frame.width, TEMPO_LANE_H));
    window.paint_quad(fill(lane, hsla(t.ruler)));
    window.paint_quad(fill(
        frame.bounds(Rect::new(0.0, top + TEMPO_LANE_H - 1.0, frame.width, 1.0)),
        hsla(t.border),
    ));
    let strip_top = top + sig_strip_top();
    window.paint_quad(fill(
        frame.bounds(Rect::new(0.0, strip_top, frame.width, TEMPO_SIG_H - 1.0)),
        hsla(t.surface),
    ));
    let points = tempo.map.tempo_points();
    window.with_content_mask(Some(ContentMask { bounds: lane }), |window| {
        // Linie: bei Step waagrecht und mit senkrechtem Sprung am nächsten Punkt, bei Linear
        // schräg zum nächsten Punkt, nach dem letzten Punkt waagrecht bis zum Rand.
        let pos = |p: &rustdaw_model::TempoPoint| {
            (
                viewport.tick_to_x(p.tick) as f32,
                top + tempo.scale.y(p.bpm),
            )
        };
        let mut line = PathBuilder::stroke(px(1.5));
        let mut started = false;
        for (ix, p) in points.iter().enumerate() {
            let (x, y) = pos(p);
            if !(x.is_finite() && y.is_finite()) {
                continue;
            }
            if started {
                line.line_to(frame.pt(x.clamp(-1.0e6, 1.0e6), y));
            } else {
                line.move_to(frame.pt(x.clamp(-1.0e6, 1.0e6), y));
                started = true;
            }
            match points.get(ix + 1) {
                Some(next) => {
                    let (nx, ny) = pos(next);
                    if p.curve == TempoCurve::Step && nx.is_finite() && ny.is_finite() {
                        line.line_to(frame.pt(nx.clamp(-1.0e6, 1.0e6), y));
                    }
                }
                None => line.line_to(frame.pt(frame.width.max(x), y)),
            }
        }
        if started && let Ok(path) = line.build() {
            window.paint_path(path, hsla(t.accent));
        }
        for p in points {
            let (x, y) = pos(p);
            if !(x.is_finite() && y.is_finite()) || x < -40.0 || x > frame.width + 40.0 {
                continue;
            }
            let active = tempo.active == Some(p.tick);
            let r = if active { POINT_R + 1.5 } else { POINT_R };
            window.paint_quad(quad(
                frame.bounds(Rect::new(x - r, y - r, 2.0 * r, 2.0 * r)),
                Corners::all(px(r)),
                if active {
                    hsla(t.text)
                } else {
                    hsla(t.surface)
                },
                Edges::all(px(1.5)),
                hsla(t.accent),
                BorderStyle::Solid,
            ));
            let label_y = if y - top < 15.0 { y + 10.0 } else { y - 10.0 };
            paint_text(
                &SharedString::from(crate::transport::bpm_label(p.bpm as f32)),
                FONT_SMALL,
                FontWeight::MEDIUM,
                hsla(t.text),
                frame.pt(x + 7.0, label_y),
                window,
                cx,
            );
        }
        if points.len() <= 1 {
            let x0 = points
                .first()
                .map_or(0.0, |p| viewport.tick_to_x(p.tick) as f32)
                .max(0.0);
            paint_text(
                &SharedString::from(EMPTY_HINT),
                FONT_SMALL,
                FontWeight::NORMAL,
                hsla(t.text_muted),
                frame.pt(x0 + 54.0, top + TEMPO_PAD_HINT),
                window,
                cx,
            );
        }
        // Taktart Wechsel: ein Strich am Taktanfang und die Taktart daneben.
        for change in tempo.map.time_sigs() {
            let x = viewport.tick_to_x(tempo.map.bar_start_tick(change.bar)) as f32;
            if !x.is_finite() || x < -40.0 || x > frame.width {
                continue;
            }
            window.paint_quad(fill(
                frame.bounds(Rect::new(x, strip_top, 1.0, TEMPO_SIG_H - 1.0)),
                hsla(t.border_strong),
            ));
            paint_text(
                &SharedString::from(format!("{}/{}", change.sig.num(), change.sig.den())),
                FONT_SMALL,
                FontWeight::MEDIUM,
                hsla(t.text_muted),
                frame.pt(x + 4.0, strip_top + (TEMPO_SIG_H - 1.0) / 2.0),
                window,
                cx,
            );
        }
    });
}

/// Mitte der Hinweiszeile in der Tempo Spur, von deren Oberkante.
const TEMPO_PAD_HINT: f32 = 14.0;

/// Höhe der Schrift der Akkordnamen.
const CHORD_FONT: f32 = 12.0;
/// Waagrechter Innenabstand des Namens im Block.
const CHORD_PAD_X: f32 = 5.0;
/// Kleinste Deckkraft der Schrift bei Zuverlässigkeit 0.
const CHORD_MIN_ALPHA: f32 = 0.45;

/// Die Akkord Spur unter den Sektionen (ADR 0042): oben der Streifen mit Beschriftung und
/// Tonarten, darunter die Akkorde. Die des Projekts sind gefüllt und bearbeitbar, die erkannten
/// nur als Umriss mit "?" in den Lücken dazwischen. Sie liegt in den unteren [`CHORD_LANE_H`]
/// Pixeln des Kopfbereichs.
fn paint_chord_lane(
    chords: &ChordLaneInput,
    input: &TimelineInput,
    viewport: &Viewport,
    frame: &Frame,
    window: &mut Window,
    cx: &mut App,
) {
    let t = &input.theme;
    let top = HEADER_H;
    let row_top = top + KEY_STRIP_H;
    let row_h = CHORD_LANE_H - KEY_STRIP_H;
    let cy = row_top + row_h / 2.0;
    window.paint_quad(fill(
        frame.bounds(Rect::new(0.0, top, frame.width, CHORD_LANE_H)),
        hsla(t.ruler),
    ));
    window.paint_quad(fill(
        frame.bounds(Rect::new(0.0, top + CHORD_LANE_H - 1.0, frame.width, 1.0)),
        hsla(t.border),
    ));
    let span = |start: Tick, end: Tick| {
        let x0 = viewport.tick_to_x(start) as f32;
        let x1 = viewport.tick_to_x(end) as f32;
        (x0.is_finite() && x1.is_finite() && x1 >= 0.0 && x0 <= frame.width)
            .then(|| (x0.round(), x1.round()))
    };
    let block = |x0: f32, x1: f32| {
        frame.bounds(Rect::new(
            x0,
            row_top + 1.0,
            (x1 - x0 - 1.0).max(1.0),
            row_h - 3.0,
        ))
    };
    let name = |text: String, color: Hsla, x0: f32, rect, window: &mut Window, cx: &mut App| {
        window.with_content_mask(Some(ContentMask { bounds: rect }), |window| {
            paint_text(
                &SharedString::from(text),
                CHORD_FONT,
                FontWeight::MEDIUM,
                color,
                frame.pt(x0.max(0.0) + CHORD_PAD_X, cy),
                window,
                cx,
            );
        });
    };
    for (ix, detected) in chords.blocks.iter().enumerate() {
        let Some((x0, x1)) = span(detected.start, detected.end) else {
            continue;
        };
        let rect = block(x0, x1);
        let fill_color = if chords.hover == Some(ix) {
            hsla(t.accent).opacity(0.25)
        } else {
            hsla(t.ruler)
        };
        window.paint_quad(quad(
            rect,
            Corners::all(px(3.0)),
            fill_color,
            Edges::all(px(1.0)),
            hsla(t.border),
            BorderStyle::Dashed,
        ));
        if let Some(label) = &detected.label {
            let alpha =
                CHORD_MIN_ALPHA + (1.0 - CHORD_MIN_ALPHA) * detected.confidence.clamp(0.0, 1.0);
            let color = hsla(t.text_muted).opacity(alpha);
            name(format!("{label} ?"), color, x0, rect, window, cx);
        }
    }
    for event in &chords.events {
        let Some((x0, x1)) = span(event.start, event.end) else {
            continue;
        };
        let rect = block(x0, x1);
        window.paint_quad(quad(
            rect,
            Corners::all(px(3.0)),
            hsla(t.control),
            Edges::all(px(if event.selected { 2.0 } else { 1.0 })),
            hsla(if event.selected {
                t.accent
            } else {
                t.border_strong
            }),
            BorderStyle::Solid,
        ));
        let (text, color) = match &event.label {
            Some(label) => (label.clone(), hsla(t.text)),
            None => ("kein Akkord".to_string(), hsla(t.text_muted)),
        };
        name(text, color, x0, rect, window, cx);
    }
    let strip_cy = top + KEY_STRIP_H / 2.0;
    let text = match &chords.reference {
        Some(name) => format!("Akkord Spur \u{b7} ? = erkannt aus {name}"),
        None => "Akkord Spur".to_string(),
    };
    paint_text(
        &SharedString::from(text),
        FONT_SMALL,
        FontWeight::NORMAL,
        hsla(t.text_muted),
        frame.pt(6.0, strip_cy),
        window,
        cx,
    );
    for (at, key) in &chords.keys {
        let x0 = (viewport.tick_to_x(*at) as f32).round();
        if !x0.is_finite() || x0 + KEY_FLAG_W < 0.0 || x0 > frame.width {
            continue;
        }
        window.paint_quad(fill(
            frame.bounds(Rect::new(x0, top + 1.0, KEY_FLAG_W, KEY_STRIP_H - 1.0)),
            hsla(t.panel),
        ));
        window.paint_quad(fill(
            frame.bounds(Rect::new(x0, top, 1.0, CHORD_LANE_H)),
            hsla(t.accent),
        ));
        paint_text(
            &SharedString::from(key.clone()),
            FONT_SMALL,
            FontWeight::NORMAL,
            hsla(t.text),
            frame.pt(x0 + 4.0, strip_cy),
            window,
            cx,
        );
    }
}

/// Marker in ihrer Spur: eine Stange und ein Fähnchen mit dem Namen. Ein Fähnchen endet vor dem
/// nächsten Marker, der Name wird dort abgeschnitten.
fn paint_markers(
    input: &TimelineInput,
    viewport: &Viewport,
    frame: &Frame,
    window: &mut Window,
    cx: &mut App,
) {
    let t = &input.theme;
    let cy = MARKER_LANE_TOP + 1.0 + FLAG_H / 2.0;
    for (marker, x0, x1) in flag_spans(&input.markers, viewport) {
        if !(x0.is_finite() && x1.is_finite()) || x1 < 0.0 || x0 > frame.width {
            continue;
        }
        let pole = x0.round();
        window.paint_quad(fill(
            frame.bounds(Rect::new(pole, MARKER_LANE_TOP, 1.0, MARKER_LANE_H)),
            hsla(t.accent),
        ));
        let flag = frame.bounds(Rect::new(
            pole + 1.0,
            MARKER_LANE_TOP + 1.0,
            (x1 - pole - 1.0).max(0.0),
            FLAG_H,
        ));
        window.paint_quad(quad(
            flag,
            Corners::all(px(2.0)),
            hsla(t.accent),
            Edges::all(px(0.0)),
            transparent_black(),
            BorderStyle::Solid,
        ));
        window.with_content_mask(Some(ContentMask { bounds: flag }), |window| {
            let name = SharedString::from(marker.name.clone());
            paint_text(
                &name,
                FONT_RULER,
                FontWeight::MEDIUM,
                hsla(t.on_accent),
                frame.pt(pole + FLAG_PAD_X, cy),
                window,
                cx,
            );
        });
    }
}

/// Deckkraft der Füllung des Auswahlrahmens.
const MARQUEE_FILL_ALPHA: f32 = 0.18;
/// Breite der Schnittlinie der Schere in Pixel.
const CUT_LINE_W: f32 = 1.0;

/// Rahmen der Rahmenauswahl (durchscheinend in der Akzentfarbe) und Schnittlinie der Schere.
fn paint_tool_overlays(input: &TimelineInput, frame: &Frame, window: &mut Window) {
    let accent = hsla(input.theme.accent);
    if let Some(r) = input.marquee {
        window.paint_quad(quad(
            frame.bounds(r),
            Corners::all(px(0.0)),
            accent.opacity(MARQUEE_FILL_ALPHA),
            Edges::all(px(1.0)),
            accent,
            BorderStyle::Solid,
        ));
    }
    if let Some(cut) = input.cut {
        let x = cut.x.round() - CUT_LINE_W / 2.0;
        window.paint_quad(fill(
            frame.bounds(Rect::new(x, cut.y, CUT_LINE_W, cut.h)),
            hsla(input.theme.playhead),
        ));
    }
}

/// Deckkraft des Schleifenbereichs im Lineal, eingeschaltet und gedämpft.
const LOOP_BAND_ALPHA: (f32, f32) = (0.22, 0.10);
/// Deckkraft des Streifens oben im Lineal, in dem der Bereich gezogen wird.
const LOOP_STRIP_ALPHA: (f32, f32) = (0.85, 0.35);
/// Deckkraft der Tönung über den Spuren, nur bei eingeschalteter Schleife.
const LOOP_SHADE_ALPHA: f32 = 0.07;
/// Breite der Randgriffe und Randlinien in Pixel.
const LOOP_EDGE_W: f32 = 2.0;

/// Pixelspanne des Bereichs, auf die Breite der Zeitleiste geklemmt. `None`, wenn nichts davon
/// sichtbar ist.
fn loop_span(range: LoopRange, viewport: &Viewport, width: f32) -> Option<(f32, f32)> {
    let xs = viewport.tick_to_x(range.start) as f32;
    let xe = viewport.tick_to_x(range.end) as f32;
    (xs.is_finite() && xe.is_finite() && xe > 0.0 && xs < width).then_some((xs, xe))
}

/// Schleifenbereich im Lineal: Band über die Höhe des Lineals, kräftiger Streifen oben mit
/// Randgriffen. Bei ausgeschalteter Schleife grau und blass.
fn paint_loop_band(input: &TimelineInput, viewport: &Viewport, frame: &Frame, window: &mut Window) {
    let Some(range) = input.loop_range else {
        return;
    };
    let Some((xs, xe)) = loop_span(range, viewport, frame.width) else {
        return;
    };
    let t = &input.theme;
    let on = input.looping;
    let color = hsla(if on { t.accent } else { t.text_muted });
    let pick = |alphas: (f32, f32)| if on { alphas.0 } else { alphas.1 };
    let (x0, x1) = (xs.max(0.0), xe.min(frame.width));
    window.paint_quad(fill(
        frame.bounds(Rect::new(x0, 0.0, x1 - x0, SECTION_TOP)),
        color.opacity(pick(LOOP_BAND_ALPHA)),
    ));
    window.paint_quad(fill(
        frame.bounds(Rect::new(x0, 0.0, x1 - x0, LOOP_STRIP_H)),
        color.opacity(pick(LOOP_STRIP_ALPHA)),
    ));
    // Die Randgriffe stehen nur dort, wo der Rand sichtbar ist.
    for x in [xs, xe - LOOP_EDGE_W] {
        if x >= 0.0 && x + LOOP_EDGE_W <= frame.width {
            window.paint_quad(fill(
                frame.bounds(Rect::new(x, 0.0, LOOP_EDGE_W, SECTION_TOP)),
                color.opacity(pick(LOOP_STRIP_ALPHA)),
            ));
        }
    }
}

/// Punch Bereich im Lineal: Band in der Farbe der Aufnahme unter dem Streifen der Schleife,
/// mit Randlinien. Nur bei eingeschaltetem Punch, auf dem Bereich der Schleife.
fn paint_punch_band(
    input: &TimelineInput,
    viewport: &Viewport,
    frame: &Frame,
    window: &mut Window,
) {
    let (true, Some(range)) = (input.punch, input.loop_range) else {
        return;
    };
    let Some((xs, xe)) = loop_span(range, viewport, frame.width) else {
        return;
    };
    let color = hsla(input.theme.rec);
    let (x0, x1) = (xs.max(0.0), xe.min(frame.width));
    let top = LOOP_STRIP_H;
    let h = (SECTION_TOP - top).max(0.0);
    window.paint_quad(fill(
        frame.bounds(Rect::new(x0, top, x1 - x0, h)),
        color.opacity(0.45),
    ));
    for x in [xs, xe - LOOP_EDGE_W] {
        if x >= 0.0 && x + LOOP_EDGE_W <= frame.width {
            window.paint_quad(fill(
                frame.bounds(Rect::new(x, top, LOOP_EDGE_W, h)),
                color.opacity(0.95),
            ));
        }
    }
}

/// Zarte Tönung des Bereichs über den Spuren, nur bei eingeschalteter Schleife.
fn paint_loop_shade(
    input: &TimelineInput,
    viewport: &Viewport,
    frame: &Frame,
    window: &mut Window,
) {
    let (true, Some(range)) = (input.looping, input.loop_range) else {
        return;
    };
    let Some((xs, xe)) = loop_span(range, viewport, frame.width) else {
        return;
    };
    let color = hsla(input.theme.accent);
    let (x0, x1) = (xs.max(0.0), xe.min(frame.width));
    window.paint_quad(fill(
        frame.bounds(Rect::new(
            x0,
            input.header_h,
            x1 - x0,
            (frame.height - input.header_h).max(0.0),
        )),
        color.opacity(LOOP_SHADE_ALPHA),
    ));
    for x in [xs, xe - 1.0] {
        if x >= 0.0 && x + 1.0 <= frame.width {
            window.paint_quad(fill(
                frame.bounds(Rect::new(
                    x,
                    input.header_h,
                    1.0,
                    (frame.height - input.header_h).max(0.0),
                )),
                color.opacity(0.5),
            ));
        }
    }
}

/// Abspielkopf: Linie über alle Zeilen, Dreieck im Lineal. Die Position bleibt eine
/// Kommazahl und wird nicht auf ganze Pixel gerundet, damit der Kopf bei langsamem Tempo und
/// starkem Zoom gleichmäßig läuft statt von Pixel zu Pixel zu springen.
fn paint_playhead(input: &TimelineInput, viewport: &Viewport, frame: &Frame, window: &mut Window) {
    let x = viewport.tick_to_x(input.playhead) as f32;
    if !(x.is_finite() && x >= -PLAYHEAD_TRI_W && x <= frame.width + PLAYHEAD_TRI_W) {
        return;
    }
    let color = hsla(input.theme.playhead);
    let tip = PLAYHEAD_TRI_TOP + PLAYHEAD_TRI_H;
    window.paint_quad(fill(
        frame.bounds(Rect::new(
            x - PLAYHEAD_W / 2.0,
            tip,
            PLAYHEAD_W,
            (frame.height - tip).max(0.0),
        )),
        color,
    ));
    let mut tri = PathBuilder::fill();
    tri.add_polygon(
        &[
            frame.pt(x - PLAYHEAD_TRI_W / 2.0, PLAYHEAD_TRI_TOP),
            frame.pt(x + PLAYHEAD_TRI_W / 2.0, PLAYHEAD_TRI_TOP),
            frame.pt(x, tip),
        ],
        true,
    );
    if let Ok(tri) = tri.build() {
        window.paint_path(tri, color);
    }
}

fn text_run(len: usize, weight: FontWeight, color: Hsla) -> TextRun {
    let mut f = font(FONT_FAMILY);
    f.weight = weight;
    TextRun {
        len,
        font: f,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// Zeichnet eine Zeile Text, `origin.y` ist die senkrechte Mitte der Zeile. Inter liegt mit
/// der Versalhöhe genau in der Mitte der Zeilenbox, daher stimmt die Mitte der Zeichen.
fn paint_text(
    text: &SharedString,
    size: f32,
    weight: FontWeight,
    color: Hsla,
    origin: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let run = text_run(text.len(), weight, color);
    let line = window
        .text_system()
        .shape_line(text.clone(), px(size), &[run], None);
    let line_h = px(size * 1.3);
    let top = point(origin.x, origin.y - line_h / 2.0);
    // Ein Fehler beim Zeichnen eines Textes ist nicht zu beheben, die Leiste bleibt benutzbar.
    let _ = line.paint(top, line_h, TextAlign::Left, None, window, cx);
}
