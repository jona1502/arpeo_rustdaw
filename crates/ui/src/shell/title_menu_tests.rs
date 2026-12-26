//! Die Menüs der Titelleiste mit Maus und Tastatur: ein offenes Menü verdeckt keinen Menünamen.

use gpui::{Modifiers, TestAppContext, VisualTestContext};

use super::*;
use crate::chrome::menu::Menu;
use crate::design::TITLEBAR_H;
use crate::layout_tests::{SMALLEST, assert_inside, bounds, window};
use crate::mock::{MockEngine, demo_rows};

fn open(size: (f32, f32), cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    cx.update(|cx| {
        cx.bind_keys(crate::global_key_bindings());
        crate::timeline::actions::bind_keys(cx);
    });
    let link = Box::new(MockEngine::new(demo_rows()));
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    cx.simulate_resize(gpui::size(px(size.0), px(size.1)));
    cx.run_until_parked();
    (shell, cx)
}

fn click(menu: Menu, cx: &mut VisualTestContext) {
    let at = bounds(cx, &format!("title-menu-{}", menu.label())).center();
    // Wie mit der Maus: erst hinfahren, dann drücken.
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

fn shown(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Menu> {
    shell.read_with(cx, |shell, _| shell.chrome.open_menu)
}

#[gpui::test]
fn every_menu_drops_below_the_title_bar_and_stays_in_the_window(cx: &mut TestAppContext) {
    let (shell, cx) = open(SMALLEST, cx);
    for menu in Menu::ALL {
        click(menu, cx);
        assert_eq!(shown(&shell, cx), Some(menu));
        let top = bounds(cx, "menu-dropdown").top();
        assert!(top >= px(TITLEBAR_H - 1.0), "{menu:?} beginnt bei {top:?}");
        let all = window(cx);
        assert_inside(cx, "menu-dropdown", all);
        click(menu, cx);
        assert_eq!(shown(&shell, cx), None, "{menu:?} schließt");
    }
}

#[gpui::test]
fn a_click_on_another_name_switches_the_menu_and_runs_nothing(cx: &mut TestAppContext) {
    let (shell, cx) = open((1280.0, 800.0), cx);
    shell.update(cx, |shell, cx| shell.run_command(TRACK_ADD_AUDIO, cx));
    cx.run_until_parked();
    let steps = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            let tracks = s.song_page.read(cx).project().tracks.len();
            (tracks, s.state.history().can_undo(), s.mode)
        })
    };
    let before = steps(&shell, cx);
    for from in Menu::ALL {
        for to in Menu::ALL {
            click(from, cx);
            assert_eq!(shown(&shell, cx), Some(from));
            click(to, cx);
            let want = (from != to).then_some(to);
            assert_eq!(shown(&shell, cx), want, "von {from:?} auf {to:?}");
            shell.update(cx, |shell, _| shell.chrome.close_menu());
            assert_eq!(steps(&shell, cx), before);
            assert!(cx.pending_prompt().is_none(), "keine Frage");
        }
    }
}

#[gpui::test]
fn moving_over_a_name_switches_an_open_menu(cx: &mut TestAppContext) {
    let (shell, cx) = open((1280.0, 800.0), cx);
    let view = bounds(cx, "title-menu-View").center();
    cx.simulate_mouse_move(view, None, Modifiers::default());
    assert_eq!(shown(&shell, cx), None);
    click(Menu::File, cx);
    cx.simulate_mouse_move(view, None, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(shown(&shell, cx), Some(Menu::View));
}

#[gpui::test]
fn escape_closes_the_menu_wherever_the_focus_is(cx: &mut TestAppContext) {
    let (shell, cx) = open((1280.0, 800.0), cx);
    let empty = gpui::point(px(1200.0), px(500.0));
    for at in [None, Some(empty)] {
        if let Some(at) = at {
            // Der Fokus liegt in der Zeitleiste, dort hat Escape eine eigene Bindung.
            cx.simulate_click(at, Modifiers::default());
        } else {
            cx.update(|window, cx| {
                let focus = shell.read(cx).focus_handle().clone();
                window.focus(&focus, cx);
            });
        }
        click(Menu::Edit, cx);
        assert_eq!(shown(&shell, cx), Some(Menu::Edit));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(shown(&shell, cx), None, "{at:?}");
    }
}
