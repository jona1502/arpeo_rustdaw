//! Rückfragen als eigenes Fenster: Escape heißt Abbrechen, nie Verwerfen, und dahinter ist Ruhe.

use super::*;
use crate::layout_tests::{SMALLEST, assert_inside, bounds, window};

/// Wie [`shell`], die Fragen zeichnet aber die Oberfläche selbst.
fn asking(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext, Arc<FakeStore>) {
    cx.update(crate::prompt_view::install);
    shell(cx)
}

fn is_asking(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.has_active_prompt())
}

fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

#[gpui::test]
fn escape_cancels_the_question_and_keeps_the_project(cx: &mut TestAppContext) {
    let (shell, cx, store) = asking(cx);
    add_track(&shell, cx);
    command(&shell, cx, FileCommand::New);
    assert!(is_asking(cx));
    press(cx, "escape");
    assert!(!is_asking(cx));
    assert_eq!(track_count(&shell, cx), 1);
    assert_eq!(store.state().started, 0, "nicht verworfen");
    assert!(store.state().saves.is_empty(), "nicht gespeichert");
    // Die Frage kommt beim nächsten Mal wieder.
    command(&shell, cx, FileCommand::New);
    assert!(is_asking(cx));
}

#[gpui::test]
fn escape_does_not_answer_a_question_without_a_cancel_button(cx: &mut TestAppContext) {
    let (_shell, cx, _) = asking(cx);
    let answer = cx.update(|window, cx| {
        let buttons = [PromptButton::ok("Holen"), PromptButton::new("Verwerfen")];
        window.prompt(PromptLevel::Warning, "Was nun?", None, &buttons, cx)
    });
    press(cx, "escape");
    assert!(is_asking(cx));
    press(cx, "enter");
    assert!(!is_asking(cx));
    assert_eq!(cx.foreground_executor.block_on(answer), Ok(0));
}

#[gpui::test]
fn a_notice_with_one_button_closes_with_escape(cx: &mut TestAppContext) {
    let (_shell, cx, _) = asking(cx);
    let _answer = cx.update(|window, cx| {
        let buttons = [PromptButton::ok("OK")];
        window.prompt(PromptLevel::Info, "Fertig", None, &buttons, cx)
    });
    press(cx, "escape");
    assert!(!is_asking(cx));
}

#[gpui::test]
fn the_window_behind_a_question_takes_no_clicks(cx: &mut TestAppContext) {
    let (shell, cx, _) = asking(cx);
    add_track(&shell, cx);
    let mute = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| s.song_page.read(cx).project().tracks[0].mute)
    };
    let id = shell.read_with(cx, |s, cx| s.song_page.read(cx).project().tracks[0].id.0);
    let at = bounds(cx, &format!("track-mute-{id}")).center();
    cx.simulate_click(at, gpui::Modifiers::default());
    assert!(mute(cx), "ohne Frage schaltet der Knopf");
    command(&shell, cx, FileCommand::New);
    cx.simulate_click(at, gpui::Modifiers::default());
    cx.run_until_parked();
    assert!(mute(cx), "unverändert");
    assert!(is_asking(cx), "ein Klick daneben antwortet nicht");
}

#[gpui::test]
fn many_long_paths_stay_readable_in_the_smallest_window(cx: &mut TestAppContext) {
    let (_shell, cx, _) = asking(cx);
    cx.simulate_resize(gpui::size(gpui::px(SMALLEST.0), gpui::px(SMALLEST.1)));
    let file = format!(
        "/daten/{}/Gesang Strophe.wav",
        "sehr-langer-ordner".repeat(6)
    );
    let detail = format!(
        "Diese Clips sind stumm:\n{}",
        [file.as_str(); 30].join("\n")
    );
    let _answer = cx.update(|window, cx| {
        let buttons = [PromptButton::ok("OK")];
        window.prompt(
            PromptLevel::Warning,
            "Es fehlt etwas",
            Some(&detail),
            &buttons,
            cx,
        )
    });
    cx.run_until_parked();
    let all = window(cx);
    assert_inside(cx, "prompt", all);
    let prompt = bounds(cx, "prompt");
    assert_inside(cx, "prompt-button-0", prompt);
    let text = bounds(cx, "prompt-detail");
    let (first, path) = (bounds(cx, "prompt-line-0"), bounds(cx, "prompt-line-1"));
    assert!(path.right() <= text.right(), "{path:?} in {text:?}");
    let lines = path.size.height / first.size.height;
    assert!(lines >= 2.0, "der Pfad bricht um: {lines}");
}
