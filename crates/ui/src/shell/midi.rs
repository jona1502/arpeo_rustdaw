//! "MIDI importieren …" und "MIDI exportieren …" in der Shell (ADR 0069): die Dialoge des Systems
//! und das Schreiben im Hintergrund. Den Import macht die Song Seite.

use gpui::PathPromptOptions;

use super::*;
use crate::song::align::tempo_map_at;
use crate::song::midi_files::{MidiFiles, NoMidiFiles, export_path, written_message};

/// Was die Shell zu MIDI Dateien hält.
pub(super) struct MidiHost {
    port: Arc<dyn MidiFiles>,
    /// Ein Dialog ist offen oder eine Datei wird geschrieben.
    busy: bool,
}

impl Default for MidiHost {
    fn default() -> Self {
        Self {
            port: Arc::new(NoMidiFiles),
            busy: false,
        }
    }
}

impl Shell {
    /// Reicht das Lesen und Schreiben von MIDI Dateien an Shell und Song Seite weiter (siehe
    /// [`MidiFiles`]).
    pub fn set_midi_files(&mut self, port: Arc<dyn MidiFiles>, cx: &mut Context<Self>) {
        self.midi.port = port.clone();
        self.song_page
            .update(cx, |page, _| page.set_midi_files(port));
    }

    /// Beginnt einen Dialog, `false` wenn gerade ein anderer Dateivorgang läuft.
    fn begin_midi(&mut self, cx: &mut Context<Self>) -> bool {
        if self.midi.busy || self.is_file_command_running() {
            self.say_midi("Bitte warten, ein Dateivorgang läuft noch".into(), cx);
            return false;
        }
        self.midi.busy = true;
        true
    }

    fn say_midi(&mut self, text: String, cx: &mut Context<Self>) {
        self.status = Some((text.into(), Instant::now()));
        cx.notify();
    }

    /// Menü "MIDI importieren …": neue Instrumentenspuren ab Takt 1.
    pub(super) fn request_midi_import(&mut self, cx: &mut Context<Self>) {
        if !self.begin_midi(cx) {
            return;
        }
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("MIDI Dateien importieren".into()),
        });
        cx.spawn(async move |this, cx| {
            let chosen = chosen.await;
            // Schlägt das fehl, ist das Fenster zu.
            this.update(cx, |shell, cx| {
                shell.midi.busy = false;
                match chosen {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => {
                        let target = DropTarget::new_track(Tick::ZERO);
                        shell.song_page.update(cx, |page, cx| {
                            page.import_midi(paths, Vec::new(), target, cx)
                        });
                    }
                    Ok(Err(e)) => shell.say_midi(format!("Keine Dateiauswahl: {e}"), cx),
                    _ => {}
                }
            })
            .ok();
        })
        .detach();
    }

    /// Menü "MIDI exportieren …": alle Instrumentenspuren in eine Datei.
    pub(super) fn request_midi_export(&mut self, cx: &mut Context<Self>) {
        // Der Stand beim Befehl, ohne die eingefrorenen Spuren zu ersetzen: ihre Noten zählen.
        let mut project = self.song_page.read(cx).project().clone();
        let bpm = self.state.transport.bpm;
        // Nur bei Abweichung: das Tempo der Karte ist genauer als das der Transportleiste.
        if project.tempo_map.tempo_at(Tick::ZERO) as f32 != bpm {
            project.tempo_map = tempo_map_at(&project, f64::from(bpm));
        }
        if !self.begin_midi(cx) {
            return;
        }
        let name = format!("{}.mid", project.name.replace(['/', '\\'], "_"));
        let chosen = cx.prompt_for_new_path(&self.export_folder(), Some(&name));
        let port = self.midi.port.clone();
        cx.spawn(async move |this, cx| {
            let text = match chosen.await {
                Ok(Ok(Some(chosen))) => {
                    let write = cx.background_spawn(async move {
                        let (path, unasked) = export_path(chosen);
                        if unasked && path.symlink_metadata().is_ok() {
                            return Err(format!("{} gibt es schon", path.display()));
                        }
                        let written = port.write(&path, &project)?;
                        Ok(written_message(&path, written))
                    });
                    let result: Result<String, String> = write.await;
                    Some(result.unwrap_or_else(|e| format!("MIDI Export fehlgeschlagen: {e}")))
                }
                Ok(Err(e)) => Some(format!("Keine Dateiauswahl: {e}")),
                _ => None,
            };
            // Schlägt das fehl, ist das Fenster zu.
            this.update(cx, |shell, cx| {
                shell.midi.busy = false;
                if let Some(text) = text {
                    shell.say_midi(text, cx);
                }
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
#[path = "midi_tests.rs"]
mod tests;
