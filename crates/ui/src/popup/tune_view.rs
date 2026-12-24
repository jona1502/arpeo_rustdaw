//! Die Anzeige des Fensters "Tune": Live Anzeige, Tonart und Klaviatur (ADR 0070).
//!
//! Alle Rechnung steht in [`crate::tune`], hier wird nur gezeichnet und die Maus ausgewertet. Die
//! Ansicht hält keine eigene Wahrheit: jede Änderung geht als [`TuneEvent`] an die Shell und
//! kommt als [`TuneView::set_value`] zurück. Die Messwerte reicht die Shell bei jedem Takt
//! herein, solange das Fenster offen ist. Ohne neue Werte zeichnet nichts neu.

use gpui::{
    AnyElement, App, AppContext as _, Bounds, ContentMask, Context, Div, Entity, EventEmitter,
    FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement,
    Pixels, Point, Render, Styled, Subscription, Window, canvas, div, fill, point,
    prelude::FluentBuilder, px, relative, size,
};
use rustdaw_model::KeyMode;

use crate::design::{
    DROPDOWN_H, FIELD_RADIUS, FONT_CHIP, FONT_LABEL, FONT_SMALL, FONT_TIME, SEGMENTED_H,
};
use crate::fx_look::{CARD_PAD, GAP, TITLE_H, TUNE_KEY_H, TUNE_LIVE_H, span_w};
use crate::fx_params::FxKind;
use crate::layer;
use crate::link::PitchFrame;
use crate::popup::fx_layout::{card, live_switch, small, surface};
use crate::theme::{Color, Theme};
use crate::tune::{
    Live, NEEDLE_CENTS, NOTE_NAMES, ROWS, Stroke, TuneMap, cents_text, delay_text, key_name,
    note_line, note_name, visible_notes, x_of_age, y_of_pitch,
};
use crate::tune_melody::Source;
use crate::widgets::dropdown::{Dropdown, DropdownEvent};
use crate::widgets::segmented::segmented_sized;

/// Rand links im Verlauf für die Notennamen.
const NAMES_W: f32 = 36.0;
/// Innere Breite und Höhe der Klaviatur.
const KEYS_W: f32 = span_w(2) - 2.0 * CARD_PAD - 2.0;
const KEYS_H: f32 = TUNE_KEY_H - TITLE_H - 2.0 * CARD_PAD - 2.0;
/// Breite der Liste mit dem Grundton, in der einfachen Ansicht mit Platz für den Hinweis auf Auto.
const ROOT_W: f32 = 76.0;
const ROOT_SIMPLE_W: f32 = 156.0;
/// Breite der Liste mit der Tonleiter.
const SCALE_W: f32 = 180.0;
/// Breite der Liste mit den Spuren in der einfachen Ansicht und neben der Wahl der Oktave.
const TRACK_SIMPLE_W: f32 = 264.0;
const TRACK_W: f32 = 200.0;
/// Breite des Umschalters "Ziel" und der Wahl der Oktave.
const GOAL_W: f32 = 176.0;
const OCTAVE_W: f32 = 132.0;
/// Statt der Liste, solange es keine Spur mit Noten geben kann.
const NO_TRACK: &str = "Lege eine MIDI Spur mit der Melodie an";
/// Was die Melodie nicht tut.
const RHYTHM: &str = "Nur die Tonhöhe folgt, der Rhythmus bleibt wie gesungen";
/// Weiße Tasten einer Oktave, als Noten ab C.
const WHITE: [usize; 7] = [0, 2, 4, 5, 7, 9, 11];
/// Schwarze Tasten und nach der wievielten weißen sie sitzen.
const BLACK: [(usize, f32); 5] = [(1, 1.0), (3, 2.0), (6, 4.0), (8, 5.0), (10, 6.0)];

/// Was die Ansicht der Shell meldet.
#[derive(Clone, Debug, PartialEq)]
pub enum TuneEvent {
    /// Ein Regler (Index der Engine) hat einen neuen Wert.
    Param {
        /// Engine Index.
        index: usize,
        /// Der neue Wert.
        value: f32,
    },
    /// Mehrere Regler auf einmal, ein Undo Schritt.
    Set {
        /// Engine Index und neuer Wert.
        changes: Vec<(usize, f32)>,
        /// Name des Schritts.
        label: String,
    },
    /// Rechtsklick auf einen Regler: das Menü "MIDI zuweisen" (ADR 0071).
    Menu {
        /// Engine Index.
        index: usize,
        /// Stelle im Fenster.
        at: Point<Pixels>,
    },
}

impl EventEmitter<TuneEvent> for TuneView {}

/// Der obere Teil des Fensters.
pub struct TuneView {
    theme: Theme,
    map: TuneMap,
    values: Vec<f32>,
    live: Live,
    /// Tonart des Projekts an der Abspielstelle.
    project_key: Option<(u8, KeyMode)>,
    /// Nur die Listen, für die einfache Ansicht.
    simple: bool,
    /// Verzögerung des Effekts in Millisekunden, `None`, solange er sie nicht gemeldet hat.
    delay: Option<f32>,
    root: Option<Entity<Dropdown>>,
    scale: Option<Entity<Dropdown>>,
    /// Die wählbaren Spuren für die Melodie und ihre Liste (ADR 0075).
    tracks: Vec<Source>,
    track: Entity<Dropdown>,
    _subscriptions: Vec<Subscription>,
}

fn color_of(c: rustdaw_model::Rgb) -> Color {
    let (r, g, b) = (c.0, c.1, c.2);
    Color { r, g, b }
}

/// Öffnet bei einem Rechtsklick auf `el` das MIDI Menü des Reglers `index`.
fn with_menu<E: InteractiveElement>(el: E, index: usize, cx: &Context<TuneView>) -> E {
    el.on_mouse_down(
        MouseButton::Right,
        cx.listener(move |_, e: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            let at = e.position;
            cx.emit(TuneEvent::Menu { index, at });
        }),
    )
}

impl TuneView {
    /// Eine Ansicht auf die Werte `values` der Art `kind`.
    pub fn new(kind: FxKind, values: &[f32], theme: Theme, cx: &mut Context<Self>) -> Self {
        Self::with_map(TuneMap::of(kind), values, theme, cx)
    }

    fn with_map(map: TuneMap, values: &[f32], theme: Theme, cx: &mut Context<Self>) -> Self {
        let mut subscriptions = Vec::new();
        let mut list = |index: Option<usize>, width: f32| {
            let index = index?;
            let items = map.labels(index).iter().map(|l| (*l).to_owned()).collect();
            let list = cx.new(|_| {
                Dropdown::new(items, None, theme)
                    .on_layer(layer::EFFECT_WINDOW)
                    .with_width(width)
            });
            subscriptions.push(cx.subscribe(&list, move |view: &mut Self, _, event, cx| {
                let DropdownEvent::Selected(at) = *event;
                view.choose_key(index, at, cx);
            }));
            Some(list)
        };
        let (root, scale) = (list(map.root, ROOT_W), list(map.scale, SCALE_W));
        let track = cx.new(|_| {
            Dropdown::new(Vec::new(), None, theme)
                .on_layer(layer::EFFECT_WINDOW)
                .with_width(TRACK_W)
        });
        subscriptions.push(cx.subscribe(&track, |view: &mut Self, _, event, cx| {
            let DropdownEvent::Selected(at) = *event;
            view.choose_track(at, cx);
        }));
        let view = Self {
            theme,
            tracks: Vec::new(),
            track,
            values: values.to_vec(),
            live: Live::default(),
            project_key: None,
            simple: false,
            delay: None,
            root,
            scale,
            map,
            _subscriptions: subscriptions,
        };
        view.show_key(cx);
        view
    }

    /// Wechselt zwischen allen Anzeigen und nur den beiden Listen.
    pub fn set_simple(&mut self, simple: bool, cx: &mut Context<Self>) {
        self.simple = simple;
        self.show_key(cx);
        let width = if simple { TRACK_SIMPLE_W } else { TRACK_W };
        self.track.update(cx, |l, cx| l.set_width(width, cx));
        cx.notify();
    }

    /// Die Listen zeigen, was die Regler sagen.
    fn show_key(&self, cx: &mut Context<Self>) {
        let root = if self.simple { ROOT_SIMPLE_W } else { ROOT_W };
        if let Some(list) = &self.root {
            list.update(cx, |l, cx| l.set_width(root, cx));
        }
        for (index, list) in [(self.map.root, &self.root), (self.map.scale, &self.scale)] {
            if let (Some(index), Some(list)) = (index, list) {
                let shown = self.map.shown(index, self.simple, &self.values);
                list.update(cx, |l, cx| match shown {
                    Ok(at) => l.set_selected(Some(at), cx),
                    Err(text) => l.show(text, cx),
                });
            }
        }
    }

    /// Die Liste der Spuren zeigt die gewählte.
    fn show_track(&self, cx: &mut Context<Self>) {
        let wanted = self.map.source_of(&self.values);
        let at = self.tracks.iter().position(|t| Some(t.id) == wanted);
        self.track.update(cx, |l, cx| match at {
            Some(at) => l.set_selected(Some(at), cx),
            None if wanted.is_some() => l.show("Spur fehlt, neu wählen", cx),
            None => l.show("Spur wählen", cx),
        });
    }

    /// Die Spuren, die eine Melodie vorgeben können.
    pub fn set_tracks(&mut self, tracks: &[Source], cx: &mut Context<Self>) {
        if self.tracks == tracks {
            return;
        }
        self.tracks = tracks.to_vec();
        let item = |t: &Source| (t.name.clone(), color_of(t.color));
        let items = tracks.iter().map(item).collect();
        self.track.update(cx, |l, cx| l.set_colored(items, cx));
        self.show_track(cx);
        cx.notify();
    }

    /// Eine Spur gibt ab jetzt die Noten vor.
    fn choose_track(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(track) = self.tracks.get(at) {
            let changes = self.map.follow(&self.values, track.id);
            let label = format!("Tune folgt \u{201e}{}\u{201c}", track.name);
            cx.emit(TuneEvent::Set { changes, label });
        }
    }

    /// Schaltet zwischen Tonart und Melodie um.
    fn choose_goal(&mut self, at: usize, cx: &mut Context<Self>) {
        let changes = self.map.switch_goal(&self.values, at, &self.tracks);
        if !changes.is_empty() {
            let label = "Ziel von Tune".to_owned();
            cx.emit(TuneEvent::Set { changes, label });
        }
    }

    /// Ob eine Spur, die es gibt, die Noten vorgibt.
    fn led(&self) -> bool {
        let source = self.map.source_of(&self.values);
        self.map.follows(&self.values) && self.tracks.iter().any(|t| Some(t.id) == source)
    }

    /// Die Regler und ihre Gruppen.
    pub fn map(&self) -> &TuneMap {
        &self.map
    }

    /// Die Messwerte.
    pub fn live(&self) -> &Live {
        &self.live
    }

    /// Wechselt das Theme.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        for list in [&self.root, &self.scale]
            .into_iter()
            .flatten()
            .chain([&self.track])
        {
            list.update(cx, |l, cx| l.set_theme(theme, cx));
        }
        cx.notify();
    }

    /// Ein Wert hat sich geändert: die Ansicht folgt.
    pub fn set_value(&mut self, index: usize, value: f32, cx: &mut Context<Self>) {
        let Some(slot) = self.values.get_mut(index) else {
            return;
        };
        if *slot == value {
            return;
        }
        *slot = value;
        if self.map.live == Some(index) {
            // Die alte Zahl gilt nicht mehr, die neue meldet der Effekt.
            self.delay = None;
        }
        if [self.map.key_mode, self.map.root, self.map.scale].contains(&Some(index)) {
            self.show_key(cx);
        }
        if self.map.source == Some(index) {
            self.show_track(cx);
        }
        cx.notify();
    }

    /// Die gemeldete Verzögerung. Schweigt der Effekt, bleibt die letzte stehen.
    pub fn set_delay(&mut self, ms: Option<f32>, cx: &mut Context<Self>) {
        if ms.is_some() && self.delay != ms {
            self.delay = ms;
            cx.notify();
        }
    }

    /// Ein Takt der Shell mit Messwert und Tonart des Projekts.
    pub fn tick(
        &mut self,
        frame: Option<PitchFrame>,
        project_key: Option<(u8, KeyMode)>,
        dt: f32,
        cx: &mut Context<Self>,
    ) {
        let moved = self.live.tick(frame, dt);
        if moved || self.project_key != project_key {
            self.project_key = project_key;
            cx.notify();
        }
    }

    /// Vergisst Ton und Verlauf, etwa beim Schließen des Fensters.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.live.clear();
        self.delay = None;
        cx.notify();
    }

    /// Eine Wahl in Grundton oder Tonleiter. Sie gilt nur bei fester Tonart, deshalb schaltet sie
    /// die Automatik ab.
    fn choose_key(&mut self, index: usize, at: usize, cx: &mut Context<Self>) {
        let value = self.map.choice_value(index, at);
        let changes = value.map(|value| (index, value)).into_iter();
        for (index, value) in changes.chain(self.map.fix(&self.values)) {
            cx.emit(TuneEvent::Param { index, value });
        }
    }

    /// Stellt die Tonart fest ein.
    fn adopt(&self, (tonic, mode): (u8, KeyMode), cx: &mut Context<Self>) {
        cx.emit(TuneEvent::Set {
            changes: self.map.adopt(&self.values, tonic, mode),
            label: format!("Tonart {} in Tune übernehmen", key_name(tonic, mode)),
        });
    }

    /// Schaltet eine Note. Wechselt dabei die Tonleiter oder die Tonart, ist das ein Undo Schritt.
    fn toggle_note(&self, note: usize, cx: &mut Context<Self>) {
        let mut changes = self.map.toggle_note(&self.values, self.detected(), note);
        let only_note = |c: &(usize, f32)| self.map.notes.contains(&Some(c.0));
        if changes.len() > 1 || !changes.iter().all(only_note) {
            let label = "Eigene Noten in Tune".to_owned();
            cx.emit(TuneEvent::Set { changes, label });
        } else if let Some((index, value)) = changes.pop() {
            cx.emit(TuneEvent::Param { index, value });
        }
    }

    /// Ob "Live" an ist und die gemeldete Verzögerung als Text.
    pub(crate) fn live_state(&self) -> (bool, Option<String>) {
        (self.map.live_on(&self.values), self.delay.map(delay_text))
    }

    /// Die erkannte Tonart als Grundton und Geschlecht.
    fn detected(&self) -> Option<(u8, KeyMode)> {
        self.live.detected().map(|d| (d.tonic, d.mode))
    }

    /// Die erlaubten Noten: was die Engine meldet, ohne Ton was die Regler sagen.
    fn allowed(&self) -> u16 {
        match self.live.voice() {
            Some(voice) => voice.notes,
            // Zwischen den Tönen gibt die Melodie keine Note vor.
            None if self.led() => 0,
            None => self.map.allowed(&self.values, self.detected()),
        }
    }

    /// Gesungene Note, Zielnote und Abweichung.
    fn note_card(&self) -> AnyElement {
        let t = &self.theme;
        let voice = self.live.voice();
        let note = |title: &'static str, note: Option<i32>, color: Color, line: Color| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .items_center()
                .child(
                    // Der Strich nennt die Farbe der Linie im Verlauf daneben.
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .child(
                            div()
                                .w(px(10.0))
                                .h(px(3.0))
                                .rounded_full()
                                .bg(Hsla::from(line)),
                        )
                        .child(small(title, t)),
                )
                .child(
                    div()
                        .h(px(36.0))
                        .text_size(px(FONT_TIME))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(Hsla::from(if note.is_some() { color } else { t.text_dim }))
                        .child(note.map_or_else(|| "–".to_owned(), note_name)),
                )
        };
        let off = voice.map_or(0.0, |v| v.off);
        let frac = (off / NEEDLE_CENTS).clamp(-1.0, 1.0);
        let color = match off.abs() {
            c if c < 15.0 => t.meter_ok,
            c if c < 40.0 => t.meter_warn,
            _ => t.meter_clip,
        };
        // Der Balken wächst von der Mitte zur Seite der Abweichung.
        let bar = div()
            .relative()
            .w_full()
            .h(px(14.0))
            .rounded(px(4.0))
            .overflow_hidden()
            .bg(Hsla::from(t.meter_bg))
            .children(voice.map(|_| {
                div()
                    .absolute()
                    .top_0()
                    .h_full()
                    .left(relative(0.5 + 0.5 * frac.min(0.0)))
                    .w(relative(0.5 * frac.abs()))
                    .bg(Hsla::from(color))
            }))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(relative(0.5))
                    .ml(px(-1.0))
                    .w(px(2.0))
                    .h_full()
                    .bg(Hsla::from(t.text_muted)),
            );
        let scale = div()
            .flex()
            .justify_between()
            .children(["-100", "0", "+100"].map(|text| small(text, t)));
        let line = |title: &'static str, cents: Option<f32>| {
            div().flex().justify_between().child(small(title, t)).child(
                div()
                    .text_size(px(FONT_CHIP))
                    .font_weight(FontWeight::MEDIUM)
                    .child(cents.map_or_else(|| "–".to_owned(), cents_text)),
            )
        };
        surface(span_w(1), TUNE_LIVE_H, t)
            .justify_between()
            .p(px(CARD_PAD))
            .child(
                div()
                    .flex()
                    .child(note(
                        "Gesungen",
                        voice.map(|v| v.sung),
                        t.text,
                        t.text_muted,
                    ))
                    .child(note("Ziel", voice.map(|v| v.target), t.accent, t.accent)),
            )
            .child(div().flex().flex_col().gap(px(3.0)).child(bar).child(scale))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(line("Abweichung", voice.map(|v| v.off)))
                    .child(line("Korrektur", voice.map(|v| v.fix))),
            )
            .into_any_element()
    }

    /// Der Verlauf der letzten Sekunden auf dem Notenraster.
    fn scope(&self) -> AnyElement {
        let t = self.theme;
        let centre = self.live.centre();
        let allowed = self.allowed();
        let is_allowed = move |note: i32| allowed >> note.rem_euclid(12) & 1 == 1;
        let strokes = self.live.strokes();
        let target = self.live.voice().map(|v| v.target);
        let quiet = strokes.is_empty();
        let names = visible_notes(centre)
            .filter(|&n| is_allowed(n))
            .map(|n| (n, y_of_pitch(n as f32, centre, TUNE_LIVE_H - 2.0) - 7.0))
            // Ein angeschnittener Name am Rand liest sich schlecht.
            .filter(|(_, top)| (0.0..=TUNE_LIVE_H - 16.0).contains(top))
            .map(|(n, top)| {
                let on = Some(n) == target;
                div()
                    .absolute()
                    .left(px(8.0))
                    .top(px(top))
                    .h(px(14.0))
                    .line_height(px(14.0))
                    .text_size(px(FONT_SMALL))
                    .text_color(Hsla::from(if on { t.accent } else { t.text_muted }))
                    .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .child(note_name(n))
            })
            .collect::<Vec<_>>();
        let drawing = canvas(
            |_, _, _| (),
            move |mut bounds, (), window: &mut Window, _| {
                bounds.origin.x += px(NAMES_W);
                bounds.size.width = (bounds.size.width - px(NAMES_W)).max(px(1.0));
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    paint_scope(window, bounds, &t, centre, &is_allowed, target, &strokes);
                });
            },
        )
        .size_full();
        surface(span_w(3), TUNE_LIVE_H, &t)
            .relative()
            .child(drawing)
            .children(names)
            .when(quiet, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(FONT_CHIP))
                        .text_color(Hsla::from(t.text_muted))
                        .child("Noch keine Stimme zu hören"),
                )
            })
            .into_any_element()
    }

    /// Eine der beiden Listen mit ihrem MIDI Menü.
    fn list(
        &self,
        id: &'static str,
        list: &Option<Entity<Dropdown>>,
        index: Option<usize>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let frame = div().debug_selector(move || id.into()).flex_none();
        Some(with_menu(frame.child(list.clone()?), index?, cx))
    }

    /// Ein Umschalter mit seinem MIDI Menü.
    fn segments(
        &self,
        id: &'static str,
        index: usize,
        width: f32,
        pick: impl Fn(&mut Self, usize, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Div {
        let view = cx.entity();
        let switch = segmented_sized(
            id,
            self.map.labels(index),
            self.map.chosen(index, &self.values),
            width,
            &self.theme,
            move |at, _, cx| view.update(cx, |view, cx| pick(view, at, cx)),
        );
        let frame = div().debug_selector(move || id.into()).flex_none();
        with_menu(frame.child(switch), index, cx)
    }

    /// Der Umschalter "Ziel": Tonart oder Melodie.
    fn goal_switch(&self, cx: &Context<Self>) -> Option<Div> {
        let index = self.map.goal?;
        Some(self.segments("tune-goal", index, GOAL_W, Self::choose_goal, cx))
    }

    /// Die Liste der Spuren, ohne eine der Hinweis.
    fn track_list(&self) -> Div {
        let frame = div().debug_selector(|| "tune-source".into()).flex_none();
        if self.tracks.is_empty() {
            frame.child(small(NO_TRACK, &self.theme))
        } else {
            frame.child(self.track.clone())
        }
    }

    /// Spur und Oktave der Melodie, in der Karte statt der Tonart.
    fn melody_lines(&self, cx: &Context<Self>) -> [Div; 2] {
        let octave = self.map.octave.filter(|_| !self.tracks.is_empty());
        let octave = octave.map(|index| {
            let pick = move |view: &mut Self, at: usize, cx: &mut Context<Self>| {
                if let Some(value) = view.map.choice_value(index, at) {
                    cx.emit(TuneEvent::Param { index, value });
                }
            };
            let switch = self.segments("tune-octave", index, OCTAVE_W, pick, cx);
            [small("Oktave", &self.theme), switch]
        });
        let line = || div().flex().items_center().gap(px(8.0)).h(px(DROPDOWN_H));
        [
            line()
                .child(self.track_list())
                .children(octave.into_iter().flatten()),
            line().child(small(RHYTHM, &self.theme)),
        ]
    }

    /// Woher die Noten kommen: Automatik, Grundton, Tonleiter, die erkannte Tonart und die des
    /// Projekts, oder eine Melodie.
    fn key_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme;
        if self.root.is_none() && self.scale.is_none() {
            return None;
        }
        if self.map.follows(&self.values) {
            return Some(
                card("Ziel", 2, TUNE_KEY_H, &t)
                    .gap(px(6.0))
                    .children(self.goal_switch(cx))
                    .children(self.melody_lines(cx))
                    .into_any_element(),
            );
        }
        let auto = self.map.automatic(&self.values);
        let switch = self.map.key_mode.map(|index| {
            let view = cx.entity();
            let values: Vec<Option<f32>> = (0..self.map.labels(index).len())
                .map(|at| self.map.choice_value(index, at))
                .collect();
            let switch = segmented_sized(
                "tune-key-mode",
                self.map.labels(index),
                self.map.chosen(index, &self.values),
                116.0,
                &t,
                move |at, _, cx| {
                    if let Some(value) = values.get(at).copied().flatten() {
                        view.update(cx, |_, cx| cx.emit(TuneEvent::Param { index, value }));
                    }
                },
            );
            let frame = div().debug_selector(|| "tune-key-mode".into()).flex_none();
            with_menu(frame.child(switch), index, cx)
        });
        let fields = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .children(switch)
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .when(auto, |d| d.opacity(0.55))
                    .children(self.list("tune-root-all", &self.root, self.map.root, cx))
                    .children(self.list("tune-scale-all", &self.scale, self.map.scale, cx)),
            );
        let found = self.live.detected();
        let sure = f32::from(found.map_or(0, |d| d.percent)) / 100.0;
        let name = found.map_or_else(|| "–".to_owned(), |d| key_name(d.tonic, d.mode));
        let detected = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(small("Erkannt", &t))
            .child(
                div()
                    .w(px(62.0))
                    .text_size(px(FONT_LABEL))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name),
            )
            .child(
                div()
                    .w(px(70.0))
                    .h(px(6.0))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(Hsla::from(t.meter_bg))
                    .child(div().h_full().w(relative(sure)).bg(Hsla::from(t.accent))),
            )
            .child(div().w(px(38.0)).child(small(
                found.map_or_else(String::new, |d| format!("{} %", d.percent)),
                &t,
            )))
            .child(self.adopt_button("tune-adopt", "Übernehmen".to_owned(), self.detected(), cx));
        let project = div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(SEGMENTED_H))
            .children(self.goal_switch(cx));
        let project = match self.project_key {
            Some(key) => {
                let text = format!("Aus Projekt: {}", key_name(key.0, key.1));
                project.child(self.adopt_button("tune-project-key", text, Some(key), cx))
            }
            None => project.child(small("Das Projekt hat keine Tonart", &t)),
        };
        Some(
            card("Ziel", 2, TUNE_KEY_H, &t)
                .gap(px(6.0))
                .child(project)
                .child(fields)
                .child(detected)
                .into_any_element(),
        )
    }

    /// Knopf, der `key` fest einstellt. Steht sie schon so oder fehlt sie, ist er aus.
    fn adopt_button(
        &self,
        id: &'static str,
        text: String,
        key: Option<(u8, KeyMode)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.theme;
        let key = key.filter(|k| !self.map.adopt(&self.values, k.0, k.1).is_empty());
        let button = div()
            .id(id)
            .debug_selector(move || id.into())
            .flex()
            .flex_none()
            .items_center()
            .h(px(SEGMENTED_H))
            .px(px(10.0))
            .rounded(px(FIELD_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border))
            .bg(Hsla::from(t.control))
            .text_size(px(FONT_CHIP))
            .child(text);
        match key {
            Some(key) => button
                .cursor_pointer()
                .hover(|s| s.border_color(Hsla::from(t.border_strong)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |view, _: &MouseDownEvent, _, cx| view.adopt(key, cx)),
                )
                .into_any_element(),
            None => button.text_color(Hsla::from(t.text_dim)).into_any_element(),
        }
    }

    /// Eine Oktave zum Schalten der Noten.
    fn keyboard(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let (allowed, target) = (
            self.allowed(),
            self.live.voice().map(|v| v.target.rem_euclid(12)),
        );
        // Bei einer Melodie zeigt die Klaviatur nur, welche Note gerade gilt.
        let led = self.map.follows(&self.values);
        let white_w = KEYS_W / WHITE.len() as f32;
        let black_w = white_w * 0.62;
        let key = |note: usize, black: bool| {
            let index = self.map.notes[note];
            let on = allowed >> note & 1 == 1;
            let now = usize::try_from(target.unwrap_or(-1)) == Ok(note);
            // Aus ist blass, bei den schwarzen Tasten dunkler als bei den weißen.
            let (bg, fg) = match (on, black) {
                (true, false) => (t.accent, t.background),
                (true, true) => (t.accent.mix(t.background, 25), t.background),
                (false, false) => (t.control, t.text_dim),
                (false, true) => (t.panel, t.text_dim),
            };
            div()
                .id(("tune-note", note))
                .debug_selector(move || format!("tune-note-{note}"))
                .absolute()
                .top_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_end()
                .pb(px(4.0))
                .rounded_b(px(4.0))
                .border_1()
                .border_color(Hsla::from(t.border_strong))
                .bg(Hsla::from(bg))
                .text_size(px(FONT_SMALL))
                .font_weight(FontWeight::MEDIUM)
                .text_color(Hsla::from(fg))
                // Die Note, zu der die Stimme gerade gezogen wird.
                .when(now, |d| {
                    d.child(
                        div()
                            .mb(px(4.0))
                            .size(px(9.0))
                            .rounded_full()
                            .bg(Hsla::from(fg)),
                    )
                })
                .child(NOTE_NAMES[note])
                .when_some(index.filter(|_| !led), |d, index| {
                    with_menu(d, index, cx)
                        .cursor_pointer()
                        .occlude()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |view, _: &MouseDownEvent, _, cx| {
                                view.toggle_note(note, cx);
                            }),
                        )
                })
        };
        let mut keys = div().relative().w(px(KEYS_W)).h(px(KEYS_H));
        for (i, note) in WHITE.into_iter().enumerate() {
            let place = key(note, false).left(px(white_w * i as f32));
            keys = keys.child(place.w(px(white_w)).h(px(KEYS_H)));
        }
        for (note, after) in BLACK {
            let place = key(note, true).left(px(white_w * after - black_w / 2.0));
            keys = keys.child(place.w(px(black_w)).h(px(KEYS_H * 0.6)));
        }
        let title = if led {
            "Note der Melodie"
        } else {
            "Erlaubte Noten"
        };
        card(title, 2, TUNE_KEY_H, &t)
            .child(keys)
            .into_any_element()
    }
}

/// Raster, erlaubte Zeilen, Ziel und die beiden Linien.
fn paint_scope(
    window: &mut Window,
    bounds: Bounds<gpui::Pixels>,
    t: &Theme,
    centre: f32,
    is_allowed: &impl Fn(i32) -> bool,
    target: Option<i32>,
    strokes: &[Stroke],
) {
    let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let row = h / ROWS;
    let accent = Hsla::from(t.accent);
    let mut lane = |y: f32, height: f32, color: Hsla| {
        let r = Bounds::new(point(px(x0), px(y0 + y)), size(px(w), px(height)));
        window.paint_quad(fill(r, color));
    };
    for note in visible_notes(centre) {
        let top = y_of_pitch(note as f32 + 0.5, centre, h);
        if Some(note) == target {
            lane(top, row, accent.opacity(0.28));
        } else if is_allowed(note) {
            lane(top, row, accent.opacity(0.10));
        }
        lane(top, 1.0, Hsla::from(t.border).opacity(0.6));
    }
    let place = |age: f32, pitch: f32| {
        point(
            px(x0 + x_of_age(age, w)),
            px(y0 + y_of_pitch(pitch, centre, h)),
        )
    };
    let mut line = |width: f32, color: Hsla, pitch: fn(&(f32, f32, f32)) -> f32| {
        for stroke in strokes.iter().filter(|s| s.len() > 1) {
            let mut path = gpui::PathBuilder::stroke(px(width));
            for (i, p) in stroke.iter().enumerate() {
                let to = place(p.0, pitch(p));
                if i == 0 {
                    path.move_to(to);
                } else {
                    path.line_to(to);
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        }
    };
    line(1.5, Hsla::from(t.text_muted), |p| p.1);
    line(2.5, accent, |p| p.2);
}

/// Gesungene Note und Zielnote als kleine Zeile am Rand der einfachen Ansicht. Eine eigene Ansicht,
/// damit nur sie neu zeichnet, und nur bei einer anderen Note.
pub struct NoteLine {
    tune: Entity<TuneView>,
    text: String,
    _subscription: Subscription,
}

impl NoteLine {
    /// Die Zeile zu `tune`.
    pub fn new(tune: &Entity<TuneView>, cx: &mut Context<Self>) -> Self {
        Self {
            tune: tune.clone(),
            text: String::new(),
            _subscription: cx.observe(tune, |line, tune, cx| {
                let text = note_line(tune.read(cx).live.voice());
                if line.text != text {
                    line.text = text;
                    cx.notify();
                }
            }),
        }
    }
}

impl Render for NoteLine {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        small(self.text.clone(), &self.tune.read(cx).theme)
    }
}

/// Der Schalter "Live" neben der Hauptwahl und daneben die Verzögerung, die der Effekt meldet. Wie
/// [`NoteLine`] eine eigene Ansicht, damit neue Messwerte sie nicht neu zeichnen.
pub struct LiveSwitch {
    tune: Entity<TuneView>,
    on: bool,
    delay: Option<String>,
    _subscription: Subscription,
}

impl LiveSwitch {
    /// Der Schalter zu `tune` und der Engine Index seines Reglers, `None`, wenn der Effekt den Regler nicht hat.
    pub fn new(tune: &Entity<TuneView>, cx: &mut App) -> Option<(usize, Entity<Self>)> {
        let index = tune.read(cx).map.live?;
        let switch = cx.new(|cx| {
            let (on, delay) = tune.read(cx).live_state();
            Self {
                tune: tune.clone(),
                on,
                delay,
                _subscription: cx.observe(tune, |switch: &mut Self, tune, cx| {
                    let (on, delay) = tune.read(cx).live_state();
                    if (switch.on, &switch.delay) != (on, &delay) {
                        (switch.on, switch.delay) = (on, delay);
                        cx.notify();
                    }
                }),
            }
        });
        Some((index, switch))
    }
}

impl Render for LiveSwitch {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.tune.read(cx).theme;
        let tune = self.tune.clone();
        live_switch(self.on, self.delay.clone(), &theme, move |cx| {
            tune.update(cx, |tune, cx| {
                if let Some((index, value)) = tune.map.flip_live(&tune.values) {
                    cx.emit(TuneEvent::Param { index, value });
                }
            });
        })
    }
}

impl Render for TuneView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.simple {
            let fields = div().flex().items_center().gap(px(GAP));
            let fields = if self.map.follows(&self.values) {
                fields.child(self.track_list())
            } else {
                fields
                    .children(self.list("tune-root", &self.root, self.map.root, cx))
                    .children(self.list("tune-scale", &self.scale, self.map.scale, cx))
            };
            return div()
                .flex()
                .items_center()
                .justify_between()
                .w_full()
                .children(self.goal_switch(cx))
                .child(fields);
        }
        let live = div()
            .flex()
            .gap(px(GAP))
            .child(self.note_card())
            .child(self.scope());
        let key = div()
            .flex()
            .gap(px(GAP))
            .children(self.key_section(cx))
            .child(self.keyboard(cx));
        div().flex().flex_col().gap(px(GAP)).child(live).child(key)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext};

    use super::*;
    use crate::fx_params::{FxParam, choice, toggle};

    /// Zeigt den Schalter und schreibt wie die Shell jede Änderung zurück.
    struct Host {
        tune: Entity<TuneView>,
        switch: Option<Entity<LiveSwitch>>,
        _subscription: Subscription,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().p(px(20.0)).children(self.switch.clone())
        }
    }

    fn host(params: Vec<FxParam>, cx: &mut Context<Host>) -> Host {
        let values = vec![0.0; params.len()];
        let map = TuneMap::new(params);
        let tune = cx.new(|cx| TuneView::with_map(map, &values, Theme::dark(), cx));
        let _subscription = cx.subscribe(&tune, |_, tune, event: &TuneEvent, cx| {
            if let TuneEvent::Param { index, value } = *event {
                tune.update(cx, |t, cx| t.set_value(index, value, cx));
            }
        });
        Host {
            switch: LiveSwitch::new(&tune, cx).map(|(_, switch)| switch),
            tune,
            _subscription,
        }
    }

    #[gpui::test]
    fn live_switches_and_shows_only_a_reported_delay(cx: &mut TestAppContext) {
        let live = choice("Live", &["Aus", "An"], &[0.0, 1.0], 0);
        let (host, cx) = cx.add_window_view(|_, cx| host(vec![live], cx));
        let tune = host.read_with(cx, |h, _| h.tune.clone());
        let state = |cx: &mut gpui::VisualTestContext| {
            cx.run_until_parked();
            tune.read_with(cx, |t, _| t.live_state())
        };
        assert_eq!(state(cx), (false, None));
        let report = |ms, cx: &mut gpui::VisualTestContext| {
            tune.update(cx, |t, cx| t.set_delay(ms, cx));
        };
        report(Some(42.7), cx);
        report(None, cx);
        assert_eq!(state(cx), (false, Some("43 ms".to_owned())));
        let at = cx.debug_bounds("tune-live").unwrap().center();
        cx.simulate_click(at, Modifiers::default());
        assert_eq!(state(cx), (true, None), "die alte Zahl gilt nicht mehr");
        report(Some(0.0), cx);
        assert_eq!(state(cx), (true, Some("0 ms".to_owned())));
        cx.simulate_click(at, Modifiers::default());
        assert!(!state(cx).0);
    }

    #[gpui::test]
    fn without_the_knob_there_is_no_live_switch(cx: &mut TestAppContext) {
        let (host, cx) = cx.add_window_view(|_, cx| host(vec![toggle("Mix", false)], cx));
        host.read_with(cx, |h, _| assert!(h.switch.is_none()));
    }
}
