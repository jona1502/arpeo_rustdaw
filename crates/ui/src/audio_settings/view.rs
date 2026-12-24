//! Das Fenster "Audio Einstellungen" als gpui Ansicht.
//!
//! Stil wie das Send Fenster: Fläche `panel`, Rahmen `border_strong`, Radius und Schatten. Die
//! Ansicht zeichnet nur und meldet Eingaben als [`AudioSettingsEvent`], den Zustand führt das
//! [`SettingsModel`].

use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use super::devices::{AudioSelection, DeviceList, StreamTiming};
use super::model::{MessageKind, SettingsModel};
use crate::assets::{Icon, icon};
use crate::design::{
    DROPDOWN_H, FIELD_RADIUS, FONT_CHIP, FONT_LABEL, FONT_POPUP_TITLE, POPUP_HEADER_H, POPUP_PAD_X,
    POPUP_RADIUS,
};
use crate::layer;
use crate::theme::Theme;
use crate::widgets::dropdown::{Dropdown, DropdownEvent};

/// Breite des Fensters in Pixeln.
pub const WINDOW_W: f32 = 660.0;
/// Breite der Beschriftungen links in Pixeln.
const LABEL_W: f32 = 150.0;
/// Abstand zwischen Beschriftung und Auswahlfeld in Pixeln.
const LABEL_GAP: f32 = 12.0;
/// Abstand zum oberen und unteren Rand des Hauptfensters, wenn der Platz knapp ist.
const WINDOW_MARGIN: f32 = 12.0;
/// Breite der Auswahlfelder in Pixeln.
const FIELD_W: f32 = 440.0;
/// Höhe der Knöpfe in Pixeln.
const BUTTON_H: f32 = 30.0;
/// Breite der Knöpfe in Pixeln.
const BUTTON_W: f32 = 108.0;

/// Was das Fenster meldet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioSettingsEvent {
    /// "Anwenden" mit der gewählten Auswahl. Das Fenster wartet auf [`AudioSettings::applied`]
    /// oder [`AudioSettings::failed`].
    Apply(AudioSelection),
    /// "Neu suchen": die Geräteliste erneut abfragen. Die Antwort kommt über
    /// [`AudioSettings::set_devices`].
    Refresh,
    /// "Schließen", Escape oder das Kreuz.
    Close,
}

/// Das Fenster Audio Einstellungen.
pub struct AudioSettings {
    model: SettingsModel,
    theme: Theme,
    focus: FocusHandle,
    output: Entity<Dropdown>,
    input: Entity<Dropdown>,
    channels: Entity<Dropdown>,
    midi: Entity<Dropdown>,
    rate: Entity<Dropdown>,
    buffer: Entity<Dropdown>,
}

impl AudioSettings {
    /// Neues Fenster. `current` ist, was läuft, `dropouts` der Zähler der Aussetzer. Die
    /// Geräteliste kommt später über [`AudioSettings::set_devices`], bis dahin steht "Geräte
    /// werden gesucht".
    pub fn new(
        current: AudioSelection,
        dropouts: Option<u32>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut model = SettingsModel::new(current);
        model.set_dropouts(dropouts);
        let field = |cx: &mut Context<Self>| {
            cx.new(|_| {
                Dropdown::new(Vec::new(), None, theme)
                    .with_width(FIELD_W)
                    .on_layer(layer::MODAL)
            })
        };
        let (output, input, channels, midi, rate, buffer) = (
            field(cx),
            field(cx),
            field(cx),
            field(cx),
            field(cx),
            field(cx),
        );
        cx.subscribe(&output, |this, _, event: &DropdownEvent, cx| {
            let DropdownEvent::Selected(ix) = *event;
            if this.model.choose_output(ix) {
                this.sync(cx);
            }
        })
        .detach();
        cx.subscribe(&input, |this, _, event: &DropdownEvent, cx| {
            let DropdownEvent::Selected(ix) = *event;
            if this.model.choose_input(ix) {
                this.sync(cx);
            }
        })
        .detach();
        cx.subscribe(&channels, |this, _, event: &DropdownEvent, cx| {
            let DropdownEvent::Selected(ix) = *event;
            if this.model.choose_channels(ix) {
                this.sync(cx);
            }
        })
        .detach();
        cx.subscribe(&midi, |this, _, event: &DropdownEvent, cx| {
            let DropdownEvent::Selected(ix) = *event;
            if this.model.choose_midi(ix) {
                this.sync(cx);
            }
        })
        .detach();
        cx.subscribe(&rate, |this, _, event: &DropdownEvent, cx| {
            let DropdownEvent::Selected(ix) = *event;
            if this.model.choose_rate(ix) {
                this.sync(cx);
            }
        })
        .detach();
        cx.subscribe(&buffer, |this, _, event: &DropdownEvent, cx| {
            let DropdownEvent::Selected(ix) = *event;
            if this.model.choose_buffer(ix) {
                this.sync(cx);
            }
        })
        .detach();
        Self {
            model,
            theme,
            focus: cx.focus_handle(),
            output,
            input,
            channels,
            midi,
            rate,
            buffer,
        }
    }

    /// Die Antwort auf die Geräteabfrage.
    pub fn set_devices(&mut self, result: Result<DeviceList, String>, cx: &mut Context<Self>) {
        self.model.set_devices(result);
        self.sync(cx);
    }

    /// Die Ausgabe läuft jetzt mit dieser Auswahl.
    pub fn applied(&mut self, selection: AudioSelection, cx: &mut Context<Self>) {
        self.model.applied_ok(selection);
        self.sync(cx);
    }

    /// Anwenden ist gescheitert, die alte Ausgabe läuft weiter.
    pub fn failed(&mut self, text: String, cx: &mut Context<Self>) {
        self.model.apply_failed(text);
        cx.notify();
    }

    /// Setzt die Messung des laufenden Streams und zeichnet nur bei einer Änderung neu.
    pub fn set_timing(&mut self, timing: Option<StreamTiming>, cx: &mut Context<Self>) {
        if self.model.set_timing(timing) {
            cx.notify();
        }
    }

    /// Setzt den Zähler der Aussetzer und zeichnet nur bei einer Änderung neu.
    pub fn set_dropouts(&mut self, dropouts: Option<u32>, cx: &mut Context<Self>) {
        if self.model.set_dropouts(dropouts) {
            cx.notify();
        }
    }

    /// Wechselt das Theme, auch in den Auswahlfeldern.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        for dropdown in [
            &self.output,
            &self.input,
            &self.channels,
            &self.midi,
            &self.rate,
            &self.buffer,
        ] {
            dropdown.update(cx, |d, cx| d.set_theme(theme, cx));
        }
        cx.notify();
    }

    /// Übernimmt die Listen des Modells in die Auswahlfelder.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let m = &self.model;
        let fields = [
            (&self.output, m.output_items(), m.output_selected()),
            (&self.input, m.input_items(), m.input_selected()),
            (&self.channels, m.channel_items(), m.channel_selected()),
            (&self.midi, m.midi_items(), m.midi_selected()),
            (&self.rate, m.rate_items(), m.rate_selected()),
            (&self.buffer, m.buffer_items(), m.buffer_selected()),
        ];
        for (dropdown, items, selected) in fields {
            dropdown.update(cx, |d, cx| {
                d.set_items(items, cx);
                d.set_selected(selected, cx);
            });
        }
        cx.notify();
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        if let Some(selection) = self.model.begin_apply() {
            cx.emit(AudioSettingsEvent::Apply(selection));
            cx.notify();
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.model.begin_refresh() {
            cx.emit(AudioSettingsEvent::Refresh);
            cx.notify();
        }
    }

    fn toggle_advanced(&mut self, cx: &mut Context<Self>) {
        let on = !self.model.shows_advanced();
        if self.model.set_show_advanced(on) {
            self.sync(cx);
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => cx.emit(AudioSettingsEvent::Close),
            "enter" => self.apply(cx),
            _ => {}
        }
    }
}

impl EventEmitter<AudioSettingsEvent> for AudioSettings {}

impl Focusable for AudioSettings {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Eine Zeile: Beschriftung links mit optionalem Hinweis darunter, Inhalt rechts.
fn row(
    label: &'static str,
    hint: Option<&'static str>,
    t: &Theme,
    content: impl IntoElement,
) -> gpui::Div {
    let mut text = div()
        .debug_selector(|| format!("audio-label-{label}"))
        .flex()
        .flex_col()
        .w(px(LABEL_W))
        .flex_none()
        .child(
            div()
                .text_size(px(FONT_LABEL))
                .text_color(Hsla::from(t.text))
                .child(label),
        );
    if let Some(hint) = hint {
        text = text.child(
            div()
                .text_size(px(FONT_CHIP))
                .text_color(Hsla::from(t.text_dim))
                .child(hint),
        );
    }
    div()
        .flex()
        .items_center()
        .gap(px(LABEL_GAP))
        .min_h(px(DROPDOWN_H))
        .child(text)
        .child(
            div()
                .debug_selector(|| format!("audio-field-{label}"))
                .child(content),
        )
}

/// Ein Knopf, aktiv mit Akzent oder gedämpft.
fn button(
    id: &'static str,
    label: &str,
    primary: bool,
    enabled: bool,
    t: &Theme,
) -> gpui::Stateful<gpui::Div> {
    let base = div()
        .id(id)
        .debug_selector(|| id.into())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(BUTTON_W))
        .h(px(BUTTON_H))
        .rounded(px(FIELD_RADIUS))
        .text_size(px(FONT_LABEL))
        .font_weight(FontWeight::MEDIUM)
        .child(label.to_owned());
    match (primary, enabled) {
        (true, true) => base
            .bg(Hsla::from(t.accent))
            .text_color(Hsla::from(t.on_accent))
            .cursor_pointer(),
        (true, false) => base
            .bg(Hsla::from(t.control))
            .text_color(Hsla::from(t.text_dim)),
        (false, true) => base
            .bg(Hsla::from(t.control))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .text_color(Hsla::from(t.text))
            .cursor_pointer(),
        (false, false) => base
            .bg(Hsla::from(t.control))
            .border_1()
            .border_color(Hsla::from(t.border))
            .text_color(Hsla::from(t.text_dim)),
    }
}

impl Render for AudioSettings {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let m = &self.model;
        let text = Hsla::from(t.text);
        let apply_label = if m.is_busy() {
            "Wende an …"
        } else {
            "Anwenden"
        };
        let status = if m.is_loading() {
            Some((MessageKind::Info, "Geräte werden gesucht …".to_owned()))
        } else {
            m.message().map(|msg| (msg.kind, msg.text.clone()))
        };
        let status = status.map(|(kind, text)| {
            let color = match kind {
                MessageKind::Info => t.text_muted,
                MessageKind::Error => t.rec,
            };
            div()
                .w_full()
                .text_size(px(FONT_CHIP))
                .text_color(Hsla::from(color))
                .child(text)
        });
        // Ein Auswahlfeld mit einer gedämpften Zeile darunter, etwa auf welchem Gerät es spielt.
        let field_with_line = |field: Entity<Dropdown>, line: Option<String>| {
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .w(px(FIELD_W))
                .child(field)
                .children(line.map(|line| {
                    div()
                        .text_size(px(FONT_CHIP))
                        .text_color(Hsla::from(t.text_muted))
                        .child(line)
                }))
        };
        let advanced_label = if m.shows_advanced() {
            "ALSA Geräte ausblenden"
        } else {
            "Erweitert: ALSA Geräte zeigen"
        };
        let advanced = m.has_advanced().then(|| {
            div()
                .id("audio-settings-advanced")
                .text_size(px(FONT_CHIP))
                .text_color(Hsla::from(t.text_dim))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.toggle_advanced(cx)),
                )
                .child(advanced_label)
        });
        let value = |s: String| {
            div()
                .w(px(FIELD_W))
                .text_size(px(FONT_LABEL))
                .text_color(text)
                .child(s)
        };
        let dropouts = div()
            .flex()
            .flex_col()
            .w(px(FIELD_W))
            .child(
                div()
                    .text_size(px(FONT_LABEL))
                    .text_color(text)
                    .child(m.dropout_text()),
            )
            .child(
                div()
                    .text_size(px(FONT_CHIP))
                    .text_color(Hsla::from(t.text_dim))
                    .child(
                        "Zählt Stream Fehler, Unterläufe (Xruns) im Treiber und Blöcke, \
                         die länger dauerten als sie lang sind.",
                    ),
            );

        let panel = div()
            .id("audio-settings")
            .debug_selector(|| "audio-settings".into())
            .key_context("AudioSettings")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event, _window, cx| this.on_key(event, cx)))
            .occlude()
            .flex()
            .flex_col()
            .w(px(WINDOW_W))
            .max_h_full()
            .rounded(px(POPUP_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .bg(Hsla::from(t.panel))
            .shadow_lg()
            .text_color(text)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_none()
                    .h(px(POPUP_HEADER_H))
                    .pl(px(POPUP_PAD_X))
                    .pr(px(10.0))
                    .border_b_1()
                    .border_color(Hsla::from(t.border))
                    .child(
                        div()
                            .text_size(px(FONT_POPUP_TITLE))
                            .font_weight(FontWeight::MEDIUM)
                            .child("Audio Einstellungen"),
                    )
                    .child(
                        div()
                            .id("audio-settings-close")
                            .debug_selector(|| "audio-settings-close".into())
                            .w(px(20.0))
                            .h(px(20.0))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|_, _, _, cx| cx.emit(AudioSettingsEvent::Close)),
                            )
                            .child(icon(Icon::Close).w(px(20.0)).h(px(20.0)).text_color(text)),
                    ),
            )
            .child(
                // Bei wenig Platz scrollen die Zeilen, Kopf und Knöpfe bleiben stehen.
                div()
                    .id("audio-settings-rows")
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(14.0))
                            .p(px(POPUP_PAD_X))
                            .pb(px(14.0))
                            .child(row(
                                "Ausgabegerät",
                                None,
                                &t,
                                field_with_line(self.output.clone(), m.playing_text()),
                            ))
                            .child(row(
                                "Eingabegerät",
                                Some("für Aufnahme und Mithören"),
                                &t,
                                field_with_line(self.input.clone(), m.input_device_text()),
                            ))
                            .child(row(
                                "Eingangskanäle",
                                Some("Mono wird mittig gespielt"),
                                &t,
                                field_with_line(self.channels.clone(), m.input_channels_text()),
                            ))
                            .child(row(
                                "MIDI Eingang",
                                Some("spielt das Instrument der gewählten MIDI Spur"),
                                &t,
                                field_with_line(self.midi.clone(), m.midi_text()),
                            ))
                            .children(
                                advanced
                                    .map(|toggle| div().pl(px(LABEL_W + LABEL_GAP)).child(toggle)),
                            )
                            .child(row("Sample Rate", None, &t, self.rate.clone()))
                            .child(row("Puffergröße", None, &t, self.buffer.clone()))
                            .child(row(
                                "Latenz",
                                Some("aus Puffer und Rate"),
                                &t,
                                value(m.latency_text()),
                            ))
                            .child(row(
                                "Gemessen",
                                Some("Block und Ausgabe Latenz laut Treiber"),
                                &t,
                                value(m.timing_text()),
                            ))
                            .child(row("Aussetzer", None, &t, dropouts)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(px(14.0))
                    .px(px(POPUP_PAD_X))
                    .pb(px(POPUP_PAD_X))
                    .child(div().min_h(px(16.0)).children(status))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                button(
                                    "audio-settings-refresh",
                                    "Neu suchen",
                                    false,
                                    !m.is_loading(),
                                    &t,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| this.refresh(cx)),
                                ),
                            )
                            .child(div().flex_1())
                            .child(
                                button(
                                    "audio-settings-apply",
                                    apply_label,
                                    true,
                                    m.can_apply(),
                                    &t,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| this.apply(cx)),
                                ),
                            )
                            .child(
                                button("audio-settings-close-button", "Schließen", false, true, &t)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|_, _, _, cx| {
                                            cx.emit(AudioSettingsEvent::Close)
                                        }),
                                    ),
                            ),
                    ),
            );

        // Der Hintergrund fängt Klicks ab und gibt dem Fenster den Fokus zurück: modal, ein Klick
        // daneben schließt nichts.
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
                        cx.listener(|this, _, window, cx| window.focus(&this.focus, cx)),
                    ),
            )
            .child(panel)
    }
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
