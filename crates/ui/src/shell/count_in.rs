//! Vorzählen vor der Aufnahme in der Shell (ADR 0027, Nachtrag "3 2 1"): die Wahl im Popup des
//! Aufnahme Knopfs und die große Zahl über der Seite. Die Zahl kommt aus der Engine und wechselt
//! mit dem Klick, eine eigene Uhr gibt es nicht.

use gpui::FontWeight;

use super::*;
use crate::chrome::parts::tabular_nums;
use crate::song::publish::CountIn;

/// Durchmesser der Scheibe hinter der Zahl.
const DISC: f32 = 220.0;
/// Schriftgröße der Zahl.
const NUMBER: f32 = 140.0;

/// Was gerade gezählt wird.
#[derive(Default)]
pub(super) struct CountInHost {
    /// Die gezeigte Zahl, `None` ohne Vorzähler.
    pub(super) beat: Option<u32>,
    /// Fängt Escape ab, solange gezählt wird, egal wo der Fokus liegt.
    pub(super) keys: Option<Subscription>,
}

impl Shell {
    /// Wählt im Popup des Aufnahme Knopfs, was vor der Aufnahme gezählt wird, und merkt es.
    pub(crate) fn pick_count_in(&mut self, count_in: CountIn, cx: &mut Context<Self>) {
        self.chrome.click.count_in = count_in;
        self.prefs.set_click_settings(self.chrome.click);
        cx.notify();
    }

    /// Schaltet um, ob auch das Abspielen ohne Aufnahme erst zählt, und merkt es.
    pub(crate) fn toggle_count_in_play(&mut self, cx: &mut Context<Self>) {
        self.chrome.click.count_in_play = !self.chrome.click.count_in_play;
        self.prefs.set_click_settings(self.chrome.click);
        cx.notify();
    }

    /// Übernimmt die Zahl der Engine. Solange gezählt wird, bricht Escape wie Stop ab.
    pub(super) fn sync_count_in(&mut self, cx: &mut Context<Self>) {
        let beat = self.state.count_in_beat();
        if beat == self.count_in.beat {
            return;
        }
        self.count_in.beat = beat;
        if beat.is_none() {
            self.count_in.keys = None;
        } else if self.count_in.keys.is_none() {
            let shell = cx.weak_entity();
            self.count_in.keys = Some(cx.intercept_keystrokes(move |event, _, cx| {
                if event.keystroke.key != "escape" {
                    return;
                }
                cx.stop_propagation();
                // Schlägt das fehl, ist die Shell weg und es zählt nichts mehr.
                shell.update(cx, |shell, cx| shell.stop(cx)).ok();
            }));
        }
        cx.notify();
    }

    /// Die große Zahl in der Mitte der Seite. Sie nimmt keine Maus an, Klicks gehen an die Seite.
    pub(super) fn count_in_overlay(&self, t: &Theme) -> Option<impl IntoElement + use<>> {
        let beat = self.count_in.beat?;
        let accent = Hsla::from(t.accent);
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .debug_selector(|| "count-in".into())
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(DISC))
                        .rounded_full()
                        .bg(Hsla::from(t.background).opacity(0.9))
                        .border_4()
                        .border_color(accent)
                        .text_size(px(NUMBER))
                        .line_height(px(NUMBER))
                        .font_weight(FontWeight::BOLD)
                        .font_features(tabular_nums())
                        .text_color(accent)
                        .child(beat.to_string()),
                ),
        )
    }
}
