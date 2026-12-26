//! Zeichnen der Piano Roll: Raster, Klaviatur, Noten, Ghost Notes und Velocity Spur.

use gpui::{
    App, BorderStyle, Bounds, ContentMask, Corners, Edges, FontWeight, Hsla, PathBuilder, Pixels,
    Point, SharedString, TextAlign, TextRun, Window, fill, font, point, px, quad, size,
};
use rustdaw_model::{Note, TempoMap, Tick};

use super::super::cliplen::HANDLE_H;
use super::super::geometry::{
    KEYS_W, note_rect, pitch_top, split_rows, velocity_bar_h, visible_pitches,
};
use super::super::look::{label_fits, text_on, velocity_strength};
use super::super::notes::{Grid, is_black_key, pitch_name};
use super::super::ruler::song_lines;
use super::super::scale::ScaleSetting;
use super::super::selection::NoteRect;
use super::drag::VelocityLine;
use crate::assets::FONT_FAMILY;
use crate::design::{FONT_SMALL, PLAYHEAD_TRI_H, PLAYHEAD_TRI_W, PLAYHEAD_W};
use crate::theme::{Color, Theme};
use crate::timeline::geometry::Rect;
use crate::timeline::viewport::{GridKind, Viewport};

/// Breite des Anfassers am Clipende in Pixel, er liegt links vom Ende im Clip.
const HANDLE_W: f32 = 8.0;
/// Breite eines Velocity Balkens in Pixel.
const BAR_W: f32 = 3.0;
/// Anteil der Klaviaturbreite, den eine schwarze Taste einnimmt.
const BLACK_KEY_FRAC: f32 = 0.62;
/// Deckkraft der Füllung einer Ghost Note.
const GHOST_FILL_ALPHA: f32 = 0.10;
/// Deckkraft des Umrisses einer Ghost Note.
const GHOST_BORDER_ALPHA: f32 = 0.45;
/// Anteil in Prozent, mit dem Zeilen außerhalb der Skala abgedunkelt werden.
const OUT_OF_SCALE_PERCENT: u8 = 30;
/// Anteil in Prozent, mit dem Grundton Zeilen zum Akzent hin gefärbt werden.
const ROOT_ROW_PERCENT: u8 = 14;

/// Höhe der Striche an den Schlägen im Lineal in Pixel.
const BEAT_TICK_H: f32 = 5.0;
/// Abstand des Notennamens vom linken Rand der Note in Pixel.
const NAME_PAD: f32 = 4.0;

/// Alles, was zum Zeichnen nötig ist.
pub(super) struct PaintInput {
    pub(super) notes: Vec<Note>,
    pub(super) ghosts: Vec<Note>,
    pub(super) selected: Vec<usize>,
    pub(super) viewport: Viewport,
    pub(super) theme: Theme,
    pub(super) grid: Grid,
    pub(super) scale: ScaleSetting,
    pub(super) scroll_y: f32,
    /// Höhe einer Tastenzeile in Pixel.
    pub(super) row_h: f32,
    pub(super) color: Color,
    pub(super) clip_len: Tick,
    /// Beginn des Clips im Song und die Tempo Karte, für Takte und Lineal.
    pub(super) clip_start: Tick,
    pub(super) tempo: TempoMap,
    /// Abspielkopf ab dem Clipanfang, `None` davor.
    pub(super) playhead: Option<Tick>,
    /// Ob der Griff am Clipende hervorgehoben ist (Hover oder Zug).
    pub(super) handle_active: bool,
    /// Schrittcursor der Schritteingabe, `None` bei ausgeschalteter Eingabe.
    pub(super) step_cursor: Option<Tick>,
    /// Ob Notennamen in die Noten gezeichnet werden.
    pub(super) show_names: bool,
    /// Gerade gespielte Tonhöhen (Tastaturklavier, Anhören), auf der Klaviatur hervorgehoben.
    pub(super) pressed: Vec<u8>,
    /// Indizes der Noten außerhalb der Skala, nur bei eingeschalteter Skalen Sperre.
    pub(super) out_of_scale: Vec<usize>,
    /// Rechteck des laufenden Gummibands.
    pub(super) band: Option<NoteRect>,
    /// Vorschaulinie des laufenden Alt Zugs in der Velocity Spur.
    pub(super) velocity_line: Option<VelocityLine>,
}

fn hsla(c: Color) -> Hsla {
    Hsla::from(c)
}

/// Rechtecke in lokalen Pixeln auf das Fenster umrechnen.
#[derive(Clone, Copy)]
struct Frame {
    origin: Point<Pixels>,
}

impl Frame {
    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(
            point(self.origin.x + px(x), self.origin.y + px(y)),
            size(px(w.max(0.0)), px(h.max(0.0))),
        )
    }
}

/// Farben von Tasten und Zeilen, abhängig davon, ob das Theme dunkel ist.
struct Palette {
    white_row: Color,
    black_row: Color,
    white_key: Color,
    black_key: Color,
    key_label: Color,
}

fn palette(t: &Theme) -> Palette {
    let sum = |c: Color| u32::from(c.r) + u32::from(c.g) + u32::from(c.b);
    let dark_theme = sum(t.background) < sum(t.text);
    let (light, dark) = if dark_theme {
        (t.text, t.background)
    } else {
        (t.background, t.text)
    };
    let (white_row, black_row) = if dark_theme {
        (t.background.mix(t.text, 5), t.background)
    } else {
        (t.background, t.background.mix(t.text, 8))
    };
    Palette {
        white_row,
        black_row,
        white_key: light.mix(dark, 6),
        black_key: dark.mix(light, 6),
        key_label: dark.mix(light, 25),
    }
}

/// Farbe einer Zeile: außerhalb der Skala abgedunkelt, auf dem Grundton zum Akzent gefärbt.
/// Bei chromatischer Skala bleibt `base`.
fn row_color(base: Color, scale: ScaleSetting, pitch: u8, t: &Theme) -> Color {
    if !scale.highlights() {
        base
    } else if !scale.in_scale(pitch) {
        base.mix(Color { r: 0, g: 0, b: 0 }, OUT_OF_SCALE_PERCENT)
    } else if scale.is_root(pitch) {
        base.mix(t.accent, ROOT_ROW_PERCENT)
    } else {
        base
    }
}

pub(super) fn paint_roll(
    input: &PaintInput,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let t = &input.theme;
    let frame = Frame {
        origin: bounds.origin,
    };
    let (w, h) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
    let (grid_h, tabs_h, lane_h) = split_rows(h);
    let lane_top = grid_h + tabs_h;
    let grid_w = (w - KEYS_W).max(0.0);
    let mut viewport = input.viewport;
    viewport.set_width_px(f64::from(grid_w));
    window.paint_quad(fill(bounds, hsla(t.background)));
    let mask = |r: Bounds<Pixels>| Some(ContentMask { bounds: r });
    window.with_content_mask(mask(frame.rect(KEYS_W, 0.0, grid_w, grid_h)), |window| {
        paint_grid(input, &viewport, &frame, (grid_w, grid_h), window, cx);
    });
    window.with_content_mask(mask(frame.rect(0.0, 0.0, KEYS_W, grid_h)), |window| {
        paint_keys(input, &frame, grid_h, window, cx);
    });
    // Fläche der Titelzeile, ihr Text ist ein Element der Ansicht darüber.
    window.paint_quad(fill(frame.rect(0.0, grid_h, w, tabs_h), hsla(t.panel)));
    window.paint_quad(fill(frame.rect(0.0, grid_h, w, 1.0), hsla(t.border_strong)));
    window.with_content_mask(mask(frame.rect(0.0, lane_top, w, lane_h)), |window| {
        paint_lane(input, &viewport, &frame, (grid_w, lane_top, lane_h), window);
    });
    if let Some(x) = playhead_x(input, &viewport, grid_w) {
        let color = hsla(t.playhead);
        let left = KEYS_W + x - PLAYHEAD_W / 2.0;
        for (top, h) in [(0.0, grid_h), (lane_top, lane_h)] {
            window.paint_quad(fill(frame.rect(left, top, PLAYHEAD_W, h), color));
        }
    }
}

/// Lage des Abspielkopfs ab dem linken Rand des Rasters, `None` außerhalb des Bilds.
fn playhead_x(input: &PaintInput, viewport: &Viewport, grid_w: f32) -> Option<f32> {
    let x = viewport.tick_to_x(input.playhead?) as f32;
    (0.0..=grid_w).contains(&x).then_some(x)
}

/// Das Lineal: Taktzahlen des Songs, Striche an Takten und Schlägen und die Spitze des
/// Abspielkopfs.
pub(super) fn paint_ruler(
    input: &PaintInput,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let t = &input.theme;
    let frame = Frame {
        origin: bounds.origin,
    };
    let (w, h) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
    let grid_w = (w - KEYS_W).max(0.0);
    let mut viewport = input.viewport;
    viewport.set_width_px(f64::from(grid_w));
    window.paint_quad(fill(bounds, hsla(t.ruler)));
    let area = frame.rect(KEYS_W, 0.0, grid_w, h);
    window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
        for line in song_lines(&viewport, input.clip_start, &input.tempo, input.grid.snap) {
            let (color, tick_h) = match line.kind {
                GridKind::Bar => (t.border_strong, h),
                GridKind::Beat => (t.border_strong, BEAT_TICK_H),
                GridKind::Subdivision => continue,
            };
            let x = KEYS_W + (line.x as f32).round();
            window.paint_quad(fill(frame.rect(x, h - tick_h, 1.0, tick_h), hsla(color)));
            if line.labeled {
                paint_text(
                    &SharedString::from(line.bar.to_string()),
                    FONT_SMALL,
                    hsla(t.text),
                    frame.origin,
                    (x + NAME_PAD, h / 2.0),
                    window,
                    cx,
                );
            }
        }
        if let Some(x) = playhead_x(input, &viewport, grid_w) {
            let at = |dx: f32, y: f32| {
                point(frame.origin.x + px(KEYS_W + x + dx), frame.origin.y + px(y))
            };
            let mut tip = PathBuilder::fill();
            let half = PLAYHEAD_TRI_W / 2.0;
            let top = h - PLAYHEAD_TRI_H;
            tip.add_polygon(&[at(-half, top), at(half, top), at(0.0, h)], true);
            if let Ok(tip) = tip.build() {
                window.paint_path(tip, hsla(t.playhead));
            }
        }
    });
    window.paint_quad(fill(
        frame.rect(0.0, h - 1.0, w, 1.0),
        hsla(t.border_strong),
    ));
}

/// Taktlinien und Raster senkrecht über `y` bis `y + h`.
fn paint_vlines(
    input: &PaintInput,
    viewport: &Viewport,
    frame: &Frame,
    (y, h): (f32, f32),
    window: &mut Window,
) {
    let t = &input.theme;
    for line in song_lines(viewport, input.clip_start, &input.tempo, input.grid.snap) {
        let color = match line.kind {
            GridKind::Bar => t.border_strong,
            GridKind::Beat => t.grid_bar,
            GridKind::Subdivision => t.grid_beat,
        };
        let x = (line.x as f32).round() + KEYS_W;
        window.paint_quad(fill(frame.rect(x, y, 1.0, h), hsla(color)));
    }
}

/// Griff am Clipende: eine Linie über das ganze Raster und oben ein Streifen als Anfasser.
fn paint_clip_handle(
    input: &PaintInput,
    end: f32,
    frame: &Frame,
    (grid_w, grid_h): (f32, f32),
    window: &mut Window,
) {
    if !(0.0..=grid_w).contains(&end) {
        return;
    }
    let t = &input.theme;
    let color = if input.handle_active {
        t.accent
    } else {
        t.accent.mix(t.background, 50)
    };
    window.paint_quad(fill(
        frame.rect(KEYS_W + end - 1.0, 0.0, 2.0, grid_h),
        hsla(color),
    ));
    let w = HANDLE_W.min(end + HANDLE_W);
    window.paint_quad(fill(
        frame.rect(KEYS_W + end - w, 0.0, w, HANDLE_H),
        hsla(color),
    ));
}

fn paint_grid(
    input: &PaintInput,
    viewport: &Viewport,
    frame: &Frame,
    (grid_w, grid_h): (f32, f32),
    window: &mut Window,
    cx: &mut App,
) {
    let t = &input.theme;
    let pal = palette(t);
    for pitch in visible_pitches(input.row_h, input.scroll_y, grid_h) {
        let y = pitch_top(pitch, input.row_h, input.scroll_y);
        let base = if is_black_key(pitch) {
            pal.black_row
        } else {
            pal.white_row
        };
        let row = row_color(base, input.scale, pitch, t);
        window.paint_quad(fill(frame.rect(KEYS_W, y, grid_w, input.row_h), hsla(row)));
        // Unter jedem C (Oktavgrenze) eine kräftigere Linie, sonst eine feine unter jeder Zeile.
        let line = if pitch % 12 == 0 {
            t.border
        } else {
            t.grid_beat
        };
        window.paint_quad(fill(
            frame.rect(KEYS_W, y + input.row_h - 1.0, grid_w, 1.0),
            hsla(line),
        ));
    }
    paint_vlines(input, viewport, frame, (0.0, grid_h), window);
    // Hinter dem Clipende zählen Noten nicht mehr, der Bereich wird abgedunkelt.
    let end = viewport.tick_to_x(input.clip_len) as f32;
    if end < grid_w {
        let shade = Hsla {
            a: 0.25,
            ..gpui::black()
        };
        let x = end.max(0.0);
        window.paint_quad(fill(frame.rect(KEYS_W + x, 0.0, grid_w - x, grid_h), shade));
    }
    paint_clip_handle(input, end, frame, (grid_w, grid_h), window);
    for note in &input.ghosts {
        let r = note_rect(note, viewport, input.row_h, input.scroll_y);
        if r.right() < 0.0 || r.x > grid_w || r.bottom() < 0.0 || r.y > grid_h {
            continue;
        }
        let base = hsla(input.color);
        window.paint_quad(quad(
            frame.rect(KEYS_W + r.x, r.y + 1.0, r.w.max(2.0), r.h - 2.0),
            Corners::all(px(2.0)),
            Hsla {
                a: GHOST_FILL_ALPHA,
                ..base
            },
            Edges::all(px(1.0)),
            Hsla {
                a: GHOST_BORDER_ALPHA,
                ..base
            },
            BorderStyle::Solid,
        ));
    }
    for (i, note) in input.notes.iter().enumerate() {
        let r = note_rect(note, viewport, input.row_h, input.scroll_y);
        if r.right() < 0.0 || r.x > grid_w || r.bottom() < 0.0 || r.y > grid_h {
            continue;
        }
        let selected = input.selected.binary_search(&i).is_ok();
        // Lautere Noten sind kräftiger gefärbt, leise gehen zum Hintergrund hin.
        let mut fill_c = t
            .background
            .mix(input.color, velocity_strength(note.velocity));
        let mut border = t.background.mix(input.color, 100);
        if selected {
            fill_c = fill_c.mix(t.text, 40);
            border = t.text;
        }
        window.paint_quad(quad(
            frame.rect(KEYS_W + r.x, r.y + 1.0, r.w.max(2.0), r.h - 2.0),
            Corners::all(px(2.0)),
            hsla(fill_c),
            Edges::all(px(1.0)),
            hsla(border),
            BorderStyle::Solid,
        ));
        if input.out_of_scale.binary_search(&i).is_ok() {
            paint_out_of_scale_mark(input, &r, frame, window);
        }
        if input.show_names && label_fits(r.w, input.row_h) {
            paint_note_name(note, &r, fill_c, input, frame, window, cx);
        }
    }
    if let Some(rect) = input.band {
        paint_band(input, rect, viewport, frame, window);
    }
    if let Some(tick) = input.step_cursor {
        let x = viewport.tick_to_x(tick) as f32;
        if (0.0..grid_w).contains(&x) {
            window.paint_quad(fill(
                frame.rect(KEYS_W + x.round(), 0.0, 2.0, grid_h),
                hsla(t.text),
            ));
        }
    }
}

/// Kleine Markierung am linken Rand einer Note außerhalb der Skala: ein dünner Streifen in der
/// Warnfarbe, leise genug, um die Note nicht zu übertönen.
fn paint_out_of_scale_mark(input: &PaintInput, r: &Rect, frame: &Frame, window: &mut Window) {
    let t = &input.theme;
    let h = (r.h - 4.0).max(2.0);
    window.paint_quad(fill(
        frame.rect(KEYS_W + r.x + 1.0, r.y + 2.0, 3.0_f32.min(r.w), h),
        hsla(t.meter_warn),
    ));
}

/// Gummiband: halbtransparente Fläche mit Umriss in der Akzentfarbe.
fn paint_band(
    input: &PaintInput,
    rect: NoteRect,
    viewport: &Viewport,
    frame: &Frame,
    window: &mut Window,
) {
    let x0 = viewport.tick_to_x(rect.from) as f32;
    let x1 = viewport.tick_to_x(rect.to) as f32;
    let top = pitch_top(rect.high, input.row_h, input.scroll_y);
    let bottom = pitch_top(rect.low, input.row_h, input.scroll_y) + input.row_h;
    let base = hsla(input.theme.accent);
    window.paint_quad(quad(
        frame.rect(KEYS_W + x0, top, (x1 - x0).max(1.0), bottom - top),
        Corners::all(px(0.0)),
        Hsla { a: 0.15, ..base },
        Edges::all(px(1.0)),
        base,
        BorderStyle::Solid,
    ));
}

/// Name der Note links in ihrem Rechteck, auf die Note beschnitten, Farbe nach Kontrast.
fn paint_note_name(
    note: &Note,
    r: &Rect,
    fill: Color,
    input: &PaintInput,
    frame: &Frame,
    window: &mut Window,
    cx: &mut App,
) {
    let t = &input.theme;
    let color = text_on(fill, Color::hex(0x101216), t.on_accent);
    let area = frame.rect(KEYS_W + r.x, r.y + 1.0, r.w.max(2.0), r.h - 2.0);
    let name = SharedString::from(pitch_name(note.pitch));
    window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
        paint_text(
            &name,
            FONT_SMALL,
            hsla(color),
            frame.origin,
            (KEYS_W + r.x + NAME_PAD, r.y + input.row_h / 2.0),
            window,
            cx,
        );
    });
}

fn paint_keys(input: &PaintInput, frame: &Frame, grid_h: f32, window: &mut Window, cx: &mut App) {
    let t = &input.theme;
    let pal = palette(t);
    for pitch in visible_pitches(input.row_h, input.scroll_y, grid_h) {
        let y = pitch_top(pitch, input.row_h, input.scroll_y);
        window.paint_quad(fill(
            frame.rect(0.0, y, KEYS_W, input.row_h),
            hsla(pal.white_key),
        ));
        if is_black_key(pitch) {
            let black_w = KEYS_W * BLACK_KEY_FRAC;
            window.paint_quad(fill(
                frame.rect(0.0, y, black_w, input.row_h),
                hsla(pal.black_key),
            ));
        } else {
            window.paint_quad(fill(
                frame.rect(0.0, y + input.row_h - 1.0, KEYS_W, 1.0),
                hsla(t.border),
            ));
        }
        if input.pressed.contains(&pitch) {
            let w = if is_black_key(pitch) {
                KEYS_W * BLACK_KEY_FRAC
            } else {
                KEYS_W
            };
            window.paint_quad(fill(frame.rect(0.0, y, w, input.row_h), hsla(t.accent)));
        }
        if pitch % 12 == 0 {
            let name = SharedString::from(pitch_name(pitch));
            paint_text(
                &name,
                FONT_SMALL,
                hsla(pal.key_label),
                frame.origin,
                (6.0, y + input.row_h / 2.0),
                window,
                cx,
            );
        }
    }
    window.paint_quad(fill(
        frame.rect(KEYS_W - 1.0, 0.0, 1.0, grid_h),
        hsla(t.border_strong),
    ));
}

fn paint_lane(
    input: &PaintInput,
    viewport: &Viewport,
    frame: &Frame,
    (grid_w, top, lane_h): (f32, f32, f32),
    window: &mut Window,
) {
    let t = &input.theme;
    window.paint_quad(fill(
        frame.rect(0.0, top, KEYS_W + grid_w, lane_h),
        hsla(t.panel),
    ));
    window.paint_quad(fill(frame.rect(0.0, top, KEYS_W, lane_h), hsla(t.surface)));
    paint_vlines(input, viewport, frame, (top, lane_h), window);
    for (i, note) in input.notes.iter().enumerate() {
        let x = viewport.tick_to_x(note.start) as f32;
        if x < -BAR_W || x > grid_w + BAR_W {
            continue;
        }
        let bar_h = velocity_bar_h(note.velocity, lane_h);
        let color = if input.selected.binary_search(&i).is_ok() {
            input.color.mix(t.text, 45)
        } else {
            input.color
        };
        let bar = frame.rect(KEYS_W + x - BAR_W / 2.0, top + lane_h - bar_h, BAR_W, bar_h);
        window.paint_quad(fill(bar, hsla(color)));
    }
    if let Some(line) = input.velocity_line {
        // Die Linie liegt über den Balken, vom Anfasspunkt bis zum Zeiger.
        let at = |(tick, velocity): (f64, u8)| {
            let x = viewport.tick_f64_to_x(tick);
            let y = top + lane_h - velocity_bar_h(velocity, lane_h);
            point(
                frame.origin.x + px(KEYS_W + x as f32),
                frame.origin.y + px(y),
            )
        };
        let mut path = PathBuilder::stroke(px(2.0));
        path.move_to(at(line.from));
        path.line_to(at(line.to));
        if let Ok(path) = path.build() {
            window.paint_path(path, hsla(t.text));
        }
    }
    window.paint_quad(fill(
        frame.rect(0.0, top, KEYS_W + grid_w, 1.0),
        hsla(t.border_strong),
    ));
}

/// Zeichnet eine Zeile Text, `at.1` ist die senkrechte Mitte der Zeile.
fn paint_text(
    text: &SharedString,
    size: f32,
    color: Hsla,
    origin: Point<Pixels>,
    at: (f32, f32),
    window: &mut Window,
    cx: &mut App,
) {
    let mut f = font(FONT_FAMILY);
    f.weight = FontWeight::NORMAL;
    let run = TextRun {
        len: text.len(),
        font: f,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(text.clone(), px(size), &[run], None);
    let line_h = px(size * 1.3);
    let top = point(origin.x + px(at.0), origin.y + px(at.1) - line_h / 2.0);
    // Ein Fehler beim Zeichnen eines Textes ist nicht zu beheben, die Ansicht bleibt benutzbar.
    let _ = line.paint(top, line_h, TextAlign::Left, None, window, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_dimmed_outside_the_scale_and_tinted_on_the_root() {
        use crate::piano_roll::scale::Scale;
        let t = Theme::dark();
        let base = t.background.mix(t.text, 5);
        let c_major = ScaleSetting {
            root: 0,
            scale: Scale::Major,
        };
        assert_eq!(row_color(base, c_major, 62, &t), base);
        assert_eq!(row_color(base, c_major, 61, &t), {
            base.mix(Color { r: 0, g: 0, b: 0 }, OUT_OF_SCALE_PERCENT)
        });
        assert_ne!(row_color(base, c_major, 60, &t), base);
        // Chromatisch: nichts ändert sich, auch nicht auf dem Grundton.
        let off = ScaleSetting::default();
        assert!((0..=127).all(|p| row_color(base, off, p, &t) == base));
    }

    #[test]
    fn palette_keys_contrast_with_each_other_in_both_themes() {
        for t in [Theme::dark(), Theme::light()] {
            let p = palette(&t);
            assert!(Theme::contrast_ratio(p.white_key, p.black_key) > 5.0);
            assert!(Theme::contrast_ratio(p.white_key, p.key_label) > 3.0);
        }
    }
}
