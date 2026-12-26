//! Eine Ablage mit allen Spuren eines Songs: die Clips bleiben zueinander, wo sie sind.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{TestAppContext, VisualTestContext};
use rustdaw_model::{Clip, ClipContent, PPQ};

use super::*;
use crate::bpm_ask::BpmAnswer;
use crate::link::RecordingLink;
use crate::mock::demo_rows;
use crate::song::import::{AudioInfo, AudioProbe, ProbeError};
use crate::song::stretch::ClipStretcher;
use crate::tempo_detect::BeatInfo;

/// Eine Datei der Attrappe.
#[derive(Clone, Copy)]
struct File {
    name: &'static str,
    seconds: f64,
    /// Beginn des hörbaren Materials.
    silence: f64,
    /// Tempo, erster Taktanfang und Sicherheit, die die Erkennung meldet.
    beats: Option<(f64, f64, f32)>,
}

const fn file(
    name: &'static str,
    seconds: f64,
    silence: f64,
    beats: Option<(f64, f64, f32)>,
) -> File {
    File {
        name,
        seconds,
        silence,
        beats,
    }
}

/// Vier Spuren eines Songs mit 100 BPM. Der Takt beginnt bei 0,3 s, nur das Schlagzeug trifft ihn
/// sicher. Der Gesang ist vorn still, das Klavier passt laut Erkennung zu einem anderen Tempo.
const SONG: [File; 4] = [
    file("bass.wav", 180.0, 0.3, Some((100.0, 0.95, 0.7))),
    file("drums.wav", 180.05, 0.3, Some((100.0, 0.3, 0.95))),
    file("piano.wav", 179.98, 0.8, Some((133.0, 1.4, 0.6))),
    file("vocals.wav", 180.0, 21.0, Some((100.0, 21.7, 0.8))),
];

/// Liest, erkennt und dehnt nach der Liste, ohne Dateien.
struct Files(Vec<File>);

impl Files {
    fn find(&self, path: &Path) -> Option<File> {
        let name = path.file_name()?.to_str()?;
        self.0.iter().copied().find(|f| f.name == name)
    }
}

impl AudioProbe for Files {
    fn probe(&self, path: &Path) -> Result<AudioInfo, ProbeError> {
        // Eine gedehnte Datei heißt "<Verhältnis>|<Name>".
        let name = path.to_string_lossy().into_owned();
        let (ratio, name) = name
            .split_once('|')
            .map_or((1.0, name.as_str()), |(r, n)| (r.parse().unwrap(), n));
        let f = self.find(Path::new(name)).ok_or(ProbeError::Unsupported)?;
        let peak = |i: i32| f32::from(u8::from(f64::from(i) * 0.05 >= f.silence - 1e-6));
        Ok(AudioInfo {
            duration_seconds: f.seconds * ratio,
            peaks: (0..(f.seconds / 0.05).round() as i32).map(peak).collect(),
            detail: None,
        })
    }
}

impl TempoDetector for Files {
    fn detect(&self, path: &Path) -> Result<f64, String> {
        let found = self.find(path).and_then(|f| f.beats);
        found.map(|b| b.0).ok_or_else(|| "kein Tempo".to_owned())
    }

    fn beats(&self, path: &Path, bpm: f64, beats_per_bar: u32) -> Result<BeatInfo, String> {
        let f = self.find(path).ok_or("unbekannt")?;
        let (_, first_downbeat, confidence) = f.beats.ok_or("kein Takt")?;
        Ok(BeatInfo {
            first_downbeat,
            first_audible: f.silence,
            bar_seconds: 60.0 / bpm * f64::from(beats_per_bar),
            confidence,
            downbeat_confidence: 0.9,
        })
    }
}

impl ClipStretcher for Files {
    fn stretch(
        &self,
        source: &Path,
        ratio: f64,
        _algo: StretchAlgo,
        _file_name: &str,
    ) -> Result<PathBuf, String> {
        let name = source.file_name().unwrap().to_string_lossy();
        if name.starts_with("broken") {
            return Err("defekt".to_owned());
        }
        Ok(PathBuf::from(format!("{ratio}|{name}")))
    }
}

/// Shell mit leerem Projekt bei 120 BPM, die nach einem Import ohne Frage erkennt.
fn open(
    files: Vec<File>,
    cx: &mut TestAppContext,
) -> (Entity<Shell>, RecordingLink, &mut VisualTestContext) {
    let link = RecordingLink::new();
    let port = Box::new(link.clone());
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(port, demo_rows(), cx));
    shell.update(cx, |shell, cx| {
        let files = Arc::new(Files(files));
        shell.prefs.set_bpm_answer(Some(BpmAnswer::Detect));
        shell.set_audio_probe(files.clone(), cx);
        shell.set_clip_stretcher(files.clone(), cx);
        shell.set_tempo_detector(files);
    });
    cx.run_until_parked();
    (shell, link, cx)
}

/// Legt die Dateien bei `tick` ab, mit Alt, wenn das nicht der Anfang ist: ohne Alt beginnen
/// ganze Songs immer bei 0.
fn drop_files(shell: &Entity<Shell>, names: &[&str], tick: Tick, cx: &mut VisualTestContext) {
    let paths = names.iter().map(|n| Path::new("/song").join(n)).collect();
    shell.update(cx, |shell, cx| {
        shell.song_page.update(cx, |page, cx| {
            let target = DropTarget::new_track(tick).with_keep_track(tick > Tick::ZERO);
            page.import_files(paths, target, cx);
        });
    });
    cx.run_until_parked();
}

fn names(files: &[File]) -> Vec<&'static str> {
    files.iter().map(|f| f.name).collect()
}

/// Der Clip `name` mit dem Pfad seiner Datei.
fn clip(shell: &Entity<Shell>, name: &str, cx: &mut VisualTestContext) -> (Clip, String) {
    shell.read_with(cx, |shell, cx| {
        let page = shell.song_page.read(cx);
        let clips = page.project().tracks.iter().flat_map(|t| &t.clips);
        let clip = clips.clone().find(|c| c.name == name).expect(name).clone();
        assert!(matches!(clip.content, ClipContent::Audio { .. }));
        let targets = page.align_targets(&[clip.id]);
        (clip, targets[0].1.to_string_lossy().into_owned())
    })
}

/// Beginn und Offset, die alle Clips von `files` gemeinsam haben.
fn shared_place(shell: &Entity<Shell>, files: &[File], cx: &mut VisualTestContext) -> (Tick, Tick) {
    let mut places: Vec<(Tick, Tick)> = Vec::new();
    for f in files {
        let (c, _) = clip(shell, f.name.trim_end_matches(".wav"), cx);
        places.push((c.start, c.offset));
    }
    assert!(places.windows(2).all(|w| w[0] == w[1]), "{places:?}");
    places[0]
}

/// Das zuletzt an die Engine geschickte Tempo.
fn bpm(link: &RecordingLink) -> Option<f32> {
    let tempo = |c: &Command| match *c {
        Command::SetTempo { bpm } => Some(bpm),
        _ => None,
    };
    link.sent().iter().rev().find_map(tempo)
}

fn status(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.read_with(cx, |shell, _| {
        shell.status.as_ref().expect("Meldung").0.to_string()
    })
}

const LOOP: File = file("loop.wav", 8.0, 0.0, Some((120.0, 0.0, 0.9)));

#[gpui::test]
fn stems_in_an_empty_project_move_together(cx: &mut TestAppContext) {
    let (shell, link, cx) = open(SONG.to_vec(), cx);
    drop_files(&shell, &names(&SONG), Tick::ZERO, cx);
    // Der sicherste Taktanfang (0,3 s) liegt auf Takt 1, davor ist überall Stille.
    let (start, offset) = shared_place(&shell, &SONG, cx);
    assert_eq!(start, Tick::ZERO);
    // 0,3 s sind bei 100 BPM ein halber Schlag.
    assert_eq!(offset, Tick(PPQ / 2));
    assert_eq!(bpm(&link), Some(100.0));
    let text = status(&shell, cx);
    assert!(
        text.contains("4 Stems") && text.contains("gemeinsam ausgerichtet"),
        "{text}"
    );
}

#[gpui::test]
fn stems_keep_their_whole_length_at_the_new_tempo(cx: &mut TestAppContext) {
    let song = SONG.map(|f| File {
        beats: f.beats.map(|b| (150.0, b.1, b.2)),
        ..f
    });
    let (shell, link, cx) = open(song.to_vec(), cx);
    drop_files(&shell, &names(&song), Tick::ZERO, cx);
    assert_eq!(bpm(&link), Some(150.0));
    let (c, _) = clip(&shell, "bass", cx);
    let seconds = c.length.0 as f64 / PPQ as f64 * 60.0 / 150.0;
    assert!((seconds - 179.7).abs() < 0.01, "{seconds}");
}

#[gpui::test]
fn nothing_audible_is_cut_when_the_beat_starts_late(cx: &mut TestAppContext) {
    // Das Schlagzeug setzt erst nach 16 s ein, das Klavier spielt von Anfang an.
    let song = [
        file("drums.wav", 180.0, 16.1, Some((120.0, 16.1, 0.95))),
        file("piano.wav", 180.0, 0.0, Some((120.0, 0.7, 0.6))),
    ];
    let (shell, _, cx) = open(song.to_vec(), cx);
    drop_files(&shell, &names(&song), Tick::ZERO, cx);
    // 0,1 s nach links geht nicht ohne Verlust, und der Anfang bleibt bei 0.
    let place = shared_place(&shell, &song, cx);
    assert_eq!(place, (Tick::ZERO, Tick::ZERO));
    let text = status(&shell, cx);
    assert!(text.contains("schon etwas zu hören"), "{text}");
}

#[gpui::test]
fn stems_in_a_project_with_audio_move_together(cx: &mut TestAppContext) {
    let song = SONG.map(|f| File {
        beats: f.beats.map(|(b, d, c)| (b * 1.2, d, c)),
        ..f
    });
    let mut files = song.to_vec();
    files.push(LOOP);
    let (shell, link, cx) = open(files, cx);
    drop_files(&shell, &[LOOP.name], Tick::ZERO, cx);
    drop_files(&shell, &names(&song), Tick(4 * 4 * PPQ), cx);
    // Der Taktanfang bei 0,3 s kommt auf die nahe Taktlinie, die Clips beginnen früher.
    let place = shared_place(&shell, &song, cx);
    assert_eq!(place, (Tick(16 * PPQ - 576), Tick::ZERO));
    assert_eq!(bpm(&link), Some(120.0));
}

#[gpui::test]
fn stems_are_stretched_together_in_one_step(cx: &mut TestAppContext) {
    let song = [
        file("drums_100bpm.wav", 180.0, 0.3, Some((100.0, 0.3, 0.95))),
        file("vocals_100bpm.wav", 180.0, 21.0, Some((131.0, 21.7, 0.8))),
        file("pad_100bpm.wav", 180.0, 0.5, None),
    ];
    let mut files = song.to_vec();
    files.push(LOOP);
    let (shell, _, cx) = open(files, cx);
    drop_files(&shell, &[LOOP.name], Tick::ZERO, cx);
    drop_files(&shell, &names(&song), Tick(16 * PPQ), cx);
    let steps = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| shell.state.history().undo_len())
    };
    let ratio = 100.0 / 120.0;
    // 0,3 s werden 0,25 s, also ein halber Schlag bei 120 BPM.
    let place = shared_place(&shell, &song, cx);
    assert_eq!(place, (Tick(16 * PPQ - PPQ / 2), Tick::ZERO));
    for f in &song {
        let (c, path) = clip(&shell, f.name.trim_end_matches(".wav"), cx);
        assert_eq!(path, format!("{ratio}|{}", f.name));
        assert_eq!(c.length, Tick(300 * PPQ));
    }
    let text = status(&shell, cx);
    assert!(text.contains("3 Stems gemeinsam"), "{text}");
    // Ein Schritt zurück holt alle Originale.
    let before = steps(&shell, cx);
    shell.update(cx, |shell, cx| shell.undo(cx));
    assert_eq!(steps(&shell, cx), before - 1);
    assert_eq!(
        shared_place(&shell, &song, cx),
        (Tick(16 * PPQ), Tick::ZERO)
    );
    for f in &song {
        let (_, path) = clip(&shell, f.name.trim_end_matches(".wav"), cx);
        assert_eq!(path, format!("/song/{}", f.name));
    }
}

#[gpui::test]
fn one_failed_stretch_leaves_all_stems(cx: &mut TestAppContext) {
    let song = [
        file("drums_100bpm.wav", 180.0, 0.3, Some((100.0, 0.3, 0.95))),
        file("broken_100bpm.wav", 180.0, 0.3, None),
    ];
    let mut files = song.to_vec();
    files.push(LOOP);
    let (shell, _, cx) = open(files, cx);
    drop_files(&shell, &[LOOP.name], Tick::ZERO, cx);
    drop_files(&shell, &names(&song), Tick(16 * PPQ), cx);
    assert_eq!(
        shared_place(&shell, &song, cx),
        (Tick(16 * PPQ), Tick::ZERO)
    );
    let (_, path) = clip(&shell, "drums_100bpm", cx);
    assert_eq!(path, "/song/drums_100bpm.wav");
    let text = status(&shell, cx);
    assert!(text.contains("defekt"), "{text}");
}

#[gpui::test]
fn unsure_or_foreign_stems_stay_where_they_are(cx: &mut TestAppContext) {
    let unsure = SONG.map(|f| File {
        beats: f.beats.map(|(_, d, _)| (120.0, d, 0.3)),
        ..f
    });
    // 100 BPM nur geschätzt, für eine Dehnung ganzer Songs nicht sicher genug.
    for song in [unsure, SONG] {
        let mut files = song.to_vec();
        files.push(LOOP);
        let mut cx = cx.clone();
        let (shell, _, cx) = open(files, &mut cx);
        drop_files(&shell, &[LOOP.name], Tick::ZERO, cx);
        drop_files(&shell, &names(&song), Tick(16 * PPQ), cx);
        assert_eq!(
            shared_place(&shell, &song, cx),
            (Tick(16 * PPQ), Tick::ZERO)
        );
        let text = status(&shell, cx);
        assert!(
            text.contains("4 Stems") && text.contains("nicht verschoben"),
            "{text}"
        );
    }
}

#[gpui::test]
fn tempo_and_shift_of_stems_are_one_undo_step(cx: &mut TestAppContext) {
    let (shell, link, cx) = open(SONG.to_vec(), cx);
    drop_files(&shell, &names(&SONG), Tick::ZERO, cx);
    shell.update(cx, |shell, cx| shell.undo(cx));
    assert_eq!(bpm(&link), Some(120.0));
    assert_eq!(shared_place(&shell, &SONG, cx), (Tick::ZERO, Tick::ZERO));
}

#[gpui::test]
fn loops_are_still_aligned_one_by_one(cx: &mut TestAppContext) {
    let loops = [
        file("a.wav", 8.0, 0.1, Some((120.0, 0.1, 0.9))),
        file("b.wav", 8.0, 0.2, Some((120.0, 0.2, 0.9))),
    ];
    let (shell, _, cx) = open(loops.to_vec(), cx);
    drop_files(&shell, &names(&loops), Tick::ZERO, cx);
    assert_eq!(clip(&shell, "a", cx).0.offset, Tick(192));
    assert_eq!(clip(&shell, "b", cx).0.offset, Tick(384));
}

#[gpui::test]
fn stems_moved_during_the_detection_stay_as_they_are(cx: &mut TestAppContext) {
    let (shell, link, cx) = open(SONG.to_vec(), cx);
    let paths = SONG.iter().map(|f| Path::new("/song").join(f.name));
    let paths = paths.collect();
    shell.update(cx, |shell, cx| {
        shell.song_page.update(cx, |page, cx| {
            page.import_files(paths, DropTarget::new_track(Tick::ZERO), cx);
        });
    });
    let count = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            let tracks = &shell.song_page.read(cx).project().tracks;
            tracks.iter().map(|t| t.clips.len()).sum::<usize>()
        })
    };
    while count(cx) == 0 {
        assert!(cx.executor().tick(), "nichts mehr zu tun");
    }
    // Einer rückt weg: die übrigen richten sich nicht ohne ihn aus.
    shell.update(cx, |shell, cx| {
        shell.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |p| p.tracks[2].clips[0].start = Tick(500));
        });
    });
    cx.run_until_parked();
    let places: Vec<(Tick, Tick)> = SONG
        .iter()
        .map(|f| {
            let c = clip(&shell, f.name.trim_end_matches(".wav"), cx).0;
            (c.start, c.offset)
        })
        .collect();
    let still = (Tick::ZERO, Tick::ZERO);
    assert_eq!(places, [still, still, (Tick(500), Tick::ZERO), still]);
    assert_eq!(bpm(&link), Some(100.0));
    let text = status(&shell, cx);
    assert!(text.contains("schon bearbeitet"), "{text}");
}

/// Ein selbst gewähltes Tempo gilt: niemand dehnt oder verschiebt die Stems, auch nicht in einem
/// Projekt, das schon Audio hat.
#[gpui::test]
fn with_an_own_tempo_stems_stay_untouched(cx: &mut TestAppContext) {
    let song = [
        file("drums_100bpm.wav", 180.0, 0.3, Some((100.0, 0.3, 0.95))),
        file("vocals_100bpm.wav", 180.0, 21.0, Some((131.0, 21.7, 0.8))),
    ];
    for with_audio in [false, true] {
        let mut files = song.to_vec();
        files.push(LOOP);
        let (shell, link, cx) = open(files, &mut *cx);
        if with_audio {
            drop_files(&shell, &[LOOP.name], Tick::ZERO, cx);
        }
        shell.update(cx, |shell, cx| shell.set_own_tempo(Tick::ZERO, 120.0, cx));
        drop_files(&shell, &names(&song), Tick::ZERO, cx);
        let place = shared_place(&shell, &song, cx);
        assert_eq!(place, (Tick::ZERO, Tick::ZERO), "Audio: {with_audio}");
        for f in &song {
            let (_, path) = clip(&shell, f.name.trim_end_matches(".wav"), cx);
            assert_eq!(path, format!("/song/{}", f.name));
        }
        assert_ne!(bpm(&link), Some(100.0));
        let text = status(&shell, cx);
        assert!(text.contains("ein Tempo 120 BPM"), "{text}");
    }
}
