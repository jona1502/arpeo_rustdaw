//! Die Audio Engine. Sie kennt weder Soundkarte noch Oberflaeche.
//! Sie bekommt Befehle ueber eine wartefreie Warteschlange (rtrb) und fuellt auf Anfrage einen Puffer.
//! Dadurch laesst sie sich offline rendern und sauber testen.
//!
//! Regeln fuer alles in `render`, weil es im Audio Thread laeuft.
//! Keine Allokation, kein Mutex, kein Dateizugriff, keine Ausgabe.

use crate::analysis::{ANALYSIS_FRAMES, AnalysisTap, ProbeControl, probe_pair};
use crate::delay_comp::{LatencyReader, MAX_COMPENSATION_FRAMES};
use crate::delay_line::{Line, Tap};
use crate::external::ExternalFx;
use crate::insert::{InsertChain, InsertFx, InsertKind, InsertTarget};
use crate::live::{LIVE_BLOCK_EVENTS, LiveNote, LiveNoteInput, LiveNoteReader, live_pair};
use crate::meter::{ChunkStats, MeterReader, MeterWriter};
use crate::monitor::{MonitorControl, MonitorInput, MonitorReader, monitor_pair};
use crate::plan::Plan;
use crate::plan_mix::{PLAN_MIX_TRACKS, PlanTrackValue};
use crate::playback::{MonitorBlock, Playback};
use crate::position::{PositionReader, PositionWriter};
use crate::reduction::{ReductionReader, reduction_bank};
use crate::tap::{MasterTap, TAP_FRAMES, TapWriter, master_tap_pair};
use rtrb::{Consumer, Producer, RingBuffer};
use rustdaw_dsp::effect::Effect;
use rustdaw_dsp::envelope::AdsrParams;
use rustdaw_dsp::limiter::Limiter;
use rustdaw_dsp::sampler::{SampleData, Sampler, SamplerMode, SamplerParams};
use rustdaw_dsp::samples;
use rustdaw_dsp::sanitize::sanitize;
use rustdaw_dsp::smooth::{Ramp, ramp_len};
use std::f32::consts::FRAC_PI_4;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

pub const STEPS: usize = 16;
/// Stimmen je Spur im Sampler.
pub const MAX_VOICES: usize = 8;
/// Note, mit der jeder Step den Sampler anschlaegt. Zugleich die Grundnote des Samples,
/// das Sample klingt also in Originaltonhoehe.
const STEP_NOTE: u8 = 60;

/// Obergrenze des Master Begrenzers in dBFS.
const LIMITER_CEILING_DB: f32 = -0.3;
/// Vorausschau des Master Begrenzers in Millisekunden, zugleich seine Latenz.
const LIMITER_LOOKAHEAD_MS: f32 = 0.5;
/// Frames, die `render` auf einmal durch den Begrenzer schickt.
const LIMITER_BLOCK: usize = 256;

/// Dauer der Rampen in Millisekunden, mit denen Gain, Pan, Mute, Master und der Bypass der
/// Inserts ihren neuen Wert erreichen, damit eine Aenderung nicht knackt (Zipper Geraeusch).
///
/// Die Rampe ist linear und laeuft je Sample, ihr groesster Schritt ist die Aenderung geteilt
/// durch `PARAM_RAMP_MS * Abtastrate / 1000` Frames. Alles, was vor dem ersten gerenderten Frame
/// eintrifft, gilt sofort, ein geladenes Projekt blendet also nicht ein.
pub const PARAM_RAMP_MS: f32 = 10.0;

/// Laenge der Ueberblendung in Frames bei Seek, Schleifenende, Plan Tausch, Play und Stop.
///
/// 64 Frames sind 1,3 ms bei 48 kHz und 1,5 ms bei 44,1 kHz: kurz genug, dass ein Sprung
/// unmittelbar klingt, lang genug, dass er nicht knackt (ADR 0019, Wert nach Hoertest anpassen).
pub const PLAN_FADE_FRAMES: u32 = 64;

/// Plan Spuren mit eigenem Instrument fuer Noten (ADR 0019 Schritt 6). Noten auf Spuren ab
/// diesem Index bleiben still.
pub const PLAN_NOTE_TRACKS: usize = 128;

/// Release des eingebauten Instruments der Plan Spuren in Sekunden: so lange klingt eine Note
/// nach ihrem Aus Ereignis nach.
pub const NOTE_RELEASE_SECONDS: f32 = 0.15;

/// Plaetze im Ring der Plaene zur Engine. Die Engine nimmt je Block nur den neuesten.
pub const PLAN_CAPACITY: usize = 4;

/// Alles was die Oberflaeche der Engine sagen kann.
#[derive(Debug, Clone, Copy)]
pub enum Command {
    /// Wiedergabe, aus dem Stand erst nach dem Vorzaehler des Plans (`Plan::count_in`).
    Play,
    /// Wie [`Command::Play`], aber ohne den Vorzaehler des Plans.
    PlayWithoutCountIn,
    Stop,
    SetBpm(f32),
    ToggleStep {
        track: usize,
        step: usize,
    },
    SetStep {
        track: usize,
        step: usize,
        on: bool,
    },
    SetGain {
        track: usize,
        gain: f32,
    },
    SetPan {
        track: usize,
        pan: f32,
    },
    SetMute {
        track: usize,
        mute: bool,
    },
    SetMaster(f32),
    /// Swing von 0.0 (gerade) bis 1.0 (volle Triole), siehe `Engine::swing`.
    SetSwing(f32),
    /// Waehlt die Effektart eines Insert Platzes, `None` leert ihn. Siehe `insert`.
    SetInsertKind {
        target: InsertTarget,
        slot: usize,
        kind: Option<InsertKind>,
    },
    /// Schaltet den Bypass eines Insert Platzes.
    SetInsertBypass {
        target: InsertTarget,
        slot: usize,
        bypass: bool,
    },
    /// Waehlt die Schluesselquelle (Spurindex) eines Kompressor oder Gate Platzes, `None` nimmt wieder das
    /// eigene Eingangssignal. Der Schluessel ist das Signal der Quellspur nach dem Sampler und vor
    /// allen Inserts und dem Fader, aus demselben Block. Siehe `insert`.
    SetInsertSidechain {
        target: InsertTarget,
        slot: usize,
        source: Option<usize>,
    },
    /// Setzt einen Parameter der gewaehlten Art, Tabelle in `insert`.
    SetInsertParam {
        target: InsertTarget,
        slot: usize,
        param: u8,
        value: f32,
    },
    /// Springt an einen Tick, umgerechnet mit der Tempo Tabelle des aktuellen Plans.
    /// Ohne Plan wirkungslos.
    Seek {
        tick: u64,
    },
    /// Schaltet die Schleife des Plans (`Plan::loop_range`) ein oder aus.
    SetLoop {
        on: bool,
    },
    /// Setzt einen Live Wert einer Plan Spur (Index in `Plan::tracks`) im aktuellen Plan, mit
    /// Rampe ueber `PARAM_RAMP_MS`. Ohne Plan oder bei unbekannter Spur wirkungslos. Ein neuer
    /// Plan bringt wieder seine eigenen Startwerte mit (siehe `plan_mix`).
    SetPlanTrack {
        track: usize,
        value: PlanTrackValue,
    },
    /// Schaltet den Override einer Automation Lane (Kennung `PlanLane::id`) ein oder aus, siehe
    /// `plan_mix` (ADR 0040). Eine unbekannte Kennung wirkt erst, wenn der Plan die Lane hat.
    SetLaneOverride {
        lane: u32,
        on: bool,
    },
    /// Meldet den Master Fader der Oberflaeche (linear, 0 bis 2) als Live Wert der Master Lane:
    /// bei deren Override gilt er statt der Lane, beim Rueckgleiten ist er der Ausgangspunkt. Er
    /// multipliziert die feste Master Stufe nur im Zusammenspiel mit einer Master Lane im Plan
    /// (sonst wirkt der Fader in der Bruecke), siehe `plan_mix`.
    SetMasterLive(f32),
}

/// Anzahl Befehle, die in der Warteschlange zur Engine Platz haben.
pub const COMMAND_CAPACITY: usize = 1024;

/// Die Warteschlange ist voll, der Befehl wurde nicht eingereiht.
///
/// Der Sender blockiert nie. Die Oberflaeche verwirft den Befehl und macht weiter, die Engine
/// leert die Warteschlange mit jedem Block, ein voller Ring heisst also, dass der Audio Thread
/// steht oder ueber 1000 Befehle in einem Block kamen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandQueueFull;

impl std::fmt::Display for CommandQueueFull {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Befehlswarteschlange der Engine ist voll")
    }
}

impl std::error::Error for CommandQueueFull {}

/// Plaetze im Ring der fertig gebauten Instanzen, eine je `SetInsertKind` mit Art.
const FX_CAPACITY: usize = COMMAND_CAPACITY;
/// Plaetze im Rueckgabe Ring. Hoechstens so viele Instanzen kommen zurueck, wie Befehle seit dem
/// letzten Leeren durch den Sender verarbeitet wurden (hoechstens ein voller Befehlsring plus
/// der eine Befehl, der dem Leeren folgte), dazu ein Platz Reserve. Dazu kommen die, die beim
/// Leeren noch ausblendeten, hoechstens eine je Platz aller Ketten
/// (die des Plans, dazu Master und Testmuster).
const BACK_CAPACITY: usize =
    COMMAND_CAPACITY + 2 + (crate::PLAN_MIX_TRACKS + 8) * crate::INSERT_SLOTS;
/// Plaetze im Rueckgabe Ring der Plaene. Zwischen zwei Leerungen durch den Sender (jedes
/// `set_plan`, `send` und `reclaim`) leben hoechstens die Plaene im Ring, der aktuelle und der
/// ausblendende, alle koennen zurueckkommen. Dazu ein Platz Reserve.
const PLAN_BACK_CAPACITY: usize = PLAN_CAPACITY + 3;

/// Sendeseite der Befehlswarteschlange, gehoert genau einem Thread (Oberflaeche).
///
/// Wartefrei (rtrb), `send` braucht `&mut self`. Wer sie zwischen Threads teilen muss, packt sie
/// auf der Seite der Oberflaeche in einen Mutex, nie auf der Seite des Audio Threads.
///
/// Fuer `SetInsertKind` mit Art baut `send` die Effekt Instanz (allokiert, auf der Seite der
/// Oberflaeche) und reicht sie ueber einen zweiten Ring vor dem Befehl weiter. Dieselbe Methode
/// gibt die Instanzen frei, die die Engine zurueckschickt. Es muss also weiter gesendet werden,
/// damit zurueckgegebene Instanzen verschwinden, was bei jedem Wechsel ohnehin geschieht.
///
/// Plaene (ADR 0019) gehen mit `set_plan` ueber einen eigenen Ring, alte kommen ueber einen
/// Rueckgabe Ring zurueck und werden hier freigegeben, mit ihnen die Quellen, die nur sie hielten.
/// Wer laenger nichts sendet, ruft `reclaim` regelmaessig (etwa im Poll der Position), sonst
/// bleibt ein ersetzter Plan samt Audio im Speicher, bis zum naechsten Senden.
pub struct CommandSender {
    cmds: Producer<Command>,
    fx: Producer<Box<InsertFx>>,
    back: Consumer<Box<InsertFx>>,
    plans: Producer<Box<Plan>>,
    plan_back: Consumer<Box<Plan>>,
    sample_rate: f32,
}

/// Empfangsseite der Befehlswarteschlange, gehoert der Engine (Audio Thread).
pub struct CommandReceiver {
    cmds: Consumer<Command>,
    fx: Consumer<Box<InsertFx>>,
    back: Producer<Box<InsertFx>>,
    plans: Consumer<Box<Plan>>,
    plan_back: Producer<Box<Plan>>,
}

impl CommandSender {
    /// Reiht einen Befehl ein. Ist ein Ring voll, kommt `Err` zurueck, der Befehl geht verloren.
    pub fn send(&mut self, cmd: Command) -> Result<(), CommandQueueFull> {
        self.reclaim();
        if let Command::SetInsertKind { kind: Some(k), .. } = cmd {
            // Beide Ringe pruefen, bevor etwas gebaut wird: danach darf kein Push scheitern,
            // sonst kaemen Instanzen und Befehle aus dem Takt.
            if self.cmds.slots() == 0 || self.fx.slots() == 0 {
                return Err(CommandQueueFull);
            }
            let fx = Box::new(InsertFx::new(k, self.sample_rate));
            self.fx.push(fx).map_err(|_| CommandQueueFull)?;
        }
        self.cmds.push(cmd).map_err(|_| CommandQueueFull)
    }

    /// Setzt eine fertige fremde Instanz (`external`) in einen Insert Platz. Sie heisst dort
    /// `InsertKind::External` mit ihrer Kennung. Ist ein Ring voll, geht sie verloren und wird
    /// hier freigegeben.
    pub fn install_external(
        &mut self,
        target: InsertTarget,
        slot: usize,
        fx: Box<dyn ExternalFx>,
    ) -> Result<(), CommandQueueFull> {
        self.install(target, slot, InsertFx::external(fx))
    }

    /// Wie [`CommandSender::install_external`], fuer jede schon gebaute Instanz.
    pub fn install(
        &mut self,
        target: InsertTarget,
        slot: usize,
        fx: InsertFx,
    ) -> Result<(), CommandQueueFull> {
        self.reclaim();
        if self.cmds.slots() == 0 || self.fx.slots() == 0 {
            return Err(CommandQueueFull);
        }
        let kind = Some(fx.kind());
        self.fx.push(Box::new(fx)).map_err(|_| CommandQueueFull)?;
        self.cmds
            .push(Command::SetInsertKind { target, slot, kind })
            .map_err(|_| CommandQueueFull)
    }

    /// Reicht einen neuen Wiedergabeplan an die Engine. Der Plan wird vorher normalisiert
    /// (`Plan::normalize`). Ist der Ring voll, kommt der Plan unveraendert zurueck.
    ///
    /// Die Engine uebernimmt am Anfang des naechsten Blocks den neuesten Plan im Ring, aeltere
    /// kommen ungespielt zurueck. Laeuft die Wiedergabe, blendet sie in `PLAN_FADE_FRAMES`
    /// Frames vom alten zum neuen Plan ueber.
    pub fn set_plan(&mut self, mut plan: Box<Plan>) -> Result<(), Box<Plan>> {
        self.reclaim();
        plan.normalize();
        self.plans.push(plan).map_err(|rtrb::PushError::Full(p)| p)
    }

    /// Gibt Plaene und Effekt Instanzen frei, die die Engine zurueckgeschickt hat, hier und nie
    /// im Audio Thread. `send` und `set_plan` tun das von selbst.
    pub fn reclaim(&mut self) {
        while let Ok(old) = self.back.pop() {
            drop(old);
        }
        while let Ok(old) = self.plan_back.pop() {
            drop(old);
        }
    }
}

impl CommandReceiver {
    /// Holt den naechsten Befehl, ohne Sperre und ohne Allokation.
    pub fn try_recv(&mut self) -> Option<Command> {
        self.cmds.pop().ok()
    }

    /// Holt die zu einem `SetInsertKind` gehoerende Instanz.
    fn take_fx(&mut self) -> Option<Box<InsertFx>> {
        self.fx.pop().ok()
    }

    /// Schickt eine nicht mehr gebrauchte Instanz zur Freigabe an die Sendeseite.
    fn give_back(&mut self, fx: Box<InsertFx>) {
        if let Err(rtrb::PushError::Full(fx)) = self.back.push(fx) {
            // Kann nicht vorkommen (siehe `BACK_CAPACITY`). Freigeben im Audio Thread waere
            // eine Allokation, also lieber verlieren.
            std::mem::forget(fx);
        }
    }

    /// Holt den naechsten Plan aus dem Ring.
    pub(crate) fn take_plan(&mut self) -> Option<Box<Plan>> {
        self.plans.pop().ok()
    }

    /// Schickt einen nicht mehr gebrauchten Plan zur Freigabe an die Sendeseite.
    pub(crate) fn give_back_plan(&mut self, plan: Box<Plan>) {
        if let Err(rtrb::PushError::Full(plan)) = self.plan_back.push(plan) {
            // Kann nicht vorkommen (siehe `PLAN_BACK_CAPACITY`). Freigeben im Audio Thread ist
            // verboten, also lieber verlieren.
            std::mem::forget(plan);
        }
    }
}

/// Legt die Befehlswarteschlange an, ausserhalb des Audio Threads (die Ringe werden hier
/// allokiert). `sample_rate` ist die der Engine, mit ihr baut der Sender die Effekte.
pub fn command_queue(sample_rate: f32) -> (CommandSender, CommandReceiver) {
    let sample_rate = valid_rate(sample_rate);
    let (cmds_tx, cmds_rx) = RingBuffer::new(COMMAND_CAPACITY);
    let (fx_tx, fx_rx) = RingBuffer::new(FX_CAPACITY);
    let (back_tx, back_rx) = RingBuffer::new(BACK_CAPACITY);
    let (plans_tx, plans_rx) = RingBuffer::new(PLAN_CAPACITY);
    let (plan_back_tx, plan_back_rx) = RingBuffer::new(PLAN_BACK_CAPACITY);
    (
        CommandSender {
            cmds: cmds_tx,
            fx: fx_tx,
            back: back_rx,
            plans: plans_tx,
            plan_back: plan_back_rx,
            sample_rate,
        },
        CommandReceiver {
            cmds: cmds_rx,
            fx: fx_rx,
            back: back_tx,
            plans: plans_rx,
            plan_back: plan_back_tx,
        },
    )
}

/// Eine unbrauchbare Abtastrate wuerde die Steplaenge zu 0 oder NaN machen.
fn valid_rate(sample_rate: f32) -> f32 {
    if sample_rate.is_finite() && sample_rate > 0.0 {
        sample_rate
    } else {
        48_000.0
    }
}

/// Eine Spur, ein Sample, 16 Steps, Lautstaerke und Panorama.
pub struct Track {
    pub name: String,
    sample: Arc<[f32]>,
    pub steps: [bool; STEPS],
    pub gain: f32,
    pub pan: f32,
    pub mute: bool,
}

impl Track {
    pub fn new(name: &str, sample: Vec<f32>, steps: [bool; STEPS]) -> Self {
        Self {
            name: name.to_string(),
            sample: sample.into(),
            steps,
            gain: 0.8,
            pan: 0.0,
            mute: false,
        }
    }

    /// Baut den Sampler dieser Spur, ausserhalb des Audio Threads (hier wird allokiert).
    fn build_sampler(&self, sample_rate: f32) -> Sampler<MAX_VOICES> {
        let mut sampler = Sampler::new(sample_rate);
        sampler.set_params(&SamplerParams {
            root_note: STEP_NOTE,
            mode: SamplerMode::OneShot,
            // Volle Stimme ohne Anschlagdynamik, Huellkurve ohne eigene Form:
            // der Klang bleibt der des Samples.
            velocity_amount: 0.0,
            gain: 1.0,
            amp_env: AdsrParams {
                attack: 0.0,
                decay: 0.0,
                sustain: 1.0,
                release: 0.0,
            },
            ..SamplerParams::default()
        });
        // Das Sample wurde mit der Rate der Engine gerechnet, das Verhaeltnis ist 1.
        // Vorher war kein Sample gesetzt, es gibt nichts freizugeben.
        let _ = sampler.set_sample(Some(SampleData::mono(
            Arc::clone(&self.sample),
            sample_rate,
        )));
        sampler
    }
}

pub struct Engine {
    sample_rate: f32,
    bpm: f32,
    playing: bool,
    master: f32,
    swing: f32,
    tracks: Vec<Track>,
    /// Ob in einer Kette noch ein ersetzter Effekt ausblenden kann.
    leaving: bool,
    /// Ein Sampler je Spur, gleiche Reihenfolge wie `tracks`.
    samplers: Vec<Sampler<MAX_VOICES>>,
    step: usize,
    countdown: f64,
    rx: CommandReceiver,
    /// Faktor links und rechts je Spur aus Gain, Pan und Mute, als Rampe zum Ziel.
    faders: Vec<(Ramp, Ramp)>,
    /// Master Lautstaerke als Rampe zum Ziel `master`.
    master_ramp: Ramp,
    /// Ob schon ein Frame gerendert wurde. Bis dahin springen alle Rampen.
    started: bool,
    /// Insert Kette je Spur (vor Gain und Pan), gleiche Reihenfolge wie `tracks`.
    inserts: Vec<InsertChain>,
    /// Signal jeder Spur nach dem Sampler und vor den Inserts im aktuellen Stueck, der Schluessel
    /// fuer Sidechains. Im Konstruktor angelegt, je `LIMITER_BLOCK` Frames.
    key_l: Vec<Vec<f32>>,
    key_r: Vec<Vec<f32>>,
    /// Insert Kette des Masters, hinter der Master Lautstaerke und vor dem Begrenzer.
    master_inserts: InsertChain,
    playhead: Arc<AtomicUsize>,
    /// Songposition fuer die Oberflaeche.
    position: PositionWriter,
    /// Bisher gerenderte Frames, gezaehlt wie `MasterTap::next_frame`.
    frames_rendered: u64,
    /// Plan, Songposition in Samples, Schleife und Ueberblendung (ADR 0019).
    playback: Playback,
    /// Pegel je Spur (Post Fader), je Plan Spur (nach ihrem Fader) und Master (nach dem
    /// Begrenzer), im Konstruktor angelegt.
    meters: MeterWriter,
    /// Abgriff des Master Ausgangs (derselbe Punkt wie das Master Meter) fuer die Lautheit.
    tap: TapWriter,
    /// Leseseite des Abgriffs, bis `take_master_tap` sie abholt.
    master_tap: Option<MasterTap>,
    /// Die Analyse Sonde fuer das Effektfenster (ADR 0050).
    probe: ProbeControl,
    /// Leseseite der Sonde, bis `take_analysis_tap` sie abholt.
    analysis_tap: Option<AnalysisTap>,
    /// Absenkung der Dynamik Effekte je Platz (ADR 0067).
    reductions: ReductionReader,
    /// Eingang des Monitorings, bis `take_monitor` ihn abholt (ADR 0027).
    monitor_handles: Option<(MonitorInput, MonitorControl)>,
    /// Leseseite des Monitorings.
    monitor: MonitorReader,
    /// Schreibseite des Live Noten Rings, bis `take_live_notes` sie abholt (ADR 0045).
    live_input: Option<LiveNoteInput>,
    /// Leseseite des Live Noten Rings.
    live: LiveNoteReader,
    /// Die Live Ereignisse des laufenden Stuecks, im Konstruktor angelegt.
    live_events: Vec<LiveNote>,
    /// Zweite Leseseite mit denselben Frames (Mitschnitt), bis `take_capture_tap` sie abholt.
    capture_tap: Option<MasterTap>,
    limiter: Limiter,
    // Getrennte Kanaele fuer den Begrenzer, im Konstruktor angelegt.
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    // Klicks des Metronoms, hinter dem Master Abgriff auf den Ausgang gelegt.
    click_l: Vec<f32>,
    click_r: Vec<f32>,
    // Verzoegerung der Klicks um die Latenz des Ausgangs, damit sie genau mit der Musik
    // zusammenfallen (Leitung, im Konstruktor angelegt).
    click_line: Line,
    click_tap: Tap,
    click_delay_max: usize,
    // Ob schon ein Stueck Klicks lief, davor springt die Verzoegerung ohne Ueberblendung.
    clicks_started: bool,
    // Laenge der Ueberblendung einer geaenderten Verzoegerung in Frames.
    delay_fade: u32,
    // Latenz des Ausgangs in Frames (Begrenzer, Latenzausgleich, Master Inserts) und wie andere
    // Threads sie lesen.
    latency: usize,
    latency_out: LatencyReader,
    // Zwischenpuffer fuer den Ausgang eines Samplers, ebenfalls im Konstruktor angelegt.
    scratch_l: Vec<f32>,
    scratch_r: Vec<f32>,
    // Eingang des Monitorings fuer ein Stueck, ebenfalls im Konstruktor angelegt.
    mon_l: Vec<f32>,
    mon_r: Vec<f32>,
}

impl Engine {
    pub fn new(sample_rate: f32, rx: CommandReceiver, tracks: Vec<Track>) -> Self {
        let sample_rate = valid_rate(sample_rate);
        let n_tracks = tracks.len();
        let ramp = ramp_len(PARAM_RAMP_MS / 1000.0, sample_rate);
        let faders = tracks
            .iter()
            .map(|t| {
                let (l, r) = fader_target(t);
                (Ramp::new(l, ramp), Ramp::new(r, ramp))
            })
            .collect();
        let master = 0.8;
        let mut inserts: Vec<InsertChain> = tracks
            .iter()
            .map(|_| InsertChain::new(sample_rate))
            .collect();
        let samplers = tracks
            .iter()
            .map(|t| t.build_sampler(sample_rate))
            .collect();
        // Der Begrenzer legt seine Puffer jetzt an, `render` allokiert nicht.
        let mut limiter = Limiter::new(sample_rate, sample_rate, LIMITER_LOOKAHEAD_MS);
        limiter.set_ceiling_db(LIMITER_CEILING_DB);
        let latency = limiter.latency_samples();
        let latency_out = LatencyReader::default();
        latency_out.publish(latency, false);
        let (mon_in, mon_ctl, mon_reader) = monitor_pair();
        let (live_in, live_reader) = live_pair();
        let (tap, reader, capture) = master_tap_pair(sample_rate, TAP_FRAMES);
        let (probe, analysis_tap) = probe_pair(sample_rate, ANALYSIS_FRAMES);
        let reductions = reduction_bank(n_tracks);
        for (i, chain) in inserts.iter_mut().enumerate() {
            chain.report_reduction(reductions.writer(InsertTarget::Track(i)));
        }
        let mut master_inserts = InsertChain::new(sample_rate);
        master_inserts.report_reduction(reductions.writer(InsertTarget::Master));
        let mut playback = Playback::new(sample_rate);
        for c in 0..PLAN_MIX_TRACKS {
            if let Some(chain) = playback.chain_mut(c) {
                chain.report_reduction(reductions.writer(InsertTarget::Plan(c)));
            }
        }
        Self {
            sample_rate,
            bpm: 120.0,
            playing: false,
            master,
            swing: 0.0,
            tracks,
            samplers,
            step: 0,
            countdown: 0.0,
            rx,
            faders,
            master_ramp: Ramp::new(master, ramp),
            started: false,
            leaving: false,
            inserts,
            key_l: vec![vec![0.0; LIMITER_BLOCK]; n_tracks],
            key_r: vec![vec![0.0; LIMITER_BLOCK]; n_tracks],
            master_inserts,
            playhead: Arc::new(AtomicUsize::new(0)),
            position: PositionWriter::new(latency as u64),
            frames_rendered: 0,
            playback,
            meters: MeterWriter::with_plan_tracks(n_tracks, PLAN_MIX_TRACKS, sample_rate),
            tap,
            master_tap: Some(reader),
            probe,
            analysis_tap: Some(analysis_tap),
            reductions,
            monitor_handles: Some((mon_in, mon_ctl)),
            monitor: mon_reader,
            live_input: Some(live_in),
            live: live_reader,
            live_events: vec![LiveNote::default(); LIVE_BLOCK_EVENTS],
            capture_tap: Some(capture),
            limiter,
            buf_l: vec![0.0; LIMITER_BLOCK],
            buf_r: vec![0.0; LIMITER_BLOCK],
            click_l: vec![0.0; LIMITER_BLOCK],
            click_r: vec![0.0; LIMITER_BLOCK],
            // Laengster Weg durch die Plan Spuren, dahinter Master Kette und Begrenzer. Mehr
            // Latenz als das verzoegert die Klicks nicht weiter.
            click_line: Line::new(2 * MAX_COMPENSATION_FRAMES + latency, LIMITER_BLOCK),
            click_delay_max: 2 * MAX_COMPENSATION_FRAMES + latency,
            click_tap: Tap::default(),
            clicks_started: false,
            delay_fade: ramp,
            latency,
            latency_out,
            scratch_l: vec![0.0; LIMITER_BLOCK],
            scratch_r: vec![0.0; LIMITER_BLOCK],
            mon_l: vec![0.0; LIMITER_BLOCK],
            mon_r: vec![0.0; LIMITER_BLOCK],
        }
    }

    /// Songposition in Ticks mit der Kennung des Plans, lesbar aus jedem Thread.
    /// Wie `meters` vor dem Verschieben der Engine in den Audio Callback holen.
    pub fn position(&self) -> PositionReader {
        self.position.reader()
    }

    /// Zuletzt gespielter Step, fuer die Anzeige in der Oberflaeche.
    pub fn playhead(&self) -> Arc<AtomicUsize> {
        Arc::clone(&self.playhead)
    }

    /// Pegel aller Spuren, der Plan Spuren und des Masters, lesbar aus jedem Thread (siehe `meter`).
    ///
    /// Die Bank entsteht im Konstruktor, der Leser ist nur ein weiterer `Arc` darauf. Wer die
    /// Engine in den Audio Callback verschiebt, holt sich den Leser vorher, wie `playhead`.
    pub fn meters(&self) -> MeterReader {
        self.meters.reader()
    }

    /// Absenkung der Dynamik Effekte je Insert Platz, lesbar aus jedem Thread (ADR 0067). Wie
    /// `meters` vor dem Verschieben der Engine in den Audio Callback holen.
    pub fn reductions(&self) -> ReductionReader {
        self.reductions.clone()
    }

    /// Schreibseite und Schalter des Eingangs Monitorings (siehe `monitor`), genau einmal. Wie
    /// `meters` vor dem Verschieben der Engine in den Audio Callback holen.
    pub fn take_monitor(&mut self) -> Option<(MonitorInput, MonitorControl)> {
        self.monitor_handles.take()
    }

    /// Schreibseite des Live Noten Rings (siehe `live`), genau einmal. Wie `meters` vor dem
    /// Verschieben der Engine in den Audio Callback holen.
    pub fn take_live_notes(&mut self) -> Option<LiveNoteInput> {
        self.live_input.take()
    }

    /// Abgriff des Master Ausgangs fuer die Lautheitsmessung (siehe `tap`), genau einmal.
    ///
    /// Der Ring entsteht im Konstruktor. Wie `meters` vor dem Verschieben der Engine in den
    /// Audio Callback holen. Der zweite Aufruf liefert `None`.
    pub fn take_master_tap(&mut self) -> Option<MasterTap> {
        self.master_tap.take()
    }

    /// Abgriff fuer die Spektrum Anzeige eines Insert Platzes (ADR 0050), genau einmal. Er
    /// schreibt nur, solange ein Platz angefordert ist ([`AnalysisTap::set_request`]).
    pub fn take_analysis_tap(&mut self) -> Option<AnalysisTap> {
        self.analysis_tap.take()
    }

    /// Setzt die Analyse Sonde dorthin, wo die Oberflaeche sie angefordert hat. Ein Atomic Load,
    /// bei einem Wechsel nur Zeigertausch.
    fn update_probe(&mut self) {
        let Some((old, want)) = self.probe.changed() else {
            return;
        };
        if let Some((target, _)) = old {
            let taken = self.chain_mut(target).and_then(InsertChain::detach_probe);
            self.probe.park(taken);
        }
        if let Some((target, slot)) = ProbeControl::target_of(want)
            && let Some(probe) = self.probe.take(slot)
        {
            let back = match self.chain_mut(target) {
                Some(chain) => chain.attach_probe(probe),
                None => Some(probe),
            };
            self.probe.park(back);
        }
    }

    /// Zweiter Abgriff mit denselben Frames wie `take_master_tap`, eigener Ring und eigener
    /// Ueberlauf, fuer den Mitschnitt der letzten Minuten. Genau einmal, wie `take_master_tap`.
    /// Wer ihn nicht holt, kostet nichts: der Ring laeuft voll und zaehlt nur noch.
    pub fn take_capture_tap(&mut self) -> Option<MasterTap> {
        self.capture_tap.take()
    }

    /// Latenz des Ausgangs in Frames: Master Begrenzer, dazu der laengste Weg durch die Inserts
    /// der Plan Spuren und die Master Inserts (ADR 0055).
    ///
    /// Der ganze Ausgang ist um diese Zahl verspaetet, ein Step klingt also so viele Frames nach
    /// dem Wechsel des Playheads. Ohne latente Effekte ist es nur der Begrenzer, bei 44.1 kHz
    /// und 2 ms sind das 88 Frames. Der Wert gilt nach dem letzten [`Engine::render`] oder
    /// [`Engine::prepare`], Befehle und Plaene davor zaehlen erst dann.
    pub fn latency_samples(&self) -> usize {
        self.latency
    }

    /// [`Engine::latency_samples`] fuer andere Threads. Wie `meters` vor dem Verschieben der
    /// Engine in den Audio Callback holen.
    pub fn latency_reader(&self) -> LatencyReader {
        self.latency_out.clone()
    }

    /// Uebernimmt wartende Plaene und Befehle, ohne Audio zu rechnen. Danach stimmt
    /// [`Engine::latency_samples`], das braucht ein Offline Render vor dem ersten Block.
    pub fn prepare(&mut self) {
        self.render(&mut []);
    }

    /// Rechnet die Latenz des Ausgangs nach Befehlen und Planwechsel neu.
    fn update_latency(&mut self) {
        let (tracks, saturated) = self.playback.update_latency();
        self.latency = self.limiter.latency_samples() + tracks + self.master_inserts.latency();
        self.latency_out.publish(self.latency, saturated);
    }

    /// Schaltet wartende Latenzen um, wo gerade nichts davon zu hoeren ist, und rechnet dann den
    /// Ausgleich neu.
    fn commit_switches(&mut self) {
        let mut done = self.playback.commit_switches() | self.master_inserts.commit_switch();
        for chain in &mut self.inserts {
            done |= chain.commit_switch();
        }
        if done {
            self.update_latency();
        }
    }

    /// Aktueller Swing, 0.0 bis 1.0.
    pub fn swing(&self) -> f32 {
        self.swing
    }

    /// Aktuelle Pegelabsenkung des Master Begrenzers in dB (positiv).
    pub fn limiter_reduction_db(&self) -> f32 {
        self.limiter.gain_reduction_db()
    }

    pub fn track_names(&self) -> Vec<String> {
        self.tracks.iter().map(|t| t.name.clone()).collect()
    }

    /// Kopie der Patterns, damit die Oberflaeche eine eigene Sicht darauf halten kann.
    pub fn pattern_snapshot(&self) -> Vec<[bool; STEPS]> {
        self.tracks.iter().map(|t| t.steps).collect()
    }

    /// Laenge eines 16tel Steps in Frames.
    fn step_frames(&self) -> f64 {
        60.0 / self.bpm as f64 / 4.0 * self.sample_rate as f64
    }

    /// Art des Insert Platzes, `None` bei leerem Platz oder unbekanntem Ziel.
    pub fn insert_kind(&self, target: InsertTarget, slot: usize) -> Option<InsertKind> {
        match target {
            InsertTarget::Track(i) => self.inserts.get(i),
            InsertTarget::Plan(c) => self.playback.chain(c),
            InsertTarget::Master => Some(&self.master_inserts),
        }
        .and_then(|c| c.kind(slot))
    }

    /// Ob die Insert Kette gerade rechnet: ein Effekt arbeitet (nicht fertig im Bypass) und, bei
    /// einer Plan Kette, ihre Fahne ist nicht verklungen (siehe `plan_mix`). Fuer Tests und
    /// Diagnose. `false` bei unbekanntem Ziel.
    pub fn insert_running(&self, target: InsertTarget) -> bool {
        match target {
            InsertTarget::Track(i) => self.inserts.get(i).is_some_and(|c| !c.is_idle()),
            InsertTarget::Plan(c) => self.playback.chain_running(c),
            InsertTarget::Master => !self.master_inserts.is_idle(),
        }
    }

    /// Schluesselquelle des Insert Platzes, `None` ohne Quelle oder bei unbekanntem Ziel.
    pub fn insert_sidechain(&self, target: InsertTarget, slot: usize) -> Option<usize> {
        match target {
            InsertTarget::Track(i) => self.inserts.get(i),
            InsertTarget::Plan(c) => self.playback.chain(c),
            InsertTarget::Master => Some(&self.master_inserts),
        }
        .and_then(|c| c.sidechain(slot))
    }

    /// Schickt Effekte zurueck, die fertig ausgeblendet sind.
    fn collect_left(&mut self) {
        if !std::mem::take(&mut self.leaving) {
            return;
        }
        let master = std::iter::once(&mut self.master_inserts);
        let chains = self.inserts.iter_mut().chain(master);
        for chain in chains.chain(self.playback.chains_mut()) {
            while let Some(old) = chain.take_left() {
                self.rx.give_back(old);
            }
            chain.mark_leaving();
            self.leaving |= chain.is_leaving();
        }
    }

    /// Insert Kette einer Spur oder des Masters, `None` bei unbekannter Spur.
    fn chain_mut(&mut self, target: InsertTarget) -> Option<&mut InsertChain> {
        match target {
            InsertTarget::Track(i) => self.inserts.get_mut(i),
            InsertTarget::Plan(c) => self.playback.chain_mut(c),
            InsertTarget::Master => {
                // Ein Befehl an die Master Kette kann Werte der Lanes ersetzt haben.
                self.playback.invalidate_lanes();
                Some(&mut self.master_inserts)
            }
        }
    }

    fn drain_commands(&mut self) {
        // Hoechstens eine Ringlaenge je Block, damit ein schneller Sender den Block nicht dehnt.
        for _ in 0..COMMAND_CAPACITY {
            let Some(cmd) = self.rx.try_recv() else {
                break;
            };
            match cmd {
                Command::Play | Command::PlayWithoutCountIn => {
                    let count_in = matches!(cmd, Command::Play);
                    self.playback.play(self.playing, count_in, &mut self.rx);
                    if !self.playing {
                        self.playing = true;
                        self.step = 0;
                        self.countdown = 0.0;
                    }
                }
                Command::Stop => {
                    self.playback.stop(self.playing, &mut self.rx);
                    self.playing = false;
                    // Wartende Anschlaege (etwa vom Swing verzoegert) fallen weg, klingende
                    // Stimmen blenden kurz aus, statt abzureissen oder weiterzuspielen.
                    for sampler in &mut self.samplers {
                        sampler.stop_all();
                    }
                }
                Command::SetBpm(b) if b.is_finite() => self.bpm = b.clamp(20.0, 400.0),
                Command::ToggleStep { track, step } => {
                    if let Some(s) = self
                        .tracks
                        .get_mut(track)
                        .and_then(|t| t.steps.get_mut(step))
                    {
                        *s = !*s;
                    }
                }
                Command::SetStep { track, step, on } => {
                    if let Some(s) = self
                        .tracks
                        .get_mut(track)
                        .and_then(|t| t.steps.get_mut(step))
                    {
                        *s = on;
                    }
                }
                Command::SetGain { track, gain } if gain.is_finite() => {
                    if let Some(t) = self.tracks.get_mut(track) {
                        t.gain = gain.clamp(0.0, 2.0);
                    }
                }
                Command::SetPan { track, pan } if pan.is_finite() => {
                    if let Some(t) = self.tracks.get_mut(track) {
                        t.pan = pan.clamp(-1.0, 1.0);
                    }
                }
                Command::SetMute { track, mute } => {
                    if let Some(t) = self.tracks.get_mut(track) {
                        t.mute = mute;
                    }
                }
                Command::SetMaster(m) if m.is_finite() => self.master = m.clamp(0.0, 1.5),
                // NaN und inf bei Tempo, Gain, Pan und Master: ignorieren, der alte Wert bleibt.
                Command::SetBpm(_)
                | Command::SetGain { .. }
                | Command::SetPan { .. }
                | Command::SetMaster(_) => {}
                Command::SetSwing(w) if w.is_finite() => self.swing = w.clamp(0.0, 1.0),
                // NaN und inf beim Swing: ignorieren, der alte Wert bleibt.
                Command::SetSwing(_) => {}
                Command::SetInsertKind { target, slot, kind } => {
                    // Jeder Befehl mit Art hat genau eine Instanz im zweiten Ring, auch bei
                    // unbekanntem Ziel, sonst kaemen die Ringe aus dem Takt.
                    let new = kind.and_then(|_| self.rx.take_fx());
                    let old = match (self.chain_mut(target), new) {
                        (Some(chain), Some(fx)) => chain.install(slot, fx),
                        (Some(chain), None) if kind.is_none() => chain.clear(slot),
                        (None, Some(fx)) => Some(fx),
                        _ => None,
                    };
                    self.leaving = true;
                    if let Some(old) = old {
                        self.rx.give_back(old);
                    }
                }
                Command::SetInsertBypass {
                    target,
                    slot,
                    bypass,
                } => {
                    if let Some(chain) = self.chain_mut(target) {
                        chain.set_bypass(slot, bypass);
                    }
                }
                Command::SetInsertSidechain {
                    target,
                    slot,
                    source,
                } => {
                    // Eine unbekannte Quellspur wird ignoriert, `None` loest die Quelle immer. Plan
                    // Ketten haben keine Schluessel, sie nehmen nur `None`.
                    let known = source.is_none_or(|src| {
                        src < self.tracks.len() && !matches!(target, InsertTarget::Plan(_))
                    });
                    if let Some(chain) = self.chain_mut(target).filter(|_| known) {
                        chain.set_sidechain(slot, source);
                    }
                }
                Command::SetInsertParam {
                    target,
                    slot,
                    param,
                    value,
                } => {
                    // Unbekannter Parameter, Platz oder nicht endlicher Wert: ignoriert.
                    if let Some(chain) = self.chain_mut(target) {
                        chain.set_param(slot, param, value);
                    }
                    // Der Live Wert gilt fuer das Rueckgleiten eines Lane Overrides.
                    match target {
                        InsertTarget::Plan(c) => {
                            self.playback.note_insert_value(Some(c), slot, param, value);
                        }
                        InsertTarget::Master => {
                            self.playback.note_insert_value(None, slot, param, value);
                        }
                        InsertTarget::Track(_) => {}
                    }
                }
                Command::Seek { tick } => self.playback.seek(tick, self.playing, &mut self.rx),
                Command::SetLoop { on } => self.playback.set_loop(on),
                Command::SetPlanTrack { track, value } => self.playback.set_track(track, value),
                Command::SetLaneOverride { lane, on } => self.playback.set_lane_override(lane, on),
                Command::SetMasterLive(g) => self.playback.set_master_live(g),
            }
        }
    }

    /// Verzoegerung eines Steps in Frames durch den Swing. Nur ungerade 16tel rutschen nach
    /// hinten, voller Swing (1.0) bis zur Triole: ein Drittel eines 16tels, das Paar teilt
    /// sich dann 2:1 (66,7 %). Die gerade Lage ist 0.0 (50 %). Tempo, Step Zaehler und
    /// Playhead bleiben im geraden Raster, nur der Anschlag im Sampler wird verschoben.
    fn swing_delay(&self, step: usize) -> usize {
        if step % 2 == 1 && self.swing > 0.0 {
            (f64::from(self.swing) * self.step_frames() / 3.0).round() as usize
        } else {
            0
        }
    }

    /// Schlaegt alle Spuren an, deren Step aktiv ist. `offset` ist der Frame im aktuellen
    /// Stueck, auf dem der Step beginnt, der Sampler startet die Stimme genau dort. Mit Swing
    /// liegt der Versatz dahinter, auch ueber das Stueck hinaus, der Sampler hebt Ereignisse
    /// auf, bis ihr Frame kommt.
    fn fire_step(&mut self, offset: usize) {
        let offset = offset + self.swing_delay(self.step);
        for (t, sampler) in self.tracks.iter().zip(self.samplers.iter_mut()) {
            if !t.mute && t.steps.get(self.step).copied().unwrap_or(false) {
                sampler.note_on(STEP_NOTE, 1.0, offset);
            }
        }
        self.playhead.store(self.step, Ordering::Relaxed);
        self.step = (self.step + 1) % STEPS;
    }

    /// Fuellt `out` mit Stereo Frames (links, rechts, links, rechts ...).
    pub fn render(&mut self, out: &mut [f32]) {
        // Erst der neue Plan, damit ein Seek im selben Block schon dessen Tempo Tabelle nutzt.
        if self.playback.take_plans(&mut self.rx, self.playing) {
            // Ab jetzt schweigt das Testmuster, klingende Stimmen blenden kurz aus.
            for sampler in &mut self.samplers {
                sampler.stop_all();
            }
        }
        self.drain_commands();
        self.update_probe();
        self.update_latency();

        // Ziele einmal pro Block, die Rampen laufen je Sample darauf zu. Ein Ziel, das sich nicht
        // geaendert hat, laesst eine laufende Rampe weiterlaufen.
        for ((l, r), t) in self.faders.iter_mut().zip(self.tracks.iter()) {
            let (gl, gr) = fader_target(t);
            l.set_target(gl);
            r.set_target(gr);
        }
        self.master_ramp.set_target(self.master);
        if !self.started {
            for (l, r) in &mut self.faders {
                l.snap();
                r.snap();
            }
            self.master_ramp.snap();
        }

        let (frames, rest) = out.as_chunks_mut::<2>();
        if !frames.is_empty() {
            self.started = true;
        }
        // Ein loses Sample ohne Frame bekommt Stille statt alter Pufferwerte.
        rest.fill(0.0);
        // Puffer voruebergehend aus self nehmen, damit `fire_step` und die Sampler frei bleiben.
        // `take` ersetzt durch einen leeren Vec, das allokiert nicht.
        let mut buf_l = std::mem::take(&mut self.buf_l);
        let mut buf_r = std::mem::take(&mut self.buf_r);
        let mut click_l = std::mem::take(&mut self.click_l);
        let mut click_r = std::mem::take(&mut self.click_r);
        let mut scratch_l = std::mem::take(&mut self.scratch_l);
        let mut scratch_r = std::mem::take(&mut self.scratch_r);
        for chunk in frames.chunks_mut(LIMITER_BLOCK) {
            self.commit_switches();
            let n = chunk.len();
            let (Some(bl), Some(br)) = (buf_l.get_mut(..n), buf_r.get_mut(..n)) else {
                break; // kann nicht vorkommen, n ist hoechstens LIMITER_BLOCK
            };
            let (Some(sl), Some(sr)) = (scratch_l.get_mut(..n), scratch_r.get_mut(..n)) else {
                break; // wie oben
            };
            let (Some(cl), Some(cr)) = (click_l.get_mut(..n), click_r.get_mut(..n)) else {
                break; // wie oben
            };
            cl.fill(0.0);
            cr.fill(0.0);
            // Live Noten dieses Stuecks, der Ring leert sich auch ohne Plan.
            let live_count = self.live.drain(&mut self.live_events);

            // Steps im Stueck suchen. Der Zaehler laeuft wie zuvor je Frame, nur die Stimme
            // startet jetzt ueber den Versatz im Sampler statt ueber den Aufruf im Frame.
            // Hat der Plan Bereiche oder Noten, schweigt das Testmuster (ADR 0019), ebenso im
            // Vorzaehler: es beginnt mit dem Song.
            if self.playing && !self.playback.has_content() {
                for offset in self.playback.count_in_frames_left(n)..n {
                    if self.countdown <= 0.0 {
                        self.fire_step(offset);
                        self.countdown += self.step_frames();
                    }
                    self.countdown -= 1.0;
                }
            }

            // Erst alle Sampler in die Schluesselpuffer: so liegt der Schluessel jeder Spur vor,
            // bevor irgendeine Kette laeuft, egal in welcher Reihenfolge die Spuren stehen.
            for ((sampler, kl), kr) in self
                .samplers
                .iter_mut()
                .zip(self.key_l.iter_mut())
                .zip(self.key_r.iter_mut())
            {
                if let (Some(kl), Some(kr)) = (kl.get_mut(..n), kr.get_mut(..n)) {
                    sampler.render(kl, kr);
                }
            }
            bl.fill(0.0);
            br.fill(0.0);
            for (t, (((chain, (fl, fr)), kl), kr)) in self
                .inserts
                .iter_mut()
                .zip(self.faders.iter_mut())
                .zip(self.key_l.iter())
                .zip(self.key_r.iter())
                .enumerate()
            {
                let (Some(kl), Some(kr)) = (kl.get(..n), kr.get(..n)) else {
                    break; // kann nicht vorkommen, n ist hoechstens LIMITER_BLOCK
                };
                sl.copy_from_slice(kl);
                sr.copy_from_slice(kr);
                // Pre Fader: die Inserts sehen das Signal vor Gain, Pan und Mute.
                chain.process_keyed(sl, sr, &self.key_l, &self.key_r);
                // Das Meter der Spur misst nach Gain, Pan und Mute (Post Fader).
                let mut stats = ChunkStats::default();
                for (((dl, dr), &l), &r) in bl
                    .iter_mut()
                    .zip(br.iter_mut())
                    .zip(sl.iter())
                    .zip(sr.iter())
                {
                    // Eine stehende Rampe liefert genau ihr Ziel, das Ergebnis bleibt bitgleich.
                    let (l, r) = (l * fl.tick(), r * fr.tick());
                    *dl += l;
                    *dr += r;
                    stats.add(l, r);
                }
                self.meters.commit(t, &stats, n);
            }
            // Bereiche des Plans in den Master Bus, vor Master Lautstaerke, Inserts und Begrenzer.
            // Der Eingang des Monitorings fuer dieses Stueck, leert den Ring auch ohne Plan.
            let (ml, mr) = (
                self.mon_l.get_mut(..n).unwrap_or_default(),
                self.mon_r.get_mut(..n).unwrap_or_default(),
            );
            let mask = self.monitor.pull(ml, mr);
            let monitor = MonitorBlock {
                live: self.live_events.get(..live_count).unwrap_or_default(),
                mask,
                l: ml,
                r: mr,
                heard: self.latency,
            };
            self.playback.render(
                self.playing,
                bl,
                br,
                monitor,
                (&mut *cl, &mut *cr),
                &mut self.master_inserts,
                &mut self.rx,
            );
            // Die Plan Spuren messen nach ihrem Fader, je Stueck wie die Spuren.
            self.playback.commit_meters(&mut self.meters, n);
            // NaN oder inf aus einem Sample soll den Begrenzer gar nicht erst erreichen.
            // Eine Master Lane (ADR 0040) multipliziert die feste Master Stufe: der Faktor laeuft
            // linear vom Stand der Stufe zu `master * Lane` am Ende des Stuecks, danach steht die
            // Stufe dort. Ohne Lane (oder bei Override) gilt die Rampe zu `self.master`.
            let lane = self.playback.master_lane().map(|m| self.master * m);
            let start = self.master_ramp.get();
            let inv = 1.0 / n.max(1) as f32;
            for (k, (dl, dr)) in bl.iter_mut().zip(br.iter_mut()).enumerate() {
                let master = match lane {
                    Some(end) => start + (end - start) * (k as f32 * inv),
                    None => self.master_ramp.tick(),
                };
                *dl = sanitize(*dl * master);
                *dr = sanitize(*dr * master);
            }
            if let Some(end) = lane {
                self.master_ramp.set_target(end);
                self.master_ramp.snap();
            }
            // Master Inserts hinter der Master Lautstaerke, vor dem Begrenzer.
            let keys = (&self.key_l[..], &self.key_r[..]);
            self.master_inserts
                .process_guided(bl, br, keys, self.playback.guides(n));
            self.limiter.process(bl, br);
            // Letzte Absicherung: nichts Nicht Endliches erreicht das Geraet.
            for ((frame, &l), &r) in chunk.iter_mut().zip(bl.iter()).zip(br.iter()) {
                *frame = [sanitize(l), sanitize(r)];
            }
            // Dieselben Frames gehen in den Abgriff fuer LUFS und True Peak, noch ohne die Klicks
            // des Metronoms: sie sind nur zum Hoeren da und zaehlen nicht in die Lautheit.
            self.tap.write(chunk);
            // Klicks hinter Master Kette und Abgriff, auf Vollaussteuerung begrenzt. Ein Sample
            // ohne Klick bleibt bitgleich. Das Meter des Masters misst genau diesen Ausgang.
            // Die Leitung verzoegert sie um die Latenz des Ausgangs, wie die Musik.
            self.click_line.write(cl, cr);
            let delay = self.latency.min(self.click_delay_max);
            if std::mem::replace(&mut self.clicks_started, true) {
                let wait = delay.saturating_sub(self.click_tap.current());
                self.click_tap
                    .retarget(delay, self.click_line.filled(), wait);
            } else {
                self.click_tap.snap(delay);
            }
            self.click_tap
                .read(&self.click_line, n, self.delay_fade, |k, l, r| {
                    if let (Some(kl), Some(kr)) = (cl.get_mut(k), cr.get_mut(k)) {
                        *kl = l;
                        *kr = r;
                    }
                });
            let mut stats = ChunkStats::default();
            for ((frame, &kl), &kr) in chunk.iter_mut().zip(cl.iter()).zip(cr.iter()) {
                if kl != 0.0 {
                    frame[0] = sanitize(frame[0] + kl).clamp(-1.0, 1.0);
                }
                if kr != 0.0 {
                    frame[1] = sanitize(frame[1] + kr).clamp(-1.0, 1.0);
                }
                stats.add(frame[0], frame[1]);
            }
            let master = self.meters.master();
            self.meters.commit(master, &stats, n);
        }
        self.buf_l = buf_l;
        self.buf_r = buf_r;
        self.click_l = click_l;
        self.click_r = click_r;
        self.scratch_l = scratch_l;
        self.scratch_r = scratch_r;
        self.collect_left();
        self.frames_rendered += frames.len() as u64;
        let sounds_at = self.frames_rendered + self.latency as u64;
        let run = self.playback.run(self.frames_rendered);
        self.position
            .write(self.playback.position(), sounds_at, run);
        self.reductions.finish_block(self.playing);
    }
}

/// Faktor links und rechts einer Spur: Pan Gesetz mit gleicher Leistung mal Gain, 0 bei Mute.
/// Mute laeuft damit ueber dieselbe Rampe und blendet aus statt abzureissen.
fn fader_target(t: &Track) -> (f32, f32) {
    let angle = (t.pan + 1.0) * FRAC_PI_4;
    let amp = if t.mute { 0.0 } else { t.gain };
    (angle.cos() * amp, angle.sin() * amp)
}

fn pattern(on: &[usize]) -> [bool; STEPS] {
    let mut p = [false; STEPS];
    for &i in on {
        p[i] = true;
    }
    p
}

/// Ein kleiner Demo Beat mit Kick, Snare und Hi Hat.
pub fn demo_engine(sample_rate: f32) -> (Engine, CommandSender) {
    let (tx, rx) = command_queue(sample_rate);
    let tracks = vec![
        Track::new("kick", samples::kick(sample_rate), pattern(&[0, 4, 8, 12])),
        Track::new("snare", samples::snare(sample_rate), pattern(&[4, 12])),
        Track::new(
            "hat",
            samples::hat(sample_rate),
            pattern(&[0, 2, 4, 6, 8, 10, 12, 14]),
        ),
    ];
    (Engine::new(sample_rate, rx, tracks), tx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::insert::INSERT_SLOTS;
    use crate::meter::MeterReading;

    const SR: f32 = 44100.0;

    #[test]
    fn silent_when_stopped() {
        let (mut e, _tx) = demo_engine(SR);
        let mut buf = vec![0.0f32; 2048];
        e.render(&mut buf);
        assert!(buf.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn first_step_fires_immediately() {
        let (mut e, mut tx) = demo_engine(SR);
        tx.send(Command::Play).unwrap();
        // Der Begrenzer verspaetet den Ausgang um seine Latenz, davor ist es still.
        let latency = e.latency_samples();
        let mut buf = vec![0.0f32; 2 * (latency + 64)];
        e.render(&mut buf);
        assert!(buf[..2 * latency].iter().all(|&s| s == 0.0));
        assert!(
            buf[2 * latency..].iter().any(|s| s.abs() > 0.1),
            "Kick auf Step 0 muss nach der Latenz klingen"
        );
    }

    #[test]
    fn step_timing_at_120_bpm() {
        // Ein 16tel bei 120 BPM sind 5512.5 Frames.
        let (mut e, mut tx) = demo_engine(SR);
        let head = e.playhead();
        tx.send(Command::Play).unwrap();
        let mut buf = vec![0.0f32; 2 * 5000];
        e.render(&mut buf);
        assert_eq!(head.load(Ordering::Relaxed), 0);
        let mut buf = vec![0.0f32; 2 * 600];
        e.render(&mut buf);
        assert_eq!(head.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn output_is_finite_and_bounded() {
        let (mut e, mut tx) = demo_engine(SR);
        tx.send(Command::Play).unwrap();
        let mut buf = vec![0.0f32; 2 * 88200];
        for chunk in buf.chunks_mut(512) {
            e.render(chunk);
        }
        assert!(buf.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        assert!(buf.iter().any(|s| s.abs() > 0.2));
    }

    #[test]
    fn commands_change_state() {
        let (mut e, mut tx) = demo_engine(SR);
        tx.send(Command::ToggleStep { track: 0, step: 1 }).unwrap();
        tx.send(Command::SetMute {
            track: 2,
            mute: true,
        })
        .unwrap();
        tx.send(Command::SetBpm(9999.0)).unwrap();
        let mut buf = vec![0.0f32; 2];
        e.render(&mut buf);
        assert!(e.tracks[0].steps[1]);
        assert!(e.tracks[2].mute);
        assert_eq!(e.bpm, 400.0);
    }

    #[test]
    fn bad_indices_do_not_panic() {
        let (mut e, mut tx) = demo_engine(SR);
        tx.send(Command::ToggleStep {
            track: 99,
            step: 99,
        })
        .unwrap();
        tx.send(Command::SetGain {
            track: 99,
            gain: 1.0,
        })
        .unwrap();
        let mut buf = vec![0.0f32; 2];
        e.render(&mut buf);
    }

    fn one_track_engine(sample: Vec<f32>) -> (Engine, CommandSender) {
        let (tx, rx) = command_queue(SR);
        let track = Track::new("t", sample, pattern(&[0, 1, 2, 3]));
        (Engine::new(SR, rx, vec![track]), tx)
    }

    #[test]
    fn empty_sample_does_not_panic() {
        let (mut e, mut tx) = one_track_engine(Vec::new());
        tx.send(Command::Play).unwrap();
        let mut buf = vec![0.0f32; 2 * 4096];
        e.render(&mut buf);
        assert!(buf.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn non_finite_commands_are_ignored() {
        let (mut e, mut tx) = one_track_engine(vec![0.5; 64]);
        tx.send(Command::SetBpm(f32::NAN)).unwrap();
        tx.send(Command::SetGain {
            track: 0,
            gain: f32::NAN,
        })
        .unwrap();
        tx.send(Command::SetPan {
            track: 0,
            pan: f32::NAN,
        })
        .unwrap();
        tx.send(Command::SetMaster(f32::NAN)).unwrap();
        tx.send(Command::Play).unwrap();
        let mut buf = vec![0.0f32; 2 * 4096];
        e.render(&mut buf);
        assert_eq!(e.bpm, 120.0);
        assert_eq!(e.tracks[0].gain, 0.8);
        assert_eq!(e.tracks[0].pan, 0.0);
        assert_eq!(e.master, 0.8);
        // Das Tempo bleibt benutzbar: der naechste Step kommt.
        assert!(buf.iter().any(|&s| s.abs() > 0.1));
    }

    #[test]
    fn invalid_sample_rate_and_odd_buffers_do_not_panic() {
        for sr in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            let (mut tx, rx) = command_queue(SR);
            let track = Track::new("t", vec![0.5; 16], pattern(&[0]));
            let mut e = Engine::new(sr, rx, vec![track]);
            tx.send(Command::Play).unwrap();
            let mut buf = vec![1.0f32; 2 * 64 + 1];
            e.render(&mut buf);
            assert!(buf.iter().all(|s| s.is_finite()));
            // Ein loses letztes Sample ohne Frame bekommt Stille.
            assert_eq!(buf[buf.len() - 1], 0.0);
        }
        let (mut e, _tx) = demo_engine(SR);
        e.render(&mut []);
        e.render(&mut [1.0]);
    }

    /// Obergrenze des Master Begrenzers: -0.3 dBFS.
    const CEILING: f32 = 0.966_051;

    fn loud_engine() -> (Engine, CommandSender) {
        let (e, mut tx) = one_track_engine(vec![4.0; 20_000]);
        tx.send(Command::SetPan {
            track: 0,
            pan: -1.0,
        })
        .unwrap();
        tx.send(Command::SetGain {
            track: 0,
            gain: 2.0,
        })
        .unwrap();
        tx.send(Command::SetMaster(1.5)).unwrap();
        (e, tx)
    }

    #[test]
    fn nan_in_a_track_sample_never_reaches_the_output() {
        let mut sample = vec![0.3f32; 2000];
        sample[10] = f32::NAN;
        sample[20] = f32::INFINITY;
        sample[30] = f32::NEG_INFINITY;
        let (mut e, mut tx) = one_track_engine(sample);
        tx.send(Command::Play).unwrap();
        let mut buf = vec![0.0f32; 2 * 8192];
        for block in buf.chunks_mut(512) {
            e.render(block);
        }
        assert!(buf.iter().all(|s| s.is_finite()));
        assert!(buf.iter().any(|s| s.abs() > 0.1), "der Rest bleibt hoerbar");
    }

    #[test]
    fn loud_input_never_exceeds_the_ceiling() {
        let (mut e, mut tx) = loud_engine();
        tx.send(Command::Play).unwrap();
        let mut buf = vec![0.0f32; 2 * 36_000];
        // Blockgroessen, die nicht zur internen Stueckelung passen.
        for block in buf.chunks_mut(2 * 333) {
            e.render(block);
        }
        let peak = buf.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(peak <= CEILING + 1e-6, "{peak}");
        assert!(
            peak > 0.9,
            "laute Signale werden begrenzt, nicht leise: {peak}"
        );
    }

    #[test]
    fn quiet_input_passes_unchanged_after_the_latency() {
        let (mut e, mut tx) = one_track_engine(vec![0.1; 4000]);
        tx.send(Command::SetPan {
            track: 0,
            pan: -1.0,
        })
        .unwrap();
        tx.send(Command::SetGain {
            track: 0,
            gain: 1.0,
        })
        .unwrap();
        tx.send(Command::SetMaster(1.0)).unwrap();
        tx.send(Command::Play).unwrap();
        let latency = e.latency_samples();
        assert!(latency > 0 && latency <= (0.005 * SR) as usize, "{latency}");
        let mut buf = vec![0.0f32; 2 * 3000];
        for block in buf.chunks_mut(2 * 500) {
            e.render(block);
        }
        for (i, f) in buf.as_chunks::<2>().0.iter().enumerate() {
            if i < latency {
                assert_eq!(f[0], 0.0, "Frame {i} vor der Latenz");
            } else {
                assert!((f[0] - 0.1).abs() < 1e-3, "Frame {i}: {}", f[0]);
            }
            assert_eq!(f[1], 0.0);
        }
    }

    /// Eine Spur, nur links, Gain 1, Master 1: Ausgang entspricht dem Sample.
    fn plain_engine(sample: Vec<f32>, steps: &[usize]) -> (Engine, CommandSender) {
        let (tx, rx) = command_queue(SR);
        let track = Track::new("t", sample, pattern(steps));
        let mut e = Engine::new(SR, rx, vec![track]);
        let mut tx = tx;
        tx.send(Command::SetPan {
            track: 0,
            pan: -1.0,
        })
        .unwrap();
        tx.send(Command::SetGain {
            track: 0,
            gain: 1.0,
        })
        .unwrap();
        tx.send(Command::SetMaster(1.0)).unwrap();
        tx.send(Command::Play).unwrap();
        // Befehle uebernehmen, ohne dass schon ein Step Ton liefert.
        e.render(&mut []);
        (e, tx)
    }

    #[test]
    fn step_onset_is_frame_accurate_across_block_sizes() {
        // Bei 120 BPM feuert Step 1 auf Frame 5513 (Step 0 auf Frame 0, 5512.5 Frames je Step).
        // Das Sample ist kuerzer als ein Step, davor und danach ist es still.
        for block in [1usize, 64, 333, 512, 4096, 20_000] {
            let (mut e, _tx) = plain_engine(vec![0.25; 3000], &[0, 1]);
            let latency = e.latency_samples();
            let mut out = vec![0.0f32; 2 * 12_000];
            for b in out.chunks_mut(2 * block) {
                e.render(b);
            }
            let onsets: Vec<usize> = out
                .as_chunks::<2>()
                .0
                .iter()
                .enumerate()
                .filter(|&(i, f)| f[0].abs() > 0.01 && (i == 0 || out[2 * (i - 1)].abs() <= 0.01))
                .map(|(i, _)| i)
                .collect();
            assert_eq!(onsets.len(), 2, "Blockgroesse {block}: {onsets:?}");
            let second = onsets[1] - latency;
            assert!(
                (5513..=5514).contains(&second),
                "Blockgroesse {block}: zweiter Einsatz bei {second}"
            );
        }
    }

    #[test]
    fn overlapping_hits_on_one_track_do_not_stack() {
        // Das Sample ist laenger als ein Step. Ein erneuter Anschlag derselben Note ersetzt
        // die laufende Stimme: sie blendet in 4 ms aus, waehrend die neue sofort einsetzt.
        // Nur in diesem kurzen Fenster liegt der Pegel ueber dem einer Stimme.
        let (mut e, _tx) = plain_engine(vec![0.25; 20_000], &[0, 1, 2]);
        let mut out = vec![0.0f32; 2 * 20_000];
        for b in out.chunks_mut(2 * 512) {
            e.render(b);
        }
        let peak = out.chunks(2).fold(0.0f32, |m, f| m.max(f[0].abs()));
        assert!(peak < 0.3 * 2.0, "Anschlaege stapeln sich: {peak}");
        let above = out.chunks(2).filter(|f| f[0].abs() > 0.3).count();
        assert!(above < 2 * 176, "Ueberlagerung dauert zu lange: {above}");
        assert!(peak > 0.2, "Anschlag fehlt: {peak}");
    }

    /// Eine Spur bei 48 kHz, nur Steps 0 bis 3, Sample kuerzer als ein Step.
    fn swing_engine(swing: f32) -> (Engine, CommandSender) {
        let (mut tx, rx) = command_queue(SR);
        let track = Track::new("t", vec![0.25; 1000], pattern(&[0, 1, 2, 3]));
        let mut e = Engine::new(48_000.0, rx, vec![track]);
        tx.send(Command::SetPan {
            track: 0,
            pan: -1.0,
        })
        .unwrap();
        tx.send(Command::SetGain {
            track: 0,
            gain: 1.0,
        })
        .unwrap();
        tx.send(Command::SetMaster(1.0)).unwrap();
        tx.send(Command::SetSwing(swing)).unwrap();
        tx.send(Command::Play).unwrap();
        e.render(&mut []);
        (e, tx)
    }

    /// Einsatzframes (ohne Begrenzer Latenz) bei der Blockgroesse `block`.
    fn onsets_at(mut e: Engine, block: usize) -> Vec<usize> {
        let latency = e.latency_samples();
        let mut out = vec![0.0f32; 2 * 22_000];
        for b in out.chunks_mut(2 * block) {
            e.render(b);
        }
        (0..22_000)
            .filter(|&i| out[2 * i].abs() > 0.01 && (i == 0 || out[2 * (i - 1)].abs() <= 0.01))
            .map(|i| i - latency)
            .collect()
    }

    #[test]
    fn swing_delays_odd_steps_by_a_third_of_a_sixteenth() {
        // 120 BPM bei 48 kHz: ein 16tel hat 6000 Frames, volle Triole verschiebt um 2000.
        for block in [64usize, 333, 4096] {
            for (swing, delay) in [(0.0f32, 0usize), (0.5, 1000), (1.0, 2000)] {
                let (e, _tx) = swing_engine(swing);
                let on = onsets_at(e, block);
                let want = [0, 6000 + delay, 12_000, 18_000 + delay];
                assert_eq!(on.len(), 4, "Blockgroesse {block}, Swing {swing}: {on:?}");
                for (got, want) in on.iter().zip(want) {
                    assert!(
                        got.abs_diff(want) <= 1,
                        "Blockgroesse {block}, Swing {swing}: {on:?} statt {want}"
                    );
                }
            }
        }
    }

    #[test]
    fn swing_keeps_tempo_and_playhead() {
        let (mut e, _tx) = swing_engine(1.0);
        let head = e.playhead();
        let mut buf = vec![0.0f32; 2 * 6001];
        e.render(&mut buf);
        // Der Zaehler laeuft im geraden Raster, nur der Anschlag ist verschoben.
        assert_eq!(head.load(Ordering::Relaxed), 1);
        let mut buf = vec![0.0f32; 2 * 6000];
        e.render(&mut buf);
        assert_eq!(head.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn stop_drops_swing_delayed_notes() {
        // 48 kHz, 120 BPM, Swing 1: Step 1 feuert auf Frame 6000, klingt aber erst auf 8000.
        let (mut e, mut tx) = swing_engine(1.0);
        let mut out = vec![0.0f32; 2 * 6500];
        e.render(&mut out);
        tx.send(Command::Stop).unwrap();
        let mut after = vec![0.0f32; 2 * 10_000];
        for b in after.chunks_mut(2 * 333) {
            e.render(b);
        }
        // Das Sample (1000 Frames) ist laengst vorbei, die verzoegerte Note darf nie klingen.
        assert!(after.iter().all(|s| s.abs() < 1e-6), "Note klang nach Stop");
    }

    #[test]
    fn stop_fades_sounding_voices_without_click() {
        let (mut e, mut tx) = plain_engine(vec![0.25; 20_000], &[0]);
        let mut out = vec![0.0f32; 2 * 4000];
        e.render(&mut out);
        tx.send(Command::Stop).unwrap();
        // Die Latenz des Begrenzers liegt hinter dem Stop, das Ausblenden ist dann schon im Gange.
        let mut after = vec![0.0f32; 2 * 4000];
        e.render(&mut after);
        let left: Vec<f32> = after.chunks(2).map(|f| f[0]).collect();
        let step = left
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(step < 0.01, "Sprung beim Stop: {step}");
        assert!(left[500..].iter().all(|v| v.abs() < 1e-6), "klingt nach");
    }

    #[test]
    fn swing_command_clamps_and_ignores_non_finite() {
        let (mut e, mut tx) = demo_engine(SR);
        assert_eq!(e.swing(), 0.0);
        for (cmd, want) in [
            (0.4f32, 0.4f32),
            (f32::NAN, 0.4),
            (f32::INFINITY, 0.4),
            (5.0, 1.0),
            (-2.0, 0.0),
        ] {
            tx.send(Command::SetSwing(cmd)).unwrap();
            e.render(&mut []);
            assert_eq!(e.swing(), want, "Eingabe {cmd}");
        }
    }

    #[test]
    fn render_matches_golden_hash() {
        const GOLDEN: u64 = 0xdd6d_1767_6e0b_c01d;
        let (mut e, mut tx) = demo_engine(SR);
        tx.send(Command::Play).unwrap();
        let mut out = vec![0.0f32; 2 * 88200];
        for block in out.chunks_mut(512) {
            e.render(block);
        }
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for s in &out {
            for b in s.to_bits().to_le_bytes() {
                hash ^= u64::from(b);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        // Der Wert gilt für die Mathe Bibliothek von Linux. `sin` und `exp` runden anderswo in der
        // letzten Stelle anders, das ist nicht hörbar, ändert aber den Hash.
        if cfg!(target_os = "linux") {
            assert_eq!(hash, GOLDEN, "{hash:#018x}");
        }
    }

    #[test]
    fn queue_keeps_order() {
        let (mut tx, mut rx) = command_queue(SR);
        tx.send(Command::Play).unwrap();
        tx.send(Command::SetBpm(90.0)).unwrap();
        tx.send(Command::Stop).unwrap();
        assert!(matches!(rx.try_recv(), Some(Command::Play)));
        assert!(matches!(rx.try_recv(), Some(Command::SetBpm(b)) if b == 90.0));
        assert!(matches!(rx.try_recv(), Some(Command::Stop)));
        assert!(rx.try_recv().is_none());
    }

    #[test]
    fn full_queue_returns_error_instead_of_blocking() {
        let (mut tx, mut rx) = command_queue(SR);
        for _ in 0..COMMAND_CAPACITY {
            tx.send(Command::Play).unwrap();
        }
        assert_eq!(tx.send(Command::Stop), Err(CommandQueueFull));
        // Nach dem Lesen ist wieder Platz.
        assert!(rx.try_recv().is_some());
        assert_eq!(tx.send(Command::Stop), Ok(()));
    }

    #[test]
    fn engine_applies_queued_commands_in_order() {
        let (mut e, mut tx) = demo_engine(SR);
        tx.send(Command::SetBpm(100.0)).unwrap();
        tx.send(Command::SetBpm(200.0)).unwrap();
        tx.send(Command::SetMaster(0.5)).unwrap();
        e.render(&mut [0.0; 16]);
        assert_eq!(e.bpm, 200.0);
        assert_eq!(e.master, 0.5);
    }

    #[test]
    fn kind_commands_build_instances_on_the_sender_side() {
        let (mut e, mut tx) = demo_engine(SR);
        let t = InsertTarget::Track(0);
        for kind in [InsertKind::Delay, InsertKind::Eq, InsertKind::Reverb] {
            tx.send(Command::SetInsertKind {
                target: t,
                slot: 1,
                kind: Some(kind),
            })
            .unwrap();
            e.render(&mut [0.0; 64]);
            assert_eq!(e.insert_kind(t, 1), Some(kind));
        }
        tx.send(Command::SetInsertKind {
            target: t,
            slot: 1,
            kind: None,
        })
        .unwrap();
        e.render(&mut [0.0; 64]);
        assert_eq!(e.insert_kind(t, 1), None);
    }

    #[test]
    fn kind_commands_for_unknown_targets_do_not_desync_the_queues() {
        let (mut e, mut tx) = demo_engine(SR);
        for (target, slot) in [
            (InsertTarget::Track(99), 0),
            (InsertTarget::Track(0), 99),
            (InsertTarget::Master, 99),
        ] {
            tx.send(Command::SetInsertKind {
                target,
                slot,
                kind: Some(InsertKind::Reverb),
            })
            .unwrap();
        }
        // Danach muss ein gueltiger Befehl noch die passende Instanz bekommen.
        tx.send(Command::SetInsertKind {
            target: InsertTarget::Master,
            slot: 0,
            kind: Some(InsertKind::Limiter),
        })
        .unwrap();
        e.render(&mut [0.0; 64]);
        assert_eq!(
            e.insert_kind(InsertTarget::Master, 0),
            Some(InsertKind::Limiter)
        );
    }

    #[test]
    fn many_kind_switches_never_fill_the_queues() {
        let (mut e, mut tx) = demo_engine(SR);
        let kinds = [InsertKind::Eq, InsertKind::Delay, InsertKind::Limiter];
        for i in 0..5000usize {
            tx.send(Command::SetInsertKind {
                target: InsertTarget::Track(i % 3),
                slot: i % INSERT_SLOTS,
                kind: Some(kinds[i % 3]),
            })
            .expect("Ring voll");
            if i % 700 == 699 {
                e.render(&mut [0.0; 64]);
            }
        }
        e.render(&mut [0.0; 64]);
    }

    /// Engine mit unhoerbarer Kick (Gain 0, nur als Schluessel) und einem Pad, das durchgehend klingt.
    /// Die Kick schlaegt bei Step 4 an (Frame 22050 bei 120 BPM), das Pad bei Step 0.
    fn duck_engine(sidechain: Option<Option<usize>>) -> Engine {
        let (mut tx, rx) = command_queue(SR);
        let kick: Vec<f32> = (0..4000)
            .map(|i| (std::f32::consts::TAU * 80.0 * i as f32 / SR).sin() * 0.9)
            .collect();
        let pad: Vec<f32> = (0..40_000)
            .map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / SR).sin() * 0.25)
            .collect();
        let tracks = vec![
            Track::new("kick", kick, pattern(&[4])),
            Track::new("pad", pad, pattern(&[0])),
        ];
        let mut e = Engine::new(SR, rx, tracks);
        // Gain 0 macht die Kick unhoerbar, der Schluessel liegt davor. Mute taete es nicht: eine
        // stumme Spur feuert ihre Steps gar nicht erst.
        tx.send(Command::SetGain {
            track: 0,
            gain: 0.0,
        })
        .unwrap();
        if let Some(source) = sidechain {
            let t = InsertTarget::Track(1);
            tx.send(Command::SetInsertKind {
                target: t,
                slot: 0,
                kind: Some(InsertKind::Compressor),
            })
            .unwrap();
            for (param, value) in [(0, -30.0), (1, 20.0), (3, 0.5), (4, 30.0)] {
                tx.send(Command::SetInsertParam {
                    target: t,
                    slot: 0,
                    param,
                    value,
                })
                .unwrap();
            }
            tx.send(Command::SetInsertSidechain {
                target: t,
                slot: 0,
                source,
            })
            .unwrap();
        }
        tx.send(Command::Play).unwrap();
        e.render(&mut []);
        e
    }

    /// Effektivwert der linken Seite in den Frames `from..to` eines Laufs von 36000 Frames.
    fn duck_rms(mut e: Engine, from: usize, to: usize) -> f32 {
        let mut out = vec![0.0f32; 2 * 36_000];
        for block in out.chunks_mut(2 * 500) {
            e.render(block);
        }
        let left: Vec<f32> = out.chunks(2).map(|f| f[0]).collect();
        let w = &left[from..to];
        (w.iter().map(|v| v * v).sum::<f32>() / w.len() as f32).sqrt()
    }

    #[test]
    fn kick_ducks_the_pad_only_while_it_plays() {
        let plain = |from, to| duck_rms(duck_engine(None), from, to);
        let keyed = |from, to| duck_rms(duck_engine(Some(Some(0))), from, to);
        // Vor der Kick ist der Schluessel still: das Pad bleibt, wie es ist.
        let (before_plain, before_keyed) = (plain(8000, 20_000), keyed(8000, 20_000));
        assert!(
            (before_keyed / before_plain - 1.0).abs() < 0.02,
            "Pad vor der Kick veraendert: {before_keyed} gegen {before_plain}"
        );
        // Waehrend der Kick sinkt es deutlich, danach kommt es zurueck.
        let (during_plain, during_keyed) = (plain(22_300, 24_000), keyed(22_300, 24_000));
        assert!(
            during_keyed < during_plain * 0.3,
            "Pad nicht abgesenkt: {during_keyed} gegen {during_plain}"
        );
        let (after_plain, after_keyed) = (plain(34_000, 36_000), keyed(34_000, 36_000));
        assert!(
            (after_keyed / after_plain - 1.0).abs() < 0.1,
            "Pad kommt nicht zurueck: {after_keyed} gegen {after_plain}"
        );
    }

    #[test]
    fn without_a_source_the_kick_does_not_duck_the_pad() {
        // Eigenes Signal als Schluessel: das Pad liegt gleichmaessig ueber der Schwelle,
        // die Kick (Gain 0) aendert nichts daran.
        let own = |from, to| duck_rms(duck_engine(Some(None)), from, to);
        let before = own(12_000, 20_000);
        let during = own(22_300, 24_000);
        assert!(
            (during / before - 1.0).abs() < 0.05,
            "Kick wirkt ohne Quelle: {during} gegen {before}"
        );
    }

    #[test]
    fn a_track_can_key_itself_without_a_cycle() {
        // Der Schluessel ist das Signal vor allen Inserts, ein Kreis ist nicht moeglich.
        // Eigene Spur an erster Stelle heisst: dasselbe Ergebnis wie ohne Quelle.
        let render = |source| {
            let mut e = duck_engine(Some(source));
            let mut out = vec![0.0f32; 2 * 36_000];
            for block in out.chunks_mut(2 * 500) {
                e.render(block);
            }
            out
        };
        let own = render(None);
        let selfkey = render(Some(1));
        assert!(own.iter().all(|v| v.is_finite()));
        assert!(
            own.iter()
                .zip(&selfkey)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    #[test]
    fn sidechain_command_validates_source_and_slot_kind() {
        let (mut e, mut tx) = demo_engine(SR);
        let t = InsertTarget::Track(0);
        let send = |tx: &mut CommandSender, slot, source| {
            tx.send(Command::SetInsertSidechain {
                target: t,
                slot,
                source,
            })
            .unwrap();
        };
        // Leerer Platz und Platz anderer Art nehmen keine Quelle an.
        send(&mut tx, 0, Some(1));
        tx.send(Command::SetInsertKind {
            target: t,
            slot: 1,
            kind: Some(InsertKind::Delay),
        })
        .unwrap();
        send(&mut tx, 1, Some(1));
        tx.send(Command::SetInsertKind {
            target: t,
            slot: 2,
            kind: Some(InsertKind::Compressor),
        })
        .unwrap();
        // Unbekannte Quellspur und unbekannter Platz werden ignoriert.
        send(&mut tx, 2, Some(99));
        send(&mut tx, 99, Some(1));
        e.render(&mut []);
        for slot in [0, 1, 2, 99] {
            assert_eq!(e.insert_sidechain(t, slot), None, "Platz {slot}");
        }
        send(&mut tx, 2, Some(1));
        e.render(&mut []);
        assert_eq!(e.insert_sidechain(t, 2), Some(1));
        // Ein Kompressor am Master darf eine Spur als Quelle nehmen.
        tx.send(Command::SetInsertKind {
            target: InsertTarget::Master,
            slot: 0,
            kind: Some(InsertKind::Compressor),
        })
        .unwrap();
        tx.send(Command::SetInsertSidechain {
            target: InsertTarget::Master,
            slot: 0,
            source: Some(0),
        })
        .unwrap();
        e.render(&mut []);
        assert_eq!(e.insert_sidechain(InsertTarget::Master, 0), Some(0));
        // `None` loest die Quelle, ein Wechsel der Art ebenfalls.
        send(&mut tx, 2, None);
        e.render(&mut []);
        assert_eq!(e.insert_sidechain(t, 2), None);
        send(&mut tx, 2, Some(0));
        tx.send(Command::SetInsertKind {
            target: t,
            slot: 2,
            kind: Some(InsertKind::Eq),
        })
        .unwrap();
        tx.send(Command::SetInsertKind {
            target: t,
            slot: 2,
            kind: Some(InsertKind::Compressor),
        })
        .unwrap();
        e.render(&mut []);
        assert_eq!(e.insert_sidechain(t, 2), None);
    }

    #[test]
    fn sidechain_command_accepts_a_gate_slot_only() {
        let (mut e, mut tx) = demo_engine(SR);
        let t = InsertTarget::Track(0);
        for (slot, kind) in [
            (0, InsertKind::Gate),
            (1, InsertKind::DeEsser),
            (2, InsertKind::Limiter),
        ] {
            tx.send(Command::SetInsertKind {
                target: t,
                slot,
                kind: Some(kind),
            })
            .unwrap();
            tx.send(Command::SetInsertSidechain {
                target: t,
                slot,
                source: Some(1),
            })
            .unwrap();
        }
        e.render(&mut []);
        assert_eq!(e.insert_sidechain(t, 0), Some(1));
        assert_eq!(e.insert_sidechain(t, 1), None);
        assert_eq!(e.insert_sidechain(t, 2), None);
    }

    /// Demo Engine mit vollem Muster, damit der Ausgang wechselt und nicht still ist.
    fn busy_engine() -> Engine {
        let (mut e, mut tx) = demo_engine(SR);
        tx.send(Command::SetBpm(300.0)).unwrap();
        for track in 0..3 {
            for step in 0..STEPS {
                tx.send(Command::SetStep {
                    track,
                    step,
                    on: step % 3 != 2,
                })
                .unwrap();
            }
        }
        tx.send(Command::Play).unwrap();
        e.render(&mut []);
        e
    }

    #[test]
    fn master_tap_delivers_exactly_the_rendered_output() {
        let mut e = busy_engine();
        let mut tap = e.take_master_tap().expect("erster Abruf");
        let mut out = Vec::new();
        let mut tapped = Vec::new();
        let mut buf = vec![0.0f32; 2 * TAP_FRAMES];
        // Blockgroessen unter, auf und ueber dem internen Stueck, gelesen zwischen den Bloecken.
        for (i, frames) in [1usize, 37, 256, 333, 1000, 4096]
            .iter()
            .cycle()
            .take(60)
            .enumerate()
        {
            let mut block = vec![0.0f32; 2 * frames];
            e.render(&mut block);
            out.extend_from_slice(&block);
            if i % 4 == 3 {
                let n = tap.read(&mut buf);
                tapped.extend_from_slice(&buf[..2 * n]);
            }
        }
        let n = tap.read(&mut buf);
        tapped.extend_from_slice(&buf[..2 * n]);
        assert!(out.iter().any(|s| s.abs() > 0.05), "der Lauf klingt");
        assert_eq!(tapped.len(), out.len());
        assert!(
            tapped
                .iter()
                .zip(&out)
                .all(|(a, b)| a.to_bits() == b.to_bits()),
            "der Abgriff ist bitgleich zum Ausgang"
        );
        assert_eq!(tap.dropped_frames(), 0);
        assert_eq!(tap.sample_rate(), SR);
    }

    /// Rendert eine Szene mit Bereich (und optional Klicks) und gibt Ausgang und Abgriff zurueck.
    fn render_with_clicks(clicks: bool) -> (Vec<f32>, Vec<f32>) {
        use crate::plan::{AudioRegion, ClipAudio, Plan, PlanTrack, TempoTable};
        use std::sync::Arc;
        let (mut e, mut tx) = demo_engine(SR);
        let mut tap = e.take_master_tap().unwrap();
        let tone: Vec<f32> = (0..40_000).map(|i| (i as f32 * 0.05).sin() * 0.4).collect();
        let mut plan = Plan::new(1, SR as u32);
        plan.tempo = TempoTable::constant(120.0);
        plan.tracks = vec![PlanTrack::default()];
        plan.regions = vec![AudioRegion {
            stream_slot: None,
            fade: Default::default(),
            start_sample: 0,
            len_samples: 40_000,
            source_offset_samples: 0,
            gain: 1.0,
            track: 0,
            audio: Arc::new(ClipAudio::mono(tone)),
        }];
        if clicks {
            let click = Arc::new(ClipAudio::mono(vec![0.9; 1_000]));
            plan.clicks = (0..20)
                .map(|i| AudioRegion {
                    stream_slot: None,
                    fade: Default::default(),
                    start_sample: i * 2_000,
                    len_samples: 1_000,
                    source_offset_samples: 0,
                    gain: 1.0,
                    track: 0,
                    audio: Arc::clone(&click),
                })
                .collect();
        }
        tx.set_plan(Box::new(plan)).unwrap();
        tx.send(Command::Play).unwrap();
        let mut out = vec![0.0f32; 2 * 30_000];
        e.render(&mut out);
        let mut tapped = vec![0.0f32; 2 * TAP_FRAMES];
        let n = tap.read(&mut tapped);
        tapped.truncate(2 * n);
        (out, tapped)
    }

    /// Erster Frame mit Ausschlag, wenn bei Song Position 5000 ein Bereich (`click` aus) oder
    /// ein Klick (`click` an) einsetzt.
    fn onset_frame(click: bool) -> usize {
        use crate::plan::{AudioRegion, ClipAudio, Plan, PlanTrack, TempoTable};
        use std::sync::Arc;
        let (mut e, mut tx) = demo_engine(SR);
        let mut plan = Plan::new(1, SR as u32);
        plan.tempo = TempoTable::constant(120.0);
        plan.tracks = vec![PlanTrack::default()];
        let region = AudioRegion {
            stream_slot: None,
            fade: Default::default(),
            start_sample: 5_000,
            len_samples: 3_000,
            source_offset_samples: 0,
            gain: 1.0,
            track: 0,
            audio: Arc::new(ClipAudio::mono(vec![0.3; 3_000])),
        };
        if click {
            plan.clicks = vec![region];
            // Ein Bereich weit weg, damit der Plan Inhalt hat.
            plan.regions = vec![AudioRegion {
                stream_slot: None,
                fade: Default::default(),
                start_sample: 100_000,
                len_samples: 10,
                audio: Arc::new(ClipAudio::mono(vec![0.0; 10])),
                ..plan.clicks[0].clone()
            }];
        } else {
            plan.regions = vec![region];
        }
        tx.set_plan(Box::new(plan)).unwrap();
        tx.send(Command::Play).unwrap();
        let mut out = vec![0.0f32; 2 * 12_000];
        for block in out.chunks_mut(2 * 256) {
            e.render(block);
        }
        out.chunks(2).position(|f| f[0].abs() > 0.01).unwrap()
    }

    #[test]
    fn a_click_lands_on_the_same_output_frame_as_a_clip_at_the_same_position() {
        let clip = onset_frame(false);
        assert!(clip >= 5_000, "der Begrenzer verzoegert die Musik: {clip}");
        assert_eq!(onset_frame(true), clip);
    }

    /// Plan mit einem Ton ab Sample 0 und einem Vorzaehler aus zwei Klicks (Sample 0 und 2000 des
    /// Vorzaehlers, 4000 Frames lang).
    fn counted_plan() -> Box<crate::plan::Plan> {
        use crate::plan::{AudioRegion, ClipAudio, Plan, PlanTrack, TempoTable};
        use std::sync::Arc;
        let mut plan = Plan::new(1, SR as u32);
        plan.tempo = TempoTable::constant(120.0);
        plan.tracks = vec![PlanTrack::default()];
        let region = |start, len, v: f32| AudioRegion {
            stream_slot: None,
            fade: Default::default(),
            start_sample: start,
            len_samples: len,
            source_offset_samples: 0,
            gain: 1.0,
            track: 0,
            audio: Arc::new(ClipAudio::mono(vec![v; len as usize])),
        };
        plan.regions = vec![region(0, 10_000, 0.3)];
        plan.count_in = vec![region(0, 500, 0.5), region(2_000, 500, 0.5)];
        plan.count_in_frames = 4_000;
        Box::new(plan)
    }

    #[test]
    fn the_count_in_plays_only_clicks_before_the_song_and_holds_the_position() {
        let (mut e, mut tx) = demo_engine(SR);
        let position = e.position();
        tx.set_plan(counted_plan()).unwrap();
        tx.send(Command::Play).unwrap();
        let latency = e.latency_samples();
        let mut out = vec![0.0f32; 2 * (6_000 + latency)];
        let (first, rest) = out.split_at_mut(2 * 3_000);
        e.render(first);
        // Mitten im Vorzaehler (3000 von 4000 Frames) steht der Tick noch am Anfang.
        assert_eq!(position.read().tick, 0);
        e.render(rest);
        assert!(position.read().tick > 0, "danach laeuft der Song");
        let left: Vec<f32> = out.chunks(2).skip(latency).map(|f| f[0]).collect();
        // Klicks auf 0 und 2000, dazwischen und danach (bis 4000) nichts, dann der Ton.
        assert!(left[10] > 0.4 && left[2_010] > 0.4, "Klicks hoerbar");
        assert!(left[1_000].abs() < 1e-6 && left[3_000].abs() < 1e-6);
        assert!(left[3_990].abs() < 1e-6, "kein Ton vor dem Ende");
        assert!(
            left[5_500] > 0.15 && left[3_990].abs() < 1e-6,
            "der Ton beginnt nach 4000 Frames"
        );
    }

    #[test]
    fn play_without_a_count_in_starts_at_once_and_a_later_play_counts_again() {
        let (mut e, mut tx) = demo_engine(SR);
        let position = e.position();
        tx.set_plan(counted_plan()).unwrap();
        tx.send(Command::PlayWithoutCountIn).unwrap();
        let mut block = vec![0.0f32; 2 * 500];
        e.render(&mut block);
        let motion = position.motion();
        assert_eq!((motion.moving, motion.held, motion.from), (true, 0, 0));
        assert_eq!(position.count_in_beat(), 0);
        tx.send(Command::Stop).unwrap();
        tx.send(Command::Play).unwrap();
        e.render(&mut block);
        assert!(!position.motion().moving, "Play zaehlt wieder ein");
    }

    #[test]
    fn the_count_in_beat_counts_down_with_the_clicks() {
        let (mut e, mut tx) = demo_engine(SR);
        let position = e.position();
        tx.set_plan(counted_plan()).unwrap();
        let step = |e: &mut Engine, frames: usize| {
            e.render(&mut vec![0.0f32; 2 * frames]);
            position.count_in_beat()
        };
        assert_eq!(step(&mut e, 100), 0, "im Stillstand keine Zahl");
        tx.send(Command::Play).unwrap();
        // Klicks auf 0 und 2000, der Song beginnt nach 4000 Frames.
        assert_eq!(step(&mut e, 1), 2);
        assert_eq!(step(&mut e, 1_999), 2);
        assert_eq!(step(&mut e, 1), 1, "genau mit dem zweiten Klick");
        assert_eq!(step(&mut e, 1_998), 1);
        assert_eq!(step(&mut e, 1), 0, "mit dem Song keine Zahl");
        tx.send(Command::Stop).unwrap();
        tx.send(Command::Play).unwrap();
        assert_eq!(step(&mut e, 500), 2);
        tx.send(Command::Stop).unwrap();
        assert_eq!(step(&mut e, 500), 0, "Stop bricht ab");
    }

    #[test]
    fn the_test_pattern_waits_for_the_count_in() {
        let (mut e, mut tx) = demo_engine(SR);
        let mut plan = counted_plan();
        plan.regions.clear();
        plan.count_in.clear();
        tx.set_plan(plan).unwrap();
        for step in 0..STEPS {
            tx.send(Command::SetStep {
                track: 0,
                step,
                on: true,
            })
            .unwrap();
        }
        tx.send(Command::Play).unwrap();
        let latency = e.latency_samples();
        let mut out = vec![0.0f32; 2 * (8_000 + latency)];
        e.render(&mut out);
        let left: Vec<f32> = out.chunks(2).skip(latency).map(|f| f[0]).collect();
        assert!(left[..4_000].iter().all(|x| x.abs() < 1e-6), "still");
        assert!(
            left[4_000..].iter().any(|x| x.abs() > 1e-3),
            "dann spielt es"
        );
    }

    #[test]
    fn stopping_cancels_the_count_in_and_play_counts_in_again() {
        let (mut e, mut tx) = demo_engine(SR);
        tx.set_plan(counted_plan()).unwrap();
        tx.send(Command::Play).unwrap();
        let latency = e.latency_samples();
        let mut block = vec![0.0f32; 2 * 1_000];
        e.render(&mut block);
        tx.send(Command::Stop).unwrap();
        e.render(&mut block);
        tx.send(Command::Play).unwrap();
        let mut out = vec![0.0f32; 2 * (3_000 + latency)];
        e.render(&mut out);
        let left: Vec<f32> = out.chunks(2).skip(latency).map(|f| f[0]).collect();
        assert!(left[10] > 0.4, "der Vorzaehler beginnt von vorn");
        assert!(left[1_000].abs() < 1e-6);
    }

    #[test]
    fn the_position_says_when_it_moves_and_how_long_it_stood() {
        let (mut e, mut tx) = demo_engine(SR);
        let position = e.position();
        tx.set_plan(counted_plan()).unwrap();
        let render = |e: &mut Engine, frames: usize| {
            let mut out = vec![0.0f32; 2 * frames];
            e.render(&mut out);
        };
        render(&mut e, 700);
        let stopped = position.motion();
        assert_eq!((stopped.moving, stopped.held), (false, 700));

        tx.send(Command::Play).unwrap();
        render(&mut e, 1_000);
        let counting = position.motion();
        assert_eq!(
            (counting.moving, counting.held, counting.tick),
            (false, 1_700, 0)
        );

        // Der Vorzaehler (4000) endet mitten im Block: nur er zaehlt als Stehen.
        render(&mut e, 4_000);
        let running = position.motion();
        assert_eq!(
            (running.moving, running.held, running.from),
            (true, 4_700, 0)
        );
        assert!(running.tick > 0);
        assert_eq!(position.try_motion(), Some(running));

        render(&mut e, 500);
        let later = position.motion();
        assert_eq!((later.moving, later.held, later.from), (true, 4_700, 0));

        tx.send(Command::Stop).unwrap();
        render(&mut e, 300);
        let halted = position.motion();
        assert_eq!((halted.moving, halted.held), (false, 5_000));
    }

    #[test]
    fn a_run_begins_where_it_started_even_after_a_seek_in_the_count_in() {
        let (mut e, mut tx) = demo_engine(SR);
        let position = e.position();
        tx.set_plan(counted_plan()).unwrap();
        tx.send(Command::Seek { tick: 960 }).unwrap();
        tx.send(Command::Play).unwrap();
        let mut out = vec![0.0f32; 2 * 1_000];
        e.render(&mut out);
        assert_eq!(position.motion().tick, 960);
        // Der Sprung bricht den Vorzaehler ab, der Lauf beginnt am Ziel.
        tx.send(Command::Seek { tick: 1_920 }).unwrap();
        e.render(&mut out);
        let motion = position.motion();
        assert!(motion.moving);
        assert_eq!((motion.from, motion.held), (1_920, 1_000));
        assert!(motion.tick > 1_920);
    }

    #[test]
    fn metronome_clicks_are_heard_but_not_measured() {
        let (off_out, off_tap) = render_with_clicks(false);
        let (on_out, on_tap) = render_with_clicks(true);
        assert_ne!(off_out, on_out, "die Klicks sind im Ausgang");
        assert_eq!(off_tap.len(), on_tap.len());
        assert!(
            off_tap
                .iter()
                .zip(&on_tap)
                .all(|(a, b)| a.to_bits() == b.to_bits()),
            "der Abgriff (Lautheit) kennt die Klicks nicht"
        );
    }

    #[test]
    fn master_tap_overflow_keeps_the_oldest_frames_and_counts_the_rest() {
        let mut e = busy_engine();
        let mut tap = e.take_master_tap().unwrap();
        let extra = 1234;
        let mut out = vec![0.0f32; 2 * (TAP_FRAMES + extra)];
        for block in out.chunks_mut(2 * 500) {
            e.render(block);
        }
        assert_eq!(tap.dropped_frames(), extra as u64);
        let mut buf = vec![0.0f32; 2 * (TAP_FRAMES + extra)];
        assert_eq!(tap.read(&mut buf), TAP_FRAMES);
        assert!(
            buf[..2 * TAP_FRAMES]
                .iter()
                .zip(&out)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    #[test]
    fn the_anchor_names_the_tap_frame_that_sounds_the_position() {
        let (mut e, mut tx) = demo_engine(SR);
        let position = e.position();
        let mut tap = e.take_capture_tap().unwrap();
        let latency = e.latency_samples() as u64;
        assert_eq!(position.anchor().frame, latency);
        tx.send(Command::Play).unwrap();
        let mut out = vec![0.0f32; 2 * 3_000];
        e.render(&mut out);
        let mut read = vec![0.0f32; 2 * 3_000];
        assert_eq!(tap.read(&mut read), 3_000);
        let anchor = position.anchor();
        assert_eq!(anchor.tick, position.read().tick);
        assert_eq!(anchor.frame, tap.next_frame() + latency);
        assert_eq!(anchor.frame, 3_000 + latency);
    }

    #[test]
    fn capture_tap_is_a_second_bit_identical_copy_handed_out_once() {
        let mut e = busy_engine();
        let mut main = e.take_master_tap().unwrap();
        let mut capture = e.take_capture_tap().expect("erster Abruf");
        assert!(e.take_capture_tap().is_none());
        let mut out = vec![0.0f32; 2 * 3000];
        for block in out.chunks_mut(2 * 500) {
            e.render(block);
        }
        let (mut a, mut b) = (vec![0.0f32; 2 * 3000], vec![0.0f32; 2 * 3000]);
        assert_eq!(main.read(&mut a), 3000);
        assert_eq!(capture.read(&mut b), 3000);
        assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()));
        assert_eq!(a, out);
    }

    #[test]
    fn master_tap_is_handed_out_once() {
        let (mut e, _tx) = demo_engine(SR);
        assert!(e.take_master_tap().is_some());
        assert!(e.take_master_tap().is_none());
    }

    #[test]
    fn meters_cover_every_track_and_the_master() {
        let (e, _tx) = demo_engine(SR);
        let m = e.meters();
        assert_eq!(m.track_count(), 3);
        assert!(m.track(2).is_some());
        assert_eq!(m.track(3), None);
        // Jeder Leser sieht dieselbe Bank.
        assert_eq!(m.clone().track_count(), e.meters().track_count());
    }

    #[test]
    fn meters_are_silent_when_stopped() {
        let (mut e, _tx) = demo_engine(SR);
        let m = e.meters();
        let mut buf = vec![0.0f32; 2 * 4096];
        e.render(&mut buf);
        for t in 0..3 {
            assert_eq!(m.take_track(t), Some(MeterReading::default()), "Spur {t}");
        }
        assert_eq!(m.take_master(), MeterReading::default());
    }

    #[test]
    fn track_meter_is_post_fader_and_master_is_post_limiter() {
        // Sample 4.0, ein Anschlag, Gain 2, ganz links, Master 1.5: die Spur misst 8.0 links und
        // nichts rechts, der Master nur, was nach dem Begrenzer ans Geraet geht.
        let (mut e, mut tx) = plain_engine(vec![4.0; 20_000], &[0]);
        tx.send(Command::SetGain {
            track: 0,
            gain: 2.0,
        })
        .unwrap();
        tx.send(Command::SetMaster(1.5)).unwrap();
        let m = e.meters();
        let mut buf = vec![0.0f32; 2 * 18_000];
        for block in buf.chunks_mut(2 * 333) {
            e.render(block);
        }
        let track = m.take_track(0).unwrap();
        assert!((track.peak_l - 8.0).abs() < 1e-4, "{track:?}");
        assert_eq!(track.peak_r, 0.0);
        // Gut eine Zeitkonstante nach dem Anschlag: auf dem Weg zu 8.0.
        assert!(track.rms_l > 6.0 && track.rms_l < 8.0, "{track:?}");
        assert!(track.clipped, "Post Fader ueber 0 dBFS ist Clip");
        let master = m.take_master();
        let out_peak = buf.iter().fold(0.0f32, |p, s| p.max(s.abs()));
        assert_eq!(master.peak_l, out_peak, "Master misst den Ausgang");
        assert!(
            master.peak_l <= CEILING + 1e-6 && master.peak_l > 0.9,
            "{master:?}"
        );
        assert_eq!(master.peak_r, 0.0);
        assert!(!master.clipped);
    }

    #[test]
    fn track_meter_follows_gain_while_other_tracks_play() {
        // Die Kick feuert mit Gain 0: ihr Meter bleibt still, das Pad zeigt seinen Pegel
        // nach Gain 0.8 und Pan Mitte (0.25 * 0.8 * cos 45 Grad).
        let mut e = duck_engine(None);
        let m = e.meters();
        let mut buf = vec![0.0f32; 2 * 36_000];
        for block in buf.chunks_mut(2 * 500) {
            e.render(block);
        }
        assert_eq!(m.take_track(0), Some(MeterReading::default()));
        let pad = m.take_track(1).unwrap();
        let want = 0.25 * 0.8 * FRAC_PI_4.cos();
        assert!((pad.peak_l - want).abs() < 2e-3, "{pad:?} statt {want}");
        assert!((pad.peak_r - want).abs() < 2e-3, "{pad:?} statt {want}");
        assert!(pad.rms_l > 0.0 && pad.rms_l < pad.peak_l);
        assert!(!pad.clipped);
    }

    #[test]
    fn steady_track_rms_settles_on_track_and_master() {
        // 0.1 links fuer 58000 Frames, gut vier Zeitkonstanten: der Effektivwert liegt auf 0.1.
        let (mut e, _tx) = plain_engine(vec![0.1; 60_000], &[0]);
        let m = e.meters();
        let mut buf = vec![0.0f32; 2 * 58_000];
        for block in buf.chunks_mut(2 * 512) {
            e.render(block);
        }
        for (name, r) in [("Spur", m.track(0).unwrap()), ("Master", m.master())] {
            assert!((r.rms_l - 0.1).abs() < 0.0015, "{name}: {r:?}");
            assert!((r.peak_l - 0.1).abs() < 1e-3, "{name}: {r:?}");
            assert_eq!((r.peak_r, r.rms_r), (0.0, 0.0), "{name}");
        }
    }

    #[test]
    fn meter_readings_do_not_depend_on_block_size() {
        let run = |block: usize| {
            let (mut e, mut tx) = demo_engine(SR);
            let m = e.meters();
            tx.send(Command::Play).unwrap();
            let mut buf = vec![0.0f32; 2 * 44_100];
            for b in buf.chunks_mut(2 * block) {
                e.render(b);
            }
            let mut all: Vec<MeterReading> = (0..3).map(|t| m.take_track(t).unwrap()).collect();
            all.push(m.take_master());
            all
        };
        let base = run(256);
        assert!(base.iter().all(|r| r.peak_l > 0.05), "{base:?}");
        for block in [64usize, 1000] {
            for (got, want) in run(block).iter().zip(&base) {
                assert!(
                    (got.peak_l - want.peak_l).abs() < 1e-6,
                    "{block}: {got:?} {want:?}"
                );
                assert!(
                    (got.peak_r - want.peak_r).abs() < 1e-6,
                    "{block}: {got:?} {want:?}"
                );
                assert!(
                    (got.rms_l / want.rms_l - 1.0).abs() < 0.02,
                    "{block}: {got:?} {want:?}"
                );
                assert!(
                    (got.rms_r / want.rms_r - 1.0).abs() < 0.02,
                    "{block}: {got:?} {want:?}"
                );
            }
        }
    }

    /// Rampenlaenge in Frames bei `SR`.
    const RAMP: usize = (PARAM_RAMP_MS * SR / 1000.0) as usize;

    fn max_step(x: &[f32]) -> f32 {
        x.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max)
    }

    /// Eine Spur mit konstantem Sample 0.5 ueber 20000 Frames, nur links, Gain 1, Master 1. Nach
    /// 4000 Frames laufen die Befehle `cmds` jeweils `(Frame, Befehl)` ab Frame 4000 gezaehlt
    /// ein, gerendert wird in Bloecken von hoechstens `block` Frames. Liefert links und rechts
    /// der `frames` Frames nach Frame 4000.
    fn ramp_run(cmds: &[(usize, Command)], frames: usize, block: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut e, mut tx) = plain_engine(vec![0.5; 20_000], &[0]);
        let mut warm = vec![0.0f32; 2 * 4000];
        e.render(&mut warm);
        assert!((warm[2 * 3999] - 0.5).abs() < 1e-6, "{}", warm[2 * 3999]);
        let mut out = vec![0.0f32; 2 * frames];
        let mut pos = 0;
        let mut cmds = cmds.iter().peekable();
        while pos < frames {
            while let Some(&(_, cmd)) = cmds.next_if(|(f, _)| *f <= pos) {
                tx.send(cmd).unwrap();
            }
            let until = cmds.peek().map_or(frames, |(f, _)| (*f).min(frames));
            let end = until.min(pos + block);
            e.render(&mut out[2 * pos..2 * end]);
            pos = end;
        }
        let left = out.chunks(2).map(|f| f[0]).collect();
        let right = out.chunks(2).map(|f| f[1]).collect();
        (left, right)
    }

    /// Groesster erlaubter Schritt, wenn sich ein Faktor auf 0.5 um `delta` aendert.
    fn bound(delta: f32) -> f32 {
        0.5 * delta / RAMP as f32 * 1.01 + 1e-6
    }

    #[test]
    fn gain_change_ramps_without_a_jump_and_stops_on_the_target() {
        let (left, _) = ramp_run(
            &[(
                0,
                Command::SetGain {
                    track: 0,
                    gain: 0.0,
                },
            )],
            4000,
            333,
        );
        let step = max_step(&left);
        assert!(step <= bound(1.0), "Sprung beim Gain: {step}");
        let moving = left
            .iter()
            .filter(|v| **v > 0.0 && **v < 0.5 - 1e-6)
            .count();
        assert!(
            (RAMP - 2..=RAMP).contains(&moving),
            "Rampe dauert {moving} statt {RAMP} Frames"
        );
        assert!(left[2000..].iter().all(|v| *v == 0.0), "steht nicht auf 0");
    }

    #[test]
    fn pan_change_ramps_both_sides() {
        let (left, right) = ramp_run(&[(0, Command::SetPan { track: 0, pan: 1.0 })], 4000, 333);
        assert!(max_step(&left) <= bound(1.0), "links {}", max_step(&left));
        assert!(
            max_step(&right) <= bound(1.0),
            "rechts {}",
            max_step(&right)
        );
        assert!(left[2000..].iter().all(|v| v.abs() < 1e-6));
        assert!(right[2000..].iter().all(|v| (v - 0.5).abs() < 1e-6));
    }

    #[test]
    fn mute_fades_out_and_back_in() {
        let mute = |mute| Command::SetMute { track: 0, mute };
        let (left, _) = ramp_run(&[(0, mute(true)), (2000, mute(false))], 4000, 333);
        assert!(
            max_step(&left) <= bound(1.0),
            "Sprung bei Mute: {}",
            max_step(&left)
        );
        assert!(
            left[1500..2000].iter().all(|v| *v == 0.0),
            "stumm ist still"
        );
        // Die Stimme lief weiter, nach dem Einblenden klingt sie wieder voll.
        assert!(left[3500..].iter().all(|v| (v - 0.5).abs() < 1e-6));
    }

    #[test]
    fn master_change_ramps_without_a_jump() {
        let (left, _) = ramp_run(&[(0, Command::SetMaster(0.2))], 4000, 333);
        assert!(
            max_step(&left) <= bound(0.8),
            "Sprung beim Master: {}",
            max_step(&left)
        );
        assert!(left[2000..].iter().all(|v| (v - 0.1).abs() < 1e-6));
    }

    #[test]
    fn ramps_do_not_depend_on_block_size() {
        let cmds = [
            (
                0,
                Command::SetGain {
                    track: 0,
                    gain: 0.3,
                },
            ),
            (100, Command::SetPan { track: 0, pan: 0.2 }),
            (250, Command::SetMaster(1.2)),
            (
                300,
                Command::SetGain {
                    track: 0,
                    gain: 1.4,
                },
            ),
        ];
        let (base_l, base_r) = ramp_run(&cmds, 2000, 1);
        assert!(max_step(&base_l) < 0.01, "{}", max_step(&base_l));
        for block in [7usize, 64, 333] {
            let (l, r) = ramp_run(&cmds, 2000, block);
            for (got, want) in l.iter().zip(&base_l).chain(r.iter().zip(&base_r)) {
                assert!(
                    (got - want).abs() < 1e-6,
                    "Block {block}: {got} statt {want}"
                );
            }
        }
    }

    #[test]
    fn settings_before_the_first_frame_apply_at_once() {
        // Was vor dem ersten Frame kommt (Projekt laden), soll nicht erst hochfahren.
        let (tx, rx) = command_queue(SR);
        let mut e = Engine::new(
            SR,
            rx,
            vec![Track::new("t", vec![0.5; 4000], pattern(&[0]))],
        );
        let mut tx = tx;
        tx.send(Command::SetGain {
            track: 0,
            gain: 0.25,
        })
        .unwrap();
        tx.send(Command::SetPan {
            track: 0,
            pan: -1.0,
        })
        .unwrap();
        tx.send(Command::SetMaster(1.0)).unwrap();
        tx.send(Command::Play).unwrap();
        let latency = e.latency_samples();
        let mut out = vec![0.0f32; 2 * (latency + 8)];
        e.render(&mut out);
        let first = out[2 * latency];
        assert!((first - 0.125).abs() < 1e-6, "erster Frame {first}");
        assert_eq!(out[2 * latency + 1], 0.0);
    }
}
