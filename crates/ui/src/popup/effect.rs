//! Effektfenster: schwebende, verschiebbare Fenster für einen Insert Effekt.
//!
//! Die Ansicht zu [`crate::popup::effect_logic`]. Die Shell besitzt eine [`EffectLayer`] und
//! zeichnet sie über der Oberfläche, wie das Send Fenster nur nicht an eine Seite gebunden,
//! damit auch der Mixer Fenster öffnen kann. Die Fenster ändern kein Projekt selbst: Bypass
//! und Entfernen gehen als Edits über die Shell (`effect_bypass`, `effect_remove`).
//!
//! Die eingebauten Effekte zeigen echte Drehregler ([`crate::popup::effect_fx`]) nach der
//! Parametertabelle der Engine, der EQ dazu die Kurve mit Live Spektrum
//! ([`crate::popup::eq_plot`], ADR 0050). Die Werte sind Zustand der Oberfläche je Platz
//! ([`crate::fx_values`], nicht im Modell). Einzelne Regler lassen sich nicht rückgängig machen,
//! ein geladenes Preset schon ([`crate::popup::preset_panel`], ADR 0068). Jede Änderung geht über
//! [`crate::link::EngineLink::set_insert_param`] an die Engine, bei Spuren wie beim Master (ADR
//! 0019, Nachträge Inserts der Plan Spuren und Master Inserts), Art und Bypass kommen mit dem
//! Song Stand. Ein Plugin des Systems zeigt [`crate::popup::effect_plugin`]. Nur Fenster mit einem
//! unbekannten Namen tragen einen Hinweis, dass nichts wirkt.

use std::collections::{HashMap, HashSet};

use gpui::{
    Anchor, AnyElement, App, Context, Entity, FocusHandle, Focusable as _, FontWeight, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Styled, Subscription, TextOverflow, Window, anchored, deferred,
    div, point, px,
};
use rustdaw_model::{KeyMode, Project};

use crate::assets::{Icon, icon};
use crate::design::{FONT_CHIP, FONT_RULER, FONT_SMALL, POPUP_RADIUS};
use crate::fx_look;
use crate::fx_params::FxKind;
use crate::fx_values::FxValues;
use crate::history::InsertState;
use crate::instrument::{BUILTIN, is_instrument};
use crate::link::{PitchFrame, SpectrumFrame};
use crate::mixer::full::insert_move::SlotOrder;
use crate::plugin_instances::{PluginInstances, PluginView};
use crate::popup::effect_fx::{KnobSet, fx_body};
use crate::popup::effect_logic::{
    EFFECT_TITLE_H, EffectInfo, EffectWindows, Key, moved_keys, param_labels, window_size,
};
use crate::popup::effect_plugin::{ParamDrag, plugin_body};
use crate::popup::fx_layout::{footer, small, view_switch};
use crate::popup::preset_panel::PresetPanel;
use crate::popup::sample_view::SampleView;
use crate::popup::tune_view::TuneView;
use crate::shell::Shell;
use crate::theme::Theme;
use crate::tune_melody::Source;
use crate::widgets::checkbox::checkbox;
use crate::widgets::segmented::segmented_sized;

/// Durchmesser einer Regler Attrappe in Pixeln.
const KNOB: f32 = 40.0;
/// Innenabstand des Rumpfes in Pixeln.
const BODY_PAD: f32 = fx_look::PAD;

/// Ein laufendes Verschieben: das Fenster und wo in ihm gegriffen wurde.
#[derive(Clone, Copy, Debug)]
struct Drag {
    key: Key,
    /// Abstand der Maus von der linken oberen Ecke des Fensters beim Greifen.
    grab: (f32, f32),
}

/// Alle offenen Effektfenster samt Fokus und Verschieben, Teil der Shell.
#[derive(Default)]
pub struct EffectLayer {
    windows: EffectWindows,
    focus: HashMap<Key, FocusHandle>,
    drag: Option<Drag>,
    /// Ein laufender Zug an einem Parameter eines Plugins.
    param_drag: Option<ParamDrag>,
    /// Instanzen, deren Fenster die Presets statt der Regler zeigt.
    presets: HashSet<u64>,
    /// Ein Öffnen, das die Shell beim nächsten Zeichnen ausführt (dort gibt es das Fenster).
    pending: Option<Key>,
    /// Reglerwerte je Platz, nur für die Sitzung (siehe [`crate::fx_values`]).
    values: FxValues,
    /// Die Regler der Fenster mit eingebautem Effekt.
    knobs: HashMap<Key, KnobSet>,
    /// Alle Regler statt der einfachen Ansicht, für alle Fenster (ADR 0070).
    advanced: bool,
    /// Die offene Liste "Presets", höchstens eine (ADR 0068).
    preset_panel: Option<(Key, FxKind, Entity<PresetPanel>, Subscription)>,
}

impl EffectLayer {
    /// Merkt vor, dass das Fenster für `key` geöffnet werden soll.
    pub fn request(&mut self, key: Key) {
        self.pending = Some(key);
    }

    /// Das vorgemerkte Öffnen, einmal.
    pub fn take_request(&mut self) -> Option<Key> {
        self.pending.take()
    }

    /// Legt für jedes Fenster mit eingebautem Effekt die Regler an, wenn sie fehlen oder zu
    /// einer anderen Art gehören, und gleicht die Farben an. Fenster mit anderen Effekten
    /// haben keine Regler.
    pub fn prepare(&mut self, infos: &[(Key, EffectInfo)], theme: &Theme, cx: &mut Context<Shell>) {
        if let Some((_, _, panel, _)) = &self.preset_panel {
            panel.update(cx, |p, cx| p.set_theme(theme, cx));
        }
        for (key, info) in infos {
            let Some(kind) = info.kind else {
                self.windows.set_size(*key, window_size(None));
                self.knobs.remove(key);
                continue;
            };
            match self.knobs.get_mut(key) {
                Some(set) if set.kind == kind => set.set_theme(theme, cx),
                _ => {
                    let values = self.values.values(*key, kind);
                    let set = KnobSet::build(*key, kind, &values, theme, self.advanced, cx);
                    self.windows.set_size(*key, set.size());
                    self.knobs.insert(*key, set);
                }
            }
        }
    }

    /// Wechselt in allen Fenstern zwischen allen Reglern und der einfachen Ansicht.
    pub fn set_advanced(&mut self, advanced: bool, cx: &mut Context<Shell>) {
        self.advanced = advanced;
        for (key, set) in &mut self.knobs {
            set.set_advanced(advanced, cx);
            self.windows.set_size(*key, set.size());
        }
        cx.notify();
    }

    /// Ein Regler oder Schalter hat einen neuen Wert. Die Werte merken ihn, der EQ zeichnet
    /// seine Kurve beim nächsten Mal daraus. Liefert den gemerkten (geklemmten) Wert, wenn er
    /// sich geändert hat, für die Engine (`Shell::set_effect_param`).
    pub fn set_param(
        &mut self,
        key: Key,
        kind: FxKind,
        index: usize,
        value: f32,
        cx: &mut Context<Shell>,
    ) -> Option<f32> {
        if !self.values.set(key, kind, index, value) {
            return None;
        }
        let value = self.values.values(key, kind).get(index).copied();
        if let (Some(set), Some(value)) = (self.knobs.get(&key), value) {
            set.sync_plot(index, value, cx);
        }
        cx.notify();
        value
    }

    /// Das oberste offene Fenster mit EQ Kurve, dessen Spektrum die Engine liefern soll.
    pub fn spectrum_key(&self) -> Option<Key> {
        self.windows
            .keys()
            .iter()
            .rev()
            .copied()
            .find(|k| self.knobs.get(k).is_some_and(|set| set.plot.is_some()))
    }

    /// Gibt den offenen Fenstern mit Anzeige der Absenkung den Wert, den `read` für ihren Platz
    /// liefert (ADR 0067).
    pub fn tick_reduction(&mut self, read: impl Fn(Key) -> f32, dt: f32, cx: &mut Context<Shell>) {
        for &key in self.windows.keys() {
            if let Some(meter) = self.knobs.get(&key).and_then(|set| set.meter.as_ref()) {
                meter.update(cx, |m, cx| m.tick(read(key), dt, cx));
            }
        }
    }

    /// Ob ein Tune Fenster offen ist.
    pub fn tune_open(&self) -> bool {
        self.open_tunes().next().is_some()
    }

    /// Die offenen Tune Fenster.
    fn open_tunes(&self) -> impl Iterator<Item = (Key, &Entity<TuneView>)> {
        self.windows
            .keys()
            .iter()
            .filter_map(|&key| Some((key, self.knobs.get(&key)?.tune.as_ref()?)))
    }

    /// Die Tune Ansicht des Platzes, auch bei geschlossenem Fenster.
    #[cfg(test)]
    pub(crate) fn tune_view(&self, key: Key) -> Option<&Entity<TuneView>> {
        self.knobs.get(&key)?.tune.as_ref()
    }

    /// Gibt den offenen Tune Fenstern Messwert und Verzögerung, die `read` für ihren Platz
    /// liefert, die Tonart des Projekts (ADR 0070) und die Spuren für die Melodie (ADR 0075).
    pub fn tick_tune(
        &self,
        read: impl Fn(Key) -> (Option<PitchFrame>, Option<f32>),
        project_key: Option<(u8, KeyMode)>,
        tracks: &[Source],
        dt: f32,
        cx: &mut Context<Shell>,
    ) {
        for (key, tune) in self.open_tunes() {
            let (frame, delay) = read(key);
            tune.update(cx, |t, cx| {
                t.set_delay(delay, cx);
                t.set_tracks(tracks, cx);
                t.tick(frame, project_key, dt, cx);
            });
        }
    }

    /// Was die Anzeige der Absenkung im Fenster `key` zeigt, `None` ohne Anzeige.
    #[cfg(test)]
    pub(crate) fn shown_reduction(&self, key: Key, cx: &App) -> Option<f32> {
        let meter = self.knobs.get(&key)?.meter.as_ref()?;
        Some(meter.read(cx).reading().db())
    }

    /// Gibt der Kurve des Fensters `key` das neue Spektrum, oder keines, wenn nichts kam.
    pub fn tick_spectrum(
        &mut self,
        key: Key,
        frame: Option<&SpectrumFrame>,
        dt: f32,
        cx: &mut Context<Shell>,
    ) {
        if let Some(plot) = self.knobs.get(&key).and_then(|set| set.plot.as_ref()) {
            plot.update(cx, |p, cx| p.tick(frame, dt, cx));
        }
    }

    /// Lässt die Kurve des Fensters `key` das Spektrum vergessen.
    pub fn clear_spectrum(&mut self, key: Key, cx: &mut Context<Shell>) {
        if let Some(plot) = self.knobs.get(&key).and_then(|set| set.plot.as_ref()) {
            plot.update(cx, |p, cx| p.clear_spectrum(cx));
        }
    }

    /// Ein Regler im Inspektor des Vollbild Mixers hat einen neuen Wert: wie [`Self::set_param`],
    /// dazu folgt der Regler eines offenen Fensters, damit beide dasselbe zeigen.
    pub fn set_param_from_inspector(
        &mut self,
        key: Key,
        kind: FxKind,
        index: usize,
        value: f32,
        cx: &mut Context<Shell>,
    ) -> Option<f32> {
        if let Some(set) = self.knobs.get(&key).filter(|set| set.kind == kind) {
            set.set_knob(index, value, cx);
        }
        self.set_param(key, kind, index, value, cx)
    }

    /// Die Reglerwerte aller Plätze, für den Inspektor.
    pub fn values(&self) -> &FxValues {
        &self.values
    }

    /// Übernimmt die Werte eines anderen Projekts.
    pub fn set_values(&mut self, values: FxValues) {
        self.values.replace(values);
        self.knobs.clear();
        self.preset_panel = None;
    }

    /// Setzt alle Regler des Fensters auf ihren Standard. Liefert die Art, wenn das Fenster
    /// Regler hat.
    pub fn reset_params(&mut self, key: Key, cx: &mut Context<Shell>) -> Option<FxKind> {
        let set = self.knobs.get(&key)?;
        self.values.reset(key, set.kind);
        set.reset(cx);
        cx.notify();
        Some(set.kind)
    }

    /// Vergisst Werte und Regler von Plätzen, die leer sind oder einen anderen Effekt tragen.
    /// `kind_of` liefert die Art des Effekts im Platz. Liefert die vergessenen Werte.
    pub fn prune(&mut self, kind_of: impl Fn(Key) -> Option<FxKind>) -> Vec<InsertState> {
        self.knobs
            .retain(|&key, set| kind_of(key) == Some(set.kind));
        self.values.prune(&kind_of)
    }

    /// Die Ansicht der Datei im Fenster des Samplers `key`.
    pub fn sample_view(&self, key: Key) -> Option<&Entity<SampleView>> {
        self.knobs.get(&key)?.sample.as_ref()
    }

    /// Zeigt im Fenster des Instruments `key` die Werte des Projekts, etwa nach Undo.
    pub fn show_instrument(
        &mut self,
        key: Key,
        kind: FxKind,
        values: &[f32],
        cx: &mut Context<Shell>,
    ) {
        if self.values.values(key, kind) == values {
            return;
        }
        for (index, value) in values.iter().enumerate() {
            self.set_param_from_inspector(key, kind, index, *value, cx);
        }
    }

    /// Zieht Werte und Fenster mit ihren Effekten um, samt Fokus und offener Liste "Presets".
    pub fn reorder(&mut self, order: &SlotOrder) {
        self.values.reorder(order);
        self.windows.reorder(order);
        self.focus = moved_keys(std::mem::take(&mut self.focus), order);
        // Die Regler kennen ihren Platz, das nächste Zeichnen legt sie neu an.
        for key in order.changed() {
            self.knobs.remove(&key);
        }
        let drag = self.drag.as_mut().map(|d| &mut d.key);
        let list = self.preset_panel.as_mut().map(|(key, ..)| key);
        for key in drag.into_iter().chain(list).chain(&mut self.pending) {
            *key = order.moved(*key);
        }
    }

    /// Zeigt im Fenster der Instanz die Presets oder wieder die Regler.
    pub fn toggle_presets(&mut self, instance: u64) {
        if !self.presets.remove(&instance) {
            self.presets.insert(instance);
        }
    }

    /// Die offene Liste "Presets" des Fensters `key`.
    pub fn preset_panel(&self, key: Key) -> Option<&Entity<PresetPanel>> {
        self.preset_panel
            .as_ref()
            .filter(|(k, ..)| *k == key)
            .map(|(_, _, panel, _)| panel)
    }

    /// Platz und Art, für die die offene Liste "Presets" gilt.
    pub fn preset_target(&self) -> Option<(Key, FxKind)> {
        let (key, kind, ..) = self.preset_panel.as_ref()?;
        Some((*key, *kind))
    }

    /// Zeigt `panel` im Fenster `key`, holt das Fenster nach vorn und gibt der Liste den Fokus.
    /// Eine andere offene Liste schließt.
    pub fn open_presets(
        &mut self,
        (key, kind): (Key, FxKind),
        panel: Entity<PresetPanel>,
        subscription: Subscription,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        self.raise(key, window, cx);
        window.focus(&panel.focus_handle(cx), cx);
        self.preset_panel = Some((key, kind, panel, subscription));
        cx.notify();
    }

    /// Gibt dem offenen Fenster `key` den Fokus, etwa wenn die Liste ihn nicht mehr braucht.
    pub fn focus_window(&self, key: Key, window: &mut Window, cx: &mut Context<Shell>) {
        if let Some(focus) = self.focus.get(&key) {
            window.focus(focus, cx);
        }
    }

    /// Schließt die Liste "Presets", der Fokus geht an ihr Fenster.
    pub fn close_presets(&mut self, window: &mut Window, cx: &mut Context<Shell>) {
        if let Some((key, ..)) = self.preset_panel.take() {
            self.focus_window(key, window, cx);
            cx.notify();
        }
    }

    /// Beginnt den Zug an einem Parameter eines Plugins.
    pub fn start_param_drag(&mut self, drag: ParamDrag) {
        self.param_drag = Some(drag);
    }

    /// Die offenen Fenster, von hinten nach vorn.
    pub fn keys(&self) -> &[Key] {
        self.windows.keys()
    }

    /// Öffnet das Fenster oder holt es nach vorn, und gibt ihm den Fokus.
    pub fn open(&mut self, key: Key, window: &mut Window, cx: &mut Context<Shell>) {
        self.windows.open(key, size_of(window));
        let focus = self
            .focus
            .entry(key)
            .or_insert_with(|| cx.focus_handle())
            .clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Holt das Fenster nach vorn und gibt ihm den Fokus.
    fn raise(&mut self, key: Key, window: &mut Window, cx: &mut Context<Shell>) {
        if self.windows.focus(key) {
            self.focus_window(key, window, cx);
            cx.notify();
        }
    }

    /// Schließt das Fenster. Der Fokus geht an das nächste Fenster, sonst an `fallback`.
    pub fn close(
        &mut self,
        key: Key,
        fallback: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        if self.windows.close(key) {
            self.after_close(&[key], fallback, window, cx);
        }
    }

    /// Räumt nach geschlossenen Fenstern auf und gibt den Fokus weiter.
    pub fn after_close(
        &mut self,
        closed: &[Key],
        fallback: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        for key in closed {
            self.focus.remove(key);
            self.preset_panel.take_if(|(k, ..)| k == key);
            if let Some(tune) = self.knobs.get(key).and_then(|set| set.tune.as_ref()) {
                tune.update(cx, |t, cx| t.clear(cx));
            }
        }
        if self.drag.is_some_and(|d| closed.contains(&d.key)) {
            self.drag = None;
        }
        let next = self.windows.top().and_then(|k| self.focus.get(&k));
        window.focus(next.unwrap_or(fallback), cx);
        cx.notify();
    }

    /// Schließt Fenster, deren Platz nicht mehr belegt ist, und gibt sie zurück. Danach
    /// gehört [`EffectLayer::after_close`] aufgerufen.
    pub fn close_stale(&mut self, project: &Project) -> Vec<Key> {
        self.windows.sync(project)
    }

    /// Die Fenster als Elemente, von hinten nach vorn, und beim Verschieben eine unsichtbare
    /// Fläche über allem, die die Mausbewegung auffängt. `infos` sind die Angaben je offenem
    /// Fenster in der Reihenfolge von [`EffectLayer::keys`].
    pub fn render(
        &self,
        infos: &[(Key, EffectInfo)],
        plugins: &dyn PluginInstances,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Shell>,
    ) -> Vec<AnyElement> {
        let view = size_of(window);
        let mut out = Vec::with_capacity(infos.len() + 1);
        for (key, info) in infos {
            let Some(pos) = self.windows.position(*key, view) else {
                continue;
            };
            let Some(focus) = self.focus.get(key) else {
                continue;
            };
            let fx = self.knobs.get(key).map(|set| (set, &self.values));
            let view = info.instance.and_then(|i| plugins.view(i));
            let open = info.instance.is_some_and(|i| self.presets.contains(&i));
            let width = self.windows.size(*key).0;
            out.push(effect_window(
                *key,
                info,
                (pos, width),
                (focus, self.preset_panel(*key)),
                (fx, view.as_ref(), open),
                theme,
                cx,
            ));
        }
        if self.drag.is_some() || self.param_drag.is_some() {
            out.push(drag_surface(window, cx));
        }
        out
    }

    fn start_drag(&mut self, key: Key, mouse: (f32, f32), window: &Window) {
        if let Some(pos) = self.windows.position(key, size_of(window)) {
            self.drag = Some(Drag {
                key,
                grab: (mouse.0 - pos.0, mouse.1 - pos.1),
            });
        }
    }

    fn drag_to(&mut self, mouse: (f32, f32), window: &Window) {
        if let Some(d) = self.drag {
            let pos = (mouse.0 - d.grab.0, mouse.1 - d.grab.1);
            self.windows.move_to(d.key, pos, size_of(window));
        }
    }
}

/// Größe des Hauptfensters als Paar.
fn size_of(window: &Window) -> (f32, f32) {
    let v = window.viewport_size();
    (f32::from(v.width), f32::from(v.height))
}

fn mouse(p: gpui::Point<gpui::Pixels>) -> (f32, f32) {
    (f32::from(p.x), f32::from(p.y))
}

/// Unsichtbare Fläche über dem ganzen Fenster, solange ein Fenster gezogen wird. Sie sieht
/// Bewegung und Loslassen auch dann, wenn die Maus schneller ist als das Fenster.
fn drag_surface(window: &Window, cx: &mut Context<Shell>) -> AnyElement {
    let view = window.viewport_size();
    deferred(
        anchored()
            .position(point(px(0.0), px(0.0)))
            .anchor(Anchor::TopLeft)
            .child(
                div()
                    .id("effect-drag-surface")
                    .occlude()
                    .w(view.width)
                    .h(view.height)
                    .cursor_grabbing()
                    .on_mouse_move(cx.listener(|shell, e: &MouseMoveEvent, window, cx| {
                        if e.pressed_button == Some(MouseButton::Left) {
                            shell.effects.drag_to(mouse(e.position), window);
                            if let Some(d) = &mut shell.effects.param_drag
                                && let Some(value) = d.to(f32::from(e.position.x))
                            {
                                let (instance, id) = (d.instance, d.id);
                                shell.set_plugin_param(instance, id, value, cx);
                            }
                        } else {
                            // Die Taste wurde außerhalb losgelassen.
                            shell.effects.drag = None;
                            shell.effects.param_drag = None;
                        }
                        cx.notify();
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|shell, _: &MouseUpEvent, _, cx| {
                            shell.effects.drag = None;
                            shell.effects.param_drag = None;
                            cx.notify();
                        }),
                    ),
            ),
    )
    .with_priority(3)
    .into_any_element()
}

/// Ein Effektfenster an der Stelle `pos`: Titelleiste mit Kreuz, darunter der Rumpf.
fn effect_window(
    key: Key,
    info: &EffectInfo,
    (pos, width): ((f32, f32), f32),
    (focus, panel): (&FocusHandle, Option<&Entity<PresetPanel>>),
    (fx, plugin, presets_open): (Option<(&KnobSet, &FxValues)>, Option<&PluginView>, bool),
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let t = *theme;
    let text = Hsla::from(t.text);
    let muted = Hsla::from(t.text_muted);
    let shell = cx.entity();
    let on_bypass = move |_: bool, _: &mut Window, cx: &mut App| {
        shell.update(cx, |shell, cx| shell.effect_bypass(key, cx));
    };
    let close = move |shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
        let fallback = shell.focus_handle().clone();
        shell.effects.close(key, &fallback, window, cx);
    };
    // Bypass und Zurücksetzen in der Titelleiste. Der Klick darauf soll das Fenster nicht
    // ziehen, deshalb hält die Hülle ihn zurück.
    let shell = cx.entity();
    let view = fx.filter(|(set, _)| set.has_simple()).map(|(set, values)| {
        let noted = set.noted(&values.values(key, set.kind), cx);
        let switch = move |on: bool, _: &mut Window, cx: &mut App| {
            shell.update(cx, |shell, cx| shell.set_advanced_effects(on, cx));
        };
        view_switch(set.simple().is_none(), &noted, &t, switch)
    });
    let shell = cx.entity();
    let kinds = info.kind.filter(|_| is_instrument(key)).map(|kind| {
        let at = BUILTIN.iter().position(|k| *k == kind).unwrap_or(0);
        let names = BUILTIN.map(|k| k.name().unwrap_or_default());
        segmented_sized(
            "instrument-kind",
            &names,
            at,
            132.0,
            &t,
            move |at, _, cx| {
                let kind = BUILTIN.get(at).copied().unwrap_or(FxKind::Synth);
                shell.update(cx, |shell, cx| shell.switch_instrument(key, kind, cx));
            },
        )
    });
    let mut header_actions = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(10.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .children(kinds)
        .children(view)
        // Das Instrument der Spur lässt sich weder umgehen noch entfernen.
        .children(
            (!is_instrument(key))
                .then(|| checkbox("effect-bypass", "Bypass", info.bypass, &t, on_bypass)),
        );
    if fx.is_some() {
        let button = |id: &'static str, label: &'static str, on: bool| {
            div()
                .id(format!("{id}-{}-{}", key.0, key.1))
                .debug_selector(move || id.into())
                .flex()
                .items_center()
                .h(px(22.0))
                .px(px(8.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(Hsla::from(if on { t.accent } else { t.border }))
                .bg(Hsla::from(t.control))
                .text_size(px(FONT_CHIP))
                .cursor_pointer()
                .hover(|s| s.border_color(Hsla::from(t.border_strong)))
                .child(label)
        };
        header_actions = header_actions
            .child(
                button("effect-presets", "Presets", panel.is_some()).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |shell, _: &MouseDownEvent, window, cx| {
                        shell.toggle_effect_presets(key, window, cx);
                    }),
                ),
            )
            .child(button("effect-reset", "Zurücksetzen", false).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |shell, _: &MouseDownEvent, _, cx| {
                    shell.reset_effect_params(key, cx);
                }),
            ));
    }
    let title_bar = div()
        .id(format!("effect-title-{}-{}", key.0, key.1))
        .flex()
        .items_center()
        .flex_none()
        .h(px(EFFECT_TITLE_H))
        .pl(px(BODY_PAD))
        .pr(px(6.0))
        .gap(px(6.0))
        .border_b_1()
        .border_color(Hsla::from(t.border))
        .cursor_grab()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |shell, e: &MouseDownEvent, window, cx| {
                shell.effects.raise(key, window, cx);
                shell.effects.start_drag(key, mouse(e.position), window);
                cx.notify();
            }),
        )
        .child(
            // Der Name steht immer ganz da, gekürzt werden nur Spur und Platz.
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(8.0))
                .whitespace_nowrap()
                .text_size(px(FONT_RULER))
                .child(
                    div()
                        .debug_selector(|| "effect-name".into())
                        .flex_none()
                        .font_weight(FontWeight::BOLD)
                        .child(info.effect.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_overflow(TextOverflow::Truncate("…".into()))
                        .text_color(muted)
                        .child(info.place.clone()),
                ),
        )
        .child(header_actions)
        .child(
            div()
                .id(format!("effect-close-{}-{}", key.0, key.1))
                .flex_none()
                .size(px(20.0))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |shell, _: &MouseDownEvent, window, cx| {
                        // Kein Ziehen aus dem Kreuz heraus.
                        cx.stop_propagation();
                        close(shell, window, cx);
                    }),
                )
                .child(icon(Icon::Close).w(px(20.0)).h(px(20.0)).text_color(text)),
        );
    let remove = div()
        .id(format!("effect-remove-{}-{}", key.0, key.1))
        .flex()
        .flex_none()
        .items_center()
        .h(px(24.0))
        .px(px(10.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(Hsla::from(t.border))
        .bg(Hsla::from(t.control))
        .text_size(px(FONT_CHIP))
        .cursor_pointer()
        .hover(|s| s.border_color(Hsla::from(t.border_strong)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |shell, _: &MouseDownEvent, _, cx| {
                shell.effect_remove(key, cx);
            }),
        )
        .child("Entfernen");
    let (content, hint) = match fx {
        // Die Werte erreichen den Klang, bei Spuren und Master: kein Hinweis.
        Some((set, values)) => {
            let note = set.note.clone().filter(|_| set.simple().is_some());
            (
                fx_body(key, set, values, &t, cx),
                note.map(IntoElement::into_any_element),
            )
        }
        None if let Some(instance) = info.instance => (
            plugin_body(key, instance, &info.title, plugin, presets_open, &t, cx),
            None,
        ),
        None => (
            param_labels(&info.effect)
                .iter()
                .fold(
                    div().flex().flex_row().flex_wrap().gap(px(14.0)),
                    |row, label| {
                        row.child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .size(px(KNOB))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(Hsla::from(t.border_strong))
                                        .bg(Hsla::from(t.control)),
                                )
                                .child(
                                    div()
                                        .text_size(px(FONT_SMALL))
                                        .text_color(muted)
                                        .child(*label),
                                ),
                        )
                    },
                )
                .into_any_element(),
            Some(
                small(
                    "Regler folgen, sobald die Engine den Effekt liefert (Spur A).",
                    &t,
                )
                .into_any_element(),
            ),
        ),
    };
    let body = div()
        .flex()
        .flex_col()
        .flex_1()
        .gap(px(fx_look::GAP))
        .p(px(BODY_PAD))
        .child(content)
        .child(footer(hint, (!is_instrument(key)).then_some(remove)));
    // Die Liste hängt unter der Titelleiste und liegt über den Reglern.
    let presets = panel.map(|panel| {
        div()
            .absolute()
            .top(px(EFFECT_TITLE_H))
            .right(px(BODY_PAD))
            .child(panel.clone())
    });
    let panel = div()
        .id(format!("effect-window-{}-{}", key.0, key.1))
        .key_context("EffectWindow")
        .track_focus(focus)
        .occlude()
        .flex()
        .flex_col()
        .w(px(width))
        .rounded(px(POPUP_RADIUS))
        .border_1()
        .border_color(Hsla::from(t.border_strong))
        .bg(Hsla::from(t.panel))
        .shadow_lg()
        .text_color(text)
        .on_key_down(cx.listener(move |shell, e: &KeyDownEvent, window, cx| {
            if e.keystroke.key != "escape" {
                return;
            }
            // Nach dem Laden liegt der Fokus hier, die Liste ist noch offen.
            if shell.effects.preset_panel(key).is_some() {
                shell.effects.close_presets(window, cx);
            } else {
                close(shell, window, cx);
            }
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |shell, _: &MouseDownEvent, window, cx| {
                shell.effects.raise(key, window, cx);
            }),
        )
        .child(title_bar)
        .child(body)
        .children(presets);
    deferred(
        anchored()
            .position(point(px(pos.0), px(pos.1)))
            .anchor(Anchor::TopLeft)
            .child(panel),
    )
    .with_priority(1)
    .into_any_element()
}
