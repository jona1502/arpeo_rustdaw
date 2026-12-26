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
            // Eine Datei "schlag…" hat nur zwei Schläge, die übrigen spielen durch.
            beat_count: if f.name.starts_with("schlag") {
                2
            } else {
                (f.seconds.min(60.0) * bpm / 60.0) as u32
            },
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
    let target = DropTarget::new_track(tick).with_keep_track(tick > Tick::ZERO);
    drop_at(shell, names, target, cx);
    cx.run_until_parked();
}

/// Der Pfad einer abgelegten Datei, mit den Trennern des Systems.
fn song_path(name: &str) -> String {
    Path::new("/song").join(name).display().to_string()
}

/// Legt die Dateien ab, ohne auf das Ergebnis zu warten.
fn drop_at(shell: &Entity<Shell>, names: &[&str], target: DropTarget, cx: &mut VisualTestContext) {
    let paths = names.iter().map(|n| Path::new("/song").join(n)).collect();
    shell.update(cx, |shell, cx| {
        shell
            .song_page
            .update(cx, |page, cx| page.import_files(paths, target, cx));
    });
}

/// Führt Hintergrund Aufgaben einzeln aus, bis `done` gilt.
fn step_until(cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    while !done(cx) {
        assert!(cx.executor().tick(), "nichts mehr zu tun");
    }
}

fn clip_count(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    shell.read_with(cx, |shell, cx| {
        let tracks = &shell.song_page.read(cx).project().tracks;
        tracks.iter().map(|t| t.clips.len()).sum()
    })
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
        assert_eq!(path, song_path(f.name));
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
    assert_eq!(path, song_path("drums_100bpm.wav"));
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
        file("a.wav", 7.3, 0.1, Some((120.0, 0.1, 0.9))),
        file("b.wav", 7.3, 0.2, Some((120.0, 0.2, 0.9))),
    ];
    let (shell, _, cx) = open(loops.to_vec(), cx);
    drop_files(&shell, &names(&loops), Tick::ZERO, cx);
    assert_eq!(clip(&shell, "a", cx).0.offset, Tick(192));
    assert_eq!(clip(&shell, "b", cx).0.offset, Tick(384));
}

#[gpui::test]
fn stems_moved_during_the_detection_stay_as_they_are(cx: &mut TestAppContext) {
    let (shell, link, cx) = open(SONG.to_vec(), cx);
    drop_at(&shell, &names(&SONG), DropTarget::new_track(Tick::ZERO), cx);
    step_until(cx, |cx| clip_count(&shell, cx) > 0);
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
            assert_eq!(path, song_path(f.name));
        }
        assert_ne!(bpm(&link), Some(100.0));
        let text = status(&shell, cx);
        assert!(text.contains("ein Tempo 120 BPM"), "{text}");
    }
}

/// Der Zeiger beim Ablegen, ohne Alt: Takt 5 und ein Schlag.
const MOUSE: Tick = Tick(17 * PPQ);

/// Ein Projekt bei 120 BPM, das schon einen Loop hat. Danach fällt `files` an der Maus.
fn drop_into_audio<'a>(
    files: &[File],
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let mut all = files.to_vec();
    all.push(LOOP);
    let (shell, _, cx) = open(all, cx);
    drop_files(&shell, &[LOOP.name], Tick::ZERO, cx);
    drop_at(&shell, &names(files), DropTarget::new_track(MOUSE), cx);
    (shell, cx)
}

/// Beginn, Offset und Pfad des Clips `name`.
fn place(shell: &Entity<Shell>, name: &str, cx: &mut VisualTestContext) -> (Tick, Tick, String) {
    let (c, path) = clip(shell, name, cx);
    (c.start, c.offset, path)
}

/// Zwei gleich lange Flächen und ein Loop mit eigenem Tempo sind kein Song aus drei Stems.
#[gpui::test]
fn a_loop_of_another_tempo_is_not_a_stem_of_two_pads(cx: &mut TestAppContext) {
    for sure in [0.6, 0.99] {
        let files = [
            file("padA.wav", 32.0, 0.0, Some((120.0, 1.0, 0.9))),
            file("padB.wav", 32.0, 0.0, Some((120.0, 1.0, 0.8))),
            file("beat.wav", 9.6, 0.0, Some((100.0, 0.6, sure))),
        ];
        let (shell, cx) = drop_into_audio(&files, &mut *cx);
        cx.run_until_parked();
        let bar = Tick(16 * PPQ);
        for pad in ["padA", "padB"] {
            let want = (bar, Tick::ZERO, song_path(&format!("{pad}.wav")));
            assert_eq!(place(&shell, pad, cx), want);
        }
        let ratio = 100.0 / 120.0;
        let want = (bar, Tick::ZERO, format!("{ratio}|beat.wav"));
        assert_eq!(place(&shell, "beat", cx), want);
    }
}

#[gpui::test]
fn two_songs_of_the_same_length_are_not_stems(cx: &mut TestAppContext) {
    let songs = [
        file("eins.wav", 180.0, 0.3, Some((100.0, 0.3, 0.95))),
        file("zwei.wav", 181.0, 0.6, Some((130.0, 0.6, 0.9))),
    ];
    let (shell, _, cx) = open(songs.to_vec(), cx);
    drop_files(&shell, &names(&songs), Tick::ZERO, cx);
    let offset = |s: f64| Tick((s * 100.0 / 60.0 * PPQ as f64).round() as u64);
    assert_eq!(place(&shell, "eins", cx).1, offset(0.3));
    assert_eq!(place(&shell, "zwei", cx).1, offset(0.6));
}

/// Neben einem ganzen Song gehört auch eine kurze Datei zu ihm, sie beginnt mit den Stems und
/// bekommt denselben Schnitt. Nur wer ganze Takte füllt oder ein anderes Tempo im Namen hat, bleibt
/// für sich.
#[gpui::test]
fn short_files_belong_to_a_whole_song(cx: &mut TestAppContext) {
    let files = [
        file("drums.wav", 180.0, 0.3, Some((120.0, 0.3, 0.95))),
        file("bass.wav", 180.0, 0.3, Some((120.0, 0.9, 0.7))),
        file("chor.wav", 45.0, 12.0, None),
        file("schnipsel.wav", 2.3, 0.3, None),
        file("zisch.wav", 2.3, 0.9, Some((97.0, 1.4, 1.0))),
        file("riff_90bpm.wav", 5.0, 0.0, None),
    ];
    let (shell, cx) = drop_into_audio(&files, cx);
    cx.run_until_parked();
    let shared = shared_place(&shell, &files[..5], cx);
    assert_eq!(shared, (Tick::ZERO, Tick(576)));
    let (riff, _) = clip(&shell, "riff_90bpm", cx);
    assert_eq!((riff.start, riff.offset), (MOUSE, Tick::ZERO));
}

#[gpui::test]
fn another_tempo_during_the_stretch_leaves_the_stems(cx: &mut TestAppContext) {
    let song = [
        file("drums_100bpm.wav", 180.0, 0.3, Some((100.0, 0.3, 0.95))),
        file("bass_100bpm.wav", 180.0, 0.3, Some((100.0, 0.3, 0.8))),
    ];
    let (shell, cx) = drop_into_audio(&song, cx);
    step_until(cx, |cx| {
        let text = shell.read_with(cx, |s, _| s.status.as_ref().map(|t| t.0.to_string()));
        text.is_some_and(|t| t.contains("werden gemeinsam"))
    });
    shell.update(cx, |shell, cx| {
        shell.song_page.update(cx, |page, cx| {
            page.change_tempo(90.0, cx);
        });
    });
    cx.run_until_parked();
    for name in ["drums_100bpm", "bass_100bpm"] {
        assert_eq!(place(&shell, name, cx).2, song_path(&format!("{name}.wav")));
    }
    let text = status(&shell, cx);
    assert!(text.contains("Tempo inzwischen geändert"), "{text}");
}

#[gpui::test]
fn stems_trimmed_during_the_detection_stay_trimmed(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(SONG.to_vec(), cx);
    drop_at(&shell, &names(&SONG), DropTarget::new_track(Tick::ZERO), cx);
    step_until(cx, |cx| clip_count(&shell, cx) > 0);
    shell.update(cx, |shell, cx| {
        shell.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |p| p.tracks[1].clips[0].length = Tick(8 * PPQ));
        });
    });
    cx.run_until_parked();
    // Vier Sekunden, bei jetzt 100 BPM.
    let (drums, _) = clip(&shell, "drums", cx);
    assert_eq!(drums.length, Tick(8 * PPQ * 100 / 120));
    assert_eq!(shared_place(&shell, &SONG, cx), (Tick::ZERO, Tick::ZERO));
}

/// One-Shots und Stücke Gesang ohne sichere Schläge bleiben an der Maus, wenn kein ganzer Song
/// dabei ist, auch neben zwei verschiedenen Songs ähnlicher Länge.
#[gpui::test]
fn without_a_whole_song_short_files_stay_at_the_mouse(cx: &mut TestAppContext) {
    let songs = [
        file("eins.wav", 180.0, 0.3, Some((120.0, 0.3, 0.95))),
        file("zwei.wav", 181.0, 0.6, Some((97.0, 0.6, 0.95))),
    ];
    let short = [
        file("schnipsel.wav", 2.0, 0.0, None),
        file("zisch.wav", 2.0, 0.0, Some((120.0, 0.4, 0.2))),
        file("flaeche.wav", 32.0, 0.0, None),
    ];
    for files in [short.to_vec(), [songs.as_slice(), &short].concat()] {
        let (shell, cx) = drop_into_audio(&files, &mut *cx);
        cx.run_until_parked();
        for f in &short {
            let (start, offset, _) = place(&shell, f.name.trim_end_matches(".wav"), cx);
            assert_eq!((start, offset), (MOUSE, Tick::ZERO), "{}", f.name);
        }
    }
}

/// Acht Spuren eines Songs mit `bpm`, alle gleich lang, dazu eine gekürzte. Nur das Schlagzeug hat
/// ein brauchbares Tempo: das Klavier ist verzählt, eine Spur hat nur zwei Schläge, die aber
/// "sicher", eine ist fast still. `drums` nennt den Namen der ersten.
fn eight(drums: &'static str, bpm: f64) -> [File; 8] {
    let long = 184.3;
    [
        file(drums, long, 0.3, Some((bpm, 0.3, 0.95))),
        file("bass.wav", long, 0.3, Some((bpm, 0.9, 0.7))),
        file("klavier.wav", long, 0.4, Some((bpm * 1.17, 1.1, 0.85))),
        file("flaeche.wav", long, 0.5, None),
        file("schlag.wav", long, 5.0, Some((171.0, 5.0, 1.0))),
        file("still.wav", long, 40.0, None),
        file("gesang.wav", long, 21.0, Some((bpm, 21.7, 0.8))),
        file("effekt.wav", 12.3, 0.5, Some((143.0, 0.8, 1.0))),
    ]
}

#[gpui::test]
fn eight_stems_share_one_shift_and_one_stretch(cx: &mut TestAppContext) {
    // 0,3 s bei 120 BPM, gedehnt sind es 0,25 s.
    let cases = [
        // Der Song gibt das Tempo vor.
        (false, eight("drums.wav", 120.0), Tick(576), 1.0),
        (true, eight("drums.wav", 120.0), Tick(576), 1.0),
        // Anderes Tempo ohne Beleg im Namen: alle bleiben unverändert.
        (true, eight("drums.wav", 100.0), Tick::ZERO, 1.0),
        (
            true,
            eight("drums_100bpm.wav", 100.0),
            Tick(480),
            100.0 / 120.0,
        ),
    ];
    for (with_audio, song, offset, ratio) in cases {
        let mut files = song.to_vec();
        files.push(LOOP);
        let (shell, link, cx) = open(files, &mut *cx);
        if with_audio {
            drop_files(&shell, &[LOOP.name], Tick::ZERO, cx);
        }
        drop_at(&shell, &names(&song), DropTarget::new_track(MOUSE), cx);
        cx.run_until_parked();
        let shared = shared_place(&shell, &song, cx);
        assert_eq!(shared, (Tick::ZERO, offset), "{}", status(&shell, cx));
        for f in &song {
            let (_, path) = clip(&shell, f.name.trim_end_matches(".wav"), cx);
            let want = if ratio == 1.0 {
                song_path(f.name)
            } else {
                format!("{ratio}|{}", f.name)
            };
            assert_eq!(path, want);
        }
        assert!(
            bpm(&link).is_none_or(|bpm| bpm == 120.0),
            "{:?}",
            bpm(&link)
        );
    }
}

/// Mit eigenem Tempo bleiben Songs, wie sie sind, gleich lange Loops passen sich wie jeder Loop an.
#[gpui::test]
fn loops_of_the_same_length_follow_an_own_tempo(cx: &mut TestAppContext) {
    let loops = [
        file("a.wav", 38.4, 0.0, Some((100.0, 0.0, 0.95))),
        file("b.wav", 38.4, 0.0, Some((100.0, 0.0, 0.95))),
    ];
    let mut files = loops.to_vec();
    files.push(LOOP);
    let (shell, _, cx) = open(files, cx);
    drop_files(&shell, &[LOOP.name], Tick::ZERO, cx);
    shell.update(cx, |shell, cx| shell.set_own_tempo(Tick::ZERO, 120.0, cx));
    drop_files(&shell, &names(&loops), Tick::ZERO, cx);
    for name in ["a", "b"] {
        let ratio = 100.0 / 120.0;
        assert_eq!(place(&shell, name, cx).2, format!("{ratio}|{name}.wav"));
    }
}
