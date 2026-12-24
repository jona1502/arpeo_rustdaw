//! Hilfen für Tests der Anordnung: nichts überlappt, nichts liegt außerhalb.

use gpui::{Bounds, Pixels, VisualTestContext, px};

/// Die kleinste Größe des Hauptfensters.
pub(crate) const SMALLEST: (f32, f32) = (1240.0, 600.0);

pub(crate) fn bounds(cx: &mut VisualTestContext, id: &str) -> Bounds<Pixels> {
    let id: &'static str = Box::leak(id.to_owned().into_boxed_str());
    cx.debug_bounds(id).expect(id)
}

/// Keine zwei der Elemente `ids` überlappen sich, und jedes hat eine Fläche.
pub(crate) fn assert_apart(cx: &mut VisualTestContext, ids: &[String]) {
    let all: Vec<_> = ids.iter().map(|id| (id, bounds(cx, id))).collect();
    for (ix, (a, first)) in all.iter().enumerate() {
        assert!(
            first.size.width > px(0.0) && first.size.height > px(0.0),
            "{a}"
        );
        for (b, second) in &all[ix + 1..] {
            // Ein halber Pixel ist Rundung.
            let common = first.intersect(second).size;
            let apart = common.width < px(0.5) || common.height < px(0.5);
            assert!(apart, "{a} {first:?} liegt auf {b} {second:?}");
        }
    }
}

/// `id` liegt ganz in `outer`.
pub(crate) fn assert_inside(cx: &mut VisualTestContext, id: &str, outer: Bounds<Pixels>) {
    let b = bounds(cx, id);
    let slack = px(0.5);
    let inside = b.left() >= outer.left() - slack
        && b.right() <= outer.right() + slack
        && b.top() >= outer.top() - slack
        && b.bottom() <= outer.bottom() + slack;
    assert!(inside, "{id} {b:?} ragt aus {outer:?}");
}

/// Die Fläche des ganzen Fensters.
pub(crate) fn window(cx: &mut VisualTestContext) -> Bounds<Pixels> {
    let size = cx.update(|window, _| window.viewport_size());
    Bounds::new(gpui::Point::default(), size)
}
