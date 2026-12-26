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
use rustdaw_model::{Project, TrackId};

use crate::chrome::popup_view::check_row;
use crate::design::{
    FIELD_RADIUS, FONT_CHIP, FONT_LABEL, FONT_POPUP_TITLE, POPUP_PAD_X, POPUP_RADIUS,
};
use crate::song::export::{
    ExportBitrate, ExportContent, ExportDepth, ExportFormat, ExportRange, ExportSettings,
    StemChoice, StemState, export_blockers, rate_label,
};
use crate::theme::Theme;

const WINDOW_W: f32 = 520.0;
const LABEL_W: f32 = 90.0;
const BUTTON_H: f32 = 30.0;
const BUTTON_W: f32 = 120.0;
/// Höhe der Liste der Spuren, danach rollt sie.
const TRACKS_H: f32 = 132.0;
/// Platz um das Formular in einem niedrigen Fenster: Titel, Hinweise, Knöpfe und Ränder.
const AROUND_FORM: f32 = 158.0;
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
    /// Läuft, Fortschritt 0 bis 1 und woran gerade gerechnet wird.
    Running(f32, String),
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
    /// Alle Spuren für die Auswahl der Stems.
    tracks: Vec<StemChoice>,
    /// Ob jemand die Auswahl geändert hat, dann folgt sie dem Bereich nicht mehr.
    picked: bool,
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
            tracks: Vec::new(),
            picked: false,
            theme,
            focus: cx.focus_handle(),
        }
    }

    /// Sperrt Formate mit dem Grund, das Fenster zeigt ihn darunter.
    pub fn with_missing(mut self, missing: Vec<(ExportFormat, String)>) -> Self {
        self.missing = missing;
        self
    }

    /// Bietet `tracks` als Stems an, gewählt sind die hörbaren, die im Bereich klingen.
    pub fn with_tracks(mut self, tracks: Vec<StemChoice>) -> Self {
        self.tracks = tracks;
        self.preselect();
        self
    }

    fn preselect(&mut self) {
        let range = self.settings.range;
        let tracks = self.tracks.iter();
        let heard = tracks.filter(|t| t.state == StemState::Heard && t.sounds(range));
        self.settings.stem_tracks = heard.map(|t| t.track).collect();
    }

    /// Die Spuren, die mit den jetzigen Angaben einen Stem bekommen, in der Reihenfolge des Songs.
    /// Die Wahl selbst bleibt, auch wenn eine Spur ohne Effekte gerade nicht geht.
    fn chosen(&self) -> Vec<TrackId> {
        let s = &self.settings;
        let tracks = self.tracks.iter().filter(|t| t.possible(s.dry));
        tracks
            .map(|t| t.track)
            .filter(|t| s.stem_tracks.contains(t))
            .collect()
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
        if self.settings.content.stems() && self.chosen().is_empty() {
            found.push("Bitte mindestens eine Spur für die Stems wählen".to_owned());
        }
        found
    }

    /// Setzt den gewählten Zielordner.
    pub fn set_dir(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        self.settings.dir = dir;
        cx.notify();
    }

    /// Zeigt den Fortschritt. Nach einem Abbruch bleibt die Anzeige dabei.
    pub fn set_progress(&mut self, fraction: f32, step: String, cx: &mut Context<Self>) {
        if self.phase != ExportPhase::Aborting {
            self.phase = ExportPhase::Running(fraction, step);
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
        self.phase = ExportPhase::Running(0.0, String::new());
        let settings = ExportSettings {
            stem_tracks: self.chosen(),
            ..self.settings.clone()
        };
        cx.emit(ExportDialogEvent::Start(settings));
        cx.notify();
    }

    /// Escape und der linke Knopf: schließt das Formular, bricht einen laufenden Export ab.
    fn cancel(&mut self, cx: &mut Context<Self>) {
        match self.phase {
            ExportPhase::Form => cx.emit(ExportDialogEvent::Close),
            ExportPhase::Running(..) => {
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
        let range = self.settings.range;
        apply(&mut self.settings);
        if self.settings.range != range && !self.picked {
            self.preselect();
        }
        self.error = None;
        cx.notify();
    }

    /// Eine eigene Wahl der Spuren.
    fn pick(&mut self, apply: impl FnOnce(&mut Vec<TrackId>), cx: &mut Context<Self>) {
        self.picked = true;
        self.change(|s| apply(&mut s.stem_tracks), cx);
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
        .debug_selector(move || id.into())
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

fn toggle(tracks: &mut Vec<TrackId>, track: TrackId) {
    match tracks.iter().position(|t| *t == track) {
        Some(at) => {
            tracks.remove(at);
        }
        None => tracks.push(track),
    }
}

/// Eine Spur mit Haken, Name und Hinweis.
fn track_row(
    index: usize,
    choice: &StemChoice,
    on: bool,
    s: &ExportSettings,
    t: &Theme,
) -> gpui::Stateful<gpui::Div> {
    let border = if on { t.accent } else { t.border_strong };
    div()
        .id(("export-track", index))
        .debug_selector(move || format!("export-track-{index}"))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.0))
        .h(px(24.0))
        .px(px(8.0))
        .cursor_pointer()
        .text_size(px(FONT_CHIP))
        .child(
            div()
                .flex_none()
                .size(px(14.0))
                .rounded(px(3.0))
                .border_1()
                .border_color(Hsla::from(border))
                .bg(Hsla::from(if on { t.accent } else { t.panel })),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(choice.name.clone()),
        )
        .children(choice.note(s.dry, s.range).map(|note| {
            div()
                .flex_none()
                .text_color(Hsla::from(t.text_muted))
                .child(note)
        }))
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
        let mut content = labelled("Was");
        for (i, value) in ExportContent::ALL.into_iter().enumerate() {
            content = content.child(chip(
                ("export-content", i),
                value.label().to_owned(),
                s.content == value,
                &t,
                cx,
                move |s| s.content = value,
            ));
        }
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
        let options = options.child(
            check_row("export-tail", "Ausklang der Effekte", s.tail, &t)
                .on_click(cx.listener(|this, _, _, cx| this.change(|s| s.tail = !s.tail, cx))),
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
        let files = [
            (s.content.song(), format!("Datei: {}", s.file_name())),
            (s.content.stems(), format!("Ordner: {}", s.stem_folder())),
        ];
        let files = files.into_iter().filter(|(on, _)| *on);
        let files = files.map(|(_, text)| div().text_size(px(FONT_CHIP)).child(text));
        let files: Vec<_> = files.collect();
        let stems = s.content.stems().then(|| self.stems(cx));
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(content)
            .children(stems)
            .child(range)
            .child(format)
            .children(hints)
            .child(rate)
            .child(depth)
            .child(options)
            .child(dir)
            .child(name)
            .children(files)
    }

    /// Die Auswahl der Spuren und was in ihren Dateien steckt.
    fn stems(&self, cx: &mut Context<Self>) -> gpui::Div {
        let t = self.theme;
        let s = &self.settings;
        let chosen = self.chosen();
        let small = |id: &'static str, label: &str| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .cursor_pointer()
                .text_color(Hsla::from(t.accent))
                .child(label.to_owned())
        };
        let head = labelled("Spuren")
            .text_size(px(FONT_CHIP))
            .child(div().child(format!("{} gewählt", chosen.len())))
            .child(div().flex_1())
            .child(
                small("export-tracks-all", "Alle").on_click(cx.listener(|this, _, _, cx| {
                    let all = this.tracks.iter().map(|t| t.track).collect();
                    this.pick(|t| *t = all, cx);
                })),
            )
            .child(
                small("export-tracks-none", "Keine").on_click(cx.listener(|this, _, _, cx| {
                    this.pick(Vec::clear, cx);
                })),
            );
        let rows = self.tracks.iter().enumerate().map(|(i, choice)| {
            let track = choice.track;
            let possible = choice.possible(s.dry);
            let row = track_row(i, choice, chosen.contains(&track), s, &t);
            if !possible {
                return row.opacity(0.5).cursor_default();
            }
            row.on_click(cx.listener(move |this, _, _, cx| {
                this.pick(|t| toggle(t, track), cx);
            }))
        });
        let rows: Vec<_> = rows.collect();
        let list = div()
            .id("export-tracks")
            .flex()
            .flex_col()
            .max_h(px(TRACKS_H))
            .overflow_y_scroll()
            .py(px(4.0))
            .rounded(px(FIELD_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .bg(Hsla::from(t.control))
            .children(rows);
        let mut effects = labelled("Klang");
        for (i, (dry, label)) in [(false, "Mit Effekten"), (true, "Ohne Effekte")]
            .into_iter()
            .enumerate()
        {
            effects = effects.child(chip(
                ("export-dry", i),
                label.to_owned(),
                s.dry == dry,
                &t,
                cx,
                move |s| s.dry = dry,
            ));
        }
        let note = if s.dry {
            "Trocken, vor Inserts und Fader. Instrumente bleiben."
        } else {
            "Nach Effekten und Fader, ohne die Effekte des Masters."
        };
        let mp3 = "Zum Weiterarbeiten besser WAV: MP3 fügt vorn etwas Stille an.";
        let notes = [
            Some(note),
            Some("Alle Dateien sind gleich lang und beginnen an derselben Stelle."),
            (s.format == ExportFormat::Mp3).then_some(mp3),
        ];
        let notes = notes.into_iter().flatten().map(|text| {
            div()
                .text_size(px(FONT_CHIP))
                .text_color(Hsla::from(t.text_muted))
                .child(text)
        });
        div()
            .debug_selector(|| "export-stems".into())
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(head)
            .child(list)
            .child(effects)
            .children(notes)
    }

    fn progress_bar(&self, fraction: f32, step: &str) -> gpui::Div {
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
            .child(
                div()
                    .debug_selector(|| "export-step".into())
                    .h(px(18.0))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(FONT_CHIP))
                    .text_color(Hsla::from(t.text_muted))
                    .child(step.to_owned()),
            )
    }
}

impl Render for ExportDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let body = match &self.phase {
            ExportPhase::Form => self.form(cx),
            ExportPhase::Running(f, step) => self.progress_bar(*f, step),
            ExportPhase::Aborting => self.progress_bar(0.0, ""),
        };
        // In einem niedrigen Fenster rollt das Formular, die Knöpfe bleiben erreichbar.
        let room = (window.viewport_size().height - px(AROUND_FORM)).max(px(120.0));
        let body = div()
            .id("export-form")
            .max_h(room)
            .overflow_y_scroll()
            .child(body);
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
