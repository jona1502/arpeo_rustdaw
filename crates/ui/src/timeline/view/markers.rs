//! Marker in der Zeitleiste: setzen am Abspielkopf, Anspringen, Ziehen, Umbenennen, Menü und
//! Schleife bis zum nächsten Marker. Die Regeln stehen ohne gpui in
//! [`super::super::markers`].

use super::*;
use crate::design::{MARKER_LANE_H, MARKER_LANE_TOP};
use crate::song::pads::shown_tick;
use crate::timeline::markers::{
    Marker, MarkerId, Markers, MarkersEdit, drag_target, flag_width, in_lane, is_click,
    loop_to_next, marker_hit,
};

/// Breite des Markermenüs, sie fasst "Schleife bis zum nächsten Marker".
pub(super) const MARKER_MENU_W: f32 = 232.0;

/// Ein laufender Zug an einem Marker. Der Marker wandert schon beim Ziehen, aber nur in
/// `preview`, das Projekt ändert sich erst beim Loslassen. Ohne Weg über die Klickschwelle
/// bleibt es ein Klick: der Abspielkopf springt dann beim Loslassen zum Marker.
pub(super) struct MarkerDragState {
    id: MarkerId,
    preview: Markers,
    down_x: f32,
    moved: bool,
}

/// Einträge des Markermenüs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MarkerMenuItem {
    Rename,
    Delete,
    LoopToNext,
}

impl TimelineView {
    /// Die Marker, nach Tick sortiert, während eines Zugs mit dem gezogenen an seiner neuen
    /// Stelle.
    pub fn markers(&self) -> &[Marker] {
        self.marker_drag
            .as_ref()
            .map_or(&self.project.markers, |drag| &drag.preview)
            .all()
    }

    /// Ändert die Marker mit `change`. Hat sich etwas geändert, gilt es sofort in der Ansicht
    /// und geht als Edit an den Besitzer.
    fn change_markers(
        &mut self,
        label: &'static str,
        change: impl FnOnce(&mut Markers),
        cx: &mut Context<Self>,
    ) {
        let before = self.project.markers.clone();
        let mut after = before.clone();
        change(&mut after);
        if after.all() == before.all() {
            return;
        }
        let edit = MarkersEdit {
            label,
            before,
            after,
        };
        edit.apply_project(Arc::make_mut(&mut self.project));
        cx.emit(TimelineEvent::MarkerEdit(Box::new(edit)));
        cx.notify();
    }

    /// Setzt einen Marker am Abspielkopf. Steht dort schon einer, geschieht nichts.
    pub fn add_marker_at_playhead(&mut self, cx: &mut Context<Self>) {
        let tick = shown_tick(&self.project, self.playhead_at(Instant::now()));
        self.change_markers(
            "Marker setzen",
            |markers| {
                markers.add(tick);
            },
            cx,
        );
    }

    /// Springt zum vorigen Marker vor dem Abspielkopf, ohne Marker davor bleibt alles stehen.
    pub fn seek_prev_marker(&mut self, cx: &mut Context<Self>) {
        let now = shown_tick(&self.project, self.playhead_at(Instant::now()));
        if let Some(tick) = self.project.markers.prev_before(now) {
            cx.emit(TimelineEvent::Seek(tick));
        }
    }

    /// Springt zum nächsten Marker hinter dem Abspielkopf.
    pub fn seek_next_marker(&mut self, cx: &mut Context<Self>) {
        let now = shown_tick(&self.project, self.playhead_at(Instant::now()));
        if let Some(tick) = self.project.markers.next_after(now) {
            cx.emit(TimelineEvent::Seek(tick));
        }
    }

    /// Der Marker unter `(x, y)`.
    pub(super) fn marker_at(&self, x: f32, y: f32) -> Option<MarkerId> {
        marker_hit(self.markers(), &self.viewport, x, y)
    }

    /// Ob `y` in der Markerspur liegt.
    pub(super) fn is_marker_lane(&self, y: f32) -> bool {
        in_lane(y)
    }

    /// Mausdruck auf einem Marker: Doppelklick benennt um, sonst beginnt ein Zug oder Klick.
    pub(super) fn on_marker_down(
        &mut self,
        id: MarkerId,
        x: f32,
        clicks: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if clicks >= 2 {
            self.marker_drag = None;
            self.begin_edit(EditSubject::Marker(id), window, cx);
            return;
        }
        if self.project.markers.get(id).is_some() {
            self.marker_drag = Some(MarkerDragState {
                id,
                preview: self.project.markers.clone(),
                down_x: x,
                moved: false,
            });
        }
    }

    /// Mausbewegung während des Zugs. Mit Alt ist er frei, sonst rastet er auf das Raster.
    pub(super) fn on_marker_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.marker_drag.is_none() {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            // Die Taste wurde außerhalb losgelassen, ohne dass wir es erfuhren.
            self.marker_drag = None;
            return;
        }
        let (x, _) = self.local(event.position);
        let Some(state) = self.marker_drag.as_mut() else {
            return;
        };
        if !state.moved && is_click(x - state.down_x) {
            return;
        }
        state.moved = true;
        let id = state.id;
        let raw = self.viewport.x_to_tick(f64::from(x));
        let target = drag_target(&self.project, self.snap, event.modifiers.alt, raw);
        if state.preview.move_to(id, target) {
            cx.notify();
        }
    }

    /// Beendet den Zug. Ein Klick ohne Zug setzt den Abspielkopf auf den Marker.
    pub(super) fn finish_marker_drag(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.marker_drag.take() else {
            return;
        };
        if let Some(marker) = state.preview.get(state.id) {
            let tick = marker.tick;
            if state.moved {
                self.change_markers(
                    "Marker verschieben",
                    |markers| {
                        markers.move_to(state.id, tick);
                    },
                    cx,
                );
            } else {
                cx.emit(TimelineEvent::Seek(tick));
            }
        }
        cx.notify();
    }

    /// Bricht den Zug ab, der Marker bleibt, wo er war. `true`, wenn einer lief.
    pub(super) fn cancel_marker_drag(&mut self) -> bool {
        self.marker_drag.take().is_some()
    }

    /// Übernimmt den eingegebenen Namen.
    pub(super) fn commit_marker_name(&mut self, id: MarkerId, text: &str, cx: &mut Context<Self>) {
        self.change_markers(
            "Marker umbenennen",
            |markers| {
                markers.rename(id, text);
            },
            cx,
        );
    }

    /// Rahmen der Eingabe für den Namen: `(x, y, Breite, Höhe)`.
    pub(super) fn marker_input_rect(&self, id: MarkerId) -> Option<(f32, f32, f32, f32)> {
        let marker = self.project.markers.get(id)?;
        let x = self.viewport.tick_to_x(marker.tick) as f32;
        Some((
            x,
            MARKER_LANE_TOP - 3.0,
            flag_width(&marker.name).max(MIN_INPUT_W),
            MARKER_LANE_H + 6.0,
        ))
    }

    /// Wählt einen Eintrag des Markermenüs.
    pub(super) fn on_marker_menu(
        &mut self,
        item: MarkerMenuItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Menu {
            target: MenuTarget::Marker(id),
            ..
        }) = self.menu.take()
        else {
            return;
        };
        match item {
            MarkerMenuItem::Rename => self.begin_edit(EditSubject::Marker(id), window, cx),
            MarkerMenuItem::Delete => {
                self.change_markers(
                    "Marker löschen",
                    |markers| {
                        markers.remove(id);
                    },
                    cx,
                );
            }
            MarkerMenuItem::LoopToNext => self.loop_to_next_marker(id, cx),
        }
        cx.notify();
    }

    /// Setzt den Schleifenbereich vom Marker bis zum nächsten (beim letzten bis zum Songende)
    /// und schaltet die Schleife ein, falls sie aus ist. Der Schalter liegt beim Besitzer.
    fn loop_to_next_marker(&mut self, id: MarkerId, cx: &mut Context<Self>) {
        let end = song_length(&self.project);
        let Some(range) = loop_to_next(&self.project.markers, id, end) else {
            return;
        };
        self.loop_range = Some(range);
        self.sync_loop_clock();
        if !self.looping {
            cx.emit(TimelineEvent::ToggleLoop);
        }
    }

    /// Das Kontextmenü eines Markers.
    pub(super) fn render_marker_menu(
        &self,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        let row = |ix: usize, label: &'static str, item: MarkerMenuItem, cx: &mut Context<Self>| {
            div()
                .id(("marker-menu", ix))
                .flex()
                .items_center()
                .h(px(MENU_ROW_H))
                .px(px(10.0))
                .text_size(px(FONT_LABEL))
                .text_color(Hsla::from(t.text))
                .hover(|s| s.bg(Hsla::from(t.control)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.on_marker_menu(item, window, cx);
                    }),
                )
                .child(label)
        };
        let panel = div()
            .w(px(MARKER_MENU_W))
            .py(px(4.0))
            .bg(Hsla::from(t.panel))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .rounded(px(6.0))
            .child(row(0, "Umbenennen", MarkerMenuItem::Rename, cx))
            .child(row(1, "Löschen", MarkerMenuItem::Delete, cx))
            .child(row(
                2,
                "Loop bis zum nächsten Marker",
                MarkerMenuItem::LoopToNext,
                cx,
            ));
        menu_at(at, panel)
    }
}
