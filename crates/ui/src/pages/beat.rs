//! Beat Seite nach den Entwürfen `docs/design/beatidee1.1.png` und `beatidee1.2.png`:
//! oben die Zeitleiste, unten eine Seitenleiste mit Samples und Pattern Pool und der Editor mit
//! den Reitern Steps, Piano Roll, Clips und Devices.
//!
//! Die Zeitleiste ist dieselbe [`SongPage`] wie auf der Song Seite, samt Werkzeugleiste,
//! Spurliste, Zoom und Auswahl. Es ist immer nur eine Seite sichtbar, die Ansicht hängt nie an
//! zwei Stellen.
//!
//! Der Editor zeigt nur, was das Modell heute kennt: die Zeilen des Step Grids (eine Schleife der
//! Engine mit 16 Steps) und die Piano Roll des gewählten MIDI Clips. Alles andere steht als
//! [`Placeholder`] gedämpft und ohne Wirkung da, der Hinweis beim Überfahren nennt den Grund.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, ElementId, Entity, Hsla, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};

use crate::assets::{Icon, icon};
use crate::beat::editor::{BeatUi, EditorTab, LOOP_PATTERN, Placeholder};
use crate::beat::layout::{EDITOR_H, EDITOR_TABS_H, SIDEBAR_W, TIMELINE_H};
use crate::design::{
    CHIP_H, FONT_CHIP, FONT_LABEL, FONT_SMALL, FONT_TRACK, TOOL_RADIUS, TRACK_BUTTON, TRACK_SWATCH,
};
use crate::focus_guard::BeatView;
use crate::pages::song::SongPage;
use crate::piano_roll::view::PianoRollView;
use crate::step_grid::StepGrid;
use crate::theme::{Color, TRACK_PALETTE_LEN, Theme};
use crate::widgets::floating::Floating;

/// Höhe des Sample Streifens unter den Step Pads.
const SAMPLE_STRIP_H: f32 = 56.0;
/// Höhe eines Eintrags in der Seitenleiste.
const SIDEBAR_ROW_H: f32 = 34.0;

/// Farbe der Zeile `row` aus der Spurpalette.
pub fn row_color(theme: &Theme, row: usize) -> Color {
    theme.track_palette[row % TRACK_PALETTE_LEN]
}

/// Hinweis beim Überfahren eines Platzhalters.
pub struct Tip(&'static str, Theme);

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

/// Baut den Hinweis eines Platzhalters für `.hint(...)`.
pub fn placeholder_tip(p: Placeholder, theme: Theme) -> impl Fn() -> Tip + 'static {
    move || Tip(p.tip(), theme)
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
        .hint(placeholder_tip(p, t))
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
        .hint(placeholder_tip(p, t))
}

/// Die Beat Seite. Zeitleiste, Step Grid und Piano Roll gehören der Shell, die Seite hält nur Verweise und
/// ihren eigenen Zustand ([`BeatUi`]).
pub struct BeatPage {
    song: Entity<SongPage>,
    grid: Entity<StepGrid>,
    piano: Entity<PianoRollView>,
    theme: Theme,
    ui: BeatUi,
    /// Zeichnet neu, wenn das Step Grid sich ändert (Steps, Abspielkopf).
    _grid_changed: Subscription,
}

impl BeatPage {
    /// Beat Seite über Zeitleiste, Step Grid und Piano Roll der Shell.
    pub fn new(
        song: Entity<SongPage>,
        grid: Entity<StepGrid>,
        piano: Entity<PianoRollView>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Self {
        let grid_changed = cx.observe(&grid, |_, _, cx| cx.notify());
        Self {
            song,
            grid,
            piano,
            theme,
            ui: BeatUi::default(),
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

    /// Reiter und Aufteilung, wie die Seite sie gerade zeigt.
    pub fn view(&self) -> BeatView {
        BeatView {
            tab: self.ui.tab(),
            maximized: self.ui.maximized(),
        }
    }

    /// Ob die Seite gerade die Piano Roll zeichnet. Die Shell zeigt sie dann nicht zusätzlich im
    /// unteren Dock, eine Ansicht darf nur an einer Stelle hängen.
    pub fn shows_piano(&self) -> bool {
        self.ui.tab() == EditorTab::PianoRoll
    }

    /// Zeigt die Piano Roll im Editor (Doppelklick auf einen MIDI Clip) und gibt ihr den Fokus.
    pub fn open_piano(&mut self, cx: &mut Context<Self>) {
        self.ui.select_tab(EditorTab::PianoRoll);
        self.piano.update(cx, |piano, cx| piano.request_focus(cx));
        cx.notify();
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

    /// Gibt dem Editor die ganze Höhe oder zeigt die Zeitleiste wieder. Offene Eingaben der
    /// Zeitleiste gelten, bevor sie verschwindet.
    fn toggle_maximized(&mut self, cx: &mut Context<Self>) {
        self.song
            .update(cx, |song, cx| song.finish_timeline_input(cx));
        self.ui.toggle_maximized();
        cx.notify();
    }

    /// Seitenleiste: der Ordner Samples (die Klänge der Zeilen) und der Pattern Pool.
    fn sidebar(&self, rows: &[String], cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let open = self.ui.samples_open();
        let mut col = div()
            .id("beat-sidebar")
            .debug_selector(|| "beat-sidebar".into())
            .flex()
            .flex_col()
            .flex_none()
            .w(px(SIDEBAR_W))
            .h_full()
            .overflow_y_scroll()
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
                        .child(row.clone()),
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
                        .hint(placeholder_tip(Placeholder::PatternAdd, t)),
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
                    .hint(placeholder_tip(p, t))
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
        // Rechtsbündig, und bei wenig Platz abgeschnitten: der Knopf zum Maximieren bleibt immer
        // erreichbar.
        let mut settings = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_1()
            .overflow_hidden()
            .child(div().flex_1());
        if self.ui.tab() == EditorTab::Steps {
            let label = |text: &'static str| {
                div()
                    .text_size(px(FONT_LABEL))
                    .text_color(Hsla::from(t.text_muted))
                    .child(text)
            };
            settings = settings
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
        bar.child(settings).child(
            div()
                .id("beat-maximize")
                .debug_selector(|| "beat-maximize".into())
                .flex()
                .items_center()
                .justify_center()
                .flex_none()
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
                .on_click(cx.listener(|this, _, _, cx| this.toggle_maximized(cx))),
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
                    .hint(placeholder_tip(p, t)),
            )
            .child(label("Start"))
            .child(placeholder_field("beat-sample-start", p, "\u{2013} s", false, &t).w(px(80.0)))
            .child(label("End"))
            .child(placeholder_field("beat-sample-end", p, "\u{2013} s", false, &t).w(px(80.0)))
            .child(label("Tune"))
            .child(placeholder_field("beat-sample-tune", p, "0 st", false, &t).w(px(64.0)))
    }
}

impl Render for BeatPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let (rows, cursor_row) = {
            let state = self.grid.read(cx).state();
            let rows: Vec<String> = state.rows().iter().map(|r| r.name.clone()).collect();
            (rows, state.cursor().0)
        };
        let body = match self.ui.tab() {
            EditorTab::PianoRoll => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(self.piano.clone()),
            _ => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .id("beat-steps")
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .items_start()
                        .overflow_scroll()
                        // So breit wie die Pads, damit sich alle Steps ins Bild scrollen lassen.
                        .child(
                            div()
                                .debug_selector(|| "beat-grid".into())
                                .flex_none()
                                .child(self.grid.clone()),
                        ),
                )
                .child(self.sample_strip(rows.get(cursor_row).cloned())),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(Hsla::from(t.background))
            // Maximiert bekommt der Editor alles, die Zeitleiste ist dann nicht gezeichnet.
            .when(!self.ui.maximized(), |d| {
                d.child(
                    div()
                        .debug_selector(|| "beat-song".into())
                        .flex_grow_1()
                        .flex_shrink_1()
                        .flex_basis(px(TIMELINE_H))
                        .min_h_0()
                        .border_b_1()
                        .border_color(Hsla::from(t.border_strong))
                        .child(self.song.clone()),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_grow_1()
                    .flex_shrink_1()
                    .flex_basis(px(EDITOR_H))
                    .min_h_0()
                    .child(self.sidebar(&rows, cx))
                    .child(
                        div()
                            .debug_selector(|| "beat-editor".into())
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(self.editor_tabs(cx))
                            .child(body),
                    ),
            )
    }
}
