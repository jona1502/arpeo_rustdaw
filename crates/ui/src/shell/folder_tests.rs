//! Ein Ordner aus dem Dateimanager auf der Song Seite: seine Audio Dateien werden importiert.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{TestAppContext, VisualTestContext};

use super::*;
use crate::bpm_ask::BpmAnswer;
use crate::mock::{MockEngine, demo_rows};
use crate::song::folders::MAX_FOLDER_FILES;
use crate::song::import::{AudioInfo, AudioProbe, ProbeError};

/// Jede Datei ist zwei Sekunden lang und hat 120 BPM.
struct Port;

impl AudioProbe for Port {
    fn probe(&self, _path: &Path) -> Result<AudioInfo, ProbeError> {
        Ok(AudioInfo {
            duration_seconds: 2.0,
            peaks: vec![1.0; 4],
            detail: None,
        })
    }
}

impl TempoDetector for Port {
    fn detect(&self, _path: &Path) -> Result<f64, String> {
        Ok(120.0)
    }
}

/// Ein Ordner auf der Platte, der mit dem Test verschwindet.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, files: &[&str]) -> Self {
        let dir = std::env::temp_dir().join(format!("arpeo-ordner-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for file in files {
            std::fs::write(dir.join(file), b"").unwrap();
        }
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    let link = Box::new(MockEngine::new(demo_rows()));
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    shell.update(cx, |shell, cx| {
        shell.prefs.set_bpm_answer(Some(BpmAnswer::Detect));
        shell.set_audio_probe(Arc::new(Port), cx);
        shell.set_tempo_detector(Arc::new(Port));
    });
    cx.run_until_parked();
    (shell, cx)
}

/// Legt `paths` ab und gibt die Namen der Spuren und die Meldung danach zurück.
fn drop_paths(
    shell: &Entity<Shell>,
    paths: Vec<PathBuf>,
    cx: &mut VisualTestContext,
) -> (Vec<String>, String) {
    shell.update(cx, |shell, cx| shell.drop_on_arrangement(&paths, cx));
    cx.run_until_parked();
    shell.read_with(cx, |shell, cx| {
        let tracks = &shell.song_page.read(cx).project().tracks;
        let names = tracks.iter().map(|t| t.name.clone()).collect();
        let status = shell.status.as_ref().expect("Meldung");
        (names, status.0.to_string())
    })
}

#[gpui::test]
fn a_folder_brings_its_audio_files_sorted_by_name(cx: &mut TestAppContext) {
    let files = [
        "Spur 10.wav",
        "spur 2.WAV",
        "Bass.wav",
        "notiz.txt",
        "._Bass.wav",
        "riff.mid",
    ];
    let folder = Folder::new("sortiert", &files);
    std::fs::create_dir(folder.0.join("tiefer")).unwrap();
    std::fs::create_dir(folder.0.join("falle.wav")).unwrap();
    std::fs::write(folder.0.join("tiefer/innen.wav"), b"").unwrap();
    let (shell, cx) = open(cx);
    let (names, _) = drop_paths(&shell, vec![folder.0.clone()], cx);
    assert_eq!(names, ["Bass", "spur 2", "Spur 10"]);
}

#[gpui::test]
fn a_folder_among_files_keeps_the_order_of_the_drop(cx: &mut TestAppContext) {
    let folder = Folder::new("gemischt", &["b.wav", "a.wav"]);
    let (shell, cx) = open(cx);
    let paths = vec!["/m/z.wav".into(), folder.0.clone(), "/m/c.wav".into()];
    let (names, _) = drop_paths(&shell, paths, cx);
    assert_eq!(names, ["z", "a", "b", "c"]);
}

#[gpui::test]
fn a_huge_folder_is_cut_and_the_status_says_so_to_the_end(cx: &mut TestAppContext) {
    let files: Vec<String> = (0..MAX_FOLDER_FILES + 5)
        .map(|i| format!("{i}.wav"))
        .collect();
    let files: Vec<&str> = files.iter().map(String::as_str).collect();
    let folder = Folder::new("riesig", &files);
    let (shell, cx) = open(cx);
    let (names, text) = drop_paths(&shell, vec![folder.0.clone()], cx);
    assert_eq!(names.len(), MAX_FOLDER_FILES);
    // Auch nach der Tempo Erkennung, die ihre eigene Meldung schreibt.
    assert!(text.contains("Tempo erkannt"), "{text}");
    assert!(text.contains("5 weitere"), "{text}");
}

#[gpui::test]
fn a_folder_without_audio_says_so(cx: &mut TestAppContext) {
    let folder = Folder::new("leer", &["notiz.txt"]);
    let (shell, cx) = open(cx);
    let gone = folder.0.join("gibt es nicht");
    for (path, want) in [
        (folder.0.clone(), "keine Audio Dateien"),
        (gone, "ignoriert"),
    ] {
        let (names, text) = drop_paths(&shell, vec![path], cx);
        assert!(names.is_empty());
        assert!(text.contains(want), "{text}");
    }
}
