//! Regler der eingebauten Effekte im Effektfenster.
//!
//! Zu jedem Platz mit eingebautem Effekt (EQ, Kompressor, Sättigung, Delay, Reverb, Limiter,
//! Chorus, Flanger, Phaser, Bitcrusher) gibt es einen [`KnobSet`] mit je einem [`Knob`] pro
//! Drehregler der Parametertabelle ([`crate::fx_params`]). Die Werte hält die [`FxValues`] der
//! Fensterschicht, die Regler zeigen sie und melden Änderungen zurück. Schalter (Ping Pong,
//! EQ Band an) und kleine Wahlen (Detektor, Kennlinie, Stimmen, Stufen) schreiben direkt in die
//! Werte. Den Aufbau gibt außer beim EQ der [`Plan`] vor, die Bausteine stehen in
//! [`crate::popup::fx_layout`] (ADR 0070). Kompressor, Sättigung und Clipper zeigen
//! zusätzlich ihre Kennlinie, alle Effekte mit Dynamik ihre Absenkung
//! ([`crate::popup::gr_meter`], ADR 0067).

use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Div, Entity, FontWeight, Hsla, IntoElement,
    ParentElement, Styled, Subscription, Window, canvas, div, fill, point, px, size,
};

use crate::clip_curve::{self, CLIP_MAX_IN};
use crate::comp_curve::{self, CURVE_MAX_DB, CURVE_MIN_DB, CompShape};
use crate::design::POPUP_RADIUS;
use crate::fx_look::{
    CARD_PAD, CURVE_H, Display, Field, GAP, ITEM_GAP, Item, Plan, REDUCTION_H, SIMPLE_W, Shape,
    SimplePlan, TITLE_H, Width, shown_order, shown_spec, span_w,
};
use crate::fx_params::{Control, EQ_BANDS, FxKind, eq_band_name};
use crate::fx_values::{FxValues, eq_settings};
use crate::layer;
use crate::loudness::is_loudness;
use crate::midi_learn::ControlTarget;
use crate::popup::effect_logic::{EQ_WINDOW_H, EQ_WINDOW_W, InsertOwner, Key};
use crate::popup::eq_plot::{EqPlot, EqPlotEvent};
use crate::popup::fx_layout::{
    IDLE_OPACITY, control_card, display, field, main_choice, row, simple_view, small, surface,
    switch,
};
use crate::popup::gr_meter::GrMeter;
use crate::popup::loudness_view::{LoudnessEvent, LoudnessView};
use crate::popup::tune_view::{LiveSwitch, NoteLine, TuneEvent, TuneView};
use crate::sat_curve::{self, SatShape};
use crate::shell::Shell;
use crate::shell::midi_learn::with_midi_menu;
use crate::theme::Theme;
use crate::tune::is_tune;
use crate::widgets::checkbox::checkbox;
use crate::widgets::dropdown::{Dropdown, DropdownEvent};
use crate::widgets::field_bg;
use crate::widgets::knob::{
    KNOB_H, KNOB_LARGE, KNOB_SIZE, KNOB_STAR, KNOB_STAR_H, Knob, KnobEvent,
};
use crate::widgets::segmented::segmented_sized;

/// Höhe der Kennlinien in Pixeln, innerhalb ihrer Fläche.
const DISPLAY_H: f32 = CURVE_H - 2.0 * CARD_PAD - 2.0;
/// Kantenlänge der Kompressor Kennlinie in Pixeln.
const COMP_SIDE: f32 = DISPLAY_H;
/// Höhe der Sättigungskurve in Pixeln.
const SAT_H: f32 = DISPLAY_H;
/// Pegel am oberen und unteren Rand der Sättigungskurve (plus und minus).
const SAT_RANGE: f32 = 1.5;
/// Oberer Rand der Clipperkurve und ihre Breite in Pixeln, beide Achsen im selben Maßstab.
const CLIP_TOP: f32 = 1.08;
const CLIP_W: f32 = DISPLAY_H * CLIP_MAX_IN / CLIP_TOP;
/// Stützpunkte der Kurven.
const SHAPE_POINTS: usize = 121;
/// Breite und Höhe der Karte eines Bands im EQ.
const EQ_BAND_W: f32 =
    (span_w(Width::Large.columns()) - (EQ_BANDS - 1) as f32 * GAP) / EQ_BANDS as f32;
const EQ_BAND_H: f32 = TITLE_H + 2.0 * KNOB_H + ITEM_GAP + 2.0 * CARD_PAD + 2.0;
/// Breite je Eintrag der Hauptwahl in der einfachen Ansicht.
const SIMPLE_CHOICE_W: f32 = 88.0;
/// Die Regler eines Effektfensters samt ihren Abonnements.
pub struct KnobSet {
    pub(crate) kind: FxKind,
    /// Der Aufbau des Fensters, der EQ hat seinen eigenen.
    plan: Plan,
    /// Alle Regler statt der einfachen Ansicht.
    advanced: bool,
    theme: Theme,
    /// Je Engine Index ein Regler, bei Schaltern `None`.
    knobs: Vec<Option<Entity<Knob>>>,
    /// Je Engine Index eine Liste, wenn die Wahl eine ist.
    lists: Vec<Option<Entity<Dropdown>>>,
    /// Beim EQ die Kurve mit Spektrum und Knoten (ADR 0050).
    pub(crate) plot: Option<Entity<EqPlot>>,
    /// Die Absenkung bei Effekten mit Dynamik (ADR 0067).
    pub(crate) meter: Option<Entity<GrMeter>>,
    /// Beim Tune Fenster Live Anzeige, Tonart und Klaviatur (ADR 0070).
    pub(crate) tune: Option<Entity<TuneView>>,
    /// Beim Lautheitsmesser seine Anzeige (ADR 0076).
    pub(crate) loudness: Option<Entity<LoudnessView>>,
    /// Die Noten am Rand der einfachen Ansicht.
    pub(crate) note: Option<Entity<NoteLine>>,
    /// Der Schalter "Live" neben der Hauptwahl mit seinem Engine Index.
    live: Option<(usize, Entity<LiveSwitch>)>,
    _subscriptions: Vec<Subscription>,
}

impl KnobSet {
    /// Baut die Regler der Art `kind` auf die Startwerte `values`. Jede Änderung eines Reglers
    /// geht an `Shell::set_effect_param` und von dort an die Engine.
    pub fn build(
        key: Key,
        kind: FxKind,
        values: &[f32],
        theme: &Theme,
        advanced: bool,
        cx: &mut Context<Shell>,
    ) -> Self {
        let plan = Plan::of(kind);
        let mut knobs = Vec::with_capacity(kind.param_count());
        let mut subscriptions = Vec::new();
        for index in 0..kind.param_count() {
            let Some(param) = kind.param(index) else {
                knobs.push(None);
                continue;
            };
            let Control::Knob(spec) = param.control else {
                knobs.push(None);
                continue;
            };
            let start = values.get(index).copied().unwrap_or(spec.default);
            let knob = cx.new(|_| Knob::new(shown_spec(param.name, spec), param.name, *theme));
            knob.update(cx, |k, cx| k.set_value(start, cx));
            subscriptions.push(cx.subscribe(
                &knob,
                move |shell: &mut Shell, _, event: &KnobEvent, cx| {
                    let KnobEvent::Changed(value) = *event;
                    shell.set_effect_param(key, kind, index, value, cx);
                },
            ));
            knobs.push(Some(knob));
        }
        let tune = is_tune(kind).then(|| {
            let view = cx.new(|cx| TuneView::new(kind, values, *theme, cx));
            subscriptions.push(cx.subscribe(
                &view,
                move |shell: &mut Shell, _, event: &TuneEvent, cx| match event {
                    TuneEvent::Param { index, value } => {
                        shell.set_effect_param(key, kind, *index, *value, cx);
                    }
                    TuneEvent::Set { changes, label } => {
                        shell.set_tune_params(key, kind, changes, label, cx);
                    }
                    TuneEvent::Menu { index, at } => {
                        let index = *index;
                        let target = ControlTarget::Effect { key, kind, index };
                        shell.open_midi_menu(target, *at, cx);
                    }
                },
            ));
            view
        });
        let loudness = is_loudness(kind).then(|| {
            let master = key.0 == InsertOwner::Master;
            let view = cx.new(|_| LoudnessView::new(values, master, *theme));
            subscriptions.push(cx.subscribe(
                &view,
                move |shell: &mut Shell, _, event: &LoudnessEvent, cx| match *event {
                    LoudnessEvent::Param { index, value } => {
                        shell.set_effect_param(key, kind, index, value, cx);
                    }
                    LoudnessEvent::Menu { index, at } => {
                        let target = ControlTarget::Effect { key, kind, index };
                        shell.open_midi_menu(target, at, cx);
                    }
                    LoudnessEvent::Reset => shell.reset_loudness_of(key),
                    LoudnessEvent::Measure => shell.measure_song(cx),
                    LoudnessEvent::Abort => shell.abort_measuring(),
                    LoudnessEvent::Jump(tick) => shell.jump_keeping_loudness(tick, cx),
                },
            ));
            view
        });
        let lists = (0..kind.param_count())
            .map(|index| {
                let Control::Choice {
                    labels,
                    values: options,
                    ..
                } = kind.param(index)?.control
                else {
                    return None;
                };
                let Field::List(width) = Field::of(labels) else {
                    return None;
                };
                // Die Hauptwahl steht oben, Grundton und Tonleiter hat die Ansicht von Tune.
                if plan.choice == Some(index) {
                    return None;
                }
                if tune
                    .as_ref()
                    .is_some_and(|t| t.read(cx).map().claims(index))
                {
                    return None;
                }
                let order = shown_order(kind.param(index)?.name, labels.len());
                let items = order.iter().filter_map(|i| labels.get(*i));
                let items = items.map(|l| (*l).to_owned()).collect();
                let at = listed(kind, index, values.get(index).copied());
                let list = cx.new(|_| {
                    Dropdown::new(items, at, *theme)
                        .on_layer(layer::EFFECT_WINDOW)
                        .with_width(width)
                });
                subscriptions.push(cx.subscribe(
                    &list,
                    move |shell: &mut Shell, _, event: &DropdownEvent, cx| {
                        let DropdownEvent::Selected(at) = *event;
                        if let Some(value) = order.get(at).and_then(|i| options.get(*i)) {
                            shell.set_effect_param(key, kind, index, *value, cx);
                        }
                    },
                ));
                Some(list)
            })
            .collect();
        let plot = (kind == FxKind::Eq).then(|| {
            let plot = cx.new(|_| EqPlot::new(*theme, values));
            subscriptions.push(cx.subscribe(
                &plot,
                move |shell: &mut Shell, _, event: &EqPlotEvent, cx| {
                    let EqPlotEvent::Param { index, value } = *event;
                    shell.set_inspector_param(key, FxKind::Eq, index, value, cx);
                },
            ));
            plot
        });
        let meter = kind
            .reduction_range()
            .map(|range| cx.new(|_| GrMeter::new(range, *theme)));
        let note = tune
            .as_ref()
            .map(|tune| cx.new(|cx| NoteLine::new(tune, cx)));
        let live = tune.as_ref().and_then(|tune| LiveSwitch::new(tune, cx));
        let mut set = Self {
            kind,
            plan,
            advanced,
            theme: *theme,
            knobs,
            lists,
            plot,
            meter,
            tune,
            loudness,
            note,
            live,
            _subscriptions: subscriptions,
        };
        set.set_advanced(advanced, cx);
        set
    }

    /// Wechselt zwischen allen Reglern und der einfachen Ansicht, wenn der Effekt eine hat.
    pub fn set_advanced(&mut self, advanced: bool, cx: &mut Context<Shell>) {
        self.advanced = advanced;
        let simple = self.simple();
        for (index, knob) in self.knobs.iter().enumerate() {
            let (Some(knob), Some(param)) = (knob, self.kind.param(index)) else {
                continue;
            };
            let star = simple.and_then(|s| s.knobs.iter().find(|(i, _)| *i == index));
            let (face, height, label) = match (star, self.plan.item(index)) {
                (Some((_, label)), _) => (KNOB_STAR, KNOB_STAR_H, *label),
                (None, Some(item)) if item.shape == Shape::Main => {
                    (KNOB_LARGE, item.size.1, item.label)
                }
                (None, Some(item)) => (KNOB_SIZE, item.size.1, item.label),
                (None, None) => (KNOB_SIZE, KNOB_H, param.name),
            };
            knob.update(cx, |k, cx| k.dress(face, height, label, cx));
        }
        if let Some(tune) = &self.tune {
            let simple = simple.is_some();
            tune.update(cx, |t, cx| t.set_simple(simple, cx));
        }
        if let Some(loudness) = &self.loudness {
            let simple = simple.is_some();
            loudness.update(cx, |l, cx| l.set_simple(simple, cx));
        }
    }

    /// Der Aufbau der einfachen Ansicht, solange sie gilt.
    pub fn simple(&self) -> Option<&SimplePlan> {
        self.plan.simple.as_ref().filter(|_| !self.advanced)
    }

    /// Ob es für den Effekt eine einfache Ansicht gibt.
    pub fn has_simple(&self) -> bool {
        self.plan.simple.is_some()
    }

    /// Hörbare Regler außerhalb der einfachen Ansicht, die nicht auf ihrer Vorgabe stehen.
    pub fn noted(&self, values: &[f32], cx: &App) -> Vec<&'static str> {
        let simple = self.simple();
        let mut noted = simple.map_or_else(Vec::new, |s| s.noted(values));
        let own = self.tune.as_ref();
        if simple.is_some() && own.is_some_and(|t| t.read(cx).map().own_notes(values)) {
            noted.push("Eigene Noten");
        }
        if simple.is_some() && own.is_some_and(|t| t.read(cx).map().exact_octave(values)) {
            noted.push("Oktave");
        }
        noted
    }

    /// Breite und Höhe des Fensters.
    pub fn size(&self) -> (f32, f32) {
        match (self.kind, self.simple()) {
            (FxKind::Eq, _) => (EQ_WINDOW_W, EQ_WINDOW_H),
            (_, Some(simple)) => simple.size(),
            (_, None) => self.plan.size(),
        }
    }

    /// Gleicht die Farben der Regler an das Theme an.
    pub fn set_theme(&mut self, theme: &Theme, cx: &mut Context<Shell>) {
        if self.theme == *theme {
            return;
        }
        self.theme = *theme;
        for knob in self.knobs.iter().flatten() {
            knob.update(cx, |k, cx| k.set_theme(*theme, cx));
        }
        for list in self.lists.iter().flatten() {
            list.update(cx, |l, cx| l.set_theme(*theme, cx));
        }
        if let Some(tune) = &self.tune {
            tune.update(cx, |t, cx| t.set_theme(*theme, cx));
        }
        if let Some(loudness) = &self.loudness {
            loudness.update(cx, |l, cx| l.set_theme(*theme, cx));
        }
        if let Some(plot) = &self.plot {
            plot.update(cx, |p, cx| p.set_theme(*theme, cx));
        }
        if let Some(meter) = &self.meter {
            meter.update(cx, |m, cx| m.set_theme(*theme, cx));
        }
    }

    /// Zeigt den Wert `value` des Parameters `index` auch dort, wo kein Drehregler steht: in der
    /// Kurve des EQ, in der Ansicht von Tune und in einer Liste.
    pub fn sync_plot(&self, index: usize, value: f32, cx: &mut Context<Shell>) {
        if let Some(Some(list)) = self.lists.get(index) {
            let at = listed(self.kind, index, Some(value));
            list.update(cx, |l, cx| l.set_selected(at, cx));
        }
        if let Some(tune) = &self.tune {
            tune.update(cx, |t, cx| t.set_value(index, value, cx));
        }
        if let Some(loudness) = &self.loudness {
            loudness.update(cx, |l, cx| l.set_value(index, value, cx));
        }
        if let Some(plot) = &self.plot {
            plot.update(cx, |p, cx| p.set_value(index, value, cx));
        }
    }

    /// Setzt den Regler mit dem Engine Index `index` von außen, ohne Ereignis.
    pub fn set_knob(&self, index: usize, value: f32, cx: &mut Context<Shell>) {
        if let Some(Some(knob)) = self.knobs.get(index) {
            knob.update(cx, |k, cx| k.set_value(value, cx));
        }
    }

    /// Setzt alle Regler auf ihren Standard.
    pub fn reset(&self, cx: &mut Context<Shell>) {
        let defaults = crate::fx_values::defaults(self.kind);
        if self.plot.is_none() {
            for (index, &value) in defaults.iter().enumerate() {
                self.sync_plot(index, value, cx);
            }
        }
        if let Some(plot) = &self.plot {
            plot.update(cx, |p, cx| p.set_values(&defaults, cx));
        }
        for (index, knob) in self.knobs.iter().enumerate() {
            let default = self.kind.param(index).map(|p| p.default_value());
            if let (Some(knob), Some(default)) = (knob, default) {
                knob.update(cx, |k, cx| k.set_value(default, cx));
            }
        }
    }
}

/// Welcher Eintrag der Wahl `index` bei `value` gilt, ohne Wert der Standard.
fn chosen(kind: FxKind, index: usize, value: Option<f32>) -> Option<usize> {
    let param = kind.param(index)?;
    let value = value.unwrap_or_else(|| param.default_value());
    Some(param.control.choice_index(value))
}

/// Wie [`chosen`], aber die Zeile in der Liste.
fn listed(kind: FxKind, index: usize, value: Option<f32>) -> Option<usize> {
    let at = chosen(kind, index, value)?;
    let param = kind.param(index)?;
    let Control::Choice { labels, .. } = param.control else {
        return None;
    };
    let order = shown_order(param.name, labels.len());
    order.iter().position(|i| *i == at)
}

/// Der Rumpf eines Effektfensters mit Reglern: beim EQ Kurve und fünf Bandspalten, sonst
/// Hauptwahl, Anzeige und Karten nach dem [`Plan`].
pub fn fx_body(
    key: Key,
    set: &KnobSet,
    values: &FxValues,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let kind = set.kind;
    let current = values.values(key, kind);
    let follows = set
        .tune
        .as_ref()
        .is_some_and(|t| t.read(cx).map().follows(&current));
    let shell = cx.entity();
    let setter = move |index: usize| {
        let shell = shell.clone();
        move |value: f32, _: &mut Window, cx: &mut App| {
            shell.update(cx, |shell, cx| {
                shell.set_effect_param(key, kind, index, value, cx);
            });
        }
    };
    let toggle = |index: usize| {
        let set = setter(index);
        move |on: bool, window: &mut Window, cx: &mut App| {
            set(f32::from(u8::from(on)), window, cx);
        }
    };
    let pick = |index: usize, options: &'static [f32]| {
        let set = setter(index);
        move |at: usize, window: &mut Window, cx: &mut App| {
            if let Some(value) = options.get(at) {
                set(*value, window, cx);
            }
        }
    };
    let knob = |index: usize| {
        let knob = set.knobs.get(index)?.as_ref()?;
        Some(knob.clone().into_any_element())
    };
    // Rechtsklick auf Regler, Schalter und Wahl: "MIDI zuweisen". `frame` ist der Rahmen, der den
    // Klick fängt und so groß ist wie das Bedienelement.
    let mut midi = |index: usize, frame: Div, el: AnyElement| {
        let target = ControlTarget::Effect { key, kind, index };
        with_midi_menu(frame.child(el), target, cx).into_any_element()
    };
    let tight = || div().flex_none();
    let wide = || div().flex().justify_center().w_full();
    if kind == FxKind::Eq {
        let midi = |index: usize, el: AnyElement| midi(index, tight(), el);
        return eq_body(set, &current, theme, knob, toggle, midi);
    }
    let choice = |index: usize| {
        let param = kind.param(index)?;
        let Control::Choice { labels, values, .. } = param.control else {
            return None;
        };
        let active = chosen(kind, index, current.get(index).copied())?;
        Some((param.name, labels, values, active))
    };
    let cell = |item: &Item| -> Option<AnyElement> {
        let index = item.index;
        match item.shape {
            Shape::Main | Shape::Knob => knob(index),
            Shape::Choice(size) => {
                let (name, labels, options, active) = choice(index)?;
                let control = match set.lists.get(index)? {
                    Some(list) => list.clone().into_any_element(),
                    None => segmented_sized(
                        name,
                        labels,
                        active,
                        size.width(),
                        theme,
                        pick(index, options),
                    )
                    .into_any_element(),
                };
                Some(field(item.label, control, item.size.1, theme))
            }
            Shape::Switch => {
                let on = current.get(index).copied().unwrap_or(0.0) >= 0.5;
                Some(switch(index, item.label, on, theme, toggle(index)))
            }
        }
    };
    let plan = &set.plan;
    let mode = plan.choice.and_then(|index| Some(choice(index)?.3));
    // Neben einer Melodie ist kein Fehler Absicht, Flex ruht.
    let rests = move |index: usize| follows && kind.param(index).is_some_and(|p| p.name == "Flex");
    let fade = |index: usize, cell: AnyElement| {
        if rests(index) || mode.is_some_and(|mode| plan.is_idle(index, mode)) {
            div().opacity(IDLE_OPACITY).child(cell).into_any_element()
        } else {
            cell
        }
    };
    if let Some(simple) = set.simple() {
        let main = plan.choice.and_then(|index| {
            let (name, labels, options, active) = choice(index)?;
            // Der Lautheitsmesser hat in der Zeile nichts daneben und lange Namen.
            let width = match set.loudness {
                Some(_) => SIMPLE_W,
                None => SIMPLE_CHOICE_W * labels.len() as f32,
            };
            let set = pick(index, options);
            let main = segmented_sized(name, labels, active, width, theme, set);
            Some(midi(index, tight(), main.into_any_element()))
        });
        let tune = set.tune.as_ref().map(|t| t.clone().into_any_element());
        let live = set
            .live
            .clone()
            .map(|(index, live)| midi(index, tight(), live.into_any_element()));
        let heads = vec![
            main.into_iter().chain(live).collect(),
            tune.into_iter().collect(),
        ];
        let meter = set
            .meter
            .clone()
            .map(|meter| display(SIMPLE_W, REDUCTION_H, meter.into_any_element(), theme));
        if let Some(loudness) = set.loudness.clone() {
            return div()
                .flex()
                .flex_col()
                .gap(px(GAP))
                .children(heads.into_iter().flatten())
                .child(loudness)
                .into_any_element();
        }
        let knobs = simple.knobs.iter();
        let knobs =
            knobs.filter_map(|&(index, _)| Some(midi(index, tight(), fade(index, knob(index)?))));
        return simple_view(heads, meter, knobs);
    }
    let main = plan.choice.and_then(|index| {
        let (_, labels, options, active) = choice(index)?;
        let height = plan.choice_height();
        let set = pick(index, options);
        let main = main_choice(labels, plan.hints, active, height, theme, set);
        Some(midi(index, div().w_full(), main))
    });
    // "Live" steht rechts neben der Hauptwahl auf der letzten Spalte.
    let main = match set.live.clone() {
        None => main,
        Some((index, live)) => {
            let live = midi(index, tight(), live.into_any_element());
            let live = surface(span_w(1), plan.choice_height(), theme)
                .items_center()
                .justify_center()
                .child(live);
            let main = div().flex_1().children(main).into_any_element();
            Some(row([main, live.into_any_element()]).into_any_element())
        }
    };
    let width = span_w(plan.width.columns());
    let display = match plan.display {
        Display::Tune => set.tune.as_ref().map(|t| t.clone().into_any_element()),
        Display::Loudness => set.loudness.as_ref().map(|l| l.clone().into_any_element()),
        Display::Compressor => {
            let head = compressor_head(&current, set.meter.as_ref(), theme);
            Some(display(width, CURVE_H, head, theme))
        }
        Display::Clip => {
            let head = clipper_head(&current, set.meter.as_ref(), theme);
            Some(display(width, CURVE_H, head, theme))
        }
        Display::Saturation => {
            let curve = saturation_curve(&current, theme);
            Some(display(width, CURVE_H, curve, theme))
        }
        Display::Auto => set.meter.as_ref().map(|meter| {
            let meter = meter.clone().into_any_element();
            display(width, REDUCTION_H, meter, theme)
        }),
    };
    let mut cell = |item: &Item| {
        let el = fade(item.index, cell(item)?);
        Some(midi(item.index, wide(), el))
    };
    let rows = plan.rows.iter().map(|(height, cards)| {
        row(cards
            .iter()
            .map(|card| control_card(card, *height, theme, &mut cell).into_any_element()))
    });
    div()
        .flex()
        .flex_col()
        .gap(px(GAP))
        .children(main)
        .children(display)
        .children(rows)
        .into_any_element()
}

/// Der Rumpf des EQ: Kurve und je Band eine Spalte.
fn eq_body<T: Fn(bool, &mut Window, &mut App) + 'static>(
    set: &KnobSet,
    values: &[f32],
    theme: &Theme,
    knob: impl Fn(usize) -> Option<AnyElement>,
    toggle: impl Fn(usize) -> T,
    mut midi: impl FnMut(usize, AnyElement) -> AnyElement,
) -> AnyElement {
    let bands = eq_settings(values);
    let columns = (0..EQ_BANDS).map(|band| {
        let on = bands.get(band).is_some_and(|b| b.enabled);
        let index = EQ_BANDS * 3 + band;
        let switch = checkbox("fx-band-on", "an", on, theme, toggle(index));
        let switch = midi(index, switch.into_any_element());
        let knobs = (0..3).filter_map(|field| {
            let index = band * 3 + field;
            Some(midi(index, knob(index)?))
        });
        // Frequenz und Güte nebeneinander, darunter der Gain.
        let knobs = div()
            .flex()
            .flex_wrap()
            .justify_center()
            .gap(px(ITEM_GAP))
            .children(knobs);
        surface(EQ_BAND_W, EQ_BAND_H, theme)
            .p(px(CARD_PAD))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .justify_between()
                    .h(px(TITLE_H))
                    .child(small(eq_band_name(band), theme).font_weight(FontWeight::SEMIBOLD))
                    .child(switch),
            )
            .child(knobs)
            .into_any_element()
    });
    div()
        .flex()
        .flex_col()
        .gap(px(GAP))
        .children(set.plot.clone())
        .child(row(columns))
        .into_any_element()
}

/// Fläche, Raster und Linienfarben der Kurven.
fn plot_colors(theme: &Theme) -> (Hsla, Hsla, Hsla) {
    (
        field_bg(theme),
        Hsla::from(theme.border),
        Hsla::from(theme.accent),
    )
}

/// Streckenzug durch `points` (schon in Pixeln) in der Farbe `color`.
fn paint_line(window: &mut Window, points: impl IntoIterator<Item = (f32, f32)>, color: Hsla) {
    let mut path = gpui::PathBuilder::stroke(px(1.5));
    for (i, (x, y)) in points.into_iter().enumerate() {
        let p = point(px(x), px(y));
        if i == 0 {
            path.move_to(p);
        } else {
            path.line_to(p);
        }
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// Kopf des Kompressorfensters: links die Kennlinie, rechts die Absenkung.
fn compressor_head(values: &[f32], meter: Option<&Entity<GrMeter>>, theme: &Theme) -> AnyElement {
    let value = |i: usize| values.get(i).copied().unwrap_or(0.0);
    let shape = CompShape {
        threshold_db: value(0),
        ratio: value(1),
        knee_db: value(2),
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(14.0))
        .child(comp_curve_view(shape, theme))
        .child(div().flex_1().children(meter.cloned()))
        .into_any_element()
}

/// Kennlinie des Kompressors: Eingang waagerecht, Ausgang senkrecht, beide von -60 bis 0 dB,
/// dazu die Diagonale (keine Wirkung), die Schwelle und die Kurve.
fn comp_curve_view(shape: CompShape, theme: &Theme) -> AnyElement {
    let (bg, grid, line) = plot_colors(theme);
    canvas(
        |_, _, _| (),
        move |bounds, (), window: &mut Window, _| {
            window.paint_quad(fill(bounds, bg));
            let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let span = CURVE_MAX_DB - CURVE_MIN_DB;
            let x_of =
                |db: f32| x0 + w * (db.clamp(CURVE_MIN_DB, CURVE_MAX_DB) - CURVE_MIN_DB) / span;
            let y_of = |db: f32| {
                y0 + h * (1.0 - (db.clamp(CURVE_MIN_DB, CURVE_MAX_DB) - CURVE_MIN_DB) / span)
            };
            for db in [-40.0, -20.0] {
                let v = Bounds::new(point(px(x_of(db)), px(y0)), size(px(1.0), px(h)));
                let r = Bounds::new(point(px(x0), px(y_of(db))), size(px(w), px(1.0)));
                window.paint_quad(fill(v, grid));
                window.paint_quad(fill(r, grid));
            }
            let thr = Bounds::new(
                point(px(x_of(shape.threshold_db)), px(y0)),
                size(px(1.0), px(h)),
            );
            window.paint_quad(fill(thr, line.opacity(0.4)));
            paint_line(
                window,
                [
                    (x_of(CURVE_MIN_DB), y_of(CURVE_MIN_DB)),
                    (x_of(CURVE_MAX_DB), y_of(CURVE_MAX_DB)),
                ],
                grid,
            );
            paint_line(
                window,
                comp_curve::curve(shape, SHAPE_POINTS)
                    .into_iter()
                    .map(|(i, o)| (x_of(i), y_of(o))),
                line,
            );
        },
    )
    .flex_none()
    .w(px(COMP_SIDE))
    .h(px(COMP_SIDE))
    .rounded(px(POPUP_RADIUS / 3.0))
    .into_any_element()
}

/// Kopf des Clippers: links die Kennlinie, rechts die Absenkung.
fn clipper_head(values: &[f32], meter: Option<&Entity<GrMeter>>, theme: &Theme) -> AnyElement {
    let value = |i: usize| values.get(i).copied().unwrap_or(0.0);
    div()
        .flex()
        .items_center()
        .gap(px(14.0))
        .child(clip_curve_view(value(0), value(1), theme))
        .child(div().flex_1().children(meter.cloned()))
        .into_any_element()
}

/// Kennlinie des Clippers: Eingang waagerecht bis [`CLIP_MAX_IN`], Ausgang senkrecht bis 0 dBFS,
/// dazu die Diagonale (keine Wirkung), 0 dBFS am Eingang, die Schwelle und die Kurve.
fn clip_curve_view(input_db: f32, threshold_db: f32, theme: &Theme) -> AnyElement {
    let (bg, grid, line) = plot_colors(theme);
    canvas(
        |_, _, _| (),
        move |bounds, (), window: &mut Window, _| {
            window.paint_quad(fill(bounds, bg));
            let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let x_of = |x: f32| x0 + w * x / CLIP_MAX_IN;
            // Etwas Luft, damit die Decke nicht auf dem Rand liegt.
            let y_of = |y: f32| y0 + h * (1.0 - y / CLIP_TOP);
            // Der Pegel, ab dem mit dem Regler Eingang die Schwelle erreicht ist.
            let threshold = clip_curve::linear(threshold_db) / clip_curve::gain(input_db);
            for (x, color) in [(1.0, grid), (threshold, line.opacity(0.4))] {
                let v = Bounds::new(point(px(x_of(x)), px(y0)), size(px(1.0), px(h)));
                window.paint_quad(fill(v, color));
            }
            let top = Bounds::new(point(px(x0), px(y_of(1.0))), size(px(w), px(1.0)));
            window.paint_quad(fill(top, grid));
            let corner = [(0.0, 0.0), (CLIP_TOP, CLIP_TOP)];
            paint_line(window, corner.map(|(x, y)| (x_of(x), y_of(y))), grid);
            let curve = clip_curve::curve(input_db, threshold_db, SHAPE_POINTS);
            paint_line(
                window,
                curve.into_iter().map(|(x, y)| (x_of(x), y_of(y))),
                line,
            );
        },
    )
    .flex_none()
    .w(px(CLIP_W))
    .h(px(DISPLAY_H))
    .rounded(px(POPUP_RADIUS / 3.0))
    .into_any_element()
}

/// Kennlinie der Sättigung: Eingang von -1 bis 1 mal Drive, Ausgang in der gewählten Form.
fn saturation_curve(values: &[f32], theme: &Theme) -> AnyElement {
    let value = |i: usize| values.get(i).copied().unwrap_or(0.0);
    let shape = SatShape::from_value(value(0));
    let drive = value(1);
    let (bg, grid, line) = plot_colors(theme);
    canvas(
        |_, _, _| (),
        move |bounds, (), window: &mut Window, _| {
            window.paint_quad(fill(bounds, bg));
            let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let x_of = |x: f32| x0 + w * (x + 1.0) / 2.0;
            let y_of = |y: f32| y0 + h * (0.5 - y.clamp(-SAT_RANGE, SAT_RANGE) / (2.0 * SAT_RANGE));
            let v = Bounds::new(point(px(x_of(0.0)), px(y0)), size(px(1.0), px(h)));
            let r = Bounds::new(point(px(x0), px(y_of(0.0))), size(px(w), px(1.0)));
            window.paint_quad(fill(v, grid));
            window.paint_quad(fill(r, grid));
            paint_line(
                window,
                sat_curve::curve(shape, drive, SHAPE_POINTS)
                    .into_iter()
                    .map(|(x, y)| (x_of(x), y_of(y))),
                line,
            );
        },
    )
    .flex_none()
    .w_full()
    .h(px(SAT_H))
    .rounded(px(POPUP_RADIUS / 3.0))
    .into_any_element()
}
