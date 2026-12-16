//! Brücke zwischen den Protokolltypen der Oberfläche und der heutigen Engine.
//!
//! Die Engine spricht noch ihr eigenes `engine::Command` über `std::sync::mpsc` und liefert
//! keine Pegel. Bis Spur A sie auf `rustdaw-protocol` und rtrb umstellt, übersetzt dieses
//! Modul in beide Richtungen und misst die Pegel selbst im Audio Callback.
//!
//! Der Kern (`translate`, `block_levels`, `render_block`, [`BridgeCore`]) braucht weder cpal
//! noch die Oberfläche und ist deshalb ohne Soundkarte testbar.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;

use rustdaw_engine::{Command as EngineCommand, Engine, demo_engine};
use rustdaw_model::TrackId;
use rustdaw_protocol::{Command, Event, Level, MeterTarget};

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
        // Die Engine hat noch keine Parameter nach ParamId. Sobald Spur A auf das Protokoll
        // umstellt, entfällt diese Brücke ohnehin.
        Command::SetParam { .. } => None,
    }
}

/// Peak und RMS je Kanal eines interleaved Stereo Blocks: `(peak_l, peak_r, rms_l, rms_r)`.
///
/// Linear, nie negativ. Ein leerer Block und nicht endliche Samples ergeben 0.
///
/// Läuft im Audio Thread: nur Arithmetik über den Puffer, keine Allokation, kein Index, eine
/// Division nur durch eine geprüfte Frame Zahl größer 0. Ein unvollständiges letztes Frame
/// wird ignoriert.
pub fn block_levels(buf: &[f32]) -> (f32, f32, f32, f32) {
    let (frames, _rest) = buf.as_chunks::<2>();
    if frames.is_empty() {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let (mut peak_l, mut peak_r) = (0.0f32, 0.0f32);
    // f64, damit die Summe der Quadrate auch bei großen Blöcken und Samples nicht überläuft.
    let (mut sum_l, mut sum_r) = (0.0f64, 0.0f64);
    for &[l, r] in frames {
        // Ein NaN oder Inf würde als Peak oder RMS in der Anzeige hängen bleiben.
        let l = if l.is_finite() { l } else { 0.0 };
        let r = if r.is_finite() { r } else { 0.0 };
        peak_l = peak_l.max(l.abs());
        peak_r = peak_r.max(r.abs());
        sum_l += f64::from(l) * f64::from(l);
        sum_r += f64::from(r) * f64::from(r);
    }
    let n = frames.len() as f64; // größer 0, oben geprüft
    (
        peak_l,
        peak_r,
        (sum_l / n).sqrt() as f32,
        (sum_r / n).sqrt() as f32,
    )
}

/// Pegel vom Audio Thread zur Oberfläche, nur über Atomics.
///
/// Alle Werte sind `f32::to_bits` mit `Ordering::Relaxed`. Es gibt keine Reihenfolge zwischen
/// den vier Werten zu wahren, jeder steht für sich, deshalb reicht Relaxed.
#[derive(Debug, Default)]
pub struct LevelMeter {
    peak_l: AtomicU32,
    peak_r: AtomicU32,
    rms_l: AtomicU32,
    rms_r: AtomicU32,
}

impl LevelMeter {
    /// Misst einen Block und hält Peaks bis zum nächsten [`LevelMeter::take`].
    ///
    /// Audio Thread: keine Allokation, keine Sperre, keine Ausgabe, kein Panic.
    pub fn publish(&self, buf: &[f32]) {
        let (peak_l, peak_r, rms_l, rms_r) = block_levels(buf);
        // `block_levels` liefert nur endliche Werte größer oder gleich 0 (kein -0.0, weil
        // `abs` und `sqrt` es nicht erzeugen). Für solche f32 ordnen die Bitmuster als u32
        // genauso wie die Werte, deshalb ist `fetch_max` auf den Bits der Maximalwert.
        self.peak_l.fetch_max(peak_l.to_bits(), Ordering::Relaxed);
        self.peak_r.fetch_max(peak_r.to_bits(), Ordering::Relaxed);
        self.rms_l.store(rms_l.to_bits(), Ordering::Relaxed);
        self.rms_r.store(rms_r.to_bits(), Ordering::Relaxed);
    }

    /// Liest die Pegel und setzt die Peaks zurück. Der RMS bleibt der des letzten Blocks.
    pub fn take(&self) -> Level {
        Level {
            peak_l: f32::from_bits(self.peak_l.swap(0, Ordering::Relaxed)),
            peak_r: f32::from_bits(self.peak_r.swap(0, Ordering::Relaxed)),
            rms_l: f32::from_bits(self.rms_l.load(Ordering::Relaxed)),
            rms_r: f32::from_bits(self.rms_r.load(Ordering::Relaxed)),
        }
    }
}

/// Merkt sich, ob der cpal Stream einen Fehler gemeldet hat.
///
/// Der Fehler Callback läuft unter ALSA im Audio Thread und darf dort weder ausgeben noch
/// sperren. Er setzt nur das Flag, gemeldet wird außerhalb des Audio Threads.
#[derive(Debug, Default)]
pub struct StreamHealth {
    failed: std::sync::atomic::AtomicBool,
}

impl StreamHealth {
    /// Audio Thread: markiert den Stream als fehlerhaft, ohne Allokation, Sperre oder Ausgabe.
    pub fn mark_failed(&self) {
        self.failed.store(true, Ordering::Relaxed);
    }

    /// Ob seit dem Start ein Fehler gemeldet wurde.
    pub fn has_failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }
}

/// Der Inhalt des Audio Callbacks: rendert `data` und misst den Pegel.
///
/// Die Engine rendert immer Stereo. Hat das Gerät mehr oder weniger Kanäle, geht das Ergebnis
/// über `scratch` und wird verteilt: Kanal 0 links, Kanal 1 rechts, alle weiteren still. Der
/// Pegel ist der des Stereo Mixes, nicht der der Gerätekanäle. Bei mehr als 2 Kanälen und
/// mehr Frames als `scratch` fasst, wird in Stücken gerendert und jedes Stück veröffentlicht.
///
/// Audio Thread: keine Allokation, keine Sperre, keine Ausgabe, kein Panic, auch nicht bei
/// leerem `data` oder `channels == 0`.
pub fn render_block(
    engine: &mut Engine,
    scratch: &mut [f32; SCRATCH_LEN],
    data: &mut [f32],
    channels: usize,
    meter: &LevelMeter,
) {
    if channels == 2 {
        engine.render(data);
        meter.publish(data);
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
        meter.publish(stereo);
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

/// Zustand der Brücke ohne cpal.
///
/// Führt den Transport selbst, weil die Engine ihn nicht meldet, und bestätigt jeden
/// Transport Befehl der Oberfläche als [`Event::Transport`].
pub struct BridgeCore {
    tx: Sender<EngineCommand>,
    playhead: Arc<AtomicUsize>,
    meter: Arc<LevelMeter>,
    playing: bool,
    bpm: f32,
    last_playhead: usize,
    pending: VecDeque<Event>,
    initial: Vec<InitialTrack>,
}

impl BridgeCore {
    /// Kern samt Demo Engine, die der Aufrufer in den Audio Thread bringt.
    pub fn demo(sample_rate: f32) -> (Self, Engine) {
        let (engine, tx) = demo_engine(sample_rate);
        // Jetzt lesen: danach gehört die Engine dem Audio Thread.
        let initial = engine
            .track_names()
            .into_iter()
            .zip(engine.pattern_snapshot())
            .enumerate()
            .map(|(i, (name, steps))| InitialTrack {
                id: TrackId(u32::try_from(i).unwrap_or(u32::MAX)),
                name,
                steps: steps.to_vec(),
            })
            .collect();
        let core = Self {
            playhead: engine.playhead(),
            tx,
            meter: Arc::default(),
            playing: false,
            bpm: ENGINE_DEFAULT_BPM,
            last_playhead: 0,
            pending: VecDeque::new(),
            initial,
        };
        (core, engine)
    }

    /// Die Spuren der Engine zum Zeitpunkt der Erzeugung, noch vor dem Audio Thread.
    pub fn initial_tracks(&self) -> Vec<InitialTrack> {
        self.initial.clone()
    }

    /// Der Pegelspeicher, den der Audio Callback füllt.
    pub fn meter(&self) -> Arc<LevelMeter> {
        Arc::clone(&self.meter)
    }

    /// Nimmt einen Befehl der Oberfläche entgegen.
    ///
    /// Ist die Engine nicht mehr da, geht der Befehl verloren, der Zustand der Brücke und die
    /// Bestätigung gelten trotzdem, damit die Oberfläche bedienbar bleibt.
    pub fn send(&mut self, cmd: Command) {
        if let Some(engine_cmd) = translate(cmd) {
            let _ = self.tx.send(engine_cmd);
        }
        match cmd {
            Command::Play => self.playing = true,
            Command::Stop => self.playing = false,
            Command::SetTempo { bpm } if bpm.is_finite() => self.bpm = clamp_bpm(bpm),
            Command::SetTempo { .. } | Command::ToggleStep { .. } | Command::SetParam { .. } => {}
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

    /// Übergibt anstehende Ereignisse, dann Playhead bei Änderung, dann den Pegel.
    pub fn poll(&mut self, sink: &mut dyn FnMut(Event)) {
        while let Some(event) = self.pending.pop_front() {
            sink(event);
        }
        let head = self.playhead.load(Ordering::Relaxed);
        if head != self.last_playhead {
            self.last_playhead = head;
            sink(Event::Playhead {
                step: u16::try_from(head).unwrap_or(u16::MAX),
            });
        }
        sink(Event::Level {
            target: MeterTarget::Master,
            level: self.meter.take(),
        });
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
        sample_rate: config.sample_rate.0,
        buffer: match config.buffer_size {
            cpal::BufferSize::Fixed(frames) => Some(frames),
            cpal::BufferSize::Default => None,
        },
    }
}

/// Brücke zum echten Audio Gerät: Engine im cpal Callback, Befehle und Ereignisse über
/// [`BridgeCore`].
///
/// Hält den cpal Stream am Leben, mit dem Drop endet der Ton.
#[cfg(feature = "audio")]
pub struct EngineBridge {
    // Nur die `EngineLink` Impl hinter `gui` liest den Kern.
    #[cfg_attr(not(feature = "gui"), allow(dead_code))]
    core: BridgeCore,
    // Nur die `EngineLink` Impl hinter `gui` meldet Stream Fehler.
    #[cfg_attr(not(feature = "gui"), allow(dead_code))]
    health: Arc<StreamHealth>,
    #[cfg_attr(not(feature = "gui"), allow(dead_code))]
    error_reported: bool,
    _stream: Option<cpal::Stream>,
    device: Option<DeviceInfo>,
}

#[cfg(feature = "audio")]
impl EngineBridge {
    /// Öffnet das Standard Ausgabegerät. Gelingt das nicht, etwa ohne Soundkarte in der CI,
    /// steht eine Zeile auf stderr und die Brücke läuft ohne Ton weiter, statt zu paniken.
    pub fn start() -> Self {
        match Self::open() {
            Ok(bridge) => bridge,
            Err(err) => {
                eprintln!("rustdaw: kein Audio ({err}), die Oberflaeche laeuft ohne Ton");
                Self::silent()
            }
        }
    }

    /// Öffnet das Standard Ausgabegerät und meldet den Fehler, statt still weiterzulaufen.
    ///
    /// Für Aufrufer, die bei fehlendem Gerät etwas anderes tun wollen als [`Self::start`],
    /// etwa auf die Mock Engine der Oberfläche zurückfallen.
    pub fn try_start() -> Result<Self, Box<dyn std::error::Error>> {
        Self::open()
    }

    /// Die Spuren der Engine beim Start. Auch die stumme Brücke liefert die Demo Spuren, damit
    /// das Raster ohne Soundkarte bedienbar bleibt, die Klicks verhallen dann nur.
    pub fn initial_tracks(&self) -> Vec<InitialTrack> {
        self.core.initial_tracks()
    }

    /// Angaben zum geöffneten Ausgabegerät, `None` bei der stummen Brücke.
    pub fn device_info(&self) -> Option<&DeviceInfo> {
        self.device.as_ref()
    }

    /// Brücke ohne Gerät. Transport und Tempo werden bestätigt, gerendert wird nichts und der
    /// Pegel bleibt 0.
    pub fn silent() -> Self {
        // Die Engine wird nie gerendert und gleich verworfen, `send` ignoriert den Fehler.
        let (core, _engine) = BridgeCore::demo(48_000.0);
        Self {
            core,
            health: Arc::default(),
            error_reported: false,
            _stream: None,
            device: None,
        }
    }

    /// Öffnet den Ausgabestream wie `daw` (f32 Format, Mehrkanal über `render_block`).
    fn open() -> Result<Self, Box<dyn std::error::Error>> {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

        let host = cpal::default_host();
        let host_name = host.id().name();
        let device = host
            .default_output_device()
            .ok_or("kein Ausgabegeraet gefunden")?;
        let supported = device.default_output_config()?;
        if supported.sample_format() != cpal::SampleFormat::F32 {
            return Err(
                "das Geraet nutzt kein f32 Format, bitte PipeWire oder PulseAudio ALSA Plugin nutzen"
                    .into(),
            );
        }
        let config: cpal::StreamConfig = supported.config();
        let sample_rate = config.sample_rate.0 as f32;
        let channels = usize::from(config.channels);

        let (core, mut engine) = BridgeCore::demo(sample_rate);
        let meter = core.meter();
        let mut scratch = [0.0f32; SCRATCH_LEN];
        let health = Arc::new(StreamHealth::default());
        let health_cb = Arc::clone(&health);
        let stream = device.build_output_stream(
            &config,
            move |data: &mut [f32], _| {
                render_block(&mut engine, &mut scratch, data, channels, &meter);
            },
            // Läuft unter ALSA im Audio Thread: nur das Flag setzen, nicht ausgeben.
            move |_err| health_cb.mark_failed(),
            None,
        )?;
        stream.play()?;
        eprintln!(
            "rustdaw: Ausgabe {} mit {sample_rate} Hz, {channels} Kanaele",
            device.name().unwrap_or_default()
        );
        Ok(Self {
            core,
            health,
            error_reported: false,
            _stream: Some(stream),
            device: Some(device_info(host_name, &config)),
        })
    }
}

#[cfg(all(feature = "audio", feature = "gui"))]
impl rustdaw_ui::link::EngineLink for EngineBridge {
    fn send(&mut self, cmd: Command) {
        self.core.send(cmd);
    }

    fn poll(&mut self, sink: &mut dyn FnMut(Event)) {
        // UI Thread: einen Stream Fehler genau einmal melden, nicht bei jedem Poll.
        if !self.error_reported && self.health.has_failed() {
            self.error_reported = true;
            eprintln!("rustdaw: der Audio Stream hat einen Fehler gemeldet, der Ton kann fehlen");
        }
        self.core.poll(sink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{ParamId, TrackId};

    const SR: f32 = 48_000.0;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    fn events(core: &mut BridgeCore) -> Vec<Event> {
        let mut got = Vec::new();
        core.poll(&mut |e| got.push(e));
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
    fn demo_core_reports_kick_snare_hat_with_their_patterns() {
        let (core, _engine) = BridgeCore::demo(SR);
        let tracks = core.initial_tracks();
        let names: Vec<&str> = tracks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["kick", "snare", "hat"]);
        let ids: Vec<TrackId> = tracks.iter().map(|t| t.id).collect();
        assert_eq!(ids, [TrackId(0), TrackId(1), TrackId(2)]);
        let on = |t: &InitialTrack| -> Vec<usize> {
            (0..t.steps.len()).filter(|&i| t.steps[i]).collect()
        };
        assert_eq!(tracks[0].steps.len(), 16);
        assert_eq!(on(&tracks[0]), [0, 4, 8, 12]);
        assert_eq!(on(&tracks[1]), [4, 12]);
        assert_eq!(on(&tracks[2]), [0, 2, 4, 6, 8, 10, 12, 14]);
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

    // block_levels

    #[test]
    fn block_levels_of_silence_are_zero() {
        assert_eq!(block_levels(&[0.0; 64]), (0.0, 0.0, 0.0, 0.0));
    }

    #[test]
    fn block_levels_of_a_square_wave_of_0_5() {
        let buf: Vec<f32> = (0..64)
            .flat_map(|i| {
                let v = if i % 2 == 0 { 0.5 } else { -0.5 };
                [v, v]
            })
            .collect();
        let (pl, pr, rl, rr) = block_levels(&buf);
        for v in [pl, pr, rl, rr] {
            assert!(close(v, 0.5), "{v}");
        }
    }

    #[test]
    fn block_levels_keep_unequal_channels_apart() {
        // links Gleichspannung 1.0, rechts abwechselnd 0.25 und 0
        let buf = [1.0, 0.25, 1.0, 0.0, 1.0, 0.25, 1.0, 0.0];
        let (pl, pr, rl, rr) = block_levels(&buf);
        assert!(close(pl, 1.0));
        assert!(close(pr, 0.25));
        assert!(close(rl, 1.0));
        // sqrt((0.0625 + 0 + 0.0625 + 0) / 4)
        assert!(close(rr, 0.176_776_7), "{rr}");
    }

    #[test]
    fn block_levels_of_an_empty_buffer_are_zero_and_do_not_panic() {
        assert_eq!(block_levels(&[]), (0.0, 0.0, 0.0, 0.0));
        assert_eq!(block_levels(&[0.9]), (0.0, 0.0, 0.0, 0.0), "no full frame");
    }

    #[test]
    fn block_levels_ignore_non_finite_samples() {
        let (pl, pr, rl, rr) = block_levels(&[f32::NAN, f32::INFINITY, 0.5, -0.5]);
        for v in [pl, pr, rl, rr] {
            assert!(v.is_finite() && v >= 0.0, "{v}");
        }
        assert!(close(pl, 0.5));
        assert!(close(pr, 0.5));
    }

    // LevelMeter

    #[test]
    fn level_meter_keeps_the_maximum_peak_until_taken() {
        let m = LevelMeter::default();
        m.publish(&[0.2, 0.1, 0.2, 0.1]);
        m.publish(&[0.8, 0.4, 0.8, 0.4]);
        m.publish(&[0.1, 0.1, 0.1, 0.1]);
        let level = m.take();
        assert!(close(level.peak_l, 0.8));
        assert!(close(level.peak_r, 0.4));
        assert!(close(level.rms_l, 0.1), "rms is the latest block");
    }

    #[test]
    fn level_meter_take_resets_peaks_but_keeps_the_last_rms() {
        let m = LevelMeter::default();
        m.publish(&[0.5, 0.5, 0.5, 0.5]);
        let _ = m.take();
        let again = m.take();
        assert_eq!(again.peak_l, 0.0);
        assert_eq!(again.peak_r, 0.0);
        assert!(close(again.rms_l, 0.5));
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
        let (mut core, mut engine) = BridgeCore::demo(SR);
        let meter = core.meter();
        let mut scratch = [0.0; SCRATCH_LEN];
        let mut block = vec![0.0f32; 2 * 512];

        core.send(Command::Play);
        render_block(&mut engine, &mut scratch, &mut block, 2, &meter);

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
        let meter = core.meter();
        let mut scratch = [0.0; SCRATCH_LEN];
        let mut block = vec![0.0f32; 2 * 512];
        render_block(&mut engine, &mut scratch, &mut block, 2, &meter);
        let level = master_level(&events(&mut core));
        assert_eq!(level.peak_l, 0.0);
        assert_eq!(level.rms_l, 0.0);
    }

    #[test]
    fn toggle_step_reaches_the_engine() {
        let (mut core, mut engine) = BridgeCore::demo(SR);
        let meter = core.meter();
        let mut scratch = [0.0; SCRATCH_LEN];
        let mut block = vec![0.0f32; 2 * 64];
        assert!(!engine.pattern_snapshot()[0][1]);
        core.send(Command::ToggleStep {
            track: TrackId(0),
            step: 1,
        });
        render_block(&mut engine, &mut scratch, &mut block, 2, &meter);
        assert!(engine.pattern_snapshot()[0][1]);
    }

    #[test]
    fn more_channels_get_left_and_right_and_silence_and_are_measured_on_the_stereo_mix() {
        let (mut core, mut engine) = BridgeCore::demo(SR);
        let meter = core.meter();
        let mut scratch = [0.0; SCRATCH_LEN];
        let channels = 6;
        // Mehr Frames als in den Zwischenpuffer passen, damit die Aufteilung laufen muss.
        let frames = SCRATCH_FRAMES + 100;
        let mut block = vec![9.0f32; channels * frames];

        core.send(Command::Play);
        render_block(&mut engine, &mut scratch, &mut block, channels, &meter);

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
        let meter = core.meter();
        let mut scratch = [0.0; SCRATCH_LEN];
        render_block(&mut engine, &mut scratch, &mut [], 2, &meter);
        render_block(&mut engine, &mut scratch, &mut [], 8, &meter);
        render_block(&mut engine, &mut scratch, &mut [0.0; 16], 0, &meter);
        render_block(&mut engine, &mut scratch, &mut [0.0; 16], 1, &meter);
        render_block(&mut engine, &mut scratch, &mut [0.0; 7], 2, &meter);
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
        let meter = core.meter();
        let mut scratch = [0.0; SCRATCH_LEN];
        // Stereo mit ungerader Länge: das letzte Sample gehört zu keinem Frame.
        let mut stereo = [1.0f32; 7];
        render_block(&mut engine, &mut scratch, &mut stereo, 2, &meter);
        assert_eq!(stereo[6], 0.0);
        // Sechs Kanäle, 2 volle Frames plus 3 lose Samples.
        let mut surround = [1.0f32; 15];
        render_block(&mut engine, &mut scratch, &mut surround, 6, &meter);
        assert!(surround[12..].iter().all(|&s| s == 0.0));
    }

    #[cfg(feature = "audio")]
    fn stream_config(rate: u32, buffer: cpal::BufferSize) -> cpal::StreamConfig {
        cpal::StreamConfig {
            channels: 2,
            sample_rate: cpal::SampleRate(rate),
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
        let mut bridge = EngineBridge::silent();
        bridge.core.send(Command::Play);
        let got = events(&mut bridge.core);
        assert!(got.contains(&Event::Transport {
            playing: true,
            bpm: 120.0
        }));
        assert_eq!(master_level(&got).peak_l, 0.0);
    }
}
