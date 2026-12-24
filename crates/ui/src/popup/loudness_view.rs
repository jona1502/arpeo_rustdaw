//! Die Anzeige im Fenster "Loudness" (ADR 0076).
//!
//! Alle Rechnung steht in [`crate::loudness`], hier wird nur gezeichnet und die Maus ausgewertet.
//! Wie bei Tune hält die Ansicht keine eigene Wahrheit: jede Änderung geht als [`LoudnessEvent`]
//! an die Shell. Messwerte reicht die Shell herein, solange das Fenster offen ist, ohne neue
//! zeichnet nichts neu.

use gpui::{
    AnyElement, App, Bounds, Context, Div, EventEmitter, FontWeight, Hsla, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels, Point, Render, Styled, Window,
    canvas, div, fill, point, prelude::FluentBuilder, px, relative, size,
};
use rustdaw_model::{TempoMap, Tick};

use crate::design::{FIELD_RADIUS, FONT_CHIP, FONT_LABEL, FONT_TIME};
use crate::fx_look::{CARD_PAD, GAP, SIMPLE_W, SWITCH_H, TITLE_H, span_w};
use crate::loudness::{
    Column, DISTRIBUTION_BINS, GRAPH_FLOOR, GRAPH_TOP, KEEP, Light, LoudnessFrame, Marker,
    SongLoudness, Target, columns, height, markers, place, reading,
};
use crate::mixer::view::NameTip;
use crate::popup::fx_layout::{small, surface, switch};
use crate::theme::{Color, Theme};
use crate::widgets::floating::Floating as _;

/// Höhe der einfachen Ansicht: Karten, Knöpfe und die Zeile zum ganzen Song.
pub const SIMPLE_H: f32 = SIMPLE_CARD_H + GAP + SWITCH_H + GAP + LINE_H;
/// Höhe der Anzeige in der erweiterten Ansicht: Karten, Verlauf und die übrigen Werte.
pub const FULL_H: f32 = CARD_H + GAP + GRAPH_H + GAP + VALUES_H;

const SIMPLE_CARD_H: f32 = 148.0;
const LINE_H: f32 = 22.0;
const CARD_H: f32 = 128.0;
const GRAPH_H: f32 = 200.0;
const VALUES_H: f32 = 60.0;
/// Breite der Karte mit der Spitze in der einfachen Ansicht.
const PEAK_W: f32 = 318.0;
/// Breite der Verteilung und des Verlaufs daneben.
const SPREAD_W: f32 = 150.0;
const TRACE_W: f32 = span_w(4) - GAP - SPREAD_W;
/// Rand links im Verlauf für die Skala, unten für die Takte.
const SCALE_W: f32 = 26.0;
const BARS_H: f32 = 16.0;
/// Zeichenfläche des Verlaufs.
const PLOT_W: f32 = TRACE_W - 2.0 - 2.0 * CARD_PAD - SCALE_W;
const PLOT_H: f32 = GRAPH_H - 2.0 - 2.0 * CARD_PAD - SWITCH_H - 6.0 - BARS_H;
/// Breite einer Markierung samt Rand zum Treffen.
const MARKER_W: f32 = 11.0;
/// Schrift der großen Zahl.
const FONT_PEAK: f32 = 60.0;
/// Linien der Skala in LUFS.
const GRID: [f32; 4] = [-10.0, -20.0, -30.0, -40.0];

/// Was die Ansicht der Shell meldet.
#[derive(Clone, Debug, PartialEq)]
pub enum LoudnessEvent {
    /// Ein Regler (Index der Engine) hat einen neuen Wert.
    Param {
        /// Engine Index.
        index: usize,
        /// Der neue Wert.
        value: f32,
    },
    /// Rechtsklick auf einen Regler: das Menü "MIDI zuweisen" (ADR 0071).
    Menu {
        /// Engine Index.
        index: usize,
        /// Stelle im Fenster.
        at: Point<Pixels>,
    },
    /// Alle Messwerte verwerfen.
    Reset,
    /// Den ganzen Song offline messen.
    Measure,
    /// Diese Messung abbrechen.
    Abort,
    /// An eine Stelle im Song springen, ohne die Messwerte zu verlieren.
    Jump(Tick),
}

impl EventEmitter<LoudnessEvent> for LoudnessView {}

/// Stand der Messung des ganzen Songs.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum SongState {
    /// Nicht gemessen.
    #[default]
    Idle,
    /// Läuft, Anteil von 0 bis 1.
    Running(f32),
    /// Fertig. `stale`, wenn der Song danach geändert wurde.
    Done {
        /// Das Ergebnis.
        result: SongLoudness,
        /// Ob es nicht mehr zum Song passt.
        stale: bool,
    },
    /// Fehlgeschlagen, mit Meldung.
    Failed(String),
}

/// Was der Verlauf vom Song braucht.
#[derive(Clone, Debug, PartialEq)]
pub struct SongInfo {
    /// Für die Takte.
    pub map: TempoMap,
    /// Ende des Songs.
    pub end: Tick,
    /// Abspielstelle.
    pub playhead: Tick,
}

/// Der obere Teil des Fensters.
pub struct LoudnessView {
    theme: Theme,
    values: Vec<f32>,
    /// Ob der Messer auf dem Master sitzt.
    master: bool,
    simple: bool,
    frame: LoudnessFrame,
    song: Option<SongInfo>,
    whole: SongState,
}

/// Öffnet bei einem Rechtsklick auf `el` das MIDI Menü des Reglers `index`.
fn with_menu<E: InteractiveElement>(el: E, index: usize, cx: &Context<LoudnessView>) -> E {
    el.on_mouse_down(
        MouseButton::Right,
        cx.listener(move |_, e: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            let at = e.position;
            cx.emit(LoudnessEvent::Menu { index, at });
        }),
    )
}

impl LoudnessView {
    /// Eine Ansicht auf die Reglerwerte `values`.
    pub fn new(values: &[f32], master: bool, theme: Theme) -> Self {
        Self {
            theme,
            values: values.to_vec(),
            master,
            simple: false,
            frame: LoudnessFrame::default(),
            song: None,
            whole: SongState::Idle,
        }
    }

    /// Wechselt zwischen der einfachen und der erweiterten Ansicht.
    pub fn set_simple(&mut self, simple: bool, cx: &mut Context<Self>) {
        self.simple = simple;
        cx.notify();
    }

    /// Wechselt das Theme.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    /// Ein Reglerwert hat sich geändert.
    pub fn set_value(&mut self, index: usize, value: f32, cx: &mut Context<Self>) {
        if let Some(slot) = self.values.get_mut(index)
            && *slot != value
        {
            *slot = value;
            cx.notify();
        }
    }

    /// Neue Messwerte, `None` lässt die letzten stehen.
    pub fn set_frame(
        &mut self,
        frame: Option<LoudnessFrame>,
        song: SongInfo,
        cx: &mut Context<Self>,
    ) {
        if let Some(frame) = frame
            && self.frame != frame
        {
            self.frame = frame;
            cx.notify();
        }
        // Nur der Verlauf zeigt den Song, die Stellen der Spitzen brauchen die Tempo Karte.
        let old = self.song.as_ref();
        let same = old.is_some_and(|s| s.map == song.map && (self.simple || *s == song));
        if !same {
            self.song = Some(song);
            cx.notify();
        }
    }

    /// Der Stand der Messung des ganzen Songs.
    pub fn set_whole(&mut self, whole: SongState, cx: &mut Context<Self>) {
        if self.whole != whole {
            self.whole = whole;
            cx.notify();
        }
    }

    /// Die Messwerte.
    pub fn frame(&self) -> &LoudnessFrame {
        &self.frame
    }

    /// Der Stand der Messung des ganzen Songs.
    pub fn whole(&self) -> &SongState {
        &self.whole
    }

    fn target(&self) -> Target {
        Target::of(&self.values)
    }

    fn place(&self, tick: Tick) -> String {
        self.song
            .as_ref()
            .map_or_else(String::new, |s| place(&s.map, tick))
    }

    fn button(
        &self,
        id: &'static str,
        label: &'static str,
        event: LoudnessEvent,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        div().flex().flex_none().child(
            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex()
                .items_center()
                .h(px(SWITCH_H))
                .px(px(12.0))
                .rounded(px(FIELD_RADIUS))
                .border_1()
                .border_color(Hsla::from(t.border))
                .bg(Hsla::from(t.control))
                .cursor_pointer()
                .whitespace_nowrap()
                .text_size(px(FONT_CHIP))
                .font_weight(FontWeight::MEDIUM)
                .hover(|s| s.border_color(Hsla::from(t.border_strong)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |_, _: &MouseDownEvent, _, cx| cx.emit(event.clone())),
                )
                .child(label),
        )
    }

    /// Text, der beim Klick an eine Stelle im Song springt.
    fn jump(&self, id: &'static str, tick: Tick, cx: &Context<Self>) -> AnyElement {
        let t = self.theme;
        small(format!("bei {}", self.place(tick)), &t)
            .id(id)
            .debug_selector(move || id.into())
            .flex_none()
            .cursor_pointer()
            .text_size(px(FONT_CHIP))
            .text_color(Hsla::from(t.accent))
            .hover(|s| s.text_color(Hsla::from(t.text)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(LoudnessEvent::Jump(tick));
                }),
            )
            .into_any_element()
    }

    /// "Zurücksetzen" und "Werte behalten".
    fn actions(&self, cx: &Context<Self>) -> Div {
        let on = self.values.get(KEEP).is_some_and(|v| *v >= 0.5);
        let view = cx.entity();
        let keep = switch(
            KEEP,
            "Werte behalten",
            on,
            &self.theme,
            move |on: bool, _: &mut Window, cx: &mut App| {
                let value = f32::from(u8::from(on));
                view.update(cx, |_, cx| {
                    cx.emit(LoudnessEvent::Param { index: KEEP, value });
                });
            },
        );
        let theme = self.theme;
        let keep = div()
            .id("loudness-keep")
            .debug_selector(|| "loudness-keep".into())
            .flex_none()
            .w(px(116.0))
            .hint(move || NameTip("Start und Sprung beginnen keine neue Messung".into(), theme))
            .child(keep);
        div()
            .flex()
            .flex_none()
            .gap(px(8.0))
            .child(self.button("loudness-reset", "Zurücksetzen", LoudnessEvent::Reset, cx))
            .child(with_menu(keep, KEEP, cx))
    }

    /// Die große Zahl mit dem größten True Peak.
    fn peak_card(&self, width: f32, card_h: f32, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let target = self.target();
        let peak = self.frame.true_peak;
        let color = match peak {
            None => t.text_dim,
            Some(_) if target.is_over(peak) => t.meter_clip,
            Some(_) => t.text,
        };
        let number = div()
            .debug_selector(|| "loudness-peak".into())
            .flex()
            .items_baseline()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(FONT_PEAK))
                    .line_height(px(FONT_PEAK + 4.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(Hsla::from(color))
                    .child(reading(peak)),
            )
            .child(
                div()
                    .text_size(px(FONT_LABEL))
                    .text_color(Hsla::from(t.text_muted))
                    .child("dBTP"),
            );
        let over = target.is_over(peak);
        let below = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(FONT_CHIP))
                    .text_color(Hsla::from(if over { t.meter_clip } else { t.text_muted }))
                    .child(target.peak_text(peak)),
            )
            .children(
                self.frame
                    .peak_tick
                    .filter(|_| peak.is_some())
                    .map(|tick| self.jump("loudness-peak-place", tick, cx)),
            );
        surface(width, card_h, &t)
            .justify_between()
            .p(px(CARD_PAD + 2.0))
            .when(over, |d| d.border_color(Hsla::from(t.meter_clip)))
            .child(title("MAX TRUE PEAK", &t))
            .child(number)
            .child(below)
    }

    /// Integrierte Lautheit mit Ampel und Abstand zum Ziel.
    fn loudness_card(&self, width: f32, card_h: f32) -> Div {
        let t = self.theme;
        let target = self.target();
        let integrated = self.frame.integrated;
        let color = light_color(target.light(integrated), &t);
        surface(width, card_h, &t)
            .justify_between()
            .p(px(CARD_PAD + 2.0))
            .child(title("INTEGRATED", &t))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(FONT_TIME + 6.0))
                            .line_height(px(FONT_TIME + 10.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(Hsla::from(if integrated.is_some() {
                                t.text
                            } else {
                                t.text_dim
                            }))
                            .child(reading(integrated)),
                    )
                    .child(
                        div()
                            .text_size(px(FONT_CHIP))
                            .text_color(Hsla::from(t.text_muted))
                            .child("LUFS"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .child(
                        div()
                            .flex_none()
                            .size(px(11.0))
                            .rounded_full()
                            .bg(Hsla::from(color)),
                    )
                    .child(
                        div()
                            .whitespace_nowrap()
                            .text_size(px(FONT_CHIP))
                            .child(target.loudness_text(integrated)),
                    ),
            )
    }

    /// Knopf, Fortschritt oder Abbruch der Messung des ganzen Songs.
    fn measure_button(&self, cx: &Context<Self>) -> Div {
        match self.whole {
            SongState::Running(_) => {
                self.button("loudness-abort", "Abbrechen", LoudnessEvent::Abort, cx)
            }
            _ => self.button(
                "loudness-song",
                "Ganzen Song messen",
                LoudnessEvent::Measure,
                cx,
            ),
        }
    }

    fn progress(&self, fraction: f32) -> Div {
        let t = self.theme;
        div()
            .flex_1()
            .h(px(6.0))
            .rounded_full()
            .overflow_hidden()
            .bg(Hsla::from(t.meter_bg))
            .child(
                div()
                    .h_full()
                    .w(relative(fraction.clamp(0.0, 1.0)))
                    .bg(Hsla::from(t.accent)),
            )
    }

    /// Was die Messung des ganzen Songs sagt: Spitze, Stelle und Lautheit.
    fn whole_parts(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let t = self.theme;
        match &self.whole {
            SongState::Idle => {
                vec![small("Misst den Song ohne Abspielen", &t).into_any_element()]
            }
            SongState::Running(f) => vec![
                self.progress(*f).into_any_element(),
                small(format!("{} %", (f * 100.0).round() as u32), &t).into_any_element(),
            ],
            SongState::Failed(why) => vec![
                small(why.clone(), &t)
                    .overflow_hidden()
                    .text_color(Hsla::from(t.meter_clip))
                    .into_any_element(),
            ],
            SongState::Done { result, stale } => {
                let over = self.target().is_over(result.true_peak);
                let value = |text: String, color: Color| {
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .text_size(px(FONT_CHIP))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(Hsla::from(color))
                        .child(text)
                        .into_any_element()
                };
                let peak = value(
                    format!("{} dBTP", reading(result.true_peak)),
                    if over { t.meter_clip } else { t.text },
                );
                let place = result
                    .peak_tick
                    .map(|tick| self.jump("loudness-song-place", tick, cx));
                let lufs = value(format!("{} LUFS", reading(result.integrated)), t.text);
                let old = stale.then(|| small("vor der letzten Änderung", &t).into_any_element());
                [Some(peak), place, Some(lufs), old]
                    .into_iter()
                    .flatten()
                    .collect()
            }
        }
    }

    fn simple_body(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let cards = div()
            .flex()
            .gap(px(GAP))
            .child(self.peak_card(PEAK_W, SIMPLE_CARD_H, cx))
            .child(self.loudness_card(SIMPLE_W - GAP - PEAK_W, SIMPLE_CARD_H));
        let actions = div()
            .flex()
            .justify_between()
            .h(px(SWITCH_H))
            .child(self.actions(cx))
            .child(self.measure_button(cx));
        let whole = div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .h(px(LINE_H))
            .child(small("Ganzer Song", &t).flex_none())
            .children(self.whole_parts(cx));
        column().child(cards).child(actions).child(whole)
    }

    fn whole_card(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        surface(span_w(1), CARD_H, &t)
            .justify_between()
            .p(px(CARD_PAD + 2.0))
            .child(title("GANZER SONG", &t))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(8.0))
                    .gap_y(px(2.0))
                    .children(self.whole_parts(cx)),
            )
            .child(self.measure_button(cx))
    }

    /// Ende des Verlaufs: der Song, oder weiter, wenn darüber hinaus gemessen wurde.
    fn end(&self) -> Tick {
        let song = self.song.as_ref().map_or(0, |s| s.end.0);
        let traced = self.frame.trace.len() as u64 * crate::loudness::TRACE_TICKS;
        Tick(song.max(traced).max(1))
    }

    fn trace_card(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let end = self.end();
        let target = self.target();
        let x_of = |tick: Tick| PLOT_W * (tick.0 as f64 / end.0 as f64) as f32;
        let apart = (end.0 as f64 * f64::from(MARKER_W / PLOT_W)) as u64;
        let found = markers(&self.frame.trace, target, apart);
        let points = columns(&self.frame.trace, end, PLOT_W as usize);
        let playhead = self.song.as_ref().map(|s| x_of(s.playhead));
        let bars = self.bar_lines(end);
        let lines: Vec<f32> = bars.iter().map(|(tick, _)| x_of(*tick)).collect();
        let empty = points.iter().all(Option::is_none);
        let drawing = canvas(
            |_, _, _| (),
            move |bounds, (), window: &mut Window, _| {
                paint_trace(window, bounds, &t, target, &points, &lines, playhead);
            },
        )
        .size_full();
        let scale = GRID.map(|lufs| {
            small(format!("{lufs:.0}"), &t)
                .absolute()
                .left_0()
                .top(px(PLOT_H * (1.0 - height(lufs)) - 7.0))
                .line_height(px(14.0))
        });
        let names = bars.iter().map(|(tick, bar)| {
            small(bar.to_string(), &t)
                .absolute()
                .left(px(SCALE_W + x_of(*tick) + 3.0))
                .top(px(PLOT_H + 1.0))
                .line_height(px(BARS_H - 2.0))
        });
        let marks = found
            .iter()
            .enumerate()
            .map(|(i, m)| self.marker(i, *m, x_of(m.tick), cx));
        let plot = div()
            .relative()
            .flex_none()
            .w(px(PLOT_W + SCALE_W))
            .h(px(PLOT_H + BARS_H))
            .children(scale)
            .child(
                div()
                    .absolute()
                    .left(px(SCALE_W))
                    .top_0()
                    .w(px(PLOT_W))
                    .h(px(PLOT_H))
                    .overflow_hidden()
                    .rounded(px(4.0))
                    .bg(Hsla::from(t.meter_bg))
                    .child(drawing)
                    .children(marks)
                    .when(empty, |d| {
                        d.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(FONT_CHIP))
                                .text_color(Hsla::from(t.text_muted))
                                .child("Song abspielen, dann steht hier der Verlauf"),
                        )
                    }),
            )
            .children(names);
        let legend = |color: Hsla, thick: f32, text: &'static str| {
            div()
                .flex()
                .items_center()
                .gap(px(5.0))
                .child(div().w(px(12.0)).h(px(thick)).rounded(px(2.0)).bg(color))
                .child(small(text, &t))
        };
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .h(px(SWITCH_H))
            .mb(px(6.0))
            .child(
                div()
                    .flex()
                    .gap(px(14.0))
                    .child(legend(Hsla::from(t.accent), 3.0, "Kurzzeit"))
                    .child(legend(Hsla::from(t.accent).opacity(0.3), 9.0, "Momentan"))
                    .child(legend(Hsla::from(t.meter_clip), 9.0, "Über der Grenze")),
            )
            .child(self.actions(cx));
        surface(TRACE_W, GRAPH_H, &t)
            .p(px(CARD_PAD))
            .child(head)
            .child(plot)
    }

    /// Eine anklickbare Stelle über der Grenze.
    fn marker(&self, index: usize, m: Marker, x: f32, cx: &Context<Self>) -> AnyElement {
        let t = self.theme;
        let tip = format!("{} dBTP bei {}", reading(Some(m.peak)), self.place(m.tick));
        let red = Hsla::from(t.meter_clip);
        div()
            .id(("loudness-marker", index))
            .debug_selector(move || format!("loudness-marker-{index}"))
            .absolute()
            .left(px(x - MARKER_W / 2.0))
            .top_0()
            .w(px(MARKER_W))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .cursor_pointer()
            .hover(|s| s.bg(red.opacity(0.25)))
            .hint(move || NameTip(tip.clone().into(), t))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(LoudnessEvent::Jump(m.tick));
                }),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(7.0))
                    .h(px(9.0))
                    .rounded_b(px(3.0))
                    .bg(red),
            )
            .child(div().flex_1().w(px(1.0)).bg(red.opacity(0.45)))
            .into_any_element()
    }

    /// Beginn und Nummer der Takte, die eine Linie bekommen, höchstens etwa zehn.
    fn bar_lines(&self, end: Tick) -> Vec<(Tick, u32)> {
        let Some(song) = &self.song else {
            return Vec::new();
        };
        let bars = song.map.tick_to_barbeat(end).bar;
        let mut step = 1;
        while bars / step > 10 {
            step *= 2;
        }
        (1..=bars)
            .step_by(step as usize)
            .map(|bar| (song.map.bar_start_tick(bar), bar))
            .filter(|(tick, _)| tick.0 < end.0)
            .collect()
    }

    /// Wie oft welche Kurzzeit Lautheit vorkam, auf derselben Skala wie der Verlauf.
    fn spread_card(&self) -> Div {
        let t = self.theme;
        let counts = self.frame.distribution.clone();
        let target = self.target();
        let drawing = canvas(
            |_, _, _| (),
            move |bounds, (), window: &mut Window, _| {
                paint_spread(window, bounds, &t, target, &counts);
            },
        );
        surface(SPREAD_W, GRAPH_H, &t)
            .p(px(CARD_PAD))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(SWITCH_H))
                    .mb(px(6.0))
                    .child(small("Verteilung", &t)),
            )
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .h(px(PLOT_H))
                    .overflow_hidden()
                    .rounded(px(4.0))
                    .bg(Hsla::from(t.meter_bg))
                    .child(drawing.size_full()),
            )
            .child(
                small("Kurzzeit in LUFS", &t)
                    .mt(px(1.0))
                    .line_height(px(BARS_H - 2.0)),
            )
    }

    fn values_card(&self) -> Div {
        let t = self.theme;
        let f = &self.frame;
        let pair = |[l, r]: [Option<f32>; 2]| format!("{} / {}", reading(l), reading(r));
        let with_max = |now, max| format!("{} / {}", reading(now), reading(max));
        let cells = [
            (
                "Momentan / Max",
                with_max(f.momentary, f.max_momentary),
                "LUFS",
            ),
            ("Kurzzeit / Max", with_max(f.short, f.max_short), "LUFS"),
            ("Spanne (LRA)", reading(f.range), "LU"),
            ("True Peak L / R", pair(f.true_peaks), "dBTP"),
            ("Sample Peak L / R", pair(f.sample_peaks), "dBFS"),
            ("PLR", reading(f.plr), "LU"),
            ("PSR", reading(f.psr), "LU"),
        ];
        let cells = cells.map(|(name, value, unit)| {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(3.0))
                .child(small(name, &t))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(4.0))
                        .whitespace_nowrap()
                        .child(
                            div()
                                .text_size(px(FONT_LABEL))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(value),
                        )
                        .child(small(unit, &t)),
                )
        });
        surface(span_w(4), VALUES_H, &t)
            .flex_row()
            .items_center()
            .justify_between()
            .px(px(CARD_PAD + 4.0))
            .children(cells)
    }

    fn full_body(&self, cx: &mut Context<Self>) -> Div {
        let cards = div()
            .flex()
            .gap(px(GAP))
            .child(self.peak_card(span_w(2), CARD_H, cx))
            .child(self.loudness_card(span_w(1), CARD_H))
            .child(self.whole_card(cx));
        let graphs = div()
            .flex()
            .gap(px(GAP))
            .child(self.trace_card(cx))
            .child(self.spread_card());
        column()
            .child(cards)
            .child(graphs)
            .child(self.values_card())
    }

    /// Zeile für den Fuß des Fensters: was gemessen wird.
    pub fn source(&self) -> &'static str {
        if self.master {
            "Gemessen am Ausgang, wie die exportierte Datei"
        } else {
            "Gemessen an diesem Platz der Spur"
        }
    }
}

fn column() -> Div {
    div().flex().flex_none().flex_col().gap(px(GAP))
}

fn title(text: &'static str, t: &Theme) -> Div {
    small(text, t)
        .flex_none()
        .h(px(TITLE_H - 6.0))
        .font_weight(FontWeight::SEMIBOLD)
}

fn light_color(light: Light, t: &Theme) -> Color {
    match light {
        Light::Dark => t.text_dim,
        Light::Green => t.meter_ok,
        Light::Yellow => t.meter_warn,
        Light::Red => t.meter_clip,
    }
}

impl Render for LoudnessView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.simple {
            self.simple_body(cx)
        } else {
            self.full_body(cx)
        }
    }
}

/// Eine waagerechte Linie über die ganze Fläche in der Höhe `lufs`.
fn paint_level(window: &mut Window, bounds: Bounds<Pixels>, lufs: f32, color: Hsla) {
    let y = bounds.origin.y + bounds.size.height * (1.0 - height(lufs));
    let line = Bounds::new(point(bounds.origin.x, y), size(bounds.size.width, px(1.0)));
    window.paint_quad(fill(line, color));
}

/// Raster und Ziel, sie liegen im Verlauf und in der Verteilung auf gleicher Höhe.
fn paint_levels(window: &mut Window, bounds: Bounds<Pixels>, t: &Theme, target: Target) {
    for lufs in GRID {
        paint_level(window, bounds, lufs, Hsla::from(t.border));
    }
    if (GRAPH_FLOOR..GRAPH_TOP).contains(&target.lufs) {
        paint_level(window, bounds, target.lufs, Hsla::from(t.text).opacity(0.7));
    }
}

fn paint_trace(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    t: &Theme,
    target: Target,
    points: &[Option<Column>],
    bars: &[f32],
    playhead: Option<f32>,
) {
    let (left, top) = (bounds.origin.x, bounds.origin.y);
    let h = bounds.size.height;
    let upright = |x: f32, w: f32, color: Hsla| {
        fill(Bounds::new(point(left + px(x), top), size(px(w), h)), color)
    };
    for &x in bars {
        window.paint_quad(upright(x, 1.0, Hsla::from(t.border).opacity(0.6)));
    }
    let accent = Hsla::from(t.accent);
    for (x, column) in points.iter().enumerate() {
        let Some(column) = column else {
            continue;
        };
        let tall = h * column.momentary;
        let bar = Bounds::new(
            point(left + px(x as f32), top + h - tall),
            size(px(1.0), tall),
        );
        window.paint_quad(fill(bar, accent.opacity(0.3)));
    }
    paint_levels(window, bounds, t, target);
    // Eine Lücke ohne Messung trennt die Linie.
    let short = |c: &Option<Column>| c.and_then(|c| c.short);
    for run in points
        .iter()
        .enumerate()
        .map(|(x, c)| (x, short(c)))
        .collect::<Vec<_>>()
        .split(|(_, y)| y.is_none())
        .filter(|run| run.len() > 1)
    {
        let mut path = gpui::PathBuilder::stroke(px(2.0));
        for (i, (x, y)) in run.iter().enumerate() {
            let to = point(
                left + px(*x as f32 + 0.5),
                top + h * (1.0 - y.unwrap_or(0.0)),
            );
            if i == 0 {
                path.move_to(to);
            } else {
                path.line_to(to);
            }
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, accent);
        }
    }
    if let Some(x) = playhead {
        window.paint_quad(upright(x, 1.0, Hsla::from(t.playhead)));
    }
}

fn paint_spread(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    t: &Theme,
    target: Target,
    counts: &[u32],
) {
    let most = counts.iter().copied().max().unwrap_or(0).max(1) as f32;
    let h = bounds.size.height;
    for (i, &count) in counts.iter().enumerate().filter(|(_, c)| **c > 0) {
        let low = i as f32 - DISTRIBUTION_BINS as f32;
        if low < GRAPH_FLOOR {
            continue;
        }
        let (bottom, top) = (h * height(low), h * height(low + 1.0));
        let bar = Bounds::new(
            point(bounds.origin.x, bounds.origin.y + h - top),
            size(
                bounds.size.width * (0.94 * count as f32 / most),
                (top - bottom - px(0.5)).max(px(1.0)),
            ),
        );
        window.paint_quad(fill(bar, Hsla::from(t.accent).opacity(0.75)));
    }
    paint_levels(window, bounds, t, target);
}
