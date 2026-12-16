//! Fensterrahmen mit Leiste, Seitenleiste, Hauptbereich und Statusleiste.

use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder;
use gpui::{
    AppContext, Context, Entity, FocusHandle, Hsla, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Render, Styled, Subscription,
    Task, Window, actions, div, px,
};

use crate::dock::{self, DockDrag, DockLayout, DockSide};
use crate::layout::{STATUS_BAR_HEIGHT, TOP_BAR_HEIGHT};
use crate::link::EngineLink;
use crate::meter::{self, MeterState};
use crate::step_grid::{StepGrid, TrackRow};
use crate::theme::Theme;
use crate::transport::{self, TogglePlay, TransportState};
use rustdaw_protocol::{Command, Event};

actions!(
    shell,
    [
        /// Blendet die linke Seitenleiste ein oder aus.
        ToggleLeftDock,
        /// Blendet den unteren Bereich ein oder aus.
        ToggleBottomDock,
    ]
);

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
    /// Gelesene Ereignisse, die die Shell noch an andere Ansichten weitergeben muss.
    events: Vec<Event>,
}

impl ShellState {
    /// Zustand mit Stille und gestopptem Transport über der gegebenen Verbindung.
    pub fn new(link: Box<dyn EngineLink>) -> Self {
        Self {
            link,
            transport: TransportState::default(),
            meter: MeterState::new(),
            events: Vec::new(),
        }
    }

    /// Schickt Play oder Stop, je nach bestätigtem Zustand, und holt die Antwort sofort ab.
    pub fn toggle_play(&mut self) {
        let cmd = self.transport.toggle();
        self.send(cmd);
    }

    /// Schickt einen fertigen Befehl, etwa vom Step Grid, und holt die Antwort sofort ab.
    pub fn send_command(&mut self, cmd: Command) {
        self.send(cmd);
    }

    /// Übergibt die seit dem letzten Aufruf gelesenen Ereignisse, damit die Shell sie an
    /// weitere Ansichten (Step Grid) weiterreicht.
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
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
            events,
        } = self;
        link.poll(&mut |event| {
            transport.apply(event);
            meter.apply(event);
            events.push(event);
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

/// Takt, in dem die Shell die Verbindung zur Engine abfragt, etwa 60 Mal pro Sekunde.
pub const POLL_INTERVAL: Duration = Duration::from_millis(16);

/// Wurzelansicht des Fensters: obere Leiste mit Transport und Pegel, Step Grid im Hauptbereich.
pub struct Shell {
    theme: Theme,
    state: ShellState,
    focus: FocusHandle,
    last_poll: Instant,
    docks: DockLayout,
    /// Laufendes Ziehen an einem Dock Griff.
    drag: Option<DockDrag>,
    grid: Entity<StepGrid>,
    /// Hält die Verbindung zum Step Grid am Leben: dessen Befehle laufen hier in den Link.
    _grid_commands: Subscription,
    /// Hält den Timer am Leben, mit der Shell endet auch er.
    _poller: Task<()>,
}

impl Shell {
    /// Erzeugt die Shell mit dem dunklen Theme über der gegebenen Verbindung und startet den
    /// Timer, der sie abfragt. `rows` sind die Spuren, die das Step Grid zeigt.
    pub fn new(link: Box<dyn EngineLink>, rows: Vec<TrackRow>, cx: &mut Context<Self>) -> Self {
        let grid = cx.new(|_| StepGrid::new(rows));
        let grid_commands = cx.subscribe(&grid, |shell, _grid, cmd: &Command, cx| {
            shell.state.send_command(*cmd);
            shell.forward_events(cx);
            cx.notify();
        });
        let poller = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL_INTERVAL).await;
                // Schlägt das fehl, ist die Shell weg und der Timer endet mit ihr.
                if this.update(cx, |shell, cx| shell.tick(cx)).is_err() {
                    break;
                }
            }
        });
        Self {
            theme: Theme::dark(),
            state: ShellState::new(link),
            focus: cx.focus_handle(),
            last_poll: Instant::now(),
            docks: DockLayout::default(),
            drag: None,
            grid,
            _grid_commands: grid_commands,
            _poller: poller,
        }
    }

    /// Der Fokus, an dem die Tastenkürzel (Leertaste) hängen.
    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// Ein Timer Takt: Engine abfragen und nur bei sichtbarer Änderung neu zeichnen.
    fn tick(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_poll).as_secs_f32();
        self.last_poll = now;
        let changed = self.state.poll(dt);
        self.forward_events(cx);
        if changed {
            cx.notify();
        }
    }

    /// Reicht alle gelesenen Ereignisse an das Step Grid weiter.
    fn forward_events(&mut self, cx: &mut Context<Self>) {
        let events = self.state.take_events();
        if events.is_empty() {
            return;
        }
        self.grid.update(cx, |grid, cx| {
            for event in &events {
                grid.apply_event(event, cx);
            }
        });
    }

    /// Blendet das Dock der Seite ein oder aus.
    pub(crate) fn toggle_dock(&mut self, side: DockSide, cx: &mut Context<Self>) {
        self.docks.toggle(side);
        cx.notify();
    }

    /// Fläche für Docks und Hauptbereich: das Fenster ohne obere Leiste und Statusleiste.
    fn dock_area(window: &Window) -> (f32, f32) {
        let size = window.viewport_size();
        (
            f32::from(size.width),
            f32::from(size.height) - TOP_BAR_HEIGHT - STATUS_BAR_HEIGHT,
        )
    }

    /// Maus gedrückt auf einem Griff: Doppelklick setzt die Größe zurück, sonst beginnt das Ziehen.
    fn handle_down(&mut self, side: DockSide, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if event.click_count >= 2 {
            self.docks.reset_size(side);
            self.drag = None;
        } else {
            let pos = (f32::from(event.position.x), f32::from(event.position.y));
            self.drag = Some(DockDrag::new(side, pos, self.docks));
        }
        cx.notify();
    }

    pub(crate) fn play(&mut self, cx: &mut Context<Self>) {
        self.state.play();
        self.forward_events(cx);
        cx.notify();
    }

    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        self.state.stop();
        self.forward_events(cx);
        cx.notify();
    }

    pub(crate) fn toggle_play(&mut self, cx: &mut Context<Self>) {
        self.state.toggle_play();
        self.forward_events(cx);
        cx.notify();
    }

    pub(crate) fn nudge_bpm(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.state.nudge_bpm(delta);
        self.forward_events(cx);
        cx.notify();
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let transport = transport::view(&self.state.transport, &t, cx);
        let meter = meter::view(&self.state.meter, &t);
        let area = Self::dock_area(window);
        let left_w = self.docks.visible_size(DockSide::Left, area);
        let right_w = self.docks.visible_size(DockSide::Right, area);
        let bottom_h = self.docks.visible_size(DockSide::Bottom, area);
        let handle = |side, cx: &mut Context<Self>| {
            dock::handle(
                side,
                &t,
                cx.listener(move |shell, event: &MouseDownEvent, _window, cx| {
                    shell.handle_down(side, event, cx)
                }),
            )
        };
        let bar = |label: &'static str| div().flex().flex_none().items_center().px_3().child(label);
        div()
            .key_context("Shell")
            .track_focus(&self.focus)
            .on_action(cx.listener(|shell, _: &TogglePlay, _window, cx| shell.toggle_play(cx)))
            .on_action(cx.listener(|shell, _: &ToggleLeftDock, _window, cx| {
                shell.toggle_dock(DockSide::Left, cx)
            }))
            .on_action(cx.listener(|shell, _: &ToggleBottomDock, _window, cx| {
                shell.toggle_dock(DockSide::Bottom, cx)
            }))
            .on_mouse_move(cx.listener(|shell, event: &MouseMoveEvent, window, cx| {
                let Some(drag) = shell.drag else { return };
                if event.pressed_button != Some(MouseButton::Left) {
                    // Die Taste wurde außerhalb des Fensters losgelassen.
                    shell.drag = None;
                    return;
                }
                let pos = (f32::from(event.position.x), f32::from(event.position.y));
                let layout = drag.layout_at(pos, Self::dock_area(window));
                if layout != shell.docks {
                    shell.docks = layout;
                    cx.notify();
                }
            }))
            .capture_any_mouse_up(cx.listener(|shell, _: &MouseUpEvent, _window, _cx| {
                shell.drag = None;
            }))
            .flex()
            .flex_col()
            .size_full()
            .bg(Hsla::from(t.background))
            .text_color(Hsla::from(t.text))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_4()
                    .px_3()
                    .h(px(TOP_BAR_HEIGHT))
                    .w_full()
                    .bg(Hsla::from(t.surface))
                    .border_b_1()
                    .border_color(Hsla::from(t.border))
                    .child("rustdaw")
                    .child(transport)
                    .child(div().flex_1())
                    .child(meter),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .when(left_w > 0.0, |row| {
                        row.child(
                            div()
                                .w(px(left_w))
                                .h_full()
                                .flex_none()
                                .bg(Hsla::from(t.surface))
                                .p_3()
                                .child("Browser"),
                        )
                        .child(handle(DockSide::Left, cx))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .bg(Hsla::from(t.background))
                                    .p_3()
                                    .child(self.grid.clone()),
                            )
                            .when(bottom_h > 0.0, |col| {
                                col.child(handle(DockSide::Bottom, cx)).child(
                                    div()
                                        .h(px(bottom_h))
                                        .w_full()
                                        .flex_none()
                                        .bg(Hsla::from(t.surface))
                                        .p_3()
                                        .child("Editor"),
                                )
                            }),
                    )
                    .when(right_w > 0.0, |row| {
                        row.child(handle(DockSide::Right, cx)).child(
                            div()
                                .w(px(right_w))
                                .h_full()
                                .flex_none()
                                .bg(Hsla::from(t.surface))
                                .p_3()
                                .child("Inspektor"),
                        )
                    }),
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
    use crate::step_grid::{StepGridState, TrackRow};
    use rustdaw_model::TrackId;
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

    fn grid() -> StepGridState {
        StepGridState::new(vec![TrackRow {
            id: TrackId(0),
            name: "kick".into(),
            steps: vec![false; 16],
        }])
    }

    #[test]
    fn polled_playhead_reaches_the_step_grid_state() {
        let (mut s, probe) = state();
        let mut g = grid();
        probe.push_event(Event::Playhead { step: 5 });
        s.poll(0.0);
        for e in s.take_events() {
            g.apply(&e);
        }
        assert_eq!(g.playhead(), Some(5));
        assert!(s.take_events().is_empty(), "events are handed out once");
    }

    #[test]
    fn events_arrive_in_engine_order_including_non_playhead_ones() {
        let (mut s, probe) = state();
        probe.push_event(Event::Playhead { step: 2 });
        probe.push_event(master(0.5));
        s.poll(0.0);
        let got = s.take_events();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], Event::Playhead { step: 2 });
    }

    #[test]
    fn stop_confirmation_after_a_command_clears_the_grid_playhead() {
        let (mut s, probe) = state();
        let mut g = grid();
        g.apply(&Event::Playhead { step: 3 });
        probe.push_event(Event::Transport {
            playing: false,
            bpm: 120.0,
        });
        s.stop();
        for e in s.take_events() {
            g.apply(&e);
        }
        assert_eq!(g.playhead(), None);
    }

    #[test]
    fn grid_command_goes_to_the_link() {
        let (mut s, probe) = state();
        let cmd = Command::ToggleStep {
            track: TrackId(1),
            step: 4,
        };
        s.send_command(cmd);
        assert_eq!(probe.sent(), vec![cmd]);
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
