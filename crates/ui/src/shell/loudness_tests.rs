//! Das Fenster des Lautheitsmessers in der ganzen Shell: Zahlen, Knöpfe, Markierungen und die
//! Messung des ganzen Songs.

use std::sync::Mutex;

use gpui::{Modifiers, TestAppContext, VisualTestContext, px, size};

use super::*;
use crate::link::RecordingLink;
use crate::loudness::{KEEP, LoudnessFrame, PRESET, TRACE_TICKS, TracePoint};
use crate::mock::demo_rows;
use crate::song::export::{ExportRequest, Exporter};

const KEY: Key = (InsertOwner::Master, 0);

fn kind() -> FxKind {
    FxKind::from_name("Loudness").unwrap()
}

/// Eine Shell mit dem Messer auf dem Master, das Fenster ist offen.
fn open(
    advanced: bool,
    cx: &mut TestAppContext,
) -> (Entity<Shell>, RecordingLink, &mut VisualTestContext) {
    let probe = RecordingLink::new();
    let link = Box::new(probe.clone());
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    cx.simulate_resize(size(px(1280.0), px(800.0)));
    shell.update(cx, |shell, cx| {
        shell.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |project| {
                *project = crate::song::demo::demo_project();
                project.master_inserts[0] = Slot::built_in("Loudness");
            });
        });
        shell.set_advanced_effects(advanced, cx);
        shell.effects.request(KEY);
        cx.notify();
    });
    cx.run_until_parked();
    (shell, probe, cx)
}

fn tick(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, cx| {
        shell.sync_loudness(Instant::now(), 0.1, cx);
    });
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let at = cx.debug_bounds(id).expect(id).center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

/// Ein Song mit zwei Stellen über der Grenze.
fn measured() -> LoudnessFrame {
    let point = |i: u64| TracePoint {
        momentary: -10.0,
        short: -12.0,
        peak: if i == 200 || i == 900 { 0.4 } else { -3.0 },
        peak_tick: Tick(i * TRACE_TICKS + 7),
    };
    LoudnessFrame {
        integrated: Some(-12.3),
        true_peak: Some(0.4),
        peak_tick: Some(Tick(200 * TRACE_TICKS + 7)),
        distribution: vec![1; 60],
        trace: (0..1_000).map(point).collect(),
        ..LoudnessFrame::default()
    }
}

fn view(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<LoudnessView> {
    shell.read_with(cx, |s, _| {
        let (key, view) = s.effects.open_loudness().next().unwrap();
        assert_eq!(key, KEY);
        view.clone()
    })
}

#[gpui::test]
fn both_views_fit_on_a_small_screen_with_all_their_buttons(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(false, cx);
    probe.set_loudness(measured());
    for advanced in [false, true] {
        shell.update(cx, |s, cx| s.set_advanced_effects(advanced, cx));
        tick(&shell, cx);
        for id in [
            "loudness-peak",
            "loudness-reset",
            "loudness-keep",
            "loudness-song",
        ] {
            let b = cx.debug_bounds(id).expect(id);
            assert!(b.right() < px(1280.0) && b.bottom() < px(800.0), "{b:?}");
        }
        assert_eq!(cx.debug_bounds("loudness-marker-0").is_some(), advanced);
        // "Zurücksetzen" gibt es nur einmal, für die Messwerte.
        assert!(cx.debug_bounds("effect-reset").is_none());
    }
}

#[gpui::test]
fn the_buttons_reach_the_engine_and_the_preset_the_values(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(false, cx);
    probe.set_loudness(measured());
    tick(&shell, cx);
    assert_eq!(
        view(&shell, cx).read_with(cx, |v, _| v.frame().clone()),
        measured()
    );
    click(cx, "loudness-reset");
    assert!(probe.order().contains(&"reset_loudness 0".to_owned()));
    let value = |cx: &mut VisualTestContext, i: usize| {
        shell.read_with(cx, |s, _| s.effects.values().values(KEY, kind())[i])
    };
    assert_eq!(value(cx, KEEP), 0.0);
    click(cx, "loudness-keep");
    assert_eq!(value(cx, KEEP), 1.0);
    shell.update(cx, |s, cx| s.set_advanced_effects(true, cx));
    cx.run_until_parked();
    click(cx, "fx-main-1");
    assert_eq!(value(cx, PRESET), 1.0);
}

#[gpui::test]
fn a_marker_jumps_to_its_peak_and_keeps_the_values(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(true, cx);
    probe.set_loudness(measured());
    tick(&shell, cx);
    assert!(cx.debug_bounds("loudness-marker-1").is_some());
    assert!(cx.debug_bounds("loudness-marker-2").is_none());
    click(cx, "loudness-marker-1");
    let tick_of = 900 * TRACE_TICKS + 7;
    let order = probe.order();
    let tail = &order[order.len() - 3..];
    assert_eq!(tail[0], "hold_loudness true");
    assert_eq!(tail[1], format!("Seek {{ tick: {tick_of} }}"));
    assert_eq!(tail[2], "hold_loudness false");
    let head = shell.read_with(cx, |s, cx| {
        s.song_page.read(cx).playhead_at(Instant::now(), cx)
    });
    assert_eq!(head, Tick(tick_of));
    click(cx, "loudness-peak-place");
    let sent = probe.sent();
    let first = 200 * TRACE_TICKS + 7;
    assert_eq!(sent.last(), Some(&Command::Seek { tick: first }));
}

#[gpui::test]
fn in_bypass_the_last_values_stay(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(false, cx);
    probe.set_loudness(measured());
    tick(&shell, cx);
    shell.update(cx, |s, cx| s.effect_bypass(KEY, cx));
    probe.set_loudness(LoudnessFrame::default());
    tick(&shell, cx);
    let shown =
        |cx: &mut VisualTestContext| view(&shell, cx).read_with(cx, |v, _| v.frame().clone());
    assert_eq!(shown(cx), measured());
    shell.update(cx, |s, cx| s.effect_bypass(KEY, cx));
    tick(&shell, cx);
    assert_eq!(shown(cx), LoudnessFrame::default());
}

/// Misst sofort und merkt sich den Auftrag.
struct Fake {
    seen: Mutex<Vec<ExportRequest>>,
    answer: Result<SongLoudness, String>,
}

impl Exporter for Fake {
    fn default_dir(&self) -> Option<PathBuf> {
        None
    }

    fn default_rate(&self) -> u32 {
        96_000
    }

    fn default_name(&self, _: &str) -> String {
        String::new()
    }

    fn export(&self, _: &ExportRequest, _: &ExportProgress) -> Result<Vec<PathBuf>, String> {
        Err("nicht gefragt".to_owned())
    }

    fn measure(
        &self,
        request: &ExportRequest,
        progress: &ExportProgress,
    ) -> Result<SongLoudness, String> {
        self.seen.lock().unwrap().push(request.clone());
        if progress.is_cancelled() {
            return Err("Abgebrochen".to_owned());
        }
        self.answer.clone()
    }
}

#[gpui::test]
fn the_whole_song_is_measured_and_grows_stale_with_the_sound(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(false, cx);
    let result = SongLoudness {
        integrated: Some(-9.5),
        true_peak: Some(-0.2),
        peak_tick: Some(Tick(1_927)),
    };
    let fake = Arc::new(Fake {
        seen: Mutex::default(),
        answer: Ok(result),
    });
    shell.update(cx, |s, _| s.set_exporter(fake.clone()));
    let whole = |cx: &mut VisualTestContext| {
        tick(&shell, cx);
        view(&shell, cx).read_with(cx, |v, _| v.whole().clone())
    };
    assert_eq!(whole(cx), SongState::Idle);
    click(cx, "loudness-song");
    let done = |stale| SongState::Done { result, stale };
    assert_eq!(whole(cx), done(false));
    {
        let seen = fake.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].settings.sample_rate, 96_000);
        assert!(!seen[0].project.tracks.is_empty());
    }
    // Ein anderes Ziel ändert den Klang nicht, ein leiserer Master schon.
    shell.update(cx, |s, cx| s.set_effect_param(KEY, kind(), PRESET, 2.0, cx));
    assert_eq!(whole(cx), done(false));
    let track = shell.read_with(cx, |s, cx| s.song_page.read(cx).project().tracks[0].id);
    let eq = (InsertOwner::Track(track), 0);
    shell.update(cx, |s, cx| s.set_effect_param(eq, FxKind::Eq, 2, 6.0, cx));
    assert_eq!(whole(cx), done(true));
    click(cx, "loudness-song");
    assert_eq!(whole(cx), done(false));
    shell.update(cx, |s, cx| s.set_master_db(-3.0, cx));
    assert_eq!(whole(cx), done(true));
}

#[gpui::test]
fn a_cancelled_measurement_leaves_the_old_result(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(false, cx);
    let failing = Fake {
        seen: Mutex::default(),
        answer: Err("Der Song ist leer".to_owned()),
    };
    shell.update(cx, |s, cx| {
        s.set_exporter(Arc::new(failing));
        s.measure_song(cx);
        // Läuft noch: der Knopf heißt jetzt "Abbrechen", ein zweiter Start tut nichts.
        s.measure_song(cx);
        assert!(s.meters.job.is_some());
        s.abort_measuring();
    });
    cx.run_until_parked();
    let whole = |cx: &mut VisualTestContext| {
        tick(&shell, cx);
        view(&shell, cx).read_with(cx, |v, _| v.whole().clone())
    };
    assert_eq!(whole(cx), SongState::Idle);
    click(cx, "loudness-song");
    assert_eq!(whole(cx), SongState::Failed("Der Song ist leer".to_owned()));
}
