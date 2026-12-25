//! Die Datei des Samplers in seinem Fenster (ADR 0077): Name, Wellenform mit ziehbarem Anfang und
//! Ende, dazu "Datei wählen" und "Grundton erkennen". Dateien lassen sich darauf ablegen.
//!
//! Wie [`crate::popup::eq_plot`] hält die Ansicht keine eigene Wahrheit: jede Änderung geht als
//! [`SampleEvent`] an die Shell und kommt als [`SampleView::set_value`] zurück.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    Bounds, Context, DispatchPhase, EventEmitter, ExternalPaths, Hsla, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels,
    Render, Styled, TextOverflow, Window, canvas, div, fill, point, px, size,
};
use rustdaw_model::AssetId;

use crate::design::{FIELD_RADIUS, FONT_CHIP, FONT_SMALL};
use crate::dnd::DragPayload;
use crate::fx_look::{CARD_PAD, ITEM_GAP, SAMPLE_H};
use crate::popup::fx_layout::surface;
use crate::song::asset_peaks::resample;
use crate::theme::Theme;

/// Indizes der Reglertabelle, die in der Wellenform stehen.
pub const START: usize = 3;
/// Siehe [`START`].
pub const END: usize = 4;
/// Siehe [`START`].
pub const LOOP_START: usize = 5;
/// Abspielart, 2 ist die Schleife.
const MODE: usize = 0;

/// Höhe der Kopfzeile.
const HEAD_H: f32 = 24.0;
/// Höhe der Wellenform.
const WAVE_H: f32 = SAMPLE_H - HEAD_H - ITEM_GAP - 2.0 * CARD_PAD - 2.0;
/// So nah muss die Maus einem Griff sein, in Pixeln.
const GRAB: f32 = 9.0;
/// Kleinster Abstand von Anfang und Ende, Anteil der Datei.
const LEAST: f32 = 0.002;
/// Breite eines Balkens samt Lücke.
const BAR: f32 = 2.0;

/// Was die Ansicht der Shell meldet.
#[derive(Clone, Debug, PartialEq)]
pub enum SampleEvent {
    /// Ein Regler (Index der Tabelle) hat einen neuen Wert.
    Param {
        /// Index des Reglers.
        index: usize,
        /// Neuer Wert, ein Anteil der Datei.
        value: f32,
    },
    /// "Datei wählen".
    Pick,
    /// "Grundton erkennen".
    Detect,
    /// Dateien wurden abgelegt.
    Files(Vec<PathBuf>),
}

/// Welche Datei der Sampler spielt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SampleFile {
    /// Kennung in der Datei Tabelle, `None` ohne Datei.
    pub asset: Option<AssetId>,
    /// Dateiname.
    pub name: String,
    /// Ob die Datei sich lesen ließ.
    pub found: bool,
}

/// Nächster Griff an der Stelle `at` (Anteil) in Reichweite `reach`, von `handles` als Index und
/// Lage. Liegen zwei übereinander, gewinnt der, der sich von dort wegziehen lässt.
pub fn hit(handles: &[(usize, f32)], at: f32, reach: f32) -> Option<usize> {
    let near = |(_, pos): &&(usize, f32)| (pos - at).abs() <= reach;
    let far = |index: usize| usize::from(index == END && at < 0.5 || index == START && at >= 0.5);
    let order = |a: &(usize, f32), b: &(usize, f32)| {
        let distance = (a.1 - at).abs().total_cmp(&(b.1 - at).abs());
        distance.then(far(a.0).cmp(&far(b.0)))
    };
    let handle = handles.iter().filter(near).min_by(|a, b| order(a, b));
    handle.map(|(index, _)| *index)
}

/// Der erlaubte Wert für einen Griff: Anfang vor Ende, die Schleife dazwischen.
pub fn limit(index: usize, value: f32, (start, end): (f32, f32)) -> f32 {
    let value = if value.is_finite() { value } else { 0.0 };
    let (min, max) = match index {
        START => (0.0, end - LEAST),
        END => (start + LEAST, 1.0),
        _ => (0.0, end - LEAST),
    };
    value.clamp(min.clamp(0.0, 1.0), max.max(min).clamp(0.0, 1.0))
}

/// Die Ansicht, siehe Moduldoku.
pub struct SampleView {
    theme: Theme,
    width: f32,
    file: SampleFile,
    peaks: Vec<f32>,
    /// Balken für die aktuelle Breite.
    bars: Vec<f32>,
    /// Anfang, Ende, Anfang der Schleife und ob sie läuft.
    marks: (f32, f32, f32, bool),
    drag: Option<usize>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl EventEmitter<SampleEvent> for SampleView {}

impl SampleView {
    /// Ansicht ohne Datei zu den Werten der Reglertabelle.
    pub fn new(values: &[f32], theme: Theme) -> Self {
        let mut view = Self {
            theme,
            width: 0.0,
            file: SampleFile::default(),
            peaks: Vec::new(),
            bars: Vec::new(),
            marks: (0.0, 1.0, 0.0, false),
            drag: None,
            bounds: Rc::default(),
        };
        for (index, value) in values.iter().enumerate() {
            view.store(index, *value);
        }
        view
    }

    fn store(&mut self, index: usize, value: f32) {
        match index {
            START => self.marks.0 = value,
            END => self.marks.1 = value,
            LOOP_START => self.marks.2 = value,
            MODE => self.marks.3 = value >= 1.5,
            _ => {}
        }
    }

    /// Ein Regler hat einen neuen Wert.
    pub fn set_value(&mut self, index: usize, value: f32, cx: &mut Context<Self>) {
        let before = self.marks;
        self.store(index, value);
        if self.marks != before {
            cx.notify();
        }
    }

    /// Farben des Themes.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    /// Breite der Fläche in Pixeln.
    pub fn set_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if self.width != width {
            self.width = width;
            self.fit();
            cx.notify();
        }
    }

    /// Die gezeigte Datei.
    pub fn file(&self) -> &SampleFile {
        &self.file
    }

    /// Zeigt eine andere Datei mit ihren Spitzenwerten.
    pub fn set_file(&mut self, file: SampleFile, peaks: Vec<f32>, cx: &mut Context<Self>) {
        self.file = file;
        self.peaks = peaks;
        self.fit();
        cx.notify();
    }

    /// Rechnet die Balken für die Breite, die lauteste Stelle füllt die Höhe.
    fn fit(&mut self) {
        let columns = (self.inner_w() / BAR).max(1.0) as usize;
        resample(&self.peaks, 0.0, 1.0, columns, &mut self.bars);
        let top = self.bars.iter().fold(0.0f32, |a, b| a.max(*b));
        if top > 1e-4 {
            self.bars.iter_mut().for_each(|b| *b /= top);
        }
    }

    fn inner_w(&self) -> f32 {
        (self.width - 2.0 * CARD_PAD - 2.0).max(1.0)
    }

    fn handles(&self) -> Vec<(usize, f32)> {
        let (start, end, loop_start, looped) = self.marks;
        let mut out = vec![(START, start), (END, end)];
        if looped {
            out.push((LOOP_START, loop_start));
        }
        out
    }

    fn share(&self, x: Pixels) -> f32 {
        let bounds = self.bounds.get();
        let width = f32::from(bounds.size.width).max(1.0);
        (f32::from(x) - f32::from(bounds.origin.x)) / width
    }

    fn on_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let width = f32::from(self.bounds.get().size.width).max(1.0);
        self.drag = hit(&self.handles(), self.share(event.position.x), GRAB / width);
        cx.notify();
    }

    fn on_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(index) = self.drag else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.on_up(cx);
            return;
        }
        let (start, end, ..) = self.marks;
        let value = limit(index, self.share(event.position.x), (start, end));
        cx.emit(SampleEvent::Param { index, value });
    }

    fn on_up(&mut self, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            cx.notify();
        }
    }

    fn button(
        &self,
        id: &'static str,
        label: &'static str,
        event: SampleEvent,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        div()
            .id(id)
            .debug_selector(move || id.into())
            .flex()
            .flex_none()
            .items_center()
            .h(px(HEAD_H))
            .px(px(8.0))
            .rounded(px(FIELD_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border))
            .bg(Hsla::from(t.control))
            .text_size(px(FONT_CHIP))
            .cursor_pointer()
            .hover(move |s| s.border_color(Hsla::from(t.border_strong)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(event.clone());
                }),
            )
            .child(label)
    }

    /// Was statt der Wellenform steht, `None`, wenn es eine gibt.
    fn hint(&self) -> Option<&'static str> {
        match (self.file.asset, self.file.found) {
            (None, _) => Some("Audio Datei hierher ziehen oder wählen"),
            (Some(_), false) => Some("Datei fehlt, die Spur bleibt still"),
            _ => None,
        }
    }

    fn wave(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = self.theme;
        let (start, end, loop_start, looped) = self.marks;
        let bars = self.bars.clone();
        let cell = Rc::clone(&self.bounds);
        let drag = self.drag;
        let entity = cx.entity();
        canvas(
            |_, _, _| (),
            move |bounds, (), window: &mut Window, _| {
                cell.set(bounds);
                let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let mut rect = |x: f32, y: f32, w: f32, h: f32, color: Hsla| {
                    let r = Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
                    window.paint_quad(fill(r, color));
                };
                let accent = Hsla::from(t.accent);
                let idle = Hsla::from(t.text_dim).opacity(0.45);
                if looped && end > loop_start {
                    let from = x0 + loop_start * w;
                    rect(from, y0, (end - loop_start) * w, h, accent.opacity(0.10));
                }
                let count = bars.len().max(1) as f32;
                for (i, bar) in bars.iter().enumerate() {
                    let at = (i as f32 + 0.5) / count;
                    let tall = (bar * (h - 4.0)).max(1.0);
                    let color = if (start..=end).contains(&at) {
                        accent
                    } else {
                        idle
                    };
                    let x = x0 + i as f32 * w / count;
                    rect(x, y0 + (h - tall) / 2.0, BAR - 0.5, tall, color);
                }
                let strong = Hsla::from(t.text);
                let mut handle = |index: usize, at: f32, flag: f32| {
                    let wide = if drag == Some(index) { 2.0 } else { 1.0 };
                    let x = x0 + at * w;
                    rect(x - wide / 2.0, y0, wide, h, strong);
                    // Die Fahne zeigt in den gespielten Bereich.
                    let left = if flag > 0.0 { x } else { x - 7.0 };
                    let y = if index == LOOP_START {
                        y0 + h - 9.0
                    } else {
                        y0
                    };
                    rect(
                        left,
                        y,
                        7.0,
                        9.0,
                        if index == LOOP_START { accent } else { strong },
                    );
                };
                if looped {
                    handle(LOOP_START, loop_start, 1.0);
                }
                handle(START, start, 1.0);
                handle(END, end, -1.0);
                if drag.is_none() {
                    return;
                }
                let moved = entity.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        moved.update(cx, |this, cx| this.on_move(event, cx));
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        entity.update(cx, |this, cx| this.on_up(cx));
                    }
                });
            },
        )
        .size_full()
    }
}

impl Render for SampleView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let name = if self.file.asset.is_some() {
            self.file.name.clone()
        } else {
            "Keine Datei".to_owned()
        };
        let detect = (self.file.asset.is_some() && self.file.found).then(|| {
            self.button(
                "sample-detect",
                "Grundton erkennen",
                SampleEvent::Detect,
                cx,
            )
        });
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(ITEM_GAP))
            .h(px(HEAD_H))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_overflow(TextOverflow::Truncate("…".into()))
                    .text_size(px(FONT_CHIP))
                    .child(name),
            )
            .children(detect)
            .child(self.button("sample-pick", "Datei wählen", SampleEvent::Pick, cx));
        let hint = self.hint();
        let body = div()
            .id("sample-wave")
            .debug_selector(|| "sample-wave".into())
            .flex()
            .items_center()
            .justify_center()
            .h(px(WAVE_H))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, _, cx| this.on_down(event, cx)),
            );
        let body = match hint {
            Some(text) => body
                .text_size(px(FONT_SMALL))
                .text_color(Hsla::from(t.text_muted))
                .child(text),
            None => body.child(self.wave(cx)),
        };
        let accent = Hsla::from(t.accent);
        surface(self.width, SAMPLE_H, &t)
            .id("sample-view")
            .p(px(CARD_PAD))
            .gap(px(ITEM_GAP))
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.border_color(accent))
            .drag_over::<DragPayload>(move |s, _, _, _| s.border_color(accent))
            .on_drop(cx.listener(|_, paths: &ExternalPaths, _, cx| {
                cx.emit(SampleEvent::Files(paths.paths().to_vec()));
            }))
            .on_drop(cx.listener(|_, payload: &DragPayload, _, cx| {
                if let DragPayload::Files(paths) = payload {
                    cx.emit(SampleEvent::Files(paths.clone()));
                }
            }))
            .child(head)
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_handle_in_reach_is_taken() {
        let handles = [(START, 0.1), (END, 0.8), (LOOP_START, 0.4)];
        assert_eq!(hit(&handles, 0.11, 0.02), Some(START));
        assert_eq!(hit(&handles, 0.79, 0.02), Some(END));
        assert_eq!(hit(&handles, 0.41, 0.02), Some(LOOP_START));
        assert_eq!(hit(&handles, 0.6, 0.02), None);
        // Beide am Rand übereinander: der, der noch Platz hat.
        assert_eq!(hit(&[(START, 1.0), (END, 1.0)], 1.0, 0.02), Some(END));
        assert_eq!(hit(&[(START, 0.0), (END, 0.0)], 0.0, 0.02), Some(START));
    }

    #[test]
    fn start_stays_before_end_and_both_in_the_file() {
        assert_eq!(limit(START, 0.9, (0.0, 0.5)), 0.5 - LEAST);
        assert_eq!(limit(START, -3.0, (0.0, 0.5)), 0.0);
        assert_eq!(limit(END, 0.1, (0.3, 0.5)), 0.3 + LEAST);
        assert_eq!(limit(END, 7.0, (0.3, 0.5)), 1.0);
        assert_eq!(limit(LOOP_START, f32::NAN, (0.3, 0.5)), 0.0);
        for index in [START, END, LOOP_START] {
            assert!((0.0..=1.0).contains(&limit(index, 0.5, (1.0, 0.0))));
        }
    }
}
