//! Menüs und Fenster über der Oberfläche auf einem System, das nur die eingebettete Schrift
//! kennt. Sie erben die Schrift von der äußeren Hülle der Shell.

use gpui::{TestAppContext, VisualTestContext};

use super::*;
use crate::link::RecordingLink;
use crate::midi_learn::ControlTarget;
use crate::mock::demo_rows;
use crate::widgets::floating::tests::only_own_font;

fn shell(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    let link = Box::new(RecordingLink::new());
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    cx.simulate_resize(gpui::size(px(1600.0), px(1000.0)));
    shell.update(cx, |shell, cx| {
        shell.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |project| {
                *project = crate::song::demo::demo_project();
                project.tracks[0].id = TrackId(0);
                project.tracks[0].inserts[0] = Slot::built_in("Tune");
            });
        });
    });
    cx.run_until_parked();
    (shell, cx)
}

/// Öffnet etwas mit `open` und zeichnet es.
fn draws(open: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>)) {
    let mut cx = only_own_font();
    let (shell, cx) = shell(&mut cx);
    shell.update_in(cx, |shell, window, cx| {
        open(shell, window, cx);
        cx.notify();
    });
    cx.run_until_parked();
}

#[test]
fn both_pages_draw_with_the_own_font() {
    draws(|_, _, _| {});
    draws(|shell, _, cx| shell.toggle_page(cx));
    draws(|shell, _, cx| shell.toggle_full_mixer(cx));
}

#[test]
fn the_dialogs_draw_with_the_own_font() {
    draws(|shell, window, cx| shell.toggle_palette(window, cx));
    draws(|shell, window, cx| shell.toggle_shortcuts(window, cx));
    draws(|shell, window, cx| shell.toggle_settings(window, cx));
    draws(|shell, window, cx| shell.open_export_dialog(ExportContent::SongAndStems, window, cx));
    draws(|shell, window, cx| shell.open_bpm_dialog(vec!["a.wav".into()], window, cx));
    draws(|shell, window, cx| {
        shell.open_stretch_dialog((ClipId(1), "Clip".into(), None), window, cx);
    });
}

#[test]
fn the_midi_menu_and_its_banner_draw_with_the_own_font() {
    let target = ControlTarget::TrackVolume(TrackId(0));
    draws(|shell, _, cx| shell.open_midi_menu(target, gpui::point(px(90.0), px(90.0)), cx));
    draws(|shell, _, cx| shell.start_midi_learn(target, cx));
}

#[test]
fn the_effect_window_and_its_presets_draw_with_the_own_font() {
    let key = (InsertOwner::Track(TrackId(0)), 0);
    draws(|shell, _, _| shell.effects.request(key));
    let mut cx = only_own_font();
    let (shell, cx) = shell(&mut cx);
    shell.update(cx, |shell, cx| {
        shell.effects.request(key);
        cx.notify();
    });
    cx.run_until_parked();
    shell.update_in(cx, |shell, window, cx| {
        shell.toggle_effect_presets(key, window, cx)
    });
    cx.run_until_parked();
}
