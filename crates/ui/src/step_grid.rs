//! Step Grid: Zeilen pro Spur, ein Schalter pro Step und ein laufender Playhead.

use rustdaw_model::TrackId;
use rustdaw_protocol::{Command, Event};

/// Eine Zeile des Step Grids, also eine Spur mit ihren Steps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackRow {
    /// Kennung der Spur.
    pub id: TrackId,
    /// Anzeigename der Spur.
    pub name: String,
    /// Zustand der Steps, `true` bedeutet aktiv.
    pub steps: Vec<bool>,
}

/// Zustand des Step Grids ohne gpui, damit er sich einfach testen lässt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepGridState {
    rows: Vec<TrackRow>,
    playhead: Option<u16>,
}

impl StepGridState {
    /// Erzeugt den Zustand aus den Startdaten, ohne Playhead.
    pub fn new(rows: Vec<TrackRow>) -> Self {
        Self {
            rows,
            playhead: None,
        }
    }

    /// Schaltet einen Step sofort lokal um und liefert den Befehl für die Engine.
    ///
    /// Liegt Zeile oder Step außerhalb des gültigen Bereichs, passiert nichts und das
    /// Ergebnis ist `None`.
    pub fn toggle(&mut self, row: usize, step: usize) -> Option<Command> {
        let step_id = u16::try_from(step).ok()?;
        let row = self.rows.get_mut(row)?;
        let cell = row.steps.get_mut(step)?;
        *cell = !*cell;
        Some(Command::ToggleStep {
            track: row.id,
            step: step_id,
        })
    }

    /// Übernimmt ein Ereignis der Engine. Nicht relevante Ereignisse werden ignoriert.
    ///
    /// Ein Playhead hinter dem Ende der längsten Zeile wird verworfen. Stoppt der
    /// Transport, verschwindet der Playhead.
    pub fn apply(&mut self, event: &Event) {
        match *event {
            Event::Playhead { step } => {
                let len = self.rows.iter().map(|r| r.steps.len()).max().unwrap_or(0);
                if usize::from(step) < len {
                    self.playhead = Some(step);
                }
            }
            Event::Transport { playing: false, .. } => self.playhead = None,
            Event::Transport { .. } | Event::Level { .. } => {}
        }
    }

    /// Die Zeilen in Anzeigereihenfolge.
    pub fn rows(&self) -> &[TrackRow] {
        &self.rows
    }

    /// Der aktuelle Playhead, `None` wenn keiner läuft.
    pub fn playhead(&self) -> Option<u16> {
        self.playhead
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> StepGridState {
        StepGridState::new(vec![
            TrackRow {
                id: TrackId(7),
                name: "kick".into(),
                steps: vec![false; 16],
            },
            TrackRow {
                id: TrackId(9),
                name: "snare".into(),
                steps: vec![false; 16],
            },
        ])
    }

    #[test]
    fn toggle_flips_step_and_returns_command() {
        let mut s = state();
        let cmd = s.toggle(1, 5);
        assert_eq!(
            cmd,
            Some(Command::ToggleStep {
                track: TrackId(9),
                step: 5
            })
        );
        assert!(s.rows()[1].steps[5]);
        assert!(!s.rows()[0].steps[5]);
    }

    #[test]
    fn toggle_twice_restores_state() {
        let mut s = state();
        let before = s.clone();
        assert!(s.toggle(0, 3).is_some());
        assert!(s.toggle(0, 3).is_some());
        assert_eq!(s, before);
    }

    #[test]
    fn toggle_out_of_range_returns_none_and_changes_nothing() {
        let mut s = state();
        let before = s.clone();
        assert_eq!(s.toggle(2, 0), None);
        assert_eq!(s.toggle(0, 16), None);
        assert_eq!(s.toggle(usize::MAX, usize::MAX), None);
        assert_eq!(s, before);
    }

    #[test]
    fn playhead_event_sets_playhead() {
        let mut s = state();
        s.apply(&Event::Playhead { step: 4 });
        assert_eq!(s.playhead(), Some(4));
        s.apply(&Event::Playhead { step: 15 });
        assert_eq!(s.playhead(), Some(15));
    }

    #[test]
    fn playhead_outside_length_is_ignored() {
        let mut s = state();
        s.apply(&Event::Playhead { step: 2 });
        s.apply(&Event::Playhead { step: 16 });
        assert_eq!(s.playhead(), Some(2));
        s.apply(&Event::Playhead { step: u16::MAX });
        assert_eq!(s.playhead(), Some(2));
    }

    #[test]
    fn transport_stop_clears_playhead() {
        let mut s = state();
        s.apply(&Event::Playhead { step: 8 });
        s.apply(&Event::Transport {
            playing: true,
            bpm: 120.0,
        });
        assert_eq!(s.playhead(), Some(8));
        s.apply(&Event::Transport {
            playing: false,
            bpm: 120.0,
        });
        assert_eq!(s.playhead(), None);
    }

    #[test]
    fn other_events_change_nothing() {
        use rustdaw_protocol::{Level, MeterTarget};
        let mut s = state();
        s.apply(&Event::Playhead { step: 1 });
        let before = s.clone();
        s.apply(&Event::Level {
            target: MeterTarget::Master,
            level: Level {
                peak_l: 0.5,
                peak_r: 0.5,
                rms_l: 0.25,
                rms_r: 0.25,
            },
        });
        assert_eq!(s, before);
    }
}
