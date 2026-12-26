//! Das Tempo eintippen: ein Klick auf die Zahl der Transportleiste macht sie zum Eingabefeld.
//!
//! Ein selbst gewähltes Tempo gilt auch mit eingeschaltetem Auto BPM: der nächste Import fragt
//! und erkennt dann nicht (ADR 0018, Nachtrag). Nach Undo oder in einem anderen Projekt gilt
//! wieder die Erkennung.

use gpui::{FocusHandle, KeyDownEvent};

use super::*;
use crate::timeline::tempolane::bpm_input_text;
use crate::transport::bpm_label;

/// So viele Zeichen nimmt das Feld, genug für `123.45`.
const MAX_LEN: usize = 6;

/// Die laufende Eingabe.
pub(crate) struct BpmEntry {
    /// Was im Feld steht.
    pub text: String,
    /// Noch nichts getippt: die erste Ziffer ersetzt den ganzen Text.
    pub fresh: bool,
    /// Der Fokus des Felds.
    pub focus: FocusHandle,
    /// Stelle im Song beim Öffnen, die Wiedergabe läuft weiter.
    at: Tick,
}

/// Das selbst gewählte Tempo und das Projekt, für das es gilt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct OwnTempo {
    epoch: u64,
    bpm: f32,
}

/// Das eingegebene Tempo, `None` bei Unsinn und außerhalb der Spanne.
fn parse(text: &str) -> Option<f32> {
    let bpm: f32 = text.replace(',', ".").parse().ok()?;
    (BPM_MIN..=BPM_MAX).contains(&bpm).then_some(bpm)
}

impl Shell {
    /// Öffnet das Feld mit dem Tempo, das die Leiste gerade zeigt.
    pub(crate) fn open_bpm_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bpm_entry.is_some() {
            return;
        }
        let page = self.song_page.read(cx);
        let at = page.playhead_at(Instant::now(), cx);
        let bpm = crate::chrome::transport_bar::shown_bpm(
            self.state.transport.bpm,
            page.tempo_at(at),
            at,
        );
        self.chrome.close_popup();
        self.remember_focus(window, cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.bpm_entry = Some(BpmEntry {
            text: bpm_input_text(f64::from(bpm)),
            fresh: true,
            focus,
            at,
        });
        cx.notify();
    }

    /// Eine Taste im Feld: Ziffern, Punkt und Komma, Rücktaste, Enter übernimmt, Escape bricht ab.
    pub(crate) fn on_bpm_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = &mut self.bpm_entry else {
            return;
        };
        let k = &event.keystroke;
        match k.key.as_str() {
            "escape" => self.close_bpm_entry(window, cx),
            "enter" => self.commit_bpm(window, cx),
            "backspace" | "delete" => {
                if std::mem::take(&mut entry.fresh) {
                    entry.text.clear();
                } else {
                    entry.text.pop();
                }
            }
            _ => {
                let m = &k.modifiers;
                let typed = (k.key_char.as_deref())
                    .filter(|_| !(m.control || m.alt || m.platform))
                    .unwrap_or_default();
                for c in typed.chars() {
                    if !(c.is_ascii_digit() || c == '.' || c == ',') {
                        continue;
                    }
                    if std::mem::take(&mut entry.fresh) {
                        entry.text.clear();
                    }
                    if entry.text.len() < MAX_LEN {
                        entry.text.push(c);
                    }
                }
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Enter: übernimmt das Tempo. Passt es nicht, bleibt das Feld offen und die Statusleiste
    /// nennt die Spanne.
    fn commit_bpm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = &self.bpm_entry else {
            return;
        };
        let (at, text) = (entry.at, parse(&entry.text));
        let Some(bpm) = text else {
            let range = format!("Das Tempo geht von {BPM_MIN} bis {BPM_MAX} BPM");
            self.status = Some((range.into(), Instant::now()));
            return;
        };
        self.close_bpm_entry(window, cx);
        self.set_own_tempo(at, bpm, cx);
    }

    /// Klick neben das Feld: übernimmt eine getippte, gültige Zahl, sonst bleibt das alte Tempo.
    pub(crate) fn leave_bpm_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = &self.bpm_entry else {
            return;
        };
        let (at, bpm) = (entry.at, parse(&entry.text).filter(|_| !entry.fresh));
        self.close_bpm_entry(window, cx);
        if let Some(bpm) = bpm {
            self.set_own_tempo(at, bpm, cx);
        }
    }

    fn close_bpm_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bpm_entry.take().is_some() {
            self.restore_focus(window, cx);
            cx.notify();
        }
    }

    /// Setzt das Tempo, das der Nutzer für die Stelle `at` gewählt hat: hinter einem Tempo Wechsel
    /// das des Wechsels, sonst das am Anfang des Songs. Ein Undo Schritt.
    pub(super) fn set_own_tempo(&mut self, at: Tick, bpm: f32, cx: &mut Context<Self>) {
        let later = self
            .song_page
            .update(cx, |page, cx| page.change_tempo_point(at, bpm, cx));
        match later {
            Some(edit) => self.state.record_tempo(edit),
            None if self.song_page.read(cx).tempo_point(at) == Tick::ZERO => {
                let page = &self.song_page;
                self.state.set_bpm(bpm, |bpm| {
                    page.update(cx, |page, cx| page.change_tempo(bpm, cx))
                });
                self.keep_own_tempo(cx);
            }
            None => {}
        }
        self.forward_events(cx);
        cx.notify();
    }

    /// Merkt das Tempo am Anfang des Songs als selbst gewählt.
    pub(super) fn keep_own_tempo(&mut self, cx: &App) {
        self.own_tempo = Some(OwnTempo {
            epoch: self.song_page.read(cx).epoch(),
            bpm: self.state.transport.bpm,
        });
    }

    /// Meldung für einen Import, dessen Tempo nicht erkannt wird, weil der Nutzer sein Tempo selbst
    /// gewählt hat. `None`, wenn Auto BPM entscheiden darf.
    pub(super) fn own_tempo_message(&self, cx: &App) -> Option<String> {
        let now = OwnTempo {
            epoch: self.song_page.read(cx).epoch(),
            bpm: self.state.transport.bpm,
        };
        (self.own_tempo == Some(now)).then(|| {
            let bpm = bpm_label(now.bpm);
            format!("Dein Tempo {bpm} BPM bleibt, Auto BPM hat nichts geändert")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tempo_has_a_point_or_a_comma_and_stays_in_range() {
        assert_eq!(parse("93,5"), Some(93.5));
        assert_eq!(parse("140."), Some(140.0));
        for bad in ["", ".", "1.2.3", "19", "401"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
