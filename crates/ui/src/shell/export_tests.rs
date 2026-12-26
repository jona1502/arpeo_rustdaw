use std::sync::Mutex;

use gpui::{TestAppContext, VisualTestContext};

use super::*;
use crate::commands::{FILE_EXPORT, FILE_EXPORT_STEMS, FILE_LOAD_DEMO};
use crate::mock::{MockEngine, demo_rows};
use crate::song::export::{ExportFormat, ExportRange, StemChoice, StemState};

/// Merkt sich die Aufträge und antwortet wie eingestellt.
struct Fake {
    seen: Mutex<Vec<ExportRequest>>,
    answer: Result<Vec<PathBuf>, String>,
}

impl Exporter for Fake {
    fn default_dir(&self) -> Option<PathBuf> {
        Some("/bounced".into())
    }

    fn default_rate(&self) -> u32 {
        96_000
    }

    fn default_name(&self, project: &str) -> String {
        format!("{project} heute")
    }

    fn stem_choices(&self, request: &ExportRequest) -> Vec<StemChoice> {
        let tracks = request.project.tracks.iter();
        tracks
            .map(|t| StemChoice {
                track: t.id,
                name: t.name.clone(),
                state: StemState::Heard,
                own: true,
                frozen: false,
                in_song: true,
                in_loop: true,
            })
            .collect()
    }

    fn missing(&self, format: ExportFormat) -> Option<String> {
        (format == ExportFormat::Mp3).then(|| "MP3 braucht lame".to_owned())
    }

    fn export(&self, request: &ExportRequest, _: &ExportProgress) -> Result<Vec<PathBuf>, String> {
        self.seen.lock().unwrap().push(request.clone());
        self.answer.clone()
    }
}

fn open(
    cx: &mut TestAppContext,
    answer: Result<Vec<PathBuf>, String>,
) -> (Entity<Shell>, Arc<Fake>, &mut VisualTestContext) {
    let fake = Arc::new(Fake {
        seen: Mutex::default(),
        answer,
    });
    let rows = demo_rows();
    let link = Box::new(MockEngine::new(rows.clone()));
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, rows, cx));
    let port = fake.clone();
    shell.update(cx, |shell, cx| {
        shell.set_exporter(port);
        shell.run_command(FILE_LOAD_DEMO, cx);
    });
    cx.run_until_parked();
    shell.update(cx, |shell, cx| shell.run_command(FILE_EXPORT, cx));
    cx.run_until_parked();
    (shell, fake, cx)
}

#[gpui::test]
fn the_menu_command_exports_with_the_defaults_and_reports_the_file(cx: &mut TestAppContext) {
    let (shell, fake, cx) = open(cx, Ok(vec!["/bounced/x.wav".into()]));
    shell.read_with(cx, |shell, cx| {
        let (dialog, _) = shell.export.dialog.as_ref().expect("Fenster offen");
        let settings = dialog.read(cx).settings();
        assert_eq!(settings.sample_rate, 96_000);
        assert_eq!(settings.dir, PathBuf::from("/bounced"));
        assert!(settings.name.ends_with(" heute"), "{}", settings.name);
        assert_eq!(settings.range, ExportRange::Song);
        let hint = dialog.read(cx).missing(ExportFormat::Mp3);
        assert_eq!(hint, Some("MP3 braucht lame"));
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let seen = fake.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert!(!seen[0].project.tracks.is_empty());
    assert_eq!(seen[0].master_gain, 1.0);
    shell.read_with(cx, |shell, _| {
        assert!(shell.export.dialog.is_none(), "geschlossen");
        let (text, _) = shell.status.as_ref().expect("Meldung");
        assert!(text.contains("/bounced/x.wav"), "{text}");
    });
}

#[gpui::test]
fn a_failed_export_keeps_the_dialog_with_the_reason(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(cx, Err("Platte voll".into()));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    shell.read_with(cx, |shell, cx| {
        let (dialog, _) = shell.export.dialog.as_ref().expect("bleibt offen");
        assert_eq!(
            dialog.read(cx).error(),
            Some("Export fehlgeschlagen: Platte voll")
        );
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    shell.read_with(cx, |shell, _| assert!(shell.export.dialog.is_none()));
}

#[gpui::test]
fn the_stems_command_opens_the_dialog_with_only_stems(cx: &mut TestAppContext) {
    let folder = "/bounced/Lied Stems";
    let files = ["01 a.wav", "02 b.wav"].map(|f| PathBuf::from(folder).join(f));
    let (shell, fake, cx) = open(cx, Ok(files.to_vec()));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    shell.update(cx, |shell, cx| shell.run_command(FILE_EXPORT_STEMS, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let seen = fake.seen.lock().unwrap();
    let request = seen.last().expect("Auftrag");
    assert_eq!(request.settings.content, ExportContent::Stems);
    let all: Vec<_> = request.project.tracks.iter().map(|t| t.id).collect();
    assert_eq!(request.settings.stem_tracks, all);
    shell.read_with(cx, |shell, _| {
        let (text, _) = shell.status.as_ref().expect("Meldung");
        assert_eq!(text.as_ref(), format!("Exportiert: 2 Stems in {folder}"));
    });
}

/// Die Absenkung steht vorn, ein langer Pfad dahinter darf sie nicht aus dem Bild schieben.
#[gpui::test]
fn the_message_says_when_all_stems_became_quieter(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(cx, Err("unbenutzt".into()));
    let mut text = |db: f32| {
        shell.update_in(cx, |shell, window, cx| {
            let progress = ExportProgress::new();
            progress.set_stems_lowered(db);
            let files = vec![PathBuf::from("/b/x.wav")];
            shell.finish_export(Ok(files), &progress, window, cx);
            shell.status.as_ref().expect("Meldung").0.to_string()
        })
    };
    assert_eq!(text(0.0), "Exportiert: /b/x.wav");
    assert_eq!(
        text(3.24),
        "Alle Stems 3,2 dB leiser, damit nichts übersteuert. Exportiert: /b/x.wav"
    );
}

#[test]
fn the_message_tells_song_and_stems_apart() {
    let of = |files: &[&str]| {
        let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
        exported_message(&files)
    };
    assert_eq!(of(&["/b/x.wav"]), "Exportiert: /b/x.wav");
    let both = of(&["/b/x.wav", "/b/x Stems/01 a.wav", "/b/x Stems/02 b.wav"]);
    assert_eq!(both, "Exportiert: /b/x.wav und 2 Stems");
}
