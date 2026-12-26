//! Kopfleiste der Piano Roll: Knöpfe für Grundton, Skala, Akkord, Ghost Notes,
//! Schritteingabe und die Werkzeug Dialoge.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement,
    SharedString, Styled, div, px,
};

use super::super::notes::pitch_name;
use super::super::tools::dialog::ToolKind;
use super::PianoRollView;
use crate::design::{FONT_CHIP, FONT_SMALL};

/// Höhe einer Zeile der Kopfleiste.
const HEADER_ROW_H: f32 = 26.0;
/// So breit ist die Kopfleiste in einer Zeile, darunter bricht sie in zwei um.
const HEADER_ONE_ROW_W: f32 = 1500.0;
/// So viel mehr braucht sie bei Schritteingabe oder Tastaturklavier.
const HEADER_MODE_W: f32 = 260.0;

/// Breite von Spur und Instrument, längere Namen sind abgeschnitten.
const TITLE_MAX_W: f32 = 240.0;

impl PianoRollView {
    /// Höhe der Kopfleiste. In einem schmalen Fenster hat sie zwei Zeilen, sonst wären die letzten
    /// Knöpfe nicht zu erreichen.
    pub(super) fn header_h(&self) -> f32 {
        let width = self.bounds.get().size.width.as_f32();
        let mode = if self.step_mode || self.typing_mode {
            HEADER_MODE_W
        } else {
            0.0
        };
        if width > 0.0 && width < HEADER_ONE_ROW_W + mode {
            2.0 * HEADER_ROW_H
        } else {
            HEADER_ROW_H
        }
    }

    /// Kopfleiste mit den Auswahlknöpfen. Jeder Klick schaltet den Wert weiter.
    pub(super) fn header(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let t = self.theme;
        let root = format!("Grundton {}", self.scale.root_name());
        let scale = format!("Skala {}", self.scale.scale.label());
        let chord = format!("Akkord {}", self.stamp.label());
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .content_center()
            .gap_x(px(6.0))
            .gap_y(px(4.0))
            .px(px(8.0))
            .h(px(self.header_h()))
            .overflow_hidden()
            .flex_none()
            .bg(Hsla::from(t.panel))
            .border_b_1()
            .border_color(Hsla::from(t.border_strong))
            .children(self.title_label())
            .child(self.header_button(root, cx, |v, _| v.scale = v.scale.next_root()))
            .child(self.header_button(scale, cx, |v, _| v.scale = v.scale.next_scale()))
            .child(self.header_button(chord, cx, |v, _| v.stamp = v.stamp.next()))
            .child(self.styled_button(
                "Sperre".to_owned(),
                self.scale_lock,
                cx,
                Self::toggle_scale_lock_button,
            ))
            .child(self.header_button("An Skala".to_owned(), cx, Self::snap_to_scale))
            .child(self.styled_button(
                "Ghost".to_owned(),
                self.ghost.visible,
                cx,
                Self::toggle_ghosts,
            ))
            .when(self.ghost.visible, |d| {
                d.child(
                    self.header_button(self.ghost.source.label().to_owned(), cx, |v, _| {
                        v.ghost = v.ghost.next_source()
                    }),
                )
            })
            .child(
                div()
                    .debug_selector(|| "piano-audition".into())
                    .flex_none()
                    .child(self.styled_button(
                        "Noten anhören".to_owned(),
                        self.audition_on,
                        cx,
                        Self::toggle_audition,
                    )),
            )
            .child(self.styled_button(
                "Mitlaufen".to_owned(),
                self.follow.enabled(),
                cx,
                Self::toggle_follow,
            ))
            .child(self.step_button(cx))
            .child(self.typing_button(cx))
            .child(self.tool_button("Quantisieren…", ToolKind::Quantize, cx))
            .child(self.tool_button("Arp…", ToolKind::Arp, cx))
            .child(self.tool_button("Strum…", ToolKind::Strum, cx))
            .child(self.tool_button("Humanisieren…", ToolKind::Humanize, cx))
            .child(self.tool_button("Legato…", ToolKind::Legato, cx))
            .when(self.typing_mode, |d| {
                d.child(self.styled_button(
                    "Quantisieren".to_owned(),
                    self.typing_quantize,
                    cx,
                    Self::toggle_typing_quantize,
                ))
            })
            .when(self.step_mode, |d| d.child(self.octave_label()))
            .when(self.typing_mode, |d| d.child(self.typing_label()))
            .child(
                div()
                    .debug_selector(|| "piano-names".into())
                    .child(
                        self.styled_button("Namen".to_owned(), self.show_names, cx, |v, _| {
                            v.show_names = !v.show_names
                        }),
                    ),
            )
    }

    /// Spur und Instrument, zum Beispiel "Keys · Synth".
    fn title_label(&self) -> Option<impl IntoElement + use<>> {
        let (track, instrument) = self.title.clone()?;
        let t = self.theme;
        Some(
            div()
                .debug_selector(|| "piano-title".into())
                .flex()
                .flex_none()
                .gap(px(5.0))
                .max_w(px(TITLE_MAX_W))
                .mr(px(6.0))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_size(px(FONT_CHIP))
                .text_color(Hsla::from(t.text))
                .child(track)
                .child(
                    div()
                        .text_color(Hsla::from(t.text_muted))
                        .child(SharedString::from(format!("· {instrument}"))),
                ),
        )
    }

    /// Schalter der Schritteingabe, gefärbt solange sie an ist.
    fn step_button(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        self.styled_button(
            "Eingabe".to_owned(),
            self.step_mode,
            cx,
            Self::toggle_step_mode,
        )
    }

    /// Schalter des Tastaturklaviers (Strg+K), gefärbt solange es an ist.
    fn typing_button(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        self.styled_button(
            "Tastatur".to_owned(),
            self.typing_mode,
            cx,
            Self::toggle_typing_mode,
        )
    }

    /// Knopf, der den Werkzeug Dialog `kind` öffnet, gefärbt solange er offen ist.
    fn tool_button(
        &self,
        label: &'static str,
        kind: ToolKind,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = self.theme;
        let bg = if self.tool_open == Some(kind) {
            t.control.mix(t.accent, 45)
        } else {
            t.control
        };
        div()
            .flex()
            .items_center()
            .px(px(8.0))
            .h(px(HEADER_ROW_H - 6.0))
            .rounded(px(4.0))
            .bg(Hsla::from(bg))
            .border_1()
            .border_color(Hsla::from(t.border))
            .text_size(px(FONT_SMALL))
            .text_color(Hsla::from(t.text))
            .cursor_pointer()
            .child(SharedString::from(label))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    this.open_tool(kind, cx);
                    if let Some(focus) = &this.focus {
                        window.focus(focus, cx);
                    }
                    cx.stop_propagation();
                }),
            )
    }

    /// Oktave und Velocity des Tastaturklaviers, zum Beispiel "C4 · Velocity 100".
    fn typing_label(&self) -> impl IntoElement + use<> {
        let midi = (i16::from(self.typing.octave()) + 1) * 12;
        let text = format!(
            "{} · Velocity {}",
            pitch_name(u8::try_from(midi).unwrap_or(0)),
            self.typing.velocity()
        );
        div()
            .text_size(px(FONT_SMALL))
            .text_color(Hsla::from(self.theme.text_muted))
            .child(SharedString::from(text))
    }

    /// Aktuelle Oktave der Schritteingabe als Name des tiefsten C, zum Beispiel "C4".
    fn octave_label(&self) -> impl IntoElement + use<> {
        let midi = (i16::from(self.step.octave()) + 1) * 12;
        let name = pitch_name(u8::try_from(midi).unwrap_or(0));
        div()
            .text_size(px(FONT_SMALL))
            .text_color(Hsla::from(self.theme.text_muted))
            .child(SharedString::from(name))
    }

    /// Ein Knopf der Kopfleiste, `step` schaltet die Einstellung weiter.
    fn header_button(
        &self,
        label: String,
        cx: &Context<Self>,
        step: fn(&mut Self, &mut Context<Self>),
    ) -> impl IntoElement + use<> {
        self.styled_button(label, false, cx, step)
    }

    /// Knopf der Kopfleiste, `active` färbt ihn zum Akzent hin.
    fn styled_button(
        &self,
        label: String,
        active: bool,
        cx: &Context<Self>,
        step: fn(&mut Self, &mut Context<Self>),
    ) -> impl IntoElement + use<> {
        let t = self.theme;
        let bg = if active {
            t.control.mix(t.accent, 45)
        } else {
            t.control
        };
        div()
            .flex()
            .items_center()
            .px(px(8.0))
            .h(px(HEADER_ROW_H - 6.0))
            .rounded(px(4.0))
            .bg(Hsla::from(bg))
            .border_1()
            .border_color(Hsla::from(t.border))
            .text_size(px(FONT_SMALL))
            .text_color(Hsla::from(t.text))
            .cursor_pointer()
            .child(SharedString::from(label))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    step(this, cx);
                    // Die Tasten der Schritteingabe brauchen den Fokus der Ansicht.
                    if let Some(focus) = &this.focus {
                        window.focus(focus, cx);
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
    }
}
