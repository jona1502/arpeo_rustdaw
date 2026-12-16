//! Mock Engine ohne Audio Gerät.
//!
//! [`MockEngine`] implementiert [`EngineLink`] komplett im Oberflächen Thread. Sie bestätigt
//! Transport und Tempo, merkt sich die Steps, lässt den Playhead nach Tempo laufen und
//! erzeugt synthetische Pegel. So lässt sich die Oberfläche ohne Soundkarte, ohne cpal und
//! ohne Audio Thread entwickeln und testen.
//!
//! Die Zeit schreibt [`MockEngine::poll`] anhand einer [`Clock`] fort. Im Betrieb ist das
//! [`SystemClock`], Tests speisen eine eigene Uhr ein und kommen ohne `sleep` aus.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use rustdaw_model::TrackId;
use rustdaw_protocol::{Command, Event, Level, MeterTarget};

use crate::link::EngineLink;
use crate::step_grid::TrackRow;

/// Kleinstes Tempo, wie in der echten Engine.
pub const BPM_MIN: f32 = 20.0;
/// Größtes Tempo, wie in der echten Engine.
pub const BPM_MAX: f32 = 400.0;
/// Starttempo, wie in der echten Engine.
pub const DEFAULT_BPM: f32 = 120.0;
/// Länge der Schleife in 16tel Steps.
pub const LOOP_STEPS: u16 = 16;

/// Zeitquelle der Mock Engine.
pub trait Clock: 'static {
    /// Vergangene Zeit seit einem beliebigen, festen Startpunkt. Darf nie rückwärts laufen.
    fn now(&self) -> Duration;
}

/// Echte Uhr auf Basis von [`Instant`].
#[derive(Debug, Clone, Copy)]
pub struct SystemClock {
    start: Instant,
}

impl SystemClock {
    /// Startet die Uhr jetzt.
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.start.elapsed()
    }
}

/// Die drei Demo Spuren, wie `demo_engine` der echten Engine sie anlegt.
///
/// Gleiche Ids (Index), Namen und Muster wie die Engine, damit die Oberfläche mit und ohne
/// Mock dasselbe zeigt. `ui` kennt die Engine nicht, deshalb stehen die Werte hier noch
/// einmal. Ändert sich die Demo der Engine, muss diese Liste mitziehen.
pub fn demo_rows() -> Vec<TrackRow> {
    fn row(id: u32, name: &str, on: &[usize]) -> TrackRow {
        let mut steps = vec![false; usize::from(LOOP_STEPS)];
        for &i in on {
            if let Some(s) = steps.get_mut(i) {
                *s = true;
            }
        }
        TrackRow {
            id: TrackId(id),
            name: name.to_string(),
            steps,
        }
    }
    vec![
        row(0, "kick", &[0, 4, 8, 12]),
        row(1, "snare", &[4, 12]),
        row(2, "hat", &[0, 2, 4, 6, 8, 10, 12, 14]),
    ]
}

/// Engine Ersatz ohne Audio, siehe die Moduldokumentation.
pub struct MockEngine<C: Clock = SystemClock> {
    _clock: C,
    _rows: Vec<TrackRow>,
    _pending: VecDeque<Event>,
}

impl MockEngine<SystemClock> {
    /// Mock mit der echten Uhr und den gegebenen Spuren.
    pub fn new(rows: Vec<TrackRow>) -> Self {
        Self::with_clock(rows, SystemClock::new())
    }
}

impl<C: Clock> MockEngine<C> {
    /// Mock mit eigener Uhr, für Tests.
    pub fn with_clock(rows: Vec<TrackRow>, clock: C) -> Self {
        Self {
            _clock: clock,
            _rows: rows,
            _pending: VecDeque::new(),
        }
    }

    /// Ob der Step der Spur aktiv ist. Unbekannte Spur oder Step ergeben `false`.
    pub fn step_active(&self, track: TrackId, step: u16) -> bool {
        let _ = (track, step);
        false
    }
}

impl<C: Clock> EngineLink for MockEngine<C> {
    fn send(&mut self, cmd: Command) {
        let _ = cmd;
    }

    fn poll(&mut self, sink: &mut dyn FnMut(Event)) {
        let _ = sink;
        let _ = Level {
            peak_l: 0.0,
            peak_r: 0.0,
            rms_l: 0.0,
            rms_r: 0.0,
        };
        let _ = MeterTarget::Master;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    /// Handgestellte Uhr, Klone teilen die Zeit.
    #[derive(Clone, Default)]
    struct FakeClock(Rc<Cell<Duration>>);

    impl FakeClock {
        fn advance_ms(&self, ms: u64) {
            self.0.set(self.0.get() + Duration::from_millis(ms));
        }
    }

    impl Clock for FakeClock {
        fn now(&self) -> Duration {
            self.0.get()
        }
    }

    fn setup() -> (MockEngine<FakeClock>, FakeClock) {
        let clock = FakeClock::default();
        (MockEngine::with_clock(demo_rows(), clock.clone()), clock)
    }

    fn poll(m: &mut MockEngine<FakeClock>) -> Vec<Event> {
        let mut out = Vec::new();
        m.poll(&mut |e| out.push(e));
        out
    }

    fn transports(events: &[Event]) -> Vec<(bool, f32)> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::Transport { playing, bpm } => Some((*playing, *bpm)),
                _ => None,
            })
            .collect()
    }

    fn playheads(events: &[Event]) -> Vec<u16> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::Playhead { step } => Some(*step),
                _ => None,
            })
            .collect()
    }

    fn levels(events: &[Event]) -> Vec<(MeterTarget, Level)> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::Level { target, level } => Some((*target, *level)),
                _ => None,
            })
            .collect()
    }

    fn master(events: &[Event]) -> Option<Level> {
        levels(events)
            .into_iter()
            .find(|(t, _)| *t == MeterTarget::Master)
            .map(|(_, l)| l)
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn silent_before_any_command() {
        let (mut m, clock) = setup();
        clock.advance_ms(1000);
        assert!(poll(&mut m).is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn play_and_stop_report_transport() {
        let (mut m, _c) = setup();
        m.send(Command::Play);
        assert_eq!(transports(&poll(&mut m)), [(true, DEFAULT_BPM)]);
        m.send(Command::Stop);
        assert_eq!(transports(&poll(&mut m)), [(false, DEFAULT_BPM)]);
        assert!(transports(&poll(&mut m)).is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn tempo_is_clamped_and_reported() {
        let (mut m, _c) = setup();
        m.send(Command::SetTempo { bpm: 140.0 });
        assert_eq!(transports(&poll(&mut m)), [(false, 140.0)]);
        m.send(Command::SetTempo { bpm: 5.0 });
        assert_eq!(transports(&poll(&mut m)), [(false, BPM_MIN)]);
        m.send(Command::SetTempo { bpm: 9000.0 });
        assert_eq!(transports(&poll(&mut m)), [(false, BPM_MAX)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn non_finite_tempo_keeps_the_old_one() {
        let (mut m, _c) = setup();
        m.send(Command::SetTempo { bpm: f32::NAN });
        assert_eq!(transports(&poll(&mut m)), [(false, DEFAULT_BPM)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn playhead_starts_at_zero_and_advances_every_16th_at_120_bpm() {
        let (mut m, clock) = setup();
        m.send(Command::Play);
        assert_eq!(playheads(&poll(&mut m)), [0]);
        // 120 bpm: ein 16tel dauert 125 ms.
        clock.advance_ms(124);
        assert!(playheads(&poll(&mut m)).is_empty());
        clock.advance_ms(1);
        assert_eq!(playheads(&poll(&mut m)), [1]);
        clock.advance_ms(250);
        assert_eq!(playheads(&poll(&mut m)), [3]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn playhead_wraps_after_16_steps() {
        let (mut m, clock) = setup();
        m.send(Command::Play);
        poll(&mut m);
        let mut last = Vec::new();
        for _ in 0..16 {
            clock.advance_ms(125);
            last = playheads(&poll(&mut m));
        }
        assert_eq!(last, [0]);
        clock.advance_ms(125);
        assert_eq!(playheads(&poll(&mut m)), [1]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn tempo_change_changes_the_step_length() {
        let (mut m, clock) = setup();
        m.send(Command::SetTempo { bpm: 240.0 });
        m.send(Command::Play);
        poll(&mut m);
        // 240 bpm: 62,5 ms je 16tel.
        clock.advance_ms(63);
        assert_eq!(playheads(&poll(&mut m)), [1]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn playhead_stands_still_while_stopped() {
        let (mut m, clock) = setup();
        m.send(Command::Play);
        poll(&mut m);
        m.send(Command::Stop);
        poll(&mut m);
        clock.advance_ms(5000);
        let events = poll(&mut m);
        assert!(playheads(&events).is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn restart_begins_at_step_zero_again() {
        let (mut m, clock) = setup();
        m.send(Command::Play);
        poll(&mut m);
        clock.advance_ms(500);
        poll(&mut m);
        m.send(Command::Stop);
        poll(&mut m);
        clock.advance_ms(3000);
        m.send(Command::Play);
        assert_eq!(playheads(&poll(&mut m)), [0]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn toggle_step_flips_and_remembers_per_track() {
        let (mut m, _c) = setup();
        let kick = TrackId(0);
        let snare = TrackId(1);
        assert!(m.step_active(kick, 0));
        assert!(!m.step_active(kick, 1));
        m.send(Command::ToggleStep {
            track: kick,
            step: 1,
        });
        assert!(m.step_active(kick, 1));
        assert!(!m.step_active(snare, 1));
        m.send(Command::ToggleStep {
            track: kick,
            step: 1,
        });
        assert!(!m.step_active(kick, 1));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn toggle_step_outside_the_grid_is_ignored() {
        let (mut m, _c) = setup();
        m.send(Command::ToggleStep {
            track: TrackId(9),
            step: 0,
        });
        m.send(Command::ToggleStep {
            track: TrackId(0),
            step: 16,
        });
        m.send(Command::ToggleStep {
            track: TrackId(0),
            step: u16::MAX,
        });
        assert!(!m.step_active(TrackId(9), 0));
        assert!(!m.step_active(TrackId(0), 16));
        assert_eq!(poll(&mut m), []);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn levels_only_while_playing() {
        let (mut m, clock) = setup();
        clock.advance_ms(1000);
        assert!(levels(&poll(&mut m)).is_empty());

        m.send(Command::Play);
        let events = poll(&mut m);
        // Master und eine Zeile je Spur.
        assert_eq!(levels(&events).len(), 1 + demo_rows().len());
        clock.advance_ms(125);
        assert_eq!(levels(&poll(&mut m)).len(), 1 + demo_rows().len());

        m.send(Command::Stop);
        // Nach Stop genau ein Satz Stille, damit die Anzeige zurückfällt.
        let events = poll(&mut m);
        let silent = levels(&events);
        assert_eq!(silent.len(), 1 + demo_rows().len());
        assert!(
            silent
                .iter()
                .all(|(_, l)| l.peak_l == 0.0 && l.peak_r == 0.0)
        );
        clock.advance_ms(1000);
        assert!(levels(&poll(&mut m)).is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn active_step_spikes_and_decays() {
        let (mut m, clock) = setup();
        m.send(Command::Play);
        // Step 0: kick und hat aktiv, snare nicht.
        let events = poll(&mut m);
        let by_track = |id: u32| {
            levels(&events)
                .into_iter()
                .find(|(t, _)| *t == MeterTarget::Track(TrackId(id)))
                .map(|(_, l)| l)
        };
        let kick = by_track(0).unwrap_or_else(|| panic!("kein Pegel für kick"));
        let snare = by_track(1).unwrap_or_else(|| panic!("kein Pegel für snare"));
        assert!(kick.peak_l > 0.5 && kick.peak_l <= 1.0);
        assert_eq!(snare.peak_l, 0.0);
        let master0 = master(&events).unwrap_or_else(|| panic!("kein Master"));
        assert!(master0.peak_l >= kick.peak_l);
        assert!(kick.rms_l > 0.0 && kick.rms_l < kick.peak_l);

        // Step 1: kein Treffer, der Pegel klingt ab.
        clock.advance_ms(125);
        let master1 = master(&poll(&mut m)).unwrap_or_else(|| panic!("kein Master"));
        assert!(master1.peak_l < master0.peak_l);
        assert!(master1.peak_l > 0.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn levels_are_linear_finite_and_in_range() {
        let (mut m, clock) = setup();
        m.send(Command::Play);
        for _ in 0..64 {
            for (_, l) in levels(&poll(&mut m)) {
                for v in [l.peak_l, l.peak_r, l.rms_l, l.rms_r] {
                    assert!(v.is_finite() && (0.0..=1.0).contains(&v));
                }
            }
            clock.advance_ms(40);
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn same_inputs_give_the_same_events() {
        fn run() -> Vec<Event> {
            let (mut m, clock) = setup();
            let mut all = Vec::new();
            m.send(Command::SetTempo { bpm: 133.0 });
            m.send(Command::Play);
            for _ in 0..40 {
                all.extend(poll(&mut m));
                clock.advance_ms(33);
            }
            all
        }
        assert_eq!(run(), run());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_long_gap_does_not_stall_the_poll() {
        let (mut m, clock) = setup();
        m.send(Command::Play);
        poll(&mut m);
        clock.advance_ms(3_600_000);
        let events = poll(&mut m);
        assert!(playheads(&events).len() <= 1);
    }
}
