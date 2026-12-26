//! MIDI Dateien auf der Song Seite (ADR 0069): im Hintergrund lesen, als einen Schritt anlegen.
//! Was daraus wird, plant [`plan_midi_import`].

use super::*;
use crate::song::midi_files::{ReadMidi, plan_midi_import, read_midi_files};

impl SongPage {
    /// Setzt die Schicht, die MIDI Dateien liest.
    pub fn set_midi_files(&mut self, files: Arc<dyn MidiFiles>) {
        self.midi = files;
    }

    /// Legt aus den Dateien `midi` Clips auf Instrumentenspuren an, dazu Clips aus den Audio
    /// Dateien `audio` derselben Ablage. Gelesen wird im Hintergrund, danach folgt ein Edit
    /// ([`SongEvent::ImportMidi`], für Audio danach ein eigener) und eine gemeinsame Meldung.
    pub fn import_midi(
        &mut self,
        midi: Vec<PathBuf>,
        audio: Vec<PathBuf>,
        target: DropTarget,
        cx: &mut Context<Self>,
    ) {
        if self.pad_playing() {
            cx.emit(SongEvent::Status(READ_ONLY_NOTE.to_owned()));
            return;
        }
        let (files, probe) = (self.midi.clone(), self.probe.clone());
        self.background_job(
            async move {
                (
                    read_midi_files(files.as_ref(), midi),
                    probe_files(probe.as_ref(), &audio),
                )
            },
            move |page, (midi, audio), cx| page.finish_midi_import(midi, audio, target, cx),
            cx,
        );
    }

    /// Zweiter Teil von [`SongPage::import_midi`] im UI Thread.
    fn finish_midi_import(
        &mut self,
        midi: Vec<ReadMidi>,
        audio: Vec<crate::song::import::Probed>,
        target: DropTarget,
        cx: &mut Context<Self>,
    ) {
        let plan = plan_midi_import(&mut self.project, &self.theme, midi, target);
        if let Some(edit) = plan.edit {
            edit.apply_project(&mut self.project);
            cx.emit(SongEvent::ImportMidi(Box::new(edit)));
        }
        // Erst danach: ein leeres Projekt hat jetzt das Tempo der Datei, die Länge des Audios hängt
        // daran. Beides beginnt an derselben Stelle.
        let target = DropTarget {
            tick: plan.start,
            ..target
        };
        let report =
            (!audio.is_empty()).then(|| self.place_audio(audio, target, |_, _| target.tick, cx));
        let text = match &report {
            Some(report) => format!("{}, {}", plan.message, report.message()),
            None => plan.message,
        };
        cx.emit(SongEvent::Status(self.noted(text)));
        if let Some(report) = report.filter(|r| !r.file_paths.is_empty()) {
            cx.emit(SongEvent::AudioImported(report.file_paths));
        }
        self.project_edited(cx);
    }
}
