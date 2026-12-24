//! MIDI Dateien auf der Song Seite (ADR 0069): im Hintergrund lesen, als einen Schritt anlegen.

use super::*;

impl SongPage {
    /// Setzt die Schicht, die MIDI Dateien liest.
    pub fn set_midi_files(&mut self, files: Arc<dyn MidiFiles>) {
        self.midi = files;
    }

    /// Legt aus den Dateien `midi` Clips auf Instrumentenspuren an, dazu Clips aus den Audio
    /// Dateien `audio` derselben Ablage. Noch ohne Wirkung.
    pub fn import_midi(
        &mut self,
        midi: Vec<PathBuf>,
        _audio: Vec<PathBuf>,
        _target: DropTarget,
        _cx: &mut Context<Self>,
    ) {
        drop((self.midi.clone(), midi));
    }
}
