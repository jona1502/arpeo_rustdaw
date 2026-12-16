//! Zustand des Transports (Play, Stop, Tempo) ohne gpui.

use rustdaw_protocol::{Command, Event};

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
        todo!()
    }
}

impl TransportState {
    /// Übernimmt [`Event::Transport`], andere Ereignisse ändern nichts.
    pub fn apply(&mut self, _event: Event) {
        todo!()
    }

    /// Befehl für den Play Knopf.
    pub fn play(&self) -> Command {
        todo!()
    }

    /// Befehl für den Stop Knopf.
    pub fn stop(&self) -> Command {
        todo!()
    }

    /// Befehl für die Leertaste: Stop während der Wiedergabe, sonst Play.
    pub fn toggle(&self) -> Command {
        todo!()
    }

    /// Befehl, der das Tempo um `delta` BPM verschiebt, begrenzt auf [`BPM_MIN`] bis
    /// [`BPM_MAX`].
    pub fn nudge_bpm(&self, _delta: f32) -> Command {
        todo!()
    }
}

/// Text der Tempo Anzeige: ganze Zahl, bei Bruchteil eine Nachkommastelle.
pub fn bpm_label(_bpm: f32) -> String {
    todo!()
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
    fn default_is_stopped_at_120() {
        assert_eq!(TransportState::default(), state(false, 120.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn apply_takes_over_transport_event() {
        let mut s = TransportState::default();
        s.apply(Event::Transport {
            playing: true,
            bpm: 133.0,
        });
        assert_eq!(s, state(true, 133.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn apply_ignores_other_events() {
        let mut s = state(true, 99.0);
        s.apply(Event::Playhead { step: 4 });
        assert_eq!(s, state(true, 99.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn apply_ignores_non_finite_tempo() {
        let mut s = state(false, 99.0);
        s.apply(Event::Transport {
            playing: true,
            bpm: f32::NAN,
        });
        assert_eq!(s, state(true, 99.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn play_and_stop_return_matching_commands() {
        let s = TransportState::default();
        assert_eq!(s.play(), Command::Play);
        assert_eq!(s.stop(), Command::Stop);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn toggle_stops_when_playing_and_plays_when_stopped() {
        assert_eq!(state(false, 120.0).toggle(), Command::Play);
        assert_eq!(state(true, 120.0).toggle(), Command::Stop);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn nudge_adds_delta() {
        let s = state(false, 120.0);
        assert_eq!(s.nudge_bpm(1.0), tempo(121.0));
        assert_eq!(s.nudge_bpm(-10.0), tempo(110.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn nudge_clamps_at_20_and_400() {
        assert_eq!(state(false, 20.0).nudge_bpm(-1.0), tempo(20.0));
        assert_eq!(state(false, 25.0).nudge_bpm(-10.0), tempo(20.0));
        assert_eq!(state(false, 400.0).nudge_bpm(1.0), tempo(400.0));
        assert_eq!(state(false, 395.0).nudge_bpm(10.0), tempo(400.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
