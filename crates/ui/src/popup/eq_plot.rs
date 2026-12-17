//! Die Kurve des EQ Fensters mit Live Spektrum und greifbaren Knoten (ADR 0050).
//!
//! [`EqPlot`] ist eine eigene Ansicht: hinten das Spektrum des Platzes (Nachher gefüllt, auf
//! Wunsch Vorher als Linie, dazu eine Spitzenlinie), davor die Summenkurve des EQ und schwach
//! die Kurve jedes Bandes, ganz vorn ein Knoten je Band. Alle Rechnung steht in
//! [`crate::eq_view`], hier wird nur gezeichnet und die Maus ausgewertet.
//!
//! Bedienung: Ziehen ändert Frequenz und Gain, Mausrad oder Alt und Ziehen die Güte,
//! Doppelklick setzt den Gain auf 0 dB, Rechtsklick schaltet das Band ein oder aus. Die Ansicht
//! hält keine eigene Wahrheit: jede Änderung geht als [`EqPlotEvent`] an die Shell, die Werte,
//! Regler und Engine nachzieht, und kommt als [`EqPlot::set_value`] zurück.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    BorderStyle, Bounds, Context, DispatchPhase, EventEmitter, FontWeight, Hsla,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Render, ScrollDelta, Styled, Window, canvas, div, fill, point, px, quad,
    size,
};

use crate::design::{FONT_CHIP, FONT_SMALL};
use crate::eq_curve::{BandSetting, response_db_at};
use crate::eq_view::{
    FREQ_GRID, GAIN_GRID, SPEC_GRID, SPEC_MIN_DB, SpectrumSmoother, bins_to_columns, hit_node,
    node_pos, node_to_params, q_after_drag, q_after_wheel, tooltip, x_of_freq, y_of_gain,
    y_of_spec,
};
use crate::fx_params::{EQ_BANDS, eq_band_name};
use crate::fx_values::eq_settings;
use crate::link::SpectrumFrame;
use crate::theme::Theme;
use crate::widgets::checkbox::checkbox;
use crate::widgets::field_bg;

/// Breite der ganzen Ansicht in Pixeln (Rumpf des EQ Fensters).
pub const PLOT_W: f32 = crate::popup::effect_logic::EQ_WINDOW_W - 28.0;
/// Höhe der ganzen Ansicht in Pixeln.
pub const PLOT_H: f32 = 290.0;
/// Ränder für die Beschriftung: links Gain, rechts Spektrum, unten Frequenz.
const MARGIN_L: f32 = 34.0;
const MARGIN_R: f32 = 30.0;
const MARGIN_T: f32 = 8.0;
const MARGIN_B: f32 = 20.0;
/// Spalten des Spektrums und Stützpunkte der Kurven.
const COLUMNS: usize = 300;
/// Radius eines Knotens in Ruhe und beim Greifen.
const NODE_R: f32 = 6.0;
const NODE_R_ACTIVE: f32 = 8.0;
/// Ab so vielen Sekunden ohne Bild fällt das Spektrum auf den Boden.
const IDLE_S: f32 = 0.25;
/// Pixel je Rastschritt des Mausrads bei Trackpads.
const WHEEL_PIXELS_PER_NOTCH: f32 = 20.0;

/// Was die Ansicht der Shell meldet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EqPlotEvent {
    /// Ein EQ Parameter (Index der Engine) hat einen neuen Wert.
    Param {
        /// Engine Index, siehe [`crate::fx_params`].
        index: usize,
        /// Der neue Wert in der Einheit des Reglers.
        value: f32,
    },
}

impl EventEmitter<EqPlotEvent> for EqPlot {}

/// Ein laufendes Ziehen an einem Knoten.
#[derive(Clone, Copy, Debug)]
struct Drag {
    band: usize,
    /// Mausstelle und Güte beim Beginn des Alt Ziehens.
    anchor_y: f32,
    anchor_q: f32,
    alt: bool,
}

/// Die Kurve des EQ Fensters.
pub struct EqPlot {
    theme: Theme,
    bands: [BandSetting; EQ_BANDS],
    sample_rate: f32,
    /// Summenkurve und Kurve je Band in dB an [`COLUMNS`] Frequenzen, log verteilt.
    sum: Vec<f32>,
    each: Vec<Vec<f32>>,
    after: SpectrumSmoother,
    before: SpectrumSmoother,
    columns: Vec<f32>,
    show_before: bool,
    hold_peaks: bool,
    /// Zeit seit dem letzten Bild und seit der letzten Rechnung der Glätter.
    since_frame: f32,
    pending_dt: f32,
    drag: Option<Drag>,
    hover: Option<usize>,
    /// Die Grenzen der Ansicht aus dem letzten Zeichnen, für Mauskoordinaten.
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl EqPlot {
    /// Eine Ansicht auf die 20 EQ Werte (Reihenfolge der Engine).
    pub fn new(theme: Theme, values: &[f32]) -> Self {
        let bands = eq_settings(values);
        let mut plot = Self {
            theme,
            bands: std::array::from_fn(|i| bands[i]),
            sample_rate: crate::eq_curve::CURVE_RATE,
            sum: vec![0.0; COLUMNS],
            each: vec![vec![0.0; COLUMNS]; EQ_BANDS],
            after: SpectrumSmoother::new(COLUMNS),
            before: SpectrumSmoother::new(COLUMNS),
            columns: vec![SPEC_MIN_DB; COLUMNS],
            show_before: false,
            hold_peaks: true,
            since_frame: 0.0,
            pending_dt: 0.0,
            drag: None,
            hover: None,
            bounds: Rc::new(Cell::new(Bounds::default())),
        };
        plot.recompute();
        plot
    }

    /// Wechselt das Theme.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        if self.theme != theme {
            self.theme = theme;
            cx.notify();
        }
    }

    /// Ein Wert hat sich geändert (Regler, Schalter, Zurücksetzen): die Ansicht folgt.
    pub fn set_value(&mut self, index: usize, value: f32, cx: &mut Context<Self>) {
        if self.apply(index, value) {
            self.recompute();
            cx.notify();
        }
    }

    /// Alle Werte auf einmal, etwa beim Zurücksetzen.
    pub fn set_values(&mut self, values: &[f32], cx: &mut Context<Self>) {
        let bands = eq_settings(values);
        for (dst, src) in self.bands.iter_mut().zip(bands) {
            *dst = src;
        }
        self.recompute();
        cx.notify();
    }

    /// Schreibt den Wert in das Band. `true`, wenn sich etwas geändert hat.
    fn apply(&mut self, index: usize, value: f32) -> bool {
        if let Some(band) = index.checked_sub(EQ_BANDS * 3) {
            let on = value >= 0.5;
            return self.bands.get_mut(band).is_some_and(|b| {
                let changed = b.enabled != on;
                b.enabled = on;
                changed
            });
        }
        let Some(b) = self.bands.get_mut(index / 3) else {
            return false;
        };
        let slot = match index % 3 {
            0 => &mut b.freq,
            1 => &mut b.q,
            _ => &mut b.gain_db,
        };
        let changed = *slot != value;
        *slot = value;
        changed
    }

    /// Rechnet die Kurven neu, bei geänderten Bändern oder Abtastrate.
    fn recompute(&mut self) {
        let span = (crate::eq_curve::CURVE_MAX_HZ / crate::eq_curve::CURVE_MIN_HZ).ln();
        for i in 0..COLUMNS {
            let hz = crate::eq_curve::CURVE_MIN_HZ * (span * i as f32 / (COLUMNS - 1) as f32).exp();
            let mut total = 0.0;
            for (band, curve) in self.bands.iter().zip(self.each.iter_mut()) {
                let db = response_db_at(std::slice::from_ref(band), hz, self.sample_rate);
                total += db;
                if let Some(v) = curve.get_mut(i) {
                    *v = db;
                }
            }
            if let Some(v) = self.sum.get_mut(i) {
                *v = total;
            }
        }
    }

    /// Ein Takt der Shell: das neue Bild des Spektrums, oder keines. Die Glättung läuft in
    /// echter Zeit. Zeichnet nur neu, wenn sich etwas bewegt.
    pub fn tick(&mut self, frame: Option<&SpectrumFrame>, dt: f32, cx: &mut Context<Self>) {
        self.pending_dt += dt.max(0.0);
        match frame {
            Some(f) => {
                self.since_frame = 0.0;
                if f.sample_rate.is_finite()
                    && f.sample_rate >= 1000.0
                    && f.sample_rate != self.sample_rate
                {
                    self.sample_rate = f.sample_rate;
                    self.recompute();
                }
                bins_to_columns(&f.post_db, f.sample_rate, &mut self.columns);
                self.after.update(&self.columns, self.pending_dt);
                if self.show_before {
                    bins_to_columns(&f.pre_db, f.sample_rate, &mut self.columns);
                    self.before.update(&self.columns, self.pending_dt);
                }
                self.pending_dt = 0.0;
                cx.notify();
            }
            None => {
                self.since_frame += dt.max(0.0);
                if self.since_frame >= IDLE_S && !self.at_floor() {
                    self.columns.fill(SPEC_MIN_DB);
                    self.after.update(&self.columns, self.pending_dt);
                    self.before.update(&self.columns, self.pending_dt);
                    self.pending_dt = 0.0;
                    cx.notify();
                }
            }
        }
    }

    fn at_floor(&self) -> bool {
        self.after.at_floor() && self.before.at_floor()
    }

    /// Vergisst das Spektrum, etwa wenn das Fenster einen anderen Platz zeigt.
    pub fn clear_spectrum(&mut self, cx: &mut Context<Self>) {
        self.after.reset();
        self.before.reset();
        self.pending_dt = 0.0;
        cx.notify();
    }

    fn inner(&self) -> (f32, f32) {
        let b = self.bounds.get();
        (
            (f32::from(b.size.width) - MARGIN_L - MARGIN_R).max(1.0),
            (f32::from(b.size.height) - MARGIN_T - MARGIN_B).max(1.0),
        )
    }

    /// Mausstelle in Pixeln der Kurvenfläche.
    fn local(&self, p: gpui::Point<Pixels>) -> (f32, f32) {
        let b = self.bounds.get();
        (
            f32::from(p.x) - f32::from(b.origin.x) - MARGIN_L,
            f32::from(p.y) - f32::from(b.origin.y) - MARGIN_T,
        )
    }

    fn emit(&self, index: usize, value: f32, cx: &mut Context<Self>) {
        cx.emit(EqPlotEvent::Param { index, value });
    }

    fn on_down(&mut self, e: &MouseDownEvent, cx: &mut Context<Self>) {
        let (w, h) = self.inner();
        let pos = self.local(e.position);
        let Some(band) = hit_node(&self.bands, pos, w, h) else {
            return;
        };
        if e.click_count >= 2 {
            self.drag = None;
            self.set_and_emit(band * 3 + 2, 0.0, cx);
            return;
        }
        let q = self.bands.get(band).map_or(1.0, |b| b.q);
        self.drag = Some(Drag {
            band,
            anchor_y: pos.1,
            anchor_q: q,
            alt: e.modifiers.alt,
        });
        cx.notify();
    }

    fn on_right_down(&mut self, e: &MouseDownEvent, cx: &mut Context<Self>) {
        let (w, h) = self.inner();
        if let Some(band) = hit_node(&self.bands, self.local(e.position), w, h) {
            let on = self.bands.get(band).is_some_and(|b| b.enabled);
            self.set_and_emit(EQ_BANDS * 3 + band, f32::from(u8::from(!on)), cx);
        }
    }

    /// Schreibt den Wert in die Ansicht und meldet ihn der Shell, wenn er sich geändert hat.
    fn set_and_emit(&mut self, index: usize, value: f32, cx: &mut Context<Self>) {
        if self.apply(index, value) {
            self.recompute();
            self.emit(index, value, cx);
            cx.notify();
        }
    }

    fn on_move(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let (w, h) = self.inner();
        let pos = self.local(e.position);
        if let Some(mut d) = self.drag {
            if e.pressed_button != Some(MouseButton::Left) {
                self.drag = None;
                cx.notify();
                return;
            }
            if e.modifiers.alt {
                if !d.alt {
                    // Beim Wechsel zu Alt zählt der Weg ab hier.
                    d.alt = true;
                    d.anchor_y = pos.1;
                    d.anchor_q = self.bands.get(d.band).map_or(1.0, |b| b.q);
                    self.drag = Some(d);
                }
                let q = q_after_drag(d.anchor_q, pos.1 - d.anchor_y);
                self.set_and_emit(d.band * 3 + 1, q, cx);
            } else {
                d.alt = false;
                self.drag = Some(d);
                let edit = node_to_params(pos.0, pos.1, w, h);
                self.set_and_emit(d.band * 3, edit.freq, cx);
                self.set_and_emit(d.band * 3 + 2, edit.gain_db, cx);
            }
            return;
        }
        let over = hit_node(&self.bands, pos, w, h);
        if over != self.hover {
            self.hover = over;
            cx.notify();
        }
    }

    fn on_up(&mut self, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            cx.notify();
        }
    }

    fn on_scroll(&mut self, e: &gpui::ScrollEvent, cx: &mut Context<Self>) {
        let (w, h) = self.inner();
        let Some(band) = hit_node(&self.bands, self.local(e.position), w, h) else {
            return;
        };
        let notches = match e.delta {
            ScrollDelta::Lines(l) => l.y,
            ScrollDelta::Pixels(p) => f32::from(p.y) / WHEEL_PIXELS_PER_NOTCH,
        };
        let q = self.bands.get(band).map_or(1.0, |b| b.q);
        self.set_and_emit(band * 3 + 1, q_after_wheel(q, notches), cx);
    }

    /// Farbe des Bandes: die Spurpalette, damit die Knoten klar verschieden sind.
    fn band_color(&self, band: usize) -> Hsla {
        let n = self.theme.track_palette.len().max(1);
        Hsla::from(self.theme.track_palette[band % n])
    }
}

fn label(text: &'static str, color: Hsla) -> gpui::Div {
    div()
        .absolute()
        .flex()
        .justify_center()
        .w(px(32.0))
        .text_size(px(FONT_SMALL))
        .text_color(color)
        .child(text)
}

/// Streckenzug durch `points` (Pixel).
fn stroke(window: &mut Window, width: f32, points: impl IntoIterator<Item = (f32, f32)>, c: Hsla) {
    let mut path = gpui::PathBuilder::stroke(px(width));
    for (i, (x, y)) in points.into_iter().enumerate() {
        let p = point(px(x), px(y));
        if i == 0 {
            path.move_to(p);
        } else {
            path.line_to(p);
        }
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, c);
    }
}

/// Gefüllte Fläche unter `points` bis zur Linie `floor_y`.
fn area(window: &mut Window, points: &[(f32, f32)], floor_y: f32, c: Hsla) {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return;
    };
    let mut path = gpui::PathBuilder::fill();
    path.move_to(point(px(first.0), px(floor_y)));
    for &(x, y) in points {
        path.line_to(point(px(x), px(y)));
    }
    path.line_to(point(px(last.0), px(floor_y)));
    path.line_to(point(px(first.0), px(floor_y)));
    if let Ok(path) = path.build() {
        window.paint_path(path, c);
    }
}

impl Render for EqPlot {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let (iw, ih) = (PLOT_W - MARGIN_L - MARGIN_R, PLOT_H - MARGIN_T - MARGIN_B);
        let muted = Hsla::from(t.text_muted);
        let entity = cx.entity();
        let bounds_cell = Rc::clone(&self.bounds);
        let dragging = self.drag.is_some();
        let colors: Vec<Hsla> = (0..EQ_BANDS).map(|b| self.band_color(b)).collect();
        let bands = self.bands;
        let sum = self.sum.clone();
        let each = self.each.clone();
        let after = self.after.levels().to_vec();
        let before = if self.show_before {
            self.before.levels().to_vec()
        } else {
            Vec::new()
        };
        let peaks = if self.hold_peaks {
            self.after.peaks().to_vec()
        } else {
            Vec::new()
        };
        let active = self.drag.map(|d| d.band).or(self.hover);
        let (bg, grid, accent, text) = (
            field_bg(&t),
            Hsla::from(t.border),
            Hsla::from(t.accent),
            Hsla::from(t.text),
        );
        let dim = Hsla::from(t.text_dim);
        let surface = canvas(
            |_, _, _| (),
            move |bounds, (), window: &mut Window, _| {
                bounds_cell.set(bounds);
                let (ox, oy) = (
                    f32::from(bounds.origin.x) + MARGIN_L,
                    f32::from(bounds.origin.y) + MARGIN_T,
                );
                let (w, h) = (
                    f32::from(bounds.size.width) - MARGIN_L - MARGIN_R,
                    f32::from(bounds.size.height) - MARGIN_T - MARGIN_B,
                );
                window.paint_quad(fill(bounds, bg).corner_radii(px(4.0)));
                let inner = Bounds::new(point(px(ox), px(oy)), size(px(w), px(h)));
                window.paint_quad(fill(inner, bg.opacity(0.6)));
                let line = |window: &mut Window, x: f32, y: f32, lw: f32, lh: f32, c: Hsla| {
                    let r = Bounds::new(point(px(x), px(y)), size(px(lw), px(lh)));
                    window.paint_quad(fill(r, c));
                };
                for (hz, _) in FREQ_GRID {
                    line(window, ox + x_of_freq(hz, w), oy, 1.0, h, grid.opacity(0.7));
                }
                for (db, _) in GAIN_GRID {
                    let strong = db == 0.0;
                    let c = if strong { grid } else { grid.opacity(0.5) };
                    line(window, ox, oy + y_of_gain(db, h), w, 1.0, c);
                }
                let cols_x = |i: usize| ox + w * i as f32 / (COLUMNS - 1) as f32;
                // Spektrum Nachher: Fläche und Rand.
                let pts: Vec<(f32, f32)> = after
                    .iter()
                    .enumerate()
                    .map(|(i, &db)| (cols_x(i), oy + y_of_spec(db, h)))
                    .collect();
                area(window, &pts, oy + h, accent.opacity(0.22));
                stroke(window, 1.0, pts.iter().copied(), accent.opacity(0.7));
                if !before.is_empty() {
                    stroke(
                        window,
                        1.0,
                        before
                            .iter()
                            .enumerate()
                            .map(|(i, &db)| (cols_x(i), oy + y_of_spec(db, h))),
                        text.opacity(0.55),
                    );
                }
                if !peaks.is_empty() {
                    stroke(
                        window,
                        1.0,
                        peaks
                            .iter()
                            .enumerate()
                            .filter(|(_, db)| **db > SPEC_MIN_DB + 0.5)
                            .map(|(i, &db)| (cols_x(i), oy + y_of_spec(db, h))),
                        accent.opacity(0.9),
                    );
                }
                // Kurve je Band, schwach, und die Summe.
                for (band, curve) in each.iter().enumerate() {
                    let on = bands.get(band).is_some_and(|b| b.enabled);
                    let gain = bands.get(band).map_or(0.0, |b| b.gain_db);
                    if !on || gain.abs() < 0.05 {
                        continue;
                    }
                    let c = colors.get(band).copied().unwrap_or(text);
                    stroke(
                        window,
                        1.0,
                        curve
                            .iter()
                            .enumerate()
                            .map(|(i, &db)| (cols_x(i), oy + y_of_gain(db, h))),
                        c.opacity(0.45),
                    );
                }
                stroke(
                    window,
                    2.0,
                    sum.iter()
                        .enumerate()
                        .map(|(i, &db)| (cols_x(i), oy + y_of_gain(db, h))),
                    text,
                );
                // Knoten.
                for (band, b) in bands.iter().enumerate() {
                    let (nx, ny) = node_pos(b, w, h);
                    let r = if active == Some(band) {
                        NODE_R_ACTIVE
                    } else {
                        NODE_R
                    };
                    let c = colors.get(band).copied().unwrap_or(text);
                    let node = Bounds::new(
                        point(px(ox + nx - r), px(oy + ny - r)),
                        size(px(2.0 * r), px(2.0 * r)),
                    );
                    let (inside, ring) = if b.enabled { (c, text) } else { (bg, dim) };
                    window.paint_quad(quad(
                        node,
                        px(r),
                        inside,
                        px(1.5),
                        ring,
                        BorderStyle::default(),
                    ));
                }
                if !dragging {
                    return;
                }
                // Beim Ziehen hört die Ansicht Bewegung und Loslassen im ganzen Fenster ab.
                let moved = entity.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        moved.update(cx, |this, cx| this.on_move(event, cx));
                    }
                });
                let released = entity.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        released.update(cx, |this, cx| this.on_up(cx));
                    }
                });
            },
        )
        .absolute()
        .size_full();

        let mut root = div()
            .id("eq-plot")
            .relative()
            .flex_none()
            .w(px(PLOT_W))
            .h(px(PLOT_H))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| this.on_down(e, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &MouseDownEvent, _, cx| this.on_right_down(e, cx)),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| this.on_move(e, cx)))
            .on_scroll(cx.listener(|this, e: &gpui::ScrollEvent, _, cx| this.on_scroll(e, cx)))
            .child(surface);
        for (hz, text_) in FREQ_GRID {
            root = root.child(
                label(text_, muted)
                    .left(px(MARGIN_L + x_of_freq(hz, iw) - 16.0))
                    .top(px(PLOT_H - MARGIN_B + 4.0)),
            );
        }
        for (db, text_) in GAIN_GRID {
            root = root.child(
                label(text_, muted)
                    .left(px(0.0))
                    .w(px(MARGIN_L - 4.0))
                    .justify_end()
                    .top(px(MARGIN_T + y_of_gain(db, ih) - 7.0)),
            );
        }
        for (db, text_) in SPEC_GRID {
            root = root.child(
                label(text_, dim)
                    .left(px(PLOT_W - MARGIN_R + 4.0))
                    .w(px(MARGIN_R - 4.0))
                    .justify_start()
                    .top(px(MARGIN_T + y_of_spec(db, ih) - 7.0)),
            );
        }
        if let Some(band) = active
            && let Some(b) = self.bands.get(band)
        {
            let (nx, ny) = node_pos(b, iw, ih);
            // Der Hinweis liegt rechts vom Knoten, am rechten Rand links davon.
            let right_side = nx < iw * 0.6;
            let mut tip = div()
                .absolute()
                .top(px((MARGIN_T + ny - 30.0).max(2.0)))
                .px(px(6.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(Hsla::from(t.border_strong))
                .bg(Hsla::from(t.panel))
                .text_size(px(FONT_CHIP))
                .font_weight(FontWeight::MEDIUM)
                .text_color(text)
                .whitespace_nowrap()
                .child(tooltip(eq_band_name(band), b));
            tip = if right_side {
                tip.left(px(MARGIN_L + nx + 12.0))
            } else {
                tip.right(px(PLOT_W - MARGIN_L - nx + 12.0))
            };
            root = root.child(tip);
        }
        // Schalter und Hinweis über der Kurve.
        let entity = cx.entity();
        let before_on = self.show_before;
        let hold_on = self.hold_peaks;
        let toggles = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(14.0))
            .child(checkbox("eq-before", "Vorher", before_on, &t, {
                let entity = entity.clone();
                move |on, _, cx| {
                    entity.update(cx, |p, cx| {
                        p.show_before = on;
                        p.before.reset();
                        cx.notify();
                    });
                }
            }))
            .child(checkbox("eq-peaks", "Spitzen", hold_on, &t, {
                move |on, _, cx| {
                    entity.update(cx, |p, cx| {
                        p.hold_peaks = on;
                        cx.notify();
                    });
                }
            }))
            .child(
                div()
                    .flex_1()
                    .text_size(px(FONT_SMALL))
                    .text_color(muted)
                    .whitespace_nowrap()
                    .child("Ziehen: Frequenz und Gain · Rad oder Alt+Ziehen: Güte · Doppelklick: 0 dB · Rechtsklick: an/aus"),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(toggles)
            .child(root)
    }
}
