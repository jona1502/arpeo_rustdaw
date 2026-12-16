//! Step Grid: Zeilen pro Spur, ein Schalter pro Step und ein laufender Playhead.

use gpui::{
    Context, EventEmitter, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Render, Styled, Window, div, px,
};
use rustdaw_model::TrackId;
use rustdaw_protocol::{Command, Event};

use crate::theme::Theme;

/// Breite der Spalte mit dem Spurnamen in Pixeln.
pub const NAME_WIDTH: f32 = 72.0;
/// Kantenlänge einer Zelle in Pixeln.
pub const CELL_SIZE: f32 = 28.0;
/// Abstand zwischen Zellen und zwischen Zeilen in Pixeln.
pub const CELL_GAP: f32 = 4.0;
/// Jede wievielte Zelle einen Taktschlag beginnt.
pub const BEAT_STEPS: usize = 4;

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

    /// Übernimmt einen Befehl so, als hätte der Nutzer ihn eben selbst ausgelöst.
    ///
    /// Das Grid ist ein lokaler Spiegel der Engine. Macht die Oberfläche etwas rückgängig,
    /// schickt sie Befehle an die Engine und muss die Anzeige mit denselben Befehlen
    /// nachziehen. [`Command::ToggleStep`] schaltet den Step der Spur mit dieser Kennung um.
    /// Alle anderen Befehle gehören nicht zum Grid und werden ignoriert, ebenso unbekannte
    /// Spuren und Steps außerhalb der Zeile. Liefert `true`, wenn sich ein Step geändert hat.
    pub fn apply_command(&mut self, cmd: &Command) -> bool {
        let Command::ToggleStep { track, step } = *cmd else {
            return false;
        };
        let Some(row) = self.rows.iter_mut().find(|r| r.id == track) else {
            return false;
        };
        let Some(cell) = row.steps.get_mut(usize::from(step)) else {
            return false;
        };
        *cell = !*cell;
        true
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

/// Gpui Ansicht des Step Grids.
///
/// Ein Klick mit der linken Maustaste auf eine Zelle schaltet den Step um und sendet den
/// Befehl als [`EventEmitter`] Ereignis. Wer das Grid besitzt, abonniert es mit
/// `cx.subscribe` und leitet den Befehl weiter.
pub struct StepGrid {
    state: StepGridState,
    theme: Theme,
}

impl StepGrid {
    /// Erzeugt die Ansicht mit dem dunklen Theme.
    pub fn new(rows: Vec<TrackRow>) -> Self {
        Self {
            state: StepGridState::new(rows),
            theme: Theme::dark(),
        }
    }

    /// Wechselt das Theme und zeichnet neu.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    /// Übernimmt ein Ereignis der Engine und zeichnet bei Änderung neu.
    pub fn apply_event(&mut self, event: &Event, cx: &mut Context<Self>) {
        let before = self.state.playhead();
        self.state.apply(event);
        if self.state.playhead() != before {
            cx.notify();
        }
    }

    /// Übernimmt einen Befehl, den die Shell selbst an die Engine geschickt hat (Undo, Redo),
    /// und zeichnet bei Änderung neu. Es wird nichts weitergemeldet, die Shell kennt den
    /// Befehl bereits.
    pub fn apply_command(&mut self, cmd: &Command, cx: &mut Context<Self>) {
        if self.state.apply_command(cmd) {
            cx.notify();
        }
    }

    /// Der Zustand des Grids, etwa für Tests der Einbindung.
    pub fn state(&self) -> &StepGridState {
        &self.state
    }
}

impl EventEmitter<Command> for StepGrid {}

impl Render for StepGrid {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let playhead = self.state.playhead().map(usize::from);
        let mut grid = div().flex().flex_col().gap(px(CELL_GAP));
        for (row_ix, row) in self.state.rows().iter().enumerate() {
            let mut cells = div().flex().flex_row().gap(px(CELL_GAP));
            for (step_ix, &on) in row.steps.iter().enumerate() {
                let border = if playhead == Some(step_ix) {
                    t.text
                } else if step_ix % BEAT_STEPS == 0 {
                    t.text_muted
                } else {
                    t.border
                };
                cells = cells.child(
                    div()
                        .w(px(CELL_SIZE))
                        .h(px(CELL_SIZE))
                        .flex_none()
                        .border_1()
                        .border_color(Hsla::from(border))
                        .bg(Hsla::from(if on { t.accent } else { t.surface }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                if let Some(cmd) = this.state.toggle(row_ix, step_ix) {
                                    cx.emit(cmd);
                                    cx.notify();
                                }
                            }),
                        ),
                );
            }
            grid = grid.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(CELL_GAP))
                    .child(
                        div()
                            .w(px(NAME_WIDTH))
                            .flex_none()
                            .text_sm()
                            .text_color(Hsla::from(t.text_muted))
                            .child(row.name.clone()),
                    )
                    .child(cells),
            );
        }
        grid.p_3().bg(Hsla::from(t.background))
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

    #[test]
    fn apply_command_toggles_the_step_of_the_track_with_that_id() {
        let mut s = state();
        let cmd = Command::ToggleStep {
            track: TrackId(9),
            step: 5,
        };
        assert!(s.apply_command(&cmd));
        assert!(s.rows()[1].steps[5]);
        assert!(!s.rows()[0].steps[5]);
        assert!(s.apply_command(&cmd));
        assert!(!s.rows()[1].steps[5]);
    }

    #[test]
    fn apply_command_matches_the_command_from_toggle() {
        let mut local = state();
        let mut mirrored = state();
        let cmd = local.toggle(1, 7).expect("valid step");
        assert!(mirrored.apply_command(&cmd));
        assert_eq!(local, mirrored);
    }

    #[test]
    fn apply_command_ignores_unknown_tracks_and_steps() {
        let mut s = state();
        let before = s.clone();
        let unknown_track = Command::ToggleStep {
            track: TrackId(1),
            step: 0,
        };
        let step_past_the_end = Command::ToggleStep {
            track: TrackId(7),
            step: 16,
        };
        assert!(!s.apply_command(&unknown_track));
        assert!(!s.apply_command(&step_past_the_end));
        assert!(!s.apply_command(&Command::ToggleStep {
            track: TrackId(7),
            step: u16::MAX
        }));
        assert_eq!(s, before);
    }

    #[test]
    fn apply_command_ignores_commands_that_are_not_for_the_grid() {
        let mut s = state();
        let before = s.clone();
        assert!(!s.apply_command(&Command::Play));
        assert!(!s.apply_command(&Command::Stop));
        assert!(!s.apply_command(&Command::SetTempo { bpm: 90.0 }));
        assert_eq!(s, before);
    }
}
