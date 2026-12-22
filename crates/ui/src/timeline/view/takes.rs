//! Die Take Zeilen in der Zeitleiste (ADR 0038): ein Klick oder Zug holt einen Bereich des Takes
//! ins Comp, ein Zug an einer Grenze verschiebt sie, der Griff oben daran stellt die
//! Überblendung. Die Regeln stehen ohne gpui in [`crate::timeline::takelane`].

use super::*;
use crate::song::comp_actions::group_fade;
use crate::song::take_rows::is_take_row;
use crate::timeline::looprange::snap_tick;
use crate::timeline::takelane::{SLOP_PX, TakeDrag, TakeHit, take_hit};

/// Ein laufender Zug in einer Take Zeile.
pub(super) struct TakeGesture {
    /// Die Spur der Gruppe (nicht die Platzhalter Spur).
    track: TrackId,
    /// Die Gruppe beim Drücken.
    group: TakeGroup,
    /// Der Take der Zeile.
    take: TakeId,
    /// Der Zug.
    drag: TakeDrag,
    /// x beim Drücken.
    down_x: f32,
    /// Die Gruppe, wie sie beim Loslassen wäre.
    preview: Arc<TakeGroup>,
}

/// Eine Take Zeile unter dem Zeiger.
pub(super) struct TakeRowHit {
    /// Die Spur der Gruppe.
    track: TrackId,
    /// Die ganze Gruppe.
    group: TakeGroup,
    /// Der Take der Zeile.
    take: TakeId,
    /// Oberkante der Zeile.
    top: f32,
}

impl TimelineView {
    /// Die Take Zeile bei `y`, `None` außerhalb (auch in der Fußzeile).
    pub(super) fn take_row_at(&self, y: f32) -> Option<TakeRowHit> {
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
        let row = self.project.tracks.get(index)?;
        if !is_take_row(row.id) {
            return None;
        }
        let shown = row.take_groups.first()?;
        let take = shown.takes.first()?.id;
        let (track, group) = self
            .project
            .tracks
            .iter()
            .filter(|t| !is_take_row(t.id))
            .find_map(|t| {
                t.take_groups
                    .iter()
                    .find(|g| g.id == shown.id)
                    .map(|g| (t.id, g.clone()))
            })?;
        Some(TakeRowHit {
            track,
            group,
            take,
            top: header + row_top(index, &*self.rows, self.scroll_y),
        })
    }

    /// Ob bei `(x, y)` eine Grenze oder ein Griff liegt (für den Zeiger).
    pub(super) fn take_edge_at(&self, x: f32, y: f32) -> bool {
        self.take_row_at(y).is_some_and(|row| {
            matches!(
                take_hit(&row.group, &self.viewport, x, y - row.top),
                Some(TakeHit::Edge { .. } | TakeHit::Crossfade { .. })
            )
        })
    }

    /// Ein Druck in einer Take Zeile.
    pub(super) fn on_take_down(&mut self, row: TakeRowHit, x: f32, y: f32) {
        let Some(hit) = take_hit(&row.group, &self.viewport, x, y - row.top) else {
            return;
        };
        let tick = self.viewport.x_to_tick(f64::from(x));
        let drag = TakeDrag::begin(&row.group, hit, tick);
        self.take_drag = Some(TakeGesture {
            track: row.track,
            preview: Arc::new(row.group.clone()),
            group: row.group,
            take: row.take,
            drag,
            down_x: x,
        });
    }

    /// Rechnet die Vorschau des Zugs.
    fn preview_take_drag(&mut self, x: f32, alt: bool) {
        let tick = self.viewport.x_to_tick(f64::from(x));
        let snap = self.edit_mode.clip_snap(self.snap, alt);
        let project = self.project.clone();
        let Some(gesture) = self.take_drag.as_mut() else {
            return;
        };
        let far = (x - gesture.down_x).abs() > SLOP_PX;
        gesture.drag.update(tick, far);
        let fade = group_fade(&project, &gesture.group);
        gesture.preview = Arc::new(gesture.drag.apply(
            &gesture.group,
            gesture.take,
            |t| snap_tick(&project, snap, t),
            fade,
            fade,
        ));
    }

    pub(super) fn on_take_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            // Die Taste wurde außerhalb losgelassen, ohne dass wir es erfuhren.
            self.take_drag = None;
            cx.notify();
            return;
        }
        let (x, _) = self.local(event.position);
        self.preview_take_drag(x, event.modifiers.alt);
        cx.notify();
    }

    /// Beendet den Zug und meldet die neue Gruppe, falls sich etwas geändert hat.
    pub(super) fn finish_take_drag(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        let (x, _) = self.local(event.position);
        self.preview_take_drag(x, event.modifiers.alt);
        let Some(gesture) = self.take_drag.take() else {
            return;
        };
        if *gesture.preview != gesture.group {
            cx.emit(TimelineEvent::Comp {
                track: gesture.track,
                group: Box::new((*gesture.preview).clone()),
                kind: gesture.drag.kind(),
            });
        }
        cx.notify();
    }

    /// Das Comp der Vorschau, für den Zeichner.
    pub(super) fn comp_preview(&self) -> Option<Arc<TakeGroup>> {
        self.take_drag.as_ref().map(|g| g.preview.clone())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px};
    use rustdaw_model::{AssetId, CompSegment, Rgb, Take, Track, TrackKind};

    use super::*;
    use crate::song::lane_rows::LanesShown;
    use crate::song::track_layout::{Collapsed, row_layout};
    use crate::song::wiring::ordered_project;

    type Events = Rc<RefCell<Vec<(TakeGroup, CompKind)>>>;

    /// Gruppe 1920..9600 mit zwei vollen Takes, im Comp bis 5760 der erste, dahinter der zweite.
    fn project() -> Project {
        let mut p = Project::new("t");
        let id = p.next_track_id();
        let mut track = Track::new(id, "a", Rgb(1, 2, 3), TrackKind::Audio);
        let gid = p.next_take_group_id();
        let takes: Vec<Take> = (0..2)
            .map(|i| Take {
                id: p.next_take_id(),
                name: format!("Take {}", i + 1),
                asset: AssetId(0),
                offset: Tick(7680 * i),
                lead: Tick::ZERO,
                length: Tick(7680),
                gain_db: 0.0,
            })
            .collect();
        let comp = [(0, 1920), (1, 5760)]
            .into_iter()
            .map(|(k, start)| CompSegment {
                take: takes[k].id,
                start: Tick(start),
                length: Tick(3840),
                fade_in: Tick(10),
                fade_out: Tick(10),
            })
            .collect();
        track.take_groups = vec![TakeGroup {
            id: gid,
            start: Tick(1920),
            length: Tick(7680),
            takes,
            comp,
        }];
        p.tracks.push(track);
        p
    }

    fn open(cx: &mut TestAppContext) -> (Entity<TimelineView>, &mut VisualTestContext, Events) {
        let p = project();
        let mut shown = LanesShown::default();
        shown.show_takes(p.tracks[0].id);
        let ordered = Arc::new(ordered_project(&p, &shown));
        let rows = row_layout(&p, &Collapsed::default(), &shown);
        let (view, cx) = cx.add_window_view(|_, _| TimelineView::new(ordered, Theme::dark()));
        let events = Events::default();
        let sink = events.clone();
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, event: &TimelineEvent, _| {
                if let TimelineEvent::Comp { group, kind, .. } = event {
                    sink.borrow_mut().push(((**group).clone(), *kind));
                }
            })
            .detach();
        });
        view.update(cx, |view, cx| {
            view.set_rows(rows, cx);
            view.set_snap(Snap::Off, cx);
        });
        cx.run_until_parked();
        (view, cx, events)
    }

    /// Fensterpunkt in der Zeile `row` bei `tick`, `dy` ab der Oberkante der Zeile.
    fn at(
        view: &Entity<TimelineView>,
        cx: &mut VisualTestContext,
        row: usize,
        tick: u64,
        dy: f32,
    ) -> gpui::Point<Pixels> {
        view.read_with(cx, |v, _| {
            let origin = v.bounds.get().origin;
            let x = v.viewport.tick_to_x(Tick(tick)) as f32;
            let y = v.header_h() + row_top(row, &*v.rows, v.scroll_y) + dy;
            point(origin.x + px(x), origin.y + px(y))
        })
    }

    fn drag(cx: &mut VisualTestContext, from: gpui::Point<Pixels>, to: gpui::Point<Pixels>) {
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        if from != to {
            cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        }
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
    }

    /// Stücke als (Nummer des Takes, von, bis).
    fn spans(g: &TakeGroup) -> Vec<(usize, u64, u64)> {
        g.playable_comp()
            .iter()
            .map(|s| {
                let k = g.takes.iter().position(|t| t.id == s.take);
                (k.expect("Take"), s.start.0, s.end().0)
            })
            .collect()
    }

    // Zeile 0 ist die Spur, 1 und 2 sind die Takes.

    #[gpui::test]
    fn a_click_in_a_take_row_takes_the_piece_from_that_take(cx: &mut TestAppContext) {
        let (view, cx, events) = open(cx);
        let spot = at(&view, cx, 1, 7000, 25.0);
        drag(cx, spot, spot);
        let events = events.borrow();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].1, CompKind::Select);
        assert_eq!(spans(&events[0].0), [(0, 1920, 9600)]);
    }

    #[gpui::test]
    fn a_drag_in_a_take_row_takes_the_range(cx: &mut TestAppContext) {
        let (view, cx, events) = open(cx);
        let from = at(&view, cx, 2, 2880, 25.0);
        let to = at(&view, cx, 2, 3840, 25.0);
        drag(cx, from, to);
        let events = events.borrow();
        assert_eq!(events.len(), 1);
        let got = spans(&events[0].0);
        assert_eq!(got.len(), 4, "{got:?}");
        assert_eq!(got[1].0, 1);
        assert!(got[1].1.abs_diff(2880) < 50 && got[1].2.abs_diff(3840) < 50);
    }

    #[gpui::test]
    fn dragging_a_boundary_moves_it_and_the_handle_above_changes_the_fade(cx: &mut TestAppContext) {
        let (view, cx, events) = open(cx);
        let from = at(&view, cx, 1, 5760, 30.0);
        let to = at(&view, cx, 1, 6720, 30.0);
        drag(cx, from, to);
        let from = at(&view, cx, 2, 5760, 6.0);
        let to = at(&view, cx, 2, 6240, 6.0);
        drag(cx, from, to);
        let events = events.borrow();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].1, CompKind::Boundary);
        assert!(spans(&events[0].0)[0].2.abs_diff(6720) < 50);
        assert_eq!(events[1].1, CompKind::Crossfade);
        assert!(events[1].0.comp[1].fade_in.0 > 500);
    }

    #[gpui::test]
    fn the_footer_row_and_an_unchanged_click_report_nothing(cx: &mut TestAppContext) {
        let (view, cx, events) = open(cx);
        // Zeile 3 ist die Fußzeile, der Klick auf den schon gewählten Take ändert nichts.
        for spot in [at(&view, cx, 3, 3000, 10.0), at(&view, cx, 1, 3000, 25.0)] {
            drag(cx, spot, spot);
        }
        assert!(events.borrow().is_empty());
    }
}
