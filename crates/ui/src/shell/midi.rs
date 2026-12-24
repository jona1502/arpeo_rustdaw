//! "MIDI importieren …" und "MIDI exportieren …" in der Shell (ADR 0069), noch ohne Wirkung.

use super::*;
use crate::song::midi_files::MidiFiles;

impl Shell {
    /// Reicht das Lesen und Schreiben von MIDI Dateien an die Song Seite weiter.
    pub fn set_midi_files(&mut self, port: Arc<dyn MidiFiles>, cx: &mut Context<Self>) {
        self.song_page
            .update(cx, |page, _| page.set_midi_files(port));
    }

    /// Menü "MIDI importieren …".
    pub(super) fn request_midi_import(&mut self, _: &mut Context<Self>) {}

    /// Menü "MIDI exportieren …".
    pub(super) fn request_midi_export(&mut self, _: &mut Context<Self>) {}
}

#[cfg(test)]
#[path = "midi_tests.rs"]
mod tests;
