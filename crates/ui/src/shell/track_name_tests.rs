//! Spurnamen in der Spurliste und in beiden Mixern: Stems eines Songs bleiben unterscheidbar.

use gpui::{TestAppContext, VisualTestContext};

use super::*;
use crate::layout_tests::{assert_apart, assert_inside, bounds};
use crate::mock::{MockEngine, demo_rows};
use crate::song::track_ops::{TrackManageEdit, rename_edit};

const STEMS: [&str; 6] = [
    "Drums",
    "Bass",
    "Keys",
    "Gitarren",
    "Lead Vocal",
    "Backings",
];

/// Sechs Spuren "Nachtfahrt Drums", "Nachtfahrt Bass" und so weiter, dazu ihre Kennungen.
fn open(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext, Vec<u32>) {
    let link = Box::new(MockEngine::new(demo_rows()));
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    cx.simulate_resize(gpui::size(px(1280.0), px(800.0)));
    let ids = STEMS.map(|stem| {
        shell.update(cx, |shell, cx| {
            shell.run_command(TRACK_ADD_AUDIO, cx);
            shell.song_page.update(cx, |page, cx| {
                let id = page.project().tracks.last().expect("neue Spur").id;
                let edit = rename_edit(page.project(), id, &format!("Nachtfahrt {stem}"));
                page.apply_manage(TrackManageEdit::Rename(edit.expect("neuer Name")), cx);
                id.0
            })
        })
    });
    cx.run_until_parked();
    (shell, cx, ids.into())
}

/// Der eigene Teil jedes Namens steht in seinem Feld `place` und ist nicht nur ein Rest.
fn assert_readable(place: &str, ids: &[u32], cx: &mut VisualTestContext) {
    for (id, stem) in ids.iter().zip(STEMS) {
        let field = bounds(cx, &format!("{place}-{id}"));
        assert_inside(cx, &format!("track-label-{stem}"), field);
        let own = bounds(cx, &format!("track-label-{stem}")).size.width;
        let left = field.size.width - own;
        assert!(
            own > px(20.0) && left >= px(15.0),
            "{stem}: {own:?} in {field:?}"
        );
    }
}

#[gpui::test]
fn the_track_list_gives_the_name_its_own_line(cx: &mut TestAppContext) {
    let (_shell, cx, ids) = open(cx);
    assert_readable("track-name", &ids, cx);
    for id in &ids {
        let name = bounds(cx, &format!("track-name-{id}"));
        assert!(name.size.width >= px(170.0), "{name:?}");
        let mut parts = ["name", "mute", "solo", "rec", "monitor"]
            .map(|part| format!("track-{part}-{id}"))
            .to_vec();
        parts.push(format!("SongPage:TrackVolume(TrackId({id}))"));
        assert_apart(cx, &parts);
        let row = bounds(cx, &format!("track-row-{id}"));
        for part in parts {
            assert_inside(cx, &part, row);
        }
    }
}

#[gpui::test]
fn a_collapsed_track_still_shows_its_own_part(cx: &mut TestAppContext) {
    let (shell, cx, ids) = open(cx);
    shell.update(cx, |shell, cx| shell.run_command(TRACK_COLLAPSE_ALL, cx));
    cx.run_until_parked();
    assert_readable("track-name", &ids, cx);
}

#[gpui::test]
fn both_mixers_show_the_part_that_differs(cx: &mut TestAppContext) {
    let (shell, cx, ids) = open(cx);
    for (command, place) in [
        (VIEW_MIXER, "mixer-name"),
        (VIEW_MIXER_FULL, "full-mixer-name"),
    ] {
        shell.update(cx, |shell, cx| shell.run_command(command, cx));
        cx.run_until_parked();
        assert_readable(place, &ids, cx);
    }
}
