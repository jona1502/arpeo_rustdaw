//! Das Einstellungsfenster als gpui Ansicht.
//!
//! Modal wie die Audio Einstellungen und das BPM Fenster: ein abgedunkelter Hintergrund fängt
//! Klicks ab, ein Klick daneben und Escape schließen. Die Ansicht zeichnet nur: Werte und
//! Änderungen stehen in [`crate::settings`], die Ansicht schreibt jede Änderung gleich in den
//! Speicher und meldet sie als [`SettingsEvent`], damit die Shell sie sofort anwendet.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, FontWeight, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, ParentElement, PathPromptOptions, Render,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::chrome::popup::grid_choices;
use crate::chrome::popup_view::check_row;
use crate::design::{FIELD_RADIUS, FONT_CHIP, FONT_LABEL, FONT_POPUP_TITLE, POPUP_RADIUS};
use crate::plugin_settings::{PluginPort, PluginSettings};
use crate::prefs::Preferences;
use crate::settings::{
    AUDIO_LOG_CHOICES, Change, Settings, audio_log_label, bpm_answer_choices, theme_label,
};
use crate::theme::{Theme, ThemeMode};

/// Breite des Fensters in Pixeln.
const WINDOW_W: f32 = 540.0;
/// Höchste Höhe des Inhalts, darüber scrollt er.
const CONTENT_MAX_H: f32 = 460.0;
/// Abstand zum oberen und unteren Rand des Hauptfensters, wenn der Platz knapp ist.
const WINDOW_MARGIN: f32 = 12.0;
/// Höhe der Knöpfe in Pixeln.
const BUTTON_H: f32 = 28.0;
/// Abstand, in dem das Fenster nach dem Ergebnis eines Plugin Scans fragt.
const SCAN_POLL: Duration = Duration::from_millis(250);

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
    plugins: PluginSettings,
    /// Ob schon ein Timer auf das Ergebnis des Scans wartet.
    polling: bool,
    theme: Theme,
    focus: FocusHandle,
}

impl SettingsWindow {
    /// Neues Fenster mit den Werten aus `prefs` und der Plugin Suche `plugins`.
    pub fn new(
        prefs: Rc<dyn Preferences>,
        plugins: Rc<dyn PluginPort>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            settings: Settings::load(&*prefs),
            prefs,
            plugins: PluginSettings::new(plugins),
            polling: false,
            theme,
            focus: cx.focus_handle(),
        }
    }

    /// Scannt neu und wartet auf das Ergebnis, ohne zu blockieren.
    fn rescan(&mut self, cx: &mut Context<Self>) {
        self.plugins.rescan(&self.settings.plugin_dirs);
        self.watch_scan(cx);
        cx.notify();
    }

    /// Fragt im Takt nach dem Ergebnis, bis kein Scan mehr läuft. Höchstens ein Timer.
    fn watch_scan(&mut self, cx: &mut Context<Self>) {
        if self.polling || !self.plugins.scanning() {
            return;
        }
        self.polling = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(SCAN_POLL).await;
                let alive = this
                    .update(cx, |this, cx| {
                        if this.plugins.poll() {
                            cx.notify();
                        }
                        let scanning = this.plugins.scanning();
                        if !scanning {
                            this.polling = false;
                        }
                        scanning
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    /// Öffnet die Ordnerauswahl und nimmt den gewählten Ordner als eigenen Plugin Ordner auf.
    fn pick_plugin_dir(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Plugin Ordner wählen".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(dirs))) = chosen.await {
                for dir in dirs {
                    this.update(cx, |this, cx| this.change(Change::AddPluginDir(dir), cx))
                        .ok();
                }
            }
        })
        .detach();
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
            let folders_changed =
                matches!(change, Change::AddPluginDir(_) | Change::RemovePluginDir(_));
            cx.emit(SettingsEvent::Changed(change));
            if folders_changed {
                self.rescan(cx);
            }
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
        .debug_selector(|| format!("settings-section-{title}"))
        .child(title.to_owned())
}

/// Zeile mit Beschriftung links und den Knöpfen `chips` rechts. Knöpfe, die nicht in eine Zeile
/// passen, brechen in ihrer Spalte um. Die Beschriftung steht neben der ersten Zeile.
fn labeled(label: &str, chips: Vec<gpui::Stateful<gpui::Div>>, t: &Theme) -> gpui::Div {
    div()
        .flex()
        .items_start()
        .gap(px(12.0))
        .py(px(3.0))
        .text_size(px(FONT_CHIP))
        .child(
            div()
                .debug_selector(|| format!("settings-label-{label}"))
                .flex()
                .items_center()
                .w(px(180.0))
                .min_h(px(BUTTON_H))
                .flex_none()
                .text_color(Hsla::from(t.text_muted))
                .child(
                    div()
                        .debug_selector(|| format!("settings-text-{label}"))
                        .min_w_0()
                        .child(label.to_owned()),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.0))
                .flex_1()
                .min_w_0()
                .children(chips),
        )
}

/// Ein Kästchen mit Text in Schrift und Rand der übrigen Zeilen.
fn check_line(id: &'static str, label: &str, on: bool, t: &Theme) -> gpui::Stateful<gpui::Div> {
    check_row(id, label, on, t)
        .mx_0()
        .px_0()
        .text_size(px(FONT_CHIP))
}

/// Ein Knopf zur Auswahl, der gewählte ist hervorgehoben.
fn chip(
    id: impl Into<gpui::ElementId>,
    label: &str,
    selected: bool,
    t: &Theme,
) -> gpui::Stateful<gpui::Div> {
    let id = id.into();
    let base = div()
        .debug_selector(|| id.to_string())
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

/// Eine Zeile mit Text links und Knöpfen rechts.
fn list_row(t: &Theme) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .min_h(px(30.0))
        .text_size(px(FONT_CHIP))
        .text_color(Hsla::from(t.text))
}

/// Ein Pfad, der in der Zeile gekürzt wird.
fn path_cell(text: String) -> gpui::Div {
    div()
        .debug_selector(|| format!("settings-path-{text}"))
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .child(text)
}

/// Kleine Zwischenüberschrift im Bereich.
fn subhead(text: &str, t: &Theme) -> gpui::Div {
    div()
        .pt(px(8.0))
        .text_size(px(FONT_CHIP))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(Hsla::from(t.text_muted))
        .child(text.to_owned())
}

impl SettingsWindow {
    /// Der Bereich "Plugins": Suchordner, Scan, gefundene und gesperrte Plugins.
    fn render_plugins(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let muted = Hsla::from(t.text_muted);
        let mut body = div().flex().flex_col().child(subhead("Standardordner", t));
        for dir in self.plugins.defaults() {
            body = body.child(
                list_row(t)
                    .child(path_cell(dir.display().to_string()))
                    .child(div().text_color(muted).child("automatisch")),
            );
        }
        body = body.child(subhead("Eigene Ordner", t));
        if self.settings.plugin_dirs.is_empty() {
            body = body.child(
                div()
                    .py(px(4.0))
                    .text_size(px(FONT_CHIP))
                    .text_color(muted)
                    .child("Keine eigenen Ordner."),
            );
        }
        for (ix, dir) in self.settings.plugin_dirs.iter().enumerate() {
            body = body.child(
                list_row(t)
                    .child(path_cell(dir.display().to_string()))
                    .child(
                        chip(("settings-plugin-dir-remove", ix), "Entfernen", false, t).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.change(Change::RemovePluginDir(ix), cx)
                            }),
                        ),
                    ),
            );
        }
        let scanning = self.plugins.scanning();
        body = body.child(
            list_row(t)
                .pt(px(6.0))
                .child(
                    chip("settings-plugin-dir-add", "Ordner hinzufügen …", false, t)
                        .on_click(cx.listener(|this, _, _, cx| this.pick_plugin_dir(cx))),
                )
                .child(
                    chip(
                        "settings-plugin-rescan",
                        if scanning {
                            "Scannt …"
                        } else {
                            "Neu scannen"
                        },
                        false,
                        t,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.rescan(cx))),
                )
                .child(div().text_color(muted).child(self.plugins.status())),
        );
        body = body.child(subhead(
            &format!("Gefundene Plugins ({})", self.plugins.plugins().len()),
            t,
        ));
        if self.plugins.plugins().is_empty() {
            body = body.child(
                div()
                    .py(px(4.0))
                    .text_size(px(FONT_CHIP))
                    .text_color(muted)
                    .child("Keine Plugins gefunden."),
            );
        }
        for entry in self.plugins.plugins() {
            let vendor = if entry.vendor.is_empty() {
                String::new()
            } else {
                format!("{} · ", entry.vendor)
            };
            body = body.child(
                list_row(t)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(format!("{} ", entry.name))
                            .child(div().text_color(muted).child(format!(
                                "{vendor}{} · {}",
                                entry.kind.label(),
                                entry.format.label()
                            ))),
                    )
                    .child(
                        div()
                            .w(px(160.0))
                            .flex_none()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_color(muted)
                            .child(entry.path.display().to_string()),
                    ),
            );
        }
        if !self.plugins.blocked().is_empty() {
            body = body.child(subhead(
                &format!("Gesperrt ({})", self.plugins.blocked().len()),
                t,
            ));
        }
        for (ix, blocked) in self.plugins.blocked().iter().enumerate() {
            let path: PathBuf = blocked.path.clone();
            body = body.child(
                list_row(t)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(path.display().to_string())
                            .child(div().text_color(muted).child(blocked.reason.clone())),
                    )
                    .child(
                        chip(("settings-plugin-unblock", ix), "Freigeben", false, t).on_click(
                            cx.listener(move |this, _, _, cx| {
                                let dirs = this.settings.plugin_dirs.clone();
                                if this.plugins.unblock(&path, &dirs) {
                                    this.watch_scan(cx);
                                    cx.notify();
                                }
                            }),
                        ),
                    ),
            );
        }
        body
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let s = self.settings.clone();

        let mut themes = Vec::new();
        for (ix, mode) in [ThemeMode::Dark, ThemeMode::Light].into_iter().enumerate() {
            themes.push(
                chip(
                    ("settings-theme", ix),
                    theme_label(mode),
                    s.theme == mode,
                    &t,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.change(Change::Theme(mode), cx))),
            );
        }

        let mut answers = Vec::new();
        for (ix, (answer, label)) in bpm_answer_choices().into_iter().enumerate() {
            answers.push(
                chip(("settings-answer", ix), label, s.bpm_answer == answer, &t).on_click(
                    cx.listener(move |this, _, _, cx| this.change(Change::BpmAnswer(answer), cx)),
                ),
            );
        }

        let mut logs = Vec::new();
        for (ix, minutes) in AUDIO_LOG_CHOICES.into_iter().enumerate() {
            logs.push(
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

        let mut grids = Vec::new();
        for (ix, snap) in grid_choices().into_iter().enumerate() {
            grids.push(
                chip(("settings-grid", ix), &snap.label(), s.grid == snap, &t).on_click(
                    cx.listener(move |this, _, _, cx| this.change(Change::Grid(snap), cx)),
                ),
            );
        }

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
                    .child(path_cell(path.display().to_string()))
                    .child(
                        chip(("settings-fav-remove", ix), "Entfernen", false, &t).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.change(Change::RemoveFavorite(ix), cx)
                            }),
                        ),
                    ),
            );
        }

        let plugins = self.render_plugins(&t, cx);

        let rows = div()
            .flex()
            .flex_col()
            .child(section("Allgemein", &t))
            .child(labeled("Theme", themes, &t))
            .child(
                check_line(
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
            .child(labeled("BPM automatisch erkennen?", answers, &t))
            .child(
                check_line(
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
            .child(labeled("Standard-Raster", grids, &t))
            .child(
                check_line(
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
            .child(section("Plugins", &t))
            .child(plugins)
            .child(section("Audio", &t))
            .child(labeled("Audio Logger (Master, im Speicher)", logs, &t))
            .child(
                div().py(px(8.0)).child(
                    chip("settings-audio", "Audio Einstellungen öffnen …", false, &t)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::OpenAudio))),
                ),
            );

        // Die Zeilen liegen in einer eigenen Spalte: direkt in der begrenzten Fläche würde Flex
        // sie stauchen, statt dass die Fläche scrollt.
        let content = div()
            .id("settings-content")
            .debug_selector(|| "settings-content".into())
            .min_h_0()
            .max_h(px(CONTENT_MAX_H))
            .overflow_y_scroll()
            .child(rows);

        let panel = div()
            .id("settings-window")
            .debug_selector(|| "settings-window".into())
            .key_context("Settings")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event, _window, cx| this.on_key(event, cx)))
            .occlude()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .w(px(WINDOW_W))
            .max_h_full()
            .p(px(20.0))
            .rounded(px(POPUP_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .bg(Hsla::from(t.panel))
            .shadow_lg()
            .text_color(Hsla::from(t.text))
            .child(
                div()
                    .flex_none()
                    .text_size(px(FONT_POPUP_TITLE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .debug_selector(|| "settings-title".into())
                    .child("Einstellungen"),
            )
            .child(content)
            .child(
                div().flex().flex_none().justify_end().child(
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
            .py(px(WINDOW_MARGIN))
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
#[path = "settings_view_tests.rs"]
mod layout_tests;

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
