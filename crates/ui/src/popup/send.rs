//! Send Fenster: Ziel, PRE/POST, Pegel, Panorama und Mute eines Sends.

use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FontWeight, Hsla, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Render, Styled, Window, div, px,
};
use rustdaw_model::{Send, TrackId};

use crate::assets::{Icon, icon};
use crate::design::{
    FONT_POPUP_TITLE, FONT_RULER, POPUP_H, POPUP_HEADER_H, POPUP_LEVEL_Y, POPUP_METER_X,
    POPUP_METER_Y, POPUP_MUTE_X, POPUP_MUTE_Y, POPUP_PAD_X, POPUP_PAN_Y, POPUP_RADIUS,
    POPUP_ROW1_Y, POPUP_SEGMENTED_X, POPUP_SLIDER_X, POPUP_VALUE_X, POPUP_W, SLIDER_THUMB,
    VALUE_FIELD_H,
};
use crate::layer;
use crate::theme::Theme;
use crate::widgets::checkbox::checkbox;
use crate::widgets::dropdown::{Dropdown, DropdownEvent};
use crate::widgets::mini_meter::mini_meter;
use crate::widgets::segmented::segmented;
use crate::widgets::slider::{Scale, Slider, SliderEvent};
use crate::widgets::value_field::{format_db, format_pan, value_field};

/// Ein mögliches Ziel eines Sends, meist ein Bus wie "Room Reverb".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendTarget {
    /// Spur, an die der Send geht.
    pub id: TrackId,
    /// Anzeigename in der Liste.
    pub name: String,
}

/// Titel des Fensters: "Lead Vocal · Send A". Der Buchstabe folgt dem Platz (0 ist A, 9 ist J),
/// darüber hinaus steht "?".
pub fn send_title(track_name: &str, send_index: usize) -> String {
    let letter = u8::try_from(send_index)
        .ok()
        .filter(|&i| i < 10)
        .map_or('?', |i| char::from(b'A' + i));
    format!("{track_name} \u{b7} Send {letter}")
}

/// Index des Ziels in der Liste, `None` für einen freien Platz oder ein unbekanntes Ziel.
pub fn target_index(targets: &[SendTarget], target: Option<TrackId>) -> Option<usize> {
    let id = target?;
    targets.iter().position(|t| t.id == id)
}

/// Spur zum Listenindex, `None` außerhalb der Liste.
pub fn target_at(targets: &[SendTarget], index: usize) -> Option<TrackId> {
    targets.get(index).map(|t| t.id)
}

/// Segment der Wahl PRE/POST: 0 für PRE, 1 für POST.
pub fn pre_post_index(pre_fader: bool) -> usize {
    if pre_fader { 0 } else { 1 }
}

/// Umkehrung von [`pre_post_index`]: nur Segment 0 ist vor dem Regler.
pub fn is_pre_fader(index: usize) -> bool {
    index == 0
}

/// Ereignis des [`SendPopup`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SendPopupEvent {
    /// Der Nutzer hat etwas geändert, mit dem vollständigen neuen Send. Das Fenster ändert
    /// kein Projekt, wer es besitzt, übernimmt den Send (und zeichnet Undo auf).
    Changed(Send),
    /// Das Schließen Kreuz wurde geklickt.
    Close,
}

/// Das Send Fenster "Lead Vocal · Send A" als gpui Ansicht.
///
/// Es arbeitet auf einer Kopie eines [`Send`] und meldet jede Änderung als
/// [`SendPopupEvent::Changed`]. Größe ist [`POPUP_W`] mal [`POPUP_H`], Position und
/// Schließen bei Klick daneben bestimmt der Aufrufer.
pub struct SendPopup {
    track_name: String,
    send_index: usize,
    send: Send,
    targets: Vec<SendTarget>,
    theme: Theme,
    meter: (f32, f32),
    dropdown: Entity<Dropdown>,
    level: Entity<Slider>,
    pan: Entity<Slider>,
}

impl SendPopup {
    /// Neues Fenster für den Send mit Platz `send_index` (0 ist A) der Spur `track_name`.
    /// `targets` sind die wählbaren Ziele in Listenreihenfolge.
    pub fn new(
        track_name: impl Into<String>,
        send_index: usize,
        send: Send,
        targets: Vec<SendTarget>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Self {
        let names = targets.iter().map(|t| t.name.clone()).collect();
        let dropdown = cx.new(|_| {
            Dropdown::new(names, target_index(&targets, send.target), theme).on_layer(layer::POPUP)
        });
        let level = cx.new(|_| Slider::new(Scale::Level, send.level_db, theme));
        let pan = cx.new(|_| Slider::new(Scale::Pan, send.pan, theme));
        cx.subscribe(&dropdown, |this, _, event: &DropdownEvent, cx| {
            let DropdownEvent::Selected(ix) = *event;
            this.send.target = target_at(&this.targets, ix);
            this.changed(cx);
        })
        .detach();
        cx.subscribe(&level, |this, _, event: &SliderEvent, cx| {
            let SliderEvent::Changed(db) = *event;
            this.send.level_db = db;
            this.changed(cx);
        })
        .detach();
        cx.subscribe(&pan, |this, _, event: &SliderEvent, cx| {
            let SliderEvent::Changed(pan) = *event;
            this.send.pan = pan;
            this.changed(cx);
        })
        .detach();
        Self {
            track_name: track_name.into(),
            send_index,
            send,
            targets,
            theme,
            meter: (0.0, 0.0),
            dropdown,
            level,
            pan,
        }
    }

    /// Der aktuelle Send mit allen Änderungen des Nutzers.
    pub fn send(&self) -> Send {
        self.send
    }

    /// Ersetzt den Send von außen (etwa nach Undo), ohne Ereignis.
    pub fn set_send(&mut self, send: Send, cx: &mut Context<Self>) {
        self.send = send;
        let selected = target_index(&self.targets, send.target);
        self.dropdown
            .update(cx, |d, cx| d.set_selected(selected, cx));
        self.level
            .update(cx, |s, cx| s.set_value(send.level_db, cx));
        self.pan.update(cx, |s, cx| s.set_value(send.pan, cx));
        cx.notify();
    }

    /// Setzt die Anzeige der Pegelanzeige (links, rechts, je 0 bis 1). Ohne Aufruf bleibt sie leer.
    pub fn set_meter(&mut self, left: f32, right: f32, cx: &mut Context<Self>) {
        self.meter = (left, right);
        cx.notify();
    }

    /// Wechselt das Theme, auch in den Bedienelementen.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        self.dropdown.update(cx, |d, cx| d.set_theme(theme, cx));
        self.level.update(cx, |s, cx| s.set_theme(theme, cx));
        self.pan.update(cx, |s, cx| s.set_theme(theme, cx));
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(SendPopupEvent::Changed(self.send));
        cx.notify();
    }

    fn set_pre_fader(&mut self, pre_fader: bool, cx: &mut Context<Self>) {
        if self.send.pre_fader != pre_fader {
            self.send.pre_fader = pre_fader;
            self.changed(cx);
        }
    }

    fn set_mute(&mut self, mute: bool, cx: &mut Context<Self>) {
        if self.send.mute != mute {
            self.send.mute = mute;
            self.changed(cx);
        }
    }
}

impl EventEmitter<SendPopupEvent> for SendPopup {}

/// Ein Element an fester Stelle, gemessen von der linken oberen Ecke des Fensters.
fn at(x: f32, y: f32) -> gpui::Div {
    div().absolute().left(px(x)).top(px(y))
}

impl Render for SendPopup {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let this = cx.entity();
        let text = Hsla::from(t.text);
        let row_label = |label: &'static str, y: f32| {
            at(POPUP_PAD_X, y)
                .flex()
                .items_center()
                .h(px(VALUE_FIELD_H))
                .text_size(px(FONT_RULER))
                .text_color(text)
                .child(label)
        };
        let slider_y = |y: f32| y + (VALUE_FIELD_H - SLIDER_THUMB) / 2.0;
        let on_segment = {
            let this = this.clone();
            move |ix: usize, _: &mut Window, cx: &mut App| {
                this.update(cx, |p, cx| p.set_pre_fader(is_pre_fader(ix), cx));
            }
        };
        let on_mute = {
            let this = this.clone();
            move |mute: bool, _: &mut Window, cx: &mut App| {
                this.update(cx, |p, cx| p.set_mute(mute, cx));
            }
        };
        div()
            .relative()
            .w(px(POPUP_W))
            .h(px(POPUP_H))
            .rounded(px(POPUP_RADIUS))
            .bg(Hsla::from(t.panel))
            .shadow_lg()
            .text_color(text)
            .child(
                at(0.0, 0.0)
                    .flex()
                    .items_center()
                    .w_full()
                    .h(px(POPUP_HEADER_H))
                    .pl(px(POPUP_PAD_X))
                    .text_size(px(FONT_POPUP_TITLE))
                    .font_weight(FontWeight::MEDIUM)
                    .child(send_title(&self.track_name, self.send_index)),
            )
            .child(
                at(1.0, POPUP_HEADER_H)
                    .w(px(POPUP_W - 2.0))
                    .h(px(1.0))
                    .bg(Hsla::from(t.border)),
            )
            .child(
                at(POPUP_W - 30.0, 8.0)
                    .id("send-popup-close")
                    .w(px(20.0))
                    .h(px(20.0))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| cx.emit(SendPopupEvent::Close)),
                    )
                    .child(icon(Icon::Close).w(px(20.0)).h(px(20.0)).text_color(text)),
            )
            .child(at(POPUP_PAD_X, POPUP_ROW1_Y).child(self.dropdown.clone()))
            .child(at(POPUP_SEGMENTED_X, POPUP_ROW1_Y).child(segmented(
                "send-pre-post",
                &["PRE", "POST"],
                pre_post_index(self.send.pre_fader),
                &t,
                on_segment,
            )))
            .child(row_label("Level", POPUP_LEVEL_Y))
            .child(at(POPUP_SLIDER_X, slider_y(POPUP_LEVEL_Y)).child(self.level.clone()))
            .child(
                at(POPUP_VALUE_X, POPUP_LEVEL_Y)
                    .child(value_field(format_db(self.send.level_db), &t)),
            )
            .child(row_label("Pan", POPUP_PAN_Y))
            .child(at(POPUP_SLIDER_X, slider_y(POPUP_PAN_Y)).child(self.pan.clone()))
            .child(at(POPUP_VALUE_X, POPUP_PAN_Y).child(value_field(format_pan(self.send.pan), &t)))
            .child(at(POPUP_METER_X, POPUP_METER_Y).child(mini_meter(
                self.meter.0,
                self.meter.1,
                &t,
            )))
            .child(at(POPUP_MUTE_X, POPUP_MUTE_Y).child(checkbox(
                "send-mute",
                "Mute",
                self.send.mute,
                &t,
                on_mute,
            )))
            .child(
                // Rahmen über dem Inhalt, damit die Maße von der äußeren Kante gelten.
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded(px(POPUP_RADIUS))
                    .border_1()
                    .border_color(Hsla::from(t.border_strong)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets() -> Vec<SendTarget> {
        vec![
            SendTarget {
                id: TrackId(7),
                name: "Room Reverb".into(),
            },
            SendTarget {
                id: TrackId(9),
                name: "Plate".into(),
            },
        ]
    }

    #[test]
    fn title_names_track_and_letter() {
        assert_eq!(send_title("Lead Vocal", 0), "Lead Vocal \u{b7} Send A");
        assert_eq!(send_title("Drums", 9), "Drums \u{b7} Send J");
        assert_eq!(send_title("Drums", 10), "Drums \u{b7} Send ?");
    }

    #[test]
    fn target_maps_both_ways() {
        let t = targets();
        assert_eq!(target_index(&t, Some(TrackId(9))), Some(1));
        assert_eq!(target_at(&t, 0), Some(TrackId(7)));
        assert_eq!(target_at(&t, 1), Some(TrackId(9)));
    }

    #[test]
    fn unknown_or_free_target_has_no_index() {
        let t = targets();
        assert_eq!(target_index(&t, None), None);
        assert_eq!(target_index(&t, Some(TrackId(1))), None);
        assert_eq!(target_at(&t, 2), None);
        assert_eq!(target_at(&[], 0), None);
    }

    #[test]
    fn pre_post_segments() {
        assert_eq!(pre_post_index(true), 0);
        assert_eq!(pre_post_index(false), 1);
        assert!(is_pre_fader(0));
        assert!(!is_pre_fader(1));
        assert!(!is_pre_fader(5));
    }
}
