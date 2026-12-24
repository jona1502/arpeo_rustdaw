//! Das Akkord Panel als gpui Ansicht: erkannte Tonart, eine Zeile mit Akkordblöcken, die an der
//! Zeitleiste des Clips ausgerichtet ist, und darunter die Liste der Akkorde.
//!
//! Die Ansicht rechnet nichts selbst: Die Shell gibt ihr Stand, Anfrage und Tempo Karte, die
//! Blöcke kommen aus [`crate::chords::blocks`]. Ein Klick auf einen Block meldet dessen Anfang
//! als [`ChordsEvent::Seek`], die Shell setzt den Abspielkopf dorthin.

use std::path::Path;

use gpui::{
    Context, Div, EventEmitter, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Render, SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div, px, relative,
};
use rustdaw_model::{TempoMap, Tick};

use crate::chords::{ChordBlock, ChordPanel, ChordRequest, blocks, position_label};
use crate::design::{CHIP_RADIUS, FONT_LABEL, FONT_SMALL};
use crate::song::chord_import::ImportGrid;
use crate::theme::Theme;

/// Höhe der Blockzeile.
const LANE_H: f32 = 44.0;
/// Höhe einer Zeile der Liste.
const ROW_H: f32 = 22.0;

/// Was das Panel der Shell meldet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChordsEvent {
    /// Klick auf einen Block: Abspielkopf auf diesen Tick setzen.
    Seek(Tick),
    /// Die erkannten Akkorde in die Akkord Spur übernehmen, auf dieses Raster gezogen.
    Import(ImportGrid),
}

/// Ein anklickbares Feld in der Kopfzeile.
fn chip(theme: &Theme, id: &'static str, label: String) -> Stateful<Div> {
    div()
        .id(id)
        .px_2()
        .py_1()
        .rounded(px(CHIP_RADIUS))
        .cursor_pointer()
        .bg(Hsla::from(theme.control))
        .text_size(px(FONT_SMALL))
        .text_color(Hsla::from(theme.text))
        .child(label)
}

/// Das Akkord Panel.
pub struct ChordsView {
    theme: Theme,
    panel: ChordPanel,
    request: Option<ChordRequest>,
    tempo: TempoMap,
    blocks: Vec<ChordBlock>,
    grid: ImportGrid,
}

impl EventEmitter<ChordsEvent> for ChordsView {}

impl ChordsView {
    /// Leeres Panel ohne Clip.
    pub fn new(theme: Theme) -> Self {
        Self {
            theme,
            panel: ChordPanel::NoClip,
            request: None,
            tempo: TempoMap::default(),
            blocks: Vec::new(),
            grid: ImportGrid::default(),
        }
    }

    /// Wechselt das Farbschema.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    /// Ob `set_state` mit diesen Werten nichts ändern würde.
    pub fn is_current(
        &self,
        panel: &ChordPanel,
        request: Option<&ChordRequest>,
        tempo: &TempoMap,
    ) -> bool {
        self.panel == *panel && self.request.as_ref() == request && self.tempo == *tempo
    }

    /// Übernimmt Stand, Anfrage und Tempo Karte. Zeichnet nur bei einer Änderung neu.
    pub fn set_state(
        &mut self,
        panel: &ChordPanel,
        request: Option<&ChordRequest>,
        tempo: &TempoMap,
        cx: &mut Context<Self>,
    ) {
        if self.is_current(panel, request, tempo) {
            return;
        }
        self.panel = panel.clone();
        self.request = request.cloned();
        self.tempo = tempo.clone();
        self.blocks = match (&self.panel, &self.request) {
            (ChordPanel::Ready(report), Some(req)) => blocks(report, req, &self.tempo),
            _ => Vec::new(),
        };
        cx.notify();
    }

    fn message(&self, text: impl Into<SharedString>) -> impl IntoElement {
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(FONT_LABEL))
            .text_color(Hsla::from(self.theme.text_muted))
            .child(text.into())
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let file = self
            .request
            .as_ref()
            .and_then(|r| Path::new(&r.path).file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let key = match &self.panel {
            ChordPanel::Ready(report) => report
                .key
                .clone()
                .unwrap_or_else(|| "keine Tonart erkannt".to_string()),
            _ => String::new(),
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_4()
            .child(
                div()
                    .text_size(px(FONT_LABEL))
                    .text_color(Hsla::from(t.text))
                    .child(format!("Tonart: {key}")),
            )
            .child(
                div()
                    .text_size(px(FONT_SMALL))
                    .text_color(Hsla::from(t.text_muted))
                    .child(file),
            )
            .child(div().flex_1())
            .child(
                chip(&t, "chord-grid", format!("Raster: {}", self.grid.label())).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.grid = this.grid.toggled();
                        cx.notify();
                    }),
                ),
            )
            .child(
                chip(&t, "chord-import", "Als Akkord Spur übernehmen".to_string()).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| cx.emit(ChordsEvent::Import(this.grid))),
                ),
            )
    }

    fn lane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let (from, to) = self
            .request
            .as_ref()
            .map_or((0, 1), |r| (r.clip_start.0, r.clip_end.0));
        let span = to.saturating_sub(from).max(1) as f32;
        let items = self.blocks.iter().enumerate().map(|(i, b)| {
            let left = b.start.0.saturating_sub(from) as f32 / span;
            let width = b.end.0.saturating_sub(b.start.0) as f32 / span;
            let start = b.start;
            let known = b.label.is_some();
            div()
                .id(("chord-block", i))
                .absolute()
                .top_0()
                .h_full()
                .left(relative(left))
                .w(relative(width))
                .overflow_hidden()
                .px_1()
                .flex()
                .items_center()
                .rounded(px(CHIP_RADIUS))
                .border_1()
                .border_color(Hsla::from(t.surface))
                .cursor_pointer()
                .bg(Hsla::from(if known { t.accent } else { t.control }))
                .opacity(if known {
                    0.45 + 0.55 * b.confidence.clamp(0.0, 1.0)
                } else {
                    1.0
                })
                .text_size(px(FONT_LABEL))
                .text_color(Hsla::from(if known { t.on_accent } else { t.text_dim }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |_, _, _, cx| cx.emit(ChordsEvent::Seek(start))),
                )
                .child(b.label.clone().unwrap_or_else(|| "–".to_string()))
        });
        div()
            .relative()
            .flex_none()
            .w_full()
            .h(px(LANE_H))
            .rounded(px(CHIP_RADIUS))
            .bg(Hsla::from(t.panel))
            .children(items)
    }

    fn list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let rows = self.blocks.iter().enumerate().map(|(i, b)| {
            let start = b.start;
            div()
                .id(("chord-row", i))
                .flex()
                .flex_none()
                .items_center()
                .gap_3()
                .h(px(ROW_H))
                .px_2()
                .cursor_pointer()
                .text_size(px(FONT_SMALL))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |_, _, _, cx| cx.emit(ChordsEvent::Seek(start))),
                )
                .child(
                    div()
                        .w(px(48.0))
                        .text_color(Hsla::from(t.text_muted))
                        .child(position_label(&self.tempo, b.start)),
                )
                .child(
                    div()
                        .w(px(80.0))
                        .text_size(px(FONT_LABEL))
                        .text_color(Hsla::from(t.text))
                        .child(b.label.clone().unwrap_or_else(|| "kein Akkord".to_string())),
                )
                .child(
                    div()
                        .text_color(Hsla::from(t.text_dim))
                        .child(format!("{:.0} %", b.confidence.clamp(0.0, 1.0) * 100.0)),
                )
        });
        div()
            .id("chord-list")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .children(rows)
    }
}

impl Render for ChordsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let base = div()
            .flex()
            .flex_col()
            .size_full()
            .gap_2()
            .p_3()
            .bg(Hsla::from(self.theme.surface));
        match &self.panel {
            ChordPanel::NoClip => {
                base.child(self.message("Audio Clip wählen, um Akkorde zu sehen"))
            }
            ChordPanel::Analyzing => base.child(self.message("analysiere…")),
            ChordPanel::Failed(why) => {
                base.child(self.message(format!("Analyse nicht möglich: {why}")))
            }
            ChordPanel::Ready(_) if self.blocks.is_empty() => base
                .child(self.header(cx))
                .child(self.message("Keine Akkorde erkannt")),
            ChordPanel::Ready(_) => base
                .child(self.header(cx))
                .child(self.lane(cx))
                .child(self.list(cx)),
        }
    }
}
