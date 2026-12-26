//! Wo eine Ablage beginnt, und dass eine späte Erkennung nichts verschiebt, was der Nutzer
//! inzwischen selbst gelegt hat.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{TestAppContext, VisualTestContext};
use rustdaw_model::{Clip, PPQ};

use super::*;
use crate::bpm_ask::BpmAnswer;
use crate::mock::{MockEngine, demo_rows};
use crate::song::import::{AudioInfo, AudioProbe, ProbeError};
use crate::song::stretch::ClipStretcher;
use crate::tempo_detect::BeatInfo;

/// Dateien heißen nach ihrer Länge ("8s.wav"), der Takt beginnt überall bei 0,3 s mit 150 BPM.
struct Port;

fn seconds(path: &Path) -> Option<f64> {
    let name = path.file_name()?.to_str()?;
    name.split_once("s.wav")?.0.parse().ok()
}

impl AudioProbe for Port {
    fn probe(&self, path: &Path) -> Result<AudioInfo, ProbeError> {
        Ok(AudioInfo {
            duration_seconds: seconds(path).ok_or(ProbeError::Unsupported)?,
            peaks: vec![1.0; 100],
            detail: None,
        })
    }
}

impl TempoDetector for Port {
    fn detect(&self, _path: &Path) -> Result<f64, String> {
        Ok(150.0)
    }

    fn beats(&self, _path: &Path, bpm: f64, beats_per_bar: u32) -> Result<BeatInfo, String> {
        Ok(BeatInfo {
            first_downbeat: 0.3,
            first_audible: 0.3,
            bar_seconds: 60.0 / bpm * f64::from(beats_per_bar),
            confidence: 0.9,
            downbeat_confidence: 0.9,
            beat_count: 120,
        })
    }
}

impl ClipStretcher for Port {
    fn stretch(
        &self,
        source: &Path,
        ratio: f64,
        _algo: StretchAlgo,
        _file_name: &str,
    ) -> Result<PathBuf, String> {
        let long = seconds(source).ok_or("unbekannt")? * ratio;
        Ok(PathBuf::from(format!("/gedehnt/{long}s.wav")))
    }
}

/// Leeres Projekt bei 120 BPM, erkannt wird ohne Frage.
fn open(answer: BpmAnswer, cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    let link = Box::new(MockEngine::new(demo_rows()));
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    shell.update(cx, |shell, cx| {
        shell.prefs.set_bpm_answer(Some(answer));
        shell.set_audio_probe(Arc::new(Port), cx);
        shell.set_clip_stretcher(Arc::new(Port), cx);
        shell.set_tempo_detector(Arc::new(Port));
        shell.state.set_bpm(120.0, |_| None);
        shell.forward_events(cx);
        shell.publish_song(Instant::now(), cx);
    });
    cx.run_until_parked();
    (shell, cx)
}

/// Wo der Zeiger beim Ablegen steht: Takt 5 und ein Schlag.
const MOUSE: Tick = Tick(17 * PPQ);

fn drop_at_mouse(
    shell: &Entity<Shell>,
    names: &[&str],
    keep_track: bool,
    cx: &mut VisualTestContext,
) {
    let paths = names.iter().map(|n| Path::new("/m").join(n)).collect();
    shell.update(cx, |shell, cx| {
        shell.song_page.update(cx, |page, cx| {
            let target = DropTarget::new_track(MOUSE).with_keep_track(keep_track);
            page.import_files(paths, target, cx);
        });
    });
}

fn clips(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<Clip> {
    shell.read_with(cx, |shell, cx| {
        let tracks = &shell.song_page.read(cx).project().tracks;
        tracks.iter().flat_map(|t| t.clips.clone()).collect()
    })
}

fn starts(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<Tick> {
    clips(shell, cx).iter().map(|c| c.start).collect()
}

/// Führt nur den nächsten Schritt im Hintergrund aus, bis `done` gilt.
fn step_until(cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    for _ in 0..10_000 {
        if done(cx) {
            return;
        }
        assert!(cx.executor().tick(), "nichts mehr zu tun");
    }
    panic!("wird nicht fertig");
}

fn move_first_clip(shell: &Entity<Shell>, to: Tick, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, cx| {
        shell.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |p| {
                let clip = p.tracks.iter_mut().flat_map(|t| &mut t.clips).last();
                clip.expect("Clip").start = to;
            });
        });
    });
}

#[gpui::test]
fn the_first_drop_into_an_empty_song_begins_at_zero(cx: &mut TestAppContext) {
    let (shell, cx) = open(BpmAnswer::Skip, cx);
    drop_at_mouse(&shell, &["8s.wav", "9s.wav"], false, cx);
    cx.run_until_parked();
    assert_eq!(starts(&shell, cx), [Tick::ZERO, Tick::ZERO]);
}

#[gpui::test]
fn later_loops_begin_at_the_mouse_and_songs_at_zero(cx: &mut TestAppContext) {
    let (shell, cx) = open(BpmAnswer::Skip, cx);
    shell.update(cx, |shell, _| shell.prefs.set_warp_import(false));
    drop_at_mouse(&shell, &["8s.wav"], false, cx);
    cx.run_until_parked();
    drop_at_mouse(&shell, &["9s.wav", "61s.wav"], false, cx);
    cx.run_until_parked();
    assert_eq!(starts(&shell, cx), [Tick::ZERO, MOUSE, Tick::ZERO]);
}

#[gpui::test]
fn with_alt_the_mouse_always_decides(cx: &mut TestAppContext) {
    let (shell, cx) = open(BpmAnswer::Skip, cx);
    drop_at_mouse(&shell, &["200s.wav"], true, cx);
    cx.run_until_parked();
    assert_eq!(starts(&shell, cx), [MOUSE]);
}

#[gpui::test]
fn aligning_does_not_move_a_clip_away_from_zero(cx: &mut TestAppContext) {
    let (shell, cx) = open(BpmAnswer::Detect, cx);
    drop_at_mouse(&shell, &["200s.wav"], false, cx);
    cx.run_until_parked();
    let clips = clips(&shell, cx);
    assert_eq!((clips.len(), clips[0].start), (1, Tick::ZERO));
    assert_ne!(clips[0].offset, Tick::ZERO, "die Stille vorn fällt weg");
}

#[gpui::test]
fn a_clip_moved_during_the_detection_stays_there(cx: &mut TestAppContext) {
    let (shell, cx) = open(BpmAnswer::Detect, cx);
    drop_at_mouse(&shell, &["8s.wav"], false, cx);
    step_until(cx, |cx| !clips(&shell, cx).is_empty());
    let to = Tick(5 * PPQ + 7);
    move_first_clip(&shell, to, cx);
    cx.run_until_parked();
    let clips = clips(&shell, cx);
    assert_eq!((clips[0].start, clips[0].offset), (to, Tick::ZERO));
    let bpm = shell.read_with(cx, |shell, _| shell.state.transport.bpm);
    assert_eq!(bpm, 150.0, "das Tempo gilt trotzdem");
    let text = shell.read_with(cx, |s, _| s.status.as_ref().map(|t| t.0.to_string()));
    assert!(
        text.as_ref().is_some_and(|t| t.contains("bleibt")),
        "{text:?}"
    );
}

#[gpui::test]
fn a_tempo_set_by_hand_during_the_detection_stays(cx: &mut TestAppContext) {
    let (shell, cx) = open(BpmAnswer::Detect, cx);
    drop_at_mouse(&shell, &["8s.wav"], false, cx);
    step_until(cx, |cx| !clips(&shell, cx).is_empty());
    shell.update(cx, |shell, cx| shell.nudge_bpm(10.0, cx));
    cx.run_until_parked();
    let bpm = shell.read_with(cx, |shell, _| shell.state.transport.bpm);
    assert_eq!(bpm, 130.0);
}

#[gpui::test]
fn a_loop_moved_during_its_stretch_stays_there(cx: &mut TestAppContext) {
    let (shell, cx) = open(BpmAnswer::Skip, cx);
    drop_at_mouse(&shell, &["8s.wav"], false, cx);
    cx.run_until_parked();
    // Das Projekt hat jetzt Audio und bleibt bei 120: der zweite Loop wird gedehnt.
    drop_at_mouse(&shell, &["16s.wav"], false, cx);
    step_until(cx, |cx| clips(&shell, cx).len() == 2);
    let to = Tick(9 * PPQ + 11);
    move_first_clip(&shell, to, cx);
    cx.run_until_parked();
    let clips = clips(&shell, cx);
    assert_eq!((clips[1].start, clips[1].offset), (to, Tick::ZERO));
    assert_eq!(clips[1].length, Tick(40 * PPQ), "gedehnt von 16 auf 20 s");
}

/// Ein Loop über ganze Takte beginnt auf der Eins, auch wenn sein stärkster Schlag woanders liegt:
/// er springt nicht um Schläge, nichts fällt weg, und der Beginn liegt genau auf der Taktlinie.
#[gpui::test]
fn a_loop_of_whole_bars_keeps_its_beginning(cx: &mut TestAppContext) {
    let (shell, cx) = open(BpmAnswer::Detect, cx);
    // Fünf Takte bei 150 BPM. Die erste Ablage gibt das Tempo vor.
    drop_at_mouse(&shell, &["8s.wav"], false, cx);
    cx.run_until_parked();
    // Zehn Takte, an der Maus. Danach einer, der bei 120 BPM gedehnt wird.
    drop_at_mouse(&shell, &["16s.wav"], false, cx);
    cx.run_until_parked();
    shell.update(cx, |shell, cx| shell.nudge_bpm(-30.0, cx));
    drop_at_mouse(&shell, &["9.6s.wav"], false, cx);
    cx.run_until_parked();
    let clips = clips(&shell, cx);
    let places: Vec<(Tick, Tick)> = clips.iter().map(|c| (c.start, c.offset)).collect();
    let bar = Tick(16 * PPQ);
    assert_eq!(places[0], (Tick::ZERO, Tick::ZERO));
    assert_eq!(places[1..], [(bar, Tick::ZERO), (bar, Tick::ZERO)]);
    assert_eq!(clips[2].length, Tick(24 * PPQ), "sechs Takte, gedehnt");
}

#[gpui::test]
fn a_loop_with_a_lead_in_is_still_aligned_by_its_beats(cx: &mut TestAppContext) {
    let (shell, cx) = open(BpmAnswer::Detect, cx);
    drop_at_mouse(&shell, &["7s.wav"], false, cx);
    cx.run_until_parked();
    let clip = clips(&shell, cx).remove(0);
    assert_eq!((clip.start, clip.offset), (Tick::ZERO, Tick(720)));
}
