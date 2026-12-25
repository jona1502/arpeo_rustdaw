//! Das Tempo eintippen: Klick auf die Zahl, Ziffern, Enter. Ein eigenes Tempo gilt auch mit
//! eingeschaltetem Auto BPM.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{Modifiers, TestAppContext, VisualTestContext};
use rustdaw_model::PPQ;

use super::*;
use crate::bpm_ask::BpmAnswer;
use crate::mock::{MockEngine, demo_rows};
use crate::song::import::{AudioInfo, AudioProbe, ProbeError};

struct Port;

impl AudioProbe for Port {
    fn probe(&self, _path: &Path) -> Result<AudioInfo, ProbeError> {
        Ok(AudioInfo {
            duration_seconds: 8.0,
            peaks: vec![1.0; 100],
            detail: None,
        })
    }
}

impl TempoDetector for Port {
    fn detect(&self, _path: &Path) -> Result<f64, String> {
        Ok(150.0)
    }
}

/// Leeres Projekt bei 120 BPM mit Auto BPM an.
fn open(
    answer: Option<BpmAnswer>,
    cx: &mut TestAppContext,
) -> (Entity<Shell>, &mut VisualTestContext) {
    cx.update(|cx| cx.bind_keys(crate::global_key_bindings()));
    let link = Box::new(MockEngine::new(demo_rows()));
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    cx.simulate_resize(gpui::size(px(1280.0), px(800.0)));
    shell.update(cx, |shell, cx| {
        assert!(shell.chrome.auto_bpm);
        shell.prefs.set_bpm_answer(answer);
        shell.set_audio_probe(Arc::new(Port), cx);
        shell.set_tempo_detector(Arc::new(Port));
        shell.state.set_bpm(120.0, |_| None);
        shell.forward_events(cx);
        shell.publish_song(Instant::now(), cx);
    });
    cx.run_until_parked();
    (shell, cx)
}

fn click(id: &'static str, cx: &mut VisualTestContext) {
    let at = cx.debug_bounds(id).expect(id).center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

fn keys(text: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(text);
    cx.run_until_parked();
}

fn bpm(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> f32 {
    shell.read_with(cx, |shell, cx| {
        let map = shell.song_page.read(cx).start_tempo();
        assert_eq!(map, shell.state.transport.bpm, "Karte und Engine");
        map
    })
}

fn import(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, cx| {
        shell.song_page.update(cx, |page, cx| {
            let target = DropTarget::new_track(Tick::ZERO);
            page.import_files(vec![PathBuf::from("/m/a.wav")], target, cx);
        });
    });
    cx.run_until_parked();
}

#[gpui::test]
fn a_click_on_the_tempo_takes_a_typed_number(cx: &mut TestAppContext) {
    let (shell, cx) = open(None, cx);
    click("tr-bpm", cx);
    assert!(cx.debug_bounds("tr-bpm-input").is_some());
    keys("9 3 , 5 enter", cx);
    assert_eq!(bpm(&shell, cx), 93.5);
    assert!(cx.debug_bounds("tr-bpm-input").is_none());
    shell.update(cx, |shell, cx| shell.undo(cx));
    assert_eq!(bpm(&shell, cx), 120.0, "ein Schritt zurück");
}

#[gpui::test]
fn escape_and_nonsense_change_nothing(cx: &mut TestAppContext) {
    let (shell, cx) = open(None, cx);
    click("tr-bpm", cx);
    keys("9 0 escape", cx);
    assert!(cx.debug_bounds("tr-bpm-input").is_none());
    assert_eq!(bpm(&shell, cx), 120.0);
    // Außerhalb der Spanne bleibt das Feld offen und sagt, was geht.
    click("tr-bpm", cx);
    keys("9 9 9 enter", cx);
    assert!(cx.debug_bounds("tr-bpm-input").is_some());
    let text = shell.read_with(cx, |s, _| s.status.as_ref().map(|t| t.0.to_string()));
    assert!(text.is_some_and(|t| t.contains("20 bis 400")));
    keys("backspace enter", cx);
    assert_eq!(bpm(&shell, cx), 99.0);
}

#[gpui::test]
fn the_space_bar_does_not_play_while_typing(cx: &mut TestAppContext) {
    let (shell, cx) = open(None, cx);
    click("tr-bpm", cx);
    keys("space", cx);
    assert!(!shell.read_with(cx, |s, _| s.state.transport.playing));
    keys("8 0 enter space", cx);
    assert!(shell.read_with(cx, |s, _| s.state.transport.playing));
}

#[gpui::test]
fn a_click_elsewhere_takes_the_number(cx: &mut TestAppContext) {
    let (shell, cx) = open(None, cx);
    click("tr-bpm", cx);
    keys("1 4 0", cx);
    cx.simulate_click(gpui::point(px(640.0), px(500.0)), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(bpm(&shell, cx), 140.0);
}

#[gpui::test]
fn an_own_tempo_wins_over_auto_bpm(cx: &mut TestAppContext) {
    for answer in [None, Some(BpmAnswer::Detect)] {
        let (shell, cx) = open(answer, &mut *cx);
        click("tr-bpm", cx);
        // Auch wer das angezeigte Tempo bestätigt, hat es selbst gewählt.
        keys("1 2 0 enter", cx);
        import(&shell, cx);
        assert_eq!(bpm(&shell, cx), 120.0);
        assert!(shell.read_with(cx, |s, _| s.bpm_dialog.is_none()));
        let text = shell.read_with(cx, |s, _| s.status.as_ref().map(|t| t.0.to_string()));
        assert!(text.is_some_and(|t| t.contains("Dein Tempo 120 BPM bleibt")));
    }
}

#[gpui::test]
fn after_an_undo_auto_bpm_detects_again(cx: &mut TestAppContext) {
    let (shell, cx) = open(Some(BpmAnswer::Detect), cx);
    click("tr-bpm", cx);
    keys("9 0 enter", cx);
    shell.update(cx, |shell, cx| shell.undo(cx));
    import(&shell, cx);
    assert_eq!(bpm(&shell, cx), 150.0);
}

#[gpui::test]
fn behind_a_tempo_change_the_number_changes_that_part(cx: &mut TestAppContext) {
    let (shell, cx) = open(None, cx);
    let change = Tick(8 * PPQ);
    shell.update(cx, |shell, cx| {
        shell.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |p| p.tempo_map.set_tempo(change, 90.0));
        });
        shell.set_own_tempo(Tick(9 * PPQ), 100.0, cx);
    });
    cx.run_until_parked();
    let at = |tick, cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| s.song_page.read(cx).tempo_at(tick))
    };
    assert_eq!((at(Tick::ZERO, cx), at(change, cx)), (120.0, 100.0));
    shell.update(cx, |shell, cx| shell.undo(cx));
    assert_eq!(at(change, cx), 90.0);
}
