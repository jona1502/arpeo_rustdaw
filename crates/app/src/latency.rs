//! Die Laufzeit vom Rechnen der Engine bis zum Ohr, rein rechnerisch und ohne Gerät.
//!
//! Die Engine meldet als Songposition den Tick des nächsten Frames, den sie rendert
//! (`Engine::position`). Gehört wird dieser Frame erst später:
//!
//! * die Engine selbst verspätet den Ausgang um `Engine::latency_samples` (Master Begrenzer,
//!   Insert Latenz),
//! * der Treiber spielt den Block erst `delay` nach dem Callback ab (cpal meldet das als
//!   Zeitstempel Differenz, [`StreamHealth::output_delay`](crate::bridge::StreamHealth)),
//! * die Position wird am Ende eines Blocks veröffentlicht: sie steht um einen ganzen Block
//!   weiter, als der Block, der gerade klingt. Seit dem Beginn des letzten Callbacks sind
//!   außerdem `since_block` Zeit vergangen, in der der Ton weitergelaufen ist.
//!
//! Damit klingt zum Zeitpunkt der Messung der Tick `Position - lag`, mit
//! `lag = Engine + Block + Treiber - seit_Blockbeginn`. Die Anzeige des Abspielkopfes und der
//! Latenzausgleich der Aufnahme brauchen dieselbe Zahl, deshalb steht sie nur hier.
//!
//! Annahmen: Der Treiber meldet `delay` ab dem Beginn des Callbacks (cpal: Wiedergabe minus
//! Callback Zeitstempel). Meldet er nichts, gilt ein Puffer als Ersatz (Doppelpuffer). Die
//! Eingabe Latenz des Geräts liegt unabhängig davon vor dem ersten Sample (siehe `record`).

use std::time::Duration;

use rustdaw_model::PPQ;

/// Zeitlage des Ausgabestreams zum Messzeitpunkt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutputTiming {
    /// Latenz der Engine in Frames (`Engine::latency_samples`).
    pub engine_frames: u32,
    /// Frames des letzten Blocks, 0 vor dem ersten.
    pub block_frames: u32,
    /// Ausgabe Latenz laut Treiber in Mikrosekunden, 0 ohne Angabe.
    pub delay_micros: u64,
    /// Puffer des geöffneten Streams in Frames, 0 unbekannt. Ersatz ohne `delay_micros`.
    pub buffer_frames: u32,
    /// Zeit seit dem Beginn des letzten Callbacks in Mikrosekunden, `None` vor dem ersten.
    pub since_block_micros: Option<u64>,
}

/// Frames in Mikrosekunden bei `rate` Hz, 0 bei Rate 0.
pub fn frames_to_micros(frames: u64, rate: u32) -> u64 {
    if rate == 0 {
        return 0;
    }
    u64::try_from(u128::from(frames) * 1_000_000 / u128::from(rate)).unwrap_or(u64::MAX)
}

/// Wie viele Mikrosekunden der Ton dem Stand der Engine Position hinterherläuft.
///
/// Ohne bisherigen Block (`since_block_micros` fehlt) ist nichts über die Lage im Block
/// bekannt: es zählt der ganze Block samt Treiber Latenz, der Wert ist dann nur eine Näherung.
pub fn output_lag_micros(t: &OutputTiming, rate: u32) -> u64 {
    let engine = frames_to_micros(u64::from(t.engine_frames), rate);
    let block = frames_to_micros(u64::from(t.block_frames), rate);
    let driver = if t.delay_micros > 0 {
        t.delay_micros
    } else {
        frames_to_micros(u64::from(t.buffer_frames), rate)
    };
    let in_flight = block.saturating_add(driver);
    // Mehr als die Strecke im Puffer kann nicht vergangen sein (stehender Stream): der Kopf
    // läuft nie der Position voraus.
    let elapsed = t.since_block_micros.unwrap_or(0).min(in_flight);
    engine.saturating_add(in_flight - elapsed)
}

/// Latenzausgleich einer Aufnahme: das erste Sample entstand `input_micros` vor dem Callback,
/// und was der Spieler dabei hörte, lag `lag_micros` hinter der Engine Position.
pub fn lead_micros(input_micros: u64, lag_micros: u64) -> u64 {
    input_micros.saturating_add(lag_micros)
}

/// Der Tick, der zu `lag_micros` vor `raw` gehört, bei `bpm` (konstantes Tempo wie bei der
/// Uhr des Abspielkopfes). Nie unter 0, ein unbrauchbares Tempo lässt `raw` unverändert.
pub fn heard_tick(raw: u64, lag_micros: u64, bpm: f32) -> u64 {
    if !bpm.is_finite() || bpm <= 0.0 {
        return raw;
    }
    let ticks = lag_micros as f64 * f64::from(bpm) * PPQ as f64 / 60_000_000.0;
    raw.saturating_sub(ticks.round() as u64)
}

/// Hält den angezeigten Tick während der Wiedergabe monoton.
///
/// Die Messung von Position und Blockbeginn ist nicht atomar: für Mikrosekunden pro Block
/// passen beide nicht zusammen und der Tick fällt kurz zurück. Solange die Engine Position
/// selbst nicht zurückspringt (Seek, Schleife, Stop), zeigt die Anzeige dann den letzten
/// Wert weiter. Nach einem Neubeginn (erster Wert, Rücksprung) beginnt die Anzeige bei der
/// Engine Position selbst: vor dem Start klingt nichts, der Kopf soll nicht hinter ihn fallen.
#[derive(Clone, Copy, Debug, Default)]
pub struct Monotonic {
    last: Option<(u64, u64)>,
}

impl Monotonic {
    /// Nimmt die Engine Position `raw` und den daraus gerechneten `shown` Tick und gibt den
    /// Tick zurück, der angezeigt wird.
    pub fn filter(&mut self, raw: u64, shown: u64) -> u64 {
        let out = match self.last {
            Some((last_raw, last_shown)) if raw >= last_raw => shown.max(last_shown),
            _ => raw,
        };
        self.last = Some((raw, out));
        out
    }

    /// Vergisst den letzten Wert (Stop, Seek, neuer Plan).
    pub fn reset(&mut self) {
        self.last = None;
    }
}

/// Dauer als Mikrosekunden, gekappt.
pub fn micros_of(d: Duration) -> u64 {
    u64::try_from(d.as_micros()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn timing(since: Option<u64>) -> OutputTiming {
        OutputTiming {
            engine_frames: 96,
            block_frames: 480,
            delay_micros: 5_000,
            buffer_frames: 480,
            since_block_micros: since,
        }
    }

    #[test]
    fn frames_convert_to_micros_and_survive_rate_zero() {
        assert_eq!(frames_to_micros(480, RATE), 10_000);
        assert_eq!(frames_to_micros(480, 0), 0);
        assert_eq!(frames_to_micros(u64::MAX, 1), u64::MAX);
    }

    #[test]
    fn lag_is_engine_plus_block_plus_driver_minus_time_in_block() {
        // 96 Frames = 2 ms, Block 10 ms, Treiber 5 ms.
        assert_eq!(output_lag_micros(&timing(Some(0)), RATE), 17_000);
        assert_eq!(output_lag_micros(&timing(Some(4_000)), RATE), 13_000);
    }

    #[test]
    fn the_lag_falls_with_time_in_the_block_so_the_head_moves_smoothly() {
        // Position springt je Block um 10 ms, der Lag fällt im gleichen Maß: die Differenz
        // aus Position und Lag ist über den Block konstant steigend (Ton läuft gleichmäßig).
        let at = |t_us: u64| output_lag_micros(&timing(Some(t_us)), RATE);
        let drop_over_block = at(0) - at(10_000);
        assert_eq!(drop_over_block, 10_000);
    }

    #[test]
    fn a_stalled_stream_never_lets_the_head_pass_the_position() {
        let lag = output_lag_micros(&timing(Some(10_000_000)), RATE);
        assert_eq!(lag, 2_000, "nur noch die Latenz der Engine");
    }

    #[test]
    fn without_a_driver_delay_the_buffer_stands_in() {
        let mut t = timing(Some(0));
        t.delay_micros = 0;
        assert_eq!(output_lag_micros(&t, RATE), 2_000 + 10_000 + 10_000);
        t.buffer_frames = 0;
        assert_eq!(output_lag_micros(&t, RATE), 2_000 + 10_000);
    }

    #[test]
    fn before_the_first_block_the_whole_path_counts() {
        let t = OutputTiming {
            engine_frames: 96,
            ..OutputTiming::default()
        };
        assert_eq!(output_lag_micros(&t, RATE), 2_000);
        assert_eq!(output_lag_micros(&timing(None), RATE), 17_000);
    }

    #[test]
    fn the_lead_adds_input_and_output_lag() {
        assert_eq!(lead_micros(3_000, 17_000), 20_000);
        assert_eq!(lead_micros(u64::MAX, 1), u64::MAX);
    }

    #[test]
    fn heard_tick_lags_by_the_converted_time() {
        // 120 BPM: ein Schlag 500 ms, 960 Ticks, also 1,92 Ticks je ms.
        assert_eq!(heard_tick(10_000, 100_000, 120.0), 10_000 - 192);
        assert_eq!(heard_tick(100, 1_000_000, 120.0), 0, "nie unter 0");
        assert_eq!(heard_tick(500, 10_000, f32::NAN), 500);
        assert_eq!(heard_tick(500, 10_000, 0.0), 500);
    }

    #[test]
    fn the_filter_hides_a_brief_step_back_but_follows_a_seek() {
        let mut m = Monotonic::default();
        // Erster Wert: Start bei der Position, nicht dahinter.
        assert_eq!(m.filter(1_000, 900), 1_000);
        assert_eq!(
            m.filter(1_100, 990),
            1_000,
            "bleibt, bis der Ton aufgeholt hat"
        );
        assert_eq!(m.filter(1_150, 1_040), 1_040);
        // Messfehler: gleiche Position, kleinerer Tick.
        assert_eq!(m.filter(1_150, 1_000), 1_040);
        assert_eq!(m.filter(1_200, 1_080), 1_080);
        // Seek zurück: Neubeginn bei der Position.
        assert_eq!(m.filter(200, 100), 200);
        m.reset();
        assert_eq!(m.filter(300, 50), 300);
    }
}
