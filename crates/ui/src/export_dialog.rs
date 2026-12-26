//! Das Fenster "Exportieren" als gpui Ansicht (ADR 0054).
//!
//! Modal wie [`crate::stretch_dialog`]. Die Ansicht hält die Angaben, zeigt, was sich nicht
//! exportieren lässt, und während des Exports den Fortschritt. Rendern und Ordnerwahl erledigt
//! die Shell. Escape bricht ab, Enter startet.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, FontWeight, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, ParentElement, Render, StatefulInteractiveElement,
    Styled, Window, div, px, relative,
};
use rustdaw_model::Project;

use crate::chrome::popup_view::check_row;
use crate::design::{
    FIELD_RADIUS, FONT_CHIP, FONT_LABEL, FONT_POPUP_TITLE, POPUP_PAD_X, POPUP_RADIUS,
};
use crate::song::export::{
    ExportBitrate, ExportContent, ExportDepth, ExportFormat, ExportRange, ExportSettings,
    export_blockers, rate_label,
};
use crate::theme::Theme;

const WINDOW_W: f32 = 520.0;
const LABEL_W: f32 = 90.0;
const BUTTON_H: f32 = 30.0;
const BUTTON_W: f32 = 120.0;
/// Längster Name in Zeichen.
const NAME_MAX: usize = 100;

/// Was das Fenster seinem Besitzer meldet.
#[derive(Clone, Debug, PartialEq)]
pub enum ExportDialogEvent {
    /// Export mit diesen Angaben starten.
    Start(ExportSettings),
    /// Den Zielordner wählen.
    ChooseDir,
    /// Den laufenden Export abbrechen.
    Abort,
    /// Fenster schließen, ohne etwas zu tun.
    Close,
}

/// Was das Fenster gerade zeigt.
#[derive(Clone, Debug, PartialEq)]
pub enum ExportPhase {
    /// Die Angaben.
    Form,
    /// Läuft, Fortschritt 0 bis 1.
    Running(f32),
    /// Abbruch verlangt, wartet auf das Ende.
    Aborting,
}

/// Das Fenster "Exportieren".
pub struct ExportDialog {
    settings: ExportSettings,
    project: Arc<Project>,
    phase: ExportPhase,
    /// Meldung eines fehlgeschlagenen Exports, bis zur nächsten Änderung.
    error: Option<String>,
    /// Formate, die gerade nicht gehen, mit dem Grund.
    missing: Vec<(ExportFormat, String)>,
    theme: Theme,
    focus: FocusHandle,
}

impl ExportDialog {
    /// Neues Fenster über `project` (mit Loop Bereich) mit den Vorgaben `settings`.
    pub fn new(
        settings: ExportSettings,
        project: Arc<Project>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            settings,
            project,
            phase: ExportPhase::Form,
            error: None,
            missing: Vec::new(),
            theme,
            focus: cx.focus_handle(),
        }
    }

    /// Sperrt Formate mit dem Grund, das Fenster zeigt ihn darunter.
    pub fn with_missing(mut self, missing: Vec<(ExportFormat, String)>) -> Self {
        self.missing = missing;
        self
    }

    /// Warum das Format gerade nicht geht.
    pub fn missing(&self, format: ExportFormat) -> Option<&str> {
        let entry = self.missing.iter().find(|(f, _)| *f == format);
        entry.map(|(_, why)| why.as_str())
    }

    /// Die aktuellen Angaben.
    pub fn settings(&self) -> &ExportSettings {
        &self.settings
    }

    /// Was das Fenster zeigt.
    pub fn phase(&self) -> &ExportPhase {
        &self.phase
    }

    /// Meldung des letzten Fehlschlags.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Warum der Export nicht starten kann, leer wenn er kann.
    pub fn blockers(&self) -> Vec<String> {
        let mut found = export_blockers(&self.project, self.settings.range);
        if self.settings.dir.as_os_str().is_empty() {
            found.push("Bitte einen Zielordner wählen".to_owned());
        }
        if self.settings.name.trim().is_empty() {
            found.push("Bitte einen Namen eingeben".to_owned());
        }
        found
    }

    /// Setzt den gewählten Zielordner.
    pub fn set_dir(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        self.settings.dir = dir;
        cx.notify();
    }

    /// Zeigt den Fortschritt. Nach einem Abbruch bleibt die Anzeige dabei.
    pub fn set_progress(&mut self, fraction: f32, cx: &mut Context<Self>) {
        if self.phase != ExportPhase::Aborting {
            self.phase = ExportPhase::Running(fraction);
            cx.notify();
        }
    }

    /// Zurück zu den Angaben mit einer Fehlermeldung.
    pub fn set_failed(&mut self, message: String, cx: &mut Context<Self>) {
        self.phase = ExportPhase::Form;
        self.error = Some(message);
        cx.notify();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        if self.phase != ExportPhase::Form || !self.blockers().is_empty() {
            return;
        }
        self.error = None;
        self.phase = ExportPhase::Running(0.0);
        cx.emit(ExportDialogEvent::Start(self.settings.clone()));
        cx.notify();
    }

    /// Escape und der linke Knopf: schließt das Formular, bricht einen laufenden Export ab.
    fn cancel(&mut self, cx: &mut Context<Self>) {
        match self.phase {
            ExportPhase::Form => cx.emit(ExportDialogEvent::Close),
            ExportPhase::Running(_) => {
                self.phase = ExportPhase::Aborting;
                cx.emit(ExportDialogEvent::Abort);
                cx.notify();
            }
            ExportPhase::Aborting => {}
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        match k.key.as_str() {
            "escape" => self.cancel(cx),
            "enter" => self.start(cx),
            "backspace" if self.phase == ExportPhase::Form => {
                self.settings.name.pop();
                cx.notify();
            }
            _ => {
                if self.phase == ExportPhase::Form
                    && !(k.modifiers.control || k.modifiers.alt || k.modifiers.platform)
                    && let Some(text) = &k.key_char
                {
                    for c in text.chars().filter(|c| !c.is_control()) {
                        if self.settings.name.chars().count() < NAME_MAX {
                            self.settings.name.push(c);
                        }
                    }
                    cx.notify();
                }
            }
        }
    }

    fn change(&mut self, apply: impl FnOnce(&mut ExportSettings), cx: &mut Context<Self>) {
        apply(&mut self.settings);
        self.error = None;
        cx.notify();
    }
}

impl EventEmitter<ExportDialogEvent> for ExportDialog {}

impl Focusable for ExportDialog {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn button(id: &'static str, label: &str, primary: bool, t: &Theme) -> gpui::Stateful<gpui::Div> {
    let base = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(BUTTON_W))
        .h(px(BUTTON_H))
        .rounded(px(FIELD_RADIUS))
        .text_size(px(FONT_LABEL))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .child(label.to_owned());
    if primary {
        base.bg(Hsla::from(t.accent))
            .text_color(Hsla::from(t.on_accent))
    } else {
        base.bg(Hsla::from(t.control))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .text_color(Hsla::from(t.text))
    }
}

/// Eine Zeile mit Beschriftung links.
fn labelled(label: &str) -> gpui::Div {
    div().flex().items_center().gap(px(8.0)).child(
        div()
            .flex_none()
            .w(px(LABEL_W))
            .text_size(px(FONT_LABEL))
            .child(label.to_owned()),
    )
}

/// Eine Auswahl unter mehreren.
fn chip(
    id: (&'static str, usize),
    label: String,
    on: bool,
    t: &Theme,
    cx: &mut Context<ExportDialog>,
    apply: impl Fn(&mut ExportSettings) + 'static,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || format!("{}-{}", id.0, id.1))
        .flex()
        .items_center()
        .justify_center()
        .px(px(12.0))
        .h(px(BUTTON_H))
        .rounded(px(FIELD_RADIUS))
        .border_1()
        .border_color(Hsla::from(if on { t.accent } else { t.border_strong }))
        .bg(Hsla::from(if on { t.accent } else { t.control }))
        .text_color(Hsla::from(if on { t.on_accent } else { t.text }))
        .text_size(px(FONT_CHIP))
        .cursor_pointer()
        .child(label)
        .on_click(cx.listener(move |this, _, _, cx| this.change(&apply, cx)))
}

impl ExportDialog {
    fn form(&self, cx: &mut Context<Self>) -> gpui::Div {
        let t = self.theme;
        let s = &self.settings;
        let mut range = labelled("Bereich");
        for (i, (value, label)) in [
            (ExportRange::Song, "Ganzer Song"),
            (ExportRange::Loop, "Loop Bereich"),
        ]
        .into_iter()
        .enumerate()
        {
            range = range.child(chip(
                ("export-range", i),
                label.to_owned(),
                s.range == value,
                &t,
                cx,
                move |s| s.range = value,
            ));
        }
        let mut rate = labelled("Abtastrate");
        for (i, &value) in s.format.rates().iter().enumerate() {
            rate = rate.child(chip(
                ("export-rate", i),
                rate_label(value),
                s.rate() == value,
                &t,
                cx,
                move |s| s.sample_rate = value,
            ));
        }
        let mut format = labelled("Format");
        for (i, value) in ExportFormat::ALL.into_iter().enumerate() {
            let id = ("export-format", i);
            let label = value.label().to_owned();
            if self.missing(value).is_some() {
                // Sichtbar, aber ohne Wirkung. Der Grund steht darunter.
                let locked = chip(id, label, false, &t, cx, |_| {});
                format = format.child(locked.opacity(0.4).cursor_default());
                continue;
            }
            let on = s.format == value;
            format = format.child(chip(id, label, on, &t, cx, move |s| s.set_format(value)));
        }
        let hints = self.missing.iter().map(|(_, why)| {
            div()
                .debug_selector(|| "export-missing".into())
                .pl(px(LABEL_W + 8.0))
                .text_size(px(FONT_CHIP))
                .text_color(Hsla::from(t.text_muted))
                .child(why.clone())
        });
        let hints: Vec<_> = hints.collect();
        let mut depth = labelled("Auflösung");
        for (i, &value) in s.format.depths().iter().enumerate() {
            depth = depth.child(chip(
                ("export-depth", i),
                value.label().to_owned(),
                s.depth == value,
                &t,
                cx,
                move |s| s.depth = value,
            ));
        }
        if s.format == ExportFormat::Mp3 {
            depth = labelled("Bitrate");
            for (i, value) in ExportBitrate::ALL.into_iter().enumerate() {
                depth = depth.child(chip(
                    ("export-bitrate", i),
                    format!("{} kbit/s", value.kbit()),
                    s.bitrate == value,
                    &t,
                    cx,
                    move |s| s.bitrate = value,
                ));
            }
        }
        let mut options = div().flex().flex_col().text_size(px(FONT_CHIP));
        if s.depth == ExportDepth::Pcm16 && s.format != ExportFormat::Mp3 {
            options = options.child(
                check_row("export-dither", "Dither (TPDF)", s.dither, &t).on_click(
                    cx.listener(|this, _, _, cx| this.change(|s| s.dither = !s.dither, cx)),
                ),
            );
        }
        let options = options
            .child(
                check_row("export-tail", "Ausklang der Effekte", s.tail, &t)
                    .on_click(cx.listener(|this, _, _, cx| this.change(|s| s.tail = !s.tail, cx))),
            )
            .child(
                check_row(
                    "export-stems",
                    "Zusätzlich eine Datei je Spur",
                    s.content.stems(),
                    &t,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.change(
                        |s| {
                            s.content = match s.content {
                                ExportContent::Song => ExportContent::SongAndStems,
                                _ => ExportContent::Song,
                            }
                        },
                        cx,
                    )
                })),
            );
        let dir = labelled("Ordner")
            .child(
                div()
                    .flex_1()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(FONT_CHIP))
                    .child(s.dir.display().to_string()),
            )
            .child(button("export-dir", "Wählen …", false, &t).on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(ExportDialogEvent::ChooseDir)),
            ));
        let name = labelled("Name").child(
            div()
                .flex_1()
                .flex()
                .items_center()
                .px(px(8.0))
                .h(px(BUTTON_H))
                .overflow_hidden()
                .whitespace_nowrap()
                .rounded(px(FIELD_RADIUS))
                .border_1()
                .border_color(Hsla::from(t.border_strong))
                .bg(Hsla::from(t.control))
                .text_size(px(FONT_LABEL))
                .child(format!("{}|", s.name)),
        );
        let file = div()
            .text_size(px(FONT_CHIP))
            .child(format!("Datei: {}", s.file_name()));
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(range)
            .child(format)
            .children(hints)
            .child(rate)
            .child(depth)
            .child(options)
            .child(dir)
            .child(name)
            .child(file)
    }

    fn progress_bar(&self, fraction: f32) -> gpui::Div {
        let t = self.theme;
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(FONT_LABEL))
                    .child(if self.phase == ExportPhase::Aborting {
                        "Wird abgebrochen …".to_owned()
                    } else {
                        format!("Exportiert … {} %", (fraction * 100.0).round() as u32)
                    }),
            )
            .child(
                div()
                    .w_full()
                    .h(px(8.0))
                    .rounded(px(4.0))
                    .bg(Hsla::from(t.control))
                    .child(
                        div()
                            .h_full()
                            .w(relative(fraction.clamp(0.0, 1.0)))
                            .rounded(px(4.0))
                            .bg(Hsla::from(t.accent)),
                    ),
            )
    }
}

impl Render for ExportDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let body = match self.phase {
            ExportPhase::Form => self.form(cx),
            ExportPhase::Running(f) => self.progress_bar(f),
            ExportPhase::Aborting => self.progress_bar(0.0),
        };
        let form = self.phase == ExportPhase::Form;
        let mut notes = div()
            .flex()
            .flex_col()
            .text_size(px(FONT_CHIP))
            .text_color(Hsla::from(t.accent));
        if form {
            for line in self.blockers().into_iter().chain(self.error.clone()) {
                notes = notes.child(line);
            }
        }
        let mut buttons = div().flex().justify_end().gap(px(10.0)).child(
            button("export-cancel", "Abbrechen", false, &t).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.cancel(cx)),
            ),
        );
        if form {
            let ready = self.blockers().is_empty();
            let ok = button("export-ok", "Exportieren", ready, &t).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.start(cx)),
            );
            buttons = buttons.child(if ready { ok } else { ok.opacity(0.5) });
        }
        let panel = div()
            .id("export-dialog")
            .key_context("ExportDialog")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event, _window, cx| this.on_key(event, cx)))
            .occlude()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .w(px(WINDOW_W))
            .p(px(POPUP_PAD_X))
            .rounded(px(POPUP_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .bg(Hsla::from(t.panel))
            .shadow_lg()
            .text_color(Hsla::from(t.text))
            .child(
                div()
                    .text_size(px(FONT_POPUP_TITLE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Exportieren"),
            )
            .child(body)
            .child(notes)
            .child(buttons);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .bg(Hsla::from(t.background).opacity(0.55))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| window.focus(&this.focus, cx)),
                    ),
            )
            .child(panel)
    }
}

#[cfg(test)]
#[path = "export_dialog_tests.rs"]
mod tests;
