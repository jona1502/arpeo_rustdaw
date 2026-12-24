//! Ein Tempo Wechsel dehnt nichts: Audio bleibt gleich lang in Sekunden, Bild und Ton liegen
//! übereinander, und Rückgängig stellt jeden Tick wieder her.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{TestAppContext, VisualTestContext};
use rustdaw_model::{
    AssetId, Clip, ClipContent, CompSegment, Fades, Note, PPQ, Project, Take, TakeGroup,
    TakeGroupId, TakeId,
};

use super::*;
use crate::bpm_ask::BpmAnswer;
use crate::mock::{MockEngine, demo_rows};
use crate::song::import::{AudioInfo, AudioProbe, ProbeError};
use crate::song::publish::ClickSettings;

/// Länge der Datei in Sekunden.
const FILE: f64 = 240.0;

struct Port;

impl AudioProbe for Port {
    fn probe(&self, _path: &Path) -> Result<AudioInfo, ProbeError> {
        Ok(AudioInfo {
            duration_seconds: FILE,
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

/// Shell mit einer Datei ab Takt 3 auf der ersten Spur, noch bei 120 BPM.
fn open(answer: BpmAnswer, cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    let link = Box::new(MockEngine::new(demo_rows()));
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    shell.update(cx, |shell, cx| {
        shell.prefs.set_bpm_answer(Some(answer));
        shell.set_audio_probe(Arc::new(Port), cx);
        shell.set_tempo_detector(Arc::new(Port));
        shell.state.set_bpm(120.0, |_| None);
        shell.forward_events(cx);
        shell.publish_song(Instant::now(), cx);
        shell.song_page.update(cx, |page, cx| {
            let target = DropTarget::new_track(Tick(8 * PPQ));
            page.import_files(vec![PathBuf::from("/m/song.wav")], target, cx);
        });
    });
    cx.run_until_parked();
    shell.update(cx, |shell, cx| shell.publish_song(Instant::now(), cx));
    (shell, cx)
}

fn edit(shell: &Entity<Shell>, cx: &mut VisualTestContext, f: impl FnOnce(&mut Project)) {
    shell.update(cx, |shell, cx| {
        shell
            .song_page
            .update(cx, |page, cx| page.edit_project(cx, f));
    });
}

fn project(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Project {
    shell.read_with(cx, |shell, cx| shell.song_page.read(cx).project().clone())
}

fn nudge(shell: &Entity<Shell>, by: f32, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, cx| {
        shell.nudge_bpm(by, cx);
        shell.publish_song(Instant::now(), cx);
    });
}

fn undo(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, cx| {
        shell.undo(cx);
        shell.publish_song(Instant::now(), cx);
    });
}

/// Beginn der Datei im Clip, Länge und Blenden in Sekunden.
fn seconds(shell: &Entity<Shell>, clip: &Clip, cx: &mut VisualTestContext) -> [f64; 4] {
    shell.read_with(cx, |shell, cx| {
        let page = shell.song_page.read(cx);
        let map = &page.project().tempo_map;
        let at = |tick: Tick| map.tick_to_seconds(tick);
        let ClipContent::Audio { asset, fades, .. } = &clip.content else {
            panic!("kein Audio");
        };
        let bpm = shell.state.transport.bpm;
        let stand = page.song_snapshot(1, bpm, false, ClickSettings::default(), cx);
        let source = stand.assets.iter().find(|a| a.id == *asset);
        let nominal = source.expect("Datei").nominal_ticks;
        [
            clip.offset.0 as f64 / nominal.0 as f64 * FILE,
            at(clip.end()) - at(clip.start),
            at(clip.start.saturating_add(fades.fade_in)) - at(clip.start),
            at(clip.end()) - at(clip.end().saturating_sub(fades.fade_out)),
        ]
    })
}

fn close(a: [f64; 4], b: [f64; 4]) {
    // Ein Tick bei 60 BPM.
    let tick = 1.0 / PPQ as f64;
    assert!(
        a.iter().zip(&b).all(|(a, b)| (a - b).abs() < tick),
        "{a:?} {b:?}"
    );
}

/// Kürzt den Clip von Hand: ab 10 s der Datei, 20 s lang, mit Blenden.
fn trim(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    edit(shell, cx, |p| {
        let clip = &mut p.tracks[0].clips[0];
        clip.offset = Tick(20 * PPQ);
        clip.length = Tick(40 * PPQ);
        if let ClipContent::Audio { fades, .. } = &mut clip.content {
            *fades = Fades {
                fade_in: Tick(PPQ),
                fade_out: Tick(3 * PPQ),
                ..Fades::NONE
            };
        }
    });
}

fn first(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Clip {
    project(shell, cx).tracks[0].clips[0].clone()
}

#[gpui::test]
fn a_detected_tempo_keeps_the_whole_file(cx: &mut TestAppContext) {
    let (shell, cx) = open(BpmAnswer::Detect, cx);
    let clip = first(&shell, cx);
    assert_eq!(project(&shell, cx).tempo_map.tempo_at(Tick::ZERO), 150.0);
    close(seconds(&shell, &clip, cx), [0.0, FILE, 0.0, 0.0]);
    undo(&shell, cx);
    let clip = first(&shell, cx);
    assert_eq!(clip.length, Tick(480 * PPQ));
    assert_eq!(project(&shell, cx).tempo_map.tempo_at(Tick::ZERO), 120.0);
}

#[gpui::test]
fn a_trimmed_clip_plays_the_same_seconds_at_any_tempo(cx: &mut TestAppContext) {
    let (shell, cx) = open(BpmAnswer::Skip, cx);
    trim(&shell, cx);
    let clip = first(&shell, cx);
    nudge(&shell, -47.0, cx);
    let slow = first(&shell, cx);
    assert_eq!(slow.start, clip.start, "der Beginn bleibt auf dem Raster");
    close(seconds(&shell, &slow, cx), [10.0, 20.0, 0.5, 1.5]);
    undo(&shell, cx);
    assert_eq!(first(&shell, cx), clip);
    shell.update(cx, |shell, cx| shell.redo(cx));
    assert_eq!(first(&shell, cx), slow);
}

#[gpui::test]
fn many_small_steps_add_no_rounding(cx: &mut TestAppContext) {
    let (shell, cx) = open(BpmAnswer::Skip, cx);
    trim(&shell, cx);
    edit(&shell, cx, |p| p.tracks[0].clips[0].length = Tick(40_001));
    let clip = first(&shell, cx);
    for step in 0..400 {
        nudge(&shell, if step < 200 { 0.7 } else { -0.7 }, cx);
    }
    // Zurück am Anfang (das Tempo selbst rechnet in f32), jeder Tick wie vorher.
    let bpm = shell.read_with(cx, |shell, _| shell.state.transport.bpm);
    nudge(&shell, 120.0 - bpm, cx);
    assert_eq!(first(&shell, cx), clip);
}

#[gpui::test]
fn midi_keeps_its_ticks(cx: &mut TestAppContext) {
    let (shell, cx) = open(BpmAnswer::Skip, cx);
    edit(&shell, cx, |p| {
        p.tracks[0].clips[0].content = ClipContent::Midi {
            notes: Vec::<Note>::new(),
        };
    });
    let clip = first(&shell, cx);
    nudge(&shell, 30.0, cx);
    assert_eq!(first(&shell, cx), clip);
}

#[gpui::test]
fn slices_do_not_start_to_overlap(cx: &mut TestAppContext) {
    let (shell, cx) = open(BpmAnswer::Skip, cx);
    trim(&shell, cx);
    edit(&shell, cx, |p| {
        let mut next = p.tracks[0].clips[0].clone();
        next.id = p.next_clip_id();
        next.start = p.tracks[0].clips[0].end();
        p.tracks[0].clips.push(next);
    });
    let before = project(&shell, cx).tracks[0].clips.clone();
    nudge(&shell, 60.0, cx);
    let clips = project(&shell, cx).tracks[0].clips.clone();
    assert_eq!(clips[0].end(), clips[1].start);
    close(seconds(&shell, &clips[1], cx), [10.0, 20.0, 0.5, 1.5]);
    nudge(&shell, -60.0, cx);
    assert_eq!(project(&shell, cx).tracks[0].clips, before);
}

#[gpui::test]
fn takes_and_their_comp_follow(cx: &mut TestAppContext) {
    let (shell, cx) = open(BpmAnswer::Skip, cx);
    edit(&shell, cx, |p| {
        let asset = match p.tracks[0].clips[0].content {
            ClipContent::Audio { asset, .. } => asset,
            ClipContent::Midi { .. } => AssetId(0),
        };
        let take = |id: u32, offset: u64| Take {
            id: TakeId(id),
            name: format!("Take {id}"),
            asset,
            offset: Tick(offset),
            lead: Tick::ZERO,
            length: Tick(8 * PPQ),
            gain_db: 0.0,
        };
        let piece = |take: u32, start: u64| CompSegment {
            take: TakeId(take),
            start: Tick(start),
            length: Tick(4 * PPQ),
            fade_in: Tick::ZERO,
            fade_out: Tick::ZERO,
        };
        let group = TakeGroup {
            id: TakeGroupId(1),
            start: Tick::ZERO,
            length: Tick(8 * PPQ),
            takes: vec![take(1, 0), take(2, 8 * PPQ)],
            comp: vec![piece(1, 0), piece(2, 4 * PPQ)],
        };
        let clips = group.materialize(|| p.next_clip_id());
        p.tracks[0].clips = clips;
        p.tracks[0].take_groups = vec![group];
    });
    let before = project(&shell, cx).tracks[0].clone();
    nudge(&shell, 60.0, cx);
    let track = project(&shell, cx).tracks[0].clone();
    // Take 2 beginnt weiter bei 4 s der Datei, sein Stück 4 Schläge (jetzt 1,33 s) später.
    let ids = |t: &rustdaw_model::Track| t.clips.iter().map(|c| c.id).collect::<Vec<_>>();
    assert_eq!(ids(&track), ids(&before));
    assert_eq!(track.clips[1].start, Tick(4 * PPQ));
    let offset = seconds(&shell, &track.clips[1], cx)[0];
    assert!((offset - (4.0 + 4.0 / 3.0)).abs() < 0.002, "{offset}");
    assert_eq!(track.take_groups[0].takes[1].offset, Tick(12 * PPQ));
    undo(&shell, cx);
    assert_eq!(project(&shell, cx).tracks[0], before);
}
