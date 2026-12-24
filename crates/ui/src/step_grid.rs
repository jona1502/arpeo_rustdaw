//! Step Grid: Zeilen pro Spur, ein Schalter pro Step und ein laufender Playhead.
//!
//! Jede Zeile sieht aus wie ein Channel im Entwurf `docs/design/beatidee1.2.png`: Farbe, Name,
//! M und S, Sample, Lautstärke, Pan und die Step Pads in Vierergruppen.

use std::time::Instant;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, EventEmitter, FocusHandle, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Point,
    Render, Styled, Window, anchored, deferred, div, px,
};
use rustdaw_model::TrackId;
use rustdaw_protocol::{Command, Event};

use crate::beat::editor::Placeholder;
use crate::beat::pads::{PAD_H, PAD_W, STEPS_PER_BEAT, pad_x, pads_width};
use crate::design::{FONT_LABEL, FONT_SMALL, TRACK_BUTTON};
use crate::pages::beat::{placeholder_button, placeholder_field, placeholder_tip, row_color};
use crate::theme::{Color, Theme};
use crate::widgets::floating::Floating;
use crate::widgets::slider::Scale;

/// Breite der Spalte mit dem Spurnamen in Pixeln.
pub const NAME_WIDTH: f32 = 110.0;
/// Abstand zwischen den Zeilen in Pixeln. Lage und Größe der Pads stehen in
/// [`crate::beat::pads`].
pub const CELL_GAP: f32 = 10.0;
/// Kantenlänge des Farbfelds einer Zeile.
pub const SWATCH_W: f32 = 12.0;
/// Breite des Sample Felds einer Zeile.
pub const SAMPLE_W: f32 = 150.0;
/// Breite der Lautstärke Spalte einer Zeile.
pub const VOLUME_W: f32 = 110.0;
/// Breite der Bahn des Lautstärke Reglers.
pub const VOLUME_TRACK_W: f32 = 48.0;
/// Breite der Pan Spalte einer Zeile.
pub const PAN_W: f32 = 40.0;
/// Abstand zwischen den Spalten einer Zeile.
pub const COLUMN_GAP: f32 = 8.0;
/// Abstand zwischen den Spalten und den Pads.
pub const PADS_GAP_L: f32 = 16.0;
/// Breite des Zeilenmenüs in Pixeln.
pub const MENU_WIDTH: f32 = 180.0;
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
#[derive(Clone, Debug, PartialEq)]
pub struct StepGridState {
    rows: Vec<TrackRow>,
    playhead: Option<u16>,
    /// Zelle des Tastaturcursors als (Zeile, Step).
    cursor: (usize, usize),
    /// Der laufende Zeichenzug mit der Maus, `None` ohne gedrückte Taste.
    paint: Option<Paint>,
}

impl StepGridState {
    /// Erzeugt den Zustand aus den Startdaten, ohne Playhead.
    pub fn new(rows: Vec<TrackRow>) -> Self {
        Self {
            rows,
            playhead: None,
            cursor: (0, 0),
            paint: None,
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
            // Das Raster zeigt das Testmuster der Engine, die Songposition betrifft es nicht.
            Event::Transport { .. } | Event::Level { .. } | Event::Position { .. } => {}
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

/// Ein Zeichenzug mit der Maus: der Wert, den er setzt, und die Befehle bis jetzt.
#[derive(Clone, Debug, PartialEq)]
struct Paint {
    row: usize,
    value: bool,
    cmds: Vec<Command>,
}

/// Eine Mustereinwirkung auf eine ganze Zeile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternOp {
    /// Alle Steps ausschalten.
    Clear,
    /// Nur jeder n-te Step (ab Step 1) ist an, alle anderen aus.
    Every(usize),
    /// Jeden Step umkehren.
    Invert,
    /// Das Muster um n Steps nach rechts drehen, negativ nach links.
    Rotate(isize),
}

/// Die Einträge des Zeilenmenüs in Anzeigereihenfolge.
pub const ROW_MENU: &[PatternOp] = &[
    PatternOp::Clear,
    PatternOp::Every(2),
    PatternOp::Every(4),
    PatternOp::Invert,
    PatternOp::Rotate(-1),
    PatternOp::Rotate(1),
];

/// Dauer, in der ein ausgelöster Step aufleuchtet.
pub const PULSE_MS: u128 = 150;

impl PatternOp {
    /// Beschriftung im Menü und im Verlauf.
    pub fn label(self) -> String {
        match self {
            PatternOp::Clear => "Leeren".to_owned(),
            PatternOp::Every(n) => format!("Jeder {n}. Step"),
            PatternOp::Invert => "Umkehren".to_owned(),
            PatternOp::Rotate(n) if n < 0 => "Verschieben \u{2190}".to_owned(),
            PatternOp::Rotate(_) => "Verschieben \u{2192}".to_owned(),
        }
    }
}

/// Ergebnis von `op` auf `steps`, gleiche Länge wie die Eingabe.
pub fn apply_op(steps: &[bool], op: PatternOp) -> Vec<bool> {
    let len = steps.len();
    match op {
        PatternOp::Clear => vec![false; len],
        // Ein Abstand von 0 ergibt kein Muster, dann bleibt alles wie es ist.
        PatternOp::Every(0) => steps.to_vec(),
        PatternOp::Every(n) => (0..len).map(|i| i % n == 0).collect(),
        PatternOp::Invert => steps.iter().map(|on| !on).collect(),
        PatternOp::Rotate(n) => {
            let mut out = vec![false; len];
            if len == 0 {
                return out;
            }
            // Der Rest ist kleiner als len, passt also in isize und zurück.
            let shift = n.rem_euclid(len as isize) as usize;
            for (i, &on) in steps.iter().enumerate() {
                out[(i + shift) % len] = on;
            }
            out
        }
    }
}

/// Die kleinste Liste an Umschaltbefehlen, die `old` in `new` überführt.
pub fn diff_steps(track: TrackId, old: &[bool], new: &[bool]) -> Vec<Command> {
    old.iter()
        .zip(new)
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .filter_map(|(i, _)| {
            Some(Command::ToggleStep {
                track,
                step: u16::try_from(i).ok()?,
            })
        })
        .collect()
}

/// Stärke des Aufleuchtens eines Steps in Prozent, `elapsed` nach dem Auslösen.
pub fn pulse_percent(elapsed: std::time::Duration) -> u8 {
    let ms = elapsed.as_millis();
    if ms >= PULSE_MS {
        return 0;
    }
    // ms < PULSE_MS, der Wert liegt zwischen 1 und 100.
    (100 - ms * 100 / PULSE_MS) as u8
}

/// Füllfarbe einer Zelle: Steps in `accent`, leere Zellen wechseln je Taktschlag die Tönung,
/// die Spalte des Playheads ist heller und ein eben ausgelöster Step leuchtet mit `pulse`
/// Prozent auf.
pub fn cell_fill(t: &Theme, on: bool, step: usize, playing: bool, pulse: u8) -> Color {
    if on {
        if playing {
            t.accent
                .mix(Color::hex(0xFF_FF_FF), pulse.min(100) / 10 * 4)
        } else {
            t.accent
        }
    } else {
        let beat = if (step / BEAT_STEPS).is_multiple_of(2) {
            t.surface.mix(t.text, 7)
        } else {
            t.surface
        };
        if playing {
            beat.mix(t.accent, 30)
        } else {
            beat
        }
    }
}

/// Eine Änderung des Grids, die als ein Undo Schritt gilt.
#[derive(Clone, Debug, PartialEq)]
pub struct GridEdit {
    /// Die Umschaltbefehle in der Reihenfolge, in der sie galten.
    pub cmds: Vec<Command>,
    /// Beschreibung für den Verlauf, auf Deutsch.
    pub label: String,
}

impl StepGridState {
    /// Beginnt einen Zeichenzug. Der Wert ist das Gegenteil der Zelle, die Zelle wird sofort
    /// geändert. Liefert den Befehl für die Engine, `None` außerhalb des Bereichs.
    pub fn begin_paint(&mut self, row: usize, step: usize) -> Option<Command> {
        let cmd = self.toggle(row, step)?;
        self.cursor = (row, step);
        self.paint = Some(Paint {
            row,
            value: self.rows[row].steps[step],
            cmds: vec![cmd],
        });
        Some(cmd)
    }

    /// Zieht den Zeichenzug über eine Zelle. Nur die Zeile des Beginns zählt, Zellen mit dem
    /// Wert bleiben unberührt.
    pub fn paint_over(&mut self, row: usize, step: usize) -> Option<Command> {
        let paint = self.paint.as_ref()?;
        if paint.row != row || self.rows.get(row)?.steps.get(step) == Some(&paint.value) {
            return None;
        }
        let cmd = self.toggle(row, step)?;
        self.cursor = (row, step);
        self.paint.as_mut()?.cmds.push(cmd);
        Some(cmd)
    }

    /// Beendet den Zeichenzug und liefert ihn als einen Edit, `None` ohne Änderung.
    pub fn end_paint(&mut self) -> Option<GridEdit> {
        let paint = self.paint.take()?;
        let name = &self.rows[paint.row].name;
        let n = paint.cmds.len();
        let label = match (paint.value, n) {
            (true, 1) => format!("{name}: Step gesetzt"),
            (false, 1) => format!("{name}: Step gelöscht"),
            (true, n) => format!("{name}: {n} Steps gesetzt"),
            (false, n) => format!("{name}: {n} Steps gelöscht"),
        };
        Some(GridEdit {
            cmds: paint.cmds,
            label,
        })
    }

    /// Ob gerade ein Zeichenzug läuft.
    pub fn is_painting(&self) -> bool {
        self.paint.is_some()
    }

    /// Wendet `op` auf die Zeile an und liefert die Änderung als einen Edit.
    pub fn run_op(&mut self, row: usize, op: PatternOp) -> Option<GridEdit> {
        let r = self.rows.get_mut(row)?;
        let new = apply_op(&r.steps, op);
        let cmds = diff_steps(r.id, &r.steps, &new);
        if cmds.is_empty() {
            return None;
        }
        r.steps = new;
        Some(GridEdit {
            cmds,
            label: format!("{}: {}", r.name, op.label()),
        })
    }

    /// Die Zelle des Tastaturcursors als (Zeile, Step).
    pub fn cursor(&self) -> (usize, usize) {
        self.cursor
    }

    /// Bewegt den Cursor um Zeilen und Steps, geklemmt auf das Grid.
    pub fn move_cursor(&mut self, d_row: isize, d_step: isize) {
        let (row, step) = self.cursor;
        let row = row.saturating_add_signed(d_row);
        let row = row.min(self.rows.len().saturating_sub(1));
        let len = self.rows.get(row).map_or(0, |r| r.steps.len());
        let step = step
            .saturating_add_signed(d_step)
            .min(len.saturating_sub(1));
        self.cursor = (row, step);
    }

    /// Setzt die Cursor Zeile (ab 0), falls es sie gibt. Die Spalte bleibt, soweit die
    /// Zeile sie hat.
    pub fn select_row(&mut self, row: usize) {
        if row < self.rows.len() {
            let len = self.rows[row].steps.len();
            self.cursor = (row, self.cursor.1.min(len.saturating_sub(1)));
        }
    }

    /// Setzt den Cursor auf eine Zelle, falls es sie gibt.
    pub fn set_cursor(&mut self, row: usize, step: usize) {
        if self.rows.get(row).is_some_and(|r| step < r.steps.len()) {
            self.cursor = (row, step);
        }
    }

    /// Schaltet den Step unter dem Cursor um.
    pub fn toggle_cursor(&mut self) -> Option<GridEdit> {
        let (row, step) = self.cursor;
        let cmd = self.toggle(row, step)?;
        let on = self.rows[row].steps[step];
        let name = &self.rows[row].name;
        Some(GridEdit {
            cmds: vec![cmd],
            label: format!("{name}: Step {}", if on { "gesetzt" } else { "gelöscht" }),
        })
    }
}

/// Mehrere Step Umschaltungen als ein Undo Schritt. Umschalten ist selbst die Umkehrung, das
/// Zurücknehmen schickt dieselben Befehle in umgekehrter Reihenfolge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToggleStepsEdit {
    /// Spur und Step jeder Umschaltung.
    pub toggles: Vec<(TrackId, u16)>,
    /// Beschreibung für den Verlauf.
    pub label: String,
}

impl ToggleStepsEdit {
    /// Der Edit zu den Befehlen, andere Befehle als `ToggleStep` zählen nicht.
    pub fn from_commands(cmds: &[Command], label: String) -> Self {
        let toggles = cmds
            .iter()
            .filter_map(|c| match *c {
                Command::ToggleStep { track, step } => Some((track, step)),
                _ => None,
            })
            .collect();
        Self { toggles, label }
    }
}

impl crate::history::Edit for ToggleStepsEdit {
    fn apply(&self, out: &mut crate::history::Commands) {
        out.extend(
            self.toggles
                .iter()
                .map(|&(track, step)| Command::ToggleStep { track, step }),
        );
    }

    fn revert(&self, out: &mut crate::history::Commands) {
        out.extend(
            self.toggles
                .iter()
                .rev()
                .map(|&(track, step)| Command::ToggleStep { track, step }),
        );
    }

    fn label(&self) -> String {
        self.label.clone()
    }
}

/// Was das Grid nach außen meldet. Wer das Grid besitzt, abonniert es mit `cx.subscribe`.
#[derive(Clone, Debug, PartialEq)]
pub enum GridEvent {
    /// Ein Befehl für die Engine, der sofort klingen soll und nicht aufgezeichnet wird (ein
    /// Schritt eines Zeichenzugs).
    Live(Command),
    /// Eine Änderung, deren Befehle schon gesendet sind und die nur noch in den Verlauf kommt.
    Record(GridEdit),
    /// Eine Änderung, die gesendet und aufgezeichnet werden muss.
    Apply(GridEdit),
}

/// Gpui Ansicht des Step Grids.
///
/// Drücken auf eine Zelle beginnt einen Zeichenzug: Ziehen über die Zeile setzt oder löscht
/// Steps, Loslassen schließt ihn als ein Undo Schritt ab. Rechtsklick auf den Spurnamen öffnet
/// das Zeilenmenü, mit Fokus bewegen die Pfeiltasten den Cursor.
pub struct StepGrid {
    state: StepGridState,
    theme: Theme,
    focus: FocusHandle,
    /// Offenes Zeilenmenü: Zeile und Ort des Klicks.
    menu: Option<(usize, Point<Pixels>)>,
    /// Zeitpunkt, an dem der Playhead zuletzt einen Step erreicht hat.
    fired: Option<Instant>,
}

impl StepGrid {
    /// Erzeugt die Ansicht mit dem dunklen Theme.
    pub fn new(rows: Vec<TrackRow>, cx: &mut Context<Self>) -> Self {
        Self {
            state: StepGridState::new(rows),
            theme: Theme::dark(),
            focus: cx.focus_handle(),
            menu: None,
            fired: None,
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
            if self.state.playhead().is_some() {
                self.fired = Some(Instant::now());
            }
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

    /// Der Fokus des Grids, damit die Shell ihn setzen kann.
    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// Schließt einen laufenden Zeichenzug ab und meldet ihn als einen Schritt.
    fn finish_paint(&mut self, cx: &mut Context<Self>) {
        if let Some(edit) = self.state.end_paint() {
            cx.emit(GridEvent::Record(edit));
        }
        cx.notify();
    }

    /// Wendet eine Mustereinwirkung auf eine Zeile an und meldet sie.
    fn run_op(&mut self, row: usize, op: PatternOp, cx: &mut Context<Self>) {
        self.menu = None;
        if let Some(edit) = self.state.run_op(row, op) {
            cx.emit(GridEvent::Apply(edit));
        }
        cx.notify();
    }

    /// Tasten bei Fokus: Pfeile bewegen den Cursor, Eingabe und X schalten um, 1 bis 9 wählen
    /// die Zeile. Die Leertaste bleibt beim Abspielen.
    fn on_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        let m = &k.modifiers;
        if m.control || m.alt || m.platform {
            return;
        }
        match k.key.as_str() {
            "escape" if self.menu.take().is_some() => {}
            "left" => self.state.move_cursor(0, -1),
            "right" => self.state.move_cursor(0, 1),
            "up" => self.state.move_cursor(-1, 0),
            "down" => self.state.move_cursor(1, 0),
            "enter" | "x" => {
                if let Some(edit) = self.state.toggle_cursor() {
                    cx.emit(GridEvent::Apply(edit));
                }
            }
            key => {
                let Some(digit) = key.parse::<usize>().ok().filter(|d| (1..=9).contains(d)) else {
                    return;
                };
                self.state.select_row(digit - 1);
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Das Zeilenmenü als Overlay, `None` ohne offenes Menü.
    fn menu_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (row, at) = self.menu?;
        let t = self.theme;
        let mut list = div()
            .id("grid-menu")
            .w(px(MENU_WIDTH))
            .py_1()
            .occlude()
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .bg(Hsla::from(t.panel))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.menu = None;
                cx.notify();
            }));
        for (ix, &op) in ROW_MENU.iter().enumerate() {
            list = list.child(
                div()
                    .id(("grid-menu-item", ix))
                    .flex()
                    .items_center()
                    .h(px(26.0))
                    .px_3()
                    .cursor_pointer()
                    .text_sm()
                    .text_color(Hsla::from(t.text))
                    .hover(|s| s.bg(Hsla::from(t.control)))
                    .child(op.label())
                    // Beim Drücken, nicht beim Loslassen: das Menü schließt sich schon beim Drücken.
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| this.run_op(row, op, cx)),
                    ),
            );
        }
        Some(
            deferred(anchored().position(at).snap_to_window().child(list))
                .with_priority(2)
                .into_any_element(),
        )
    }
}

impl EventEmitter<GridEvent> for StepGrid {}

impl Render for StepGrid {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let playhead = self.state.playhead().map(usize::from);
        let pulse = self.fired.map_or(0, |at| pulse_percent(at.elapsed()));
        if pulse > 0 && playhead.is_some() {
            window.request_animation_frame();
        }
        let focused = self.focus.is_focused(window);
        let cursor = self.state.cursor();
        let len = self
            .state
            .rows()
            .iter()
            .map(|r| r.steps.len())
            .max()
            .unwrap_or(0);
        let pads_w = pads_width(len, STEPS_PER_BEAT);
        let left_w = channel_columns_width();
        // Kopfzeile mit den Nummern der Steps über den Pads.
        let mut numbers = div().relative().w(px(pads_w)).h(px(18.0)).flex_none();
        for step in 0..len {
            numbers = numbers.child(
                div()
                    .absolute()
                    .left(px(pad_x(step, STEPS_PER_BEAT)))
                    .w(px(PAD_W))
                    .flex()
                    .justify_center()
                    .text_size(px(FONT_SMALL))
                    .text_color(Hsla::from(if playhead == Some(step) {
                        t.text
                    } else {
                        t.text_muted
                    }))
                    .child(format!("{}", step + 1)),
            );
        }
        let mut grid = div().flex().flex_col().gap(px(CELL_GAP)).child(
            div()
                .flex()
                .flex_row()
                .gap(px(PADS_GAP_L))
                .child(div().w(px(left_w)).flex_none())
                .child(numbers),
        );
        for (row_ix, row) in self.state.rows().iter().enumerate() {
            let mut cells = div().relative().w(px(pads_w)).h(px(PAD_H)).flex_none();
            for (step_ix, &on) in row.steps.iter().enumerate() {
                let playing = playhead == Some(step_ix);
                let is_cursor = focused && cursor == (row_ix, step_ix);
                let border = if is_cursor {
                    t.text
                } else if playing {
                    t.playhead
                } else {
                    t.border
                };
                let fill = cell_fill(&t, on, step_ix, playing, pulse);
                cells = cells.child(
                    div()
                        .absolute()
                        .left(px(pad_x(step_ix, STEPS_PER_BEAT)))
                        .top_0()
                        .w(px(PAD_W))
                        .h(px(PAD_H))
                        .rounded(px(3.0))
                        .border_1()
                        .when(is_cursor, |c| c.border_2())
                        .border_color(Hsla::from(border))
                        .bg(Hsla::from(fill))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                window.focus(&this.focus, cx);
                                this.menu = None;
                                if let Some(cmd) = this.state.begin_paint(row_ix, step_ix) {
                                    cx.emit(GridEvent::Live(cmd));
                                    cx.notify();
                                }
                            }),
                        )
                        .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                            if !this.state.is_painting() {
                                return;
                            }
                            if event.pressed_button != Some(MouseButton::Left) {
                                // Die Taste wurde außerhalb losgelassen.
                                this.finish_paint(cx);
                            } else if let Some(cmd) = this.state.paint_over(row_ix, step_ix) {
                                cx.emit(GridEvent::Live(cmd));
                                cx.notify();
                            }
                        })),
                );
            }
            grid = grid.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(PADS_GAP_L))
                    .child(self.channel_columns(row_ix, &row.name, cursor.0 == row_ix, cx))
                    .child(cells),
            );
        }
        div()
            .id("step-grid")
            .key_context("StepGrid")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event, _, cx| this.on_key(event, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_paint(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_paint(cx)),
            )
            .child(grid.p_3().bg(Hsla::from(t.background)))
            .children(self.menu_view(cx))
    }
}

/// Breite der Spalten links der Pads: Farbe, Name, M, S, Sample, Lautstärke und Pan.
fn channel_columns_width() -> f32 {
    SWATCH_W + NAME_WIDTH + 2.0 * TRACK_BUTTON + SAMPLE_W + VOLUME_W + PAN_W + 6.0 * COLUMN_GAP
}

impl StepGrid {
    /// Die Spalten einer Zeile links der Pads. Name mit Rechtsklick für das Zeilenmenü, M, S,
    /// Sample, Lautstärke und Pan sind Platzhalter, bis Channels im Modell stehen (ADR 0016).
    fn channel_columns(
        &self,
        row_ix: usize,
        name: &str,
        current: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        let color = row_color(&t, row_ix);
        // Lage des Griffs bei 0 dB auf der Kennlinie des Faders.
        let knob = Scale::Level.to_frac(0.0) * VOLUME_TRACK_W;
        div()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(px(COLUMN_GAP))
            .w(px(channel_columns_width()))
            .child(
                div()
                    .flex_none()
                    .size(px(SWATCH_W))
                    .rounded(px(3.0))
                    .bg(Hsla::from(color)),
            )
            .child(
                div()
                    .w(px(NAME_WIDTH))
                    .flex_none()
                    .overflow_hidden()
                    .text_size(px(FONT_LABEL))
                    .text_color(Hsla::from(if current { t.text } else { t.text_muted }))
                    .child(name.to_owned())
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            window.focus(&this.focus, cx);
                            this.state.select_row(row_ix);
                            this.menu = Some((row_ix, event.position));
                            cx.notify();
                        }),
                    ),
            )
            .child(placeholder_button(
                ("grid-m", row_ix),
                Placeholder::ChannelMuteSolo,
                "M",
                &t,
            ))
            .child(placeholder_button(
                ("grid-s", row_ix),
                Placeholder::ChannelMuteSolo,
                "S",
                &t,
            ))
            .child(
                placeholder_field(
                    ("grid-sample", row_ix),
                    Placeholder::SampleChoice,
                    name.to_owned(),
                    true,
                    &t,
                )
                .w(px(SAMPLE_W)),
            )
            .child(
                div()
                    .id(("grid-volume", row_ix))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .w(px(VOLUME_W))
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .w(px(VOLUME_TRACK_W))
                            .h(px(3.0))
                            .rounded(px(1.5))
                            .bg(Hsla::from(t.border))
                            .child(
                                div()
                                    .absolute()
                                    .left(px(knob - 4.0))
                                    .top(px(-2.5))
                                    .size(px(8.0))
                                    .rounded(px(4.0))
                                    .bg(Hsla::from(t.text_dim)),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(FONT_SMALL))
                            .text_color(Hsla::from(t.text_dim))
                            .child("0.0 dB"),
                    )
                    .hint(placeholder_tip(Placeholder::ChannelVolume, t)),
            )
            .child(
                div()
                    .id(("grid-pan", row_ix))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .w(px(PAN_W))
                    .child(
                        div()
                            .size(px(12.0))
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(Hsla::from(t.text_dim)),
                    )
                    .child(
                        div()
                            .text_size(px(FONT_SMALL))
                            .text_color(Hsla::from(t.text_dim))
                            .child("C"),
                    )
                    .hint(placeholder_tip(Placeholder::ChannelPan, t)),
            )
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

    fn on_steps(s: &StepGridState, row: usize) -> Vec<usize> {
        s.rows()[row]
            .steps
            .iter()
            .enumerate()
            .filter_map(|(i, &on)| on.then_some(i))
            .collect()
    }

    fn toggle(track: u32, step: u16) -> Command {
        Command::ToggleStep {
            track: TrackId(track),
            step,
        }
    }

    #[test]
    fn paint_on_an_off_step_turns_on_every_step_dragged_over() {
        let mut s = state();
        assert_eq!(s.begin_paint(0, 2), Some(toggle(7, 2)));
        assert_eq!(s.paint_over(0, 3), Some(toggle(7, 3)));
        assert_eq!(s.paint_over(0, 4), Some(toggle(7, 4)));
        assert_eq!(on_steps(&s, 0), [2, 3, 4]);
        assert!(s.is_painting());
    }

    #[test]
    fn paint_on_an_on_step_turns_off_and_leaves_off_steps_alone() {
        let mut s = state();
        s.toggle(0, 1);
        s.toggle(0, 2);
        assert_eq!(s.begin_paint(0, 1), Some(toggle(7, 1)));
        // Step 3 ist schon aus, Step 2 geht aus.
        assert_eq!(s.paint_over(0, 3), None);
        assert_eq!(s.paint_over(0, 2), Some(toggle(7, 2)));
        assert!(on_steps(&s, 0).is_empty());
    }

    #[test]
    fn paint_ignores_other_rows_and_out_of_range_cells() {
        let mut s = state();
        s.begin_paint(0, 0);
        assert_eq!(s.paint_over(1, 1), None);
        assert_eq!(s.paint_over(0, 16), None);
        assert_eq!(s.paint_over(5, 0), None);
        assert_eq!(on_steps(&s, 0), [0]);
        assert!(on_steps(&s, 1).is_empty());
    }

    #[test]
    fn paint_over_without_a_drag_does_nothing() {
        let mut s = state();
        assert_eq!(s.paint_over(0, 0), None);
        assert!(!s.is_painting());
        assert_eq!(s.end_paint(), None);
    }

    #[test]
    fn end_paint_returns_one_edit_with_all_toggles() {
        let mut s = state();
        s.begin_paint(1, 4);
        s.paint_over(1, 5);
        s.paint_over(1, 5);
        s.paint_over(1, 6);
        let edit = s.end_paint().expect("edit");
        assert_eq!(edit.cmds, [toggle(9, 4), toggle(9, 5), toggle(9, 6)]);
        assert!(!edit.label.is_empty());
        assert!(!s.is_painting());
        assert_eq!(s.end_paint(), None);
    }

    #[test]
    fn begin_paint_out_of_range_starts_no_drag() {
        let mut s = state();
        assert_eq!(s.begin_paint(2, 0), None);
        assert_eq!(s.begin_paint(0, 16), None);
        assert!(!s.is_painting());
    }

    #[test]
    fn undoing_a_paint_drag_restores_the_pattern_in_one_step() {
        use crate::history::History;
        let mut s = state();
        let before = s.clone();
        s.begin_paint(0, 0);
        s.paint_over(0, 1);
        s.paint_over(0, 2);
        let edit = s.end_paint().expect("edit");
        let mut h = History::new();
        h.push(ToggleStepsEdit::from_commands(&edit.cmds, edit.label));
        assert_eq!(h.undo_len(), 1);
        for cmd in h.undo().expect("undo") {
            s.apply_command(&cmd);
        }
        assert_eq!(s.rows(), before.rows());
        for cmd in h.redo().expect("redo") {
            s.apply_command(&cmd);
        }
        assert_eq!(on_steps(&s, 0), [0, 1, 2]);
    }

    #[test]
    fn toggle_steps_edit_reverts_in_reverse_order() {
        use crate::history::Edit;
        let edit = ToggleStepsEdit::from_commands(&[toggle(1, 0), toggle(1, 3)], "x".into());
        let (mut a, mut r) = (Vec::new(), Vec::new());
        edit.apply(&mut a);
        edit.revert(&mut r);
        assert_eq!(a, [toggle(1, 0), toggle(1, 3)]);
        assert_eq!(r, [toggle(1, 3), toggle(1, 0)]);
        assert_eq!(edit.label(), "x");
    }

    #[test]
    fn toggle_steps_edit_skips_other_commands() {
        let edit = ToggleStepsEdit::from_commands(&[Command::Play, toggle(1, 2)], "x".into());
        assert_eq!(edit.toggles, [(TrackId(1), 2)]);
    }

    fn bits(s: &str) -> Vec<bool> {
        s.chars().map(|c| c == 'x').collect()
    }

    #[test]
    fn clear_turns_everything_off() {
        assert_eq!(
            apply_op(&bits("x.x.x..x"), PatternOp::Clear),
            bits("........")
        );
    }

    #[test]
    fn every_n_sets_a_regular_pattern_and_replaces_the_rest() {
        let steps = bits("x.x.x..x........");
        assert_eq!(
            apply_op(&steps, PatternOp::Every(2)),
            bits("x.x.x.x.x.x.x.x.")
        );
        assert_eq!(
            apply_op(&steps, PatternOp::Every(4)),
            bits("x...x...x...x...")
        );
        assert_eq!(apply_op(&steps, PatternOp::Every(0)), steps);
    }

    #[test]
    fn invert_flips_every_step_and_twice_is_identity() {
        let steps = bits("x..x.x..");
        let once = apply_op(&steps, PatternOp::Invert);
        assert_eq!(once, bits(".xx.x.xx"));
        assert_eq!(apply_op(&once, PatternOp::Invert), steps);
    }

    #[test]
    fn rotate_wraps_in_both_directions() {
        let steps = bits("x..x....");
        assert_eq!(apply_op(&steps, PatternOp::Rotate(1)), bits(".x..x..."));
        assert_eq!(apply_op(&steps, PatternOp::Rotate(-1)), bits("..x....x"));
        assert_eq!(apply_op(&steps, PatternOp::Rotate(8)), steps);
        assert_eq!(
            apply_op(&steps, PatternOp::Rotate(-9)),
            apply_op(&steps, PatternOp::Rotate(-1))
        );
        assert_eq!(apply_op(&[], PatternOp::Rotate(3)), Vec::<bool>::new());
    }

    #[test]
    fn diff_lists_only_the_changed_steps() {
        let old = bits("x.x.");
        let new = bits("xx..");
        assert_eq!(
            diff_steps(TrackId(3), &old, &new),
            [toggle(3, 1), toggle(3, 2)]
        );
        assert!(diff_steps(TrackId(3), &old, &old).is_empty());
    }

    #[test]
    fn run_op_changes_the_row_and_returns_the_minimal_edit() {
        let mut s = state();
        s.toggle(1, 0);
        s.toggle(1, 4);
        let edit = s.run_op(1, PatternOp::Every(4)).expect("edit");
        // Step 0 und 4 stehen schon, es kommen nur 8 und 12 dazu.
        assert_eq!(edit.cmds, [toggle(9, 8), toggle(9, 12)]);
        assert_eq!(on_steps(&s, 1), [0, 4, 8, 12]);
        assert!(edit.label.contains("snare"));
        assert!(edit.label.contains("Jeder 4. Step"));
    }

    #[test]
    fn run_op_without_change_or_row_returns_none() {
        let mut s = state();
        assert_eq!(s.run_op(0, PatternOp::Clear), None);
        assert_eq!(s.run_op(5, PatternOp::Invert), None);
    }

    #[test]
    fn run_op_edit_undoes_through_apply_command() {
        let mut s = state();
        s.toggle(0, 3);
        let before = s.clone();
        let edit = s.run_op(0, PatternOp::Rotate(2)).expect("edit");
        assert_ne!(s, before);
        for cmd in edit.cmds.iter().rev() {
            s.apply_command(cmd);
        }
        assert_eq!(s, before);
    }

    #[test]
    fn pattern_op_labels_are_german() {
        assert_eq!(PatternOp::Clear.label(), "Leeren");
        assert_eq!(PatternOp::Every(2).label(), "Jeder 2. Step");
        assert_eq!(PatternOp::Every(4).label(), "Jeder 4. Step");
        assert_eq!(PatternOp::Invert.label(), "Umkehren");
        assert_eq!(PatternOp::Rotate(-1).label(), "Verschieben \u{2190}");
        assert_eq!(PatternOp::Rotate(1).label(), "Verschieben \u{2192}");
    }

    #[test]
    fn row_menu_lists_the_operations_in_order() {
        assert_eq!(
            ROW_MENU,
            [
                PatternOp::Clear,
                PatternOp::Every(2),
                PatternOp::Every(4),
                PatternOp::Invert,
                PatternOp::Rotate(-1),
                PatternOp::Rotate(1),
            ]
        );
    }

    #[test]
    fn cursor_starts_at_the_origin_and_is_clamped() {
        let mut s = state();
        assert_eq!(s.cursor(), (0, 0));
        s.move_cursor(-1, -1);
        assert_eq!(s.cursor(), (0, 0));
        s.move_cursor(5, 40);
        assert_eq!(s.cursor(), (1, 15));
        s.move_cursor(-1, -3);
        assert_eq!(s.cursor(), (0, 12));
    }

    #[test]
    fn select_row_and_set_cursor_ignore_missing_cells() {
        let mut s = state();
        s.select_row(1);
        assert_eq!(s.cursor(), (1, 0));
        s.select_row(2);
        assert_eq!(s.cursor(), (1, 0));
        s.set_cursor(0, 9);
        assert_eq!(s.cursor(), (0, 9));
        s.set_cursor(0, 16);
        assert_eq!(s.cursor(), (0, 9));
    }

    #[test]
    fn select_row_keeps_the_step_column() {
        let mut s = state();
        s.set_cursor(0, 6);
        s.select_row(1);
        assert_eq!(s.cursor(), (1, 6));
    }

    #[test]
    fn toggle_cursor_flips_the_cell_under_the_cursor() {
        let mut s = state();
        s.set_cursor(1, 5);
        let edit = s.toggle_cursor().expect("edit");
        assert_eq!(edit.cmds, [toggle(9, 5)]);
        assert!(s.rows()[1].steps[5]);
        s.toggle_cursor();
        assert!(!s.rows()[1].steps[5]);
    }

    #[test]
    fn pulse_is_full_at_the_hit_and_fades_to_zero() {
        use std::time::Duration;
        assert_eq!(pulse_percent(Duration::ZERO), 100);
        let mid = pulse_percent(Duration::from_millis(60));
        assert!(mid > 0 && mid < 100, "{mid}");
        assert_eq!(pulse_percent(Duration::from_millis(500)), 0);
    }

    #[test]
    fn an_idle_step_is_drawn_in_the_accent() {
        let t = Theme::dark();
        assert_eq!(cell_fill(&t, true, 3, false, 0), t.accent);
        assert_eq!(cell_fill(&t, true, 9, false, 0), t.accent);
    }

    #[test]
    fn a_firing_step_is_lighter_the_stronger_the_pulse() {
        let t = Theme::dark();
        let lum = |c: Color| u32::from(c.r) + u32::from(c.g) + u32::from(c.b);
        let strong = cell_fill(&t, true, 4, true, 100);
        let weak = cell_fill(&t, true, 4, true, 30);
        let none = cell_fill(&t, true, 4, true, 0);
        assert_eq!(none, t.accent);
        assert!(lum(strong) > lum(weak) && lum(weak) > lum(none));
    }

    #[test]
    fn empty_cells_alternate_the_tint_per_beat() {
        let t = Theme::dark();
        let first = cell_fill(&t, false, 0, false, 0);
        assert_eq!(first, cell_fill(&t, false, 3, false, 0));
        let second = cell_fill(&t, false, 4, false, 0);
        assert_eq!(second, cell_fill(&t, false, 7, false, 0));
        assert_ne!(first, second);
        assert_eq!(first, cell_fill(&t, false, 8, false, 0));
    }

    #[test]
    fn the_playing_column_stands_out_on_empty_cells_too() {
        let t = Theme::dark();
        for step in [0, 4] {
            assert_ne!(
                cell_fill(&t, false, step, true, 0),
                cell_fill(&t, false, step, false, 0)
            );
        }
    }
}
