//! Die Take Zeilen in der Zeitleiste (ADR 0038).

use super::*;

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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn the_footer_row_and_an_unchanged_click_report_nothing(cx: &mut TestAppContext) {
        let (view, cx, events) = open(cx);
        // Zeile 3 ist die Fußzeile, der Klick auf den schon gewählten Take ändert nichts.
        for spot in [at(&view, cx, 3, 3000, 10.0), at(&view, cx, 1, 3000, 25.0)] {
            drag(cx, spot, spot);
        }
        assert!(events.borrow().is_empty());
    }
}
