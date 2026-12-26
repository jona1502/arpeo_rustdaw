//! Die Piano Roll in der Shell: ihre Befehle und Ereignisse neben den Notenänderungen.

use super::*;
use crate::piano_roll::tools::dialog::ToolKind;

impl Shell {
    /// "Noten zerteilen …": holt die Piano Roll nach vorn und öffnet ihren Dialog.
    pub(super) fn split_notes(&mut self, cx: &mut Context<Self>) {
        if self.piano.read(cx).open_track().is_none() {
            return self.say_piano("Erst einen MIDI Clip wählen".into(), cx);
        }
        if self.page == Page::Beat && self.beat_page.read(cx).shows_piano() {
            self.piano.update(cx, |piano, cx| piano.request_focus(cx));
        } else {
            self.open_piano_roll(cx);
        }
        self.piano
            .update(cx, |piano, cx| piano.open_tool(ToolKind::Split, cx));
        cx.notify();
    }

    /// Ereignisse der Ansicht, die nichts am Projekt ändern. `true`, wenn es eines war.
    pub(super) fn on_piano_view(&mut self, event: &PianoRollEvent, cx: &mut Context<Self>) -> bool {
        match event {
            PianoRollEvent::Audition(tones) => {
                for tone in tones {
                    self.play_live_note(tone.pitch, tone.velocity, cx);
                }
            }
            PianoRollEvent::AuditionChanged(on) => self.prefs.set_note_audition(*on),
            PianoRollEvent::Hint(text) => self.say_piano(text.clone(), cx),
            PianoRollEvent::Seek(tick) => self
                .song_page
                .update(cx, |page, cx| page.seek_to(*tick, cx)),
            PianoRollEvent::ToggleFollow => {
                self.song_page.update(cx, |page, cx| page.toggle_follow(cx))
            }
            _ => return false,
        }
        true
    }

    /// Ob die Piano Roll gerade zu sehen ist, im Dock oder im Editor der Beat Seite.
    pub(super) fn piano_shown(&self, cx: &App) -> bool {
        let on_beat = self.page == Page::Beat && self.beat_page.read(cx).shows_piano();
        !self.full_mixer_open
            && (on_beat || self.visible_bottom_tab() == Some(BottomTab::PianoRoll))
    }

    fn say_piano(&mut self, text: String, cx: &mut Context<Self>) {
        self.status = Some((text.into(), Instant::now()));
        cx.notify();
    }
}
