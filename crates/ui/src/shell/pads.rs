//! Scratch Pads in der Shell (ADR 0039): Absichten der Pad Ansicht und was während eines Pads
//! nicht geht.

use super::*;
use crate::song::pads::{PadRequest, READ_ONLY_NOTE, refusal};

impl Shell {
    /// Führt eine Absicht der Pad Ansicht aus und zeichnet sie auf. Während einer Aufnahme
    /// bleibt, was spielt.
    pub(super) fn apply_pad(&mut self, request: PadRequest, cx: &mut Context<Self>) {
        let recording = self.chrome.recording || self.capturing;
        let active = self.song_page.read(cx).project().active_pad;
        if let Some(why) = refusal(&request, active, recording) {
            self.status = Some((why.into(), Instant::now()));
            cx.notify();
            return;
        }
        let switched = request.changes_playback(active);
        let edit = self
            .song_page
            .update(cx, |page, cx| page.apply_pad(request, cx));
        if let Some(edit) = edit {
            self.state.record(edit);
            // Was anderes spielt, beginnt von vorn.
            if switched {
                self.go_to_start(cx);
            }
        }
        cx.notify();
    }

    /// Undo und Redo können ein Pad wählen, während die Aufnahme läuft: dann endet sie.
    pub(super) fn stop_capture_for_pad(&mut self, cx: &mut Context<Self>) {
        if self.capturing && !self.record_master && self.song_page.read(cx).pad_playing() {
            self.stop(cx);
        }
    }

    /// Meldet, dass die Spuren gerade nur lesbar sind. `true`, wenn ein Pad spielt.
    pub(super) fn refuse_while_pad_plays(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.song_page.read(cx).pad_playing() {
            return false;
        }
        self.status = Some((READ_ONLY_NOTE.into(), Instant::now()));
        cx.notify();
        true
    }
}
