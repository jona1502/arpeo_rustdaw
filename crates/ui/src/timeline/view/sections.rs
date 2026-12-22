//! Abschnitte in der Arranger Spur: Ziehen und die beiden Kontextmenüs. Die Regeln stehen ohne
//! gpui in [`super::super::sectionedit`].

use super::*;
use crate::timeline::arrange::SECTION_COLOR;
use crate::timeline::sectionedit::{
    SECTION_MENU, SectionMenuItem, drag_request, drop_target, lane_menu, move_mode,
    preview_sections, recolor_request,
};

/// Breite der Menüs, sie fasst die Farbfelder und "Löschen, Lücke schließen".
const SECTION_MENU_W: f32 = 204.0;

/// Alt oder Strg beim Ziehen kopiert (Alt greifen manche Fensterverwaltungen selbst ab).
fn copies(modifiers: gpui::Modifiers) -> bool {
    modifiers.alt || modifiers.control
}

impl TimelineView {
    /// Mausbewegung: während des Ziehens die Vorschau nachführen. Ist die Taste schon
    /// losgelassen (Loslassen außerhalb verpasst), endet das Ziehen hier.
    pub(super) fn on_arrange_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.arrange_drag.is_none() {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            self.finish_arrange_drag(event.position, event.modifiers, cx);
            return;
        }
        self.sync_width();
        let pointer = self.pointer_tick(event.position);
        let Some(drag) = self.arrange_drag.as_mut() else {
            return;
        };
        // Die Tasten werden bei jeder Bewegung neu gelesen: an den Rändern macht Alt den Zug
        // frei, beim Verschieben wählen sie den Modus und das Kopieren.
        drag.snap = drag_snap(Snap::Bar, event.modifiers.alt);
        drag.preview = match drag.target {
            DragTarget::Section(id, kind) => {
                drag_section(&self.project, id, kind, pointer, drag.snap)
                    .map(|to| ArrangePreview::section(&self.project, id, to))
            }
            DragTarget::SectionMove(id) => {
                let (copy, mode) = (copies(event.modifiers), move_mode(event.modifiers.shift));
                drop_target(&self.project, id, copy, mode, pointer, drag.grab).map(|to| {
                    ArrangePreview {
                        sections: preview_sections(&self.project, id, copy, mode, to),
                    }
                })
            }
        };
        cx.notify();
    }

    fn pointer_tick(&self, position: gpui::Point<Pixels>) -> Tick {
        let (x, _) = self.local(position);
        self.viewport.x_to_tick(f64::from(x))
    }

    /// Beendet ein Ziehen und meldet die Änderung, wenn es eine gibt.
    pub(super) fn finish_arrange_drag(
        &mut self,
        position: gpui::Point<Pixels>,
        modifiers: gpui::Modifiers,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.arrange_drag.take() else {
            return;
        };
        self.sync_width();
        let pointer = self.pointer_tick(position);
        let request = match drag.target {
            DragTarget::Section(id, kind) => {
                finish_section_drag(&self.project, id, kind, pointer, drag.snap)
            }
            DragTarget::SectionMove(id) => drag_request(
                &self.project,
                id,
                copies(modifiers),
                move_mode(modifiers.shift),
                pointer,
                drag.grab,
            ),
        };
        if let Some(request) = request {
            cx.emit(TimelineEvent::Arrange(request));
        }
        cx.notify();
    }

    /// Schließt das Menü und meldet `request`.
    fn pick_arrange(&mut self, request: Option<ArrangeRequest>, cx: &mut Context<Self>) {
        self.menu = None;
        if let Some(request) = request {
            cx.emit(TimelineEvent::Arrange(request));
        }
        cx.notify();
    }

    fn on_section_menu(
        &mut self,
        id: SectionId,
        item: SectionMenuItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if item == SectionMenuItem::Rename {
            self.begin_edit(EditSubject::Arrange(EditTarget::Section(id)), window, cx);
            return;
        }
        self.pick_arrange(item.request(&self.project, id), cx);
    }

    /// Menüfläche, ein Klick darin erreicht die Zeitleiste nicht.
    fn section_panel(&self) -> Div {
        let t = self.theme;
        div()
            .w(px(SECTION_MENU_W))
            .py(px(4.0))
            .bg(Hsla::from(t.panel))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .rounded(px(6.0))
    }

    fn section_row(&self, ix: usize, label: &'static str) -> gpui::Stateful<Div> {
        let t = self.theme;
        div()
            .id(("arrange-menu", ix))
            .flex()
            .items_center()
            .h(px(MENU_ROW_H))
            .px(px(10.0))
            .text_size(px(FONT_LABEL))
            .text_color(Hsla::from(t.text))
            .hover(|s| s.bg(Hsla::from(t.control)))
            .child(label)
    }

    /// Das Kontextmenü eines Abschnitts: Farbfelder und die Einträge aus [`SECTION_MENU`].
    pub(super) fn render_section_menu(
        &self,
        at: Point<Pixels>,
        id: SectionId,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        let own = self
            .project
            .sections
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.color);
        // Erst die Farbe des Themas, dann die ersten Farben der Spurpalette.
        let colors = std::iter::once((SECTION_COLOR, t.section_bg)).chain(
            t.track_palette
                .iter()
                .take(CLIP_COLORS)
                .map(|c| (Rgb(c.r, c.g, c.b), *c)),
        );
        let mut swatches = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .px(px(10.0))
            .py(px(4.0));
        for (ix, (color, shown)) in colors.enumerate() {
            swatches = swatches.child(
                div()
                    .id(("section-color", ix))
                    .w(px(SWATCH))
                    .h(px(SWATCH))
                    .rounded(px(3.0))
                    .bg(Hsla::from(shown))
                    .border_1()
                    .border_color(Hsla::from(if own == Some(color) {
                        t.accent
                    } else {
                        t.border_strong
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let request = recolor_request(&this.project, id, color);
                            this.pick_arrange(request, cx);
                        }),
                    ),
            );
        }
        let mut panel = self
            .section_panel()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(swatches);
        for (ix, item) in SECTION_MENU.into_iter().enumerate() {
            panel = panel.child(self.section_row(ix, item.label()).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.on_section_menu(id, item, window, cx);
                }),
            ));
        }
        menu_at(at, panel)
    }

    /// Die Einträge für die freie Fläche der Arranger Spur bei `tick`.
    pub(super) fn section_lane_entries(&self, tick: Tick) -> Vec<(&'static str, ArrangeRequest)> {
        lane_menu(
            &self.project,
            tick,
            self.loop_range.map(|r| (r.start, r.end)),
            self.selection.ids(),
        )
    }

    /// Das Kontextmenü auf freier Fläche der Arranger Spur.
    pub(super) fn render_section_lane_menu(
        &self,
        at: Point<Pixels>,
        tick: Tick,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut panel = self
            .section_panel()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        for (ix, (label, request)) in self.section_lane_entries(tick).into_iter().enumerate() {
            panel = panel.child(self.section_row(ix, label).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.pick_arrange(Some(request.clone()), cx);
                }),
            ));
        }
        menu_at(at, panel)
    }
}
