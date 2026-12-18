//! Das Einstellungsfenster als gpui Ansicht.
//!
//! Modal wie die Audio Einstellungen und das BPM Fenster: ein abgedunkelter Hintergrund fängt
//! Klicks ab, ein Klick daneben und Escape schließen. Die Ansicht zeichnet nur: Werte und
//! Änderungen stehen in [`crate::settings`], die Ansicht schreibt jede Änderung gleich in den
//! Speicher und meldet sie als [`SettingsEvent`], damit die Shell sie sofort anwendet.

use std::rc::Rc;

use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, FontWeight, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, ParentElement, Render, StatefulInteractiveElement,
    Styled, Window, div, px,
};

use crate::chrome::popup::grid_choices;
use crate::chrome::popup_view::check_row;
use crate::design::{FIELD_RADIUS, FONT_CHIP, FONT_LABEL, FONT_POPUP_TITLE, POPUP_RADIUS};
use crate::prefs::Preferences;
use crate::settings::{
    AUDIO_LOG_CHOICES, Change, Settings, audio_log_label, bpm_answer_choices, theme_label,
};
use crate::theme::{Theme, ThemeMode};

/// Breite des Fensters in Pixeln.
const WINDOW_W: f32 = 540.0;
/// Höchste Höhe des Inhalts, darüber scrollt er.
const CONTENT_MAX_H: f32 = 460.0;
/// Höhe der Knöpfe in Pixeln.
const BUTTON_H: f32 = 28.0;

/// Was das Fenster seinem Besitzer meldet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsEvent {
    /// Das Fenster soll schließen (Escape, Klick daneben oder "Schließen").
    Dismiss,
    /// Ein Wert wurde geändert und ist schon gespeichert. Die Shell wendet ihn an.
    Changed(Change),
    /// Der Knopf "Audio Einstellungen öffnen" wurde gedrückt.
    OpenAudio,
}

/// Das Fenster: die Werte, der Speicher und das Theme.
pub struct SettingsWindow {
    settings: Settings,
    prefs: Rc<dyn Preferences>,
    theme: Theme,
    focus: FocusHandle,
}

impl SettingsWindow {
    /// Neues Fenster mit den Werten aus `prefs`.
    pub fn new(prefs: Rc<dyn Preferences>, theme: Theme, cx: &mut Context<Self>) -> Self {
        Self {
            settings: Settings::load(&*prefs),
            prefs,
            theme,
            focus: cx.focus_handle(),
        }
    }

    /// Setzt das Theme, damit das Fenster zum Modus der Shell passt.
    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    /// Wendet die Änderung an, schreibt sie und meldet sie.
    fn change(&mut self, change: Change, cx: &mut Context<Self>) {
        if self.settings.apply(&change, &*self.prefs) {
            if let Change::Theme(mode) = &change {
                self.theme = Theme::for_mode(*mode);
            }
            cx.emit(SettingsEvent::Changed(change));
            cx.notify();
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if closes_window(&event.keystroke.key, event.keystroke.modifiers.control) {
            cx.emit(SettingsEvent::Dismiss);
        }
    }
}

/// Ob die Taste das Fenster schließt. Das Fenster liegt außerhalb des Kontexts "Shell", das
/// Kürzel Strg+Komma erreicht die Shell hier nicht, also schließt es das Fenster selbst.
fn closes_window(key: &str, control: bool) -> bool {
    key == "escape" || (control && key == ",")
}

impl EventEmitter<SettingsEvent> for SettingsWindow {}

impl Focusable for SettingsWindow {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Überschrift eines Abschnitts.
fn section(title: &str, t: &Theme) -> gpui::Div {
    div()
        .pt(px(10.0))
        .pb(px(4.0))
        .border_b_1()
        .border_color(Hsla::from(t.border))
        .text_size(px(FONT_LABEL))
        .font_weight(FontWeight::SEMIBOLD)
        .child(title.to_owned())
}

/// Zeile mit Beschriftung links und Bedienung rechts.
fn labeled(label: &str, t: &Theme) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .min_h(px(34.0))
        .text_size(px(FONT_CHIP))
        .child(
            div()
                .w(px(180.0))
                .flex_none()
                .text_color(Hsla::from(t.text_muted))
                .child(label.to_owned()),
        )
}

/// Ein Knopf zur Auswahl, der gewählte ist hervorgehoben.
fn chip(
    id: impl Into<gpui::ElementId>,
    label: &str,
    selected: bool,
    t: &Theme,
) -> gpui::Stateful<gpui::Div> {
    let base = div()
        .id(id)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .h(px(BUTTON_H))
        .px(px(12.0))
        .rounded(px(FIELD_RADIUS))
        .text_size(px(FONT_CHIP))
        .cursor_pointer()
        .child(label.to_owned());
    if selected {
        base.bg(Hsla::from(t.accent))
            .text_color(Hsla::from(t.on_accent))
    } else {
        base.bg(Hsla::from(t.control))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .text_color(Hsla::from(t.text))
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let s = self.settings.clone();

        let mut theme_row = labeled("Theme", &t);
        for (ix, mode) in [ThemeMode::Dark, ThemeMode::Light].into_iter().enumerate() {
            theme_row = theme_row.child(
                chip(
                    ("settings-theme", ix),
                    theme_label(mode),
                    s.theme == mode,
                    &t,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.change(Change::Theme(mode), cx))),
            );
        }

        let mut answer_row = labeled("BPM automatisch erkennen?", &t).flex_wrap();
        for (ix, (answer, label)) in bpm_answer_choices().into_iter().enumerate() {
            answer_row = answer_row.child(
                chip(("settings-answer", ix), label, s.bpm_answer == answer, &t).on_click(
                    cx.listener(move |this, _, _, cx| this.change(Change::BpmAnswer(answer), cx)),
                ),
            );
        }

        let mut log_row = labeled("Audio Logger (Master, im Speicher)", &t).flex_wrap();
        for (ix, minutes) in AUDIO_LOG_CHOICES.into_iter().enumerate() {
            log_row = log_row.child(
                chip(
                    ("settings-audio-log", ix),
                    &audio_log_label(minutes),
                    s.audio_log == minutes,
                    &t,
                )
                .on_click(
                    cx.listener(move |this, _, _, cx| this.change(Change::AudioLog(minutes), cx)),
                ),
            );
        }

        let mut grid_wrap = div().flex().flex_wrap().gap(px(6.0)).flex_1();
        for (ix, snap) in grid_choices().into_iter().enumerate() {
            grid_wrap = grid_wrap.child(
                chip(("settings-grid", ix), &snap.label(), s.grid == snap, &t).on_click(
                    cx.listener(move |this, _, _, cx| this.change(Change::Grid(snap), cx)),
                ),
            );
        }
        let grid_row = labeled("Standard-Raster", &t)
            .items_start()
            .child(grid_wrap);

        let mut favorites = div().flex().flex_col();
        if s.favorites.is_empty() {
            favorites = favorites.child(
                div()
                    .py(px(6.0))
                    .text_size(px(FONT_CHIP))
                    .text_color(Hsla::from(t.text_muted))
                    .child("Keine Favoriten. Im Browser per Rechtsklick auf einen Ordner anlegen."),
            );
        }
        for (ix, path) in s.favorites.iter().enumerate() {
            favorites = favorites.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .min_h(px(32.0))
                    .text_size(px(FONT_CHIP))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(path.display().to_string()),
                    )
                    .child(
                        chip(("settings-fav-remove", ix), "Entfernen", false, &t).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.change(Change::RemoveFavorite(ix), cx)
                            }),
                        ),
                    ),
            );
        }

        let content = div()
            .id("settings-content")
            .flex()
            .flex_col()
            .max_h(px(CONTENT_MAX_H))
            .overflow_y_scroll()
            .child(section("Allgemein", &t))
            .child(theme_row)
            .child(
                check_row(
                    "settings-auto-bpm",
                    "Auto BPM standardmäßig an",
                    s.auto_bpm,
                    &t,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let on = !this.settings.auto_bpm;
                    this.change(Change::AutoBpm(on), cx)
                })),
            )
            .child(answer_row)
            .child(
                check_row(
                    "settings-warp-import",
                    "Loops beim Import ans Projekt Tempo anpassen",
                    s.warp_import,
                    &t,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let on = !this.settings.warp_import;
                    this.change(Change::WarpImport(on), cx)
                })),
            )
            .child(section("Bearbeiten", &t))
            .child(grid_row)
            .child(
                check_row(
                    "settings-snap-on",
                    "Einrasten standardmäßig an",
                    s.snap_on,
                    &t,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let on = !this.settings.snap_on;
                    this.change(Change::SnapOn(on), cx)
                })),
            )
            .child(section("Browser", &t))
            .child(favorites)
            .child(section("Audio", &t))
            .child(log_row)
            .child(
                div().py(px(8.0)).child(
                    chip("settings-audio", "Audio Einstellungen öffnen …", false, &t)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::OpenAudio))),
                ),
            );

        let panel = div()
            .id("settings-window")
            .key_context("Settings")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event, _window, cx| this.on_key(event, cx)))
            .occlude()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .w(px(WINDOW_W))
            .p(px(20.0))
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
                    .child("Einstellungen"),
            )
            .child(content)
            .child(
                div().flex().justify_end().child(
                    chip("settings-close", "Schließen", true, &t)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Dismiss))),
                ),
            );

        // Der Hintergrund fängt Klicks ab, ein Klick darauf schließt das Fenster.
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
                        cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Dismiss)),
                    ),
            )
            .child(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_and_ctrl_comma_close_the_window() {
        assert!(closes_window("escape", false));
        assert!(closes_window(",", true));
    }

    #[test]
    fn other_keys_leave_the_window_open() {
        assert!(!closes_window(",", false));
        assert!(!closes_window("a", true));
        assert!(!closes_window("enter", false));
    }
}
