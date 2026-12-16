//! Beat Seite nach den Entwürfen `docs/design/beatidee1.1.png` und `beatidee1.2.png`:
//! Werkzeugleiste, Seitenleiste mit Samples und Pattern Pool, Anordnung der Patterns oben und
//! der Editor mit den Reitern Steps, Piano Roll, Clips und Devices unten.
//!
//! Gezeigt wird nur, was das Modell heute kennt: die Zeilen des Step Grids (eine Schleife der
//! Engine mit 16 Steps) und die Piano Roll des gewählten MIDI Clips. Alles andere steht als
//! [`Placeholder`] gedämpft und ohne Wirkung da, der Hinweis beim Überfahren nennt den Grund.

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyView, App, AppContext as _, Context, Div, ElementId, Entity, Hsla, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Stateful, StatefulInteractiveElement, Styled,
    Subscription, Window, canvas, div, px,
};

use crate::assets::{Icon, icon};
use crate::beat::editor::{BeatUi, EditorTab, LOOP_PATTERN, Placeholder};
use crate::beat::layout::{
    ARRANGE_ROW_H, BARS, EDITOR_TABS_H, RULER_H, SIDEBAR_W, TOOLBAR_H, TRACK_COL_W, bar_x,
    playhead_x, split,
};
use crate::beat::preview::{MarkStyle, mark_style, step_marks};
use crate::design::{
    CHIP_H, CLIP_RADIUS, FONT_CHIP, FONT_LABEL, FONT_RULER, FONT_SMALL, FONT_TRACK, PLAYHEAD_W,
    TOOL_BUTTON_H, TOOL_BUTTON_W, TOOL_GAP, TOOL_RADIUS, TOOLSTRIP_PAD_X, TOOLSTRIP_SEP_H,
    TRACK_BUTTON, TRACK_SWATCH,
};
use crate::piano_roll::view::PianoRollView;
use crate::step_grid::StepGrid;
use crate::theme::{Color, TRACK_PALETTE_LEN, Theme};
use crate::timeline::toolstrip::ZoomDir;

/// Höhe des Sample Streifens unter den Step Pads.
const SAMPLE_STRIP_H: f32 = 56.0;
/// Höhe eines Eintrags in der Seitenleiste.
const SIDEBAR_ROW_H: f32 = 34.0;
/// Kantenlänge eines Punkts in der Block Vorschau.
const DOT: f32 = 4.0;
/// Höhe eines Strichs in der Block Vorschau.
const TICK_H: f32 = 9.0;
/// Höhe der Kopfzeile eines Pattern Blocks.
const BLOCK_HEAD_H: f32 = 18.0;

/// Farbe der Zeile `row` aus der Spurpalette.
pub fn row_color(theme: &Theme, row: usize) -> Color {
    theme.track_palette[row % TRACK_PALETTE_LEN]
}

/// Hinweis beim Überfahren eines Platzhalters.
struct Tip(&'static str, Theme);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.1;
        div()
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(TOOL_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border))
            .bg(Hsla::from(t.surface))
            .text_size(px(FONT_CHIP))
            .text_color(Hsla::from(t.text))
            .child(self.0)
    }
}

/// Baut den Hinweis eines Platzhalters für `.tooltip(...)`.
pub fn placeholder_tip(
    p: Placeholder,
    theme: Theme,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| cx.new(|_| Tip(p.tip(), theme)).into()
}

/// Ein gedämpftes Feld ohne Wirkung mit Rahmen, Text und auf Wunsch einem Pfeil, wie ein
/// Auswahlfeld des Entwurfs.
pub fn placeholder_field(
    id: impl Into<ElementId>,
    p: Placeholder,
    label: impl Into<SharedString>,
    chevron: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let t = *theme;
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .gap_2()
        .h(px(CHIP_H))
        .px_2()
        .rounded(px(TOOL_RADIUS))
        .border_1()
        .border_color(Hsla::from(t.border))
        .text_size(px(FONT_CHIP))
        .text_color(Hsla::from(t.text_dim))
        .child(label.into())
        .when(chevron, |d| {
            d.child(
                icon(Icon::ChevronDown)
                    .size(px(12.0))
                    .text_color(Hsla::from(t.text_dim)),
            )
        })
        .tooltip(placeholder_tip(p, t))
}

/// Ein kleiner gedämpfter Knopf ohne Wirkung (M, S, Rec).
pub fn placeholder_button(
    id: impl Into<ElementId>,
    p: Placeholder,
    label: &'static str,
    theme: &Theme,
) -> Stateful<Div> {
    let t = *theme;
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(TRACK_BUTTON))
        .rounded(px(4.0))
        .border_1()
        .border_color(Hsla::from(t.border))
        .text_size(px(FONT_SMALL))
        .text_color(Hsla::from(t.text_dim))
        .child(label)
        .tooltip(placeholder_tip(p, t))
}

/// Senkrechter Trenner in einer Leiste.
fn separator(t: &Theme) -> Div {
    div()
        .w(px(1.0))
        .h(px(TOOLSTRIP_SEP_H))
        .flex_none()
        .bg(Hsla::from(t.border))
}

/// Was die Seite pro Zeile zeichnet, aus dem Step Grid kopiert.
struct RowInfo {
    name: String,
    steps: Vec<bool>,
}

/// Die Beat Seite. Step Grid und Piano Roll gehören der Shell, die Seite hält nur Verweise und
/// ihren eigenen Zustand ([`BeatUi`]).
pub struct BeatPage {
    grid: Entity<StepGrid>,
    piano: Entity<PianoRollView>,
    theme: Theme,
    ui: BeatUi,
    /// Höhe unter der Werkzeugleiste aus dem letzten Bild.
    body_h: Rc<Cell<f32>>,
    /// Zeichnet neu, wenn das Step Grid sich ändert (Steps, Abspielkopf).
    _grid_changed: Subscription,
}

impl BeatPage {
    /// Beat Seite über Step Grid und Piano Roll der Shell.
    pub fn new(
        grid: Entity<StepGrid>,
        piano: Entity<PianoRollView>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Self {
        let grid_changed = cx.observe(&grid, |_, _, cx| cx.notify());
        Self {
            grid,
            piano,
            theme,
            ui: BeatUi::default(),
            body_h: Rc::new(Cell::new(0.0)),
            _grid_changed: grid_changed,
        }
    }

    /// Wechselt das Theme der Seite. Step Grid und Piano Roll bekommen ihr Theme von der Shell.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    /// Der sichtbare Reiter des Editors.
    pub fn tab(&self) -> EditorTab {
        self.ui.tab()
    }

    /// Ob die Seite gerade die Piano Roll zeichnet. Die Shell zeigt sie dann nicht zusätzlich im
    /// unteren Dock, eine Ansicht darf nur an einer Stelle hängen.
    pub fn shows_piano(&self) -> bool {
        self.ui.tab() == EditorTab::PianoRoll
    }

    /// Wechselt den Reiter und gibt dem neuen Inhalt den Tastaturfokus.
    fn select_tab(&mut self, tab: EditorTab, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ui.select_tab(tab) {
            return;
        }
        match tab {
            EditorTab::Steps => {
                let focus = self.grid.read(cx).focus_handle().clone();
                window.focus(&focus, cx);
            }
            EditorTab::PianoRoll => self.piano.update(cx, |piano, cx| piano.request_focus(cx)),
            EditorTab::Clips | EditorTab::Devices => {}
        }
        cx.notify();
    }

    /// Werkzeugleiste: Werkzeug, Raster, Zoom, Pattern und "Add to Song".
    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let zoom = |id: &'static str, glyph: Icon, dir: ZoomDir, cx: &mut Context<Self>| {
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .w(px(TOOL_BUTTON_H))
                .h(px(TOOL_BUTTON_H))
                .rounded(px(TOOL_RADIUS))
                .cursor_pointer()
                .hover(|s| s.bg(Hsla::from(t.control)))
                .child(icon(glyph).size(px(18.0)).text_color(Hsla::from(t.text)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.ui.zoom(dir) {
                        cx.notify();
                    }
                }))
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(TOOL_GAP))
            .h(px(TOOLBAR_H))
            .px(px(TOOLSTRIP_PAD_X))
            .bg(Hsla::from(t.toolstrip_bg))
            .border_b_1()
            .border_color(Hsla::from(t.border))
            .child(
                // Das einzige Werkzeug der Seite, immer aktiv.
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .w(px(TOOL_BUTTON_W))
                    .h(px(TOOL_BUTTON_H))
                    .rounded(px(TOOL_RADIUS))
                    .border_1()
                    .border_color(Hsla::from(t.accent))
                    .bg(Hsla::from(t.background.mix(t.accent, 18)))
                    .child(
                        icon(Icon::Pointer)
                            .size(px(18.0))
                            .text_color(Hsla::from(t.accent)),
                    ),
            )
            .child(separator(&t))
            .child(
                div()
                    .text_size(px(FONT_LABEL))
                    .text_color(Hsla::from(t.text))
                    .child("Snap"),
            )
            .child(
                // Steps sind Sechzehntel, das Raster der Seite steht fest.
                div()
                    .flex()
                    .items_center()
                    .h(px(CHIP_H))
                    .px_2()
                    .rounded(px(TOOL_RADIUS))
                    .border_1()
                    .border_color(Hsla::from(t.border))
                    .text_size(px(FONT_CHIP))
                    .text_color(Hsla::from(t.text_muted))
                    .child("1/16"),
            )
            .child(separator(&t))
            .child(zoom("beat-zoom-out", Icon::ZoomOut, ZoomDir::Out, cx))
            .child(zoom("beat-zoom-in", Icon::ZoomIn, ZoomDir::In, cx))
            .child(separator(&t))
            .child(
                placeholder_field(
                    "beat-pattern",
                    Placeholder::PatternChoice,
                    LOOP_PATTERN,
                    true,
                    &t,
                )
                .w(px(120.0)),
            )
            .child(div().flex_1())
            .child(
                div()
                    .id("beat-add-to-song")
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .h(px(TOOL_BUTTON_H - 4.0))
                    .px_3()
                    .rounded(px(TOOL_RADIUS))
                    .border_1()
                    .border_color(Hsla::from(t.border.mix(t.accent, 40)))
                    .text_size(px(FONT_LABEL))
                    .text_color(Hsla::from(t.text_dim))
                    .child("Add to Song")
                    .child("\u{2192}")
                    .tooltip(placeholder_tip(Placeholder::AddToSong, t)),
            )
    }

    /// Seitenleiste: der Ordner Samples (die Klänge der Zeilen) und der Pattern Pool.
    fn sidebar(&self, rows: &[RowInfo], cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let open = self.ui.samples_open();
        let mut col = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(SIDEBAR_W))
            .h_full()
            .py_2()
            .bg(Hsla::from(t.panel))
            .border_r_1()
            .border_color(Hsla::from(t.border))
            .child(
                div()
                    .id("beat-samples")
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(SIDEBAR_ROW_H))
                    .px_3()
                    .cursor_pointer()
                    .hover(|s| s.bg(Hsla::from(t.control)))
                    .child(
                        icon(if open {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        })
                        .size(px(14.0))
                        .text_color(Hsla::from(t.text_muted)),
                    )
                    .child(
                        icon(Icon::Folder)
                            .size(px(16.0))
                            .text_color(Hsla::from(t.text_muted)),
                    )
                    .child(
                        div()
                            .text_size(px(FONT_LABEL))
                            .text_color(Hsla::from(t.text))
                            .child("Samples"),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.ui.toggle_samples();
                        cx.notify();
                    })),
            );
        if open {
            for row in rows {
                col = col.child(
                    div()
                        .flex()
                        .items_center()
                        .h(px(26.0))
                        .pl(px(48.0))
                        .text_size(px(FONT_CHIP))
                        .text_color(Hsla::from(t.text_muted))
                        .child(row.name.clone()),
                );
            }
        }
        col.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(px(SIDEBAR_ROW_H))
                .mt_2()
                .px_3()
                .child(
                    div()
                        .text_size(px(FONT_TRACK))
                        .text_color(Hsla::from(t.text))
                        .child("Pattern Pool"),
                )
                .child(
                    div()
                        .id("beat-pattern-add")
                        .child(
                            icon(Icon::Plus)
                                .size(px(16.0))
                                .text_color(Hsla::from(t.text_dim)),
                        )
                        .tooltip(placeholder_tip(Placeholder::PatternAdd, t)),
                ),
        )
        .child(
            // Die eine Schleife der Engine, immer gewählt.
            div()
                .flex()
                .items_center()
                .gap_2()
                .h(px(SIDEBAR_ROW_H))
                .mx_2()
                .px_2()
                .rounded(px(TOOL_RADIUS))
                .border_1()
                .border_color(Hsla::from(t.accent.mix(t.background, 40)))
                .bg(Hsla::from(t.control))
                .child(
                    div()
                        .size(px(TRACK_SWATCH - 4.0))
                        .rounded(px(2.0))
                        .bg(Hsla::from(row_color(&t, 0))),
                )
                .child(
                    div()
                        .text_size(px(FONT_LABEL))
                        .text_color(Hsla::from(t.text))
                        .child(LOOP_PATTERN),
                ),
        )
    }

    /// Anordnung: Spalte TRACK, Lineal mit Takten, je Zeile ein Pattern Block im ersten Takt
    /// und der Abspielkopf der Schleife.
    fn arrangement(
        &self,
        rows: &[RowInfo],
        playhead: Option<u16>,
        height: f32,
    ) -> impl IntoElement {
        let t = self.theme;
        let bar_w = self.ui.bar_w();
        let mut tracks = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(TRACK_COL_W))
            .h_full()
            .border_r_1()
            .border_color(Hsla::from(t.border))
            .child(
                div()
                    .flex()
                    .items_end()
                    .h(px(RULER_H))
                    .px_3()
                    .pb_1()
                    .text_size(px(FONT_CHIP))
                    .text_color(Hsla::from(t.text_muted))
                    .child("TRACK"),
            );
        for (ix, row) in rows.iter().enumerate() {
            tracks = tracks.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(ARRANGE_ROW_H))
                    .px_3()
                    .border_t_1()
                    .border_color(Hsla::from(t.border))
                    .child(
                        div()
                            .flex_none()
                            .size(px(TRACK_SWATCH))
                            .rounded(px(3.0))
                            .bg(Hsla::from(row_color(&t, ix))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_size(px(FONT_TRACK))
                            .text_color(Hsla::from(t.text))
                            .child(row.name.clone()),
                    )
                    .child(placeholder_button(
                        ("beat-arr-m", ix),
                        Placeholder::ChannelMuteSolo,
                        "M",
                        &t,
                    ))
                    .child(placeholder_button(
                        ("beat-arr-s", ix),
                        Placeholder::ChannelMuteSolo,
                        "S",
                        &t,
                    ))
                    .child(placeholder_button(
                        ("beat-arr-r", ix),
                        Placeholder::RecordArm,
                        "\u{25CB}",
                        &t,
                    )),
            );
        }

        let content_w = bar_x(BARS, bar_w);
        let mut lanes = div().relative().w(px(content_w)).h(px(height)).flex_none();
        for bar in 0..BARS {
            let x = bar_x(bar, bar_w);
            lanes = lanes
                .child(
                    div()
                        .absolute()
                        .left(px(x + 4.0))
                        .top(px(10.0))
                        .text_size(px(FONT_RULER))
                        .text_color(Hsla::from(t.text_muted))
                        .child(format!("{}", bar + 1)),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(RULER_H))
                        .bottom_0()
                        .w(px(1.0))
                        .bg(Hsla::from(t.grid_bar)),
                );
        }
        for (ix, row) in rows.iter().enumerate() {
            let top = RULER_H + ix as f32 * ARRANGE_ROW_H;
            lanes = lanes
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(top))
                        .w(px(content_w))
                        .h(px(1.0))
                        .bg(Hsla::from(t.border)),
                )
                .child(pattern_block(&t, ix, row, bar_w, top));
        }
        if let Some(step) = playhead {
            let len = rows.iter().map(|r| r.steps.len()).max().unwrap_or(0);
            lanes = lanes.child(
                div()
                    .absolute()
                    .left(px(playhead_x(step, len, bar_w)))
                    .top(px(RULER_H - 6.0))
                    .bottom_0()
                    .w(px(PLAYHEAD_W))
                    .bg(Hsla::from(t.playhead)),
            );
        }

        div()
            .flex()
            .flex_none()
            .h(px(height))
            .overflow_hidden()
            .border_b_1()
            .border_color(Hsla::from(t.border))
            .child(tracks)
            .child(
                div()
                    .id("beat-arrangement")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_x_scroll()
                    .child(lanes),
            )
    }

    /// Reiterleiste des Editors, rechts die Einstellungen des Reiters Steps und Maximieren.
    fn editor_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let mut bar = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .h(px(EDITOR_TABS_H))
            .px_3()
            .border_b_1()
            .border_color(Hsla::from(t.border));
        for tab in EditorTab::ALL {
            let active = tab == self.ui.tab();
            let base = div()
                .id(("beat-tab", tab as usize))
                .flex()
                .items_center()
                .h(px(30.0))
                .px_4()
                .rounded(px(TOOL_RADIUS))
                .text_size(px(FONT_LABEL))
                .child(tab.label());
            let item = if !tab.available() {
                let p = match tab {
                    EditorTab::Clips => Placeholder::ClipsTab,
                    _ => Placeholder::DevicesTab,
                };
                base.text_color(Hsla::from(t.text_dim))
                    .tooltip(placeholder_tip(p, t))
            } else if active {
                base.bg(Hsla::from(t.accent))
                    .text_color(Hsla::from(t.on_accent))
            } else {
                base.cursor_pointer()
                    .text_color(Hsla::from(t.text_muted))
                    .hover(|s| s.bg(Hsla::from(t.control)))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.select_tab(tab, window, cx)),
                    )
            };
            bar = bar.child(item);
        }
        bar = bar.child(div().flex_1());
        if self.ui.tab() == EditorTab::Steps {
            let label = |text: &'static str| {
                div()
                    .text_size(px(FONT_LABEL))
                    .text_color(Hsla::from(t.text_muted))
                    .child(text)
            };
            bar = bar
                .child(
                    placeholder_field(
                        "beat-editor-pattern",
                        Placeholder::PatternChoice,
                        LOOP_PATTERN,
                        true,
                        &t,
                    )
                    .w(px(130.0))
                    .mr_3(),
                )
                .child(label("Steps"))
                .child(
                    placeholder_field("beat-steps-count", Placeholder::StepCount, "16", true, &t)
                        .w(px(64.0))
                        .mr_3(),
                )
                .child(label("Swing"))
                .child(
                    placeholder_field("beat-swing", Placeholder::Swing, "0 %", true, &t)
                        .w(px(64.0))
                        .mr_3(),
                )
                .child(
                    placeholder_field(
                        "beat-probability",
                        Placeholder::Probability,
                        "Probability",
                        true,
                        &t,
                    )
                    .w(px(120.0))
                    .mr_3(),
                );
        }
        bar.child(
            div()
                .id("beat-maximize")
                .flex()
                .items_center()
                .justify_center()
                .size(px(28.0))
                .rounded(px(TOOL_RADIUS))
                .cursor_pointer()
                .when(self.ui.maximized(), |d| d.bg(Hsla::from(t.control)))
                .hover(|s| s.bg(Hsla::from(t.control)))
                .child(
                    icon(Icon::Maximize)
                        .size(px(16.0))
                        .text_color(Hsla::from(t.text)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.ui.toggle_maximized();
                    cx.notify();
                })),
        )
    }

    /// Sample Streifen unter den Step Pads: Sample, Wellenform, Start, Ende und Tonhöhe der
    /// Zeile am Cursor. Ohne Sampler und Modell nur Platzhalter.
    fn sample_strip(&self, sample: Option<String>) -> impl IntoElement {
        let t = self.theme;
        let p = Placeholder::SampleEditor;
        let label = |text: &'static str| {
            div()
                .text_size(px(FONT_LABEL))
                .text_color(Hsla::from(t.text_muted))
                .child(text)
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .h(px(SAMPLE_STRIP_H))
            .mx_3()
            .mb_2()
            .px_3()
            .rounded(px(TOOL_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border))
            .child(
                placeholder_field(
                    "beat-sample",
                    p,
                    sample.unwrap_or_else(|| "Kein Sample".to_owned()),
                    true,
                    &t,
                )
                .w(px(160.0)),
            )
            .child(
                div()
                    .id("beat-waveform")
                    .flex_1()
                    .min_w_0()
                    .h(px(1.0))
                    .bg(Hsla::from(t.border))
                    .tooltip(placeholder_tip(p, t)),
            )
            .child(label("Start"))
            .child(placeholder_field("beat-sample-start", p, "\u{2013} s", false, &t).w(px(80.0)))
            .child(label("End"))
            .child(placeholder_field("beat-sample-end", p, "\u{2013} s", false, &t).w(px(80.0)))
            .child(label("Tune"))
            .child(placeholder_field("beat-sample-tune", p, "0 st", false, &t).w(px(64.0)))
    }
}

/// Ein Pattern Block der Zeile `ix` im ersten Takt: Kopf mit Name, darunter die Steps der Zeile
/// als Punkte oder Striche.
fn pattern_block(t: &Theme, ix: usize, row: &RowInfo, bar_w: f32, top: f32) -> impl IntoElement {
    let color = row_color(t, ix);
    let w = (bar_w - 2.0).max(4.0);
    let h = ARRANGE_ROW_H - 6.0;
    let style = mark_style(&row.steps);
    let mut marks = div().relative().w(px(w)).h(px(h - BLOCK_HEAD_H));
    let mid = (h - BLOCK_HEAD_H) / 2.0;
    for frac in step_marks(&row.steps) {
        let x = frac * w;
        marks = marks.child(match style {
            MarkStyle::Dots => div()
                .absolute()
                .left(px(x - DOT / 2.0))
                .top(px(mid - DOT / 2.0))
                .size(px(DOT))
                .bg(Hsla::from(color)),
            MarkStyle::Ticks => div()
                .absolute()
                .left(px(x - 0.5))
                .top(px(mid - TICK_H / 2.0))
                .w(px(1.0))
                .h(px(TICK_H))
                .bg(Hsla::from(color)),
        });
    }
    div()
        .absolute()
        .left(px(1.0))
        .top(px(top + 3.0))
        .w(px(w))
        .h(px(h))
        .overflow_hidden()
        .rounded(px(CLIP_RADIUS))
        .border_1()
        .border_color(Hsla::from(t.clip_border(color)))
        .bg(Hsla::from(t.clip_fill(color)))
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .h(px(BLOCK_HEAD_H))
                .px_1()
                .text_size(px(FONT_SMALL))
                .text_color(Hsla::from(t.text))
                .child(
                    icon(Icon::PlayFilled)
                        .size(px(8.0))
                        .text_color(Hsla::from(t.text)),
                )
                .child(LOOP_PATTERN),
        )
        .child(marks)
}

impl Render for BeatPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let (rows, playhead, cursor_row) = {
            let state = self.grid.read(cx).state();
            let rows: Vec<RowInfo> = state
                .rows()
                .iter()
                .map(|r| RowInfo {
                    name: r.name.clone(),
                    steps: r.steps.clone(),
                })
                .collect();
            (rows, state.playhead(), state.cursor().0)
        };
        let (arrange_h, _) = split(self.body_h.get(), rows.len(), self.ui.maximized());
        let body = match self.ui.tab() {
            EditorTab::PianoRoll => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(self.piano.clone()),
            _ => {
                let sample = rows.get(cursor_row).map(|r| r.name.clone());
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("beat-steps")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(self.grid.clone()),
                    )
                    .child(self.sample_strip(sample))
            }
        };
        let body_h = self.body_h.clone();
        let main = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                // Misst die Höhe für die Aufteilung im nächsten Bild.
                canvas(
                    move |bounds, window, _| {
                        let h = bounds.size.height.as_f32();
                        if body_h.replace(h) != h {
                            window.refresh();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .when(arrange_h > 0.0, |d| {
                d.child(self.arrangement(&rows, playhead, arrange_h))
            })
            .child(self.editor_tabs(cx))
            .child(body);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(Hsla::from(t.background))
            .child(self.toolbar(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.sidebar(&rows, cx))
                    .child(main),
            )
    }
}
