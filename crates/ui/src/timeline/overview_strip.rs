//! Die Übersichtsleiste als gpui Ansicht: zeichnet Sektionen, Clips, Schleife, Abspielkopf und
//! den Ausschnitt der Zeitleiste und meldet Klicks und Züge. Die Rechnung steht in
//! [`super::overview`].

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Bounds, Context, Entity, EventEmitter, Hsla, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Render, Styled, Window, canvas, div, px,
};
use rustdaw_model::{Rgb, Tick};

use super::overview::{Hit, Overview, STRIP_H};
use super::view::TimelineView;
use crate::theme::Theme;

/// Was die Leiste von der Seite verlangt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OverviewEvent {
    /// Den Ausschnitt so verschieben, dass sein linker Rand bei diesem Tick steht.
    Scroll(f64),
    /// Den Ausschnitt auf diesen Bereich in Ticks zoomen.
    Show(f64, f64),
    /// Den Abspielkopf setzen (Klick mit Umschalt).
    Seek(Tick),
}

#[derive(Clone, Copy)]
enum Drag {
    Body(f64),
    Edge { left: bool },
}

/// Die Leiste. Sie liest ihren Zustand pro Bild aus der Zeitleiste.
pub struct OverviewStrip {
    timeline: Entity<TimelineView>,
    theme: Theme,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    drag: Option<Drag>,
}

impl EventEmitter<OverviewEvent> for OverviewStrip {}

fn hsla(c: Rgb) -> Hsla {
    gpui::rgb(u32::from(c.0) << 16 | u32::from(c.1) << 8 | u32::from(c.2)).into()
}

impl OverviewStrip {
    /// Leiste über der Zeitleiste `timeline`.
    pub fn new(timeline: Entity<TimelineView>, theme: Theme) -> Self {
        Self {
            timeline,
            theme,
            bounds: Rc::new(Cell::new(Bounds::default())),
            drag: None,
        }
    }

    /// Übernimmt ein anderes Theme.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    fn local_x(&self, x: Pixels) -> f64 {
        f64::from((x - self.bounds.get().origin.x).as_f32())
    }

    fn map(&self, cx: &Context<Self>) -> Overview {
        let tl = self.timeline.read(cx);
        let width = f64::from(self.bounds.get().size.width.as_f32());
        Overview::new(tl.project(), &tl.viewport(), width)
    }

    fn on_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let x = self.local_x(event.position.x);
        let map = self.map(cx);
        let view = self.timeline.read(cx).viewport();
        match map.hit(&view, x) {
            Hit::Left => self.drag = Some(Drag::Edge { left: true }),
            Hit::Right => self.drag = Some(Drag::Edge { left: false }),
            Hit::Body => self.drag = Some(Drag::Body(map.grab_offset(&view, x))),
            Hit::Outside if event.modifiers.shift => {
                cx.emit(OverviewEvent::Seek(Tick(map.x_to_tick(x).round() as u64)));
            }
            Hit::Outside => {
                cx.emit(OverviewEvent::Scroll(map.center_scroll(&view, x)));
                // Ein Zug danach schiebt das Rechteck, der Griff ist seine Mitte.
                self.drag = Some(Drag::Body(view.width_px() / view.px_per_tick() / 2.0));
            }
        }
    }

    fn on_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.drag else { return };
        if !event.dragging() {
            self.drag = None;
            return;
        }
        let x = self.local_x(event.position.x);
        let map = self.map(cx);
        let view = self.timeline.read(cx).viewport();
        match drag {
            Drag::Body(grab) => cx.emit(OverviewEvent::Scroll(map.drag_scroll(&view, grab, x))),
            Drag::Edge { left } => {
                let (lo, ppt) = map.drag_edge(&view, left, x);
                cx.emit(OverviewEvent::Show(lo, lo + view.width_px() / ppt));
            }
        }
    }
}

impl Render for OverviewStrip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let map = self.map(cx);
        let (project, view, playhead, looped, running) = {
            let tl = self.timeline.read(cx);
            (
                tl.project().clone(),
                tl.viewport(),
                tl.playhead(),
                tl.loop_range(),
                tl.is_playing(),
            )
        };
        if running {
            window.request_animation_frame();
        }
        let row_h = (STRIP_H - 4.0) / super::overview::ROWS as f32;
        let (left, right) = map.view_rect(&view);
        let mut root = div()
            .id("overview")
            .relative()
            .w_full()
            .h(px(STRIP_H))
            .flex_none()
            .overflow_hidden()
            .bg(Hsla::from(t.section_bg))
            .border_b_1()
            .border_color(Hsla::from(t.border))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| this.on_down(e, cx)),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| this.on_move(e, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = None),
            )
            .child({
                let bounds = self.bounds.clone();
                canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                    .absolute()
                    .size_full()
            });
        for s in &project.sections {
            let (x, w) = map.span(s.start, Tick(s.start.0 + s.length.0));
            root = root.child(
                div()
                    .absolute()
                    .left(px(x as f32))
                    .w(px(w as f32))
                    .top(px(0.0))
                    .h(px(3.0))
                    .bg(hsla(s.color)),
            );
        }
        if let Some(l) = looped {
            let (x, w) = map.span(l.start, l.end);
            root = root.child(
                div()
                    .absolute()
                    .left(px(x as f32))
                    .w(px(w as f32))
                    .top(px(3.0))
                    .bottom(px(0.0))
                    .bg(Hsla::from(t.accent).opacity(0.18)),
            );
        }
        for b in map.blocks(&project) {
            root = root.child(
                div()
                    .absolute()
                    .left(px(b.x as f32))
                    .w(px(b.w as f32))
                    .top(px(4.0 + b.row as f32 * row_h))
                    .h(px(row_h - 1.0))
                    .bg(hsla(project.tracks[b.track].color).opacity(0.8)),
            );
        }
        root.child(
            div()
                .absolute()
                .left(px(left as f32))
                .w(px((right - left) as f32))
                .top(px(1.0))
                .bottom(px(1.0))
                .border_1()
                .border_color(Hsla::from(t.text))
                .bg(Hsla::from(t.text).opacity(0.12)),
        )
        .child(
            div()
                .absolute()
                .left(px(map.tick_to_x(playhead.0 as f64) as f32))
                .w(px(1.0))
                .top(px(0.0))
                .bottom(px(0.0))
                .bg(Hsla::from(t.playhead)),
        )
    }
}
