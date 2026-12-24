//! Automation Zeilen in der Zeitleiste (ADR 0040): ein Klick ins Leere setzt einen Punkt,
//! Ziehen verschiebt Punkte (Zeit mit Raster, Umschalt ohne, Wert frei), ein Rahmen wählt
//! mehrere, Entf löscht, Rechtsklick wählt die Kurvenform des Segments, Alt+Ziehen im Segment
//! biegt es. Die Regeln stehen ohne gpui in [`super::super::autolane`].
//!
//! Die Ansicht ändert das Projekt nie selbst: sie hält die Vorschau des Zugs und meldet beim
//! Loslassen genau ein [`TimelineEvent::LaneEdit`]. Der Besitzer wendet es an und gibt der
//! Ansicht den neuen Stand.

use super::*;
use crate::song::wiring::is_lane_row;
use crate::timeline::autolane::{
    self as lane_logic, Action, BendDrag, Entry, Marquee as LaneMarquee, PointDrag, add_point,
    apply, click_selection, delete_points, menu, value_y, y_value,
};
use crate::timeline::canvas::{LaneInput, LaneTip};
use crate::timeline::geometry::{row_at, row_top};
use crate::timeline::lane_target::{LaneOwner, describe, normalize_steps, owner_of};
use rustdaw_model::AutoLane;

/// Breite des Menüs einer Automation Zeile.
const LANE_MENU_W: f32 = 156.0;

/// Eine Automation Zeile unter dem Zeiger.
pub(super) struct LaneRow {
    /// Obere Kante lokal zur Zeitleiste.
    top: f32,
    /// Höhe der Zeile.
    h: f32,
    /// Die Lane, `None` bei der Zeile "+ Lane".
    lane: Option<AutoLane>,
    /// Der Besitzer der Lane: eine Spur oder der Master.
    owner: Option<LaneOwner>,
}

/// Was der laufende Zug tut.
enum Gesture {
    /// Punkte verschieben. `collapse` ist der Punkt, auf den die Auswahl schrumpft, wenn der
    /// Klick ohne Zug endet.
    Points {
        drag: PointDrag,
        collapse: Option<Tick>,
    },
    /// Ein Segment biegen.
    Bend(BendDrag),
    /// Rahmen aufziehen. Ohne Zug wird beim Loslassen ein Punkt gesetzt. `extend` hält die
    /// bisherige Auswahl.
    Marquee { frame: LaneMarquee, extend: bool },
}

/// Ein laufender Zug in einer Lane.
pub(super) struct LaneDrag {
    owner: LaneOwner,
    /// Die Lane vor dem Zug, `before` des Edits.
    before: AutoLane,
    gesture: Gesture,
}

impl LaneDrag {
    /// Die Lane, an der gezogen wird.
    pub(super) fn lane(&self) -> LaneId {
        self.before.id
    }
}

impl TimelineView {
    /// Die Zeile der Zeitleiste bei `y` (lokal), wenn sie eine Automation Zeile ist.
    pub(super) fn lane_row_at(&self, y: f32) -> Option<LaneRow> {
        let header = self.header_h();
        if !y.is_finite() || y < header {
            return None;
        }
        let index = row_at(
            y - header,
            self.project.tracks.len(),
            &*self.rows,
            self.scroll_y,
        )?;
        let track = self.project.tracks.get(index)?;
        if !is_lane_row(track.id) {
            return None;
        }
        let lane = track.lanes.first().cloned();
        let owner = lane.as_ref().map(|l| owner_of(l.target));
        Some(LaneRow {
            top: header + row_top(index, &*self.rows, self.scroll_y),
            h: (&*self.rows).height(index),
            lane,
            owner,
        })
    }

    /// Die Zeile (obere Kante, Höhe) der Lane `lane`, wie sie jetzt liegt.
    fn lane_row_of(&self, lane: LaneId) -> Option<(f32, f32)> {
        let header = self.header_h();
        let index = self
            .project
            .tracks
            .iter()
            .position(|t| is_lane_row(t.id) && t.lanes.iter().any(|l| l.id == lane))?;
        Some((
            header + row_top(index, &*self.rows, self.scroll_y),
            (&*self.rows).height(index),
        ))
    }

    /// Die gewählten Punkte der Lane.
    fn lane_selection(&self, lane: LaneId) -> Vec<Tick> {
        self.lane_sel
            .as_ref()
            .filter(|(l, _)| *l == lane)
            .map(|(_, t)| t.clone())
            .unwrap_or_default()
    }

    /// Lässt aus der Wahl weg, was es im Projekt nicht mehr gibt (nach einem neuen Stand).
    pub(super) fn retain_lane_selection(&mut self) {
        let Some((lane, ticks)) = self.lane_sel.as_mut() else {
            return;
        };
        let points: Option<Vec<Tick>> = self
            .project
            .tracks
            .iter()
            .filter(|t| is_lane_row(t.id))
            .flat_map(|t| &t.lanes)
            .find(|l| l.id == *lane)
            .map(|l| l.points.iter().map(|p| p.tick).collect());
        match points {
            Some(points) => ticks.retain(|t| points.contains(t)),
            None => self.lane_sel = None,
        }
    }

    /// Meldet die Änderung der Lane als einen Edit.
    ///
    /// Eine gestufte Lane (Mute, Schalter, Wahl) bekommt dabei auf jedem Punkt eine Stufe und
    /// `Hold`. Ändert sich dadurch nichts mehr, wird auch nichts gemeldet.
    fn emit_lane(
        &mut self,
        owner: LaneOwner,
        before: AutoLane,
        after: AutoLane,
        cx: &mut Context<Self>,
    ) {
        let after = normalize_steps(&self.project, &self.plugin_params, &after);
        if after == before {
            return;
        }
        cx.emit(TimelineEvent::LaneEdit(Box::new(LaneEdit {
            owner,
            before,
            after,
        })));
    }

    /// Mausdruck in einer Automation Zeile.
    pub(super) fn on_lane_down(&mut self, event: &MouseDownEvent, row: LaneRow, x: f32, y: f32) {
        let (Some(lane), Some(owner)) = (row.lane, row.owner) else {
            return;
        };
        if !x.is_finite() {
            return;
        }
        let ly = y - row.top;
        let extend = event.modifiers.shift || event.modifiers.control;
        let current = self.lane_selection(lane.id);
        let gesture = match lane_logic::hit(&lane, &self.viewport, row.h, x, ly) {
            lane_logic::Hit::Point(tick) => {
                let (selection, selected) = click_selection(&current, tick, extend);
                self.lane_sel = Some((lane.id, selection.clone()));
                if !selected {
                    return;
                }
                let collapse = (!extend && selection.len() > 1).then_some(tick);
                let Some(drag) =
                    PointDrag::begin(&lane, &selection, tick, &self.viewport, row.h, (x, ly))
                else {
                    return;
                };
                Gesture::Points { drag, collapse }
            }
            lane_logic::Hit::Segment(tick) if event.modifiers.alt => {
                match BendDrag::begin(&lane, tick, ly) {
                    Some(bend) => Gesture::Bend(bend),
                    None => self.begin_lane_marquee(lane.id, extend, current, x, ly),
                }
            }
            lane_logic::Hit::Segment(_) | lane_logic::Hit::None => {
                self.begin_lane_marquee(lane.id, extend, current, x, ly)
            }
        };
        self.lane_drag = Some(LaneDrag {
            owner,
            before: lane,
            gesture,
        });
    }

    fn begin_lane_marquee(
        &mut self,
        lane: LaneId,
        extend: bool,
        current: Vec<Tick>,
        x: f32,
        ly: f32,
    ) -> Gesture {
        if !extend {
            self.lane_sel = Some((lane, Vec::new()));
        }
        Gesture::Marquee {
            frame: LaneMarquee::begin((x, ly), if extend { current } else { Vec::new() }),
            extend,
        }
    }

    /// Mausbewegung während eines Zugs in einer Lane.
    pub(super) fn on_lane_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            // Die Taste wurde außerhalb losgelassen, ohne dass wir es erfuhren.
            self.finish_lane_drag(event.modifiers.shift, cx);
            return;
        }
        let (x, y) = self.local(event.position);
        let Some(lane) = self.lane_drag.as_ref().map(LaneDrag::lane) else {
            return;
        };
        let Some((top, _)) = self.lane_row_of(lane) else {
            return;
        };
        let ly = y - top;
        let Some(drag) = self.lane_drag.as_mut() else {
            return;
        };
        match &mut drag.gesture {
            Gesture::Points { drag, .. } => drag.update(
                &self.project,
                self.snap,
                event.modifiers.shift,
                &self.viewport,
                (x, ly),
            ),
            Gesture::Bend(bend) => bend.update(ly),
            Gesture::Marquee { frame, .. } => frame.update((x, ly)),
        }
        cx.notify();
    }

    /// Beendet den Zug. Meldet einen Edit, wenn sich die Lane geändert hat. `free` ist Umschalt
    /// beim Loslassen: ein Klick setzt den Punkt dann ohne Raster.
    pub(super) fn finish_lane_drag(&mut self, free: bool, cx: &mut Context<Self>) {
        let Some(LaneDrag {
            owner,
            before,
            gesture,
        }) = self.lane_drag.take()
        else {
            return;
        };
        match gesture {
            Gesture::Points { drag, collapse } => {
                if let Some(after) = drag.finish() {
                    self.lane_sel = Some((before.id, drag.selection()));
                    self.emit_lane(owner, before, after, cx);
                } else if !drag.moved()
                    && let Some(tick) = collapse
                {
                    self.lane_sel = Some((before.id, vec![tick]));
                }
            }
            Gesture::Bend(bend) => {
                if let Some(after) = bend.finish() {
                    self.emit_lane(owner, before, after, cx);
                }
            }
            Gesture::Marquee { frame, extend } => {
                let Some((_, h)) = self.lane_row_of(before.id) else {
                    cx.notify();
                    return;
                };
                if frame.moved() {
                    let ticks = frame.selection(&before, &self.viewport, h, extend);
                    self.lane_sel = Some((before.id, ticks));
                } else {
                    let (x, ly) = {
                        let (l, t, ..) = frame.bounds();
                        (l, t)
                    };
                    if let Some((after, tick)) = add_point(
                        &before,
                        &self.project,
                        self.snap,
                        free,
                        &self.viewport,
                        h,
                        (x, ly),
                    ) {
                        self.lane_sel = Some((before.id, vec![tick]));
                        self.emit_lane(owner, before, after, cx);
                    }
                }
            }
        }
        cx.notify();
    }

    /// Escape: bricht einen laufenden Zug ab und hebt dann die Wahl der Punkte auf. `true`,
    /// wenn etwas davon geschah.
    pub(super) fn cancel_lane_gesture(&mut self) -> bool {
        self.lane_drag.take().is_some() || self.lane_sel.take().is_some_and(|(_, t)| !t.is_empty())
    }

    /// Entf: löscht die gewählten Punkte als ein Edit. `true`, wenn welche gewählt waren.
    pub(super) fn delete_lane_points(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((lane_id, ticks)) = self.lane_sel.clone().filter(|(_, t)| !t.is_empty()) else {
            return false;
        };
        let found = self
            .project
            .tracks
            .iter()
            .filter(|t| is_lane_row(t.id))
            .flat_map(|t| &t.lanes)
            .find(|l| l.id == lane_id)
            .cloned();
        if let Some(before) = found
            && let Some(after) = delete_points(&before, &ticks)
        {
            let owner = owner_of(before.target);
            self.lane_sel = Some((lane_id, Vec::new()));
            self.emit_lane(owner, before, after, cx);
            cx.notify();
        }
        true
    }

    /// Rechtsklick in einer Automation Zeile: Menü des Punkts, des Segments oder der Lane.
    pub(super) fn on_lane_right(&mut self, event: &MouseDownEvent, row: LaneRow, x: f32, y: f32) {
        let (Some(lane), Some(owner)) = (row.lane, row.owner) else {
            return;
        };
        let hit = lane_logic::hit(&lane, &self.viewport, row.h, x, y - row.top);
        // Ein Punkt außerhalb der Auswahl wird gewählt, damit das Menü ihn meint.
        if let lane_logic::Hit::Point(tick) = hit
            && !self.lane_selection(lane.id).contains(&tick)
        {
            self.lane_sel = Some((lane.id, vec![tick]));
        }
        self.menu = Some(Menu {
            at: event.position,
            target: MenuTarget::Lane {
                owner,
                lane: lane.id,
                hit,
            },
        });
    }

    /// Wählt einen Eintrag im Menü einer Lane.
    fn on_lane_menu(
        &mut self,
        owner: LaneOwner,
        lane: LaneId,
        action: Action,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        let before = self
            .project
            .tracks
            .iter()
            .filter(|t| is_lane_row(t.id))
            .flat_map(|t| &t.lanes)
            .find(|l| l.id == lane)
            .cloned();
        let Some(before) = before else {
            return;
        };
        if action == Action::RemoveLane {
            cx.emit(TimelineEvent::RemoveLane { owner, lane });
        } else if let Some(after) = apply(&before, action, &self.lane_selection(lane)) {
            self.emit_lane(owner, before, after, cx);
        }
        cx.notify();
    }

    /// Der Wert unter dem Zeiger als Hinweis, wenn der Zeiger über einer Lane steht, sonst
    /// nichts. `true`, wenn sich der Hinweis geändert hat.
    pub(super) fn update_lane_hover(&mut self, x: f32, y: f32) -> bool {
        let tip = self.lane_row_at(y).and_then(|row| {
            let lane = row.lane?;
            let scale = describe(&self.project, &self.plugin_params, lane.target).scale;
            let ly = y - row.top;
            let value = match lane_logic::hit(&lane, &self.viewport, row.h, x, ly) {
                lane_logic::Hit::Point(tick) => lane.points.iter().find(|p| p.tick == tick)?.value,
                _ => y_value(ly, row.h),
            };
            Some((
                lane.id,
                LaneTip {
                    x,
                    y: ly,
                    text: scale.value_text(value),
                },
            ))
        });
        let changed = tip != self.lane_hover;
        self.lane_hover = tip;
        changed
    }

    /// Was die Zeichnung der Zeilen braucht.
    pub(super) fn lane_input(&self) -> LaneInput {
        let mut input = LaneInput {
            selected_lane: self.lane_sel.as_ref().map(|(l, _)| *l),
            selected: self
                .lane_sel
                .as_ref()
                .map(|(_, t)| t.clone())
                .unwrap_or_default(),
            recording: self.lane_recording.clone(),
            params: self.plugin_params.clone(),
            ..LaneInput::default()
        };
        if let Some(drag) = &self.lane_drag {
            input.active = Some(drag.lane());
            let Some((_, h)) = self.lane_row_of(drag.lane()) else {
                return input;
            };
            match &drag.gesture {
                Gesture::Points { drag: points, .. } => {
                    let (tick, value) = points.current();
                    input.preview = Some(points.preview());
                    input.active_point = Some(tick);
                    let scale =
                        describe(&self.project, &self.plugin_params, drag.before.target).scale;
                    input.tip = Some(LaneTip {
                        x: self.viewport.tick_to_x(tick) as f32,
                        y: value_y(value, h),
                        text: scale.value_text(value),
                    });
                    input.selected_lane = Some(drag.lane());
                    input.selected = points.selection();
                }
                Gesture::Bend(bend) => input.preview = Some(bend.preview()),
                Gesture::Marquee { frame, .. } => {
                    input.marquee = frame.moved().then(|| frame.bounds());
                }
            }
        } else if let Some((lane, tip)) = &self.lane_hover {
            input.active = Some(*lane);
            input.tip = Some(tip.clone());
        }
        input
    }

    /// Das Menü einer Lane.
    pub(super) fn render_lane_menu(
        &self,
        at: Point<Pixels>,
        owner: LaneOwner,
        lane: LaneId,
        hit: lane_logic::Hit,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        let entries: Vec<Entry> = self
            .project
            .tracks
            .iter()
            .filter(|t| is_lane_row(t.id))
            .flat_map(|t| &t.lanes)
            .find(|l| l.id == lane)
            .map(|l| menu(l, hit, &self.lane_selection(lane)))
            .unwrap_or_default();
        let mut panel = div()
            .w(px(LANE_MENU_W))
            .py(px(4.0))
            .bg(Hsla::from(t.panel))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .rounded(px(6.0));
        for (ix, entry) in entries.into_iter().enumerate() {
            let mark = if entry.checked { "\u{2713} " } else { "    " };
            let action = entry.action;
            panel = panel.child(
                div()
                    .id(("lane-menu", ix))
                    .flex()
                    .items_center()
                    .h(px(MENU_ROW_H))
                    .px(px(10.0))
                    .whitespace_nowrap()
                    .text_size(px(FONT_LABEL))
                    .text_color(Hsla::from(t.text))
                    .hover(|s| s.bg(Hsla::from(t.control)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.on_lane_menu(owner, lane, action, cx);
                        }),
                    )
                    .child(format!("{mark}{}", entry.label)),
            );
        }
        menu_at(at, panel)
    }
}
