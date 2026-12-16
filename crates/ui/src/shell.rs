//! Fensterrahmen mit Leiste, Seitenleiste, Hauptbereich und Statusleiste.

use gpui::{Context, Hsla, IntoElement, ParentElement, Render, Styled, Window, div, px};

use crate::layout::{SIDEBAR_WIDTH, STATUS_BAR_HEIGHT, TOP_BAR_HEIGHT};
use crate::link::EngineLink;
use crate::meter::MeterState;
use crate::theme::Theme;
use crate::transport::TransportState;
use rustdaw_protocol::Command;

/// Zustand hinter der Shell ohne gpui: die Verbindung zur Engine, Transport und Pegel.
///
/// Hier laufen Befehle hinaus und Ereignisse herein. Die Ansicht liest nur die öffentlichen
/// Zustände und ruft die Methoden auf, dadurch ist alles ohne Fenster testbar.
pub struct ShellState {
    link: Box<dyn EngineLink>,
    /// Transport, wie ihn die Engine zuletzt bestätigt hat.
    pub transport: TransportState,
    /// Master Pegel mit Peak Hold.
    pub meter: MeterState,
}

impl ShellState {
    /// Zustand mit Stille und gestopptem Transport über der gegebenen Verbindung.
    pub fn new(link: Box<dyn EngineLink>) -> Self {
        Self {
            link,
            transport: TransportState::default(),
            meter: MeterState::new(),
        }
    }

    /// Schickt Play oder Stop, je nach bestätigtem Zustand, und holt die Antwort sofort ab.
    pub fn toggle_play(&mut self) {
        let cmd = self.transport.toggle();
        self.send(cmd);
    }

    /// Schickt Play und holt die Antwort sofort ab.
    pub fn play(&mut self) {
        let cmd = self.transport.play();
        self.send(cmd);
    }

    /// Schickt Stop und holt die Antwort sofort ab.
    pub fn stop(&mut self) {
        let cmd = self.transport.stop();
        self.send(cmd);
    }

    /// Verschiebt das Tempo um `delta` BPM und holt die Antwort sofort ab.
    pub fn nudge_bpm(&mut self, delta: f32) {
        let cmd = self.transport.nudge_bpm(delta);
        self.send(cmd);
    }

    /// Lässt den Pegel um `dt` Sekunden fallen und liest alle neuen Ereignisse der Engine.
    /// Gibt `true` zurück, wenn sich etwas Sichtbares geändert hat.
    pub fn poll(&mut self, dt: f32) -> bool {
        let before = (self.transport, self.meter);
        self.meter.tick(dt);
        let Self {
            link,
            transport,
            meter,
        } = self;
        link.poll(&mut |event| {
            transport.apply(event);
            meter.apply(event);
        });
        before != (self.transport, self.meter)
    }

    /// Schickt den Befehl und liest sofort, damit die Anzeige nicht bis zum nächsten Timer
    /// Takt auf die Bestätigung wartet. Zwei schnelle Klicks rechnen so vom neuen Tempo aus.
    fn send(&mut self, cmd: Command) {
        self.link.send(cmd);
        self.poll(0.0);
    }
}

/// Wurzelansicht des Fensters. Leere Platzhalter, keine Interaktion.
pub struct Shell {
    theme: Theme,
}

impl Shell {
    /// Erzeugt die Shell mit dem dunklen Theme.
    pub fn new() -> Self {
        Self {
            theme: Theme::dark(),
        }
    }
}

impl Default for Shell {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let bar = |label: &'static str| div().flex().flex_none().items_center().px_3().child(label);
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(Hsla::from(t.background))
            .text_color(Hsla::from(t.text))
            .child(
                bar("rustdaw")
                    .h(px(TOP_BAR_HEIGHT))
                    .w_full()
                    .bg(Hsla::from(t.surface))
                    .border_b_1()
                    .border_color(Hsla::from(t.border)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .w(px(SIDEBAR_WIDTH))
                            .h_full()
                            .flex_none()
                            .bg(Hsla::from(t.surface))
                            .border_r_1()
                            .border_color(Hsla::from(t.border))
                            .p_3()
                            .child("Browser"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .bg(Hsla::from(t.background))
                            .p_3()
                            .child("Arrangement"),
                    ),
            )
            .child(
                bar(concat!("rustdaw ", env!("CARGO_PKG_VERSION")))
                    .h(px(STATUS_BAR_HEIGHT))
                    .w_full()
                    .bg(Hsla::from(t.surface))
                    .border_t_1()
                    .border_color(Hsla::from(t.border))
                    .text_xs()
                    .text_color(Hsla::from(t.text_muted)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::RecordingLink;
    use rustdaw_protocol::{Command, Event, Level, MeterTarget};

    fn state() -> (ShellState, RecordingLink) {
        let probe = RecordingLink::new();
        (ShellState::new(Box::new(probe.clone())), probe)
    }

    fn master(peak: f32) -> Event {
        Event::Level {
            target: MeterTarget::Master,
            level: Level {
                peak_l: peak,
                peak_r: peak,
                rms_l: 0.0,
                rms_r: 0.0,
            },
        }
    }

    #[test]
    fn starts_stopped_and_silent() {
        let (s, probe) = state();
        assert!(!s.transport.playing);
        assert_eq!(s.meter, MeterState::new());
        assert!(probe.sent().is_empty());
    }

    #[test]
    fn play_and_stop_send_their_commands() {
        let (mut s, probe) = state();
        s.play();
        s.stop();
        assert_eq!(probe.sent(), vec![Command::Play, Command::Stop]);
    }

    #[test]
    fn toggle_follows_the_confirmed_state() {
        let (mut s, probe) = state();
        s.toggle_play();
        probe.push_event(Event::Transport {
            playing: true,
            bpm: 120.0,
        });
        assert!(s.poll(0.0));
        s.toggle_play();
        assert_eq!(probe.sent(), vec![Command::Play, Command::Stop]);
    }

    #[test]
    fn answer_to_a_command_is_picked_up_without_waiting_for_the_timer() {
        let (mut s, probe) = state();
        probe.push_event(Event::Transport {
            playing: true,
            bpm: 90.0,
        });
        s.nudge_bpm(1.0);
        assert!(s.transport.playing);
        assert_eq!(s.transport.bpm, 90.0);
    }

    #[test]
    fn nudge_sends_a_clamped_tempo() {
        let (mut s, probe) = state();
        s.nudge_bpm(10.0);
        s.nudge_bpm(-1000.0);
        assert_eq!(
            probe.sent(),
            vec![
                Command::SetTempo { bpm: 130.0 },
                Command::SetTempo { bpm: 20.0 }
            ]
        );
    }

    #[test]
    fn poll_without_news_reports_no_change() {
        let (mut s, _probe) = state();
        assert!(!s.poll(0.016));
        assert!(!s.poll(0.016));
    }

    #[test]
    fn level_event_is_a_change_and_the_decay_is_one_too() {
        let (mut s, probe) = state();
        probe.push_event(master(1.0));
        assert!(s.poll(0.016));
        assert_eq!(s.meter.left_bar(), 1.0);
        assert!(s.poll(0.5), "falling meter must redraw");
        assert!(s.meter.left_bar() < 1.0);
    }

    #[test]
    fn repeated_identical_level_with_decayed_meter_settles() {
        let (mut s, probe) = state();
        probe.push_event(master(1.0));
        s.poll(0.0);
        s.poll(1000.0); // fällt bis zum Boden
        assert!(!s.poll(0.016), "silent meter at the floor is no change");
    }
}
