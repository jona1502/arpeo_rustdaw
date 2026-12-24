//! MIDI Learn in der Shell (ADR 0071): das Menü "MIDI zuweisen", das Lernen mit seinem Hinweis
//! und das Führen der Regler.
//!
//! Die Logik steht ohne gpui in [`crate::midi_learn`]. Ein Controller geht denselben Weg wie die
//! Maus: Pegel und Pan über das Projekt der Song Seite, Effekte über `set_inspector_param`,
//! Plugins über `set_plugin_param`, alle mit der Aufnahme von Automation davor.

use std::collections::HashMap;

use gpui::{AnyElement, Pixels, Point, anchored};
use rustdaw_model::AutoTarget;

use super::*;
use crate::assets::FONT_FAMILY;
use crate::design::{
    FIELD_RADIUS, FONT_CHIP, FONT_SMALL, INSERT_MENU_ITEM_H, INSERT_MENU_PAD_X, TITLEBAR_H,
    TRANSPORT_H,
};
use crate::layer;
use crate::midi_learn::{
    ControlMove, ControlTarget, Learn, MidiControl, MidiMap, Pickup, level_at, level_frac, pan_at,
    pan_frac,
};
use crate::timeline::plugin_params::ParamRange;

/// So lange kann ein Plugin nach dem Setzen noch seinen alten Wert melden.
const PLUGIN_LAG: Duration = Duration::from_millis(300);
/// Breite des Menüs in Pixeln.
const MENU_W: f32 = 190.0;

/// Zuweisungen, Lernen und laufende Bewegungen.
#[derive(Default)]
pub(super) struct MidiLearn {
    map: MidiMap,
    /// Zählt jede Änderung der Zuweisungen, für die Marke "ungespeichert".
    revision: u64,
    /// Wo die Controller stehen. Fehlt ein Eintrag, muss der Controller seinen Regler erst
    /// abholen: so ist es immer, sobald der Shell Werte entgangen sein können.
    pickups: HashMap<MidiControl, Pickup>,
    /// Der MIDI Eingang, zu dem `pickups` gehört.
    epoch: u64,
    /// Das offene Menü: Regler und Stelle des Rechtsklicks.
    menu: Option<(ControlTarget, Point<Pixels>)>,
    /// Der Regler, der auf einen Controller wartet.
    learning: Option<ControlTarget>,
    /// Was sich seit dem Beginn des Lernens bewegt hat.
    learn: Learn,
    /// Fängt Escape ab, solange Menü oder Lernen offen sind, egal wo der Fokus liegt.
    keys: Option<Subscription>,
    /// Was der MIDI Eingang zuletzt an Ansprüchen bekam.
    claimed: (Vec<MidiControl>, bool),
}

/// Ruft bei einem Rechtsklick auf `el` in der Ansicht `V` die Funktion `open` mit dem Regler
/// `target` und der Stelle auf.
pub(crate) fn midi_click<V: 'static, E: InteractiveElement>(
    el: E,
    target: ControlTarget,
    cx: &mut Context<V>,
    open: impl Fn(&mut V, ControlTarget, Point<Pixels>, &mut Context<V>) + 'static,
) -> E {
    el.debug_selector(|| {
        let view = std::any::type_name::<V>();
        format!("{}:{target:?}", view.rsplit("::").next().unwrap_or(view))
    })
    .on_mouse_down(
        MouseButton::Right,
        cx.listener(move |view, e: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            open(view, target, e.position, cx);
        }),
    )
}

/// Wie [`midi_click`] in einer Ansicht der Shell selbst.
pub(crate) fn with_midi_menu<E: InteractiveElement>(
    el: E,
    target: ControlTarget,
    cx: &mut Context<Shell>,
) -> E {
    midi_click(el, target, cx, Shell::open_midi_menu)
}

impl Shell {
    /// Öffnet das Menü des Reglers `target` an der Stelle `at`.
    pub(crate) fn open_midi_menu(
        &mut self,
        target: ControlTarget,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.midi_learn.menu = Some((target, at));
        self.watch_midi_escape(cx);
        cx.notify();
    }

    /// Der Regler, dessen Menü offen ist.
    #[cfg(test)]
    pub(super) fn midi_menu_target(&self) -> Option<ControlTarget> {
        self.midi_learn.menu.map(|(target, _)| target)
    }

    fn close_midi_menu(&mut self, cx: &mut Context<Self>) {
        self.midi_learn.menu = None;
        self.watch_midi_escape(cx);
        cx.notify();
    }

    /// Wartet auf den nächsten bewegten Controller für `target`.
    pub(super) fn start_midi_learn(&mut self, target: ControlTarget, cx: &mut Context<Self>) {
        // Was schon bewegt wurde, gilt noch den alten Zuweisungen.
        self.midi_tick(Instant::now(), cx);
        self.midi_learn.menu = None;
        self.midi_learn.learning = Some(target);
        let pickups = self.midi_learn.pickups.iter();
        self.midi_learn.learn = Learn::new(pickups.filter_map(|(&c, p)| Some((c, p.last()?))));
        self.watch_midi_escape(cx);
        self.sync_midi_claims(cx);
        cx.notify();
    }

    /// Bricht das Lernen ab, die Zuweisungen bleiben.
    fn stop_midi_learn(&mut self, cx: &mut Context<Self>) {
        self.midi_learn.learning = None;
        self.watch_midi_escape(cx);
        self.sync_midi_claims(cx);
        cx.notify();
    }

    /// Escape schließt das Menü oder bricht das Lernen ab, bevor es ein Fenster erreicht.
    fn watch_midi_escape(&mut self, cx: &mut Context<Self>) {
        let open = self.midi_learn.menu.is_some() || self.midi_learn.learning.is_some();
        if open == self.midi_learn.keys.is_some() {
            return;
        }
        let shell = cx.weak_entity();
        self.midi_learn.keys = open.then(|| {
            cx.intercept_keystrokes(move |event, _, cx| {
                if event.keystroke.key != "escape" {
                    return;
                }
                cx.stop_propagation();
                shell
                    .update(cx, |shell, cx| {
                        if shell.midi_learn.menu.is_some() {
                            shell.close_midi_menu(cx);
                        } else {
                            shell.stop_midi_learn(cx);
                            shell.midi_say("MIDI Zuweisung abgebrochen".to_owned(), cx);
                        }
                    })
                    .ok();
            })
        });
    }

    fn midi_say(&mut self, text: String, cx: &mut Context<Self>) {
        self.status = Some((text.into(), Instant::now()));
        cx.notify();
    }

    fn midi_label(&self, target: ControlTarget, cx: &App) -> Option<String> {
        target.label(self.song_page.read(cx).project(), |instance, id| {
            let view = self.plugin_instances.view(instance)?;
            let param = view.params.iter().find(|p| p.id == id)?;
            Some(param.name.clone())
        })
    }

    /// Meldet dem MIDI Eingang, welche Controller der Oberfläche gehören. Ruhende Zuweisungen
    /// (gelöschte Spur) geben ihren Controller an das Instrument zurück.
    fn sync_midi_claims(&mut self, cx: &App) {
        let live = self
            .midi_learn
            .map
            .existing(self.song_page.read(cx).project());
        let controls = live.entries().iter().map(|&(c, _)| c).collect();
        let claims = (controls, self.midi_learn.learning.is_some());
        if claims != self.midi_learn.claimed {
            self.state.claim_controls(&claims.0, claims.1);
            // Ab hier gehen die Werte der übrigen an das Instrument.
            self.midi_learn
                .pickups
                .retain(|control, _| claims.0.contains(control));
            self.midi_learn.claimed = claims;
        }
    }

    /// Verbindet `control` mit `target` und meldet es.
    fn assign_midi(&mut self, moved: ControlMove, target: ControlTarget, cx: &mut Context<Self>) {
        let ControlMove { control, value } = moved;
        let old = self
            .midi_learn
            .map
            .target_of(control)
            .filter(|&old| old != target);
        let old = old.and_then(|old| self.midi_label(old, cx));
        let name = self.midi_label(target, cx).unwrap_or_default();
        self.midi_learn.map.assign(control, target);
        self.midi_learn.revision += 1;
        // Der Regler springt nicht: der Controller muss seinen Wert erst kreuzen.
        self.midi_learn.pickups.insert(control, Pickup::at(value));
        let mut text = format!("{control} steuert {name}");
        if let Some(old) = old {
            text.push_str(&format!(", nicht mehr {old}"));
        }
        self.midi_say(text, cx);
    }

    fn release_midi(&mut self, target: ControlTarget, cx: &mut Context<Self>) {
        if self.midi_learn.map.release(target) {
            self.midi_learn.revision += 1;
            self.sync_midi_claims(cx);
            let name = self.midi_label(target, cx).unwrap_or_default();
            self.midi_say(format!("MIDI Zuweisung gelöst: {name}"), cx);
        }
        self.close_midi_menu(cx);
    }

    /// Ein Takt des Timers: lernen oder die bewegten Controller an ihre Regler geben, ruhende
    /// Bewegungen ins Undo.
    pub(super) fn midi_tick(&mut self, now: Instant, cx: &mut Context<Self>) {
        self.sync_midi_claims(cx);
        let epoch = self.state.controls_epoch();
        if epoch != self.midi_learn.epoch {
            self.midi_learn.epoch = epoch;
            self.midi_learn.pickups.clear();
            self.midi_learn.learn = Learn::default();
        }
        let moves = self.state.take_controls();
        if let Some(target) = self.midi_learn.learning {
            // Beim Lernen führt niemand seinen Regler, die Werte sind verloren.
            for moved in &moves {
                self.midi_learn.pickups.remove(&moved.control);
            }
            if !target.exists(self.song_page.read(cx).project()) {
                self.stop_midi_learn(cx);
            } else if let Some(moved) = self.midi_learn.learn.pick(&moves) {
                self.assign_midi(moved, target, cx);
                self.stop_midi_learn(cx);
            }
        } else {
            for moved in moves {
                self.apply_control(moved, now, cx);
            }
        }
        self.state.finish_idle_gestures(now);
    }

    fn apply_control(&mut self, moved: ControlMove, now: Instant, cx: &mut Context<Self>) {
        let ControlMove { control, value } = moved;
        let target = self.midi_learn.map.target_of(control);
        let reached = target.and_then(|t| Some((t, self.midi_frac(t, cx)?)));
        let Some((target, current)) = reached else {
            self.midi_learn.pickups.remove(&control);
            return;
        };
        let lag = match target {
            ControlTarget::Plugin { .. } => PLUGIN_LAG,
            _ => Duration::ZERO,
        };
        let pickup = self.midi_learn.pickups.entry(control).or_default();
        if !pickup.follow(value, current, now, lag) {
            return;
        }
        self.set_midi_target(target, value, now, cx);
        if let Some(current) = self.midi_frac(target, cx)
            && let Some(pickup) = self.midi_learn.pickups.get_mut(&control)
        {
            pickup.wrote(current, now);
        }
    }

    /// Der Stand des Reglers als Anteil 0 bis 1, `None`, wenn es ihn gerade nicht gibt.
    fn midi_frac(&self, target: ControlTarget, cx: &App) -> Option<f32> {
        let project = self.song_page.read(cx).project();
        if !target.exists(project) {
            return None;
        }
        match target {
            ControlTarget::TrackVolume(id) => Some(level_frac(project.track(id)?.volume_db)),
            ControlTarget::TrackPan(id) => Some(pan_frac(project.track(id)?.pan)),
            ControlTarget::MasterVolume => Some(level_frac(self.chrome.master_db)),
            ControlTarget::Effect { key, kind, index } => {
                let param = kind.param(index)?;
                let values = self.effects.values().values(key, kind);
                let value = values.get(index).copied();
                Some(param.frac_of(value.unwrap_or_else(|| param.default_value())))
            }
            ControlTarget::Plugin { instance, param } => {
                let view = self.plugin_instances.view(instance)?;
                let param = view.params.iter().find(|p| p.id == param)?;
                Some(ParamRange::of(param).frac(param.value))
            }
        }
    }

    fn set_midi_target(
        &mut self,
        target: ControlTarget,
        frac: f32,
        now: Instant,
        cx: &mut Context<Self>,
    ) {
        match target {
            ControlTarget::TrackVolume(id) => {
                let to = level_at(frac);
                let from = self.song_page.read(cx).project().track(id);
                let Some((name, from)) = from
                    .map(|t| (t.name.clone(), t.volume_db))
                    .filter(|&(_, from)| from != to)
                else {
                    return;
                };
                self.rec_control(AutoTarget::TrackVolume(id), level_frac(to), cx);
                self.edit_midi_track(id, cx, |t| t.volume_db = to);
                self.state.gestures.note(target, &name, from, to, now);
            }
            ControlTarget::TrackPan(id) => {
                let to = pan_at(frac);
                let from = self.song_page.read(cx).project().track(id);
                let Some((name, from)) = from
                    .map(|t| (t.name.clone(), t.pan))
                    .filter(|&(_, from)| from != to)
                else {
                    return;
                };
                self.rec_control(AutoTarget::TrackPan(id), pan_frac(to), cx);
                self.edit_midi_track(id, cx, |t| t.pan = to);
                self.state.gestures.note(target, &name, from, to, now);
            }
            ControlTarget::MasterVolume => self.set_master_db(level_at(frac), cx),
            ControlTarget::Effect { key, kind, index } => {
                if let Some(param) = kind.param(index) {
                    self.set_inspector_param(key, kind, index, param.value_at(frac), cx);
                    cx.notify();
                }
            }
            ControlTarget::Plugin { instance, param } => {
                let range = self.plugin_instances.view(instance).and_then(|view| {
                    let param = view.params.iter().find(|p| p.id == param)?;
                    Some(ParamRange::of(param))
                });
                if let Some(range) = range {
                    self.set_plugin_param(instance, param, range.value_at(frac), cx);
                }
            }
        }
    }

    fn edit_midi_track(
        &mut self,
        id: TrackId,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut rustdaw_model::Track),
    ) {
        self.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |p| p.track_mut(id).map(change));
        });
        cx.notify();
    }

    /// Die Zuweisungen für die Datei: nur die, deren Regler es gibt. Die Kennung einer
    /// gelöschten Spur kann nach dem Öffnen eine andere Spur meinen.
    pub(super) fn midi_map(&self, cx: &App) -> MidiMap {
        self.midi_learn
            .map
            .existing(self.song_page.read(cx).project())
    }

    /// Zählt Änderungen der Zuweisungen.
    pub(super) fn midi_revision(&self) -> u64 {
        self.midi_learn.revision
    }

    /// Ein anderes Projekt: `map` gilt, Lernen und Menü enden.
    pub(super) fn set_midi_map(&mut self, map: MidiMap, cx: &mut Context<Self>) {
        let revision = self.midi_learn.revision + 1;
        let claimed = std::mem::take(&mut self.midi_learn.claimed);
        self.midi_learn = MidiLearn {
            map,
            revision,
            claimed,
            ..MidiLearn::default()
        };
        self.sync_midi_claims(cx);
    }

    /// Das offene Menü eines Reglers.
    pub(super) fn midi_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme;
        let (target, at) = self.midi_learn.menu?;
        let assigned = self.midi_learn.map.control_of(target);
        let row = || {
            div()
                .flex()
                .items_center()
                .h(px(INSERT_MENU_ITEM_H))
                .px(px(INSERT_MENU_PAD_X))
        };
        let item = |id: &'static str, label: &'static str| {
            row()
                .id(id)
                .cursor_pointer()
                .hover(|s| s.bg(Hsla::from(t.control)))
                .child(label)
        };
        let panel = div()
            .flex()
            .flex_col()
            .w(px(MENU_W))
            .py_1()
            .occlude()
            .rounded(px(FIELD_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .bg(Hsla::from(t.panel))
            // Aufgeschobene Elemente erben die Schrift der Oberfläche nicht.
            .font_family(FONT_FAMILY)
            .text_size(px(FONT_CHIP))
            .text_color(Hsla::from(t.text))
            .on_mouse_down_out(cx.listener(|shell, _: &MouseDownEvent, _, cx| {
                shell.close_midi_menu(cx);
            }))
            .children(assigned.map(|control| {
                row()
                    .text_size(px(FONT_SMALL))
                    .text_color(Hsla::from(t.text_muted))
                    .child(control.to_string())
            }))
            .child(
                item("midi-assign", "MIDI zuweisen")
                    .debug_selector(|| "midi-assign".into())
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.start_midi_learn(target, cx);
                    })),
            )
            .children(assigned.map(|_| {
                item("midi-release", "Zuweisung lösen")
                    .debug_selector(|| "midi-release".into())
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.release_midi(target, cx);
                    }))
            }));
        Some(
            deferred(
                anchored()
                    .position(at)
                    .anchor(gpui::Anchor::TopLeft)
                    .snap_to_window_with_margin(px(8.0))
                    .child(panel),
            )
            .with_priority(layer::MENU)
            .into_any_element(),
        )
    }

    /// Der Hinweis, solange gelernt wird, oben in der Mitte über allen Fenstern der Effekte.
    pub(super) fn midi_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme;
        let name = self.midi_label(self.midi_learn.learning?, cx)?;
        let banner = div()
            .id("midi-learning")
            .debug_selector(|| "midi-learning".into())
            .flex()
            .items_center()
            .gap(px(12.0))
            .px(px(12.0))
            .py(px(6.0))
            .occlude()
            .rounded(px(FIELD_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.accent))
            .bg(Hsla::from(t.panel))
            .font_family(FONT_FAMILY)
            .text_size(px(FONT_CHIP))
            .text_color(Hsla::from(t.text))
            .child(format!("Regler am MIDI Gerät bewegen für {name}"))
            .child(
                div()
                    .id("midi-cancel")
                    .debug_selector(|| "midi-cancel".into())
                    .px(px(8.0))
                    .py(px(2.0))
                    .rounded(px(FIELD_RADIUS))
                    .bg(Hsla::from(t.control))
                    .cursor_pointer()
                    .child("Abbrechen (Esc)")
                    .on_click(cx.listener(|shell, _, _, cx| shell.stop_midi_learn(cx))),
            );
        Some(
            deferred(
                div()
                    .absolute()
                    .top(px(TITLEBAR_H + TRANSPORT_H + 8.0))
                    .left_0()
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(banner),
            )
            .with_priority(layer::MENU)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests;
