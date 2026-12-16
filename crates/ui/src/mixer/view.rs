//! Mixer Ansicht: ein Kanalzug je Spur und rechts der Master.
//!
//! Die Ansicht kennt keine Historie. Jede Änderung wird sofort lokal angewendet, damit der
//! Fader flüssig folgt, und als [`MixerEvent`] gemeldet. Wer die Ansicht besitzt, zeichnet die
//! Edits auf und gibt mit [`MixerView::set_project`] den maßgeblichen Stand zurück.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AppContext, Bounds, Context, DispatchPhase, Entity, EventEmitter, Hsla, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels,
    Render, StatefulInteractiveElement, Styled, Window, canvas, div, px,
};
use rustdaw_model::{Project, Slot, Track, TrackId};

use crate::design::{
    CHIP_RADIUS, FONT_CHIP, FONT_SMALL, MINI_METER_BAR_W, MINI_METER_GAP, TRACK_BUTTON,
};
use crate::history::TrackFlag;
use crate::mixer::InsertChoice;
use crate::mixer::layout::{
    FADER_H, SLOT_H, STRIP_W, fader_pixel, meter_frac, slot_letter, strip_opacity, thumb_top,
};
use crate::mixer::strip::{is_audible, strip_order};
use crate::mixer::{FADER_RESET_DB, clamp_db, clamp_pan, format_db, format_pan};
use crate::song::track_list::rgb_hsla;
use crate::theme::Theme;
use crate::widgets::mini_meter::{Level, fill_height, level_of};
use crate::widgets::slider::{Scale, Slider, SliderEvent, SliderState};

/// Breite der Fader Bahn.
const FADER_TRACK_W: f32 = 6.0;
/// Breite und Höhe des Fader Griffs.
const FADER_THUMB_W: f32 = 26.0;
const FADER_THUMB_H: f32 = 12.0;
/// Breite des Pan Reglers, passend zum Kanalzug.
const PAN_W: f32 = STRIP_W - 24.0;

/// Änderung, die der Nutzer im Mixer gemacht hat. Die Ansicht hat sie schon angewendet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MixerEvent {
    /// Lautstärke einer Spur in dB, `from` ist der Wert vor diesem Schritt.
    Volume {
        /// Die Spur.
        track: TrackId,
        /// Pegel vor dem Schritt.
        from: f32,
        /// Pegel nach dem Schritt.
        to: f32,
    },
    /// Panorama einer Spur, `from` ist der Wert vor diesem Schritt.
    Pan {
        /// Die Spur.
        track: TrackId,
        /// Panorama vor dem Schritt.
        from: f32,
        /// Panorama nach dem Schritt.
        to: f32,
    },
    /// Mute oder Solo einer Spur wurde umgelegt.
    Flag {
        /// Die Spur.
        track: TrackId,
        /// Welcher Schalter.
        flag: TrackFlag,
        /// Neuer Wert.
        value: bool,
    },
    /// Im Menü eines Insert Platzes wurde etwas gewählt.
    Insert {
        /// Die Spur.
        track: TrackId,
        /// Platz in der Spur, 0 bis 9.
        slot: usize,
        /// Die Wahl.
        choice: InsertChoice,
    },
}

/// Der Mixer als gpui Ansicht.
pub struct MixerView {
    project: Arc<Project>,
    theme: Theme,
    levels: HashMap<TrackId, (f32, f32)>,
    master: (f32, f32),
    faders: HashMap<TrackId, SliderState>,
    fader_bounds: HashMap<TrackId, Rc<Cell<Bounds<Pixels>>>>,
    pans: HashMap<TrackId, Entity<Slider>>,
}

impl EventEmitter<MixerEvent> for MixerView {}

impl MixerView {
    /// Leerer Mixer ohne Projekt.
    pub fn new(theme: Theme) -> Self {
        Self {
            project: Arc::new(Project::new("")),
            theme,
            levels: HashMap::new(),
            master: (0.0, 0.0),
            faders: HashMap::new(),
            fader_bounds: HashMap::new(),
            pans: HashMap::new(),
        }
    }

    /// Übernimmt den maßgeblichen Projektstand und überschreibt lokale Änderungen. Ein Fader
    /// oder Pan Regler, der gerade gezogen wird, behält seinen Wert bis zum Loslassen.
    pub fn set_project(&mut self, project: Arc<Project>, cx: &mut Context<Self>) {
        self.project = project;
        let ids = strip_order(&self.project);
        self.faders.retain(|id, _| ids.contains(id));
        self.fader_bounds.retain(|id, _| ids.contains(id));
        self.pans.retain(|id, _| ids.contains(id));
        for id in ids {
            let Some((volume, pan)) = self.project.track(id).map(|t| (t.volume_db, t.pan)) else {
                continue;
            };
            self.faders
                .entry(id)
                .or_insert_with(|| {
                    SliderState::new(Scale::Level, volume).with_default(FADER_RESET_DB)
                })
                .set_value(volume);
            self.fader_bounds.entry(id).or_default();
            if let Some(slider) = self.pans.get(&id) {
                slider.update(cx, |s, cx| s.set_value(pan, cx));
            } else {
                let theme = self.theme;
                let slider = cx.new(|_| Slider::new(Scale::Pan, pan, theme).with_width(PAN_W));
                cx.subscribe(&slider, move |this, _, event: &SliderEvent, cx| {
                    let SliderEvent::Changed(pan) = *event;
                    this.set_pan(id, pan, cx);
                })
                .detach();
                self.pans.insert(id, slider);
            }
        }
        cx.notify();
    }

    /// Wechselt das Farbschema.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        for slider in self.pans.values() {
            slider.update(cx, |s, cx| s.set_theme(theme, cx));
        }
        cx.notify();
    }

    /// Setzt die Pegel (links, rechts) je Spur als lineare Spitzenwerte, 1,0 gleich 0 dB.
    /// Spuren ohne Eintrag zeigen einen leeren Meter.
    pub fn set_levels(&mut self, levels: &HashMap<TrackId, (f32, f32)>, cx: &mut Context<Self>) {
        self.levels.clone_from(levels);
        cx.notify();
    }

    /// Setzt den Pegel des Masters (links, rechts) als linearen Spitzenwert.
    pub fn set_master_level(&mut self, left: f32, right: f32, cx: &mut Context<Self>) {
        self.master = (left, right);
        cx.notify();
    }

    /// Ändert den Projektstand lokal und gibt `None` zurück, wenn die Spur fehlt.
    fn track_mut(&mut self, id: TrackId) -> Option<&mut Track> {
        Arc::make_mut(&mut self.project).track_mut(id)
    }

    fn set_volume(&mut self, id: TrackId, to: f32, cx: &mut Context<Self>) {
        let to = clamp_db(to);
        let Some(track) = self.track_mut(id) else {
            return;
        };
        let from = track.volume_db;
        if from == to {
            return;
        }
        track.volume_db = to;
        cx.emit(MixerEvent::Volume {
            track: id,
            from,
            to,
        });
        cx.notify();
    }

    fn set_pan(&mut self, id: TrackId, to: f32, cx: &mut Context<Self>) {
        let to = clamp_pan(to);
        let Some(track) = self.track_mut(id) else {
            return;
        };
        let from = track.pan;
        if from == to {
            return;
        }
        track.pan = to;
        cx.emit(MixerEvent::Pan {
            track: id,
            from,
            to,
        });
        cx.notify();
    }

    fn toggle_flag(&mut self, id: TrackId, flag: TrackFlag, cx: &mut Context<Self>) {
        let Some(track) = self.track_mut(id) else {
            return;
        };
        let slot = match flag {
            TrackFlag::Mute => &mut track.mute,
            TrackFlag::Solo => &mut track.solo,
            TrackFlag::RecArm => return,
        };
        *slot = !*slot;
        let value = *slot;
        cx.emit(MixerEvent::Flag {
            track: id,
            flag,
            value,
        });
        cx.notify();
    }

    /// Mausposition als Pixel entlang der Fader Bahn.
    fn fader_x(&self, id: TrackId, y: Pixels) -> f32 {
        let origin = self.fader_bounds.get(&id).map_or(0.0, |b| {
            let b = b.get();
            f32::from(b.origin.y)
        });
        fader_pixel(f32::from(y) - origin, FADER_H)
    }

    fn fader_down(&mut self, id: TrackId, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let x = self.fader_x(id, event.position.y);
        let Some(state) = self.faders.get_mut(&id) else {
            return;
        };
        let changed = if event.click_count >= 2 {
            state.end_drag();
            state.reset()
        } else {
            state.begin_drag(x, FADER_H, event.modifiers.shift)
        };
        let value = state.value();
        if changed {
            self.set_volume(id, value, cx);
        }
        cx.notify();
    }

    fn fader_move(&mut self, id: TrackId, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let x = self.fader_x(id, event.position.y);
        let Some(state) = self.faders.get_mut(&id) else {
            return;
        };
        if !state.is_dragging() {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            // Die Taste wurde außerhalb des Fensters losgelassen.
            state.end_drag();
            cx.notify();
            return;
        }
        let changed = state.drag_to(x, FADER_H, event.modifiers.shift);
        let value = state.value();
        if changed {
            self.set_volume(id, value, cx);
        }
    }

    fn fader_up(&mut self, id: TrackId, cx: &mut Context<Self>) {
        if let Some(state) = self.faders.get_mut(&id) {
            state.end_drag();
            cx.notify();
        }
    }

    /// Ein senkrechter Fader mit Wert, siehe [`MixerView`].
    fn fader(&self, track: &Track, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let id = track.id;
        let state = self.faders.get(&id);
        let frac = state.map_or(0.0, SliderState::frac);
        let dragging = state.is_some_and(SliderState::is_dragging);
        let bounds = self.fader_bounds.get(&id).cloned().unwrap_or_default();
        let entity = cx.entity();
        let top = thumb_top(frac, FADER_H, FADER_THUMB_H);
        let bar_x = (FADER_THUMB_W - FADER_TRACK_W) / 2.0;
        let rail = |h: f32, color| {
            div()
                .absolute()
                .left(px(bar_x))
                .bottom_0()
                .w(px(FADER_TRACK_W))
                .h(px(h))
                .rounded_full()
                .bg(Hsla::from(color))
        };
        div()
            .relative()
            .flex_none()
            .w(px(FADER_THUMB_W))
            .h(px(FADER_H))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.fader_down(id, event, cx);
                }),
            )
            .child(rail(FADER_H, t.meter_bg))
            .child(rail(frac * FADER_H, t.accent))
            .child(
                div()
                    .absolute()
                    .top(px(top))
                    .left_0()
                    .w(px(FADER_THUMB_W))
                    .h(px(FADER_THUMB_H))
                    .rounded(px(CHIP_RADIUS))
                    .border(px(2.0))
                    .border_color(Hsla::from(t.text))
                    .bg(Hsla::from(t.panel)),
            )
            .child(
                // Misst die Bahn und hört, solange gezogen wird, im ganzen Fenster ab.
                canvas(
                    move |b, _, _| bounds.set(b),
                    move |_, (), window, _| {
                        if !dragging {
                            return;
                        }
                        let moved = entity.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                moved.update(cx, |this, cx| this.fader_move(id, event, cx));
                            }
                        });
                        let released = entity.clone();
                        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                released.update(cx, |this, cx| this.fader_up(id, cx));
                            }
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
    }

    fn flag_button(
        &self,
        track: &Track,
        flag: TrackFlag,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        let id = track.id;
        let (letter, tag, on, active) = match flag {
            TrackFlag::Solo => ("S", "solo", track.solo, t.solo),
            _ => ("M", "mute", track.mute, t.mute),
        };
        let button = div()
            .id(format!("mixer-{tag}-{}", id.0))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(TRACK_BUTTON))
            .rounded(px(CHIP_RADIUS))
            .border_1()
            .cursor_pointer()
            .text_size(px(FONT_CHIP))
            .child(letter);
        let button = if on {
            button
                .bg(Hsla::from(active))
                .border_color(Hsla::from(active))
                .text_color(Hsla::from(t.background))
        } else {
            button
                .bg(Hsla::from(t.control))
                .border_color(Hsla::from(t.border))
                .text_color(Hsla::from(t.text))
        };
        button
            .hover(|s| s.border_color(Hsla::from(t.border_strong)))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_flag(id, flag, cx)))
    }

    /// Zwei Balken (links, rechts) über die ganze Fader Höhe.
    fn meter(&self, (left, right): (f32, f32)) -> impl IntoElement {
        let t = self.theme;
        let bar = |peak: f32| {
            let frac = meter_frac(peak);
            let color = match level_of(frac) {
                Level::Ok => t.meter_ok,
                Level::Warn => t.meter_warn,
                Level::Clip => t.meter_clip,
            };
            div()
                .flex()
                .flex_col()
                .justify_end()
                .flex_none()
                .w(px(MINI_METER_BAR_W))
                .h(px(FADER_H))
                .rounded(px(MINI_METER_BAR_W / 2.0))
                .bg(Hsla::from(t.meter_bg))
                .child(
                    div()
                        .w_full()
                        .h(px(fill_height(frac, FADER_H)))
                        .rounded(px(MINI_METER_BAR_W / 2.0))
                        .bg(Hsla::from(color)),
                )
        };
        div()
            .flex()
            .flex_none()
            .gap(px(MINI_METER_GAP))
            .child(bar(left))
            .child(bar(right))
    }

    fn strip_frame(&self, opacity: f32) -> gpui::Div {
        let t = self.theme;
        div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap(px(6.0))
            .w(px(STRIP_W))
            .h_full()
            .py(px(8.0))
            .border_r_1()
            .border_color(Hsla::from(t.border))
            .text_color(Hsla::from(t.text))
            .opacity(opacity)
    }

    fn strip(&self, track: &Track, project: &Project, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let id = track.id;
        let opacity = strip_opacity(is_audible(project, id));
        let slots = track.inserts.iter().enumerate().map(|(i, slot)| {
            let (label, color) = match slot {
                Slot::Empty => (String::new(), t.text_muted),
                Slot::Plugin { name, bypass } => {
                    (name.clone(), if *bypass { t.text_dim } else { t.text })
                }
            };
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(4.0))
                .w(px(STRIP_W - 12.0))
                .h(px(SLOT_H))
                .px(px(4.0))
                .rounded(px(CHIP_RADIUS))
                .bg(Hsla::from(t.control))
                .text_size(px(FONT_SMALL))
                .child(
                    div()
                        .text_color(Hsla::from(t.text_dim))
                        .child(slot_letter(i).to_string()),
                )
                .child(
                    div()
                        .flex_1()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_color(Hsla::from(color))
                        .child(label),
                )
        });
        let pan = self.pans.get(&id).cloned();
        let levels = self.levels.get(&id).copied().unwrap_or((0.0, 0.0));
        self.strip_frame(opacity)
            .child(
                div()
                    .w(px(STRIP_W - 12.0))
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(CHIP_RADIUS))
                    .bg(rgb_hsla(track.color))
                    .text_size(px(FONT_CHIP))
                    .text_color(Hsla::from(t.background))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(track.name.clone()),
            )
            .child(div().flex().flex_col().gap(px(2.0)).children(slots))
            .children(pan)
            .child(
                div()
                    .text_size(px(FONT_SMALL))
                    .text_color(Hsla::from(t.text_muted))
                    .child(format_pan(track.pan)),
            )
            .child(
                div()
                    .flex()
                    .gap(px(4.0))
                    .child(self.flag_button(track, TrackFlag::Mute, cx))
                    .child(self.flag_button(track, TrackFlag::Solo, cx)),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(self.fader(track, cx))
                    .child(self.meter(levels)),
            )
            .child(
                div()
                    .text_size(px(FONT_SMALL))
                    .text_color(Hsla::from(t.text_muted))
                    .child(format!("{} dB", format_db(track.volume_db))),
            )
    }

    fn master_strip(&self) -> impl IntoElement {
        let t = self.theme;
        self.strip_frame(1.0)
            .border_l_1()
            .child(
                div()
                    .text_size(px(FONT_CHIP))
                    .text_color(Hsla::from(t.text))
                    .child("Master"),
            )
            .child(self.meter(self.master))
    }
}

impl Render for MixerView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let project = self.project.clone();
        let strips: Vec<_> = strip_order(&project)
            .into_iter()
            .filter_map(|id| project.track(id))
            .map(|track| self.strip(track, &project, cx).into_any_element())
            .collect();
        div()
            .flex()
            .size_full()
            .bg(Hsla::from(t.surface))
            .child(
                div()
                    .id("mixer-strips")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_x_scroll()
                    .children(strips),
            )
            .child(self.master_strip())
    }
}
