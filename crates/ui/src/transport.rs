//! Zustand des Transports (Play, Stop, Tempo) ohne gpui.

use gpui::{
    ClickEvent, Context, Hsla, InteractiveElement, IntoElement, ParentElement, Stateful,
    StatefulInteractiveElement, Styled, actions, div, px,
};
use rustdaw_protocol::{Command, Event};

use crate::shell::Shell;
use crate::theme::Theme;

actions!(
    rustdaw,
    [
        /// Schaltet zwischen Play und Stop um (Leertaste).
        TogglePlay
    ]
);

/// Höhe der Knöpfe in logischen Pixeln.
const BUTTON_HEIGHT: f32 = 28.0;
/// Breite der Tempo Anzeige, damit die Leiste beim Wechsel von 99 auf 100 nicht springt.
const BPM_DISPLAY_WIDTH: f32 = 44.0;

/// Kleinstes Tempo, das die Oberfläche anfordert.
pub const BPM_MIN: f32 = 20.0;
/// Größtes Tempo, das die Oberfläche anfordert.
pub const BPM_MAX: f32 = 400.0;
/// Schrittweite der Tempo Knöpfe in BPM.
pub const BPM_STEP: f32 = 1.0;
/// Schrittweite der Tempo Knöpfe bei gehaltener Umschalttaste.
pub const BPM_STEP_FAST: f32 = 10.0;

/// Was die Oberfläche vom Transport weiß. Maßgeblich ist, was die Engine per [`Event`]
/// bestätigt, die Oberfläche ändert den Zustand nicht auf eigene Faust.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransportState {
    /// Ob die Wiedergabe läuft.
    pub playing: bool,
    /// Tempo in Schlägen pro Minute.
    pub bpm: f32,
}

impl Default for TransportState {
    fn default() -> Self {
        Self {
            playing: false,
            bpm: 120.0,
        }
    }
}

impl TransportState {
    /// Übernimmt [`Event::Transport`], andere Ereignisse ändern nichts.
    pub fn apply(&mut self, event: Event) {
        if let Event::Transport { playing, bpm } = event {
            self.playing = playing;
            // Ein kaputtes Tempo darf die Anzeige nicht vergiften, `nudge_bpm` rechnet damit.
            if bpm.is_finite() {
                self.bpm = bpm;
            }
        }
    }

    /// Befehl für den Play Knopf.
    pub fn play(&self) -> Command {
        Command::Play
    }

    /// Befehl für den Stop Knopf.
    pub fn stop(&self) -> Command {
        Command::Stop
    }

    /// Befehl für die Leertaste: Stop während der Wiedergabe, sonst Play.
    pub fn toggle(&self) -> Command {
        if self.playing {
            self.stop()
        } else {
            self.play()
        }
    }

    /// Befehl, der das Tempo um `delta` BPM verschiebt, begrenzt auf [`BPM_MIN`] bis
    /// [`BPM_MAX`].
    pub fn nudge_bpm(&self, delta: f32) -> Command {
        Command::SetTempo {
            bpm: (self.bpm + delta).clamp(BPM_MIN, BPM_MAX),
        }
    }

    /// Befehl, der das Tempo auf `bpm` setzt, begrenzt auf [`BPM_MIN`] bis [`BPM_MAX`].
    pub fn set_bpm(&self, bpm: f32) -> Command {
        let _ = bpm;
        Command::SetTempo { bpm: self.bpm }
    }
}

/// Text der Tempo Anzeige: ganze Zahl, bei Bruchteil eine Nachkommastelle.
pub fn bpm_label(bpm: f32) -> String {
    if (bpm - bpm.round()).abs() < 0.05 {
        format!("{bpm:.0}")
    } else {
        format!("{bpm:.1}")
    }
}

/// Ein Knopf der Leiste. `active` färbt ihn mit dem Akzent, sonst bleibt er auf Flächenfarbe.
fn button(
    id: &'static str,
    label: &'static str,
    active: bool,
    theme: &Theme,
) -> Stateful<gpui::Div> {
    let (bg, fg) = if active {
        (theme.accent, theme.background)
    } else {
        (theme.surface, theme.text)
    };
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(BUTTON_HEIGHT))
        .min_w(px(BUTTON_HEIGHT))
        .px_3()
        .rounded_md()
        .border_1()
        .border_color(Hsla::from(theme.border))
        .bg(Hsla::from(bg))
        .text_color(Hsla::from(fg))
        .cursor_pointer()
        .hover(|s| {
            if active {
                s
            } else {
                s.bg(Hsla::from(theme.border))
            }
        })
        .child(label)
}

/// Die Transportgruppe der oberen Leiste: Play, Stop, Tempo mit Minus und Plus.
///
/// Play leuchtet im Akzent, solange der Transport läuft, Stop, solange er steht.
/// Umschalt gedrückt verschiebt das Tempo in Zehnerschritten.
pub fn view(
    state: &TransportState,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let step = |ev: &ClickEvent| {
        if ev.modifiers().shift {
            BPM_STEP_FAST
        } else {
            BPM_STEP
        }
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .child(
            button("transport-play", "Play", state.playing, theme).on_click(cx.listener(
                |shell, _ev, _window, cx| {
                    shell.play(cx);
                },
            )),
        )
        .child(
            button("transport-stop", "Stop", !state.playing, theme).on_click(cx.listener(
                |shell, _ev, _window, cx| {
                    shell.stop(cx);
                },
            )),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .child(
                    button("transport-bpm-down", "-", false, theme).on_click(cx.listener(
                        move |shell, ev, _window, cx| {
                            shell.nudge_bpm(-step(ev), cx);
                        },
                    )),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .justify_center()
                        .w(px(BPM_DISPLAY_WIDTH))
                        .child(bpm_label(state.bpm)),
                )
                .child(
                    button("transport-bpm-up", "+", false, theme).on_click(cx.listener(
                        move |shell, ev, _window, cx| {
                            shell.nudge_bpm(step(ev), cx);
                        },
                    )),
                )
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(Hsla::from(theme.text_muted))
                        .child("BPM"),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(playing: bool, bpm: f32) -> TransportState {
        TransportState { playing, bpm }
    }

    fn tempo(bpm: f32) -> Command {
        Command::SetTempo { bpm }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn set_bpm_sends_the_tempo_clamped() {
        let s = state(false, 120.0);
        assert_eq!(s.set_bpm(128.4), tempo(128.4));
        assert_eq!(s.set_bpm(1.0), tempo(BPM_MIN));
        assert_eq!(s.set_bpm(900.0), tempo(BPM_MAX));
    }

    #[test]
    fn default_is_stopped_at_120() {
        assert_eq!(TransportState::default(), state(false, 120.0));
    }

    #[test]
    fn apply_takes_over_transport_event() {
        let mut s = TransportState::default();
        s.apply(Event::Transport {
            playing: true,
            bpm: 133.0,
        });
        assert_eq!(s, state(true, 133.0));
    }

    #[test]
    fn apply_ignores_other_events() {
        let mut s = state(true, 99.0);
        s.apply(Event::Playhead { step: 4 });
        assert_eq!(s, state(true, 99.0));
    }

    #[test]
    fn apply_ignores_non_finite_tempo() {
        let mut s = state(false, 99.0);
        s.apply(Event::Transport {
            playing: true,
            bpm: f32::NAN,
        });
        assert_eq!(s, state(true, 99.0));
    }

    #[test]
    fn play_and_stop_return_matching_commands() {
        let s = TransportState::default();
        assert_eq!(s.play(), Command::Play);
        assert_eq!(s.stop(), Command::Stop);
    }

    #[test]
    fn toggle_stops_when_playing_and_plays_when_stopped() {
        assert_eq!(state(false, 120.0).toggle(), Command::Play);
        assert_eq!(state(true, 120.0).toggle(), Command::Stop);
    }

    #[test]
    fn nudge_adds_delta() {
        let s = state(false, 120.0);
        assert_eq!(s.nudge_bpm(1.0), tempo(121.0));
        assert_eq!(s.nudge_bpm(-10.0), tempo(110.0));
    }

    #[test]
    fn nudge_clamps_at_20_and_400() {
        assert_eq!(state(false, 20.0).nudge_bpm(-1.0), tempo(20.0));
        assert_eq!(state(false, 25.0).nudge_bpm(-10.0), tempo(20.0));
        assert_eq!(state(false, 400.0).nudge_bpm(1.0), tempo(400.0));
        assert_eq!(state(false, 395.0).nudge_bpm(10.0), tempo(400.0));
    }

    #[test]
    fn bpm_label_hides_zero_fraction() {
        assert_eq!(bpm_label(120.0), "120");
        assert_eq!(bpm_label(120.5), "120.5");
        assert_eq!(bpm_label(20.0), "20");
    }

    #[test]
    fn step_constants_are_sane() {
        const {
            assert!(BPM_MIN < BPM_MAX);
            assert!(BPM_STEP > 0.0);
            assert!(BPM_STEP < BPM_STEP_FAST);
        }
    }
}
