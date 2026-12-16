//! Zeichnet die Zeitleiste in einem Durchgang mit `paint_quad` und `paint_path`.
//!
//! Von oben nach unten: Lineal, Sektionsleiste, Akkordleiste, dann die Spurzeilen mit Raster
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
//!
//! Was noch allokiert:
//!
//! * Jede Wellenform baut einen `PathBuilder` und einen `Path` (gpui tesselliert Pfade pro
//!   Frame, einen Pfad zu verschieben ist in gpui 0.3.0 nicht möglich).
//! * Jeder Text (Taktzahlen, Sektions und Akkordnamen) legt einen `SharedString` an, das
//!   Satzergebnis selbst cached gpui.
//! * Das Dreieck der Sektionen und der Abspielkopf bauen je einen kleinen Pfad.
//! * [`TimelineInput`] hält das Projekt als `Arc`, ein Frame kopiert nur den Zeiger.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, BorderStyle, Bounds, ContentMask, Corners, Edges, FontWeight, Hsla, IntoElement,
    PathBuilder, Pixels, Point, SharedString, Styled, TextAlign, TextRun, Window, canvas, fill,
    font, point, px, quad, size, transparent_black,
};
use rustdaw_model::{Clip, ClipContent, ClipId, Project, Rgb, Tick, TimeSig, Track};

use super::arrange::{
    ArrangePreview, CHEVRON_STRIP_W, HINT_X, chord_bar_h, chord_hint, section_hint,
};
use super::edit::Preview;
use super::geometry::{
    Rect, clip_rect, row_top, rows_view_h_in, visible_chords, visible_clips, visible_columns,
    visible_rows, visible_sections,
};
use super::peaks::PeakCache;
use super::viewport::{GridKind, Snap, Viewport};
use crate::assets::FONT_FAMILY;
use crate::design::{
    CHORD_SEP_H, CLIP_RADIUS, CLIP_SELECTED_BORDER, FONT_LABEL, FONT_RULER, ICON_S, NOTE_H,
    PLAYHEAD_TRI_H, PLAYHEAD_TRI_TOP, PLAYHEAD_TRI_W, PLAYHEAD_W, RULER_H, RULER_LABEL_CY,
    RULER_TICK_H, RULER_TICK_TOP, SECTION_H, SECTION_RADIUS, SECTION_TEXT_X, SECTION_TOP,
    SECTION_TRI_H, SECTION_TRI_W, SECTION_TRI_X,
};
use crate::theme::{Color, Theme};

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
    /// Gewählter Clip.
    pub selected: Option<ClipId>,
    /// Senkrechte Scroll Position der Zeilen in Pixel.
    pub scroll_y: f32,
    /// Leere Zeilen hinter der letzten Spur, nur mit Trennlinie (Gegenstück zu Zeilen der
    /// Spurliste ohne Spur).
    pub extra_rows: usize,
    /// Höhe einer Spurzeile.
    pub row_h: f32,
    /// Snap Raster, bestimmt die feinen Rasterlinien.
    pub snap: Snap,
    /// Höhe des Kopfbereichs über den Zeilen, siehe [`super::arrange::header_h`].
    pub header_h: f32,
    /// Ob die Akkordleiste offen ist, sonst zeigt sie nur den schmalen Streifen mit dem Pfeil.
    pub chords_open: bool,
    /// Sektionen und Akkorde während des Ziehens, sonst die des Projekts.
    pub arrange: Option<ArrangePreview>,
    /// Vorschau eines gezogenen Clips. Der Clip steht dann an seinem Ziel statt am alten Platz
    /// (bei einer Kopie bleibt auch das Original stehen).
    pub preview: Option<Preview>,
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

    let ghost = input.preview.and_then(|pv| preview_clip(project, pv));
    let count = project.tracks.len() + input.extra_rows;
    let range = visible_rows(count, input.row_h, input.scroll_y, rows_h);
    for index in range {
        let top = header_h + row_top(index, input.row_h, input.scroll_y);
        // Trennlinie am unteren Rand der Zeile, auch bei leeren Zeilen hinter den Spuren.
        window.paint_quad(fill(
            frame.bounds(Rect::new(0.0, top + input.row_h - 1.0, frame.width, 1.0)),
            hsla(t.grid_bar),
        ));
        let Some(track) = project.tracks.get(index) else {
            continue;
        };
        let hidden = input.preview.filter(|pv| !pv.copy).map(|pv| pv.clip);
        for clip in visible_clips(track, viewport) {
            // Ein gezogener Clip wird nur an seinem Ziel gezeichnet.
            if hidden == Some(clip.id) {
                continue;
            }
            let rect = clip_rect(clip, viewport, top, input.row_h);
            if rect.w < 1.0 {
                continue;
            }
            let selected = input.selected == Some(clip.id);
            paint_clip(
                clip, track, rect, selected, viewport, peaks, t, frame, window, cx,
            );
        }
        // Die Vorschau liegt als oberster Clip auf ihrer Zielspur.
        if let Some((_, clip)) = ghost.as_ref().filter(|(pv, _)| pv.track == track.id) {
            let rect = clip_rect(clip, viewport, top, input.row_h);
            if rect.w >= 1.0 {
                paint_clip(
                    clip, track, rect, true, viewport, peaks, t, frame, window, cx,
                );
            }
        }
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
    viewport: &Viewport,
    peaks: &RefCell<PeakCache>,
    t: &Theme,
    frame: &Frame,
    window: &mut Window,
    _cx: &mut App,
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
            let columns = cache.get(clip, viewport.px_per_tick());
            paint_waveform(columns, rect, color, viewport, frame, window);
        }
        ClipContent::Midi { notes } => {
            paint_notes(notes, rect, color, viewport, frame, window);
        }
    });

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
}

/// Füllt die Hüllkurve der Spitzenwerte als gespiegeltes Polygon.
fn paint_waveform(
    peaks: &[f32],
    rect: Rect,
    color: Color,
    viewport: &Viewport,
    frame: &Frame,
    window: &mut Window,
) {
    let range = visible_columns(rect.x, rect.w, peaks.len(), 0.0, viewport.width_px() as f32);
    let Some(visible) = peaks.get(range.clone()).filter(|v| v.len() >= 2) else {
        return;
    };
    let col_w = rect.w / peaks.len() as f32;
    let cy = rect.y + rect.h / 2.0;
    let amp = (rect.h / 2.0 - WAVE_PAD).max(1.0);
    let x_of = |i: usize| rect.x + (i as f32 + 0.5) * col_w;
    let half = |p: f32| (p * amp).max(0.5);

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
    if let Ok(path) = path.build() {
        window.paint_path(path, hsla(color));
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
            hsla(t.section_bg),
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

    if let Some(hint) = section_hint(sections) {
        paint_hint(hint, cy, frame, hsla(t.text_muted), window, cx);
    }

    // Akkordleiste: Streifen, Namen mittig in ihrem Feld, Trenner an den Feldanfängen. Eingeklappt
    // bleibt nur ein schmaler Streifen mit dem Pfeil.
    let chord_top = SECTION_TOP + SECTION_H;
    let bar_h = chord_bar_h(input.chords_open);
    window.paint_quad(fill(
        frame.bounds(Rect::new(0.0, chord_top, w, bar_h)),
        hsla(t.chord_bg),
    ));
    let chord_cy = chord_top + bar_h / 2.0;
    if input.chords_open {
        let chords = input
            .arrange
            .as_ref()
            .map_or(project.chords.as_slice(), |a| a.chords.as_slice());
        let last_len = Tick(meter.ticks_per_bar());
        for cell in visible_chords(chords, viewport, last_len) {
            let Some(mark) = chords.get(cell.index) else {
                continue;
            };
            let cell_w = cell.x1 - cell.x0;
            let bounds = frame.bounds(Rect::new(cell.x0, chord_top, cell_w, bar_h));
            if cell.index > 0 {
                window.paint_quad(fill(
                    frame.bounds(Rect::new(
                        cell.x0.round(),
                        chord_cy - CHORD_SEP_H / 2.0,
                        1.0,
                        CHORD_SEP_H,
                    )),
                    hsla(t.border_strong),
                ));
            }
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                let name = SharedString::from(mark.name.clone());
                let width = text_width(&name, FONT_RULER, FontWeight::NORMAL, window);
                paint_text(
                    &name,
                    FONT_RULER,
                    FontWeight::NORMAL,
                    hsla(t.text),
                    frame.pt(cell.x0 + (cell_w - width) / 2.0, chord_cy),
                    window,
                    cx,
                );
            });
        }
        if let Some(hint) = chord_hint(chords, input.chords_open) {
            paint_hint(hint, chord_cy, frame, hsla(t.text_muted), window, cx);
        }
        // Pfeil links, fest am Rand. Der Streifen deckt einen Akkord darunter ab.
        window.paint_quad(fill(
            frame.bounds(Rect::new(0.0, chord_top, CHEVRON_STRIP_W, bar_h)),
            hsla(t.chord_bg),
        ));
    }
    paint_chevron(input.chords_open, chord_cy, frame, hsla(t.text), window);
}

/// Hinweis in einer leeren Leiste, gedämpft und links neben dem Pfeilstreifen.
fn paint_hint(
    hint: &'static str,
    cy: f32,
    frame: &Frame,
    color: Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    paint_text(
        &SharedString::new_static(hint),
        FONT_RULER,
        FontWeight::NORMAL,
        color,
        frame.pt(HINT_X, cy),
        window,
        cx,
    );
}

/// Pfeil links in der Akkordleiste: nach unten, wenn sie offen ist, sonst nach rechts.
fn paint_chevron(open: bool, cy: f32, frame: &Frame, color: Hsla, window: &mut Window) {
    let mut chevron = PathBuilder::stroke(px(1.75));
    let cx0 = 7.0 + ICON_S / 2.0;
    if open {
        let (half_w, half_h) = (ICON_S / 4.0 + 0.5, ICON_S / 8.0 + 1.0);
        chevron.move_to(frame.pt(cx0 - half_w, cy - half_h));
        chevron.line_to(frame.pt(cx0, cy + half_h));
        chevron.line_to(frame.pt(cx0 + half_w, cy - half_h));
    } else {
        // Der Streifen ist niedrig, der Pfeil entsprechend klein.
        let (half_w, half_h) = (2.0, 3.0);
        chevron.move_to(frame.pt(cx0 - half_w, cy - half_h));
        chevron.line_to(frame.pt(cx0 + half_w, cy));
        chevron.line_to(frame.pt(cx0 - half_w, cy + half_h));
    }
    if let Ok(path) = chevron.build() {
        window.paint_path(path, color);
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

/// Breite eines Textes in Pixel.
fn text_width(text: &SharedString, size: f32, weight: FontWeight, window: &Window) -> f32 {
    let run = text_run(text.len(), weight, Hsla::default());
    window
        .text_system()
        .shape_line(text.clone(), px(size), &[run], None)
        .width()
        .as_f32()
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
