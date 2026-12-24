//! Regler für die Master Lautstärke in der Transportleiste.
//!
//! Bahn mit Verlauf von Grün über Gelb nach Rot, links vom Griff gefüllt, rechts davon auf der
//! Farbe der Pegelbahnen. Der Griff ist wie bei den Reglern im Send Fenster des Entwurfs ein
//! Kreis mit hellem Ring. Ziehen, Mausrad und Doppelklick wirken über die Shell.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Context, DispatchPhase, Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, ScrollEvent, Styled, canvas, div, px,
};

use super::volume::{color_at, db_text, db_to_pos};
use crate::design::{
    FONT_CHIP, VOLUME_HANDLE, VOLUME_HIT_H, VOLUME_TRACK_H, VOLUME_TRACK_W, VOLUME_TRACK_W_COMPACT,
    VOLUME_VALUE_W,
};
use crate::midi_learn::ControlTarget;
use crate::shell::Shell;
use crate::shell::midi_learn::with_midi_menu;
use crate::theme::Theme;

/// Anzahl der Farbstreifen, aus denen die Bahn den Verlauf zusammensetzt.
const STRIPES: usize = 60;

/// Was der Regler pro Bild braucht.
pub struct VolumeProps<'a> {
    /// Aktueller Pegel in dB.
    pub db: f32,
    /// Ob gerade gezogen wird.
    pub dragging: bool,
    /// Hier meldet die Bahn beim Zeichnen ihre linke Kante und Breite.
    pub track: Rc<Cell<(f32, f32)>>,
    /// Farben.
    pub theme: &'a Theme,
    /// Schmale Ausführung für kleine Fenster.
    pub compact: bool,
}

/// Zeichnet Bahn, Griff und Wert.
pub fn view(props: VolumeProps<'_>, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let t = *props.theme;
    let width = if props.compact {
        VOLUME_TRACK_W_COMPACT
    } else {
        VOLUME_TRACK_W
    };
    let pos = db_to_pos(props.db);
    let stripes = (0..STRIPES).map(|i| {
        let at = (i as f32 + 0.5) / STRIPES as f32;
        let color = if at <= pos {
            color_at(at, &t)
        } else {
            t.meter_bg
        };
        div().flex_1().h_full().bg(Hsla::from(color))
    });
    let half = VOLUME_HANDLE / 2.0;
    let track = props.track;
    let dragging = props.dragging;
    let shell = cx.entity();

    let area = div()
        .id("master-volume-track")
        .relative()
        .flex_none()
        .w(px(width + VOLUME_HANDLE))
        .h(px(VOLUME_HIT_H))
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|shell, event: &MouseDownEvent, _window, cx| {
                if event.click_count >= 2 {
                    shell.chrome.volume_dragging = false;
                    shell.set_master_db(0.0, cx);
                } else {
                    shell.chrome.volume_dragging = true;
                    shell.set_master_db_at(f32::from(event.position.x), cx);
                }
            }),
        )
        // Bahn: der innere Bereich ohne die halben Griffbreiten an den Enden.
        .child(
            div()
                .absolute()
                .left(px(half))
                .top(px((VOLUME_HIT_H - VOLUME_TRACK_H) / 2.0))
                .w(px(width))
                .h(px(VOLUME_TRACK_H))
                .rounded_full()
                .overflow_hidden()
                .flex()
                .children(stripes),
        )
        .child(
            div()
                .absolute()
                .left(px(pos * width))
                .top(px((VOLUME_HIT_H - VOLUME_HANDLE) / 2.0))
                .size(px(VOLUME_HANDLE))
                .rounded_full()
                .border_2()
                .border_color(Hsla::from(t.text))
                .bg(Hsla::from(t.panel)),
        )
        .child(
            canvas(
                {
                    let track = track.clone();
                    move |bounds, _window, _cx| {
                        track.set((
                            f32::from(bounds.origin.x) + half,
                            f32::from(bounds.size.width) - VOLUME_HANDLE,
                        ));
                    }
                },
                move |_bounds, _, window, _cx| {
                    if !dragging {
                        return;
                    }
                    // Solange gezogen wird, folgt der Regler der Maus auch außerhalb der Bahn.
                    let on_move = shell.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _window, cx| {
                        if phase == DispatchPhase::Capture {
                            let x = f32::from(event.position.x);
                            on_move.update(cx, |shell, cx| shell.set_master_db_at(x, cx));
                        }
                    });
                    let on_up = shell.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _window, cx| {
                        if phase == DispatchPhase::Capture {
                            on_up.update(cx, |shell, cx| {
                                shell.chrome.volume_dragging = false;
                                cx.notify();
                            });
                        }
                    });
                },
            )
            .absolute()
            .size_full(),
        );

    div()
        .id("master-volume")
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.0))
        .on_scroll(cx.listener(|shell, event: &ScrollEvent, _window, cx| {
            let dy = f32::from(event.delta.pixel_delta(px(20.0)).y);
            if dy != 0.0 && dy.is_finite() {
                shell.nudge_master_db(dy > 0.0, cx);
            }
        }))
        .child(with_midi_menu(area, ControlTarget::MasterVolume, cx))
        .child(
            div()
                .flex_none()
                .w(px(VOLUME_VALUE_W))
                .text_size(px(FONT_CHIP))
                .text_color(Hsla::from(if dragging { t.text } else { t.text_muted }))
                .child(db_text(props.db)),
        )
}
