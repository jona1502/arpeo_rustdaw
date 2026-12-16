//! Abspielkopf der Song Seite zwischen den Ereignissen der Engine, ohne gpui.
//!
//! Die Engine meldet die Position nur alle Sechzehntel (`Event::Playhead { step }`). Würde die
//! Oberfläche den Kopf nur dann setzen, spränge er in Schritten von 240 Ticks. Die
//! [`PlayheadClock`] rechnet zwischen zwei Ereignissen linear mit Tempo und [`PPQ`] weiter und
//! führt sich beim nächsten Ereignis sanft nach, statt zu springen. Sie ist ein Übergang:
//! Sobald die Engine die Position mit Sample oder Tick Genauigkeit liefert, bleibt sie als
//! Glättung (siehe ADR 0011, Nachtrag flüssiger Abspielkopf).

use std::time::Instant;

use rustdaw_model::Tick;
use rustdaw_protocol::Event;

/// Ein Ereignis der Engine setzt die Uhr hart statt sanft, wenn die Abweichung so viele Ticks
/// erreicht (ein Sechzehntel), und jeder Rücksprung ist hart (Schleife, Seek, Stop).
pub const HARD_JUMP_TICKS: f64 = 240.0;

/// Abspielkopf zwischen den Engine Ereignissen. Noch ein Platzhalter.
#[derive(Clone, Copy, Debug)]
pub struct PlayheadClock;

impl PlayheadClock {
    /// Gestoppte Uhr am Songanfang, `now` ist der Zeitpunkt der Erzeugung.
    pub fn new(_now: Instant) -> Self {
        Self
    }

    /// Ob die Wiedergabe läuft.
    pub fn is_running(&self) -> bool {
        false
    }

    /// Übernimmt ein Ereignis der Engine.
    pub fn apply_event(&mut self, _event: &Event, _now: Instant) {}

    /// Setzt den Kopf hart auf `tick`.
    pub fn seek(&mut self, _tick: Tick, _now: Instant) {}

    /// Der Tick zum Zeitpunkt `now`.
    pub fn now_tick(&self, _now: Instant) -> Tick {
        Tick::ZERO
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_protocol::{Level, MeterTarget};
    use std::time::Duration;

    use crate::chrome::time_display::step_to_tick;

    /// Ticks pro Sekunde bei `bpm`.
    fn rate(bpm: f64) -> f64 {
        bpm * 960.0 / 60.0
    }

    fn ms(base: Instant, ms: f64) -> Instant {
        base + Duration::from_secs_f64(ms / 1000.0)
    }

    fn transport(playing: bool, bpm: f32) -> Event {
        Event::Transport { playing, bpm }
    }

    fn step(step: u16) -> Event {
        Event::Playhead { step }
    }

    /// Uhr, die bei `base` mit `bpm` zu spielen beginnt und bei Step 0 steht.
    fn playing_clock(base: Instant, bpm: f32) -> PlayheadClock {
        let mut clock = PlayheadClock::new(base);
        clock.apply_event(&transport(true, bpm), base);
        clock.apply_event(&step(0), base);
        clock
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_new_clock_is_stopped_at_the_start() {
        let base = Instant::now();
        let clock = PlayheadClock::new(base);
        assert!(!clock.is_running());
        assert_eq!(clock.now_tick(base), Tick::ZERO);
        assert_eq!(clock.now_tick(ms(base, 5000.0)), Tick::ZERO);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn extrapolates_linearly_at_120_bpm() {
        let base = Instant::now();
        let clock = playing_clock(base, 120.0);
        assert!(clock.is_running());
        // 1920 Ticks pro Sekunde: 62,5 ms sind 120 Ticks, 100 ms sind 192.
        assert_eq!(clock.now_tick(ms(base, 62.5)), Tick(120));
        assert_eq!(clock.now_tick(ms(base, 100.0)), Tick(192));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn extrapolates_linearly_at_124_bpm() {
        let base = Instant::now();
        let clock = playing_clock(base, 124.0);
        // 1984 Ticks pro Sekunde: 50 ms sind 99,2 und 100 ms sind 198,4 Ticks.
        assert_eq!(clock.now_tick(ms(base, 50.0)), Tick(99));
        assert_eq!(clock.now_tick(ms(base, 100.0)), Tick(198));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn extrapolation_starts_at_the_confirmed_step() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        let t = ms(base, 125.0);
        clock.apply_event(&step(1), t);
        assert_eq!(clock.now_tick(t), step_to_tick(1));
        assert_eq!(clock.now_tick(ms(base, 125.0 + 62.5)), Tick(240 + 120));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn extrapolation_waits_at_the_end_of_a_step_when_the_engine_is_late() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        clock.apply_event(&step(3), base);
        // Zehn Sekunden ohne Ereignis: der Kopf läuft nicht über das Sechzehntel hinaus.
        assert_eq!(clock.now_tick(ms(base, 10_000.0)), Tick(3 * 240 + 239));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_slightly_late_event_does_not_step_back() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        // Step 1 sollte bei 125 ms kommen, kommt bei 140 ms. Dort hält der Kopf bei 239.
        let late = ms(base, 140.0);
        let before = clock.now_tick(late);
        clock.apply_event(&step(1), late);
        let after = clock.now_tick(late);
        assert!(after >= before, "{after:?} < {before:?}");
        assert!(after.0 - before.0 <= 1, "kein Sprung: {before:?} {after:?}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn an_early_event_is_followed_smoothly_without_a_jump() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        // 15 ms zu früh: der Kopf steht bei 211 und liegt 29 Ticks hinter dem Ereignis.
        let early = ms(base, 110.0);
        let before = clock.now_tick(early);
        clock.apply_event(&step(1), early);
        let after = clock.now_tick(early);
        assert!(after >= before);
        assert!(after.0 - before.0 <= 1, "kein Sprung: {before:?} {after:?}");
        // Nach der Nachführzeit liegt er auf der Linie des Ereignisses.
        let line = 240.0 + rate(120.0) * 0.060;
        let got = clock.now_tick(ms(base, 110.0 + 60.0)).0 as f64;
        assert!((got - line).abs() <= 1.0, "{got} statt {line}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn an_event_behind_the_head_slows_it_down_but_never_reverses() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        // Ein Seek hat den Kopf 40 Ticks vor die Linie des nächsten Ereignisses gesetzt.
        let t0 = ms(base, 100.0);
        clock.seek(Tick(520), t0);
        clock.apply_event(&step(2), t0); // Ereignis bei Tick 480
        let mut last = clock.now_tick(t0);
        assert_eq!(last, Tick(520));
        for i in 1..=400 {
            let now = clock.now_tick(ms(base, 100.0 + f64::from(i)));
            assert!(now >= last, "rückwärts bei {i} ms: {now:?} < {last:?}");
            last = now;
        }
        // Am Ende liegt er auf der Linie des Ereignisses.
        let line = 480.0 + rate(120.0) * 0.4;
        assert!((last.0 as f64 - line).abs() <= 1.0 || last.0 as f64 >= line - 1.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn wrap_from_the_last_step_to_the_first_is_a_hard_jump() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        clock.apply_event(&step(15), base);
        let t = ms(base, 100.0);
        assert!(clock.now_tick(t) > Tick(15 * 240));
        clock.apply_event(&step(0), t);
        assert_eq!(clock.now_tick(t), Tick::ZERO);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_large_jump_forward_is_hard() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        clock.apply_event(&step(9), ms(base, 10.0));
        assert_eq!(clock.now_tick(ms(base, 10.0)), step_to_tick(9));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn stop_resets_to_zero_and_stops() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        clock.apply_event(&step(7), base);
        let t = ms(base, 50.0);
        clock.apply_event(&transport(false, 120.0), t);
        assert!(!clock.is_running());
        assert_eq!(clock.now_tick(t), Tick::ZERO);
        assert_eq!(clock.now_tick(ms(base, 9000.0)), Tick::ZERO);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn seek_sets_the_head_and_a_running_clock_goes_on_from_there() {
        let base = Instant::now();
        let mut stopped = PlayheadClock::new(base);
        stopped.seek(Tick(9600), base);
        assert_eq!(stopped.now_tick(ms(base, 1000.0)), Tick(9600));

        let mut clock = playing_clock(base, 120.0);
        let t = ms(base, 30.0);
        clock.seek(Tick(9600), t);
        assert_eq!(clock.now_tick(t), Tick(9600));
        assert_eq!(clock.now_tick(ms(base, 30.0 + 50.0)), Tick(9600 + 96));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_engine_overrides_a_seek_with_a_hard_jump() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        clock.seek(Tick(9600), base);
        clock.apply_event(&step(3), ms(base, 10.0));
        assert_eq!(clock.now_tick(ms(base, 10.0)), step_to_tick(3));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn invalid_tempo_keeps_the_previous_one() {
        let base = Instant::now();
        for bad in [f32::NAN, 0.0, -50.0, f32::INFINITY, f32::NEG_INFINITY] {
            let mut clock = playing_clock(base, 120.0);
            clock.apply_event(&transport(true, bad), base);
            let got = clock.now_tick(ms(base, 62.5));
            assert_eq!(got, Tick(120), "bpm {bad}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn invalid_tempo_when_starting_stays_finite_and_sane() {
        let base = Instant::now();
        let mut clock = PlayheadClock::new(base);
        clock.apply_event(&transport(true, f32::NAN), base);
        let got = clock.now_tick(ms(base, 62.5));
        assert!(got.0 <= 239, "{got:?}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn extreme_tempo_is_clamped() {
        let base = Instant::now();
        let mut clock = PlayheadClock::new(base);
        clock.apply_event(&transport(true, 1.0e9), base);
        // 400 bpm sind 6400 Ticks pro Sekunde: 10 ms sind 64 Ticks.
        assert_eq!(clock.now_tick(ms(base, 10.0)), Tick(64));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_tempo_change_while_playing_does_not_jump() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        let t = ms(base, 80.0);
        let before = clock.now_tick(t);
        clock.apply_event(&transport(true, 90.0), t);
        assert_eq!(clock.now_tick(t), before);
        // Danach läuft er mit 90 bpm: 1440 Ticks pro Sekunde, 50 ms sind 72 Ticks.
        let after = clock.now_tick(ms(base, 80.0 + 50.0));
        assert_eq!(after.0, before.0 + 72);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn repeating_the_same_transport_changes_nothing() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        let t = ms(base, 50.0);
        let before = clock.now_tick(t);
        clock.apply_event(&transport(true, 120.0), t);
        assert_eq!(clock.now_tick(t), before);
        assert_eq!(clock.now_tick(ms(base, 100.0)), Tick(192));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn play_after_stop_continues_from_the_current_position() {
        let base = Instant::now();
        let mut clock = PlayheadClock::new(base);
        clock.seek(Tick(480), base);
        clock.apply_event(&transport(true, 120.0), base);
        assert_eq!(clock.now_tick(ms(base, 50.0)), Tick(480 + 96));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn level_events_are_ignored() {
        let base = Instant::now();
        let mut clock = playing_clock(base, 120.0);
        let ev = Event::Level {
            target: MeterTarget::Master,
            level: Level {
                peak_l: 0.5,
                peak_r: 0.5,
                rms_l: 0.2,
                rms_r: 0.2,
            },
        };
        clock.apply_event(&ev, ms(base, 20.0));
        assert_eq!(clock.now_tick(ms(base, 62.5)), Tick(120));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_time_before_the_anchor_does_not_panic_or_go_back() {
        let base = ms(Instant::now(), 1000.0);
        let mut clock = playing_clock(base, 120.0);
        clock.apply_event(&step(2), base);
        let earlier = base - Duration::from_millis(500);
        assert_eq!(clock.now_tick(earlier), step_to_tick(2));
    }

    /// Kleiner deterministischer Zufallsgenerator für das Jitter, Wert in -1,0 bis 1,0.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 33) as f64 / (1u64 << 31) as f64) * 2.0 - 1.0
        }
    }

    /// Spielt `loops` Durchläufe zu 16 Steps mit Jitter der Ereigniszeit ab und tastet im
    /// Millisekundentakt ab. Gibt Abtastwerte mit der Info zurück, ob dort ein Wrap lag.
    fn simulate(bpm: f32, jitter_ms: f64, loops: usize, seed: u64) -> Vec<(Tick, bool)> {
        let base = Instant::now();
        let step_ms = 60_000.0 / f64::from(bpm) / 4.0;
        let mut rng = Lcg(seed);
        let mut events: Vec<(f64, u16)> = (0..loops * 16)
            .map(|i| {
                let nominal = i as f64 * step_ms;
                // Das erste Ereignis kommt pünktlich, sonst nur Jitter nach hinten und vorn.
                let j = if i == 0 { 0.0 } else { rng.next() * jitter_ms };
                (nominal + j, (i % 16) as u16)
            })
            .collect();
        events.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut clock = PlayheadClock::new(base);
        clock.apply_event(&transport(true, bpm), base);
        let total_ms = loops as f64 * 16.0 * step_ms;
        let mut out = Vec::new();
        let mut next = 0;
        let mut t = 0.0;
        while t < total_ms {
            let mut wrapped = false;
            while next < events.len() && events[next].0 <= t {
                let s = events[next].1;
                clock.apply_event(&step(s), ms(base, events[next].0));
                wrapped |= s == 0 && next > 0;
                next += 1;
            }
            out.push((clock.now_tick(ms(base, t)), wrapped));
            t += 1.0;
        }
        out
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn stays_monotone_with_jittered_events_except_at_the_wrap() {
        for (bpm, seed) in [(120.0, 1), (124.0, 2), (90.0, 3), (174.0, 4), (60.0, 5)] {
            let samples = simulate(bpm, 12.0, 6, seed);
            let mut wraps = 0;
            for pair in samples.windows(2) {
                let ((a, _), (b, wrapped)) = (pair[0], pair[1]);
                if wrapped {
                    wraps += 1;
                    continue;
                }
                assert!(b >= a, "bpm {bpm}: rückwärts {a:?} -> {b:?}");
            }
            assert!(wraps >= 5, "bpm {bpm}: zu wenige Wraps ({wraps})");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn moves_in_small_steps_with_jittered_events() {
        let samples = simulate(124.0, 12.0, 6, 7);
        let mut biggest = 0;
        for pair in samples.windows(2) {
            let ((a, _), (b, wrapped)) = (pair[0], pair[1]);
            if !wrapped {
                biggest = biggest.max(b.0 - a.0);
            }
        }
        // Linie 2 Ticks pro ms, Aufholen höchstens 240 Ticks in 50 ms, also unter 8 pro ms.
        assert!(biggest <= 8, "größter Schritt {biggest} Ticks in 1 ms");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn steady_events_give_the_exact_line() {
        let samples = simulate(120.0, 0.0, 3, 9);
        // 125 ms je Step, 1920 Ticks pro Sekunde: nach 62 ms 119 Ticks.
        assert_eq!(samples[62].0, Tick(119));
        assert_eq!(samples[124].0, Tick(238));
    }
}
