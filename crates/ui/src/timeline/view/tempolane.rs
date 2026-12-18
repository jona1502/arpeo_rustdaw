//! Tempo Spur in der Zeitleiste (ADR 0041): ein Streifen unter der Akkord Spur mit den Punkten
//! der Tempo Karte und den Taktart Wechseln. Doppelklick setzt einen Punkt oder öffnet die
//! Zahleneingabe, Ziehen ändert das Tempo, Alt+Ziehen verschiebt den Punkt, Rechtsklick öffnet
//! das Menü. Die Regeln stehen ohne gpui in [`super::super::tempolane`].
//!
//! Die Ansicht ändert das Projekt der Seite nie selbst: sie spiegelt eine Änderung in ihrer
//! Kopie und meldet [`TimelineEvent::TempoEdit`], der Besitzer wendet sie an und legt sie in die
//! Historie. Ein Zug ist ein Edit beim Loslassen.

use super::*;
use crate::design::TEMPO_LANE_H;
use crate::timeline::canvas::TempoLaneInput;
use crate::timeline::tempolane::{
    Action, Entry, Hit, Scale, TempoDrag, TempoEdit, add_point, apply, bar_at, bpm_input_text, hit,
    in_lane as lane_contains, parse_bpm, point_menu, set_point_bpm, sig_menu, sig_menu_title,
};

/// Breite des Menüs der Tempo Spur.
const TEMPO_MENU_W: f32 = 168.0;

impl TimelineView {
    /// Ob die Tempo Spur gezeigt wird.
    pub fn tempo_lane_on(&self) -> bool {
        self.tempo_on
    }

    /// Schaltet die Spur ein oder aus. Laufende Eingabe, Zug und Menü der Spur enden dabei.
    pub fn set_tempo_lane_on(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.tempo_on != on {
            self.tempo_on = on;
            self.tempo_drag = None;
            if matches!(
                self.editing.as_ref().map(|e| e.target),
                Some(EditSubject::Tempo(_))
            ) {
                self.editing = None;
            }
            if matches!(
                self.menu.as_ref().map(|m| m.target),
                Some(MenuTarget::TempoPoint(_) | MenuTarget::TempoSig(_))
            ) {
                self.menu = None;
            }
            self.scroll_y = self.clamped_scroll(self.scroll_y);
            cx.notify();
        }
    }

    /// Schaltet die Spur um (Befehl "Tempo Spur anzeigen").
    pub fn toggle_tempo_lane(&mut self, cx: &mut Context<Self>) {
        self.set_tempo_lane_on(!self.tempo_on, cx);
    }

    /// Obere Kante der Spur lokal zur Zeitleiste.
    pub(super) fn tempo_lane_top(&self) -> f32 {
        self.header_h() - self.master_lane_h - TEMPO_LANE_H
    }

    /// Ob ein Punkt bei `y` in der sichtbaren Tempo Spur liegt.
    pub(super) fn is_tempo_lane(&self, y: f32) -> bool {
        self.tempo_on && lane_contains(y, self.header_h(), self.master_lane_h)
    }

    /// Der Maßstab der Anzeige: der des laufenden Zugs, sonst der der Karte.
    fn tempo_scale(&self) -> Scale {
        self.tempo_drag
            .as_ref()
            .map_or_else(|| Scale::for_map(&self.project.tempo_map), TempoDrag::scale)
    }

    /// Spiegelt die neue Karte in der eigenen Kopie des Projekts und meldet den Edit.
    fn emit_tempo(&mut self, after: rustdaw_model::TempoMap, cx: &mut Context<Self>) {
        let edit = TempoEdit {
            before: self.project.tempo_map.clone(),
            after,
        };
        edit.apply_project(Arc::make_mut(&mut self.project));
        cx.emit(TimelineEvent::TempoEdit(Box::new(edit)));
    }

    /// Mausdruck in der Spur. Ein Punkt beginnt einen Zug (Doppelklick: Zahleneingabe), ein
    /// Doppelklick ins Leere setzt einen Punkt, ein einfacher Klick ins Leere setzt den Kopf.
    pub(super) fn on_tempo_down(
        &mut self,
        event: &MouseDownEvent,
        x: f32,
        y: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ly = y - self.tempo_lane_top();
        let map = &self.project.tempo_map;
        let scale = Scale::for_map(map);
        match hit(map, &self.viewport, &scale, x, ly) {
            Hit::Point(tick) if event.click_count >= 2 => {
                self.tempo_drag = None;
                self.begin_edit(EditSubject::Tempo(tick), window, cx);
            }
            Hit::Point(tick) => {
                self.tempo_drag = TempoDrag::begin(map, tick, x, ly, &self.viewport);
            }
            Hit::Sig(bar) if event.click_count >= 2 => {
                self.menu = Some(Menu {
                    at: event.position,
                    target: MenuTarget::TempoSig(bar),
                });
            }
            Hit::Sig(_) => {}
            Hit::None if event.click_count >= 2 => {
                if let Some(after) = add_point(&self.project, self.snap, &self.viewport, x) {
                    self.emit_tempo(after, cx);
                }
            }
            Hit::None => {
                let tick = self.ruler_tick(x, event.modifiers.alt);
                cx.emit(TimelineEvent::Seek(tick));
            }
        }
    }

    /// Rechtsklick in der Spur: Menü des Punkts, des Taktart Markers oder der Taktart am Takt
    /// unter dem Zeiger.
    pub(super) fn on_tempo_right(&mut self, event: &MouseDownEvent, x: f32, y: f32) {
        let ly = y - self.tempo_lane_top();
        let map = &self.project.tempo_map;
        let scale = Scale::for_map(map);
        let target = match hit(map, &self.viewport, &scale, x, ly) {
            Hit::Point(tick) => MenuTarget::TempoPoint(tick),
            Hit::Sig(bar) => MenuTarget::TempoSig(bar),
            Hit::None if x.is_finite() => MenuTarget::TempoSig(bar_at(map, &self.viewport, x)),
            Hit::None => return,
        };
        self.menu = Some(Menu {
            at: event.position,
            target,
        });
    }

    /// Mausbewegung während des Zugs.
    pub(super) fn on_tempo_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            // Die Taste wurde außerhalb losgelassen, ohne dass wir es erfuhren.
            self.finish_tempo_drag(cx);
            return;
        }
        let (x, y) = self.local(event.position);
        let ly = y - self.tempo_lane_top();
        let Some(drag) = self.tempo_drag.as_mut() else {
            return;
        };
        drag.update(
            &self.project,
            self.snap,
            &self.viewport,
            x,
            ly,
            event.modifiers.alt,
        );
        cx.notify();
    }

    /// Beendet den Zug und meldet ihn als einen Edit, falls sich etwas geändert hat.
    pub(super) fn finish_tempo_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.tempo_drag.take() {
            if let Some(after) = drag.finish() {
                self.emit_tempo(after, cx);
            }
            cx.notify();
        }
    }

    /// Escape: bricht einen laufenden Zug ab. `true`, wenn einer lief.
    pub(super) fn cancel_tempo_drag(&mut self) -> bool {
        self.tempo_drag.take().is_some()
    }

    /// Text für die Zahleneingabe am Punkt bei `tick`.
    pub(super) fn tempo_input_text(&self, tick: Tick) -> String {
        bpm_input_text(self.project.tempo_map.tempo_at(tick))
    }

    /// Übernimmt die Zahleneingabe für den Punkt bei `tick`. Unsinn ändert nichts.
    pub(super) fn commit_tempo_text(&mut self, tick: Tick, text: &str, cx: &mut Context<Self>) {
        if let Some(bpm) = parse_bpm(text)
            && let Some(after) = set_point_bpm(&self.project.tempo_map, tick, bpm)
        {
            self.emit_tempo(after, cx);
        }
    }

    /// Ort der Zahleneingabe am Punkt bei `tick`: (x, y, Breite, Höhe).
    pub(super) fn tempo_input_rect(&self, tick: Tick) -> (f32, f32, f32, f32) {
        let x = self.viewport.tick_to_x(tick) as f32;
        ((x - 32.0).max(0.0), self.tempo_lane_top() + 4.0, 64.0, 22.0)
    }

    /// Was die Zeichnung der Spur braucht: die Karte (beim Zug die Vorschau).
    pub(super) fn tempo_input(&self) -> Option<TempoLaneInput> {
        self.tempo_on.then(|| TempoLaneInput {
            map: self
                .tempo_drag
                .as_ref()
                .map_or_else(|| self.project.tempo_map.clone(), TempoDrag::preview),
            scale: self.tempo_scale(),
            active: self.tempo_drag.as_ref().map(|d| d.current().0),
            top: self.tempo_lane_top(),
        })
    }

    /// Wählt einen Eintrag im Menü.
    fn on_tempo_menu(&mut self, action: Action, cx: &mut Context<Self>) {
        self.menu = None;
        if let Some(after) = apply(&self.project.tempo_map, action) {
            self.emit_tempo(after, cx);
        }
        cx.notify();
    }

    /// Das Menü eines Punkts oder einer Taktart.
    pub(super) fn render_tempo_menu(
        &self,
        at: Point<Pixels>,
        target: MenuTarget,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        let map = &self.project.tempo_map;
        let (title, entries): (Option<String>, Vec<Entry>) = match target {
            MenuTarget::TempoPoint(tick) => (None, point_menu(map, tick)),
            MenuTarget::TempoSig(bar) => (Some(sig_menu_title(bar)), sig_menu(map, bar)),
            _ => (None, Vec::new()),
        };
        let mut panel = div()
            .w(px(TEMPO_MENU_W))
            .py(px(4.0))
            .bg(Hsla::from(t.panel))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .rounded(px(6.0));
        if let Some(title) = title {
            panel = panel.child(
                div()
                    .px(px(10.0))
                    .h(px(MENU_ROW_H))
                    .flex()
                    .items_center()
                    .text_size(px(FONT_SMALL))
                    .text_color(Hsla::from(t.text_muted))
                    .child(title),
            );
        }
        for (ix, entry) in entries.into_iter().enumerate() {
            let mark = if entry.checked { "\u{2713} " } else { "    " };
            let action = entry.action;
            let mut row = div()
                .id(("tempo-menu", ix))
                .flex()
                .items_center()
                .h(px(MENU_ROW_H))
                .px(px(10.0))
                .whitespace_nowrap()
                .text_size(px(FONT_LABEL));
            row = if entry.enabled {
                row.text_color(Hsla::from(t.text))
                    .hover(|s| s.bg(Hsla::from(t.control)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.on_tempo_menu(action, cx);
                        }),
                    )
            } else {
                row.text_color(Hsla::from(t.text_muted))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            };
            panel = panel.child(row.child(format!("{mark}{}", entry.label)));
        }
        menu_at(at, panel)
    }
}
