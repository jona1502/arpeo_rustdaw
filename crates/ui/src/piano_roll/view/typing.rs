//! Tastaturklavier der Piano Roll: Tasten zeigen sich auf der Klaviatur und werden bei laufender
//! Aufnahme in den offenen Clip geschrieben. Die Logik steht in [`super::super::typing`], hier
//! ist nur die Verdrahtung mit der Ansicht.

use gpui::Context;
use rustdaw_model::Tick;

use super::super::geometry::indices_of;
use super::super::typing::{
    RecordSession, apply_control, clip_clamped, clip_local, control_of, hint_text, is_recording,
};
use super::{NotesEdit, PianoRollEvent, PianoRollView, TransportInfo};

impl PianoRollView {
    /// Schaltet das Tastaturklavier um. Es schließt die Schritteingabe aus. Aus: Tasten loslassen
    /// und den Aufnahmedurchlauf abschließen.
    pub(super) fn toggle_typing_mode(&mut self, cx: &mut Context<Self>) {
        self.set_typing_mode(!self.typing_mode, cx);
    }

    /// Schaltet das Tastaturklavier an oder aus (an schaltet die Schritteingabe aus).
    pub(super) fn set_typing_mode(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.typing_mode == on {
            return;
        }
        if on && self.step_mode {
            self.step_mode = false;
            self.step.reset();
        }
        if !on {
            self.release_typing(cx);
            cx.emit(PianoRollEvent::LiveStop);
            self.finish_recording(cx);
        }
        self.typing_mode = on;
        cx.notify();
    }

    /// Schaltet das Quantisieren des Notenbeginns beim Aufnehmen um.
    pub(super) fn toggle_typing_quantize(&mut self, cx: &mut Context<Self>) {
        self.typing_quantize = !self.typing_quantize;
        cx.notify();
    }

    /// Übernimmt den Stand des Transports. Die Aufnahme läuft, solange das Tastaturklavier an
    /// ist, die Wiedergabe läuft und `armed` gilt. Ein Stop beendet den Durchlauf als einen
    /// Undo Schritt. `playhead` ist die Position im Song.
    pub fn set_transport(
        &mut self,
        playing: bool,
        armed: bool,
        playhead: Tick,
        cx: &mut Context<Self>,
    ) {
        let flags_changed = self.transport.playing != playing || self.transport.armed != armed;
        self.audition_tick(cx);
        let next = TransportInfo {
            playing,
            armed,
            playhead,
        };
        self.move_playhead(next, cx);
        if !self.typing_mode {
            self.held_into_start = false;
            return;
        }
        let growing = self.sync_recording();
        let ended = self.record.is_some() && !self.recording_active();
        if ended {
            self.finish_recording(cx);
        }
        if growing || ended || flags_changed {
            cx.notify();
        }
    }

    /// Ob die Position trotz Play noch steht (Vorzähler), vor [`Self::set_transport`].
    pub fn set_position_held(&mut self, held: bool) {
        self.held_into_start |= self.position_held && !held;
        self.position_held = held;
    }

    /// Ob jetzt aufgenommen wird (Tastaturklavier an, Wiedergabe, scharf, Clip offen).
    fn recording_active(&self) -> bool {
        is_recording(
            self.typing_mode,
            self.transport.playing,
            self.transport.armed,
            self.open.is_some(),
        )
    }

    /// Beginnt den Durchlauf oder führt ihn mit dem Abspielkopf nach, solange aufgenommen wird.
    /// `true`, wenn eine Taste gehalten wird (die Vorschau wächst dann mit dem Abspielkopf).
    fn sync_recording(&mut self) -> bool {
        let starting = std::mem::take(&mut self.held_into_start);
        if !self.recording_active() {
            return false;
        }
        let Some(open) = self.open.as_mut() else {
            return false;
        };
        let at = clip_clamped(self.transport.playhead, open.start, open.length);
        let session = self
            .record
            .get_or_insert_with(|| RecordSession::new(open.notes.clone()));
        // Eine aus dem Vorzähler in den Start hinein gehaltene Taste beginnt dort.
        let start = clip_local(self.transport.playhead, open.start, open.length);
        if let Some(start) = start.filter(|_| starting) {
            for pitch in self.typing.held_pitches() {
                session.note_on(
                    pitch,
                    self.typing.velocity(),
                    Some(start),
                    open.length,
                    self.grid,
                    self.typing_quantize,
                );
            }
        }
        session.advance(at, open.length, self.grid);
        self.record_at = at;
        let held = session.any_held();
        if held {
            open.notes = session.preview(at);
        }
        held
    }

    /// Beendet den Durchlauf, falls einer läuft, und meldet seine Noten als einen Edit.
    pub(super) fn finish_recording(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.record.take() else {
            return;
        };
        let Some(open) = self.open.as_ref() else {
            return;
        };
        let finished = session.finish(self.record_at, open.length, self.grid);
        let Some((before, after)) = finished else {
            return;
        };
        let added: Vec<_> = after
            .iter()
            .filter(|n| !before.contains(n))
            .copied()
            .collect();
        let selected = indices_of(&after, &added);
        self.commit(before, after, selected, NotesEdit::RECORD, cx);
    }

    /// Taste des Tastaturklaviers. `true`, wenn sie verbraucht wurde.
    pub(super) fn typing_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        if let Some(control) = control_of(key) {
            apply_control(&mut self.typing, control);
            cx.notify();
            return true;
        }
        let Some(on) = self.typing.key_down(key) else {
            // Wiederholung einer gehaltenen Taste: verbrauchen, aber nichts aufnehmen.
            return self.typing.is_held(key);
        };
        cx.emit(PianoRollEvent::LiveNote {
            pitch: on.pitch,
            velocity: on.velocity,
        });
        self.sync_recording();
        if let (Some(open), Some(session)) = (self.open.as_mut(), self.record.as_mut()) {
            let at = clip_local(self.transport.playhead, open.start, open.length);
            session.note_on(
                on.pitch,
                on.velocity,
                at,
                open.length,
                self.grid,
                self.typing_quantize,
            );
            open.notes = session.preview(self.record_at);
        }
        cx.notify();
        true
    }

    /// Taste des Tastaturklaviers losgelassen. `true`, wenn sie gehalten war.
    pub(super) fn typing_key_up(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(off) = self.typing.key_up(key) else {
            return false;
        };
        self.note_off(off.pitch);
        cx.emit(PianoRollEvent::LiveNote {
            pitch: off.pitch,
            velocity: 0,
        });
        cx.notify();
        true
    }

    /// Lässt alle Tasten los (Fokusverlust, Aus), gehaltene Noten enden an der letzten Position.
    pub(super) fn release_typing(&mut self, cx: &mut Context<Self>) {
        let offs = self.typing.release_all();
        for off in &offs {
            self.note_off(off.pitch);
            cx.emit(PianoRollEvent::LiveNote {
                pitch: off.pitch,
                velocity: 0,
            });
        }
        if !offs.is_empty() {
            cx.emit(PianoRollEvent::LiveStop);
            cx.notify();
        }
    }

    /// Beendet die gehaltene Note dieser Tonhöhe im laufenden Durchlauf.
    fn note_off(&mut self, pitch: u8) {
        let (Some(open), Some(session)) = (self.open.as_mut(), self.record.as_mut()) else {
            return;
        };
        let at = clip_clamped(self.transport.playhead, open.start, open.length);
        session.note_off(pitch, at, open.length, self.grid);
        self.record_at = at;
        open.notes = session.preview(at);
    }

    /// Hinweistext des Tastaturklaviers, `None` wenn es aus ist oder nichts zu sagen hat.
    pub(super) fn typing_hint(&self) -> Option<String> {
        if !self.typing_mode {
            return None;
        }
        let text = hint_text(
            self.transport.playing,
            self.transport.armed,
            self.record.is_some(),
            self.record.as_ref().is_some_and(RecordSession::ignored),
        );
        (!text.is_empty()).then_some(text)
    }
}
