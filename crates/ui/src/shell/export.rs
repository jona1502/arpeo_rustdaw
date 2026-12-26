//! "Exportieren …" in der Shell (ADR 0054): Fenster öffnen, die Reglerwerte der Inserts und den
//! Master sammeln, den Export im Hintergrund laufen lassen. Das Rechnen erledigt die app
//! (siehe [`Exporter`]).

use std::time::Duration;

use gpui::{PathPromptOptions, Subscription};

use super::*;
use crate::chrome::volume::db_to_gain;
use crate::export_dialog::{ExportDialog, ExportDialogEvent};
use crate::song::export::{
    ExportContent, ExportFormat, ExportProgress, ExportRequest, ExportSettings, Exporter,
    NoExporter,
};

/// Wie oft der Fortschritt ins Fenster geht.
const PROGRESS_POLL: Duration = Duration::from_millis(100);

/// Was die Shell zum Export hält.
pub(super) struct ExportHost {
    port: Arc<dyn Exporter>,
    /// Ein Befehl will das Fenster öffnen, geöffnet wird beim nächsten Zeichnen, mit dieser Wahl.
    pub(super) requested: Option<ExportContent>,
    /// Das offene Fenster samt Abo auf seine Meldungen.
    pub(super) dialog: Option<(Entity<ExportDialog>, Subscription)>,
    /// Der laufende Export.
    job: Option<ExportProgress>,
}

impl Default for ExportHost {
    fn default() -> Self {
        Self {
            port: Arc::new(NoExporter),
            requested: None,
            dialog: None,
            job: None,
        }
    }
}

impl Shell {
    /// Reicht den Export an die Shell weiter (siehe [`Exporter`]).
    pub fn set_exporter(&mut self, exporter: Arc<dyn Exporter>) {
        self.export.port = exporter;
    }

    /// Ob das Fenster offen ist oder ein Export läuft.
    pub(super) fn is_exporting(&self) -> bool {
        self.export.requested.is_some() || self.export.dialog.is_some() || self.export.job.is_some()
    }

    /// Ob gerade gerechnet oder geschrieben wird.
    pub(super) fn is_rendering_export(&self) -> bool {
        self.export.job.is_some()
    }

    /// Bittet den laufenden Export aufzuhören.
    pub(super) fn abort_export(&self) {
        if let Some(job) = &self.export.job {
            job.cancel();
        }
    }

    /// Ein Export läuft oder ist gerade fertig, ohne dass wirklich einer rechnet.
    #[cfg(test)]
    pub(super) fn pretend_exporting(&mut self, job: Option<ExportProgress>) {
        self.export.job = job;
    }

    /// Menü "Exportieren …" und "Stems exportieren …", `content` ist im Fenster vorgewählt.
    pub(super) fn request_export(&mut self, content: ExportContent, cx: &mut Context<Self>) {
        // Speichern und Öffnen wechseln den Ordner, in den exportiert wird.
        if self.is_file_command_running() {
            self.status = Some((
                "Erst das Speichern oder Öffnen abschließen".into(),
                Instant::now(),
            ));
            cx.notify();
            return;
        }
        self.export.requested = Some(content);
        cx.notify();
    }

    /// Vorgeschlagener Ordner für Dateien aus dem Song: der des Exports, wenn es ihn schon gibt,
    /// sonst der Projekt Ordner, ohne beide das Home des Nutzers.
    pub(super) fn export_folder(&self) -> PathBuf {
        let bounced = self.export.port.default_dir().filter(|d| d.is_dir());
        bounced
            .or_else(|| Some(self.project_file()?.parent()?.to_owned()))
            .or_else(std::env::home_dir)
            .unwrap_or_else(|| "/".into())
    }

    /// Der Auftrag mit dem Song, wie die Engine ihn gerade hat.
    fn export_request(&self, settings: ExportSettings, cx: &App) -> ExportRequest {
        let snapshot = self.song_page.read(cx).song_snapshot(
            0,
            self.state.transport.bpm,
            false,
            self.chrome.click,
            cx,
        );
        let values = |owner: InsertOwner, slots: &[Slot]| {
            let mut out = Vec::new();
            for (slot, s) in slots.iter().enumerate() {
                if let Slot::Plugin { name, .. } = s
                    && let Some(kind) = FxKind::from_name(name)
                {
                    let values = self.effects.values().values((owner, slot), kind);
                    out.push(SlotValues { slot, kind, values });
                }
            }
            out
        };
        let params = snapshot
            .project
            .tracks
            .iter()
            .flat_map(|t| {
                values(InsertOwner::Track(t.id), &t.inserts)
                    .into_iter()
                    .map(|v| (t.id, v))
            })
            .collect();
        let master_params = values(InsertOwner::Master, &snapshot.project.master_inserts);
        ExportRequest {
            params,
            master_params,
            master_gain: db_to_gain(self.chrome.master_db),
            project: snapshot.project,
            assets: snapshot.assets,
            settings,
        }
    }

    /// Öffnet das Fenster "Exportieren" mit Fokus darin.
    pub(super) fn open_export_dialog(
        &mut self,
        content: ExportContent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let port = self.export.port.clone();
        let settings = ExportSettings::new(
            port.default_dir().unwrap_or_default(),
            String::new(),
            port.default_rate(),
        );
        let request = self.export_request(settings.clone(), cx);
        let mut tracks = port.stem_choices(&request);
        let page = self.song_page.read(cx);
        for choice in &mut tracks {
            choice.frozen = page.is_frozen(choice.track);
        }
        let project = request.project;
        let settings = ExportSettings {
            content,
            name: port.default_name(&project.name),
            ..settings
        };
        let missing = ExportFormat::ALL
            .into_iter()
            .filter_map(|format| Some((format, port.missing(format)?)))
            .collect();
        let theme = self.theme;
        let dialog = cx.new(|cx| {
            ExportDialog::new(settings, project, theme, cx)
                .with_missing(missing)
                .with_tracks(tracks)
        });
        let sub = cx.subscribe_in(
            &dialog,
            window,
            |shell, dialog, event: &ExportDialogEvent, window, cx| match event {
                ExportDialogEvent::Start(settings) => {
                    shell.start_export(settings.clone(), window, cx)
                }
                ExportDialogEvent::ChooseDir => choose_dir(dialog.clone(), cx),
                ExportDialogEvent::Abort => shell.abort_export(),
                ExportDialogEvent::Close => shell.close_export_dialog(window, cx),
            },
        );
        self.remember_focus(window, cx);
        let focus = dialog.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.export.dialog = Some((dialog, sub));
        cx.notify();
    }

    fn close_export_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.export.dialog.take().is_some() {
            self.restore_focus(window, cx);
            cx.notify();
        }
    }

    /// Rendert und schreibt in einem Hintergrund Task.
    fn start_export(
        &mut self,
        settings: ExportSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.export.job.is_some() {
            return;
        }
        let request = self.export_request(settings, cx);
        let progress = ExportProgress::new();
        self.export.job = Some(progress.clone());
        let port = self.export.port.clone();
        let job = progress.clone();
        let work = cx.background_spawn(async move { port.export(&request, &job) });
        let ticker = progress.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PROGRESS_POLL).await;
                let running = this
                    .update(cx, |shell, cx| {
                        if shell.export.job.is_none() {
                            return false;
                        }
                        if let Some((dialog, _)) = &shell.export.dialog {
                            dialog.update(cx, |d, cx| {
                                d.set_progress(ticker.get(), ticker.step(), cx)
                            });
                        }
                        true
                    })
                    .unwrap_or(false);
                if !running {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            this.update_in(cx, |shell, window, cx| {
                shell.finish_export(result, &progress, window, cx)
            })
            .ok();
        })
        .detach();
    }

    fn finish_export(
        &mut self,
        result: Result<Vec<PathBuf>, String>,
        progress: &ExportProgress,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.export.job = None;
        let text = match result {
            Ok(files) => {
                let done = exported_message(&files);
                match lowered_message(progress.stems_lowered()) {
                    Some(lowered) => format!("{lowered}. {done}"),
                    None => done,
                }
            }
            Err(_) if progress.is_cancelled() => "Export abgebrochen".to_owned(),
            Err(e) => {
                if let Some((dialog, _)) = &self.export.dialog {
                    dialog.update(cx, |d, cx| {
                        d.set_failed(format!("Export fehlgeschlagen: {e}"), cx)
                    });
                }
                return;
            }
        };
        self.close_export_dialog(window, cx);
        self.status = Some((text.into(), Instant::now()));
        cx.notify();
    }
}

/// Hinweis, wenn alle Stems um `db` leiser geschrieben wurden.
fn lowered_message(db: f32) -> Option<String> {
    let db = (db > 0.0).then(|| format!("{db:.1}").replace('.', ","))?;
    Some(format!(
        "Alle Stems {db} dB leiser, damit nichts übersteuert"
    ))
}

/// Meldung nach dem Export: die erste Datei und wie viele dazukamen.
fn exported_message(files: &[PathBuf]) -> String {
    match files {
        [] => "Nichts exportiert".to_owned(),
        [one] => format!("Exportiert: {}", one.display()),
        // Der Song liegt neben dem Ordner der Stems.
        [first, rest @ ..] if rest.iter().all(|p| p.parent() != first.parent()) => {
            format!("Exportiert: {} und {} Stems", first.display(), rest.len())
        }
        [first, ..] => {
            let folder = first.parent().unwrap_or(first).display();
            format!("Exportiert: {} Stems in {folder}", files.len())
        }
    }
}

/// Ordnerauswahl des Systems für das Fenster `dialog`.
fn choose_dir(dialog: Entity<ExportDialog>, cx: &mut Context<Shell>) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Zielordner wählen".into()),
    });
    cx.spawn(async move |_, cx| {
        if let Ok(Ok(Some(dirs))) = chosen.await
            && let Some(dir) = dirs.into_iter().next()
        {
            dialog.update(cx, |d, cx| d.set_dir(dir, cx));
        }
    })
    .detach();
}

#[cfg(test)]
#[path = "export_tests.rs"]
mod tests;
