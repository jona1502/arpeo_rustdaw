//! Brücke zwischen den Protokolltypen der Oberfläche und der heutigen Engine.
//!
//! Die Engine spricht ihr eigenes `engine::Command` über eine rtrb Warteschlange. Bis Spur A
//! sie auf `rustdaw-protocol` umstellt, übersetzt dieses Modul in beide Richtungen: Befehle
//! gehen an die Engine, ihre Pegelbank kommt als [`Event::Level`] zurück ([`meter_events`]).
//!
//! Der Kern (`translate`, `meter_events`, `render_block`, [`BridgeCore`]) braucht weder cpal
//! noch die Oberfläche und ist deshalb ohne Soundkarte testbar.

#[cfg(feature = "audio")]
use std::cell::RefCell;
use std::collections::VecDeque;
#[cfg(feature = "audio")]
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

#[cfg(feature = "audio")]
use rustdaw_engine::enable_ftz_daz;
use rustdaw_engine::{
    AnalysisTap, Command as EngineCommand, CommandSender, Engine, InsertKind, InsertTarget,
    LatencyReader, LiveNote, LiveNoteInput, MasterTap, MeterReader, MeterReading, MonitorControl,
    MonitorInput, Motion, PitchReading, PositionReader, ReductionReader, SongPosition, demo_engine,
};
use rustdaw_model::{ParamId, TrackId};
use rustdaw_protocol::{Command, Event, Level, MeterTarget};

#[cfg(feature = "audio")]
use crate::audio_conf::AudioConf;
use crate::capture::{CaptureWorker, Saved};
use crate::input_channels::InputChannels;
use crate::insert_params::switches_latency;
use crate::insert_sync::Hold;
use crate::latency::frames_to_micros;
use crate::loudness::{LoudnessReader, LoudnessReport, LoudnessWorker};
use crate::midi_input::{MidiBackend, MidiHub, NoMidi};
use crate::plan_link::PlanInbox;
use crate::record::StartMark;
use crate::spectrum_port::{Spectrum, SpectrumPort};
#[cfg(feature = "audio")]
use crate::stream_host::{Callback, Opened, StreamHost, StreamPlan, open_output};

/// Kleinstes Tempo, das die Engine annimmt.
pub const BPM_MIN: f32 = 20.0;
/// Größtes Tempo, das die Engine annimmt.
pub const BPM_MAX: f32 = 400.0;
/// Tempo, mit dem die Engine startet (`Engine::new` kennt keinen Zugriff darauf).
pub const ENGINE_DEFAULT_BPM: f32 = 120.0;
/// Frames, die der Zwischenpuffer für Geräte mit anderer Kanalzahl als 2 fasst.
pub const SCRATCH_FRAMES: usize = 1024;
/// Länge des Zwischenpuffers in Samples (Stereo).
pub const SCRATCH_LEN: usize = 2 * SCRATCH_FRAMES;

/// Reserviert für die Master Lautstärke, dieselbe Id wie `rustdaw_ui::link::MASTER_VOLUME`.
///
/// `app` kennt `ui` nur hinter dem Feature `gui`, deshalb steht die Id hier noch einmal. Ein
/// Test hinter `gui` prüft, dass beide übereinstimmen.
pub const MASTER_VOLUME: ParamId = ParamId(u32::MAX - 1);
/// Kleinste Master Verstärkung (Stille).
pub const MASTER_GAIN_MIN: f32 = 0.0;
/// Größte Master Verstärkung, etwa +6 dB.
pub const MASTER_GAIN_MAX: f32 = 2.0;
/// Dauer der Rampe zu einer neuen Master Verstärkung in Sekunden.
pub const GAIN_RAMP_SECS: f32 = 0.015;
/// Kürzester Abstand zweier [`Event::Position`] Meldungen, etwa 60 pro Sekunde (ADR 0019).
pub const POSITION_INTERVAL: std::time::Duration = std::time::Duration::from_millis(16);

/// So lange darf ein Stream nach einem Fehler ohne neuen Block bleiben, bevor die Ausgabe
/// neu gestartet wird (siehe [`StallWatch`]).
pub const STALL_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(500);

/// Längste Rampe in Frames, damit eine absurde Abtastrate die Rampe nicht endlos macht.
const MAX_RAMP_FRAMES: u32 = 1 << 20;

/// Master Verstärkung, geteilt zwischen Oberfläche und Audio Callback.
///
/// Ein `f32` als Bits in einem `AtomicU32` (Relaxed, der Wert steht für sich). Nur der
/// Oberflächen Thread schreibt ([`BridgeCore::send`]), der Audio Callback liest. Das ist die
/// Zielverstärkung, die Glättung gegen Zipper Geräusche macht [`GainSmoother`] im Callback.
#[derive(Debug)]
pub struct MasterGain(AtomicU32);

impl MasterGain {
    /// Verstärkung 1.0, also unverändert.
    pub fn new() -> Self {
        Self(AtomicU32::new(1.0f32.to_bits()))
    }

    /// Setzt die Verstärkung, geklemmt auf [`MASTER_GAIN_MIN`] bis [`MASTER_GAIN_MAX`].
    /// NaN wird ignoriert und lässt den alten Wert stehen.
    pub fn set(&self, gain: f32) {
        if gain.is_nan() {
            return;
        }
        let gain = gain.clamp(MASTER_GAIN_MIN, MASTER_GAIN_MAX);
        self.0.store(gain.to_bits(), Ordering::Relaxed);
    }

    /// Die aktuelle Zielverstärkung, immer endlich und in 0.0 bis 2.0.
    ///
    /// Audio Thread: ein Atomic Load, nichts weiter.
    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

impl Default for MasterGain {
    fn default() -> Self {
        Self::new()
    }
}

/// Glättet Sprünge der Verstärkung mit einer linearen Rampe von [`GAIN_RAMP_SECS`].
///
/// Ein neues Ziel startet die Rampe beim aktuellen Wert, ein Ziel mitten in einer Rampe springt
/// also nicht. Die Rampe endet genau auf dem Ziel, ohne Rest wie bei einem Tiefpass. Steht die
/// Verstärkung auf 1.0 und ist nichts im Gang, bleibt der Block bitgenau unverändert.
///
/// Audio Thread: nur Arithmetik auf Feldern, keine Allokation, keine Sperre, kein Index.
#[derive(Debug, Clone)]
pub struct GainSmoother {
    current: f32,
    target: f32,
    /// Wert bei Rampenbeginn.
    start: f32,
    /// Frames der Rampe, mindestens 1.
    ramp_len: u32,
    /// Kehrwert von `ramp_len`, vorab gerechnet, damit im Block nicht geteilt wird.
    inv_ramp: f32,
    /// Frames seit Rampenbeginn, `None` ohne laufende Rampe.
    elapsed: Option<u32>,
}

impl GainSmoother {
    /// Glätter mit Verstärkung 1.0 für die gegebene Abtastrate.
    ///
    /// Eine unbrauchbare Abtastrate (0, negativ, NaN) ergibt eine Rampe von einem Frame.
    pub fn new(sample_rate: f32) -> Self {
        // Der Cast sättigt: NaN und Negatives werden 0, Unendliches u32::MAX.
        let ramp_len = ((sample_rate * GAIN_RAMP_SECS) as u32).clamp(1, MAX_RAMP_FRAMES);
        Self {
            current: 1.0,
            target: 1.0,
            start: 1.0,
            ramp_len,
            inv_ramp: 1.0 / ramp_len as f32, // ramp_len ist mindestens 1
            elapsed: None,
        }
    }

    /// Neues Ziel, die Rampe startet beim aktuellen Wert. Das gleiche Ziel ändert nichts, ein
    /// nicht endliches wird ignoriert.
    pub fn set_target(&mut self, target: f32) {
        if !target.is_finite() || target == self.target {
            return;
        }
        self.target = target;
        self.start = self.current;
        self.elapsed = Some(0);
    }

    /// Die Verstärkung, die auf das nächste Frame wirkt.
    pub fn current(&self) -> f32 {
        self.current
    }

    /// Schaltet um ein Frame weiter.
    fn advance(&mut self) {
        let Some(done) = self.elapsed else { return };
        let done = done.saturating_add(1);
        if done >= self.ramp_len {
            self.current = self.target;
            self.elapsed = None;
        } else {
            // Aus dem Start gerechnet statt aufsummiert, das sammelt keinen Rundungsfehler.
            let t = done as f32 * self.inv_ramp;
            self.current = self.start + (self.target - self.start) * t;
            self.elapsed = Some(done);
        }
    }

    /// Wendet die Verstärkung auf interleaved Stereo an, ein Wert je Frame für beide Kanäle.
    /// Ein loses letztes Sample ohne Frame bleibt unberührt.
    pub fn process(&mut self, stereo: &mut [f32]) {
        let (frames, _rest) = stereo.as_chunks_mut::<2>();
        if self.elapsed.is_none() {
            // Konstante Verstärkung. Bei 1.0 nichts anfassen, auch kein `* 1.0`.
            if self.current != 1.0 {
                for frame in frames {
                    frame[0] *= self.current;
                    frame[1] *= self.current;
                }
            }
            return;
        }
        for frame in frames {
            frame[0] *= self.current;
            frame[1] *= self.current;
            self.advance();
        }
    }
}

/// Master Stufe im Audio Callback: liest [`MasterGain`] und glättet.
///
/// Der Glättungszustand gehört dem Callback. Das Ziel wird bei jedem Aufruf von
/// [`MasterStage::apply`] gelesen, eine Änderung wirkt also ab dem nächsten Block.
#[derive(Debug)]
pub struct MasterStage {
    gain: Arc<MasterGain>,
    smoother: GainSmoother,
}

impl MasterStage {
    /// Stufe für die gegebene Abtastrate. Startet auf 1.0, wie [`MasterGain::new`].
    pub fn new(gain: Arc<MasterGain>, sample_rate: f32) -> Self {
        Self {
            gain,
            smoother: GainSmoother::new(sample_rate),
        }
    }

    /// Wendet die aktuelle Master Verstärkung auf interleaved Stereo an.
    ///
    /// Audio Thread: keine Allokation, keine Sperre, keine Ausgabe, kein Panic.
    pub fn apply(&mut self, stereo: &mut [f32]) {
        self.smoother.set_target(self.gain.get());
        self.smoother.process(stereo);
    }
}

/// Begrenzt ein Tempo wie die Engine auf [`BPM_MIN`] bis [`BPM_MAX`].
fn clamp_bpm(bpm: f32) -> f32 {
    bpm.clamp(BPM_MIN, BPM_MAX)
}

/// Übersetzt einen Befehl der Oberfläche in den der Engine.
///
/// `None`, wenn die Engine dazu nichts versteht oder der Wert unbrauchbar ist.
pub fn translate(cmd: Command) -> Option<EngineCommand> {
    match cmd {
        Command::Play => Some(EngineCommand::Play),
        Command::Stop => Some(EngineCommand::Stop),
        // Die Engine klemmt selbst, hier wird mitgeklemmt, damit das bestätigte Tempo
        // dem entspricht, was sie nutzt. Ein NaN würde sie sich als Tempo merken.
        Command::SetTempo { bpm } if bpm.is_finite() => Some(EngineCommand::SetBpm(clamp_bpm(bpm))),
        Command::SetTempo { .. } => None,
        Command::ToggleStep { track, step } => Some(EngineCommand::ToggleStep {
            track: track.0 as usize,
            step: usize::from(step),
        }),
        // Die Master Lautstärke wirkt in der Brücke, nicht in der Engine, siehe `MasterGain`.
        Command::SetParam {
            param: MASTER_VOLUME,
            ..
        } => None,
        // Die Engine hat noch keine Parameter nach ParamId. Sobald Spur A auf das Protokoll
        // umstellt, entfällt diese Brücke ohnehin.
        Command::SetParam { .. } => None,
        // Die Engine rechnet mit der Tempo Tabelle ihres Plans um, ohne Plan wirkt beides nicht.
        Command::Seek { tick } => Some(EngineCommand::Seek { tick }),
        Command::SetLoop { on } => Some(EngineCommand::SetLoop { on }),
        // Die Engine ordnet den Override der Lane an ihrer Kennung zu (ADR 0040, Schritt 4).
        Command::SetLaneOverride { lane, on } => Some(EngineCommand::SetLaneOverride { lane, on }),
    }
}

/// Übersetzt die Pegelbank der Engine in [`Event::Level`]: je Spur eines, dann den Master.
///
/// `tracks[i]` ist die Id der Spur mit dem Index `i` in der Engine, also dieselbe Reihenfolge
/// wie die Startzeilen. Eine Id ohne Platz in der Bank wird übergangen. Liest mit `take`, setzt
/// also Spitzen und Clip zurück: Es darf nur einen Aufrufer geben, den Poll der Oberfläche.
pub fn meter_events(reader: &MeterReader, tracks: &[TrackId], sink: &mut dyn FnMut(Event)) {
    meter_events_with_plan(reader, tracks, &[], sink);
}

/// Wie [`meter_events`], dazu nach den Spuren des Testmusters die Pegel der Clip Spuren:
/// `plan_tracks[i]` ist die Id der Plan Spur `i` (Projekt Spur in der Reihenfolge des Plan
/// Bauers), gemessen nach ihrem Fader. Plan Spuren ohne Meter (ab `PLAN_MIX_TRACKS`) fehlen.
///
/// Projekt Spuren zählen ab 0 wie die Spuren des Testmusters. Hat eine Spur des Testmusters
/// dieselbe Id wie eine Clip Spur, gilt nur der Pegel der Clip Spur, je Id kommt also höchstens
/// ein Pegel.
pub fn meter_events_with_plan(
    reader: &MeterReader,
    tracks: &[TrackId],
    plan_tracks: &[TrackId],
    sink: &mut dyn FnMut(Event),
) {
    for (i, &id) in tracks.iter().enumerate() {
        if plan_tracks.contains(&id) {
            continue;
        }
        if let Some(reading) = reader.take_track(i) {
            sink(Event::Level {
                target: MeterTarget::Track(id),
                level: level_of(reading),
            });
        }
    }
    for (i, &id) in plan_tracks.iter().enumerate() {
        if let Some(reading) = reader.take_plan_track(i) {
            sink(Event::Level {
                target: MeterTarget::Track(id),
                level: level_of(reading),
            });
        }
    }
    sink(Event::Level {
        target: MeterTarget::Master,
        level: level_of(reader.take_master()),
    });
}

/// Ein Messwert der Engine als Protokoll Pegel. Das Clip Flag fällt weg, die Anzeige erkennt
/// Übersteuern selbst an der Spitze.
fn level_of(r: MeterReading) -> Level {
    Level {
        peak_l: r.peak_l,
        peak_r: r.peak_r,
        rms_l: r.rms_l,
        rms_r: r.rms_r,
    }
}

/// Art eines Fehlers, den der cpal Stream gemeldet hat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamFault {
    /// Das Gerät ist nicht mehr da, etwa ausgesteckt.
    DeviceGone,
    /// Ein anderer Fehler des Treibers, etwa ein Fehler beim Schreiben oder Warten.
    Driver,
}

impl StreamFault {
    /// Kurzer Text für die Meldung auf stderr.
    pub fn text(self) -> &'static str {
        match self {
            Self::DeviceGone => "Gerät nicht mehr verfügbar",
            Self::Driver => "Fehler des Treibers",
        }
    }
}

const FAULT_DEVICE_GONE: u8 = 1;
const FAULT_DRIVER: u8 = 2;

/// Was ein Fehler des cpal Streams bedeutet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamIssue {
    /// Ein Unterlauf im Treiber. cpal 0.18 meldet ihn und behebt ihn selbst (unter ALSA mit
    /// `prepare`), der Stream läuft weiter. Ein Aussetzer, aber kein Fehler.
    Xrun,
    /// Ein Fehler, nach dem der Stream womöglich nicht mehr rendert.
    Fault(StreamFault),
}

/// Was ein cpal Fehler bedeutet. Audio Thread: nur ein Vergleich, keine Allokation.
#[cfg(feature = "audio")]
pub fn issue_of(err: &cpal::Error) -> StreamIssue {
    match err.kind() {
        cpal::ErrorKind::Xrun => StreamIssue::Xrun,
        cpal::ErrorKind::DeviceNotAvailable => StreamIssue::Fault(StreamFault::DeviceGone),
        _ => StreamIssue::Fault(StreamFault::Driver),
    }
}

/// Zählt Fehler des cpal Streams und Blöcke, die zu spät fertig wurden.
///
/// Der Fehler Callback läuft unter ALSA im Audio Thread und darf dort weder ausgeben noch
/// sperren. Er und der Audio Callback zählen nur mit Atomics, gemeldet wird außerhalb des
/// Audio Threads.
#[derive(Debug, Default)]
pub struct StreamHealth {
    failed: std::sync::atomic::AtomicBool,
    /// Art des letzten Fehlers, 0 heißt keiner (siehe [`StreamFault`]).
    fault: std::sync::atomic::AtomicU8,
    errors: AtomicU32,
    overruns: AtomicU32,
    /// Unterläufe, die der Treiber gemeldet und cpal behoben hat.
    xruns: AtomicU32,
    /// Frames des letzten Blocks, 0 heißt unbekannt.
    block_frames: AtomicU32,
    /// Ausgabe Latenz des letzten Blocks in Nanosekunden, 0 heißt unbekannt.
    delay_nanos: AtomicU64,
    /// Gerenderte Blöcke seit dem Start, für [`StallWatch`].
    blocks: AtomicU64,
    /// Beginn des letzten Callbacks in Nanosekunden seit [`mono_nanos`] plus 1, 0 heißt
    /// unbekannt.
    block_start: AtomicU64,
    /// Frames, die der Callback seit dem Start oder [`StreamHealth::reset`] gerendert hat.
    frames_total: AtomicU64,
}

/// Monotone Nanosekunden seit dem ersten Aufruf, ohne Allokation (auch im Audio Thread).
pub fn mono_nanos() -> u64 {
    static EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let epoch = EPOCH.get_or_init(std::time::Instant::now);
    u64::try_from(epoch.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

impl StreamHealth {
    /// Audio Thread: markiert den Stream als fehlerhaft, ohne Allokation, Sperre oder Ausgabe.
    pub fn mark_failed(&self) {
        // Release: wer das Flag mit Acquire liest, sieht auch die vorher gemerkte Art des
        // Fehlers aus [`StreamHealth::mark_fault`].
        self.failed.store(true, Ordering::Release);
        bump(&self.errors);
    }

    /// Audio Thread: wie [`StreamHealth::mark_failed`] und merkt die Art des Fehlers, der
    /// letzte gilt.
    pub fn mark_fault(&self, fault: StreamFault) {
        let code = match fault {
            StreamFault::DeviceGone => FAULT_DEVICE_GONE,
            StreamFault::Driver => FAULT_DRIVER,
        };
        self.fault.store(code, Ordering::Relaxed);
        self.mark_failed();
    }

    /// Die Art des letzten Fehlers seit dem Start, `None` ohne Fehler. Wie das Flag bleibt sie
    /// über [`StreamHealth::reset`] hinweg.
    pub fn last_fault(&self) -> Option<StreamFault> {
        match self.fault.load(Ordering::Relaxed) {
            FAULT_DEVICE_GONE => Some(StreamFault::DeviceGone),
            FAULT_DRIVER => Some(StreamFault::Driver),
            _ => None,
        }
    }

    /// Audio Thread: ein Block war später fertig als seine Dauer, es gab einen Aussetzer.
    pub fn mark_overrun(&self) {
        bump(&self.overruns);
    }

    /// Audio Thread: verbucht einen Fehler des Streams. Ein Unterlauf zählt nur als Aussetzer,
    /// ein Fehler wie [`StreamHealth::mark_fault`].
    pub fn mark_issue(&self, issue: StreamIssue) {
        match issue {
            StreamIssue::Xrun => bump(&self.xruns),
            StreamIssue::Fault(fault) => self.mark_fault(fault),
        }
    }

    /// Anzahl der Aussetzer: Stream Fehler, gemeldete Unterläufe und zu spät fertige Blöcke
    /// seit dem Start oder dem letzten [`StreamHealth::reset`].
    pub fn dropouts(&self) -> u32 {
        self.errors
            .load(Ordering::Relaxed)
            .saturating_add(self.overruns.load(Ordering::Relaxed))
            .saturating_add(self.xruns.load(Ordering::Relaxed))
    }

    /// Setzt die Zähler und die Messung des Blocks auf 0, etwa nach dem Neustart der Ausgabe.
    /// Das Flag bleibt.
    pub fn reset(&self) {
        self.errors.store(0, Ordering::Relaxed);
        self.overruns.store(0, Ordering::Relaxed);
        self.xruns.store(0, Ordering::Relaxed);
        self.block_frames.store(0, Ordering::Relaxed);
        self.delay_nanos.store(0, Ordering::Relaxed);
        self.block_start.store(0, Ordering::Relaxed);
        self.frames_total.store(0, Ordering::Relaxed);
    }

    /// Frames, die der Callback seit dem Start oder dem letzten [`StreamHealth::reset`]
    /// gerendert hat. Gegen die Wanduhr ergibt das die Geschwindigkeit der Wiedergabe.
    pub fn frames_rendered(&self) -> u64 {
        self.frames_total.load(Ordering::Relaxed)
    }

    /// Audio Thread: merkt den Beginn eines Callbacks, VOR dem Rendern. Dann sieht ein Leser,
    /// der die neue Zeit mit der alten Position paart, die Anzeige kurz zurückfallen (das
    /// fängt [`crate::latency::Monotonic`]) statt vorauszulaufen.
    pub fn begin_block(&self) {
        self.block_start
            .store(mono_nanos().saturating_add(1), Ordering::Relaxed);
    }

    /// Zeit seit dem Beginn des letzten Callbacks, `None` vor dem ersten Block.
    pub fn since_block(&self) -> Option<std::time::Duration> {
        let start = self.block_start.load(Ordering::Relaxed).checked_sub(1)?;
        Some(std::time::Duration::from_nanos(
            mono_nanos().saturating_sub(start),
        ))
    }

    /// Die Zeitlage des Ausgabestreams jetzt, für [`crate::latency::output_lag_micros`].
    /// `engine_frames` und `buffer_frames` kennt der Aufrufer (Engine, geöffneter Stream).
    pub fn output_timing(
        &self,
        engine_frames: u32,
        buffer_frames: u32,
    ) -> crate::latency::OutputTiming {
        crate::latency::OutputTiming {
            engine_frames,
            block_frames: self.block_frames().unwrap_or(0),
            delay_micros: self.output_delay().map_or(0, crate::latency::micros_of),
            buffer_frames,
            since_block_micros: self.since_block().map(crate::latency::micros_of),
        }
    }

    /// Audio Thread: merkt Frames und Ausgabe Latenz eines Blocks, wie der Treiber sie meldet.
    /// `None` heißt, der Treiber nennt keine Latenz. Zu große Werte werden gekappt.
    pub fn note_block(&self, frames: usize, delay: Option<std::time::Duration>) {
        let frames = u32::try_from(frames).unwrap_or(u32::MAX);
        let nanos = delay.map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
        self.block_frames.store(frames, Ordering::Relaxed);
        self.frames_total
            .fetch_add(u64::from(frames), Ordering::Relaxed);
        // Ein leerer Block sagt nichts über die Latenz.
        let nanos = if frames == 0 { 0 } else { nanos };
        self.delay_nanos.store(nanos, Ordering::Relaxed);
        self.blocks.fetch_add(1, Ordering::Relaxed);
    }

    /// Zahl der Blöcke, die der Callback seit dem Start gerendert hat. Läuft über
    /// [`StreamHealth::reset`] hinweg weiter.
    pub fn blocks(&self) -> u64 {
        self.blocks.load(Ordering::Relaxed)
    }

    /// Frames je Block des laufenden Streams, `None` vor dem ersten Block.
    pub fn block_frames(&self) -> Option<u32> {
        Some(self.block_frames.load(Ordering::Relaxed)).filter(|&n| n > 0)
    }

    /// Ausgabe Latenz des letzten Blocks, `None` vor dem ersten Block oder ohne Angabe des
    /// Treibers.
    pub fn output_delay(&self) -> Option<std::time::Duration> {
        Some(self.delay_nanos.load(Ordering::Relaxed))
            .filter(|&n| n > 0)
            .map(std::time::Duration::from_nanos)
    }

    /// Ob seit dem Start ein Fehler gemeldet wurde.
    pub fn has_failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }

    /// Ob die [`StallWatch`] auf diesen Stream achten soll: nach einem Fehler seit dem Start
    /// oder einem Unterlauf seit dem letzten [`StreamHealth::reset`]. cpal 0.18 kann nach einem
    /// Unterlauf in "Xrun, prepare, Xrun" drehen, ohne den Audio Callback je wieder aufzurufen,
    /// das Fehler Flag bliebe dann leer. Ein Neustart folgt trotzdem erst, wenn auch der
    /// Blockzähler steht.
    pub fn watch_armed(&self) -> bool {
        self.has_failed() || self.xruns.load(Ordering::Relaxed) > 0
    }
}

/// Erkennt einen Stream, der nach einem Fehler keine Blöcke mehr anfordert.
///
/// cpal 0.15 erholt sich unter ALSA nicht von jedem Fehler: meldet der Treiber nach einem
/// Aussetzer dauerhaft `POLLERR` (so etwa das ALSA Plugin von PipeWire), dreht der Thread des
/// Streams nur noch im Fehler Callback und ruft den Audio Callback nie wieder auf. Die Engine
/// steht dann, ohne Ton und ohne Fortschritt der Songposition. Die Wache sieht das an einem
/// gemeldeten Fehler und einem Blockzähler, der [`STALL_TIMEOUT`] lang still steht.
///
/// cpal 0.18 behebt `POLLERR` selbst und meldet Unterläufe als [`StreamIssue::Xrun`]. Die
/// Wache bleibt als Netz für Fehler, nach denen der Thread von cpal endet (Gerät weg) oder
/// weiter nur Fehler oder Unterläufe meldet, ohne zu rendern (siehe
/// [`StreamHealth::watch_armed`]).
#[derive(Debug, Default)]
pub struct StallWatch {
    /// Zuletzt gesehener Blockzähler und seit wann er so steht.
    last: Option<(u64, std::time::Instant)>,
}

impl StallWatch {
    /// `true`, wenn der Stream als hängend gilt: `failed` ist gesetzt (siehe [`StreamHealth::watch_armed`]) und `blocks` steht seit
    /// mindestens [`STALL_TIMEOUT`]. Danach beginnt die Wartezeit von vorn, ein weiterer
    /// Neustart folgt frühestens nach einer weiteren Frist.
    pub fn check(&mut self, failed: bool, blocks: u64, now: std::time::Instant) -> bool {
        match self.last {
            Some((seen, since)) if seen == blocks => {
                let stalled = failed && now.saturating_duration_since(since) >= STALL_TIMEOUT;
                if stalled {
                    self.last = Some((blocks, now));
                }
                stalled
            }
            _ => {
                self.last = Some((blocks, now));
                false
            }
        }
    }
}

/// Ob ein Block mit `frames` Frames bei `rate` Hz länger gerechnet wurde, als er dauert.
///
/// Audio Thread: nur Ganzzahl Arithmetik, keine Division durch 0.
pub fn deadline_missed(elapsed: std::time::Duration, frames: usize, rate: u32) -> bool {
    const NANOS: u64 = 1_000_000_000;
    if rate == 0 || frames == 0 {
        return false;
    }
    let frames = u64::try_from(frames).unwrap_or(u64::MAX);
    let budget = frames.saturating_mul(NANOS) / u64::from(rate);
    u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX) > budget
}

/// Zählt einen Zähler um 1 hoch und hält bei `u32::MAX` an, statt überzulaufen.
///
/// Audio Thread: eine Schleife aus Vergleich und Tausch ohne Sperre. Sie dreht sich nur, wenn
/// die Oberfläche gleichzeitig `reset` aufruft, und endet dann nach einer Runde.
fn bump(counter: &AtomicU32) {
    let _ = counter.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1));
}

/// Der Inhalt des Audio Callbacks: rendert `data` und wendet die Master Verstärkung an.
///
/// Die Verstärkung wirkt auf den Stereo Mix direkt nach `engine.render`. Die Pegel misst die
/// Engine selbst, vor dieser Verstärkung (siehe [`meter_events`]).
///
/// Die Engine rendert immer Stereo. Hat das Gerät mehr oder weniger Kanäle, geht das Ergebnis
/// über `scratch` und wird verteilt: Kanal 0 links, Kanal 1 rechts, alle weiteren still. Bei
/// mehr als 2 Kanälen und mehr Frames als `scratch` fasst, wird in Stücken gerendert.
///
/// Audio Thread: keine Allokation, keine Sperre, keine Ausgabe, kein Panic, auch nicht bei
/// leerem `data` oder `channels == 0`.
pub fn render_block(
    engine: &mut Engine,
    scratch: &mut [f32; SCRATCH_LEN],
    data: &mut [f32],
    channels: usize,
    master: &mut MasterStage,
) {
    if channels == 2 {
        engine.render(data);
        master.apply(data);
        // Ein Rest ohne vollen Frame wird nicht gerendert, cpal hielte sonst alte Werte.
        data.as_chunks_mut::<2>().1.fill(0.0);
        return;
    }
    if channels == 0 {
        // `chunks_mut(0)` würde paniken, und ein Gerät ohne Kanäle bekommt Stille.
        data.fill(0.0);
        return;
    }
    for chunk in data.chunks_mut(channels * SCRATCH_FRAMES) {
        let frames = chunk.len() / channels;
        let Some(stereo) = scratch.get_mut(..frames * 2) else {
            return; // kann nicht vorkommen, frames ist höchstens SCRATCH_FRAMES
        };
        engine.render(stereo);
        master.apply(stereo);
        let (frames_in, _) = stereo.as_chunks::<2>();
        let mut frames_out = chunk.chunks_exact_mut(channels);
        for (&[left, right], dst) in frames_in.iter().zip(&mut frames_out) {
            for (k, out) in dst.iter_mut().enumerate() {
                *out = match k {
                    0 => left,
                    1 => right,
                    _ => 0.0,
                };
            }
        }
        // Lose Samples ohne vollen Frame bekommen Stille statt alter Pufferwerte.
        frames_out.into_remainder().fill(0.0);
    }
}

/// Der Platz, an dem der Eingang des Monitorings liegt, wenn kein Eingabestream ihn hat.
pub type MonitorSlot = Arc<std::sync::Mutex<Option<MonitorInput>>>;

/// Der Platz, an dem die Schreibseite des Live Noten Rings der aktuellen Engine liegt (ADR 0045).
/// Oberflaeche und MIDI Thread schreiben darueber, jeder kurz unter dem Schloss. Der Audio Thread
/// liest nur die andere Seite des Rings und kennt das Schloss nicht.
pub type LiveSlot = Arc<std::sync::Mutex<Option<LiveNoteInput>>>;

/// Legt `note` in den Ring der aktuellen Engine. `false`, wenn es keine Engine gibt oder der Ring
/// voll ist (das Ereignis geht dann verloren, siehe `LiveNoteInput::overflow`).
pub fn push_live(slot: &LiveSlot, note: LiveNote) -> bool {
    slot.lock()
        .ok()
        .and_then(|mut input| input.as_mut().map(|input| input.push(note)))
        .unwrap_or(false)
}

/// Der Zugang zu einer Engine: Befehlskanal, Abspielposition, Pegelbank, Abgriff des Masters
/// und Rate.
pub struct EngineHandle {
    tx: CommandSender,
    playhead: Arc<AtomicUsize>,
    meters: MeterReader,
    position: PositionReader,
    tap: Option<MasterTap>,
    capture_tap: Option<MasterTap>,
    /// Abgriff für die Spektrum Anzeige des EQ Fensters (ADR 0050).
    analysis: Option<AnalysisTap>,
    /// Absenkung je Insert Platz (ADR 0067).
    reductions: ReductionReader,
    sample_rate: u32,
    /// Latenz der Engine (Begrenzer und Latenzausgleich), ändert sich mit den Inserts.
    latency: LatencyReader,
    /// Eingang und Schalter des Monitorings (ADR 0027).
    monitor: Option<(MonitorInput, MonitorControl)>,
    /// Schreibseite des Live Noten Rings (ADR 0045).
    live: Option<LiveNoteInput>,
}

/// Ein fertiger Mitschnitt des Audio Loggers samt dem Stand beim Sichern.
#[derive(Debug, PartialEq)]
pub struct AudioLog {
    /// Die Datei oder der Fehler.
    pub result: Result<Saved, String>,
    /// Songposition in Ticks, als gesichert wurde: hier endet der Mitschnitt.
    pub end_tick: u64,
    /// Ob die Wiedergabe da lief.
    pub playing: bool,
}

/// Eine beendete Aufnahme des Masters (Resampling, ADR 0030).
#[derive(Debug, PartialEq, Eq)]
pub struct MasterTake {
    /// Die Datei oder der Fehler.
    pub result: Result<crate::record::Finished, String>,
    /// Songposition beim Start in Ticks.
    pub start_tick: u64,
    /// Wie [`crate::record_port::Take::wait_micros`], `None`: die Position lief nie.
    pub wait_micros: Option<u64>,
}

impl EngineHandle {
    /// Rate der Engine in Hz, für die der Plan gebaut werden muss.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
}

/// Eine neue Demo Engine für `sample_rate`. Die Engine geht in den Audio Callback, der Zugang
/// zu ihr in [`BridgeCore::adopt`].
pub fn new_engine(sample_rate: f32) -> (Engine, EngineHandle) {
    let (mut engine, tx) = demo_engine(sample_rate);
    let playhead = engine.playhead();
    let meters = engine.meters();
    let position = engine.position();
    let tap = engine.take_master_tap();
    let latency = engine.latency_reader();
    let monitor = engine.take_monitor();
    let live = engine.take_live_notes();
    let capture_tap = engine.take_capture_tap();
    let analysis = engine.take_analysis_tap();
    let reductions = engine.reductions();
    (
        engine,
        EngineHandle {
            latency,
            monitor,
            live,
            tx,
            playhead,
            meters,
            position,
            tap,
            capture_tap,
            analysis,
            reductions,
            // `as` sättigt, eine Rate ist nie negativ oder größer als `u32`.
            sample_rate: sample_rate.round() as u32,
        },
    )
}

/// Eine Spur, wie die Engine sie beim Start hat, als Startdaten für die Oberfläche.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitialTrack {
    /// Kennung der Spur, entspricht dem Index in der Engine (siehe [`translate`]).
    pub id: TrackId,
    /// Name der Spur.
    pub name: String,
    /// Zustand der Steps, `true` bedeutet aktiv.
    pub steps: Vec<bool>,
}

/// Ein Lautheitsmesser in einem Insert Platz (ADR 0076).
struct SlotLoudness {
    target: InsertTarget,
    slot: usize,
    /// "Werte behalten", geteilt mit der Instanz in der Engine.
    keep: Arc<AtomicBool>,
    /// Eigener Leser, `None` auf dem Master: dort gilt die Messung seines Ausgangs.
    reader: Option<LoudnessReader>,
}

impl SlotLoudness {
    /// Ob es die Instanz noch gibt, sie hält die andere Hälfte des Schalters.
    fn is_alive(&self) -> bool {
        Arc::strong_count(&self.keep) > 1
    }
}

/// Zustand der Brücke ohne cpal.
///
/// Führt den Transport selbst, weil die Engine ihn nicht meldet, und bestätigt jeden
/// Transport Befehl der Oberfläche als [`Event::Transport`].
pub struct BridgeCore {
    tx: CommandSender,
    playhead: Arc<AtomicUsize>,
    /// Pegelbank der Engine. Der Kern ist der einzige, der daraus mit `take` liest.
    meters: MeterReader,
    /// Ids der Spuren in der Reihenfolge der Engine, für die Pegel.
    meter_tracks: Vec<TrackId>,
    master: Arc<MasterGain>,
    /// Letzter Wert des Master Reglers der Oberfläche (Verstärkung), auch wenn eine Master Lane
    /// führt und die Brücke auf 1.0 steht (siehe [`Self::apply_master_gain`]).
    master_fader: f32,
    playing: bool,
    bpm: f32,
    last_playhead: usize,
    pending: VecDeque<Event>,
    initial: Vec<InitialTrack>,
    /// Der Zustand der Steps, wie die Oberfläche ihn kennt, für eine neue Engine.
    steps: Vec<Vec<bool>>,
    /// Pläne aus dem Thread des Songs (ADR 0019), `None` ohne Song (Mock, ohne Gerät).
    plans: Option<PlanInbox>,
    /// Songposition der Engine, Quelle von [`Event::Position`].
    position: PositionReader,
    /// Zuletzt gemeldete Position und wann.
    last_position: Option<(SongPosition, std::time::Instant)>,
    /// Nach `Stop` und `Seek` wird die nächste Position ohne Drosselung gemeldet.
    position_forced: bool,
    /// Zustand des Ausgabestreams für die Laufzeit bis zum Ohr, ohne Stream `None`.
    health: Option<Arc<StreamHealth>>,
    /// Zuletzt gemeldeter (angezeigter) Tick.
    last_shown: u64,
    /// Hält die angezeigte Position während der Wiedergabe monoton.
    monotonic: crate::latency::Monotonic,
    /// Tick, an dem eine neue Engine nach [`Self::adopt_resuming`] weiterspielt, sobald ihr
    /// erster Plan übergeben ist.
    resume: Option<u64>,
    /// Schleife an oder aus, wie die Oberfläche sie geschaltet hat, für eine neue Engine.
    looping: bool,
    /// Lautheit des Masters (LUFS, True Peak), gemessen im Messthread (siehe `loudness`).
    loudness: LoudnessReader,
    /// Der Messthread, erst ab dem ersten [`Self::loudness`].
    loudness_worker: Option<LoudnessWorker>,
    /// Abgriff der aktuellen Engine, solange kein Messthread ihn hat.
    loudness_tap: Option<MasterTap>,
    /// Die Lautheitsmesser in den Insert Plätzen (ADR 0076), die neuesten hinten.
    slot_meters: Vec<SlotLoudness>,
    /// Siehe [`Self::hold_loudness`].
    loudness_held: bool,
    /// Der Audio Logger (ADR 0030), erst ab dem ersten [`Self::set_audio_log`] mit Minuten.
    capture_worker: Option<CaptureWorker>,
    /// Zweiter Abgriff der aktuellen Engine, solange kein Logger ihn hat.
    capture_tap: Option<MasterTap>,
    /// Spektrum des Platzes, den ein EQ Fenster anzeigt (ADR 0050).
    spectrum: Option<SpectrumPort>,
    /// Absenkung je Insert Platz der aktuellen Engine (ADR 0067).
    reductions: ReductionReader,
    /// Der gewünschte Platz: Spur (`None` ist der Master) und Platz. Die Kette der Spur kann
    /// sich mit jedem Plan ändern, deshalb wird sie bei jedem Abruf neu aufgelöst.
    analyzer: Option<(Option<TrackId>, usize)>,
    /// Gewünschte Minuten des Audio Loggers, 0 ist aus.
    audio_log_minutes: u32,
    /// Ob eine Aufnahme des Masters läuft.
    master_take_active: bool,
    /// Ob eine Aufnahme vom Eingang läuft.
    input_take_active: bool,
    /// Welche Regler die Latenz ihres Effekts ändern.
    latency_params: Hold,
    /// Hinweis, dass eine Latenz erst nach der Aufnahme umschaltet: `None` noch nicht gegeben,
    /// `Some(true)` wartet auf die Oberfläche.
    latency_hint: Option<bool>,
    /// Startpositionen der Aufnahmen des Masters, deren Ergebnis noch aussteht, samt der
    /// Beobachtung, ab wann die Position lief (ADR 0027, Nachtrag Vorzähler).
    master_take_starts: VecDeque<StartMark>,
    /// Aufnahmen des Masters, die ohne den Thread des Loggers scheiterten.
    master_take_failed: Vec<MasterTake>,
    /// Bitten um eine Sicherung, deren Datei noch aussteht: Position und Wiedergabe der Bitte.
    audio_log_pending: VecDeque<(u64, bool)>,
    /// Sicherungen, die ohne den Thread des Loggers scheiterten.
    audio_log_failed: Vec<AudioLog>,
    /// Gewähltes Eingabegerät für die Aufnahme (ADR 0027), `None` ist der Systemstandard.
    record_input: Option<String>,
    record_channels: Option<InputChannels>,
    /// Rate der laufenden Engine in Hz.
    sample_rate: u32,
    /// Puffer des Ausgabestreams in Frames (0 unbekannt) und Latenz der Engine, zusammen
    /// die Ausgabe Latenz für den Latenzausgleich der Aufnahme.
    output_buffer: u32,
    engine_latency: LatencyReader,
    /// Ob schon gemeldet ist, dass der Latenzausgleich an seine Grenze stößt.
    saturation_reported: bool,
    /// Der Eingang des Monitorings der aktuellen Engine, solange kein Eingabestream ihn hat.
    monitor_slot: MonitorSlot,
    /// Die Schreibseite des Live Noten Rings der aktuellen Engine (ADR 0045).
    live_slot: LiveSlot,
    /// Wahl und Überwachung des MIDI Eingangs (ADR 0045).
    midi: MidiHub,
    /// Schalter des Monitorings der aktuellen Engine.
    monitor: Option<MonitorControl>,
    /// Überwachte Plan Spuren, für eine neue Engine.
    monitored: std::collections::BTreeSet<usize>,
    /// Zählt die eingehängten Engines.
    generation: u32,
}

impl BridgeCore {
    /// Kern samt Demo Engine, die der Aufrufer in den Audio Thread bringt.
    ///
    /// Die Demo Engine bringt ein Beispiel Muster mit. Der Kern löscht es, damit ein leeres
    /// Projekt beim Abspielen still bleibt: die Spuren bleiben, alle Steps sind aus.
    pub fn demo(sample_rate: f32) -> (Self, Engine) {
        let (mut engine, mut tx) = demo_engine(sample_rate);
        // Jetzt lesen: danach gehört die Engine dem Audio Thread.
        let initial: Vec<InitialTrack> = engine
            .track_names()
            .into_iter()
            .zip(engine.pattern_snapshot())
            .enumerate()
            .map(|(i, (name, steps))| {
                for (step, &on) in steps.iter().enumerate() {
                    if on {
                        // Die Engine liest den Kanal beim ersten Block, noch vor jedem Ton.
                        let _ = tx.send(EngineCommand::SetStep {
                            track: i,
                            step,
                            on: false,
                        });
                    }
                }
                InitialTrack {
                    id: TrackId(u32::try_from(i).unwrap_or(u32::MAX)),
                    name,
                    steps: vec![false; steps.len()],
                }
            })
            .collect();
        tx.collect_meters();
        let live_slot = LiveSlot::default();
        let core = Self {
            playhead: engine.playhead(),
            meters: engine.meters(),
            position: engine.position(),
            last_position: None,
            position_forced: false,
            health: None,
            last_shown: 0,
            monotonic: crate::latency::Monotonic::default(),
            resume: None,
            looping: false,
            loudness: LoudnessReader::new(),
            loudness_worker: None,
            loudness_tap: engine.take_master_tap(),
            slot_meters: Vec::new(),
            loudness_held: false,
            capture_worker: None,
            capture_tap: engine.take_capture_tap(),
            spectrum: engine.take_analysis_tap().map(SpectrumPort::new),
            reductions: engine.reductions(),
            analyzer: None,
            audio_log_minutes: 0,
            master_take_active: false,
            input_take_active: false,
            latency_hint: None,
            latency_params: switches_latency,
            master_take_starts: VecDeque::new(),
            master_take_failed: Vec::new(),
            audio_log_pending: VecDeque::new(),
            audio_log_failed: Vec::new(),
            meter_tracks: initial.iter().map(|t| t.id).collect(),
            tx,
            master: Arc::default(),
            master_fader: 1.0,
            playing: false,
            bpm: ENGINE_DEFAULT_BPM,
            last_playhead: 0,
            pending: VecDeque::new(),
            steps: initial.iter().map(|t| t.steps.clone()).collect(),
            initial,
            plans: None,
            record_input: None,
            record_channels: None,
            output_buffer: 0,
            engine_latency: LatencyReader::default(),
            saturation_reported: false,
            monitor_slot: Arc::default(),
            live_slot: Arc::clone(&live_slot),
            midi: MidiHub::new(Box::new(NoMidi), live_slot),
            monitor: None,
            monitored: std::collections::BTreeSet::new(),
            generation: 0,
            sample_rate: 48_000,
        };
        (core, engine)
    }

    /// Wechselt auf eine neue Engine, etwa nach einer anderen Sample Rate. Sie bekommt den Stand
    /// der Oberfläche (Steps, Tempo, Wiedergabe), die alte Engine bekommt nichts mehr.
    pub fn adopt(&mut self, handle: EngineHandle) {
        self.generation = self.generation.wrapping_add(1);
        self.tx = handle.tx;
        self.tx.collect_meters();
        self.playhead = handle.playhead;
        self.meters = handle.meters;
        self.position = handle.position;
        self.sample_rate = handle.sample_rate;
        self.engine_latency = handle.latency;
        // Die neue Engine hat einen neuen Eingang, ein alter Eingabestream behält den alten
        // (und gibt ihn in einen Platz zurück, der nicht mehr gilt, bis er endet).
        if let Some((input, ctl)) = handle.monitor {
            if let Ok(mut slot) = self.monitor_slot.lock() {
                *slot = Some(input);
            }
            for &track in &self.monitored {
                ctl.set_track(track, true);
            }
            self.monitor = Some(ctl);
        }
        // Der Ring der neuen Engine ersetzt den alten. Stimmen der alten Engine enden mit ihr, eine
        // gehaltene Taste schickt ihr Aus spaeter an die neue (ein Aus ohne Ein ist harmlos).
        if let Ok(mut slot) = self.live_slot.lock() {
            *slot = handle.live;
        }
        // Neue Engine, neue Rate: die Lautheit beginnt von vorn.
        self.loudness.request_reset();
        match (&self.loudness_worker, handle.tap) {
            (Some(worker), Some(tap)) => worker.attach(tap),
            (_, tap) => self.loudness_tap = tap,
        }
        // Der Mitschnitt beginnt mit der neuen Engine von vorn, Wartende der alten Engine
        // bekommen noch ihre Datei.
        match (&self.capture_worker, handle.capture_tap) {
            (Some(worker), Some(tap)) => worker.attach(tap),
            (_, tap) => self.capture_tap = tap,
        }
        // Das Spektrum gehört zur Engine, der gewünschte Platz bleibt und wird beim nächsten
        // Abruf wieder angefordert.
        self.spectrum = handle.analysis.map(SpectrumPort::new);
        self.reductions = handle.reductions;
        self.last_position = None;
        self.monotonic.reset();
        self.resume = None;
        // Die neue Abspielposition beginnt bei 0, das ist kein Sprung für die Anzeige.
        self.last_playhead = 0;
        let tx = &mut self.tx;
        // Fehlschläge sind hier ohne Folge: die neue Warteschlange ist leer und fasst weit mehr
        // als diese Befehle, und ist die Engine schon weg, geht auch der nächste Befehl ins Leere.
        let _ = tx.send(EngineCommand::SetBpm(self.bpm));
        for (track, steps) in self.steps.iter().enumerate() {
            for (step, &on) in steps.iter().enumerate() {
                let _ = tx.send(EngineCommand::SetStep { track, step, on });
            }
        }
        if self.looping {
            let _ = tx.send(EngineCommand::SetLoop { on: true });
        }
        if self.playing {
            let _ = tx.send(EngineCommand::Play);
        }
        // Die neue Engine hat keinen Plan: der Thread des Songs lädt auf ihre Rate und baut neu.
        if let Some(plans) = &mut self.plans {
            plans.engine_changed(handle.sample_rate);
            plans.resend_overrides(&mut self.tx);
        }
        // Die neue Engine hat noch keinen Plan, also keine Master Lane: der Fader wirkt wieder in
        // der Brücke, bis ihr Plan da ist.
        self.apply_master_gain();
    }

    /// Wie [`Self::adopt`], aber die Wiedergabe geht an der zuletzt gemeldeten Songposition
    /// weiter statt am Anfang, etwa nach dem Neustart eines hängenden Streams. Die neue Engine
    /// bekommt den Sprung, sobald ihr erster Plan da ist, denn ohne Plan wirkt kein `Seek`.
    pub fn adopt_resuming(&mut self, handle: EngineHandle) {
        // Folgt ein Neustart dem nächsten, bevor die Engine dazwischen eine Position gemeldet
        // hat, gilt weiter das Ziel des ersten.
        let resume = self
            .last_position
            .filter(|(p, _)| p.plan != 0)
            .map(|(p, _)| p.tick)
            .or(self.resume);
        self.adopt(handle);
        self.resume = resume;
    }

    /// Zählt, wie oft eine neue Engine eingehängt wurde.
    pub fn engine_generation(&self) -> u32 {
        self.generation
    }

    /// Wählt das Eingabegerät der Aufnahme, `None` ist der Systemstandard.
    pub fn set_record_input(&mut self, input: Option<String>) {
        self.record_input = input;
    }

    /// Wählt die Eingangskanäle für Aufnahme und Mithören, `None` ist die Voreinstellung.
    pub fn set_record_channels(&mut self, channels: Option<InputChannels>) {
        self.record_channels = channels;
    }

    /// Die gewählten Eingangskanäle.
    pub fn record_channels(&self) -> Option<InputChannels> {
        self.record_channels
    }

    /// Das gewählte Eingabegerät der Aufnahme.
    pub fn record_input(&self) -> Option<&str> {
        self.record_input.as_deref()
    }

    /// Rate der laufenden Engine in Hz.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Merkt den Puffer des geöffneten Ausgabestreams in Frames (`None` unbekannt).
    pub fn set_output_buffer(&mut self, frames: Option<u32>) {
        self.output_buffer = frames.unwrap_or(0);
    }

    #[cfg(feature = "audio")]
    /// Die Uhr der Ausgabe für den Latenzausgleich der Aufnahme: gemessen wird erst im ersten
    /// Eingabe Callback, wenn Position und Block zueinander passen.
    pub fn output_clock(&self) -> crate::record_port::OutputClock {
        crate::record_port::OutputClock {
            health: self.health.clone(),
            engine_frames: self.engine_latency.frames(),
            buffer_frames: self.output_buffer,
            rate: self.sample_rate,
        }
    }

    /// Der Platz des Eingangs vom Monitoring, den der Port für die Aufnahme leiht.
    pub fn monitor_slot(&self) -> MonitorSlot {
        Arc::clone(&self.monitor_slot)
    }

    /// Der Platz der Schreibseite des Live Noten Rings, zum Mitnehmen in einen MIDI Thread.
    pub fn live_slot(&self) -> LiveSlot {
        Arc::clone(&self.live_slot)
    }

    /// Setzt den Zugang zu den MIDI Ports (der Start mit Audio nimmt `midir`).
    pub fn set_midi_backend(&mut self, backend: Box<dyn MidiBackend>) {
        let input = self.midi.input().map(str::to_owned);
        let surface = Arc::clone(self.midi.surface());
        self.midi = MidiHub::new(backend, Arc::clone(&self.live_slot)).with_surface(surface);
        self.midi.set_input(input);
    }

    /// Der gewählte MIDI Eingang, `None` ist aus.
    pub fn midi_input(&self) -> Option<&str> {
        self.midi.input()
    }

    /// Wählt den MIDI Eingang, `None` ist aus.
    pub fn set_midi_input(&mut self, name: Option<String>) {
        self.midi.set_input(name);
    }

    /// Setzt die Spur (Index der Plan Spur), die der MIDI Eingang spielt.
    pub fn set_live_target(&self, track: Option<usize>) {
        self.midi.set_target(track);
    }

    /// Sieht nach dem MIDI Port (siehe [`MidiHub::poll`]).
    pub fn poll_midi(&mut self, now: std::time::Instant) {
        self.midi.poll(now);
    }

    /// Meldungen des MIDI Eingangs für die Statuszeile.
    pub fn take_midi_status(&mut self) -> Vec<String> {
        self.midi.take_status()
    }

    /// Hinweis für die Statuszeile, wenn eine Latenz auf das Ende der Aufnahme wartet.
    pub fn take_latency_hint(&mut self) -> Option<String> {
        self.latency_hint.as_mut().filter(|due| **due)?;
        self.latency_hint = Some(false);
        Some(
            "Die Latenz schaltet erst nach der Aufnahme um, sonst läge die Aufnahme versetzt"
                .to_owned(),
        )
    }

    /// Meldet Beginn und Ende einer Aufnahme vom Eingang.
    pub fn set_input_take(&mut self, active: bool) {
        self.input_take_active = active;
        self.sync_hold();
    }

    /// Während einer Aufnahme schaltet keine Latenz um (ADR 0074): die Aufnahme rechnet mit der
    /// Latenz ihres Beginns.
    fn sync_hold(&mut self) {
        let recording = self.input_take_active || self.master_take_active;
        if !recording {
            self.latency_hint = None;
        }
        if let Some(plans) = &mut self.plans {
            plans.set_hold(recording.then_some(self.latency_params));
        }
    }

    /// Noten, die der MIDI Eingang gespielt hat (Tonhöhe, Anschlag, 0 beim Loslassen).
    pub fn take_midi_played(&mut self) -> Vec<(u8, u8)> {
        self.midi.take_played()
    }

    /// Die Plätze der Regler, die der Oberfläche gehören (ADR 0071).
    pub fn control_surface(&self) -> &crate::midi_surface::ControlSurface {
        self.midi.surface()
    }

    /// Schickt ein Live Ereignis an die aktuelle Engine, `false` wenn es verloren ging.
    pub fn live_note(&self, note: LiveNote) -> bool {
        push_live(&self.live_slot, note)
    }

    /// Schaltet das Mithören der Plan Spur `track`.
    pub fn set_monitor(&mut self, track: usize, on: bool) {
        if on {
            self.monitored.insert(track);
        } else {
            self.monitored.remove(&track);
        }
        if let Some(ctl) = &self.monitor {
            ctl.set_track(track, on);
        }
    }

    /// Ob irgendeine Spur mitgehört wird.
    pub fn any_monitored(&self) -> bool {
        !self.monitored.is_empty()
    }

    /// Leser der Songposition, zum Mitnehmen in einen Audio Thread.
    pub fn position_reader(&self) -> PositionReader {
        self.position.clone()
    }

    /// Die Songposition der Engine in Ticks, jetzt.
    pub fn position_tick(&self) -> u64 {
        self.position.read().tick
    }

    /// Schließt den Weg der Pläne aus dem Thread des Songs an. Ab jetzt reicht [`Self::poll`]
    /// jeden neuen Plan an die Engine und gibt zurückgekommene frei, und [`Self::adopt`] meldet
    /// die Rate einer neuen Engine.
    pub fn connect_plans(&mut self, plans: PlanInbox) {
        self.plans = Some(plans);
    }

    /// Schaltet den Override der Automation Lane `lane` (`LaneId::0`, ADR 0040): an, solange die
    /// Oberfläche einen Regler hält (Touch, Latch, Write), aus, wenn die Kurve wieder gelten soll.
    /// Dasselbe wie [`Self::send`] mit [`Command::SetLaneOverride`], das ist der Weg der
    /// Oberfläche. Reglerwerte laufen danach wie ohne Lane (Spur Regler über den Mixer, Effekt
    /// Regler über `set_insert_param`, der Master Regler über [`Command::SetParam`] mit
    /// [`MASTER_VOLUME`]). **Reihenfolge:** erst den Override einschalten, dann den ersten Wert
    /// senden, und den Override erst nach dem letzten Wert ausschalten (die Engine gleitet vom
    /// zuletzt gesendeten Wert zur Kurve).
    pub fn set_lane_override(&mut self, lane: u32, on: bool) {
        self.send(Command::SetLaneOverride { lane, on });
    }

    /// Die Spuren der Engine zum Zeitpunkt der Erzeugung, noch vor dem Audio Thread.
    pub fn initial_tracks(&self) -> Vec<InitialTrack> {
        self.initial.clone()
    }

    /// Leser der Master Lautheit. Der erste Aufruf startet den Messthread auf dem Abgriff der
    /// aktuellen Engine, ohne Aufruf läuft keiner.
    ///
    /// Startet der Thread nicht, bleibt der Leser ohne Messung. Der Abgriff ist dann verloren
    /// (die Engine schreibt nicht mehr hinein), ein späterer Aufruf versucht es mit dem Abgriff
    /// der nächsten Engine (nach [`Self::adopt`]) erneut.
    pub fn loudness(&mut self) -> LoudnessReader {
        if self.loudness_worker.is_none() {
            let tap = self.loudness_tap.take();
            let gain = Arc::clone(&self.master);
            self.loudness_worker = LoudnessWorker::spawn(&self.loudness, tap, gain).ok();
        }
        self.loudness.clone()
    }

    /// Gibt neue Lautheitsmesser an den Messthread und vergisst die, die es nicht mehr gibt.
    fn collect_slot_meters(&mut self) {
        let fresh = self.tx.take_meters();
        if fresh.is_empty() {
            return;
        }
        self.slot_meters.retain(SlotLoudness::is_alive);
        // Startet den Thread. Er misst dann auch den Master, damit ein Messer dort von Anfang an
        // Werte hat, auch bei geschlossenem Fenster.
        self.loudness();
        for meter in fresh {
            let (target, slot, keep) = (meter.target, meter.slot, meter.keeps());
            // Auf dem Master gilt sein Ausgang hinter Begrenzer und Lautstärke, nicht der Platz.
            let reader = (target != InsertTarget::Master).then(LoudnessReader::new);
            if let (Some(worker), Some(reader)) = (&self.loudness_worker, &reader) {
                worker.add(reader.clone(), meter.tap);
            }
            self.slot_meters.push(SlotLoudness {
                target,
                slot,
                keep,
                reader,
            });
        }
    }

    /// Der Leser des Lautheitsmessers im Platz `slot` der Spur (`None` ist der Master).
    fn slot_loudness(&self, track: Option<TrackId>, slot: usize) -> Option<&LoudnessReader> {
        let target = self.insert_target(track)?;
        let mut meters = self.slot_meters.iter().rev();
        let meter = meters.find(|m| m.target == target && m.slot == slot && m.is_alive())?;
        Some(meter.reader.as_ref().unwrap_or(&self.loudness))
    }

    /// Was der Lautheitsmesser im Platz `slot` der Spur (`None` ist der Master) gemessen hat,
    /// `None` ohne einen (ADR 0076). Auf dem Master ist es die Messung seines Ausgangs.
    pub fn insert_loudness(&self, track: Option<TrackId>, slot: usize) -> Option<LoudnessReport> {
        Some(self.slot_loudness(track, slot)?.report())
    }

    /// Setzt den Lautheitsmesser im Platz zurück, auch mit "Werte behalten".
    pub fn reset_insert_loudness(&self, track: Option<TrackId>, slot: usize) {
        if let Some(reader) = self.slot_loudness(track, slot) {
            reader.request_reset();
        }
    }

    /// Solange `on` gilt, setzt weder Start noch Sprung die Messungen zurück.
    pub fn hold_loudness(&mut self, on: bool) {
        self.loudness_held = on;
    }

    /// Start aus dem Stop oder Sprung in der Wiedergabe: alle Messungen beginnen von vorn, außer bei "Werte
    /// behalten". Steht der Schalter bei einem Messer auf dem Master, behält der ganze Master.
    fn restart_loudness(&mut self) {
        if self.loudness_held {
            return;
        }
        let mut master = true;
        for meter in self.slot_meters.iter().filter(|m| m.is_alive()) {
            let keep = meter.keep.load(Ordering::Relaxed);
            match &meter.reader {
                Some(reader) if !keep => reader.request_reset(),
                Some(_) => {}
                None => master &= !keep,
            }
        }
        if master {
            self.loudness.request_reset();
        }
    }

    /// Stellt den Audio Logger auf `minutes` (0 ist aus). Der Thread startet beim ersten Mal mit
    /// Minuten und hält danach den Abgriff, auch wenn er wieder aus ist (dann verwirft er nur).
    pub fn set_audio_log(&mut self, minutes: u32) {
        self.audio_log_minutes = minutes;
        match &self.capture_worker {
            Some(worker) => worker.set_minutes(minutes),
            None if minutes > 0 => {
                let tap = self.capture_tap.take();
                self.capture_worker = CaptureWorker::spawn(minutes, tap).ok();
            }
            None => {}
        }
    }

    /// Bittet den Logger, die letzten Minuten in den Ordner der Aufnahmen zu schreiben. Die
    /// Datei kommt über [`Self::take_audio_logs`]. Ist der Logger aus, passiert nichts.
    pub fn save_audio_log(&mut self) {
        self.save_audio_log_in(crate::record::default_dir());
    }

    fn save_audio_log_in(&mut self, dir: Option<std::path::PathBuf>) {
        let (end_tick, playing) = (self.output_tick(), self.playing);
        let Some(worker) = &self.capture_worker else {
            return;
        };
        match dir {
            Some(dir) => {
                worker.save(dir);
                self.audio_log_pending.push_back((end_tick, playing));
            }
            None => self.audio_log_failed.push(AudioLog {
                result: Err("kein Ordner für Aufnahmen (HOME fehlt)".to_owned()),
                end_tick,
                playing,
            }),
        }
    }

    /// Beginnt die Aufnahme des Masters (Resampling) an der aktuellen Songposition. Der Thread
    /// des Loggers startet dafür bei Bedarf auch ohne Mitschnitt. Läuft schon eine, passiert
    /// nichts.
    pub fn start_master_take(&mut self) {
        self.start_master_take_in(crate::record::default_dir());
    }

    fn start_master_take_in(&mut self, dir: Option<std::path::PathBuf>) {
        if self.master_take_active {
            return;
        }
        let at_request = self.position_tick();
        let mut fail = |why: &str| {
            self.master_take_failed.push(MasterTake {
                result: Err(why.to_owned()),
                start_tick: at_request,
                wait_micros: Some(0),
            });
        };
        let Some(dir) = dir else {
            return fail("kein Ordner für Aufnahmen (HOME fehlt)");
        };
        if self.capture_worker.is_none() {
            let tap = self.capture_tap.take();
            self.capture_worker = CaptureWorker::spawn(self.audio_log_minutes, tap).ok();
        }
        let Some(worker) = &self.capture_worker else {
            return fail("Mitschnitt Thread startet nicht");
        };
        // Erst nach dem Start des Threads lesen: er hat dann die alten Frames des Abgriffs
        // verworfen. Tick und Frame stammen aus demselben Stand der Engine, die Datei beginnt
        // damit genau am gemeldeten Tick, auch wenn der Thread erst später dran ist.
        let motion = self.position.motion();
        worker.start_take(dir, motion.frame);
        self.master_take_active = true;
        let mark = StartMark::default();
        mark.set_once(Some(motion.tick), 0, 0);
        self.master_take_starts.push_back(mark);
        self.observe_master_take(motion);
    }

    /// Hält für die laufende Aufnahme des Masters fest, wie lange die Position noch steht
    /// (Vorzähler, ladende Dateien). Ohne Play der Oberfläche steht sie, auch wenn die Engine
    /// ein Stop noch nicht gelesen hat.
    fn observe_master_take(&mut self, mut motion: Motion) {
        if !self.master_take_active {
            return;
        }
        motion.moving &= self.playing;
        if let Some(mark) = self.master_take_starts.back() {
            mark.observe(motion);
        }
    }

    /// Ob Play geschickt ist, die Songposition aber noch steht (Vorzähler).
    pub fn position_held(&self) -> bool {
        // Ohne Plan (`plan` 0) meldet die Engine keine Position, dann steht nichts, worauf zu
        // warten wäre.
        self.playing && self.position.read().plan != 0 && !self.position.motion().moving
    }

    /// Beendet die Aufnahme des Masters. Das Ergebnis kommt über [`Self::take_master_takes`].
    pub fn stop_master_take(&mut self) {
        self.observe_master_take(self.position.motion());
        if std::mem::take(&mut self.master_take_active)
            && let Some(worker) = &self.capture_worker
        {
            worker.stop_take();
        }
    }

    /// Die seit dem letzten Aufruf beendeten Aufnahmen des Masters.
    pub fn take_master_takes(&mut self) -> Vec<MasterTake> {
        let mut out = std::mem::take(&mut self.master_take_failed);
        if let Some(worker) = &self.capture_worker {
            for result in worker.take_takes() {
                let mark = self.master_take_starts.pop_front().unwrap_or_default();
                // Ein Fehler beim Start kommt ohne Stopp, auch dann endet die Aufnahme. Die
                // Ergebnisse kommen in der Reihenfolge der Starts: steht danach noch einer aus,
                // gehört der Fehler zu einer älteren, schon gestoppten Aufnahme.
                if result.is_err() && self.master_take_starts.is_empty() {
                    self.master_take_active = false;
                }
                out.push(MasterTake {
                    result,
                    start_tick: mark.tick().unwrap_or(0),
                    wait_micros: mark
                        .waited_frames()
                        .map(|frames| frames_to_micros(frames, self.sample_rate)),
                });
            }
        }
        out
    }

    /// Die seit dem letzten Aufruf fertigen Mitschnitte, in Reihenfolge der Bitten.
    pub fn take_audio_logs(&mut self) -> Vec<AudioLog> {
        let mut out = std::mem::take(&mut self.audio_log_failed);
        if let Some(worker) = &self.capture_worker {
            for result in worker.take_saved() {
                let (end_tick, playing) = self.audio_log_pending.pop_front().unwrap_or((0, false));
                out.push(AudioLog {
                    result,
                    end_tick,
                    playing,
                });
            }
        }
        out
    }

    /// Ob der Messthread der Lautheit läuft.
    #[cfg(all(test, feature = "gui"))]
    pub(crate) fn loudness_running(&self) -> bool {
        self.loudness_worker.is_some()
    }

    /// Die geteilte Master Verstärkung, die der Audio Callback liest.
    pub fn master_gain(&self) -> Arc<MasterGain> {
        Arc::clone(&self.master)
    }

    /// Master Stufe für den Audio Callback, liest die Verstärkung dieses Kerns.
    pub fn master_stage(&self, sample_rate: f32) -> MasterStage {
        MasterStage::new(self.master_gain(), sample_rate)
    }

    /// Nimmt einen Befehl der Oberfläche entgegen.
    ///
    /// Ist die Engine nicht mehr da oder die Warteschlange voll, geht der Befehl verloren (der
    /// Oberflächen Thread blockiert nie und der Audio Thread wartet nie), der Zustand der Brücke
    /// und die Bestätigung gelten trotzdem, damit die Oberfläche bedienbar bleibt.
    pub fn send(&mut self, cmd: Command) {
        if let Command::SetParam {
            param: MASTER_VOLUME,
            value,
        } = cmd
        {
            // Der Oberflächen Thread ist der einzige Schreiber, der Callback liest nur.
            if !value.is_nan() {
                self.master_fader = value.clamp(MASTER_GAIN_MIN, MASTER_GAIN_MAX);
            }
            self.apply_master_gain();
        }
        if let Command::ToggleStep { track, step } = cmd
            && let Some(on) = self
                .steps
                .get_mut(track.0 as usize)
                .and_then(|t| t.get_mut(usize::from(step)))
        {
            *on = !*on;
        }
        // Ein Plan, der schon im Kanal liegt, geht vor dem Play an die Engine. Sonst spielte der
        // erste Block ohne ihn, und die Clips setzten erst mit dem nächsten Poll ein.
        if matches!(cmd, Command::Play) {
            self.deliver_plans();
        }
        if let Some(engine_cmd) = translate(cmd) {
            let _ = self.tx.send(engine_cmd);
        }
        // Integrierte Lautheit und True Peak gelten ab Play aus dem Stop oder ab einem Sprung in
        // der Wiedergabe. Ein Sprung im Stop lässt sie stehen: Stop holt den Kopf an den Start
        // zurück, danach zeigte die Messung nur noch den Rest im Ring und die Ausklänge.
        let begins = match cmd {
            Command::Play => !self.playing,
            Command::Seek { .. } => self.playing,
            _ => false,
        };
        if begins {
            self.restart_loudness();
        }
        match cmd {
            Command::Play => self.playing = true,
            Command::Stop => self.playing = false,
            Command::SetTempo { bpm } if bpm.is_finite() => self.bpm = clamp_bpm(bpm),
            Command::SetTempo { .. } | Command::ToggleStep { .. } | Command::SetParam { .. } => {}
            Command::SetLoop { on } => self.looping = on,
            Command::Seek { .. } => {}
            // Der Befehl ist an die Engine gegangen, jetzt folgt, was die Brücke dazu tut: der
            // feste Wert eines Effekts und der Master Regler.
            Command::SetLaneOverride { lane, on } => {
                if let Some(plans) = &mut self.plans {
                    plans.lane_override_changed(&mut self.tx, lane, on);
                }
                self.apply_master_gain();
            }
        }
        if matches!(cmd, Command::Stop | Command::Seek { .. }) {
            self.position_forced = true;
        }
        // Ein Sprung der Oberfläche gilt vor dem Weiterspielen nach einem Neustart.
        if matches!(cmd, Command::Seek { .. }) {
            self.resume = None;
        }
        if matches!(
            cmd,
            Command::Play | Command::Stop | Command::SetTempo { .. }
        ) {
            self.pending.push_back(Event::Transport {
                playing: self.playing,
                bpm: self.bpm,
            });
        }
    }

    /// Setzt die Master Verstärkung der Brücke (ADR 0040, Schritt 4): der Fader der Oberfläche,
    /// außer der Plan der Engine hat eine Master Lautstärke Lane. Dann wirkt die Lane **als Master
    /// Fader** in der Engine (sie multipliziert deren feste Stufe), die Brücke steht auf 1,0 und
    /// nichts wirkt doppelt. Den Fader bekommt die Engine als Live Wert der Lane
    /// (`SetMasterLive`): bei Override der Lane gilt er dort statt der Lane, beim Rückgleiten ist
    /// er der Ausgangspunkt. Die Brücke ändert sich dabei beim Override nie, der Gesamtpegel
    /// (Brücke mal Engine) geht ohne Sprung vom Fader zur Kurve und zurück.
    fn apply_master_gain(&mut self) {
        let lane = self.plans.as_ref().is_some_and(PlanInbox::has_master_lane);
        self.master.set(if lane { 1.0 } else { self.master_fader });
        // Ein voller Ring verliert den Wert, der nächste Aufruf schickt ihn wieder.
        let _ = self
            .tx
            .send(EngineCommand::SetMasterLive(self.master_fader));
    }

    /// Ein Reglerwert eines Insert Effekts der Song Spur `track` im Platz `slot` mit der Art
    /// `kind` (Parameter Index wie in der Engine). Geht sofort an die Engine, wenn der Platz
    /// diese Art trägt, sonst sobald das Modell sie bringt. Ohne Song (Mock, ohne Plan Kanal)
    /// wirkungslos.
    pub fn set_insert_param(
        &mut self,
        track: TrackId,
        slot: usize,
        kind: InsertKind,
        param: u8,
        value: f32,
    ) {
        self.sync_hold();
        if let Some(plans) = &mut self.plans {
            let waits = plans.set_insert_param(&mut self.tx, track, slot, kind, param, value);
            if waits {
                self.latency_hint.get_or_insert(true);
            }
        }
    }

    /// Wählt den Insert Platz, dessen Spektrum das EQ Fenster zeigt: Spur (`None` ist der Master)
    /// und Platz, `None` schaltet den Abgriff der Engine aus (ADR 0050).
    pub fn set_analyzer(&mut self, target: Option<(Option<TrackId>, usize)>) {
        self.analyzer = target;
        self.apply_analyzer();
    }

    /// Die Kette der Spur (`None` ist der Master) in der Engine, `None` ohne Kette.
    fn insert_target(&self, track: Option<TrackId>) -> Option<InsertTarget> {
        match track {
            None => Some(InsertTarget::Master),
            Some(track) => {
                let chain = self.plans.as_ref()?.insert_chain(track)?;
                Some(InsertTarget::Plan(chain))
            }
        }
    }

    /// Fordert bei der Engine an, was gewünscht ist: eine Spur ohne Kette gibt es nicht, dann
    /// bleibt der Abgriff aus.
    fn apply_analyzer(&mut self) {
        let request = self
            .analyzer
            .and_then(|(track, slot)| Some((self.insert_target(track)?, slot)));
        if let Some(port) = &mut self.spectrum {
            port.set_request(request);
        }
    }

    /// Das neue Spektrum des gewählten Platzes, wenn eines fällig ist.
    pub fn poll_spectrum(&mut self) -> Option<Spectrum> {
        if self.analyzer.is_some() {
            self.apply_analyzer();
        }
        self.spectrum.as_mut()?.poll()
    }

    /// Absenkung des Effekts im Platz `slot` der Spur (`None` ist der Master) in dB, 0 ohne
    /// Kette, im Bypass und bei gestoppter Wiedergabe (ADR 0067).
    pub fn insert_reduction(&self, track: Option<TrackId>, slot: usize) -> f32 {
        self.insert_target(track)
            .map_or(0.0, |target| self.reductions.read(target, slot))
    }

    /// Was die Tonhöhen Korrektur im Platz `slot` der Spur (`None` ist der Master) gerade hört
    /// (ADR 0070).
    pub fn insert_pitch(&self, track: Option<TrackId>, slot: usize) -> Option<PitchReading> {
        self.reductions.read_pitch(self.insert_target(track)?, slot)
    }

    /// Verzögerung des Effekts im Platz `slot` der Spur (`None` ist der Master) in Millisekunden,
    /// `None`, solange er nicht rechnet (ADR 0070).
    pub fn insert_delay(&self, track: Option<TrackId>, slot: usize) -> Option<f32> {
        self.reductions.read_delay(self.insert_target(track)?, slot)
    }

    /// Wie [`Self::set_insert_param`] für den Master Platz `slot`.
    pub fn set_master_insert_param(
        &mut self,
        slot: usize,
        kind: InsertKind,
        param: u8,
        value: f32,
    ) {
        self.sync_hold();
        if let Some(plans) = &mut self.plans {
            let waits = plans.set_master_insert_param(&mut self.tx, slot, kind, param, value);
            if waits {
                self.latency_hint.get_or_insert(true);
            }
        }
    }

    /// Reicht einen neuen Plan an die Engine und gibt zurückgekommene Pläne frei (außerhalb des
    /// Audio Threads). Übergibt dann anstehende Ereignisse, die Songposition (siehe
    /// `Self::position_event`), Playhead bei Änderung und die Pegel jeder Spur und des Masters
    /// aus der Engine (siehe [`meter_events`]).
    pub fn poll(&mut self, sink: &mut dyn FnMut(Event)) {
        self.poll_at(std::time::Instant::now(), sink);
    }

    /// Wie [`BridgeCore::poll`], mit der Zeit `now` für den Abstand der Positionsmeldungen.
    fn poll_at(&mut self, now: std::time::Instant, sink: &mut dyn FnMut(Event)) {
        self.deliver_plans();
        self.report_saturation();
        self.observe_master_take(self.position.motion());
        while let Some(event) = self.pending.pop_front() {
            sink(event);
        }
        if let Some(event) = self.position_event(now) {
            sink(event);
        }
        let head = self.playhead.load(Ordering::Relaxed);
        if head != self.last_playhead {
            self.last_playhead = head;
            sink(Event::Playhead {
                step: u16::try_from(head).unwrap_or(u16::MAX),
            });
        }
        let plan_tracks = self.plans.as_ref().map_or(&[][..], PlanInbox::tracks);
        meter_events_with_plan(&self.meters, &self.meter_tracks, plan_tracks, sink);
    }

    /// Meldet einmal je Überschreitung, dass der Latenzausgleich an seine Grenze stößt
    /// (ADR 0055).
    fn report_saturation(&mut self) {
        let saturated = self.engine_latency.saturated();
        if saturated && !self.saturation_reported {
            eprintln!(
                "arpeo: der Latenzausgleich reicht nur bis {} Frames, Spuren mit mehr Latenz \
                 laufen versetzt",
                rustdaw_engine::MAX_COMPENSATION_FRAMES
            );
        }
        self.saturation_reported = saturated;
    }

    /// Der Tick des Materials, das gerade am Abgriff des Master Ausgangs ankommt.
    fn output_tick(&self) -> u64 {
        crate::latency::output_tick(
            self.position_tick(),
            self.engine_latency.frames(),
            self.plans.as_ref().and_then(PlanInbox::tempo),
            self.sample_rate,
            self.bpm,
        )
    }
}

impl BridgeCore {
    /// Reicht einen angekommenen Plan an die Engine (danach den Sprung nach einem Neustart) und
    /// gibt zurückgekommene Pläne frei, außerhalb des Audio Threads.
    fn deliver_plans(&mut self) {
        self.sync_hold();
        match &mut self.plans {
            Some(plans) => {
                // Der Sprung folgt dem Plan im Ring, die Engine nimmt den Plan vor den Befehlen.
                if plans.deliver(&mut self.tx).is_some() {
                    if let Some(tick) = self.resume.take() {
                        let _ = self.tx.send(EngineCommand::Seek { tick });
                        self.position_forced = true;
                    }
                    // Der neue Plan kann eine Master Lane bringen oder nehmen.
                    self.apply_master_gain();
                }
            }
            None => self.tx.reclaim(),
        }
        self.collect_slot_meters();
    }

    /// [`Event::Position`] aus der Engine, sobald sie einen Plan hat: bei jeder Änderung, aber
    /// höchstens alle [`POSITION_INTERVAL`], nach `Stop` und `Seek` einmal sofort. Ohne Plan
    /// (Kennung 0) gibt es keine Meldung, dann gilt für die Anzeige weiter der Step des
    /// Testmusters.
    fn position_event(&mut self, now: std::time::Instant) -> Option<Event> {
        let position = self.position.read();
        if position.plan == 0 {
            return None;
        }
        let shown = self.shown_tick(position.tick);
        let due = match self.last_position {
            None => true,
            Some((last, at)) => {
                self.position_forced
                    || ((last != position || shown != self.last_shown)
                        && now.duration_since(at) >= POSITION_INTERVAL)
            }
        };
        if !due {
            return None;
        }
        self.position_forced = false;
        self.last_position = Some((position, now));
        self.last_shown = shown;
        Some(Event::Position {
            tick: shown,
            plan: position.plan,
        })
    }

    /// Der Tick, den der Spieler jetzt hört, für die Anzeige des Abspielkopfes: die Position
    /// der Engine abzüglich der Laufzeit bis zum Ohr ([`crate::latency`]). Zwischen zwei
    /// Blöcken läuft er mit der Zeit weiter, die Anzeige ruckelt so nicht im Takt der Blöcke.
    /// Im Stillstand und ohne Ausgabestream gilt die Position der Engine unverändert.
    fn shown_tick(&mut self, raw: u64) -> u64 {
        let Some(health) = self.health.as_ref().filter(|_| self.playing) else {
            self.monotonic.reset();
            return raw;
        };
        let lag = crate::latency::output_lag_micros(
            &health.output_timing(self.engine_latency.frames(), self.output_buffer),
            self.sample_rate,
        );
        // Mit dem Plan folgt die Anzeige der ganzen Tempo Karte (Wechsel, Rampen), ohne ihn
        // gilt das Transport Tempo als konstante Näherung.
        let heard = match self.plans.as_ref().and_then(PlanInbox::tempo) {
            Some((table, rate)) => crate::latency::heard_tick_in(raw, lag, table, rate),
            None => crate::latency::heard_tick(raw, lag, self.bpm),
        };
        self.monotonic.filter(raw, heard)
    }

    /// Hängt den Zustand des Ausgabestreams ein, aus dem die Laufzeit bis zum Ohr kommt.
    pub fn set_health(&mut self, health: Arc<StreamHealth>) {
        self.health = Some(health);
    }

    /// Wie weit der Ton jetzt hinter der Position der Engine liegt, in Mikrosekunden. Ohne
    /// Ausgabestream nur die Latenz der Engine.
    pub fn output_lag_micros(&self) -> u64 {
        let timing = match &self.health {
            Some(h) => h.output_timing(self.engine_latency.frames(), self.output_buffer),
            None => crate::latency::OutputTiming {
                engine_frames: self.engine_latency.frames(),
                ..Default::default()
            },
        };
        crate::latency::output_lag_micros(&timing, self.sample_rate)
    }
}

/// Angaben zum geöffneten Ausgabegerät für die Anzeige in der Titelleiste.
#[cfg(feature = "audio")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    /// Name des cpal Hosts, etwa "ALSA".
    pub host: String,
    /// Abtastrate in Hz.
    pub sample_rate: u32,
    /// Feste Puffergröße in Frames, `None` bei der Voreinstellung des Treibers.
    pub buffer: Option<u32>,
}

/// Fasst Host Name und Stream Konfiguration zu [`DeviceInfo`] zusammen.
#[cfg(feature = "audio")]
pub fn device_info(host: &str, config: &cpal::StreamConfig) -> DeviceInfo {
    DeviceInfo {
        host: host.to_owned(),
        sample_rate: config.sample_rate,
        buffer: match config.buffer_size {
            cpal::BufferSize::Fixed(frames) => Some(frames),
            cpal::BufferSize::Default => None,
        },
    }
}

/// Die Bausteine, die sich der [`EngineBridge`] und die Steuerung der Ausgabe teilen.
#[cfg(feature = "audio")]
#[derive(Clone)]
pub struct BridgeParts {
    /// Der Kern, in den eine neue Engine eingehängt wird.
    pub core: Rc<RefCell<BridgeCore>>,
    /// Zähler für Fehler und Aussetzer.
    pub health: Arc<StreamHealth>,
    /// Der Thread, dem die Streams gehören.
    pub host: Rc<StreamHost>,
}

/// Was ein gestarteter Stream zurückmeldet: was läuft und der Zugang zur neuen Engine.
#[cfg(feature = "audio")]
pub type Started = Result<(Opened, EngineHandle), String>;

/// Öffnet einen Stream für `plan` im Thread des Hosts, mit einer neuen Engine für die gewählte
/// Rate. Kehrt sofort zurück, das Ergebnis kommt aus dem Kanal. Der laufende Stream bleibt, bis
/// der neue spielt, und bleibt für immer, wenn der neue scheitert.
///
/// Die Engine bekommt die Master Verstärkung des Kerns, ihre Pegelbank kommt mit dem
/// [`EngineHandle`] zurück. Der Audio Callback misst die
/// Zeit je Block und zählt Blöcke, die länger dauerten als sie lang sind, als Aussetzer. Er
/// merkt sich außerdem Frames und Ausgabe Latenz jedes Blocks ([`StreamHealth::note_block`]).
#[cfg(feature = "audio")]
pub fn start_output(
    host: &StreamHost,
    plan: StreamPlan,
    core: &BridgeCore,
    health: &Arc<StreamHealth>,
) -> std::sync::mpsc::Receiver<Started> {
    let (reply, started) = std::sync::mpsc::channel();
    let gain = core.master_gain();
    let health = Arc::clone(health);
    host.run(move |slot| {
        let health_error = Arc::clone(&health);
        let make = move |rate: u32, channels: u16| {
            let (mut engine, handle) = new_engine(rate as f32);
            let mut master = MasterStage::new(gain, rate as f32);
            let mut scratch = [0.0f32; SCRATCH_LEN];
            let channels = usize::from(channels);
            let mut denormals_off = false;
            let callback: Callback = Box::new(move |data: &mut [f32], delay| {
                // Der Schalter gilt je Thread, also im Callback und nur beim ersten Aufruf.
                if !denormals_off {
                    enable_ftz_daz();
                    denormals_off = true;
                }
                health.begin_block();
                let begin = std::time::Instant::now();
                render_block(&mut engine, &mut scratch, data, channels, &mut master);
                let frames = data.len().checked_div(channels).unwrap_or(0);
                if deadline_missed(begin.elapsed(), frames, rate) {
                    health.mark_overrun();
                }
                health.note_block(frames, delay);
            });
            (callback, handle)
        };
        // Läuft unter ALSA im Audio Thread: nur zählen, nicht ausgeben.
        let on_error = move |err: cpal::Error| health_error.mark_issue(issue_of(&err));
        let result = open_output(&plan, make, on_error).map(|(stream, opened, handle)| {
            slot.replace(stream);
            (opened, handle)
        });
        // Ist die Oberfläche weg, hört niemand mehr zu.
        let _ = reply.send(result);
    });
    started
}

/// Die Folge von Versuchen, die gemerkte Auswahl zu öffnen: erst alles, dann nur das Gerät, dann
/// der Standard. Gleiche Versuche stehen nur einmal da.
#[cfg(feature = "audio")]
pub fn fallback_plans(conf: &AudioConf) -> Vec<StreamPlan> {
    let full = StreamPlan {
        output: conf.output.clone(),
        sample_rate: conf.sample_rate,
        buffer: conf.buffer,
    };
    let device_only = StreamPlan {
        output: conf.output.clone(),
        ..StreamPlan::default()
    };
    let mut plans = Vec::new();
    for plan in [full, device_only, StreamPlan::default()] {
        if !plans.contains(&plan) {
            plans.push(plan);
        }
    }
    plans
}

/// Brücke zum echten Audio Gerät: Engine im cpal Callback, Befehle und Ereignisse über
/// [`BridgeCore`].
///
/// Der Stream gehört dem Thread des [`StreamHost`], mit dem Drop der letzten Referenz endet
/// der Ton.
#[cfg(feature = "audio")]
pub struct EngineBridge {
    // Nur die `EngineLink` Impl hinter `gui` liest den Kern.
    #[cfg_attr(not(feature = "gui"), allow(dead_code))]
    core: Rc<RefCell<BridgeCore>>,
    // Nur die `EngineLink` Impl hinter `gui` meldet Stream Fehler.
    #[cfg_attr(not(feature = "gui"), allow(dead_code))]
    health: Arc<StreamHealth>,
    #[cfg_attr(not(feature = "gui"), allow(dead_code))]
    error_reported: bool,
    host: Option<Rc<StreamHost>>,
    device: Option<DeviceInfo>,
    opened: Option<Opened>,
    // Nur die `EngineLink` Impl hinter `gui` nimmt auf.
    #[cfg_attr(not(feature = "gui"), allow(dead_code))]
    record: crate::record_port::RecordPort,
}

#[cfg(feature = "audio")]
impl EngineBridge {
    /// Öffnet das Standard Ausgabegerät. Gelingt das nicht, etwa ohne Soundkarte in der CI,
    /// steht eine Zeile auf stderr und die Brücke läuft ohne Ton weiter, statt zu paniken.
    pub fn start() -> Self {
        match Self::open(&StreamPlan::default()) {
            Ok(bridge) => bridge,
            Err(err) => {
                eprintln!("arpeo: kein Audio ({err}), die Oberflaeche laeuft ohne Ton");
                Self::silent()
            }
        }
    }

    /// Öffnet das Standard Ausgabegerät und meldet den Fehler, statt still weiterzulaufen.
    ///
    /// Für Aufrufer, die bei fehlendem Gerät etwas anderes tun wollen als [`Self::start`],
    /// etwa auf die Mock Engine der Oberfläche zurückfallen.
    pub fn try_start() -> Result<Self, Box<dyn std::error::Error>> {
        Self::open(&StreamPlan::default()).map_err(Into::into)
    }

    /// Öffnet die gemerkte Auswahl. Geht etwas nicht, folgt der nächste Versuch aus
    /// [`fallback_plans`], zuletzt der Standard. Die Meldungen sagen, was nicht ging.
    /// Ein Fehler kommt nur, wenn auch der Standard scheitert.
    pub fn try_start_with(
        conf: &AudioConf,
    ) -> Result<(Self, Vec<String>), Box<dyn std::error::Error>> {
        let mut notices = Vec::new();
        let mut last = String::from("keine Versuche");
        for plan in fallback_plans(conf) {
            match Self::open(&plan) {
                Ok(bridge) => {
                    bridge
                        .core
                        .borrow_mut()
                        .set_record_input(conf.input.clone());
                    bridge
                        .core
                        .borrow_mut()
                        .set_record_channels(conf.input_channels);
                    return Ok((bridge, notices));
                }
                Err(err) => {
                    let what = plan.output.as_deref().unwrap_or("Standardgerät");
                    notices.push(format!("Ausgabe \"{what}\" nicht möglich ({err})"));
                    last = err;
                }
            }
        }
        Err(last.into())
    }

    /// Die Spuren der Engine beim Start. Auch die stumme Brücke liefert die Demo Spuren, damit
    /// das Raster ohne Soundkarte bedienbar bleibt, die Klicks verhallen dann nur.
    pub fn initial_tracks(&self) -> Vec<InitialTrack> {
        self.core.borrow().initial_tracks()
    }

    /// Angaben zum geöffneten Ausgabegerät beim Start, `None` bei der stummen Brücke.
    pub fn device_info(&self) -> Option<&DeviceInfo> {
        self.device.as_ref()
    }

    /// Was beim Start geöffnet wurde (Gerät, Rate, Kanäle, Puffer), `None` bei der stummen
    /// Brücke.
    pub fn opened(&self) -> Option<&Opened> {
        self.opened.as_ref()
    }

    /// Die geteilten Bausteine für die Steuerung der Ausgabe. `None` bei der stummen Brücke,
    /// die keinen Stream hat.
    pub fn parts(&self) -> Option<BridgeParts> {
        Some(BridgeParts {
            core: Rc::clone(&self.core),
            health: Arc::clone(&self.health),
            host: Rc::clone(self.host.as_ref()?),
        })
    }

    /// Leser der Master Lautheit (LUFS, True Peak), startet beim ersten Aufruf den Messthread
    /// (siehe [`BridgeCore::loudness`]).
    pub fn loudness(&self) -> LoudnessReader {
        self.core.borrow_mut().loudness()
    }

    /// Port der Master Lautheit für den Vollbild Mixer. Er startet den Messthread erst beim
    /// ersten Lesen und bleibt über einen Wechsel der Engine gültig (siehe
    /// [`crate::loudness_port::UiLoudness`]).
    #[cfg(feature = "gui")]
    pub fn loudness_port(&self) -> crate::loudness_port::UiLoudness {
        crate::loudness_port::UiLoudness::new(Rc::clone(&self.core))
    }

    /// Schließt den Weg der Pläne aus dem Thread des Songs an (siehe
    /// [`BridgeCore::connect_plans`]).
    pub fn connect_plans(&self, plans: PlanInbox) {
        self.core.borrow_mut().connect_plans(plans);
    }

    /// Schaltet den Override einer Automation Lane (siehe [`BridgeCore::set_lane_override`]).
    pub fn set_lane_override(&self, lane: u32, on: bool) {
        self.core.borrow_mut().set_lane_override(lane, on);
    }

    /// Brücke ohne Gerät. Transport und Tempo werden bestätigt, gerendert wird nichts und der
    /// Pegel bleibt 0.
    pub fn silent() -> Self {
        // Die Engine wird nie gerendert und gleich verworfen, `send` ignoriert den Fehler.
        let (core, _engine) = BridgeCore::demo(48_000.0);
        Self {
            core: Rc::new(RefCell::new(core)),
            health: Arc::default(),
            error_reported: false,
            host: None,
            device: None,
            opened: None,
            record: crate::record_port::RecordPort::default(),
        }
    }

    /// Öffnet den Ausgabestream wie `daw` (f32 Format, Mehrkanal über `render_block`) und wartet
    /// darauf. Das blockiert, aber nur beim Start, bevor es ein Fenster gibt.
    fn open(plan: &StreamPlan) -> Result<Self, String> {
        // Die Demo Engine hier ist ein Platzhalter für die Spuren: die echte entsteht mit der
        // Rate des Geräts im Stream Thread und wird gleich danach eingehängt.
        let (mut core, _placeholder) = BridgeCore::demo(48_000.0);
        let health = Arc::new(StreamHealth::default());
        let host = Rc::new(StreamHost::spawn());
        let started = start_output(&host, plan.clone(), &core, &health);
        let (opened, handle) = started
            .recv()
            .map_err(|_| "der Audio Thread ist nicht erreichbar".to_owned())??;
        core.adopt(handle);
        core.set_midi_backend(Box::new(crate::midi_input::MidirBackend));
        core.set_output_buffer(opened.buffer);
        core.set_health(Arc::clone(&health));
        eprintln!(
            "arpeo: Ausgabe {} mit {} Hz, {} Kanaele",
            opened.device, opened.sample_rate, opened.channels
        );
        let record = crate::record_port::RecordPort::with_monitor(core.monitor_slot());
        Ok(Self {
            core: Rc::new(RefCell::new(core)),
            health,
            error_reported: false,
            host: Some(host),
            device: Some(DeviceInfo {
                host: opened.host.clone(),
                sample_rate: opened.sample_rate,
                buffer: opened.buffer,
            }),
            opened: Some(opened),
            record,
        })
    }
}

#[cfg(all(feature = "audio", feature = "gui"))]
impl EngineBridge {
    /// Öffnet oder schließt den Eingabestream nur zum Mithören (ADR 0027).
    fn sync_monitor_stream(&mut self) {
        let Some(host) = self.host.as_deref() else {
            return;
        };
        let core = self.core.borrow();
        self.record.sync_monitor(
            host,
            crate::record_port::MonitorKey {
                input: core.record_input().map(str::to_owned),
                channels: core.record_channels(),
                rate: core.sample_rate(),
                generation: core.engine_generation(),
            },
            core.any_monitored(),
        );
    }
}

/// Das Live Ereignis der Oberfläche als das der Engine (ADR 0045).
#[cfg(feature = "gui")]
pub fn live_of(msg: rustdaw_ui::link::LiveMsg) -> LiveNote {
    use rustdaw_ui::link::LiveMsg;
    match msg {
        LiveMsg::On {
            track,
            pitch,
            velocity,
        } => LiveNote::on(track, pitch, velocity),
        LiveMsg::Off { track, pitch } => LiveNote::off(track, pitch),
        LiveMsg::AllOff { track } => LiveNote::all_off(track),
    }
}

/// Die Messwerte der Tonhöhen Korrektur, wie die Oberfläche sie kennt (ADR 0070).
#[cfg(feature = "gui")]
#[cfg_attr(not(feature = "audio"), allow(dead_code))]
fn pitch_frame(reading: &PitchReading) -> rustdaw_ui::link::PitchFrame {
    use rustdaw_model::KeyMode;
    rustdaw_ui::link::PitchFrame {
        tone: reading.tone.map(|tone| rustdaw_ui::link::ToneFrame {
            pitch: tone.pitch,
            target: tone.target,
            cents: tone.cents,
        }),
        key: reading.key.map(|key| {
            let mode = if key.minor {
                KeyMode::Minor
            } else {
                KeyMode::Major
            };
            (key.tonic, mode)
        }),
        certainty: reading.certainty,
        notes: reading.notes,
    }
}

#[cfg(all(feature = "audio", feature = "gui"))]
impl rustdaw_ui::link::EngineLink for EngineBridge {
    fn send(&mut self, cmd: Command) {
        self.core.borrow_mut().send(cmd);
    }

    fn start_recording(&mut self) {
        let Some(host) = self.host.as_deref() else {
            return;
        };
        let core = self.core.borrow();
        self.record.start(
            host,
            core.record_input().map(str::to_owned),
            core.record_channels(),
            core.sample_rate(),
            (core.position_tick(), core.position_reader()),
            core.output_clock(),
        );
        drop(core);
        self.core.borrow_mut().set_input_take(true);
    }

    fn start_master_recording(&mut self) {
        self.core.borrow_mut().start_master_take();
    }

    fn stop_recording(&mut self) {
        if let Some(host) = self.host.as_deref() {
            self.record.stop(host);
        }
        self.core.borrow_mut().set_input_take(false);
        self.core.borrow_mut().stop_master_take();
        // Das Mithören läuft nach der Aufnahme weiter, wenn eine Spur überwacht wird.
        self.sync_monitor_stream();
    }

    fn position_held(&self) -> bool {
        self.core.borrow().position_held()
    }

    fn set_monitor(&mut self, track: usize, on: bool) {
        self.core.borrow_mut().set_monitor(track, on);
        self.sync_monitor_stream();
    }

    fn live_note(&mut self, msg: rustdaw_ui::link::LiveMsg) {
        self.core.borrow().live_note(live_of(msg));
    }

    fn set_live_target(&mut self, track: Option<usize>) {
        self.core.borrow().set_live_target(track);
    }

    fn take_played_notes(&mut self) -> Vec<(u8, u8)> {
        self.core.borrow_mut().take_midi_played()
    }

    fn take_controls(&mut self) -> Vec<rustdaw_ui::midi_learn::ControlMove> {
        use rustdaw_ui::midi_learn::{ControlMove, MidiControl};
        let moves = self.core.borrow().control_surface().take();
        moves
            .into_iter()
            .filter_map(|((channel, number), value)| {
                let control = MidiControl::new(channel, number)?;
                Some(ControlMove { control, value })
            })
            .collect()
    }

    fn controls_epoch(&self) -> u64 {
        self.core.borrow().control_surface().epoch()
    }

    fn claim_controls(&mut self, controls: &[rustdaw_ui::midi_learn::MidiControl], learning: bool) {
        let claimed: Vec<_> = controls.iter().map(|c| (c.channel(), c.number())).collect();
        self.core
            .borrow()
            .control_surface()
            .claim(&claimed, learning);
    }

    fn set_audio_log(&mut self, minutes: u32) {
        self.core.borrow_mut().set_audio_log(minutes);
    }

    fn save_audio_log(&mut self) {
        self.core.borrow_mut().save_audio_log();
    }

    fn poll_live_take(&mut self) -> Option<rustdaw_ui::link::LiveTake> {
        let b = self.record.poll_live()?;
        Some(rustdaw_ui::link::LiveTake {
            start: rustdaw_model::Tick(b.start_tick),
            lead_micros: b.lead_micros,
            wait_micros: b.wait_micros,
            sample_rate: b.sample_rate,
            frames_per_peak: b.frames_per_peak,
            peaks: b.peaks,
            lost: b.lost,
        })
    }

    fn set_analyzer(
        &mut self,
        target: Option<(rustdaw_ui::popup::effect_logic::InsertOwner, usize)>,
    ) {
        use rustdaw_ui::popup::effect_logic::InsertOwner;
        let target = target.map(|(owner, slot)| match owner {
            InsertOwner::Track(id) => (Some(id), slot),
            InsertOwner::Master => (None, slot),
        });
        self.core.borrow_mut().set_analyzer(target);
    }

    fn poll_spectrum(&mut self) -> Option<rustdaw_ui::link::SpectrumFrame> {
        let s = self.core.borrow_mut().poll_spectrum()?;
        Some(rustdaw_ui::link::SpectrumFrame {
            sample_rate: s.sample_rate,
            pre_db: s.pre_db,
            post_db: s.post_db,
        })
    }

    fn insert_reduction(
        &self,
        (owner, slot): (rustdaw_ui::popup::effect_logic::InsertOwner, usize),
    ) -> f32 {
        use rustdaw_ui::popup::effect_logic::InsertOwner;
        let track = match owner {
            InsertOwner::Track(id) => Some(id),
            InsertOwner::Master => None,
        };
        self.core.borrow().insert_reduction(track, slot)
    }

    fn insert_pitch(
        &self,
        (owner, slot): (rustdaw_ui::popup::effect_logic::InsertOwner, usize),
    ) -> Option<rustdaw_ui::link::PitchFrame> {
        let reading = self.core.borrow().insert_pitch(owner.track(), slot)?;
        Some(pitch_frame(&reading))
    }

    fn insert_loudness(
        &self,
        (owner, slot): (rustdaw_ui::popup::effect_logic::InsertOwner, usize),
    ) -> Option<rustdaw_ui::loudness::LoudnessFrame> {
        let report = self.core.borrow().insert_loudness(owner.track(), slot)?;
        Some(crate::loudness_port::frame_of(&report))
    }

    fn reset_insert_loudness(
        &mut self,
        (owner, slot): (rustdaw_ui::popup::effect_logic::InsertOwner, usize),
    ) {
        self.core
            .borrow()
            .reset_insert_loudness(owner.track(), slot);
    }

    fn hold_loudness(&mut self, on: bool) {
        self.core.borrow_mut().hold_loudness(on);
    }

    fn insert_delay(
        &self,
        (owner, slot): (rustdaw_ui::popup::effect_logic::InsertOwner, usize),
    ) -> Option<f32> {
        self.core.borrow().insert_delay(owner.track(), slot)
    }

    fn take_recordings(&mut self) -> Vec<rustdaw_ui::link::Recorded> {
        use rustdaw_ui::link::{Landing, Recorded};
        let (logs, master) = {
            let mut core = self.core.borrow_mut();
            (core.take_audio_logs(), core.take_master_takes())
        };
        let resampled = master.into_iter().map(|m| {
            let t = crate::record_port::take_of(m.result, m.start_tick, false);
            Recorded {
                path: t.path,
                start: rustdaw_model::Tick(t.start_tick),
                lead_micros: 0,
                wait_micros: m.wait_micros,
                note: t.note,
                landing: Landing::NewTrackStarting("Resample".to_owned()),
            }
        });
        let logged = logs.into_iter().map(|log| {
            let (path, note) = match log.result {
                Ok(saved) => (Some(saved.path), None),
                Err(why) => (None, Some(why)),
            };
            Recorded {
                path,
                start: rustdaw_model::Tick(log.end_tick),
                lead_micros: 0,
                wait_micros: Some(0),
                note,
                landing: if log.playing {
                    Landing::NewTrackEnding("Audio Log".to_owned())
                } else {
                    Landing::SavedOnly
                },
            }
        });
        self.record
            .take()
            .into_iter()
            .map(|t| Recorded {
                path: t.path,
                start: rustdaw_model::Tick(t.start_tick),
                lead_micros: t.lead_micros,
                wait_micros: t.wait_micros,
                note: t.note,
                landing: Landing::Armed,
            })
            .chain(logged)
            .chain(resampled)
            .collect()
    }

    fn poll(&mut self, sink: &mut dyn FnMut(Event)) {
        // Eine neue Wahl von Eingang oder Engine öffnet den Stream zum Mithören neu.
        self.sync_monitor_stream();
        // UI Thread: einen Stream Fehler genau einmal melden, nicht bei jedem Poll.
        if !self.error_reported && self.health.has_failed() {
            self.error_reported = true;
            let what = self.health.last_fault().map_or("", StreamFault::text);
            eprintln!(
                "arpeo: der Audio Stream hat einen Fehler gemeldet ({what}), der Ton kann fehlen"
            );
        }
        self.core.borrow_mut().poll(sink);
    }

    fn set_insert_param(
        &mut self,
        track: TrackId,
        slot: usize,
        kind: rustdaw_ui::fx_params::FxKind,
        index: usize,
        value: f32,
    ) {
        let Ok(param) = u8::try_from(index) else {
            return;
        };
        self.core.borrow_mut().set_insert_param(
            track,
            slot,
            crate::insert_model::insert_kind(kind),
            param,
            value,
        );
    }

    fn set_master_insert_param(
        &mut self,
        slot: usize,
        kind: rustdaw_ui::fx_params::FxKind,
        index: usize,
        value: f32,
    ) {
        let Ok(param) = u8::try_from(index) else {
            return;
        };
        self.core.borrow_mut().set_master_insert_param(
            slot,
            crate::insert_model::insert_kind(kind),
            param,
            value,
        );
    }
}

#[cfg(test)]
mod loudness_tests;
#[cfg(all(test, feature = "gui"))]
mod midiwait_tests;
#[cfg(all(test, feature = "gui"))]
mod recordwait_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{ParamId, TrackId};

    /// Demo Kern mit Kick auf Step 0, damit der erste Block klingt. Der Start ist sonst leer.
    fn audible_demo(sample_rate: f32) -> (BridgeCore, Engine) {
        let (mut core, engine) = BridgeCore::demo(sample_rate);
        core.send(Command::ToggleStep {
            track: TrackId(0),
            step: 0,
        });
        // Die Bestätigung des Steps gehört nicht zu dem, was die Tests prüfen.
        core.pending.clear();
        (core, engine)
    }

    const SR: f32 = 48_000.0;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    fn events(core: &mut BridgeCore) -> Vec<Event> {
        events_at(core, std::time::Instant::now())
    }

    /// Die Ereignisse zur Zeit `now`, unabhängig davon, wie schnell der Test läuft.
    fn events_at(core: &mut BridgeCore, now: std::time::Instant) -> Vec<Event> {
        let mut got = Vec::new();
        core.poll_at(now, &mut |e| got.push(e));
        got
    }

    fn master_level(events: &[Event]) -> Level {
        events
            .iter()
            .find_map(|e| match e {
                Event::Level {
                    target: MeterTarget::Master,
                    level,
                } => Some(*level),
                _ => None,
            })
            .expect("poll must report a master level")
    }

    // initial tracks

    #[test]
    fn the_core_starts_with_an_empty_pattern_and_plays_silence() {
        let (mut core, mut engine) = BridgeCore::demo(SR);
        let tracks = core.initial_tracks();
        let names: Vec<&str> = tracks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["kick", "snare", "hat"]);
        assert!(tracks.iter().all(|t| t.steps.len() == 16));
        assert!(tracks.iter().all(|t| t.steps.iter().all(|&on| !on)));
        core.send(Command::Play);
        let mut out = vec![0.0f32; 4096];
        for _ in 0..8 {
            engine.render(&mut out);
            assert!(
                out.iter().all(|&s| s == 0.0),
                "an empty pattern must stay silent"
            );
        }
        assert!(engine.pattern_snapshot().iter().flatten().all(|&on| !on));
    }

    // translate

    #[test]
    fn translate_passes_play_and_stop_through() {
        assert!(matches!(
            translate(Command::Play),
            Some(EngineCommand::Play)
        ));
        assert!(matches!(
            translate(Command::Stop),
            Some(EngineCommand::Stop)
        ));
    }

    #[test]
    fn translate_maps_tempo_to_set_bpm_within_20_and_400() {
        for (asked, sent) in [(133.0, 133.0), (5.0, 20.0), (1000.0, 400.0)] {
            match translate(Command::SetTempo { bpm: asked }) {
                Some(EngineCommand::SetBpm(b)) => assert!(close(b, sent), "{asked} -> {b}"),
                other => panic!("unexpected {other:?}"),
            }
        }
    }

    #[test]
    fn translate_drops_non_finite_tempo() {
        assert!(translate(Command::SetTempo { bpm: f32::NAN }).is_none());
        assert!(translate(Command::SetTempo { bpm: f32::INFINITY }).is_none());
    }

    #[test]
    fn translate_maps_toggle_step_to_usize_indices() {
        let cmd = Command::ToggleStep {
            track: TrackId(2),
            step: 15,
        };
        assert!(matches!(
            translate(cmd),
            Some(EngineCommand::ToggleStep { track: 2, step: 15 })
        ));
    }

    #[test]
    fn translate_ignores_set_param_for_now() {
        let cmd = Command::SetParam {
            param: ParamId(1),
            value: 0.5,
        };
        assert!(translate(cmd).is_none());
    }

    // BridgeCore

    #[test]
    fn play_stop_and_tempo_are_confirmed_by_transport_events() {
        let (mut core, _engine) = BridgeCore::demo(SR);
        core.send(Command::Play);
        core.send(Command::SetTempo { bpm: 140.0 });
        core.send(Command::Stop);
        core.send(Command::SetTempo { bpm: 9999.0 });
        let transports: Vec<Event> = events(&mut core)
            .into_iter()
            .filter(|e| matches!(e, Event::Transport { .. }))
            .collect();
        assert_eq!(
            transports,
            vec![
                Event::Transport {
                    playing: true,
                    bpm: 120.0
                },
                Event::Transport {
                    playing: true,
                    bpm: 140.0
                },
                Event::Transport {
                    playing: false,
                    bpm: 140.0
                },
                Event::Transport {
                    playing: false,
                    bpm: 400.0
                },
            ]
        );
    }

    #[test]
    fn set_param_and_bad_tempo_leave_the_state_alone() {
        let (mut core, _engine) = BridgeCore::demo(SR);
        core.send(Command::SetParam {
            param: ParamId(0),
            value: 1.0,
        });
        core.send(Command::SetTempo { bpm: f32::NAN });
        assert!(
            events(&mut core)
                .iter()
                .all(|e| !matches!(e, Event::Transport { playing: true, .. })),
        );
    }

    #[test]
    fn sending_to_a_gone_engine_does_not_panic() {
        let (mut core, engine) = BridgeCore::demo(SR);
        drop(engine);
        core.send(Command::Play);
        core.send(Command::ToggleStep {
            track: TrackId(0),
            step: 1,
        });
        // Der Zustand der Brücke gilt trotzdem, die Oberfläche bleibt bedienbar.
        assert!(
            events(&mut core)
                .iter()
                .any(|e| matches!(e, Event::Transport { playing: true, .. }))
        );
    }

    #[test]
    fn poll_reports_a_level_every_time_and_the_playhead_only_on_change() {
        let (mut core, _engine) = BridgeCore::demo(SR);
        let first = events(&mut core);
        let second = events(&mut core);
        assert_eq!(master_level(&first).peak_l, 0.0);
        assert_eq!(master_level(&second).peak_l, 0.0);
        assert!(
            !first
                .iter()
                .chain(&second)
                .any(|e| matches!(e, Event::Playhead { .. })),
            "playhead did not move"
        );
    }

    // Engine und Brücke zusammen, ohne Soundkarte

    #[test]
    fn play_makes_the_first_block_audible_on_the_master_meter() {
        let (mut core, mut engine) = audible_demo(SR);
        let mut master = core.master_stage(SR);
        let mut scratch = [0.0; SCRATCH_LEN];
        let mut block = vec![0.0f32; 2 * 512];

        core.send(Command::Play);
        render_block(&mut engine, &mut scratch, &mut block, 2, &mut master);

        let got = events(&mut core);
        let level = master_level(&got);
        assert!(level.peak_l > 0.1, "{level:?}");
        assert!(level.peak_r > 0.1, "{level:?}");
        assert!(level.rms_l > 0.0);
        assert!(got.contains(&Event::Transport {
            playing: true,
            bpm: 120.0
        }));
    }

    #[test]
    fn a_stopped_engine_stays_silent() {
        let (mut core, mut engine) = BridgeCore::demo(SR);
        let mut master = core.master_stage(SR);
        let mut scratch = [0.0; SCRATCH_LEN];
        let mut block = vec![0.0f32; 2 * 512];
        render_block(&mut engine, &mut scratch, &mut block, 2, &mut master);
        let level = master_level(&events(&mut core));
        assert_eq!(level.peak_l, 0.0);
        assert_eq!(level.rms_l, 0.0);
    }

    #[test]
    fn toggle_step_reaches_the_engine() {
        let (mut core, mut engine) = BridgeCore::demo(SR);
        let mut master = core.master_stage(SR);
        let mut scratch = [0.0; SCRATCH_LEN];
        let mut block = vec![0.0f32; 2 * 64];
        assert!(!engine.pattern_snapshot()[0][1]);
        core.send(Command::ToggleStep {
            track: TrackId(0),
            step: 1,
        });
        render_block(&mut engine, &mut scratch, &mut block, 2, &mut master);
        assert!(engine.pattern_snapshot()[0][1]);
    }

    #[test]
    fn more_channels_get_left_and_right_and_silence_and_are_measured_on_the_stereo_mix() {
        let (mut core, mut engine) = audible_demo(SR);
        let mut master = core.master_stage(SR);
        let mut scratch = [0.0; SCRATCH_LEN];
        let channels = 6;
        // Mehr Frames als in den Zwischenpuffer passen, damit die Aufteilung laufen muss.
        let frames = SCRATCH_FRAMES + 100;
        let mut block = vec![9.0f32; channels * frames];

        core.send(Command::Play);
        render_block(&mut engine, &mut scratch, &mut block, channels, &mut master);

        let mut loudest = 0.0f32;
        for f in block.chunks_exact(channels) {
            loudest = loudest.max(f[0].abs());
            assert!(f[2..].iter().all(|&x| x == 0.0), "unused channels are zero");
        }
        assert!(loudest > 0.1);
        assert!(master_level(&events(&mut core)).peak_l > 0.1);
    }

    #[test]
    fn degenerate_channel_counts_and_empty_blocks_do_not_panic() {
        let (core, mut engine) = BridgeCore::demo(SR);
        let mut master = core.master_stage(SR);
        let mut scratch = [0.0; SCRATCH_LEN];
        render_block(&mut engine, &mut scratch, &mut [], 2, &mut master);
        render_block(&mut engine, &mut scratch, &mut [], 8, &mut master);
        render_block(&mut engine, &mut scratch, &mut [0.0; 16], 0, &mut master);
        render_block(&mut engine, &mut scratch, &mut [0.0; 16], 1, &mut master);
        render_block(&mut engine, &mut scratch, &mut [0.0; 7], 2, &mut master);
    }

    #[test]
    fn the_shown_tick_lags_the_engine_while_playing_and_follows_it_when_stopped() {
        let (mut core, _engine) = BridgeCore::demo(48_000.0);
        let health = Arc::new(StreamHealth::default());
        core.set_health(Arc::clone(&health));
        health.begin_block();
        health.note_block(4_800, Some(std::time::Duration::from_millis(50)));
        // Gestoppt: die Position der Engine unverändert.
        assert_eq!(core.shown_tick(10_000), 10_000);
        core.playing = true;
        core.bpm = 120.0;
        // Erster Wert nach dem Start: bleibt bei der Position, nicht dahinter.
        assert_eq!(core.shown_tick(10_000), 10_000);
        // Später: 100 ms Block + 50 ms Treiber hinter der Position (kaum Zeit vergangen),
        // das sind etwa 288 Ticks bei 120 BPM. Die Anzeige läuft nie rückwärts.
        let shown = core.shown_tick(20_000);
        assert!((19_600..20_000).contains(&shown), "{shown}");
        let again = core.shown_tick(20_000);
        assert!(again >= shown);
        // Stop setzt zurück.
        core.playing = false;
        assert_eq!(core.shown_tick(20_000), 20_000);
    }

    #[test]
    fn the_health_counts_rendered_frames_until_reset() {
        let health = StreamHealth::default();
        assert_eq!(health.since_block(), None);
        health.begin_block();
        assert!(health.since_block().is_some());
        health.note_block(64, None);
        health.note_block(64, None);
        assert_eq!(health.frames_rendered(), 128);
        health.reset();
        assert_eq!(health.frames_rendered(), 0);
        assert_eq!(health.since_block(), None);
    }

    #[test]
    fn stream_health_remembers_a_failure() {
        let health = StreamHealth::default();
        assert!(!health.has_failed());
        health.mark_failed();
        assert!(health.has_failed());
        health.mark_failed();
        assert!(health.has_failed());
    }

    #[test]
    fn samples_past_the_last_full_frame_are_silenced() {
        let (core, mut engine) = BridgeCore::demo(SR);
        let mut master = core.master_stage(SR);
        let mut scratch = [0.0; SCRATCH_LEN];
        // Stereo mit ungerader Länge: das letzte Sample gehört zu keinem Frame.
        let mut stereo = [1.0f32; 7];
        render_block(&mut engine, &mut scratch, &mut stereo, 2, &mut master);
        assert_eq!(stereo[6], 0.0);
        // Sechs Kanäle, 2 volle Frames plus 3 lose Samples.
        let mut surround = [1.0f32; 15];
        render_block(&mut engine, &mut scratch, &mut surround, 6, &mut master);
        assert!(surround[12..].iter().all(|&s| s == 0.0));
    }

    #[cfg(feature = "audio")]
    fn stream_config(rate: u32, buffer: cpal::BufferSize) -> cpal::StreamConfig {
        cpal::StreamConfig {
            channels: 2,
            sample_rate: rate,
            buffer_size: buffer,
        }
    }

    #[cfg(feature = "audio")]
    #[test]
    fn device_info_reports_host_rate_and_fixed_buffer() {
        let config = stream_config(48_000, cpal::BufferSize::Fixed(128));
        assert_eq!(
            device_info("ALSA", &config),
            DeviceInfo {
                host: "ALSA".to_owned(),
                sample_rate: 48_000,
                buffer: Some(128)
            }
        );
    }

    #[cfg(feature = "audio")]
    #[test]
    fn device_info_has_no_buffer_for_the_driver_default() {
        let config = stream_config(44_100, cpal::BufferSize::Default);
        let info = device_info("ALSA", &config);
        assert_eq!(info.sample_rate, 44_100);
        assert_eq!(info.buffer, None);
    }

    #[cfg(feature = "audio")]
    #[test]
    fn silent_bridge_still_confirms_the_transport_and_reports_silence() {
        let bridge = EngineBridge::silent();
        bridge.core.borrow_mut().send(Command::Play);
        let got = events(&mut bridge.core.borrow_mut());
        assert!(got.contains(&Event::Transport {
            playing: true,
            bpm: 120.0
        }));
        assert_eq!(master_level(&got).peak_l, 0.0);
    }

    #[cfg(feature = "audio")]
    #[test]
    fn startup_tries_everything_then_only_the_device_then_the_default() {
        let conf = AudioConf {
            output: Some("USB".into()),
            sample_rate: Some(44_100),
            buffer: Some(128),
            ..AudioConf::default()
        };
        let plans = fallback_plans(&conf);
        assert_eq!(plans.len(), 3);
        assert_eq!(plans[0].sample_rate, Some(44_100));
        assert_eq!(plans[0].buffer, Some(128));
        assert_eq!(plans[1].output.as_deref(), Some("USB"));
        assert_eq!(plans[1].sample_rate, None);
        assert_eq!(plans[2], StreamPlan::default());
    }

    #[cfg(feature = "audio")]
    #[test]
    fn startup_plans_have_no_duplicates() {
        assert_eq!(
            fallback_plans(&AudioConf::default()),
            [StreamPlan::default()]
        );
        let device = AudioConf {
            output: Some("USB".into()),
            ..AudioConf::default()
        };
        assert_eq!(fallback_plans(&device).len(), 2);
    }

    #[cfg(feature = "audio")]
    #[test]
    fn a_stream_for_a_device_that_does_not_exist_fails_and_touches_nothing() {
        // Das Gerät gibt es nirgends, mit oder ohne Soundkarte: Fehler, kein Panic.
        let (core, _engine) = BridgeCore::demo(SR);
        let health = Arc::new(StreamHealth::default());
        let host = StreamHost::spawn();
        let plan = StreamPlan {
            output: Some("gibt-es-bestimmt-nicht-\u{1F50A}".into()),
            ..StreamPlan::default()
        };
        let started = start_output(&host, plan, &core, &health);
        let err = started.recv().unwrap().err().expect("Fehler");
        assert!(!err.is_empty());
        assert_eq!(health.dropouts(), 0);
    }

    // Master Lautstärke

    /// Eine Rampe in Frames bei `SR`.
    fn ramp_frames() -> usize {
        (SR * GAIN_RAMP_SECS) as usize
    }

    /// Stereo Block mit konstantem Wert.
    fn constant(frames: usize, v: f32) -> Vec<f32> {
        vec![v; 2 * frames]
    }

    #[test]
    fn master_volume_id_is_reserved_at_the_top_of_the_range() {
        assert_eq!(MASTER_VOLUME, ParamId(u32::MAX - 1));
    }

    #[cfg(feature = "gui")]
    #[test]
    fn master_volume_matches_the_id_of_the_ui() {
        assert_eq!(MASTER_VOLUME, rustdaw_ui::link::MASTER_VOLUME);
    }

    #[test]
    fn translate_does_not_forward_master_volume_to_the_engine() {
        for value in [0.0, 1.0, 2.0, f32::NAN] {
            let cmd = Command::SetParam {
                param: MASTER_VOLUME,
                value,
            };
            assert!(translate(cmd).is_none(), "{value}");
        }
    }

    #[test]
    fn master_gain_starts_at_unity() {
        assert_eq!(MasterGain::new().get(), 1.0);
        assert_eq!(MasterGain::default().get(), 1.0);
    }

    #[test]
    fn master_gain_clamps_to_zero_and_two() {
        let g = MasterGain::new();
        for (asked, stored) in [
            (0.5, 0.5),
            (0.0, 0.0),
            (2.0, 2.0),
            (3.0, 2.0),
            (1e30, 2.0),
            (f32::INFINITY, 2.0),
            (-0.5, 0.0),
            (f32::NEG_INFINITY, 0.0),
        ] {
            g.set(asked);
            assert_eq!(g.get(), stored, "{asked}");
        }
    }

    #[test]
    fn master_gain_ignores_nan() {
        let g = MasterGain::new();
        g.set(0.25);
        g.set(f32::NAN);
        assert_eq!(g.get(), 0.25);
    }

    #[test]
    fn smoother_reaches_the_target_exactly_after_the_ramp() {
        let mut sm = GainSmoother::new(SR);
        sm.set_target(0.0);
        let n = ramp_frames();
        let mut block = constant(n, 1.0);
        sm.process(&mut block);
        // Das letzte Frame der Rampe trägt schon das Ziel, danach bleibt es dort.
        assert_eq!(sm.current(), 0.0);
        let mut more = constant(64, 1.0);
        sm.process(&mut more);
        assert!(more.iter().all(|&x| x == 0.0));
        // Vorher war es noch nicht am Ziel.
        let mut half = GainSmoother::new(SR);
        half.set_target(0.0);
        let mut part = constant(n / 2, 1.0);
        half.process(&mut part);
        assert!(
            half.current() > 0.4 && half.current() < 0.6,
            "{}",
            half.current()
        );
    }

    #[test]
    fn smoother_steps_are_small_and_monotonic_so_nothing_jumps() {
        let mut sm = GainSmoother::new(SR);
        sm.set_target(2.0);
        let mut block = constant(ramp_frames() + 100, 1.0);
        sm.process(&mut block);
        let max_step = 1.0 / ramp_frames() as f32 * 1.01;
        let mut prev = 1.0;
        for f in block.as_chunks::<2>().0 {
            assert_eq!(f[0], f[1], "both channels get the same gain");
            assert!(f[0] >= prev, "monotonic up");
            assert!(f[0] - prev <= max_step, "step {} to {}", prev, f[0]);
            prev = f[0];
        }
        assert_eq!(prev, 2.0);
    }

    #[test]
    fn retargeting_in_the_middle_of_a_ramp_continues_from_the_current_value() {
        let mut sm = GainSmoother::new(SR);
        sm.set_target(0.0);
        let mut a = constant(ramp_frames() / 3, 1.0);
        sm.process(&mut a);
        let before = sm.current();
        sm.set_target(2.0);
        assert_eq!(sm.current(), before, "no jump on retarget");
        let mut b = constant(ramp_frames() + 10, 1.0);
        sm.process(&mut b);
        assert_eq!(sm.current(), 2.0);
        let mut prev = a.as_chunks::<2>().0.last().map_or(1.0, |f| f[0]);
        for f in b.as_chunks::<2>().0 {
            assert!((f[0] - prev).abs() < 0.01, "{prev} -> {}", f[0]);
            prev = f[0];
        }
    }

    #[test]
    fn smoother_survives_degenerate_input() {
        for sr in [0.0, -1.0, f32::NAN, f32::INFINITY, 1.0] {
            let mut sm = GainSmoother::new(sr);
            sm.set_target(0.5);
            sm.set_target(f32::NAN);
            let mut block = constant(8, 1.0);
            sm.process(&mut block);
            sm.process(&mut []);
            sm.process(&mut [1.0]);
            assert!(sm.current().is_finite());
            assert!(block.iter().all(|x| x.is_finite()), "{sr}");
        }
    }

    #[test]
    fn unity_gain_leaves_the_block_bit_exact() {
        let gain = Arc::new(MasterGain::new());
        let mut stage = MasterStage::new(Arc::clone(&gain), SR);
        let original: Vec<f32> = (0..512).map(|i| (i as f32 * 0.37).sin() * 0.9).collect();
        let mut block = original.clone();
        stage.apply(&mut block);
        assert!(
            block
                .iter()
                .zip(&original)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    #[test]
    fn gain_zero_gives_silence_once_the_ramp_is_done() {
        let gain = Arc::new(MasterGain::new());
        let mut stage = MasterStage::new(Arc::clone(&gain), SR);
        gain.set(0.0);
        let mut ramp = constant(ramp_frames() + 1, 0.8);
        stage.apply(&mut ramp);
        let mut block = constant(256, 0.8);
        stage.apply(&mut block);
        assert!(block.iter().all(|&x| x == 0.0));
    }

    #[test]
    fn stage_follows_the_shared_gain_and_scales_the_signal() {
        let gain = Arc::new(MasterGain::new());
        let mut stage = MasterStage::new(Arc::clone(&gain), SR);
        gain.set(0.5);
        let mut settle = constant(ramp_frames() + 1, 1.0);
        stage.apply(&mut settle);
        let mut block = constant(64, 0.8);
        stage.apply(&mut block);
        assert!(block.iter().all(|&x| close(x, 0.4)), "{:?}", &block[..4]);
        // Ein neuer Wert greift im nächsten Block, nicht schlagartig.
        gain.set(2.0);
        let mut next = constant(8, 0.1);
        stage.apply(&mut next);
        assert!(next[0] < 0.1 * 1.1, "ramp starts near the old gain");
    }

    #[test]
    fn set_param_master_volume_sets_the_shared_gain_and_nothing_else() {
        let (mut core, _engine) = BridgeCore::demo(SR);
        let gain = core.master_gain();
        assert_eq!(gain.get(), 1.0);
        core.send(Command::SetParam {
            param: MASTER_VOLUME,
            value: 0.5,
        });
        assert_eq!(gain.get(), 0.5);
        core.send(Command::SetParam {
            param: MASTER_VOLUME,
            value: 9.0,
        });
        assert_eq!(gain.get(), 2.0);
        core.send(Command::SetParam {
            param: MASTER_VOLUME,
            value: f32::NAN,
        });
        assert_eq!(gain.get(), 2.0);
        core.send(Command::SetParam {
            param: ParamId(0),
            value: 0.0,
        });
        assert_eq!(gain.get(), 2.0, "other params leave the gain alone");
        assert!(
            events(&mut core)
                .iter()
                .all(|e| !matches!(e, Event::Transport { .. })),
            "no transport event"
        );
    }

    /// Spielt den ersten Block bei eingeschwungener Master Verstärkung und liefert den
    /// Master Pegel und den Block.
    fn first_block_with_gain(gain: f32, channels: usize) -> (Level, Vec<f32>) {
        let (mut core, mut engine) = audible_demo(SR);
        let mut master = core.master_stage(SR);
        let mut scratch = [0.0; SCRATCH_LEN];
        core.send(Command::SetParam {
            param: MASTER_VOLUME,
            value: gain,
        });
        // Eine gestoppte Engine ist still, so schwingt die Rampe ein, ohne Signal zu ändern.
        let mut settle = vec![0.0f32; channels * 2048];
        render_block(
            &mut engine,
            &mut scratch,
            &mut settle,
            channels,
            &mut master,
        );
        let _ = events(&mut core);
        core.send(Command::Play);
        let mut block = vec![0.0f32; channels * 512];
        render_block(&mut engine, &mut scratch, &mut block, channels, &mut master);
        (master_level(&events(&mut core)), block)
    }

    /// Größter Betrag des linken Kanals eines Stereo Blocks.
    fn left_peak(block: &[f32]) -> f32 {
        block
            .as_chunks::<2>()
            .0
            .iter()
            .fold(0.0f32, |m, f| m.max(f[0].abs()))
    }

    #[test]
    fn master_meter_reads_the_engine_before_the_bridge_gain() {
        // Die Master Lautstärke der Brücke liegt hinter der Engine, bis sie in den Graph
        // wandert. Der Ausgang folgt ihr, der Meter der Engine nicht.
        let (unity, unity_block) = first_block_with_gain(1.0, 2);
        assert!(unity.peak_l > 0.1);
        for g in [0.0f32, 0.25, 0.5, 2.0] {
            let (level, block) = first_block_with_gain(g, 2);
            assert_eq!(level, unity, "{g}");
            assert!(close(left_peak(&block), left_peak(&unity_block) * g), "{g}");
        }
    }

    #[test]
    fn render_block_with_gain_zero_is_silent_on_every_channel_layout() {
        for channels in [1, 2, 6] {
            let (_, block) = first_block_with_gain(0.0, channels);
            assert!(block.iter().all(|&x| x == 0.0), "{channels} channels");
        }
    }

    #[test]
    fn render_block_at_unity_matches_the_bare_engine_bit_for_bit() {
        let (mut bare_core, mut bare) = BridgeCore::demo(SR);
        bare_core.send(Command::Play);
        let mut expected = vec![0.0f32; 2 * 4096];
        bare.render(&mut expected);

        let (mut core, mut engine) = BridgeCore::demo(SR);
        let mut master = core.master_stage(SR);
        let mut scratch = [0.0; SCRATCH_LEN];
        core.send(Command::Play);
        let mut got = vec![0.0f32; 2 * 4096];
        render_block(&mut engine, &mut scratch, &mut got, 2, &mut master);
        assert!(
            got.iter()
                .zip(&expected)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    // Pegel aus der Engine

    #[test]
    fn monitor_switches_survive_a_new_engine_and_the_input_waits_in_the_slot() {
        let (mut core, _old) = BridgeCore::demo(48_000.0);
        let (_engine, handle) = new_engine(48_000.0);
        core.adopt(handle);
        assert!(core.monitor_slot().lock().unwrap().is_some());
        assert!(!core.any_monitored());
        core.set_monitor(1, true);
        assert!(core.any_monitored());
        assert!(core.monitor.as_ref().unwrap().is_monitored(1));
        let (_engine, handle) = new_engine(44_100.0);
        core.adopt(handle);
        assert!(
            core.monitor.as_ref().unwrap().is_monitored(1),
            "gilt für die neue Engine"
        );
        core.set_monitor(1, false);
        assert!(!core.any_monitored());
        assert!(!core.monitor.as_ref().unwrap().is_monitored(1));
    }

    #[test]
    fn live_notes_wait_for_an_engine_and_follow_a_new_one() {
        let (core, _old) = BridgeCore::demo(48_000.0);
        assert!(
            !core.live_note(LiveNote::on(0, 60, 100)),
            "noch keine Engine"
        );
        let (mut core, _old) = BridgeCore::demo(48_000.0);
        let (mut engine, handle) = new_engine(48_000.0);
        core.adopt(handle);
        assert!(core.live_note(LiveNote::on(0, 60, 100)));
        // Der Ring der neuen Engine ersetzt den alten, die erste Engine hoert nichts mehr.
        let (mut engine2, handle) = new_engine(44_100.0);
        core.adopt(handle);
        let slot = core.live_slot();
        assert!(push_live(&slot, LiveNote::on(0, 64, 100)));
        let mut out = vec![0.0f32; 2 * 512];
        engine.render(&mut out);
        engine2.render(&mut out);
    }

    #[test]
    fn every_new_engine_counts_up_the_generation() {
        let (mut core, _engine) = BridgeCore::demo(48_000.0);
        let before = core.engine_generation();
        let (_engine, handle) = new_engine(44_100.0);
        core.adopt(handle);
        assert_eq!(core.engine_generation(), before + 1);
    }

    /// Rendert so viel, dass der erste Step durch den Begrenzer kommt.
    fn render_past_latency(engine: &mut Engine) {
        let mut out = vec![0.0f32; 2 * (engine.latency_samples() + 512)];
        engine.render(&mut out);
    }

    fn level_events(events: &[Event]) -> Vec<(MeterTarget, Level)> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::Level { target, level } => Some((*target, *level)),
                _ => None,
            })
            .collect()
    }

    fn mapped(reader: &MeterReader, tracks: &[TrackId]) -> Vec<(MeterTarget, Level)> {
        let mut got = Vec::new();
        meter_events(reader, tracks, &mut |e| got.push(e));
        level_events(&got)
    }

    fn as_level(r: MeterReading) -> Level {
        Level {
            peak_l: r.peak_l,
            peak_r: r.peak_r,
            rms_l: r.rms_l,
            rms_r: r.rms_r,
        }
    }

    #[test]
    fn meter_events_map_tracks_by_position_then_the_master() {
        let (mut core, mut engine) = audible_demo(SR);
        let reader = engine.meters();
        core.send(Command::Play);
        render_past_latency(&mut engine);
        let kick = reader.track(0).expect("kick");
        let master = reader.master();
        assert!(kick.peak_l > 0.1, "{kick:?}");
        // Die Ids folgen der Position in der Engine, nicht ihrem Wert.
        let ids = [TrackId(7), TrackId(3), TrackId(5)];
        let got = mapped(&reader, &ids);
        let targets: Vec<MeterTarget> = got.iter().map(|(t, _)| *t).collect();
        assert_eq!(
            targets,
            [
                MeterTarget::Track(TrackId(7)),
                MeterTarget::Track(TrackId(3)),
                MeterTarget::Track(TrackId(5)),
                MeterTarget::Master,
            ]
        );
        assert_eq!(got[0].1, as_level(kick), "TrackId(7) bekommt Spur 0");
        assert_eq!(got[1].1.peak_l, 0.0, "die Snare schweigt");
        assert_eq!(got[2].1.peak_l, 0.0, "die Hat schweigt");
        assert_eq!(got[3].1, as_level(master));
    }

    #[test]
    fn meter_events_take_the_peaks_but_keep_the_rms() {
        let (mut core, mut engine) = audible_demo(SR);
        let reader = engine.meters();
        core.send(Command::Play);
        render_past_latency(&mut engine);
        let ids = [TrackId(0), TrackId(1), TrackId(2)];
        let first = mapped(&reader, &ids);
        assert!(first[0].1.peak_l > 0.1);
        let again = mapped(&reader, &ids);
        assert_eq!(again.len(), 4);
        for (target, level) in &again {
            assert_eq!(level.peak_l, 0.0, "{target:?}");
            assert_eq!(level.peak_r, 0.0, "{target:?}");
        }
        assert!(again[0].1.rms_l > 0.0, "der Effektivwert bleibt stehen");
        assert!(again[3].1.rms_l > 0.0, "der Effektivwert bleibt stehen");
    }

    #[test]
    fn meter_events_skip_ids_without_a_slot_and_always_report_the_master() {
        let (_engine_core, engine) = BridgeCore::demo(SR);
        let reader = engine.meters();
        assert_eq!(reader.track_count(), 3);
        let more: Vec<TrackId> = (0..5).map(TrackId).collect();
        let got = mapped(&reader, &more);
        let targets: Vec<MeterTarget> = got.iter().map(|(t, _)| *t).collect();
        assert_eq!(
            targets,
            [
                MeterTarget::Track(TrackId(0)),
                MeterTarget::Track(TrackId(1)),
                MeterTarget::Track(TrackId(2)),
                MeterTarget::Master,
            ]
        );
        let fewer = mapped(&reader, &[TrackId(0)]);
        assert_eq!(fewer.len(), 2);
        assert_eq!(fewer[0].0, MeterTarget::Track(TrackId(0)));
        assert_eq!(fewer[1].0, MeterTarget::Master);
        let none = mapped(&reader, &[]);
        assert_eq!(none.len(), 1);
        assert_eq!(none[0].0, MeterTarget::Master);
    }

    #[test]
    fn poll_reports_every_track_and_the_master_from_the_engine() {
        let (mut core, mut engine) = audible_demo(SR);
        core.send(Command::Play);
        render_past_latency(&mut engine);
        let got = level_events(&events(&mut core));
        let targets: Vec<MeterTarget> = got.iter().map(|(t, _)| *t).collect();
        let ids: Vec<MeterTarget> = core
            .initial_tracks()
            .iter()
            .map(|t| MeterTarget::Track(t.id))
            .chain([MeterTarget::Master])
            .collect();
        assert_eq!(targets, ids);
        assert!(got[0].1.peak_l > 0.1, "kick {:?}", got[0].1);
        assert_eq!(got[1].1.peak_l, 0.0);
        assert!(got[3].1.peak_l > 0.1, "master {:?}", got[3].1);
    }

    #[test]
    fn after_the_swap_poll_reads_the_meters_of_the_new_engine() {
        let (mut core, mut old) = audible_demo(SR);
        core.send(Command::Play);
        let (mut fresh, handle) = new_engine(SR);
        core.adopt(handle);
        let _ = events(&mut core);
        render_past_latency(&mut old);
        let silent = level_events(&events(&mut core));
        assert!(
            silent.iter().all(|(_, l)| l.peak_l == 0.0),
            "die alte Engine zählt nicht mehr: {silent:?}"
        );
        render_past_latency(&mut fresh);
        let loud = level_events(&events(&mut core));
        assert!(loud[0].1.peak_l > 0.1, "{loud:?}");
        assert!(loud[3].1.peak_l > 0.1, "{loud:?}");
    }

    // Aussetzer zählen

    #[test]
    fn dropouts_count_errors_and_overruns_and_reset_clears_them() {
        let health = StreamHealth::default();
        assert_eq!(health.dropouts(), 0);
        health.mark_failed();
        health.mark_overrun();
        health.mark_overrun();
        assert_eq!(health.dropouts(), 3);
        assert!(health.has_failed());
        health.reset();
        assert_eq!(health.dropouts(), 0);
        assert!(health.has_failed(), "das Flag meldet nur den ersten Fehler");
    }

    #[test]
    fn the_last_block_and_its_output_delay_are_kept_until_reset() {
        use std::time::Duration;
        let health = StreamHealth::default();
        assert_eq!(health.block_frames(), None);
        assert_eq!(health.output_delay(), None);
        health.note_block(64, Some(Duration::from_micros(3_333)));
        assert_eq!(health.block_frames(), Some(64));
        assert_eq!(health.output_delay(), Some(Duration::from_micros(3_333)));
        // Ein Block ohne Angabe des Treibers löscht die alte Latenz.
        health.note_block(128, None);
        assert_eq!(health.block_frames(), Some(128));
        assert_eq!(health.output_delay(), None);
        health.note_block(128, Some(Duration::from_millis(5)));
        health.reset();
        assert_eq!(health.block_frames(), None);
        assert_eq!(health.output_delay(), None);
    }

    #[test]
    fn block_and_delay_saturate_and_an_empty_block_is_unknown() {
        use std::time::Duration;
        let health = StreamHealth::default();
        health.note_block(usize::MAX, Some(Duration::MAX));
        assert_eq!(health.block_frames(), Some(u32::MAX));
        assert_eq!(health.output_delay(), Some(Duration::from_nanos(u64::MAX)));
        health.note_block(0, Some(Duration::ZERO));
        assert_eq!(health.block_frames(), None);
        assert_eq!(health.output_delay(), None);
    }

    #[test]
    fn the_last_fault_is_kept_and_counts_as_a_dropout() {
        let health = StreamHealth::default();
        assert_eq!(health.last_fault(), None);
        health.mark_fault(StreamFault::Driver);
        health.mark_fault(StreamFault::DeviceGone);
        assert_eq!(health.last_fault(), Some(StreamFault::DeviceGone));
        assert_eq!(health.dropouts(), 2);
        assert!(health.has_failed());
        health.reset();
        assert_eq!(
            health.last_fault(),
            Some(StreamFault::DeviceGone),
            "wie das Flag bleibt die Art für die Meldung"
        );
    }

    #[cfg(feature = "audio")]
    #[test]
    fn cpal_errors_map_to_their_issue() {
        assert_eq!(
            issue_of(&cpal::ErrorKind::DeviceNotAvailable.into()),
            StreamIssue::Fault(StreamFault::DeviceGone)
        );
        let backend = cpal::Error::with_message(cpal::ErrorKind::BackendError, "poll failed");
        assert_eq!(issue_of(&backend), StreamIssue::Fault(StreamFault::Driver));
        assert_eq!(
            issue_of(&cpal::ErrorKind::StreamInvalidated.into()),
            StreamIssue::Fault(StreamFault::Driver)
        );
        assert_eq!(issue_of(&cpal::ErrorKind::Xrun.into()), StreamIssue::Xrun);
        assert_ne!(StreamFault::DeviceGone.text(), StreamFault::Driver.text());
    }

    #[test]
    fn an_xrun_counts_as_a_dropout_but_does_not_fail_the_stream() {
        let health = StreamHealth::default();
        health.mark_issue(StreamIssue::Xrun);
        health.mark_issue(StreamIssue::Xrun);
        assert_eq!(health.dropouts(), 2);
        assert!(!health.has_failed(), "cpal behebt den Unterlauf selbst");
        assert_eq!(health.last_fault(), None);
        health.reset();
        assert_eq!(health.dropouts(), 0);
    }

    #[test]
    fn a_fault_issue_fails_the_stream_like_mark_fault() {
        let health = StreamHealth::default();
        health.mark_issue(StreamIssue::Fault(StreamFault::DeviceGone));
        assert!(health.has_failed());
        assert_eq!(health.last_fault(), Some(StreamFault::DeviceGone));
        assert_eq!(health.dropouts(), 1);
    }

    #[test]
    fn xruns_with_moving_blocks_never_trigger_the_stall_watch() {
        let health = StreamHealth::default();
        let mut watch = StallWatch::default();
        let t0 = std::time::Instant::now();
        health.mark_issue(StreamIssue::Xrun);
        assert!(health.watch_armed(), "ein Unterlauf macht die Wache scharf");
        assert!(!health.has_failed());
        for n in 1..=4 {
            health.note_block(64, None);
            assert!(!watch.check(
                health.watch_armed(),
                health.blocks(),
                t0 + STALL_TIMEOUT * n
            ));
        }
    }

    #[test]
    fn xruns_with_a_stuck_block_counter_trigger_the_stall_watch() {
        // cpal dreht in "Xrun, prepare, Xrun" und ruft den Audio Callback nie wieder auf.
        let health = StreamHealth::default();
        let mut watch = StallWatch::default();
        let t0 = std::time::Instant::now();
        health.note_block(64, None);
        health.mark_issue(StreamIssue::Xrun);
        assert!(!watch.check(health.watch_armed(), health.blocks(), t0));
        assert!(watch.check(health.watch_armed(), health.blocks(), t0 + STALL_TIMEOUT));
    }

    #[test]
    fn a_fresh_stream_does_not_arm_the_watch_and_reset_disarms_xruns() {
        let health = StreamHealth::default();
        assert!(!health.watch_armed());
        health.mark_issue(StreamIssue::Xrun);
        health.reset();
        assert!(!health.watch_armed());
        health.mark_fault(StreamFault::Driver);
        health.reset();
        assert!(health.watch_armed(), "das Fehler Flag bleibt über reset");
    }

    #[test]
    fn the_counters_saturate_instead_of_wrapping() {
        let health = StreamHealth::default();
        health.errors.store(u32::MAX, Ordering::Relaxed);
        health.mark_failed();
        health.mark_overrun();
        assert_eq!(health.dropouts(), u32::MAX);
    }

    #[test]
    fn a_block_is_late_when_rendering_takes_longer_than_it_lasts() {
        use std::time::Duration;
        // 128 Frames bei 48 kHz dauern 2,666 ms.
        assert!(!deadline_missed(Duration::from_micros(2_000), 128, 48_000));
        assert!(deadline_missed(Duration::from_micros(2_700), 128, 48_000));
        assert!(deadline_missed(Duration::from_millis(50), 128, 48_000));
    }

    #[test]
    fn the_deadline_check_never_divides_by_zero_or_overflows() {
        use std::time::Duration;
        assert!(!deadline_missed(Duration::from_secs(9), 128, 0));
        assert!(!deadline_missed(Duration::from_secs(9), 0, 48_000));
        assert!(!deadline_missed(Duration::ZERO, usize::MAX, 1));
        assert!(!deadline_missed(
            Duration::from_secs(1),
            usize::MAX,
            u32::MAX
        ));
    }

    // Engine tauschen, ohne dass die Oberfläche etwas merkt

    #[test]
    fn a_new_engine_gets_the_steps_tempo_and_transport_of_the_old_one() {
        let (mut core, _old) = BridgeCore::demo(SR);
        core.send(Command::ToggleStep {
            track: TrackId(1),
            step: 0,
        });
        core.send(Command::ToggleStep {
            track: TrackId(0),
            step: 4,
        });
        core.send(Command::SetTempo { bpm: 90.0 });
        core.send(Command::Play);

        let (mut fresh, handle) = new_engine(96_000.0);
        core.adopt(handle);
        // Der Master Begrenzer verspaetet den Ausgang um seine Latenz.
        let mut out = vec![0.0f32; 2 * (fresh.latency_samples() + 64)];
        fresh.render(&mut out);
        let pattern = fresh.pattern_snapshot();
        assert!(pattern[1][0], "Snare auf Step 0 wurde eingeschaltet");
        assert!(pattern[0][4], "Kick auf Step 4 wurde eingeschaltet");
        assert!(!pattern[0][0], "das gelöschte Demo Muster bleibt gelöscht");
        assert!(
            out.iter().any(|s| s.abs() > 0.0),
            "die Wiedergabe lief weiter, Step 0 klingt"
        );
    }

    #[test]
    fn after_the_swap_commands_reach_the_new_engine_only() {
        let (mut core, mut old) = BridgeCore::demo(SR);
        let (mut fresh, handle) = new_engine(SR);
        core.adopt(handle);
        core.send(Command::ToggleStep {
            track: TrackId(2),
            step: 1,
        });
        let mut out = vec![0.0f32; 2];
        old.render(&mut out);
        fresh.render(&mut out);
        assert!(!old.pattern_snapshot()[2][1]);
        assert!(fresh.pattern_snapshot()[2][1]);
    }

    #[test]
    fn swapping_does_not_report_a_playhead_jump_or_a_transport_change() {
        let (mut core, _old) = BridgeCore::demo(SR);
        let _ = events(&mut core);
        let (_fresh, handle) = new_engine(SR);
        core.adopt(handle);
        let got = events(&mut core);
        assert!(
            got.iter().all(|e| matches!(e, Event::Level { .. })),
            "{got:?}"
        );
    }

    #[test]
    fn without_a_swap_the_old_engine_keeps_getting_its_commands() {
        // Ein gescheitertes Anwenden ruft `adopt` nie auf: alles bleibt beim alten.
        let (mut core, mut old) = audible_demo(SR);
        core.send(Command::Play);
        // Der Master Begrenzer verspaetet den Ausgang um seine Latenz.
        let mut out = vec![0.0f32; 2 * (old.latency_samples() + 64)];
        old.render(&mut out);
        assert!(out.iter().any(|s| s.abs() > 0.1));
    }

    /// Plan mit einem Bereich ab Sample 0 auf einer Spur, Quelle `audio`.
    fn clip_plan(
        id: u32,
        rate: u32,
        audio: &Arc<rustdaw_engine::ClipAudio>,
    ) -> Box<rustdaw_engine::Plan> {
        let mut plan = rustdaw_engine::Plan::new(id, rate);
        plan.tracks = vec![rustdaw_engine::PlanTrack::default()];
        plan.regions = vec![rustdaw_engine::AudioRegion {
            stream_slot: None,
            fade: Default::default(),
            start_sample: 0,
            len_samples: audio.len() as u64,
            source_offset_samples: 0,
            gain: 1.0,
            track: 0,
            audio: Arc::clone(audio),
        }];
        Box::new(plan)
    }

    #[test]
    fn a_plan_from_the_song_reaches_the_engine_in_poll_and_sounds() {
        let (mut core, mut engine) = BridgeCore::demo(SR);
        let (out, inbox) = crate::plan_link::plan_channel();
        core.connect_plans(inbox);
        let audio = Arc::new(rustdaw_engine::ClipAudio::mono(vec![0.3; 48_000]));
        out.send(clip_plan(1, SR as u32, &audio));
        core.send(Command::Play);
        let _ = events(&mut core);
        let mut buf = vec![0.0f32; 2 * (engine.latency_samples() + 512)];
        engine.render(&mut buf);
        assert!(buf.iter().any(|s| s.abs() > 0.1), "der Clip klingt");
        assert_eq!(engine.position().read().plan, 1);
    }

    #[test]
    fn play_hands_a_waiting_plan_to_the_engine_before_it_starts() {
        // Der Plan liegt im Kanal, die Brücke hat noch nicht gepollt. Play muss ihn mitnehmen,
        // sonst spielt der erste Block ohne die Clips.
        let (mut core, mut engine) = BridgeCore::demo(SR);
        let (out, inbox) = crate::plan_link::plan_channel();
        core.connect_plans(inbox);
        let audio = Arc::new(rustdaw_engine::ClipAudio::mono(vec![0.3; 48_000]));
        out.send(clip_plan(1, SR as u32, &audio));
        core.send(Command::Play);
        let mut buf = vec![0.0f32; 2 * (engine.latency_samples() + 512)];
        engine.render(&mut buf);
        assert_eq!(engine.position().read().plan, 1);
        assert!(buf.iter().any(|s| s.abs() > 0.1), "der Clip klingt sofort");
    }

    #[test]
    fn poll_frees_replaced_plans_outside_the_audio_thread() {
        let (mut core, mut engine) = BridgeCore::demo(SR);
        let (out, inbox) = crate::plan_link::plan_channel();
        core.connect_plans(inbox);
        let audio = Arc::new(rustdaw_engine::ClipAudio::mono(vec![0.3; 4_800]));
        let mut buf = vec![0.0f32; 2 * 256];
        out.send(clip_plan(1, SR as u32, &audio));
        let _ = events(&mut core);
        engine.render(&mut buf);
        assert_eq!(
            Arc::strong_count(&audio),
            2,
            "der Plan der Engine haelt die Quelle"
        );
        out.send(Box::new(rustdaw_engine::Plan::new(2, SR as u32)));
        let _ = events(&mut core);
        engine.render(&mut buf);
        let _ = events(&mut core);
        assert_eq!(
            Arc::strong_count(&audio),
            1,
            "der alte Plan ist im Poll freigegeben"
        );
    }

    #[test]
    fn a_new_engine_reports_its_rate_to_the_song() {
        let (mut core, _old) = BridgeCore::demo(SR);
        let (_out, mut inbox) = crate::plan_link::plan_channel();
        let rates = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = std::rc::Rc::clone(&rates);
        inbox.on_engine_rate(move |rate| log.borrow_mut().push(rate));
        core.connect_plans(inbox);
        let (_fresh, handle) = new_engine(44_100.0);
        assert_eq!(handle.sample_rate(), 44_100);
        core.adopt(handle);
        assert_eq!(*rates.borrow(), vec![44_100]);
    }

    /// Plan mit einer Spur `track`, auf der eine Gleichspannung von 0.4 liegt.
    fn dc_plan(id: u32) -> Box<rustdaw_engine::Plan> {
        let audio = Arc::new(rustdaw_engine::ClipAudio::mono(vec![0.4; 96_000]));
        let mut plan = clip_plan(id, SR as u32, &audio);
        plan.tracks[0].pan = -1.0;
        plan
    }

    fn limiter_on(track: u32, slot: usize) -> crate::insert_sync::TrackInserts {
        let mut slots = [None; rustdaw_engine::INSERT_SLOTS];
        slots[slot] = Some((InsertKind::Limiter, false));
        crate::insert_sync::TrackInserts {
            track: TrackId(track),
            slots,
        }
    }

    fn last_left(engine: &mut Engine, frames: usize) -> f32 {
        let mut buf = vec![0.0f32; 2 * frames];
        for block in buf.chunks_mut(512) {
            engine.render(block);
        }
        buf[2 * frames - 2]
    }

    #[test]
    fn an_insert_on_a_song_track_is_heard_and_its_knob_goes_live() {
        let (mut core, mut engine) = BridgeCore::demo(SR);
        let (out, inbox) = crate::plan_link::plan_channel();
        core.connect_plans(inbox);
        out.send_inserts(vec![limiter_on(4, 6)]);
        out.send_plan(dc_plan(1), vec![TrackId(4)]);
        core.send(Command::Play);
        let _ = events(&mut core);
        let chain = core
            .plans
            .as_ref()
            .and_then(|p| p.insert_chain(TrackId(4)))
            .expect("die Spur hat eine Kette");
        // Die Engine mischt mit Master 0.8.
        let dry = last_left(&mut engine, 4800);
        assert_eq!(
            engine.insert_kind(rustdaw_engine::InsertTarget::Plan(chain), 6),
            Some(InsertKind::Limiter)
        );
        // Der Regler der Oberfläche: Obergrenze -12 dB, ohne neuen Plan.
        core.set_insert_param(TrackId(4), 6, InsertKind::Limiter, 0, -12.0);
        let limited = last_left(&mut engine, 4800);
        let ceiling = 10f32.powf(-12.0 / 20.0);
        assert!(dry > 0.3, "{dry}");
        assert!((limited - 0.8 * ceiling).abs() < 0.01, "{limited}");
        assert_eq!(engine.position().read().plan, 1, "kein neuer Plan");
    }

    fn eq_on(track: u32, slot: usize) -> crate::insert_sync::TrackInserts {
        let mut slots = [None; rustdaw_engine::INSERT_SLOTS];
        slots[slot] = Some((InsertKind::Eq, false));
        crate::insert_sync::TrackInserts {
            track: TrackId(track),
            slots,
        }
    }

    #[test]
    fn eq_knobs_of_a_song_track_go_live_and_change_the_sound() {
        let (mut core, mut engine) = BridgeCore::demo(SR);
        let (out, inbox) = crate::plan_link::plan_channel();
        core.connect_plans(inbox);
        out.send_inserts(vec![eq_on(4, 2)]);
        out.send_plan(dc_plan(1), vec![TrackId(4)]);
        core.send(Command::Play);
        let _ = events(&mut core);
        let flat = last_left(&mut engine, 4800);
        // Low Shelf (Band 0): Gain ist Parameter 2, +6 dB heben Gleichspannung auf das Doppelte.
        core.set_insert_param(TrackId(4), 2, InsertKind::Eq, 2, 6.0);
        let boosted = last_left(&mut engine, 4800);
        assert!((boosted / flat - 2.0).abs() < 0.05, "{flat} {boosted}");
        // Band ausschalten (Parameter 15) nimmt die Anhebung wieder weg.
        core.set_insert_param(TrackId(4), 2, InsertKind::Eq, 15, 0.0);
        let off = last_left(&mut engine, 4800);
        assert!((off - flat).abs() < 0.01, "{flat} {off}");
        assert_eq!(engine.position().read().plan, 1, "kein neuer Plan");
    }

    #[test]
    fn a_moved_effect_sounds_the_same_once_its_knobs_are_sent_for_the_new_slot() {
        let (mut core, mut engine) = BridgeCore::demo(SR);
        let (out, inbox) = crate::plan_link::plan_channel();
        core.connect_plans(inbox);
        out.send_inserts(vec![eq_on(4, 2)]);
        out.send_plan(dc_plan(1), vec![TrackId(4)]);
        core.send(Command::Play);
        let _ = events(&mut core);
        let flat = last_left(&mut engine, 4800);
        core.set_insert_param(TrackId(4), 2, InsertKind::Eq, 2, 6.0);
        let boosted = last_left(&mut engine, 4800);
        assert!((boosted / flat - 2.0).abs() < 0.05, "{flat} {boosted}");
        // Der Wert gehört zum Platz: im neuen beginnt der EQ sonst neutral.
        out.send_inserts(vec![eq_on(4, 3)]);
        let _ = events(&mut core);
        let moved = last_left(&mut engine, 4800);
        assert!((moved - flat).abs() < 0.01, "{flat} {moved}");
        // Die Oberfläche schickt ihn deshalb für den neuen Platz, noch vor dem Song Stand.
        core.set_insert_param(TrackId(4), 5, InsertKind::Eq, 2, 6.0);
        out.send_inserts(vec![eq_on(4, 5)]);
        let _ = events(&mut core);
        let moved = last_left(&mut engine, 4800);
        assert!((moved - boosted).abs() < 0.01, "{boosted} {moved}");
    }

    #[test]
    fn knobs_of_a_new_track_wait_for_its_plan() {
        let (mut core, mut engine) = BridgeCore::demo(SR);
        let (out, inbox) = crate::plan_link::plan_channel();
        core.connect_plans(inbox);
        out.send_plan(dc_plan(1), vec![TrackId(4)]);
        core.send(Command::Play);
        let _ = events(&mut core);
        let flat = last_left(&mut engine, 4800);
        // Eine duplizierte Spur: die Oberfläche schickt ihre Werte vor dem Song Stand.
        core.set_insert_param(TrackId(5), 2, InsertKind::Eq, 2, 6.0);
        out.send_inserts(vec![eq_on(5, 2)]);
        out.send_plan(dc_plan(2), vec![TrackId(5)]);
        let _ = events(&mut core);
        let boosted = last_left(&mut engine, 4800);
        assert!((boosted / flat - 2.0).abs() < 0.05, "{flat} {boosted}");
    }

    #[test]
    fn the_analyzer_follows_the_chain_of_a_song_track_and_the_master() {
        use rustdaw_engine::InsertTarget;
        let (mut core, mut engine) = BridgeCore::demo(SR);
        let (out, inbox) = crate::plan_link::plan_channel();
        core.connect_plans(inbox);
        out.send_inserts(vec![eq_on(4, 2)]);
        out.send_plan(dc_plan(1), vec![TrackId(4)]);
        core.send(Command::Play);
        let _ = events(&mut core);
        assert!(core.poll_spectrum().is_none(), "ohne Wunsch kein Bild");
        core.set_analyzer(Some((Some(TrackId(4)), 2)));
        let chain = core
            .plans
            .as_ref()
            .and_then(|p| p.insert_chain(TrackId(4)))
            .expect("Kette");
        let _ = last_left(&mut engine, 12_000);
        let frame = core.poll_spectrum().expect("ein Bild");
        assert_eq!(frame.sample_rate, SR);
        assert_eq!(
            core.spectrum.as_ref().and_then(|p| p.request()),
            Some((InsertTarget::Plan(chain), 2))
        );
        // Eine Spur ohne Kette: der Abgriff bleibt aus.
        core.set_analyzer(Some((Some(TrackId(99)), 0)));
        assert_eq!(core.spectrum.as_ref().and_then(|p| p.request()), None);
        core.set_analyzer(Some((None, 1)));
        assert_eq!(
            core.spectrum.as_ref().and_then(|p| p.request()),
            Some((InsertTarget::Master, 1))
        );
        core.set_analyzer(None);
        assert_eq!(core.spectrum.as_ref().and_then(|p| p.request()), None);
        assert!(core.poll_spectrum().is_none());
    }

    #[test]
    fn the_reduction_of_a_song_track_and_the_master_arrives() {
        let (mut core, mut engine) = BridgeCore::demo(SR);
        let (out, inbox) = crate::plan_link::plan_channel();
        core.connect_plans(inbox);
        out.send_inserts(vec![limiter_on(4, 0)]);
        out.send_plan(dc_plan(1), vec![TrackId(4)]);
        let _ = events(&mut core);
        core.set_insert_param(TrackId(4), 0, InsertKind::Limiter, 0, -30.0);
        assert_eq!(core.insert_reduction(Some(TrackId(4)), 0), 0.0);
        core.send(Command::Play);
        let _ = last_left(&mut engine, 9_600);
        let db = core.insert_reduction(Some(TrackId(4)), 0);
        assert!(db > 3.0, "{db}");
        for (track, slot) in [(Some(TrackId(4)), 1), (Some(TrackId(99)), 0), (None, 0)] {
            assert_eq!(core.insert_reduction(track, slot), 0.0, "{track:?} {slot}");
        }
        core.send(Command::Stop);
        let _ = last_left(&mut engine, 256);
        assert_eq!(core.insert_reduction(Some(TrackId(4)), 0), 0.0, "gestoppt");
        // Eine neue Engine beginnt ohne Absenkung.
        core.send(Command::Play);
        let _ = last_left(&mut engine, 9_600);
        let (_fresh, handle) = new_engine(SR);
        core.adopt(handle);
        assert_eq!(core.insert_reduction(Some(TrackId(4)), 0), 0.0);
    }

    #[cfg(feature = "gui")]
    #[test]
    fn the_link_reads_the_reduction_of_a_track_and_of_the_master() {
        use rustdaw_ui::link::EngineLink;
        use rustdaw_ui::popup::effect_logic::InsertOwner;
        let (mut core, mut engine) = BridgeCore::demo(SR);
        let (out, inbox) = crate::plan_link::plan_channel();
        core.connect_plans(inbox);
        out.send_inserts(vec![limiter_on(4, 0)]);
        out.send_master(limiter_on(0, 1).slots);
        out.send_plan(dc_plan(1), vec![TrackId(4)]);
        let _ = events(&mut core);
        core.set_insert_param(TrackId(4), 0, InsertKind::Limiter, 0, -20.0);
        core.set_master_insert_param(1, InsertKind::Limiter, 0, -30.0);
        core.send(Command::Play);
        let _ = last_left(&mut engine, 9_600);
        let want = [
            core.insert_reduction(Some(TrackId(4)), 0),
            core.insert_reduction(None, 1),
        ];
        assert!(
            want[0] > 3.0 && want[1] > 3.0 && want[0] != want[1],
            "{want:?}"
        );
        let bridge = EngineBridge::silent();
        *bridge.core.borrow_mut() = core;
        let track = InsertOwner::Track(TrackId(4));
        assert_eq!(bridge.insert_reduction((track, 0)), want[0]);
        assert_eq!(bridge.insert_reduction((InsertOwner::Master, 1)), want[1]);
        for other in [(track, 1), (InsertOwner::Master, 0)] {
            assert_eq!(bridge.insert_reduction(other), 0.0, "{other:?}");
        }
    }

    #[test]
    fn a_place_without_a_voice_reports_no_pitch() {
        let (mut core, mut engine) = BridgeCore::demo(SR);
        assert_eq!(core.insert_pitch(Some(TrackId(4)), 0), None, "keine Spur");
        let (out, inbox) = crate::plan_link::plan_channel();
        core.connect_plans(inbox);
        out.send_inserts(vec![limiter_on(4, 0)]);
        out.send_plan(dc_plan(1), vec![TrackId(4)]);
        let _ = events(&mut core);
        core.send(Command::Play);
        let _ = last_left(&mut engine, 9_600);
        for track in [Some(TrackId(4)), Some(TrackId(99)), None] {
            assert_eq!(core.insert_pitch(track, 0), None, "{track:?}");
        }
        let delay = core.insert_delay(Some(TrackId(4)), 0);
        assert!(
            delay.is_some_and(|ms| ms > 0.0),
            "der Limiter schaut voraus"
        );
        assert_eq!(core.insert_delay(Some(TrackId(99)), 0), None);
    }

    #[cfg(feature = "gui")]
    #[test]
    fn a_pitch_reading_keeps_its_values_for_the_window() {
        use rustdaw_model::KeyMode;
        let reading = PitchReading {
            tone: Some(rustdaw_engine::PitchTone {
                pitch: 57.2,
                target: 57.0,
                cents: -20.0,
            }),
            key: Some(rustdaw_engine::PitchKey {
                tonic: 9,
                minor: true,
            }),
            certainty: 0.8,
            notes: 0b101,
        };
        let frame = pitch_frame(&reading);
        assert_eq!(frame.key, Some((9, KeyMode::Minor)));
        let tone = frame.tone.unwrap();
        assert_eq!((tone.pitch, tone.target, tone.cents), (57.2, 57.0, -20.0));
        assert_eq!(frame.certainty, 0.8);
        let pause = pitch_frame(&PitchReading {
            tone: None,
            ..reading
        });
        assert_eq!((pause.tone, pause.key), (None, frame.key));
        assert_eq!(frame.notes, 0b101);
    }

    #[test]
    fn a_new_engine_gets_the_inserts_and_knobs_again() {
        let (mut core, mut old) = BridgeCore::demo(SR);
        let (out, inbox) = crate::plan_link::plan_channel();
        core.connect_plans(inbox);
        out.send_inserts(vec![limiter_on(4, 0)]);
        out.send_plan(dc_plan(1), vec![TrackId(4)]);
        let _ = events(&mut core);
        core.set_insert_param(TrackId(4), 0, InsertKind::Limiter, 0, -12.0);
        let _ = last_left(&mut old, 256);
        let chain = core
            .plans
            .as_ref()
            .and_then(|p| p.insert_chain(TrackId(4)))
            .expect("Kette");
        let (mut fresh, handle) = new_engine(44_100.0);
        core.adopt(handle);
        // Der Song baut für die neue Engine einen neuen Plan.
        let mut plan = dc_plan(2);
        plan.sample_rate = 44_100;
        out.send_plan(plan, vec![TrackId(4)]);
        core.send(Command::Play);
        let _ = events(&mut core);
        assert_eq!(
            core.plans.as_ref().and_then(|p| p.insert_chain(TrackId(4))),
            Some(chain),
            "dieselbe Kette"
        );
        let limited = last_left(&mut fresh, 4410);
        assert_eq!(
            fresh.insert_kind(rustdaw_engine::InsertTarget::Plan(chain), 0),
            Some(InsertKind::Limiter)
        );
        let ceiling = 10f32.powf(-12.0 / 20.0);
        assert!((limited - 0.8 * ceiling).abs() < 0.01, "{limited}");
    }

    /// Die Verdrahtung der Sperre, geprüft an der Obergrenze des Limiters: sie steht hier für einen
    /// Regler, der die Latenz ändert, und ist am Pegel zu hören.
    #[test]
    fn a_latency_value_waits_for_the_end_of_every_take_and_says_so() {
        let limiter = InsertKind::Limiter;
        for (master_slot, master_take) in
            [(false, false), (false, true), (true, false), (true, true)]
        {
            let what = format!("Master Platz {master_slot}, Master Aufnahme {master_take}");
            let (mut core, mut engine) = BridgeCore::demo(SR);
            core.latency_params = |kind, param| (kind, param) == (InsertKind::Limiter, 0);
            let (out, inbox) = crate::plan_link::plan_channel();
            core.connect_plans(inbox);
            if master_slot {
                out.send_master(limiter_on(0, 0).slots);
            } else {
                out.send_inserts(vec![limiter_on(4, 0)]);
            }
            out.send_plan(dc_plan(1), vec![TrackId(4)]);
            let _ = events(&mut core);
            core.send(Command::Play);
            let turn = |core: &mut BridgeCore, db: f32| {
                if master_slot {
                    core.set_master_insert_param(0, limiter, 0, db);
                } else {
                    core.set_insert_param(TrackId(4), 0, limiter, 0, db);
                }
            };
            let hear = |core: &mut BridgeCore, engine: &mut Engine| {
                let _ = events(core);
                last_left(engine, 4_800)
            };
            turn(&mut core, -20.0);
            let before = hear(&mut core, &mut engine);
            assert_eq!(core.take_latency_hint(), None, "{what}: ohne Aufnahme");

            let dir = std::env::temp_dir().join(format!(
                "arpeo-latency-hold-{}-{master_slot}",
                std::process::id()
            ));
            if master_take {
                core.start_master_take_in(Some(dir.clone()));
            } else {
                core.set_input_take(true);
            }
            // Derselbe Wert noch einmal, etwa aus einem Preset: es wartet nichts.
            turn(&mut core, -20.0);
            assert_eq!(core.take_latency_hint(), None, "{what}: unverändert");
            turn(&mut core, -40.0);
            let during = hear(&mut core, &mut engine);
            assert!((during - before).abs() < 1e-4, "{what}: {before} {during}");
            assert!(core.take_latency_hint().is_some(), "{what}");
            turn(&mut core, -39.0);
            assert_eq!(core.take_latency_hint(), None, "{what}: nur einmal");

            if master_take {
                core.stop_master_take();
            } else {
                core.set_input_take(false);
            }
            let after = hear(&mut core, &mut engine);
            assert!(after < 0.5 * before, "{what}: {before} {after}");
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Dasselbe mit dem Regler, für den es die Sperre gibt: "Live" von Tune, in beide Richtungen.
    #[test]
    fn the_live_switch_of_tune_waits_for_the_end_of_every_take() {
        let tune = InsertKind::Rack(rustdaw_dsp::rack::RackKind::Tuner);
        let params = rustdaw_dsp::rack::RackKind::Tuner.params();
        let live = params.iter().position(|p| p.name == "Live").unwrap() as u8;
        for case in 0..8 {
            let [on_master, master_take, goes_on] = [1, 2, 4].map(|bit| case & bit != 0);
            let what = format!("Master Platz {on_master}, Aufnahme {master_take}, an {goes_on}");
            let (mut core, mut engine) = BridgeCore::demo(SR);
            let (out, inbox) = crate::plan_link::plan_channel();
            core.connect_plans(inbox);
            let mut inserts = limiter_on(4, 0);
            inserts.slots[0] = Some((tune, false));
            if on_master {
                out.send_master(inserts.slots);
            } else {
                out.send_inserts(vec![inserts]);
            }
            out.send_plan(dc_plan(1), vec![TrackId(4)]);
            let _ = events(&mut core);
            core.send(Command::Play);
            let turn = |core: &mut BridgeCore, on: bool| {
                let value = f32::from(u8::from(on));
                if on_master {
                    core.set_master_insert_param(0, tune, live, value);
                } else {
                    core.set_insert_param(TrackId(4), 0, tune, live, value);
                }
            };
            let track = (!on_master).then_some(TrackId(4));
            let delay = |core: &mut BridgeCore, engine: &mut Engine| {
                let _ = events(core);
                let _ = last_left(engine, 9_600);
                core.insert_delay(track, 0).expect("Tune läuft").round()
            };
            let [before, after] = if goes_on { [20.0, 0.0] } else { [0.0, 20.0] };
            turn(&mut core, !goes_on);
            assert_eq!(delay(&mut core, &mut engine), before, "{what}: vorher");

            let dir =
                std::env::temp_dir().join(format!("arpeo-tune-hold-{}-{case}", std::process::id()));
            if master_take {
                core.start_master_take_in(Some(dir.clone()));
            } else {
                core.set_input_take(true);
            }
            turn(&mut core, goes_on);
            assert_eq!(delay(&mut core, &mut engine), before, "{what}: Aufnahme");
            assert!(core.take_latency_hint().is_some(), "{what}");
            if master_take {
                core.stop_master_take();
            } else {
                core.set_input_take(false);
            }
            assert_eq!(delay(&mut core, &mut engine), after, "{what}: danach");
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Eine gelöschte Lane lässt einen nie bewegten Regler nicht auf ihrem letzten Wert stehen: er
    /// geht weich auf seinen Startwert zurück.
    #[test]
    fn a_removed_lane_brings_an_untouched_knob_back_without_a_click() {
        use rustdaw_engine::{ParamScale, PlanLane, PlanPoint, PlanTarget};
        let kind = InsertKind::Compressor;
        for master in [false, true] {
            let (mut core, mut engine) = BridgeCore::demo(SR);
            let (out, inbox) = crate::plan_link::plan_channel();
            core.connect_plans(inbox);
            let mut inserts = limiter_on(4, 0);
            inserts.slots[0] = Some((kind, false));
            if master {
                out.send_master(inserts.slots);
            } else {
                out.send_inserts(vec![inserts]);
            }
            // Der Ausgleich des Kompressors, die Lane hält ihn auf -24 dB.
            let (slot, param) = (0, 5);
            let scale: ParamScale = crate::insert_params::param_scale(kind, param).unwrap();
            let lane = PlanLane {
                id: 9,
                target: if master {
                    PlanTarget::MasterInsert { slot, param, kind }
                } else {
                    let track = 0;
                    PlanTarget::Insert {
                        track,
                        slot,
                        param,
                        kind,
                    }
                },
                points: Box::new([PlanPoint {
                    sample: 0,
                    value: 0.0,
                    curve: rustdaw_model::PointCurve::Hold,
                }]),
                scale: Some(scale),
            };
            let mut play = |core: &mut BridgeCore, plan: Box<rustdaw_engine::Plan>| {
                out.send_plan(plan, vec![TrackId(4)]);
                let _ = events(core);
                let mut buf = vec![0.0f32; 2 * 24_000];
                for block in buf.chunks_mut(512) {
                    engine.render(block);
                }
                buf.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|f| f[0])
                    .collect::<Vec<f32>>()
            };
            core.send(Command::Play);
            let start = *play(&mut core, dc_plan(1)).last().unwrap();
            let mut with = dc_plan(2);
            with.lanes.push(lane);
            let held = *play(&mut core, with).last().unwrap();
            assert!(held < 0.1 * start, "Master {master}: {held} {start}");
            let back = play(&mut core, dc_plan(3));
            let end = *back.last().unwrap();
            assert!((end - start).abs() < 1e-3, "Master {master}: {end} {start}");
            let step = back.windows(2).map(|w| (w[1] - w[0]).abs());
            let step = step.fold((back[0] - held).abs(), f32::max);
            assert!(step < 0.01 * start, "Master {master}: Sprung um {step}");
        }
    }

    /// Die Brücke sperrt genau die Regler, die ihr Effekt als solche ausweist.
    #[test]
    fn the_bridge_holds_the_params_that_switch_the_latency() {
        let (core, _engine) = BridgeCore::demo(SR);
        for &rack in rustdaw_dsp::rack::RackKind::ALL {
            for (param, p) in (0..).zip(rack.params()) {
                let held = (core.latency_params)(InsertKind::Rack(rack), param);
                assert_eq!(held, p.latency, "{rack:?} {param}");
            }
        }
        assert!(!(core.latency_params)(InsertKind::Limiter, 0));
    }

    /// Positionen in den Ereignissen.
    fn positions(events: &[Event]) -> Vec<(u64, u32)> {
        events
            .iter()
            .filter_map(|e| match *e {
                Event::Position { tick, plan } => Some((tick, plan)),
                _ => None,
            })
            .collect()
    }

    /// Kern mit angeschlossenem Plan Kanal, der Plan `plan` ist schon bei der Engine.
    fn core_with_plan(plan: rustdaw_engine::Plan) -> (BridgeCore, Engine) {
        let (mut core, engine) = BridgeCore::demo(SR);
        let (out, inbox) = crate::plan_link::plan_channel();
        core.connect_plans(inbox);
        out.send(Box::new(plan));
        let _ = events(&mut core);
        (core, engine)
    }

    #[test]
    fn translate_maps_seek_and_loop_to_the_engine() {
        assert!(matches!(
            translate(Command::Seek { tick: 1_920 }),
            Some(EngineCommand::Seek { tick: 1_920 })
        ));
        assert!(matches!(
            translate(Command::SetLoop { on: true }),
            Some(EngineCommand::SetLoop { on: true })
        ));
    }

    #[test]
    fn without_a_plan_there_is_no_position() {
        let (mut core, mut engine) = BridgeCore::demo(SR);
        core.send(Command::Play);
        let mut buf = vec![0.0f32; 2 * 4_800];
        engine.render(&mut buf);
        core.send(Command::Seek { tick: 960 });
        engine.render(&mut buf);
        assert!(positions(&events(&mut core)).is_empty());
    }

    #[test]
    fn the_position_is_reported_with_the_plan_and_throttled() {
        // Plan ohne eigenes Tempo: 25 Samples je Tick.
        let (mut core, mut engine) = core_with_plan(rustdaw_engine::Plan::new(1, SR as u32));
        core.send(Command::Play);
        let mut buf = vec![0.0f32; 2 * 2_500];
        let start = std::time::Instant::now();
        let mut at = |after| positions(&events_at(&mut core, start + after));
        engine.render(&mut buf);
        assert_eq!(at(std::time::Duration::ZERO), vec![(100, 1)]);
        engine.render(&mut buf);
        let early = POSITION_INTERVAL - std::time::Duration::from_nanos(1);
        assert!(at(early).is_empty(), "höchstens alle {POSITION_INTERVAL:?}");
        assert_eq!(at(POSITION_INTERVAL), vec![(200, 1)]);
        assert!(at(2 * POSITION_INTERVAL).is_empty(), "keine Änderung");
    }

    #[test]
    fn a_seek_reaches_the_engine_and_is_reported_at_once() {
        let (mut core, mut engine) = core_with_plan(rustdaw_engine::Plan::new(1, SR as u32));
        let mut buf = vec![0.0f32; 2 * 64];
        engine.render(&mut buf);
        let _ = events(&mut core);
        core.send(Command::Seek { tick: 1_920 });
        engine.render(&mut buf);
        assert_eq!(positions(&events(&mut core)), vec![(1_920, 1)]);
    }

    #[test]
    fn the_loop_reaches_the_engine_and_survives_a_new_engine() {
        let new_plan = || {
            let mut plan = rustdaw_engine::Plan::new(1, SR as u32);
            // Schleife über die ersten 100 Ticks.
            plan.loop_range = Some((0, 2_500));
            plan
        };
        let (mut core, mut engine) = core_with_plan(new_plan());
        core.send(Command::SetLoop { on: true });
        core.send(Command::Play);
        let mut buf = vec![0.0f32; 2 * 3_000];
        engine.render(&mut buf);
        let reported = positions(&events(&mut core));
        assert_eq!(
            reported,
            vec![(20, 1)],
            "nach dem Ende zurück an den Anfang"
        );
        // Die neue Engine bekommt die Schleife wieder, sobald ihr Plan da ist.
        let (mut fresh, handle) = new_engine(SR);
        core.adopt(handle);
        let (out, inbox) = crate::plan_link::plan_channel();
        core.connect_plans(inbox);
        let mut plan = new_plan();
        plan.id = 2;
        out.send(Box::new(plan));
        let _ = events(&mut core);
        fresh.render(&mut buf);
        assert_eq!(positions(&events(&mut core)), vec![(20, 2)]);
    }

    // Hängender Stream

    #[test]
    fn the_health_counts_the_blocks_of_the_callback() {
        let health = StreamHealth::default();
        assert_eq!(health.blocks(), 0);
        health.note_block(64, None);
        health.note_block(64, None);
        assert_eq!(health.blocks(), 2);
        health.reset();
        assert_eq!(
            health.blocks(),
            2,
            "der Zähler läuft über einen Neustart weiter"
        );
    }

    #[test]
    fn a_stream_without_blocks_after_a_fault_counts_as_stalled_once_per_timeout() {
        let t0 = std::time::Instant::now();
        let mut watch = StallWatch::default();
        assert!(!watch.check(true, 10, t0));
        assert!(!watch.check(true, 10, t0 + STALL_TIMEOUT / 2));
        assert!(watch.check(true, 10, t0 + STALL_TIMEOUT));
        assert!(
            !watch.check(true, 10, t0 + STALL_TIMEOUT + STALL_TIMEOUT / 2),
            "die Frist beginnt nach einem Treffer von vorn"
        );
        assert!(watch.check(true, 10, t0 + 2 * STALL_TIMEOUT));
    }

    #[test]
    fn a_running_or_faultless_stream_never_counts_as_stalled() {
        let t0 = std::time::Instant::now();
        let mut watch = StallWatch::default();
        // Blöcke laufen weiter, ein alter Fehler ändert daran nichts.
        for i in 0..10u32 {
            assert!(!watch.check(true, u64::from(i), t0 + STALL_TIMEOUT * i));
        }
        // Ohne Fehler ist ein stehender Zähler kein Hängen.
        let mut watch = StallWatch::default();
        assert!(!watch.check(false, 3, t0));
        assert!(!watch.check(false, 3, t0 + 10 * STALL_TIMEOUT));
    }

    #[test]
    fn a_resuming_engine_continues_at_the_last_position() {
        let (mut core, mut engine) = core_with_plan(rustdaw_engine::Plan::new(1, SR as u32));
        core.send(Command::Play);
        // 100 Ticks zu 25 Samples.
        let mut buf = vec![0.0f32; 2 * 2_500];
        engine.render(&mut buf);
        assert_eq!(positions(&events(&mut core)), vec![(100, 1)]);
        // Ein zweiter Neustart, bevor die erste neue Engine etwas gemeldet hat.
        let (_lost, handle) = new_engine(SR);
        core.adopt_resuming(handle);
        let (mut fresh, handle) = new_engine(SR);
        core.adopt_resuming(handle);
        let (out, inbox) = crate::plan_link::plan_channel();
        core.connect_plans(inbox);
        out.send(Box::new(rustdaw_engine::Plan::new(2, SR as u32)));
        let _ = events(&mut core);
        let mut block = vec![0.0f32; 2 * 25];
        fresh.render(&mut block);
        assert_eq!(
            fresh.position().read(),
            SongPosition { tick: 101, plan: 2 },
            "weiter ab Tick 100, nicht ab 0, und die Wiedergabe läuft"
        );
    }

    /// Kern mit Plan Kanal, Wiedergabe läuft. Der Plan hat `n` Spuren mit den Ids `ids`, eine
    /// Gleichspannung 0.3 liegt auf Spur `on`.
    fn clip_tracks(
        ids: Vec<TrackId>,
        on: usize,
    ) -> (BridgeCore, Engine, crate::plan_link::PlanOutbox) {
        let (mut core, engine) = BridgeCore::demo(SR);
        let (out, inbox) = crate::plan_link::plan_channel();
        core.connect_plans(inbox);
        let audio = Arc::new(rustdaw_engine::ClipAudio::mono(vec![0.3; 96_000]));
        let mut plan = clip_plan(1, SR as u32, &audio);
        plan.tracks = vec![rustdaw_engine::PlanTrack::default(); ids.len()];
        plan.regions[0].track = on;
        out.send_plan(plan, ids);
        core.send(Command::Play);
        let _ = events(&mut core);
        (core, engine, out)
    }

    fn peak_of(levels: &[(MeterTarget, Level)], target: MeterTarget) -> Vec<f32> {
        levels
            .iter()
            .filter(|(t, _)| *t == target)
            .map(|(_, l)| l.peak_l.max(l.peak_r))
            .collect()
    }

    #[test]
    fn clip_track_levels_are_reported_with_their_track_ids() {
        let (mut core, mut engine, _out) = clip_tracks(vec![TrackId(10), TrackId(11)], 1);
        render_past_latency(&mut engine);
        let levels = level_events(&events(&mut core));
        let sounding = peak_of(&levels, MeterTarget::Track(TrackId(11)));
        assert_eq!(sounding.len(), 1);
        assert!(sounding[0] > 0.1, "{sounding:?}");
        assert_eq!(peak_of(&levels, MeterTarget::Track(TrackId(10))), vec![0.0]);
        // Die Spuren des Testmusters und der Master bleiben.
        for id in 0..3 {
            assert_eq!(peak_of(&levels, MeterTarget::Track(TrackId(id))).len(), 1);
        }
        assert_eq!(peak_of(&levels, MeterTarget::Master).len(), 1);
    }

    #[test]
    fn a_clip_track_shadows_a_pattern_track_with_the_same_id() {
        // Projekt Spuren zählen ab 0 wie die Spuren des Testmusters. Die Clip Spur gewinnt, sonst
        // käme für eine Id zweimal ein Pegel.
        let (mut core, mut engine, _out) = clip_tracks(vec![TrackId(1)], 0);
        render_past_latency(&mut engine);
        let levels = level_events(&events(&mut core));
        let one = peak_of(&levels, MeterTarget::Track(TrackId(1)));
        assert_eq!(one.len(), 1, "{levels:?}");
        assert!(one[0] > 0.1, "der Pegel der Clip Spur: {one:?}");
        assert_eq!(peak_of(&levels, MeterTarget::Track(TrackId(0))).len(), 1);
    }

    #[test]
    fn live_values_from_the_song_are_heard_without_a_new_plan() {
        let (mut core, mut engine, out) = clip_tracks(vec![TrackId(4)], 0);
        render_past_latency(&mut engine);
        out.send_live(vec![(0, rustdaw_engine::PlanTrackValue::Gain(0.0))]);
        let _ = events(&mut core);
        // Rampe von 10 ms und Latenz des Begrenzers.
        let mut buf = vec![0.0f32; 2 * (engine.latency_samples() + 1_000)];
        engine.render(&mut buf);
        let tail = &buf[buf.len() - 64..];
        assert!(tail.iter().all(|s| s.abs() < 1e-6), "{tail:?}");
        assert_eq!(engine.position().read().plan, 1, "kein neuer Plan");
    }

    // Lautheit des Masters

    #[test]
    fn play_from_stop_and_seek_reset_the_loudness_but_play_while_playing_does_not() {
        let (mut core, _engine) = BridgeCore::demo(SR);
        let reader = core.loudness();
        let start = reader.resets();
        core.send(Command::Play);
        assert_eq!(reader.resets(), start + 1, "Play aus dem Stop");
        core.send(Command::Play);
        assert_eq!(reader.resets(), start + 1, "Play beim Spielen");
        core.send(Command::Seek { tick: 960 });
        assert_eq!(reader.resets(), start + 2, "Seek");
        core.send(Command::SetTempo { bpm: 90.0 });
        core.send(Command::Stop);
        assert_eq!(reader.resets(), start + 2, "Stop und Tempo");
        // Nach Stop springt der Kopf an den Start zurück: die Werte bleiben, sonst zählte nur
        // noch der Rest im Ring.
        core.send(Command::Seek { tick: 0 });
        assert_eq!(reader.resets(), start + 2, "Seek im Stop");
        core.send(Command::Play);
        assert_eq!(reader.resets(), start + 3);
    }

    #[test]
    fn the_audio_log_starts_on_demand_follows_the_engine_and_reports_in_order() {
        let (mut core, mut engine) = audible_demo(SR);
        // Aus: Sichern tut nichts, es gibt keinen Thread.
        core.save_audio_log();
        assert!(core.capture_worker.is_none());
        assert!(core.take_audio_logs().is_empty());
        core.set_audio_log(1);
        assert!(core.capture_worker.is_some());
        core.send(Command::Play);
        let mut buf = vec![0.0f32; 2 * 512];
        for _ in 0..100 {
            engine.render(&mut buf);
        }
        // Die neue Engine bekommt den Logger, der Mitschnitt läuft dort weiter.
        let (mut fresh, handle) = new_engine(96_000.0);
        core.adopt(handle);
        for _ in 0..100 {
            fresh.render(&mut buf);
        }
        let dir = std::env::temp_dir().join(format!("arpeo-bridge-log-{}", std::process::id()));
        core.save_audio_log_in(Some(dir.clone()));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let logs = loop {
            let logs = core.take_audio_logs();
            if !logs.is_empty() || std::time::Instant::now() > until {
                break logs;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let [log] = logs.as_slice() else {
            panic!("eine Sicherung erwartet: {logs:?}");
        };
        assert!(log.playing);
        let saved = log.result.as_ref().expect("gesichert");
        assert_eq!(saved.sample_rate, 96_000);
        assert!(saved.path.starts_with(&dir) && saved.frames > 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_master_take_runs_without_the_logger_and_reports_its_start_tick_once() {
        let (mut core, mut engine) = audible_demo(SR);
        let dir = std::env::temp_dir().join(format!("arpeo-bridge-take-{}", std::process::id()));
        // Der Logger ist aus (0 Minuten), die Aufnahme startet den Thread trotzdem.
        core.start_master_take_in(Some(dir.clone()));
        assert!(core.capture_worker.is_some() && core.master_take_active);
        core.start_master_take_in(Some(dir.clone()));
        assert_eq!(
            core.master_take_starts.len(),
            1,
            "ein zweiter Start gilt nicht"
        );
        core.send(Command::Play);
        // Ohne auf den Capture Thread zu warten: nichts seit der Bitte darf fehlen.
        let mut out = Vec::new();
        let mut buf = vec![0.0f32; 2 * 512];
        for _ in 0..100 {
            engine.render(&mut buf);
            out.extend_from_slice(&buf);
        }
        // Der Stopp leert den Abgriff ein letztes Mal, ein Warten auf den Takt ist unnötig.
        core.stop_master_take();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let takes = loop {
            let takes = core.take_master_takes();
            if !takes.is_empty() || std::time::Instant::now() > until {
                break takes;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let [take] = takes.as_slice() else {
            panic!("eine Aufnahme erwartet: {takes:?}");
        };
        assert_eq!(take.start_tick, 0);
        let done = take.result.as_ref().expect("fertig");
        assert!(done.path.starts_with(&dir));
        let skipped = engine.latency_samples();
        assert_eq!(done.frames as usize, out.len() / 2 - skipped);
        let got: Vec<f32> = hound::WavReader::open(&done.path)
            .unwrap()
            .samples::<f32>()
            .map(Result::unwrap)
            .collect();
        assert!(
            got == out[2 * skipped..],
            "die Datei ist der Ausgang seit dem Start"
        );
        assert!(core.take_master_takes().is_empty());
        // Ohne Ordner scheitert der Start sofort und sichtbar.
        core.start_master_take_in(None);
        let failed = core.take_master_takes();
        assert!(matches!(
            failed.as_slice(),
            [MasterTake { result: Err(_), .. }]
        ));
        assert!(!core.master_take_active);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_loudness_follows_the_engine_and_starts_over_after_adopt() {
        let wait_for = |what: &str, ok: &dyn Fn() -> bool| {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !ok() {
                assert!(std::time::Instant::now() < until, "Zeit abgelaufen: {what}");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        let (mut core, mut engine) = audible_demo(SR);
        let reader = core.loudness();
        core.send(Command::Play);
        let mut buf = vec![0.0f32; 2 * 512];
        for _ in 0..200 {
            engine.render(&mut buf);
        }
        wait_for("Messung der ersten Engine", &|| {
            reader.read().integrated_lufs.is_finite()
        });

        let before = reader.resets();
        let (mut fresh, handle) = new_engine(96_000.0);
        core.adopt(handle);
        assert_eq!(reader.resets(), before + 1, "adopt setzt zurück");
        wait_for("Zurücksetzen", &|| reader.read().is_unmeasured());
        // Die neue Engine spielt das Muster des Kerns weiter (Step 0 an, Play).
        for _ in 0..400 {
            fresh.render(&mut buf);
        }
        wait_for("Messung der neuen Engine", &|| {
            reader.read().integrated_lufs.is_finite()
        });
        // Ein zweiter Leser sieht dasselbe, es gibt nur einen Messthread.
        assert_eq!(core.loudness().resets(), reader.resets());
    }

    // Override der Automation Lanes und die Master Lane als Master Fader (ADR 0040, Schritt 4)

    /// Plan mit Gleichspannung links und einer Master Lautstärke Lane (Kennung 11) bei `db`.
    fn master_lane_plan(id: u32, db: f32) -> Box<rustdaw_engine::Plan> {
        let mut plan = dc_plan(id);
        plan.lanes.push(rustdaw_engine::PlanLane {
            id: 11,
            target: rustdaw_engine::PlanTarget::MasterVolume,
            points: Box::new([rustdaw_engine::PlanPoint {
                sample: 0,
                value: db,
                curve: rustdaw_model::PointCurve::Linear,
            }]),
            scale: None,
        });
        plan
    }

    /// Letzter linker Wert nach `frames` Frames durch Engine und Master Stufe der Brücke.
    fn through_master(core: &BridgeCore, engine: &mut Engine, frames: usize) -> f32 {
        let mut master = core.master_stage(SR);
        let mut scratch = [0.0f32; SCRATCH_LEN];
        let mut buf = vec![0.0f32; 2 * frames];
        for block in buf.chunks_mut(512) {
            render_block(engine, &mut scratch, block, 2, &mut master);
        }
        buf[2 * frames - 2]
    }

    fn song_core(
        plan: Box<rustdaw_engine::Plan>,
    ) -> (BridgeCore, Engine, crate::plan_link::PlanOutbox) {
        let (mut core, engine) = BridgeCore::demo(SR);
        let (out, inbox) = crate::plan_link::plan_channel();
        core.connect_plans(inbox);
        out.send_plan(plan, vec![TrackId(4)]);
        core.send(Command::Play);
        let _ = events(&mut core);
        (core, engine, out)
    }

    #[test]
    fn a_master_lane_at_0_db_sounds_like_the_fader_at_0_db() {
        // Ohne Lane: Fader bei 0 dB (Verstärkung 1.0) vor der festen Stufe 0.8 der Engine.
        let (mut plain, mut engine, _out) = song_core(dc_plan(1));
        plain.send(Command::SetParam {
            param: MASTER_VOLUME,
            value: 1.0,
        });
        let want = through_master(&plain, &mut engine, 9_600);
        assert!((want - 0.4 * 0.8).abs() < 1e-3, "{want}");
        // Mit der Lane bei 0 dB und dem Fader der Oberfläche woanders: die Lane führt, die Brücke
        // steht auf 1.0 und der Fader wirkt nicht doppelt.
        let (mut core, mut engine, _out) = song_core(master_lane_plan(1, 0.0));
        core.send(Command::SetParam {
            param: MASTER_VOLUME,
            value: 0.5,
        });
        assert_eq!(core.master.get(), 1.0);
        let got = through_master(&core, &mut engine, 9_600);
        assert!((got - want).abs() < 1e-4, "{got} gegen {want}");
    }

    /// Linke Werte der nächsten `frames` Frames durch Engine und eine fortlaufende Master Stufe.
    fn left_through(
        engine: &mut Engine,
        master: &mut MasterStage,
        frames: usize,
        block: usize,
    ) -> Vec<f32> {
        let mut scratch = [0.0f32; SCRATCH_LEN];
        let mut buf = vec![0.0f32; 2 * frames];
        for b in buf.chunks_mut(2 * block) {
            render_block(engine, &mut scratch, b, 2, master);
        }
        buf.chunks(2).map(|f| f[0]).collect()
    }

    #[test]
    fn an_override_of_the_master_lane_gives_the_fader_to_the_engine_and_the_bridge_stays() {
        let (mut core, mut engine, _out) = song_core(master_lane_plan(1, 0.0));
        core.send(Command::SetParam {
            param: MASTER_VOLUME,
            value: 0.5,
        });
        let lane = through_master(&core, &mut engine, 9_600);
        core.send(Command::SetLaneOverride { lane: 11, on: true });
        // Die Brücke bleibt auf 1.0, der Fader wirkt als Live Wert der Lane in der Engine.
        assert_eq!(core.master.get(), 1.0);
        let held = through_master(&core, &mut engine, 9_600);
        assert!(
            (held - lane * 0.5).abs() < 1e-3,
            "{held} gegen {}",
            lane * 0.5
        );
        // Der Fader bewegt sich: die Engine folgt.
        core.send(Command::SetParam {
            param: MASTER_VOLUME,
            value: 0.25,
        });
        assert_eq!(core.master.get(), 1.0);
        let moved = through_master(&core, &mut engine, 9_600);
        assert!((moved - lane * 0.25).abs() < 1e-3, "{moved}");
        // Aus: die Lane führt wieder.
        core.send(Command::SetLaneOverride {
            lane: 11,
            on: false,
        });
        assert_eq!(core.master.get(), 1.0);
        let back = through_master(&core, &mut engine, 9_600);
        assert!((back - lane).abs() < 1e-3, "{back} gegen {lane}");
    }

    #[test]
    fn the_master_level_glides_from_the_fader_to_the_curve_without_a_jump() {
        // Lane bei -20 dB, Fader bei -6 dB (0.5): Brücke mal Engine geht in rund 50 ms von
        // 0.5 auf die Kurve, ohne erst auf 0 dB zu springen.
        let (mut core, mut engine, _out) = song_core(master_lane_plan(1, -20.0));
        let mut master = core.master_stage(SR);
        core.send(Command::SetParam {
            param: MASTER_VOLUME,
            value: 0.5,
        });
        core.send(Command::SetLaneOverride { lane: 11, on: true });
        let held = left_through(&mut engine, &mut master, 9_600, 128);
        let (fader, curve) = (0.4 * 0.8 * 0.5, 0.4 * 0.8 * 0.1);
        assert!((held[9_000] - fader).abs() < 1e-3, "{}", held[9_000]);
        core.send(Command::SetLaneOverride {
            lane: 11,
            on: false,
        });
        let out = left_through(&mut engine, &mut master, 6_000, 128);
        assert!((out[5_000] - curve).abs() < 1e-3, "{}", out[5_000]);
        assert!(
            out[..8].iter().all(|v| (v - fader).abs() < 0.01),
            "beginnt beim Fader: {:?}",
            &out[..8]
        );
        let jump = out
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(jump < 5e-4, "Sprung {jump}");
        // Ohne Überschwingen: nie über den Fader, nie unter die Kurve.
        assert!(out.iter().all(|v| *v <= fader + 1e-3 && *v >= curve - 1e-3));
    }

    #[test]
    fn a_new_engine_without_a_plan_gives_the_master_back_to_the_bridge() {
        let (mut core, _old, _out) = song_core(master_lane_plan(1, 0.0));
        core.send(Command::SetParam {
            param: MASTER_VOLUME,
            value: 0.5,
        });
        assert_eq!(core.master.get(), 1.0);
        let (_fresh, handle) = new_engine(SR);
        core.adopt(handle);
        // Die neue Engine hat noch keinen Plan und keine Lane: der Fader wirkt in der Brücke.
        assert_eq!(core.master.get(), 0.5);
        // Mit dem ersten Plan der neuen Engine führt wieder die Lane.
        _out.send_plan(master_lane_plan(2, 0.0), vec![TrackId(4)]);
        core.send(Command::Play);
        let _ = events(&mut core);
        assert_eq!(core.master.get(), 1.0);
    }

    #[test]
    fn a_plan_without_the_master_lane_returns_the_master_to_the_fader() {
        let (mut core, mut engine, out) = song_core(master_lane_plan(1, -6.0));
        core.send(Command::SetParam {
            param: MASTER_VOLUME,
            value: 0.5,
        });
        assert_eq!(core.master.get(), 1.0);
        out.send_plan(dc_plan(2), vec![TrackId(4)]);
        let _ = events(&mut core);
        assert_eq!(core.master.get(), 0.5);
        let heard = through_master(&core, &mut engine, 9_600);
        assert!((heard - 0.4 * 0.8 * 0.5).abs() < 1e-3, "{heard}");
    }

    #[test]
    fn the_override_command_reaches_the_engine_and_a_new_engine_gets_it_again() {
        let (mut core, mut old, out) = song_core(master_lane_plan(1, -20.0));
        // Ohne Override führt die Lane: -20 dB vor der festen Stufe.
        let led = through_master(&core, &mut old, 9_600);
        assert!((led - 0.4 * 0.8 * 0.1).abs() < 1e-3, "{led}");
        core.send(Command::SetLaneOverride { lane: 11, on: true });
        let held = through_master(&core, &mut old, 9_600);
        assert!((held - 0.4 * 0.8).abs() < 1e-3, "{held}");
        // Eine neue Engine bekommt den Override wieder, der Plan kommt mit dem Plan der Brücke.
        let (mut fresh, handle) = new_engine(SR);
        core.adopt(handle);
        out.send_plan(master_lane_plan(2, -20.0), vec![TrackId(4)]);
        core.send(Command::Play);
        let _ = events(&mut core);
        let again = through_master(&core, &mut fresh, 9_600);
        assert!((again - 0.4 * 0.8).abs() < 1e-3, "{again}");
        assert_eq!(core.master.get(), 1.0, "Override an, Fader auf Standard");
    }
}
