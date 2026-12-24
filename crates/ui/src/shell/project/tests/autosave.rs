//! Autosave und Wiederherstellen durch die Shell.

use super::*;
use crate::persist::Recovery;

/// Ein Angebot für das gespeicherte Projekt "Lied".
fn offer(store: &FakeStore) -> Recovery {
    let recovery = Recovery {
        backup: PathBuf::from("/projects/Lied/Backup/stand.rustdaw"),
        file: Some(PathBuf::from("/projects/Lied/Lied.rustdaw")),
        label: "Lied, 2026-03-01 12:00:00 UTC".to_owned(),
        marker: PathBuf::from("/running/1"),
    };
    put(
        store,
        "/projects/Lied/Backup/stand.rustdaw",
        stored("/x/take.wav"),
        &[],
    );
    store.state().recovery = Some(recovery.clone());
    recovery
}

fn tick(shell: &Entity<Shell>, cx: &mut VisualTestContext, at: Instant) {
    shell.update(cx, |s, cx| s.project_tick(at, cx));
    cx.run_until_parked();
}

fn autosaves(store: &FakeStore) -> usize {
    store.state().autosaves.len()
}

#[gpui::test]
fn autosave_runs_every_five_minutes_and_only_after_a_change(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    let start = Instant::now();
    let minutes = |m: u64| start + Duration::from_secs(m * 60);
    tick(&shell, cx, start);
    tick(&shell, cx, minutes(6));
    assert_eq!(autosaves(&store), 0, "nichts geändert");

    add_track(&shell, cx);
    tick(&shell, cx, minutes(7));
    assert_eq!(autosaves(&store), 0, "noch nicht fällig");
    tick(&shell, cx, minutes(12));
    assert_eq!(autosaves(&store), 1);
    tick(&shell, cx, minutes(18));
    assert_eq!(autosaves(&store), 1, "seitdem nichts geändert");

    add_track(&shell, cx);
    tick(&shell, cx, minutes(24));
    assert_eq!(autosaves(&store), 2);
    assert!(unsaved(&shell, cx), "eine Sicherung ist kein Speichern");
    assert!(store.state().saves.is_empty());
}

#[gpui::test]
fn a_failed_autosave_says_so_and_is_tried_again(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    store.state().autosave_fail = Some("Platte voll".to_owned());
    add_track(&shell, cx);
    let start = Instant::now();
    tick(&shell, cx, start);
    tick(&shell, cx, start + Duration::from_secs(360));
    let status = shell.read_with(cx, |s, _| s.status.clone().map(|(text, _)| text));
    assert!(
        status.is_some_and(|t| t.contains("Platte voll")),
        "die Meldung nennt den Grund"
    );
    tick(&shell, cx, start + Duration::from_secs(720));
    assert_eq!(autosaves(&store), 2);
}

#[gpui::test]
fn after_a_crash_the_backup_is_restored_as_unsaved(cx: &mut TestAppContext) {
    let store = Arc::new(FakeStore::default());
    let recovery = offer(&store);
    let (shell, cx) = shell_with(cx, &store);
    assert!(prompt_text(cx).contains(&recovery.label));
    answer(cx, "Wiederherstellen");

    assert_eq!(track_count(&shell, cx), 1);
    let file = shell.read_with(cx, |s, _| s.project_file().map(Path::to_path_buf));
    assert_eq!(file, recovery.file);
    assert!(unsaved(&shell, cx));
    assert!(shell.read_with(cx, |s, _| s.chrome.unsaved));
    assert_eq!(store.state().resumed, 1);

    command(&shell, cx, FileCommand::Save);
    assert!(!unsaved(&shell, cx));
}

#[gpui::test]
fn a_declined_recovery_is_dismissed_and_changes_nothing(cx: &mut TestAppContext) {
    let store = Arc::new(FakeStore::default());
    offer(&store);
    let (shell, cx) = shell_with(cx, &store);
    let before = track_count(&shell, cx);
    answer(cx, "Verwerfen");
    assert_eq!(track_count(&shell, cx), before);
    assert!(!unsaved(&shell, cx));
    let state = store.state();
    assert_eq!((state.dismissed, state.resumed), (1, 0));
}

#[gpui::test]
fn closing_the_window_tells_the_store(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    add_track(&shell, cx);
    assert!(!cx.simulate_close(), "erst die Frage");
    cx.run_until_parked();
    assert_eq!(store.state().closed, 0);
    answer(cx, "Verwerfen");
    assert_eq!(store.state().closed, 1);
}
