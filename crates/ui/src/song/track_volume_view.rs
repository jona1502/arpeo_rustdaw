//! Ansicht des Lautstärke Reglers im Spurkopf, die Logik steht in
//! [`crate::song::track_volume`].
//!
//! Eine waagrechte Bahn mit Füllung in Akzentfarbe und rundem Griff wie die Regler im Send
//! Fenster. Der Wert kommt bei jedem Zeichnen aus dem Projekt der Seite, die Ansicht hält
//! keinen eigenen. Ziehen (mit Umschalt fein), Mausrad und Doppelklick wirken über die Seite.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    Context, DispatchPhase, Div, Hsla, InteractiveElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, ScrollEvent, Stateful, StatefulInteractiveElement,
    Styled, canvas, div, px,
};
use rustdaw_model::{Track, TrackId};

use crate::design::{FONT_SMALL, SLIDER_THUMB, SLIDER_THUMB_RING, SLIDER_TRACK_H};
use crate::midi_learn::ControlTarget;
use crate::mixer::format_db;
use crate::pages::song::{SongEvent, SongPage};
use crate::shell::midi_learn::midi_click;
use crate::theme::Theme;
use crate::widgets::slider::Scale;

/// Höhe der Klickfläche des Reglers.
pub const HIT_H: f32 = 14.0;
/// Abstand zwischen Name und Pegel, solange der Pegel sichtbar ist.
const VALUE_PAD_L: f32 = 4.0;

/// Linke Kante und Länge der Bahn je Spur im Fenster, vom letzten Zeichnen gemessen.
pub type VolumeBounds = Rc<RefCell<HashMap<TrackId, (f32, f32)>>>;

/// Der Regler der Spur, `width` breit. `dragging` meldet, dass gerade an ihm gezogen wird:
/// dann folgt er der Maus im ganzen Fenster.
pub fn slider(
    track: &Track,
    width: f32,
    dragging: bool,
    bounds: &VolumeBounds,
    t: &Theme,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let t = *t;
    let id = track.id;
    let inner = (width - SLIDER_THUMB).max(0.0);
    let frac = Scale::Level.to_frac(track.volume_db);
    let half = SLIDER_THUMB / 2.0;
    let rail_top = (HIT_H - SLIDER_TRACK_H) / 2.0;
    let rail = |w: f32, color| {
        div()
            .absolute()
            .left(px(half))
            .top(px(rail_top))
            .w(px(w))
            .h(px(SLIDER_TRACK_H))
            .rounded_full()
            .bg(Hsla::from(color))
    };
    let bounds = bounds.clone();
    let page = cx.entity();
    let slider = div()
        .id(format!("track-volume-{}", id.0))
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(HIT_H))
        .cursor_pointer()
        .on_hover(cx.listener(move |page, hovered: &bool, _, cx| {
            page.hover_volume(id, *hovered, cx);
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |page, event: &MouseDownEvent, _, cx| {
                let x = f32::from(event.position.x);
                page.volume_down(id, x, event.click_count, event.modifiers.shift, cx);
            }),
        )
        .on_scroll(cx.listener(move |page, event: &ScrollEvent, _, cx| {
            let dy = f32::from(event.delta.pixel_delta(px(20.0)).y);
            if dy != 0.0 && dy.is_finite() {
                page.nudge_track_volume(id, dy > 0.0, cx);
            }
            // Über dem Regler gehört das Rad ihm, die Liste scrollt nicht mit.
            cx.stop_propagation();
        }))
        .child(rail(inner, t.meter_bg))
        .child(rail(frac * inner, t.accent))
        .child(
            div()
                .absolute()
                .left(px(frac * inner))
                .top(px((HIT_H - SLIDER_THUMB) / 2.0))
                .size(px(SLIDER_THUMB))
                .rounded_full()
                .border(px(SLIDER_THUMB_RING))
                .border_color(Hsla::from(t.text))
                .bg(Hsla::from(t.panel)),
        )
        .child(
            // Misst die Bahn und hört, solange gezogen wird, im ganzen Fenster ab.
            canvas(
                move |b, _, _| {
                    bounds.borrow_mut().insert(
                        id,
                        (
                            f32::from(b.origin.x) + half,
                            f32::from(b.size.width) - SLIDER_THUMB,
                        ),
                    );
                },
                move |_, (), window, _| {
                    if !dragging {
                        return;
                    }
                    let moved = page.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            let x = f32::from(event.position.x);
                            let pressed = event.pressed_button == Some(MouseButton::Left);
                            moved.update(cx, |page, cx| {
                                page.volume_move(x, event.modifiers.shift, pressed, cx);
                            });
                        }
                    });
                    let released = page.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            released.update(cx, |page, cx| page.volume_up(cx));
                        }
                    });
                },
            )
            .absolute()
            .size_full(),
        );
    midi_click(
        slider,
        ControlTarget::TrackVolume(id),
        cx,
        |_, target, at, cx| {
            cx.emit(SongEvent::MidiMenu { target, at });
        },
    )
}

/// Der Pegel neben dem Namen, etwa "-6.0 dB", solange der Regler überfahren oder gezogen wird.
pub fn value(track: &Track, dragging: bool, t: &Theme) -> Div {
    div()
        .flex_none()
        .pl(px(VALUE_PAD_L))
        .text_size(px(FONT_SMALL))
        .text_color(Hsla::from(if dragging { t.text } else { t.text_muted }))
        .whitespace_nowrap()
        .child(format!("{} dB", format_db(track.volume_db)))
}
