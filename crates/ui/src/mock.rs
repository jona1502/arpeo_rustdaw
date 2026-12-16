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

use crate::link::{EngineLink, MASTER_VOLUME};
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

/// Längste Zeit, die ein einzelner Poll nachholt. Nach einer langen Pause (Fenster im
/// Hintergrund, Haltepunkt) springt der Playhead nicht endlos, die Schleife bleibt kurz.
const MAX_CATCH_UP: Duration = Duration::from_secs(1);
/// Abklingzeit des synthetischen Pegels, der Peak fällt je Zeitkonstante auf 1/e.
const DECAY_TAU_SECS: f32 = 0.1;
/// Kleinste Master Verstärkung, wie in der Bridge der app.
const MASTER_GAIN_MIN: f32 = 0.0;
/// Größte Master Verstärkung, wie in der Bridge der app (etwa +6 dB).
const MASTER_GAIN_MAX: f32 = 2.0;
/// Verhältnis von RMS zu Peak beim synthetischen Pegel.
const RMS_FACTOR: f32 = 0.5;
/// Der rechte Kanal ist etwas leiser, damit die Meter nicht deckungsgleich laufen.
const RIGHT_FACTOR: f32 = 0.9;

/// Eine Spur der Mock Engine mit ihrem laufenden Pegel.
struct MockTrack {
    id: TrackId,
    steps: Vec<bool>,
    /// Aktueller Spitzenpegel links, linear.
    peak: f32,
    /// Spitze, auf die ein aktiver Step den Pegel hebt. Je Zeile etwas leiser.
    gain: f32,
}

impl MockTrack {
    fn level(&self) -> Level {
        Level {
            peak_l: self.peak,
            peak_r: self.peak * RIGHT_FACTOR,
            rms_l: self.peak * RMS_FACTOR,
            rms_r: self.peak * RMS_FACTOR * RIGHT_FACTOR,
        }
    }
}

/// Engine Ersatz ohne Audio, siehe die Moduldokumentation.
///
/// Der Playhead läuft nur bei `playing` und nur, wenn [`EngineLink::poll`] aufgerufen wird.
/// Pegel entstehen synthetisch und deterministisch: Ein aktiver Step hebt den Peak seiner
/// Spur auf deren Spitze (kick 0,9, snare 0,65, hat 0,4, weitere 0,3), danach klingt er
/// exponentiell ab. Der Master ist die Summe der Spuren, begrenzt auf 1.
///
/// Die Master Lautstärke (`MASTER_VOLUME`, linear 0 bis 2, Start 1) skaliert nur die Pegel des
/// Masters, wie die Bridge es nach der Summe tut. Die Spuren bleiben unberührt, und anders als
/// im Audio Pfad gibt es keine Rampe, der Wert gilt ab dem nächsten Poll.
///
/// Nach `Stop` folgt mit dem nächsten Poll genau ein Satz Pegel mit Wert 0, damit die Anzeige
/// zurückfällt. Danach kommen bis zum nächsten `Play` keine Pegel mehr.
pub struct MockEngine<C: Clock = SystemClock> {
    clock: C,
    tracks: Vec<MockTrack>,
    pending: VecDeque<Event>,
    playing: bool,
    bpm: f32,
    /// Zeitpunkt des letzten Fortschreibens.
    last_now: Duration,
    /// Zeit seit dem letzten Step Wechsel.
    acc: Duration,
    step: u16,
    /// Zuletzt gemeldeter Step, `None` heißt: der nächste Poll meldet ihn in jedem Fall.
    reported: Option<u16>,
    /// Ob nach `Stop` noch der Satz Stille aussteht.
    silence_due: bool,
    /// Master Verstärkung, linear.
    master_gain: f32,
}

impl MockEngine<SystemClock> {
    /// Mock mit der echten Uhr und den gegebenen Spuren.
    pub fn new(rows: Vec<TrackRow>) -> Self {
        Self::with_clock(rows, SystemClock::new())
    }
}

impl<C: Clock> MockEngine<C> {
    /// Mock mit eigener Uhr, für Tests. Steps jenseits der Schleife werden abgeschnitten,
    /// zu kurze Zeilen mit `false` aufgefüllt.
    pub fn with_clock(rows: Vec<TrackRow>, clock: C) -> Self {
        let tracks = rows
            .into_iter()
            .enumerate()
            .map(|(i, row)| {
                let mut steps = row.steps;
                steps.resize(usize::from(LOOP_STEPS), false);
                MockTrack {
                    id: row.id,
                    steps,
                    peak: 0.0,
                    gain: (0.9 - 0.25 * i as f32).max(0.3),
                }
            })
            .collect();
        let last_now = clock.now();
        Self {
            clock,
            tracks,
            pending: VecDeque::new(),
            playing: false,
            bpm: DEFAULT_BPM,
            last_now,
            acc: Duration::ZERO,
            step: 0,
            reported: None,
            silence_due: false,
            master_gain: 1.0,
        }
    }

    /// Die zuletzt gesetzte Master Verstärkung (linear), 1.0 beim Start. Die Mock Engine
    /// merkt sie sich nur, gehört wird nichts.
    pub fn master_gain(&self) -> f32 {
        self.master_gain
    }

    /// Ob der Step der Spur aktiv ist. Unbekannte Spur oder Step ergeben `false`.
    pub fn step_active(&self, track: TrackId, step: u16) -> bool {
        self.tracks
            .iter()
            .find(|t| t.id == track)
            .and_then(|t| t.steps.get(usize::from(step)))
            .copied()
            .unwrap_or(false)
    }

    fn transport_event(&self) -> Event {
        Event::Transport {
            playing: self.playing,
            bpm: self.bpm,
        }
    }

    /// Hebt die Pegel der Spuren, deren aktueller Step aktiv ist.
    fn trigger(&mut self) {
        let step = usize::from(self.step);
        for t in &mut self.tracks {
            if t.steps.get(step).copied().unwrap_or(false) {
                t.peak = t.peak.max(t.gain);
            }
        }
    }

    /// Schreibt die Zeit bis jetzt fort: Pegel abklingen lassen, Steps weiterschalten.
    fn advance(&mut self) {
        let now = self.clock.now();
        let dt = now.saturating_sub(self.last_now).min(MAX_CATCH_UP);
        self.last_now = now;

        let decay = (-dt.as_secs_f32() / DECAY_TAU_SECS).exp();
        for t in &mut self.tracks {
            t.peak *= decay;
        }

        // bpm ist endlich und mindestens BPM_MIN, die Division ist sicher.
        let step_len = Duration::from_secs_f64(15.0 / f64::from(self.bpm));
        self.acc += dt;
        while self.acc >= step_len {
            self.acc -= step_len;
            self.step = (self.step + 1) % LOOP_STEPS;
            self.trigger();
        }
    }

    fn emit_levels(&self, sink: &mut dyn FnMut(Event)) {
        let (mut peak, mut rms_sq) = (0.0f32, 0.0f32);
        for t in &self.tracks {
            let l = t.level();
            peak += l.peak_l;
            rms_sq += l.rms_l * l.rms_l;
            sink(Event::Level {
                target: MeterTarget::Track(t.id),
                level: l,
            });
        }
        // Erst auf 1 begrenzen, dann verstärken: Über 1.0 darf der Master wie im Audio Pfad
        // übersteuern, die Summe der Spuren ist dort ohnehin schon die Obergrenze.
        let (peak, rms) = (
            peak.min(1.0) * self.master_gain,
            rms_sq.sqrt().min(1.0) * self.master_gain,
        );
        sink(Event::Level {
            target: MeterTarget::Master,
            level: Level {
                peak_l: peak,
                peak_r: peak * RIGHT_FACTOR,
                rms_l: rms,
                rms_r: rms * RIGHT_FACTOR,
            },
        });
    }
}

impl<C: Clock> EngineLink for MockEngine<C> {
    fn send(&mut self, cmd: Command) {
        match cmd {
            Command::Play => {
                if !self.playing {
                    self.playing = true;
                    self.last_now = self.clock.now();
                    self.acc = Duration::ZERO;
                    self.step = 0;
                    self.reported = None;
                    self.silence_due = false;
                    self.trigger();
                }
                self.pending.push_back(self.transport_event());
            }
            Command::Stop => {
                if self.playing {
                    self.playing = false;
                    self.silence_due = true;
                    for t in &mut self.tracks {
                        t.peak = 0.0;
                    }
                }
                self.pending.push_back(self.transport_event());
            }
            Command::SetTempo { bpm } => {
                if bpm.is_finite() {
                    self.bpm = bpm.clamp(BPM_MIN, BPM_MAX);
                }
                self.pending.push_back(self.transport_event());
            }
            Command::ToggleStep { track, step } => {
                if let Some(s) = self
                    .tracks
                    .iter_mut()
                    .find(|t| t.id == track)
                    .and_then(|t| t.steps.get_mut(usize::from(step)))
                {
                    *s = !*s;
                }
            }
            Command::SetParam {
                param: MASTER_VOLUME,
                value,
            } => {
                // Wie in der Bridge: NaN ignorieren, sonst klemmen.
                if !value.is_nan() {
                    self.master_gain = value.clamp(MASTER_GAIN_MIN, MASTER_GAIN_MAX);
                }
            }
            // Wie in der Bridge: andere Parameter kennt die Mock Engine nicht.
            Command::SetParam { .. } => {}
            // Songposition und Schleife folgen im nächsten Commit (ADR 0019).
            Command::Seek { .. } | Command::SetLoop { .. } => {}
        }
    }

    fn poll(&mut self, sink: &mut dyn FnMut(Event)) {
        while let Some(event) = self.pending.pop_front() {
            sink(event);
        }
        if self.playing {
            self.advance();
            if self.reported != Some(self.step) {
                self.reported = Some(self.step);
                sink(Event::Playhead { step: self.step });
            }
            self.emit_levels(sink);
        } else if self.silence_due {
            self.silence_due = false;
            self.emit_levels(sink);
        }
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

    #[test]
    fn master_volume_is_remembered_and_other_params_are_ignored() {
        let (mut m, _clock) = setup();
        assert_eq!(m.master_gain(), 1.0);
        m.send(Command::SetParam {
            param: crate::link::MASTER_VOLUME,
            value: 0.5,
        });
        assert_eq!(m.master_gain(), 0.5);
        m.send(Command::SetParam {
            param: rustdaw_model::ParamId(7),
            value: 0.25,
        });
        assert_eq!(m.master_gain(), 0.5);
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
    fn silent_before_any_command() {
        let (mut m, clock) = setup();
        clock.advance_ms(1000);
        assert!(poll(&mut m).is_empty());
    }

    #[test]
    fn play_and_stop_report_transport() {
        let (mut m, _c) = setup();
        m.send(Command::Play);
        assert_eq!(transports(&poll(&mut m)), [(true, DEFAULT_BPM)]);
        m.send(Command::Stop);
        assert_eq!(transports(&poll(&mut m)), [(false, DEFAULT_BPM)]);
        assert!(transports(&poll(&mut m)).is_empty());
    }

    #[test]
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
    fn non_finite_tempo_keeps_the_old_one() {
        let (mut m, _c) = setup();
        m.send(Command::SetTempo { bpm: f32::NAN });
        assert_eq!(transports(&poll(&mut m)), [(false, DEFAULT_BPM)]);
    }

    #[test]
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
    fn a_long_gap_does_not_stall_the_poll() {
        let (mut m, clock) = setup();
        m.send(Command::Play);
        poll(&mut m);
        clock.advance_ms(3_600_000);
        let events = poll(&mut m);
        assert!(playheads(&events).len() <= 1);
    }
    // Master Lautstärke

    use crate::link::MASTER_VOLUME;

    fn master_gain(value: f32) -> Command {
        Command::SetParam {
            param: MASTER_VOLUME,
            value,
        }
    }

    /// Pegel nach dem ersten Play, einmal mit den gegebenen Master Befehlen vorab.
    fn first_levels(before: &[Command]) -> Vec<(MeterTarget, Level)> {
        let (mut m, _c) = setup();
        for &cmd in before {
            m.send(cmd);
        }
        m.send(Command::Play);
        levels(&poll(&mut m))
    }

    fn master_of(levels: &[(MeterTarget, Level)]) -> Level {
        levels
            .iter()
            .find(|(t, _)| *t == MeterTarget::Master)
            .map(|(_, l)| *l)
            .unwrap_or_else(|| panic!("kein Master"))
    }

    #[test]
    fn master_volume_scales_the_master_level() {
        let unity = master_of(&first_levels(&[]));
        assert!(unity.peak_l > 0.1);
        for g in [0.0f32, 0.25, 0.5, 2.0] {
            let got = master_of(&first_levels(&[master_gain(g)]));
            for (a, b) in [
                (got.peak_l, unity.peak_l),
                (got.peak_r, unity.peak_r),
                (got.rms_l, unity.rms_l),
                (got.rms_r, unity.rms_r),
            ] {
                assert!((a - b * g).abs() < 1e-6, "{g}: {a} vs {}", b * g);
            }
        }
    }

    #[test]
    fn master_volume_leaves_the_track_levels_alone() {
        let track_levels = |before: &[Command]| -> Vec<(MeterTarget, Level)> {
            first_levels(before)
                .into_iter()
                .filter(|(t, _)| *t != MeterTarget::Master)
                .collect()
        };
        assert_eq!(track_levels(&[master_gain(0.3)]), track_levels(&[]));
    }

    #[test]
    fn master_volume_is_clamped_and_nan_is_ignored() {
        let two = master_of(&first_levels(&[master_gain(2.0)]));
        assert_eq!(master_of(&first_levels(&[master_gain(50.0)])), two);
        let zero = master_of(&first_levels(&[master_gain(0.0)]));
        assert_eq!(master_of(&first_levels(&[master_gain(-3.0)])), zero);
        assert_eq!(zero.peak_l, 0.0);
        let half = master_of(&first_levels(&[master_gain(0.5)]));
        assert_eq!(
            master_of(&first_levels(&[master_gain(0.5), master_gain(f32::NAN)])),
            half
        );
    }

    #[test]
    fn master_volume_is_remembered_across_stop_and_play() {
        let (mut m, clock) = setup();
        m.send(master_gain(0.5));
        m.send(Command::Play);
        let first = master_of(&levels(&poll(&mut m)));
        m.send(Command::Stop);
        poll(&mut m);
        clock.advance_ms(1000);
        m.send(Command::Play);
        assert_eq!(master_of(&levels(&poll(&mut m))), first);
    }

    #[test]
    fn master_volume_produces_no_event_by_itself() {
        let (mut m, _c) = setup();
        m.send(master_gain(0.5));
        assert_eq!(poll(&mut m), []);
    }
}
