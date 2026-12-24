//! Die Anordnung im Fenster der Audio Einstellungen.

use gpui::{Point, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, size};

use super::*;
use crate::layout_tests::{SMALLEST, assert_apart, assert_inside, bounds, window};

const ROWS: [&str; 9] = [
    "Ausgabegerät",
    "Eingabegerät",
    "Eingangskanäle",
    "MIDI Eingang",
    "Sample Rate",
    "Puffergröße",
    "Latenz",
    "Gemessen",
    "Aussetzer",
];

fn open((w, h): (f32, f32), cx: &mut TestAppContext) -> &mut VisualTestContext {
    let (_, cx) = cx.add_window_view(|_, cx| {
        let mut view = AudioSettings::new(AudioSelection::default(), Some(3), Theme::dark(), cx);
        view.failed("Das Gerät antwortet nicht. ".repeat(12), cx);
        view
    });
    cx.simulate_resize(size(px(w), px(h)));
    cx.run_until_parked();
    cx
}

#[gpui::test]
fn no_rows_overlap(cx: &mut TestAppContext) {
    let cx = open((1280.0, 800.0), cx);
    let labels = ROWS.map(|row| format!("audio-label-{row}"));
    let fields = ROWS.map(|row| format!("audio-field-{row}"));
    assert_apart(cx, &[labels, fields].concat());
    for row in ROWS {
        let label = bounds(cx, &format!("audio-label-{row}"));
        let field = bounds(cx, &format!("audio-field-{row}"));
        assert!(
            field.left() - label.right() >= px(8.0),
            "{row}: kein Abstand"
        );
    }
}

#[gpui::test]
fn the_buttons_stay_visible_in_a_small_window(cx: &mut TestAppContext) {
    for size in [(1280.0, 800.0), SMALLEST, (1240.0, 400.0)] {
        let cx = open(size, cx);
        let all = window(cx);
        let buttons = [
            "audio-settings-close",
            "audio-settings-refresh",
            "audio-settings-apply",
            "audio-settings-close-button",
        ];
        for id in ["audio-settings"].iter().chain(&buttons) {
            assert_inside(cx, id, all);
        }
        assert_apart(cx, &buttons.map(String::from));
        // Die letzte Zeile ist durch Scrollen erreichbar, über den Knöpfen.
        cx.simulate_event(ScrollEvent {
            position: all.center(),
            delta: ScrollDelta::Pixels(Point::new(px(0.0), px(-1.0e5))),
            ..Default::default()
        });
        cx.run_until_parked();
        let last = bounds(cx, "audio-field-Aussetzer");
        let refresh = bounds(cx, "audio-settings-refresh");
        assert!(last.bottom() <= refresh.top(), "{last:?} {refresh:?}");
    }
}
