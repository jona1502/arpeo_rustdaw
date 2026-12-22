//! Die Aufnahme zwischen Oberfläche, Stream Host und Schreiber (ADR 0027).
//!
//! Alles Blockierende (Gerät öffnen, Stream beenden, Datei schließen) läuft im Thread des
//! [`StreamHost`]. Die Oberfläche stößt nur an und holt später die fertigen Aufnahmen ab.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use rustdaw_engine::{MonitorInput, Motion, PositionReader};

use crate::bridge::StreamHealth;
use crate::input_channels::{Extractor, InputChannels};
use crate::latency::{OutputTiming, frames_to_micros, lead_micros, output_lag_micros};
use crate::record::{self, Format, Recording, StartMark};
use crate::stream_host::{InputCallback, StreamHost, open_input};

/// Eine beendete Aufnahme oder ihr Fehler.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Take {
    /// Die Datei, `None` bei einem Fehler.
    pub path: Option<PathBuf>,
    /// Songposition beim Start in Ticks.
    pub start_tick: u64,
    /// Latenzausgleich: um so viele Mikrosekunden früher soll der Clip beginnen.
    pub lead_micros: u64,
    /// So viele Mikrosekunden der Datei entstanden, bevor die Position lief (Vorzähler, Laden).
    /// `None`: sie lief während der Aufnahme nie.
    pub wait_micros: Option<u64>,
    /// Fehlertext, oder Hinweis auf verlorene Samples.
    pub note: Option<String>,
}

/// Frames, die der Extraktor im Callback auf einmal bearbeitet (der Puffer entsteht vorab,
/// größere Blöcke gehen in Stücken).
const EXTRACT_FRAMES: usize = 4096;

/// Größe des Rings in Samples: zwei Sekunden, genug für einen blockierten Schreiber.
pub fn ring_capacity(rate: u32, channels: u16) -> usize {
    (rate as usize).saturating_mul(usize::from(channels.max(1))) * 2
}

/// Der Hinweis zu einer beendeten Aufnahme: verlorene Samples und ein Fehler des Eingabestreams.
pub fn note_of(dropped: u64, stream_failed: bool) -> Option<String> {
    let mut parts = Vec::new();
    if dropped > 0 {
        parts.push(format!("{dropped} Samples verloren (Schreiber zu langsam)"));
    }
    if stream_failed {
        parts.push(
            "der Eingabestream meldete einen Fehler, die Aufnahme kann Lücken haben".to_owned(),
        );
    }
    (!parts.is_empty()).then(|| format!("Aufnahme: {}", parts.join(", ")))
}

/// Die Ausgabe, gegen die eine Aufnahme ihren Start misst: was der Spieler beim ersten
/// Eingabe Callback hörte, lag [`crate::latency::output_lag_micros`] hinter der Engine Position.
/// Klonbar und `Send`, der Audio Thread liest nur Atomics.
#[derive(Clone, Debug, Default)]
pub struct OutputClock {
    /// Zustand des Ausgabestreams, `None` ohne Stream.
    pub health: Option<Arc<StreamHealth>>,
    /// Latenz der Engine in Frames.
    pub engine_frames: u32,
    /// Puffer des geöffneten Streams in Frames, 0 unbekannt.
    pub buffer_frames: u32,
    /// Rate der Engine in Hz.
    pub rate: u32,
}

impl OutputClock {
    /// Der Lag jetzt in Mikrosekunden. Wartefrei, auch im Audio Thread.
    pub fn lag_micros(&self) -> u64 {
        let timing = match &self.health {
            Some(h) => h.output_timing(self.engine_frames, self.buffer_frames),
            None => OutputTiming {
                engine_frames: self.engine_frames,
                buffer_frames: self.buffer_frames,
                ..OutputTiming::default()
            },
        };
        output_lag_micros(&timing, self.rate)
    }
}

/// Liest die Songposition im Audio Thread: ein paar Versuche, falls die Engine gerade
/// schreibt (jeder Versuch wartet nicht). Ein einzelner Fehlversuch ließe sonst den Start auf
/// den Rückfall fallen, der um die Zeit des Öffnens daneben liegt.
pub fn read_motion_bounded(position: &PositionReader) -> Option<Motion> {
    (0..8).find_map(|_| position.try_motion())
}

/// Der Eingang des Monitorings, ausgeliehen an den Eingabe Callback. Beim Fallenlassen (der
/// Stream endet im Thread des Hosts) geht er zurück in den Platz, damit der nächste Stream ihn
/// wieder bekommt.
pub struct MonitorLoan {
    input: Option<MonitorInput>,
    channels: usize,
    slot: MonitorSlot,
}

pub use crate::bridge::MonitorSlot;

impl MonitorLoan {
    /// Nimmt den Eingang aus dem Platz, `None` wenn keiner da ist (schon ausgeliehen oder die
    /// Engine hat keinen). Nur im Thread des Hosts, nie im Audio Thread.
    pub fn take(slot: &MonitorSlot, channels: u16) -> Option<Self> {
        let input = slot.lock().ok()?.take()?;
        Some(Self {
            input: Some(input),
            channels: usize::from(channels).max(1),
            slot: Arc::clone(slot),
        })
    }

    /// Stellt die Kanalzahl der Blöcke ein, die [`Self::push`] bekommt (1 oder 2 nach der
    /// Kanalwahl, ein Kanal geht auf beide Seiten).
    pub fn set_channels(&mut self, channels: u16) {
        self.channels = usize::from(channels).max(1);
    }

    /// Reicht einen Block des Eingabegeräts an die Engine. Audio Thread: ohne Sperre.
    pub fn push(&mut self, data: &[f32]) {
        if let Some(input) = &mut self.input {
            input.push(data, self.channels);
        }
    }
}

impl Drop for MonitorLoan {
    fn drop(&mut self) {
        // Hat inzwischen eine neue Engine ihren Eingang eingehängt, gilt der und dieser ist
        // veraltet: er wird nicht zurückgelegt.
        if let Some(input) = self.input.take()
            && let Ok(mut slot) = self.slot.lock()
            && slot.is_none()
        {
            *slot = Some(input);
        }
    }
}

/// Was mit dem Stream nur zum Mithören zu tun ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonitorStream {
    /// Nichts.
    Keep,
    /// Öffnen.
    Open,
    /// Schließen.
    Close,
    /// Mit der neuen Wahl neu öffnen.
    Reopen,
}

/// Entscheidet über den Stream nur zum Mithören: während einer Aufnahme liefert deren Stream
/// den Eingang, sonst läuft einer genau dann, wenn eine Spur überwacht wird.
/// `stale` heißt, der offene Stream läuft mit einer anderen Wahl als der aktuellen.
pub fn monitor_stream(recording: bool, wanted: bool, open: bool, stale: bool) -> MonitorStream {
    match (recording, wanted, open) {
        (true, _, true) => MonitorStream::Close,
        (false, true, false) => MonitorStream::Open,
        (false, true, true) if stale => MonitorStream::Reopen,
        (false, false, true) => MonitorStream::Close,
        _ => MonitorStream::Keep,
    }
}

/// Womit ein Stream nur zum Mithören geöffnet wurde. Ändert sich etwas davon, muss er neu
/// geöffnet werden.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorKey {
    /// Eingabegerät, `None` ist der Systemstandard.
    pub input: Option<String>,
    /// Gewählte Eingangskanäle.
    pub channels: Option<InputChannels>,
    /// Rate der Engine.
    pub rate: u32,
    /// Welche Engine gerade am Eingang hängt (zählt bei jedem Wechsel hoch).
    pub generation: u32,
}

/// Die [`Take`] zu einem Ergebnis des Schreibers.
pub fn take_of(
    result: Result<record::Finished, String>,
    start_tick: u64,
    stream_failed: bool,
) -> Take {
    match result {
        Ok(done) => Take {
            path: Some(done.path),
            start_tick,
            lead_micros: 0,
            wait_micros: Some(0),
            note: note_of(done.dropped, stream_failed),
        },
        Err(err) => Take {
            path: None,
            start_tick,
            lead_micros: 0,
            wait_micros: Some(0),
            note: Some(err),
        },
    }
}

/// Ein Callback des Eingangs vor dem Schreiben: hält beim ersten Start und Latenz fest und
/// beobachtet die Position, bis sie läuft (Vorzähler, ladende Dateien). `true`, sobald dafür
/// nichts mehr zu tun ist. Audio Thread: nur Atomics, ohne Warten.
pub fn mark_input(
    mark: &StartMark,
    position: &PositionReader,
    input_micros: u64,
    clock: &OutputClock,
) -> bool {
    let motion = read_motion_bounded(position);
    let done = motion.is_some_and(|m| mark.observe(m));
    // Nur beim ersten Mal: Latenz von Eingang und Ausgabe zum Anfang der Datei.
    if !mark.is_set() {
        mark.set_once(motion.map(|m| m.tick), input_micros, clock.lag_micros());
    }
    done
}

/// Die [`Take`] einer beendeten Aufnahme mit dem, was der erste Callback und die Beobachtung der
/// Position festgehalten haben.
pub fn finish_take(
    result: Result<record::Finished, String>,
    mark: &StartMark,
    fallback_tick: u64,
    clock: &OutputClock,
    stream_failed: bool,
) -> Take {
    let mut take = take_of(result, fallback_tick, stream_failed);
    take.start_tick = mark.tick().unwrap_or(fallback_tick);
    take.lead_micros = lead_micros(
        mark.input_micros(),
        mark.lag_micros().unwrap_or_else(|| clock.lag_micros()),
    );
    take.wait_micros = mark
        .waited_frames()
        .map(|frames| frames_to_micros(frames, clock.rate));
    take
}

/// Neue Spitzenwerte der laufenden Aufnahme für die Anzeige (ADR 0027, Nachtrag Live Clip).
#[derive(Clone, Debug, PartialEq)]
pub struct LiveBatch {
    /// Songposition des ersten Callbacks in Ticks (ohne Latenzausgleich).
    pub start_tick: u64,
    /// Um so viele Mikrosekunden beginnt der Clip früher (wie bei [`Take::lead_micros`]).
    pub lead_micros: u64,
    /// Wie [`Take::wait_micros`], `None`, solange die Position noch nicht lief.
    pub wait_micros: Option<u64>,
    /// Rate der Datei.
    pub sample_rate: u32,
    /// Frames je Paar.
    pub frames_per_peak: u32,
    /// Die neuen Paare (Minimum, Maximum) seit dem letzten Abruf.
    pub peaks: Vec<(f32, f32)>,
    /// Paare, die verloren gingen, weil die Oberfläche zu spät kam.
    pub lost: u64,
}

/// Holt die neuen Spitzen von `recording`. `None`, solange der erste Eingabe Callback noch keine
/// Startposition abgelegt hat (dann gibt es auch noch keine Frames). Nur im Thread der
/// Oberfläche, nie im Audio Thread.
pub fn collect_live(
    recording: &mut Recording,
    mark: &StartMark,
    fallback_tick: u64,
    fallback_lag_micros: u64,
    engine_rate: u32,
) -> Option<LiveBatch> {
    if !mark.is_set() {
        return None;
    }
    let rate = recording.format().sample_rate;
    let mut peaks = Vec::new();
    let lost = recording.drain_peaks(&mut peaks);
    Some(LiveBatch {
        start_tick: mark.tick().unwrap_or(fallback_tick),
        lead_micros: lead_micros(
            mark.input_micros(),
            mark.lag_micros().unwrap_or(fallback_lag_micros),
        ),
        wait_micros: mark
            .waited_frames()
            .map(|frames| frames_to_micros(frames, engine_rate)),
        sample_rate: rate,
        frames_per_peak: crate::live_peaks::FRAMES_PER_PEAK as u32,
        peaks: peaks.into_iter().map(|p| (p.min, p.max)).collect(),
        lost,
    })
}

/// Zustand der Aufnahme auf der Seite der Oberfläche.
pub struct RecordPort {
    /// Die laufende Aufnahme: Startposition beim Auftrag (gilt, wenn der erste Callback keine
    /// Position lesen konnte), die Uhr der Ausgabe (Rückfall für den Lag) und die Position.
    active: Option<(u64, OutputClock, PositionReader)>,
    /// Vom ersten Eingabe Callback gefüllt (Position und Eingabe Latenz).
    mark: Arc<StartMark>,
    /// Der Eingang des Monitorings, wenn kein Stream ihn hat (ADR 0027).
    monitor: MonitorSlot,
    /// Ob ein Stream nur zum Mithören angefordert ist.
    monitor_open: Option<MonitorKey>,
    /// Die laufende Aufnahme, vom Start Auftrag gefüllt, vom Stopp Auftrag geleert.
    shared: Arc<Mutex<Option<Recording>>>,
    /// Vom Fehler Callback des Eingabestreams gesetzt, ein Atomic, damit der Callback weder
    /// sperrt noch allokiert.
    failed: Arc<AtomicBool>,
    done_tx: Sender<Take>,
    done: Receiver<Take>,
}

impl Default for RecordPort {
    fn default() -> Self {
        let (done_tx, done) = channel();
        Self {
            active: None,
            mark: Arc::default(),
            monitor: Arc::default(),
            monitor_open: None,
            shared: Arc::default(),
            failed: Arc::default(),
            done_tx,
            done,
        }
    }
}

impl RecordPort {
    /// Ein Port, der den Eingang des Monitorings aus `monitor` leiht.
    pub fn with_monitor(monitor: MonitorSlot) -> Self {
        Self {
            monitor,
            ..Self::default()
        }
    }

    /// Öffnet oder schließt den Stream nur zum Mithören, je nachdem ob eine Spur überwacht wird
    /// (`wanted`). Während einer Aufnahme liefert deren Stream den Eingang. Nach `stop` noch
    /// einmal aufrufen, damit das Mithören weiterläuft.
    pub fn sync_monitor(&mut self, host: &StreamHost, key: MonitorKey, wanted: bool) {
        let stale = self.monitor_open.as_ref().is_some_and(|open| *open != key);
        match monitor_stream(
            self.active.is_some(),
            wanted,
            self.monitor_open.is_some(),
            stale,
        ) {
            MonitorStream::Keep => {}
            MonitorStream::Close => {
                self.monitor_open = None;
                host.run(|slot| slot.stop_input());
            }
            MonitorStream::Open | MonitorStream::Reopen => {
                let MonitorKey {
                    input,
                    channels,
                    rate,
                    ..
                } = key.clone();
                self.monitor_open = Some(key);
                let monitor = Arc::clone(&self.monitor);
                host.run(move |slot| {
                    slot.stop_input();
                    let make = |actual: u32, device_channels: u16, sel: InputChannels| {
                        let loan = (actual == rate)
                            .then(|| MonitorLoan::take(&monitor, sel.out_channels()))
                            .flatten();
                        let callback: InputCallback = match loan {
                            Some(mut loan) => {
                                let mut extract =
                                    Extractor::new(sel, device_channels, EXTRACT_FRAMES);
                                Box::new(move |data, _| {
                                    extract.for_each_block(data, |block| loan.push(block));
                                })
                            }
                            None => Box::new(|_, _| {}),
                        };
                        (callback, ())
                    };
                    // Ein Fehler beim Öffnen lässt das Mithören still: es gibt keine Datei, die
                    // scheitern könnte, und der nächste Schalter versucht es erneut.
                    if let Ok((stream, ())) =
                        open_input(input.as_deref(), Some(rate), channels, make, |_| {})
                    {
                        slot.set_input(stream);
                    }
                });
            }
        }
    }

    /// Beginnt eine Aufnahme vom Gerät `input` (`None` ist der Standard). Läuft schon eine,
    /// passiert nichts.
    ///
    /// `position` ist die Songposition der Engine: der erste Eingabe Callback liest sie (nur
    /// Atomics) und legt sie als Start ab, `start_tick` gilt nur als Rückfall. `output_frames`
    /// ist die Ausgabe Latenz der Engine in Frames.
    pub fn start(
        &mut self,
        host: &StreamHost,
        input: Option<String>,
        channels: Option<InputChannels>,
        rate: u32,
        (start_tick, position): (u64, PositionReader),
        clock: OutputClock,
    ) {
        if self.active.is_some() {
            return;
        }
        self.active = Some((start_tick, clock.clone(), position.clone()));
        self.monitor_open = None;
        let monitor = Arc::clone(&self.monitor);
        self.mark = Arc::default();
        let mark = Arc::clone(&self.mark);
        self.failed.store(false, Ordering::Relaxed);
        let failed = Arc::clone(&self.failed);
        let shared = Arc::clone(&self.shared);
        let done = self.done_tx.clone();
        host.run(move |slot| {
            // Ein Stream nur zum Mithören weicht, er gibt den Eingang des Monitorings zurück.
            slot.stop_input();
            let fail = |why: String| {
                let _ = done.send(take_of(Err(why), start_tick, false));
            };
            let Some(dir) = record::default_dir() else {
                return fail("kein Ordner für Aufnahmen (HOME fehlt)".to_owned());
            };
            if let Err(e) = std::fs::create_dir_all(&dir) {
                return fail(format!("{}: {e}", dir.display()));
            }
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let path = record::unique_path(&dir, secs);
            let make = |actual_rate: u32, device_channels: u16, sel: InputChannels| {
                // Die Datei und der Ring haben die Kanäle der Wahl, nicht die des Geräts.
                let out_channels = sel.out_channels();
                let format = Format {
                    channels: out_channels,
                    sample_rate: actual_rate,
                };
                let capacity = ring_capacity(actual_rate, out_channels);
                match record::start(&path, format, capacity) {
                    Ok((mut sink, recording)) => {
                        let mut loan = (actual_rate == rate)
                            .then(|| MonitorLoan::take(&monitor, out_channels))
                            .flatten();
                        let mut extract = Extractor::new(sel, device_channels, EXTRACT_FRAMES);
                        let mut waiting = true;
                        // Audio Thread: ein Atomic Lesen und Schreiben, nichts weiter.
                        let callback: InputCallback = Box::new(move |data, latency| {
                            if waiting {
                                let micros = latency.map_or(0, |d| d.as_micros() as u64);
                                waiting = !mark_input(&mark, &position, micros, &clock);
                            }
                            extract.for_each_block(data, |block| {
                                sink.push(block);
                                if let Some(loan) = &mut loan {
                                    loan.push(block);
                                }
                            });
                        });
                        (callback, Some(recording))
                    }
                    Err(_) => (Box::new(|_: &[f32], _| {}) as InputCallback, None),
                }
            };
            // Der Fehler Callback setzt nur ein Flag (kein Text, keine Sperre). Die Oberfläche
            // meldet es mit der fertigen Aufnahme, die Datei enthält, was ankam.
            let on_error = move |_err: cpal::Error| failed.store(true, Ordering::Relaxed);
            match open_input(input.as_deref(), Some(rate), channels, make, on_error) {
                Ok((stream, Some(recording))) => {
                    slot.set_input(stream);
                    if let Ok(mut guard) = shared.lock() {
                        *guard = Some(recording);
                    }
                }
                Ok((_, None)) => fail(format!("{}: Datei nicht anlegbar", path.display())),
                Err(why) => fail(why),
            }
        });
    }

    /// Beendet die laufende Aufnahme. Das Ergebnis kommt über [`Self::take`].
    pub fn stop(&mut self, host: &StreamHost) {
        let Some((start_tick, clock, position)) = self.active.take() else {
            return;
        };
        // Jetzt gelesen, bevor ein Stop die Engine anhält: lief sie erst nach dem letzten
        // Callback los, zählt das noch.
        let at_stop = read_motion_bounded(&position);
        let mark = Arc::clone(&self.mark);
        let shared = Arc::clone(&self.shared);
        let failed = Arc::clone(&self.failed);
        let done = self.done_tx.clone();
        host.run(move |slot| {
            // Erst der Stream, dann der Schreiber: kein Block geht nach dem Abschluss verloren.
            slot.stop_input();
            // Ohne Stream gibt es nur noch diesen Schreiber der Marke.
            if let Some(motion) = at_stop
                && mark.is_set()
            {
                mark.observe(motion);
            }
            let recording = shared.lock().ok().and_then(|mut g| g.take());
            if let Some(recording) = recording {
                let take = finish_take(
                    recording.finish(),
                    &mark,
                    start_tick,
                    &clock,
                    failed.load(Ordering::Relaxed),
                );
                let _ = done.send(take);
            }
        });
    }

    /// Die seit dem letzten Aufruf neu berechneten Spitzen der laufenden Aufnahme. `None` ohne
    /// Aufnahme, vor dem ersten Callback und wenn der Schreiber gerade angelegt wird.
    pub fn poll_live(&mut self) -> Option<LiveBatch> {
        let (start_tick, clock, _) = self.active.as_ref()?;
        let mut guard = self.shared.try_lock().ok()?;
        collect_live(
            guard.as_mut()?,
            &self.mark,
            *start_tick,
            clock.lag_micros(),
            clock.rate,
        )
    }

    /// Die seit dem letzten Aufruf beendeten Aufnahmen.
    pub fn take(&mut self) -> Vec<Take> {
        self.done.try_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_peaks_wait_for_the_first_callback_then_carry_start_and_lead() {
        use crate::live_peaks::FRAMES_PER_PEAK;
        let dir = std::env::temp_dir().join(format!("arpeo-live-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fmt = Format {
            channels: 1,
            sample_rate: 48_000,
        };
        let (mut sink, mut rec) = record::start(&dir.join("l.wav"), fmt, 1 << 16).unwrap();
        let mark = StartMark::default();
        assert_eq!(collect_live(&mut rec, &mark, 77, 480, 48_000), None);
        mark.set_once(Some(960), 3_000, 10_000);
        sink.push(&vec![0.5; FRAMES_PER_PEAK * 2]);
        let mut peaks = Vec::new();
        for _ in 0..400 {
            let b = collect_live(&mut rec, &mark, 77, 480, 48_000).unwrap();
            assert_eq!(b.start_tick, 960);
            assert_eq!(b.lead_micros, 13_000);
            assert_eq!((b.sample_rate, b.frames_per_peak), (48_000, 256));
            peaks.extend(b.peaks);
            if peaks.len() >= 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(peaks, [(0.5, 0.5), (0.5, 0.5)]);
        // Ohne lesbare Position gilt der Rückfall.
        let blind = StartMark::default();
        blind.set_once(None, 0, 0);
        assert_eq!(
            collect_live(&mut rec, &blind, 77, 0, 48_000)
                .unwrap()
                .start_tick,
            77
        );
        rec.finish().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_output_clock_without_a_stream_knows_only_the_engine_latency() {
        let clock = OutputClock {
            health: None,
            engine_frames: 96,
            buffer_frames: 0,
            rate: 48_000,
        };
        assert_eq!(clock.lag_micros(), 2_000);
    }

    #[test]
    fn the_output_clock_uses_the_measured_driver_delay_and_block() {
        let health = Arc::new(StreamHealth::default());
        health.begin_block();
        health.note_block(480, Some(std::time::Duration::from_millis(5)));
        let clock = OutputClock {
            health: Some(health),
            engine_frames: 96,
            // Der geöffnete Puffer zählt nicht, wenn der Treiber seine Latenz nennt.
            buffer_frames: 4_800,
            rate: 48_000,
        };
        let lag = clock.lag_micros();
        // 2 ms Engine + 10 ms Block + 5 ms Treiber, abzüglich der Zeit seit dem Blockbeginn.
        assert!((2_000..=17_000).contains(&lag), "{lag}");
        assert!(lag > 2_000 + 10_000, "der Test läuft keine 5 ms: {lag}");
    }

    #[test]
    fn the_position_read_retries_a_busy_writer_a_few_times() {
        let (_engine, _tx) = rustdaw_engine::demo_engine(48_000.0);
        let reader = _engine.position();
        assert_eq!(read_motion_bounded(&reader).map(|m| m.tick), Some(0));
    }

    #[test]
    fn the_monitor_stream_runs_only_while_wanted_and_not_recording() {
        use MonitorStream::*;
        assert_eq!(monitor_stream(false, true, false, false), Open);
        assert_eq!(monitor_stream(false, true, true, false), Keep);
        assert_eq!(monitor_stream(false, false, true, false), Close);
        assert_eq!(monitor_stream(false, false, false, false), Keep);
        // Die Aufnahme übernimmt: ein offener Mithör Stream muss weichen.
        assert_eq!(monitor_stream(true, true, true, false), Close);
        assert_eq!(monitor_stream(true, true, false, false), Keep);
    }

    #[test]
    fn a_changed_choice_reopens_an_open_monitor_stream() {
        use MonitorStream::*;
        assert_eq!(monitor_stream(false, true, true, true), Reopen);
        // Ohne offenen Stream, ohne Wunsch oder während der Aufnahme gibt es nichts neu zu öffnen.
        assert_eq!(monitor_stream(false, true, false, true), Open);
        assert_eq!(monitor_stream(false, false, true, true), Close);
        assert_eq!(monitor_stream(false, false, false, true), Keep);
        assert_eq!(monitor_stream(true, true, true, true), Close);
    }

    #[test]
    fn a_stale_loan_does_not_overwrite_the_input_of_a_newer_engine() {
        use rustdaw_engine::{Command, PLAN_FADE_FRAMES, Plan, PlanTrack, TempoTable};
        const SR: u32 = 48_000;
        let (mut old, _old_tx) = rustdaw_engine::demo_engine(SR as f32);
        let (old_input, _old_ctl) = old.take_monitor().unwrap();
        let slot: MonitorSlot = Arc::new(Mutex::new(Some(old_input)));
        let stale = MonitorLoan::take(&slot, 2).unwrap();
        // Eine neue Engine hängt ihren Eingang ein, während der alte Stream noch läuft.
        let (mut fresh, mut tx) = rustdaw_engine::demo_engine(SR as f32);
        let (fresh_input, ctl) = fresh.take_monitor().unwrap();
        *slot.lock().unwrap() = Some(fresh_input);
        drop(stale);
        tx.send(Command::SetMaster(1.0)).unwrap();
        let mut plan = Plan::new(1, SR);
        plan.tempo = TempoTable::constant(1.0);
        plan.tracks = vec![PlanTrack::default()];
        tx.set_plan(Box::new(plan)).unwrap();
        let mut out = vec![0.0f32; 2 * (fresh.latency_samples() + PLAN_FADE_FRAMES as usize + 64)];
        fresh.render(&mut out);
        ctl.set_track(0, true);
        let mut loan = MonitorLoan::take(&slot, 2).unwrap();
        let mut last = 0.0;
        for _ in 0..12 {
            loan.push(&[0.3; 512]);
            let mut out = vec![0.0f32; 2 * 256];
            fresh.render(&mut out);
            last = out[2 * 255];
        }
        assert!(last > 0.1, "der Eingang der neuen Engine blieb: {last}");
    }

    #[test]
    fn the_loan_takes_the_input_and_gives_it_back_when_dropped() {
        let (mut engine, _tx) = rustdaw_engine::demo_engine(48_000.0);
        let (input, ctl) = engine.take_monitor().unwrap();
        let slot: MonitorSlot = Arc::new(Mutex::new(Some(input)));
        let loan = MonitorLoan::take(&slot, 2).expect("Eingang da");
        assert!(slot.lock().unwrap().is_none());
        assert!(MonitorLoan::take(&slot, 2).is_none(), "nur einmal");
        drop(loan);
        assert!(slot.lock().unwrap().is_some());
        // Ein Block geht in den Ring, sobald eine Spur überwacht wird.
        ctl.set_track(0, true);
        let mut loan = MonitorLoan::take(&slot, 1).unwrap();
        loan.push(&[0.5; 100]);
        let mut out = vec![0.0f32; 2 * 600];
        engine.render(&mut out);
        assert_eq!(
            ctl.stats().underrun,
            0,
            "kein Mangel, es wurde nichts verlangt ohne Plan"
        );
    }

    /// Rendert eine Engine mit überwachter Spur 0, deren Eingang `feed` je Block füllt, und
    /// liefert die letzten Ausgabe Frames.
    fn monitor_output(feed: impl Fn(&mut MonitorLoan)) -> [f32; 2] {
        use rustdaw_engine::{Command, PLAN_FADE_FRAMES, Plan, PlanTrack, TempoTable};
        const SR: u32 = 48_000;
        let (mut engine, mut tx) = rustdaw_engine::demo_engine(SR as f32);
        let (input, ctl) = engine.take_monitor().unwrap();
        let slot: MonitorSlot = Arc::new(Mutex::new(Some(input)));
        tx.send(Command::SetMaster(1.0)).unwrap();
        let mut plan = Plan::new(1, SR);
        plan.tempo = TempoTable::constant(1.0);
        plan.tracks = vec![PlanTrack::default()];
        tx.set_plan(Box::new(plan)).unwrap();
        let mut out = vec![0.0f32; 2 * (engine.latency_samples() + PLAN_FADE_FRAMES as usize + 64)];
        engine.render(&mut out);
        ctl.set_track(0, true);
        let mut loan = MonitorLoan::take(&slot, 2).unwrap();
        let mut last = [0.0; 2];
        for _ in 0..12 {
            feed(&mut loan);
            let mut out = vec![0.0f32; 2 * 256];
            engine.render(&mut out);
            last = [out[2 * 255], out[2 * 255 + 1]];
        }
        last
    }

    #[test]
    fn a_mono_selection_is_monitored_in_both_ears() {
        use crate::input_channels::{Extractor, InputChannels};
        // Zweikanaliges Gerät: Eingang 1 ist stumm, das Mikro liegt auf Eingang 2.
        let device: Vec<f32> = (0..256).flat_map(|_| [0.0, 0.3]).collect();
        let out = monitor_output(|loan| {
            let mut ex = Extractor::new(InputChannels::Mono(1), 2, 512);
            loan.set_channels(ex.out_channels());
            ex.for_each_block(&device, |b| loan.push(b));
        });
        assert!(out[0] > 0.1, "links hört das Mikro: {out:?}");
        assert!(
            (out[0] - out[1]).abs() < 1e-6,
            "beide Seiten gleich: {out:?}"
        );
    }

    #[test]
    fn a_stereo_selection_keeps_the_sides_apart() {
        use crate::input_channels::{Extractor, InputChannels};
        let device: Vec<f32> = (0..256).flat_map(|_| [0.3, 0.0]).collect();
        let out = monitor_output(|loan| {
            let mut ex = Extractor::new(InputChannels::Stereo(0), 2, 512);
            loan.set_channels(ex.out_channels());
            ex.for_each_block(&device, |b| loan.push(b));
        });
        assert!(out[0] > 0.1 && out[1].abs() < 1e-6, "{out:?}");
    }

    #[test]
    fn the_ring_holds_two_seconds() {
        assert_eq!(ring_capacity(48_000, 2), 192_000);
        assert_eq!(ring_capacity(44_100, 0), 88_200);
    }

    #[test]
    fn a_finished_take_notes_lost_samples_and_a_failure_has_no_path() {
        let ok = record::Finished {
            path: "/r/a.wav".into(),
            frames: 10,
            dropped: 0,
        };
        let take = take_of(Ok(ok), 960, false);
        assert_eq!(take.path, Some(PathBuf::from("/r/a.wav")));
        assert_eq!((take.start_tick, take.note), (960, None));
        let lossy = record::Finished {
            path: "/r/b.wav".into(),
            frames: 10,
            dropped: 5,
        };
        assert!(take_of(Ok(lossy), 0, false).note.unwrap().contains('5'));
        let failed = take_of(Err("kaputt".into()), 7, false);
        assert_eq!(
            (failed.path, failed.note.as_deref()),
            (None, Some("kaputt"))
        );
    }

    #[test]
    fn the_note_names_lost_samples_and_a_stream_error() {
        assert_eq!(note_of(0, false), None);
        assert!(note_of(5, false).unwrap().contains("5 Samples"));
        let failed = note_of(0, true).unwrap();
        assert!(failed.contains("Eingabestream"), "{failed}");
        let both = note_of(5, true).unwrap();
        assert!(both.contains("5 Samples") && both.contains("Eingabestream"));
    }

    #[test]
    fn a_take_carries_the_stream_error_in_its_note() {
        let ok = record::Finished {
            path: "/r/a.wav".into(),
            frames: 10,
            dropped: 0,
        };
        assert!(take_of(Ok(ok), 0, true).note.is_some());
    }

    #[test]
    fn stop_without_start_does_nothing() {
        let host = StreamHost::spawn();
        let mut port = RecordPort::default();
        port.stop(&host);
        assert!(port.take().is_empty());
    }
}
